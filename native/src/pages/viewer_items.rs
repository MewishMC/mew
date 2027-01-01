//! The item grid under the Pack Viewer's player, the picker that adds items to it, and the 3D view of one item.
use super::{
    viewer_gl::Gl,
    viewer_list::{background, columns, done, load, search, thumbnail},
    viewer_model::{Camera, ITEM_MARGIN, Item, SPIN_FPS, SPIN_FRAMES},
    viewer_parts::*,
};
use crate::{backend::*, cx::*, look::*};
use eframe::egui::*;
use egui_phosphor::fill as icon;
use image::RgbaImage;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::{Arc, mpsc::Receiver}, time::Duration};

const ALL: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };

/// The open pack, and where it is: `base` is empty for an installed one.
#[derive(Clone, Default, PartialEq)]
pub struct Place {
    pub pack: String,
    pub base: String,
}

impl Place {
    /// Calls the helper's reader for this pack. Those for server packs have their own names and take the folder last.
    pub fn read(&self, cx: &Cx, method: &str, more: &[&str]) -> Option<Reply> {
        let mut args = vec![self.pack.as_str()];
        args.extend(more);
        if self.base.is_empty() {
            return cx.call(method, json!(args));
        }
        args.push(&self.base);
        cx.call(&format!("{method}FromCache"), json!(args))
    }
}

/// "diamond_sword" as "Diamond Sword".
pub fn title_case(name: &str) -> String {
    let mut start = true;
    name.replace('_', " ").chars().map(|c| {
        let out = if start { c.to_ascii_uppercase() } else { c };
        start = !c.is_ascii_alphanumeric();
        out
    }).collect()
}

fn strings(v: Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(Into::into)).collect()
}

enum Thumb {
    Asked(Reply),
    Ready(TextureHandle),
    Missing,
}

struct Picker {
    asked: Option<Reply>,
    names: Vec<String>,
    query: String,
    thumbs: HashMap<String, Thumb>,
}

struct Show {
    name: String,
    asked: Option<Reply>,
    building: Option<Receiver<Option<Item>>>,
    item: Option<Arc<Item>>,
    error: String,
    start: f64,
}

#[derive(Default)]
pub struct Items {
    place: Place,
    material: String,
    grid: Vec<(String, TextureHandle)>,
    asked: Option<Reply>,
    reading: Option<Receiver<Vec<(String, RgbaImage)>>>,
    custom: Vec<String>,
    removed: Vec<String>,
    asked_lists: [Option<Reply>; 2],
    change: Option<Reply>,
    picker: Option<Picker>,
    show: Option<Show>,
}

impl Items {
    pub fn open(place: Place, material: &str, cx: &Cx) -> Self {
        let mut items = Self { place, material: material.into(), ..Default::default() };
        items.reload(cx);
        items
    }

    fn reload(&mut self, cx: &Cx) {
        self.asked = self.place.read(cx, "GetPackItemTextures", &[&self.material]);
        self.asked_lists = [cx.call("GetCustomItems", json!([])), cx.call("GetRemovedItems", json!([]))];
    }

    pub fn poll(&mut self, cx: &mut Cx) {
        if let Some(Ok(v)) = ready(&mut self.asked) {
            self.reading = Some(background(&cx.ctx, move || {
                v.as_array().into_iter().flatten().filter_map(|i| Some((i["name"].as_str()?.into(), thumbnail(i["dataURI"].as_str()?, 64)?))).collect()
            }));
        }
        if let Some(list) = done(&mut self.reading) {
            self.grid = list.into_iter().map(|(name, img)| (name, load(&cx.ctx, &img))).collect();
        }
        for (slot, list) in self.asked_lists.iter_mut().zip([&mut self.custom, &mut self.removed]) {
            if let Some(Ok(v)) = ready(slot) {
                *list = strings(v);
            }
        }
        match ready(&mut self.change) {
            Some(Ok(_)) => self.reload(cx),
            Some(Err(e)) => cx.error(e),
            None => {}
        }
        if let Some(p) = &mut self.picker {
            if let Some(Ok(v)) = ready(&mut p.asked) {
                p.names = strings(v);
            }
            for thumb in p.thumbs.values_mut() {
                let Thumb::Asked(reply) = thumb else { continue };
                if let Some(answer) = reply.take() {
                    let img = answer.ok().and_then(|v| thumbnail(v.as_str()?, 36));
                    *thumb = img.map_or(Thumb::Missing, |i| Thumb::Ready(load(&cx.ctx, &i)));
                }
            }
        }
        if let Some(s) = &mut self.show {
            match ready(&mut s.asked) {
                Some(Ok(v)) => s.building = Some(background(&cx.ctx, move || Item::new(&v))),
                Some(Err(e)) => s.error = e,
                None => {}
            }
            if let Some(item) = done(&mut s.building) {
                s.item = item.map(Arc::new);
                if s.item.is_none() {
                    s.error = "This item's texture could not be read.".into();
                }
            }
        }
    }

    fn add(&mut self, cx: &Cx, name: &str) {
        let method = if self.removed.iter().any(|n| n == name) { "RestoreRemovedItem" } else { "SaveCustomItem" };
        self.change = cx.call(method, json!([name]));
        self.picker = None;
    }

    fn remove(&mut self, cx: &Cx, name: &str) {
        let method = if self.custom.iter().any(|n| n == name) { "RemoveCustomItem" } else { "SaveRemovedItem" };
        self.change = cx.call(method, json!([name]));
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &Cx) {
        let t = cx.look;
        const GAP: f32 = 8.0;
        let (n, width) = columns(ui.available_width() - 4.0, 64.0, GAP);
        let (mut remove, mut show) = (None, None);
        let cells = self.grid.len() + 1;
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), cells.div_ceil(n) as f32 * (64.0 + GAP)), Sense::hover());
        let cell = |i: usize| Rect::from_min_size(area.min + vec2(2.0 + (i % n) as f32 * (width + GAP), 2.0 + (i / n) as f32 * (64.0 + GAP)), vec2(width, 62.0));
        for (i, (name, texture)) in self.grid.iter().enumerate() {
            let rect = cell(i);
            ui.painter().rect(rect, 6, t.surface, Stroke::new(2.0, t.ring), StrokeKind::Outside);
            let art = picture(ui, rect, Some(texture));
            caption(ui, &t, rect, &title_case(name), t.muted);
            let hot = ui.rect_contains_pointer(rect);
            for (at, glyph, color, what) in [
                (art.right_top(), CROSS, Color32::from_rgb(0xe7, 0x4c, 0x3c), "Remove"),
                (art.left_top(), icon::CUBE, Color32::from_rgb(0x29, 0x80, 0xb9), "See this item in 3D:"),
            ] {
                let spot = Rect::from_center_size(at + vec2(if what == "Remove" { -3.0 } else { 3.0 }, 3.0), Vec2::splat(14.0));
                let r = ui.interact(spot, ui.scope_id().with((name, what)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{what} {}", title_case(name))));
                if hot || r.has_focus() {
                    ui.painter().rect_filled(spot, 4, color);
                    ui.painter().text(spot.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(if glyph == CROSS { 13.0 } else { 9.0 }), Color32::WHITE);
                }
                if r.clicked() {
                    *(if what == "Remove" { &mut remove } else { &mut show }) = Some(name.clone());
                }
            }
        }
        let rect = cell(self.grid.len());
        let r = ui.interact(rect, ui.scope_id().with("add item"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Add Item"));
        let hot = r.hovered() || r.has_focus();
        ui.painter().rect(rect, 6, t.surface, Stroke::new(2.0, if hot { t.accent } else { t.ring }), StrokeKind::Outside);
        ui.painter().text(rect.center() - vec2(0.0, 8.0), Align2::CENTER_CENTER, icon::PLUS, FontId::proportional(16.0), t.muted);
        caption(ui, &t, rect, "Add Item", t.muted);

        if r.clicked() {
            let asked = self.place.read(cx, "GetPackItemTextureNames", &[]);
            self.picker = Some(Picker { asked, names: vec![], query: String::new(), thumbs: HashMap::new() });
        }
        if let Some(name) = remove {
            self.remove(cx, &name);
        }
        if let Some(name) = show {
            let asked = cx.call("GetItemTexture", json!([self.place.pack, self.place.base, name]));
            self.show = Some(Show { name, asked, building: None, item: None, error: String::new(), start: ui.input(|i| i.time) });
        }
    }

    pub fn dialogs(&mut self, ui: &mut Ui, cx: &Cx, gl: &Gl, saves: &mut Saves) {
        let t = cx.look;
        let mut chosen = None;
        if let Some(p) = &mut self.picker {
            let used = |name: &str| self.grid.iter().any(|g| g.0 == name);
            let close = dialog(ui, &t, "viewer-picker", 560.0, "Add Item to Grid", |ui| {
                Frame::new().inner_margin(11).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if p.asked.is_some() {
                        return waiting(ui, &t);
                    }
                    if !p.names.is_empty() {
                        search(ui, &t, &mut p.query, f32::INFINITY, "Search items...");
                        ui.add_space(11.0);
                    }
                    let query = p.query.trim().to_lowercase();
                    let names: Vec<&String> = p.names.iter().filter(|n| n.to_lowercase().contains(&query)).collect();
                    if names.is_empty() {
                        let text = if query.is_empty() { "No item textures found in this pack." } else { "No matching items found." };
                        ui.vertical_centered(|ui| {
                            ui.add_space(45.0);
                            label(ui, text, 12.75, t.muted);
                            ui.add_space(45.0);
                        });
                        return;
                    }
                    let (n, width) = columns(ui.available_width() - 14.0, 72.0, 6.0);
                    let rows = names.len().div_ceil(n);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let height = ui.ctx().content_rect().height() * 0.6;
                    ScrollArea::vertical().max_height(height).min_scrolled_height(height).show_rows(ui, 62.0, rows, |ui, rows| {
                        for row in rows {
                            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
                            for (k, name) in names.iter().skip(row * n).take(n).enumerate() {
                                let rect = Rect::from_min_size(line.min + vec2(k as f32 * (width + 6.0), 0.0), vec2(width, 62.0));
                                let used = used(name);
                                let r = ui.interact(rect, ui.scope_id().with(name), if used { Sense::hover() } else { Sense::click() });
                                r.widget_info(|| WidgetInfo::selected(Role::Button, !used, used, title_case(name)));
                                let hot = !used && (r.hovered() || r.has_focus());
                                let (fill, edge) = if hot { (t.hover, t.accent) } else { (t.body, t.line) };
                                ui.painter().rect(rect, 8, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
                                let thumb = p.thumbs.entry((*name).clone()).or_insert_with(|| {
                                    self.place.read(cx, "GetPackItemTexture", &[name]).map_or(Thumb::Missing, Thumb::Asked)
                                });
                                picture(ui, rect, if let Thumb::Ready(h) = thumb { Some(h) } else { None });
                                caption(ui, &t, rect, &title_case(name), t.muted);
                                if used {
                                    ui.painter().rect_filled(rect, 8, t.body.gamma_multiply(0.6));
                                    let at = rect.right_top() + vec2(-9.0, 9.0);
                                    ui.painter().circle_filled(at, 7.0, t.accent.gamma_multiply(0.6));
                                    ui.painter().text(at, Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(8.0), Color32::WHITE);
                                } else if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name.as_str()).clicked() {
                                    chosen = Some((*name).clone());
                                }
                            }
                        }
                    });
                });
            });
            if close {
                self.picker = None;
            }
        }
        if let Some(name) = chosen {
            self.add(cx, &name);
        }
        if let Some(s) = &self.show {
            let title = format!("3D: {}", title_case(&s.name));
            let close = dialog(ui, &t, "viewer-item", 560.0, &title, |ui| {
                if !s.error.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(15.0);
                        label(ui, &s.error, 15.0, RED);
                        ui.add_space(15.0);
                    });
                    return;
                }
                let Some(item) = &s.item else { return waiting(ui, &t) };
                let views = [("Front", false, Camera { yaw: 0.0, pitch: 0.0, margin: ITEM_MARGIN }), ("Iso", false, Camera::iso(ITEM_MARGIN)), ("Spin", true, Camera { yaw: 0.0, pitch: 0.0, margin: ITEM_MARGIN })];
                ui.add_space(15.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing = vec2(15.0, 6.0);
                    ui.add_space((ui.available_width() - 3.0 * 160.0 - 2.0 * 15.0) / 2.0);
                    for (name, spins, camera) in views {
                        ui.allocate_ui_with_layout(vec2(160.0, 0.0), Layout::top_down(Align::Center), |ui| {
                            let (rect, _) = ui.allocate_exact_size(Vec2::splat(160.0), Sense::hover());
                            ui.painter().rect(rect, 10, t.hover, Stroke::new(1.0, t.line), StrokeKind::Inside);
                            let step = ((ui.input(|i| i.time) - s.start) * SPIN_FPS) as u32 % SPIN_FRAMES;
                            let size = (160.0 * ui.pixels_per_point()).round() as u32;
                            gl.paint(ui, rect, None, Some(item.scene(spins.then_some(step), camera, size)));
                            label(ui, name, 11.25, t.muted);
                            let text = if spins { format!("{} Save GIF", icon::FILM_STRIP) } else { format!("{} Save PNG", icon::IMAGE) };
                            if button(ui, &t, &text, false).clicked() {
                                let file = format!("{}-{}-{}.{}", safe_name(&self.place.pack), safe_name(&s.name), name.to_lowercase(), if spins { "gif" } else { "png" });
                                let (item, mut frame) = (item.clone(), 0);
                                saves.save(ui.ctx(), gl, &file, spins.then_some(SPIN_FPS), move || {
                                    frame += 1;
                                    (frame <= if spins { SPIN_FRAMES } else { 1 }).then(|| item.scene(spins.then_some(frame - 1), camera, 256))
                                });
                            }
                        });
                    }
                });
                ui.add_space(15.0);
                ui.ctx().request_repaint_after(Duration::from_secs_f64(1.0 / SPIN_FPS));
            });
            if close {
                self.show = None;
            }
        }
    }
}

fn waiting(ui: &mut Ui, t: &Look) {
    ui.vertical_centered(|ui| {
        ui.add_space(45.0);
        ui.add(Spinner::new().size(32.0).color(t.accent));
        ui.add_space(45.0);
    });
}

/// An item's sprite in the upper middle of its cell.
fn picture(ui: &Ui, cell: Rect, texture: Option<&TextureHandle>) -> Rect {
    let rect = Rect::from_center_size(cell.center_top() + vec2(0.0, 24.0), Vec2::splat(36.0));
    if let Some(texture) = texture {
        ui.painter().image(texture.id(), rect, ALL, Color32::WHITE);
    }
    rect
}

fn caption(ui: &Ui, t: &Look, cell: Rect, text: &str, color: Color32) {
    let mut job = text::LayoutJob::simple_singleline(text.into(), FontId::proportional(8.5), color);
    job.wrap = text::TextWrapping::truncate_at_width(cell.width() - 6.0);
    let galley = ui.painter().layout_job(job);
    let at = pos2(cell.center().x - galley.size().x / 2.0, cell.bottom() - 6.0 - galley.size().y);
    ui.painter().galley(at, galley, t.muted);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_well_and_make_safe_files() {
        assert_eq!(title_case("diamond_sword"), "Diamond Sword");
        assert_eq!(safe_name("§aMy Pack/..x"), "_aMy_Pack_..x");
    }
}

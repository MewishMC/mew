//! Pack Check: says why a Bedrock pack is not working and saves a fixed copy.
use crate::{PORTER, backend::*, cx::*, look::*};
use eframe::egui::*;
use egui_phosphor::fill as icon;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc::{Receiver, channel}},
};

const TYPES: &[&str] = &["mcpack", "zip", "mcaddon"];
const ORANGE: Color32 = Color32::from_rgb(0xf0, 0xa0, 0x20);

#[derive(PartialEq)]
enum Source {
    File(PathBuf),
    Installed(String),
}

struct Pack {
    name: String,
    dir: String,
    icon: Option<TextureHandle>,
}

type Thumbs = Receiver<(usize, ColorImage)>;

#[derive(Default)]
pub struct Page {
    listing: Option<Reply>,
    packs: Vec<Pack>,
    thumbs: Option<Thumbs>,
    source: Option<Source>,
    file_name: String,
    checking: Option<Reply>,
    result: Option<Value>,
    icon: Option<TextureHandle>,
    icon_thumb: Option<Thumbs>,
    fixing: Option<Reply>,
    fixed: Option<Value>,
}

impl Page {
    fn busy(&self) -> bool {
        self.checking.is_some() || self.fixing.is_some()
    }

    fn check_file(&mut self, cx: &mut Cx, path: PathBuf) {
        if self.busy() {
            return;
        }
        if has_type(&path, &["rar"]) {
            cx.popup(Kind::Warning, "Unzip it first", "Pack Check reads .mcpack and .zip files. Extract the .rar and drop the pack that comes out.");
            return;
        }
        let name = file_name(&path);
        let reply = cx.call("CheckBedrockPack", json!([file(&path), name]));
        self.begin(name, Source::File(path), reply);
    }

    fn check_installed(&mut self, cx: &Cx, i: usize) {
        if self.busy() {
            return;
        }
        let Pack { name, dir, .. } = &self.packs[i];
        let (name, dir) = (name.clone(), dir.clone());
        let reply = cx.call("CheckInstalledBedrockPack", json!([dir]));
        self.begin(name, Source::Installed(dir), reply);
    }

    fn begin(&mut self, name: String, source: Source, reply: Option<Reply>) {
        self.file_name = name;
        self.source = Some(source);
        (self.result, self.icon, self.icon_thumb, self.fixed) = (None, None, None, None);
        self.checking = reply;
    }

    fn fix(&mut self, cx: &Cx) {
        self.fixed = None;
        self.fixing = match &self.source {
            Some(Source::File(path)) => cx.call("FixBedrockPack", json!([file(path), file_name(path)])),
            Some(Source::Installed(dir)) => cx.call("FixInstalledBedrockPack", json!([dir])),
            None => None,
        };
    }

    fn poll(&mut self, cx: &mut Cx) {
        if cx.entered {
            self.listing = cx.call("GetPackListWithInfo", json!([]));
        }
        if let Some(outcome) = ready(&mut self.listing) {
            let list = outcome.unwrap_or_default();
            let mut icons = vec![];
            self.packs = items(&list).iter().map(|p| {
                icons.push(text(p, "iconURI").to_owned());
                Pack { name: text(p, "name").into(), dir: text(p, "dirName").into(), icon: None }
            }).collect();
            self.thumbs = Some(thumbs(&cx.ctx, icons, 52));
        }
        for (i, image) in self.thumbs.iter().flat_map(Receiver::try_iter) {
            self.packs[i].icon = Some(cx.ctx.load_texture("pack-icon", image, TextureOptions::LINEAR));
        }
        for (_, image) in self.icon_thumb.iter().flat_map(Receiver::try_iter) {
            self.icon = Some(cx.ctx.load_texture("checked-icon", image, TextureOptions::LINEAR));
        }
        match ready(&mut self.checking) {
            Some(Ok(mut v)) => {
                let uri = v["icon"].take().as_str().unwrap_or_default().to_owned();
                self.icon_thumb = Some(thumbs(&cx.ctx, vec![uri], 104));
                self.result = Some(v);
            }
            Some(Err(e)) => cx.popup(Kind::Error, "Could not read the pack", error_text(e)),
            None => {}
        }
        match ready(&mut self.fixing) {
            Some(Ok(v)) => self.fixed = Some(v),
            Some(Err(e)) => cx.popup(Kind::Error, "Could not fix the pack", error_text(e)),
            None => {}
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.poll(cx);
        let t = cx.look;
        let area = ui.available_rect_before_wrap();
        let size = vec2((area.width() - 30.0).min(1080.0), area.height() - 37.0);
        let shell = Rect::from_center_size(area.center(), size);
        ui.scope_builder(UiBuilder::new().max_rect(shell), |ui| {
            panel(ui, &t, size.x, Margin::ZERO, |ui| {
                ui.set_min_height(size.y);
                ui.spacing_mut().item_spacing.y = 0.0;
                strip(ui, &t, &format!("{}  Pack Check", icon::CLIPBOARD_TEXT));
                let inner = Rect::from_min_max(pos2(shell.left() + 22.0, ui.cursor().top() + 15.0), shell.max - vec2(22.0, 22.0));
                let mut ui = ui.new_child(UiBuilder::new().max_rect(inner));
                label(&mut ui, "Drop a Bedrock pack to see why it is not working. MEW reads it here on your computer, and your file is never changed.", 12.0, t.muted);
                let body = inner.with_min_y(ui.min_rect().bottom() + 15.0);
                let split = body.left() + 262.0;
                self.left(&mut ui.new_child(UiBuilder::new().max_rect(body.with_max_x(split))), cx);
                self.right(&mut ui.new_child(UiBuilder::new().max_rect(body.with_min_x(split + 15.0))), cx);
            });
        });
        if cx.go.is_some_and(|p| p != cx.page) {
            // The list is read again on the next visit, so its icons need not stay in memory.
            self.packs.clear();
            self.thumbs = None;
        }
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if let Some(path) = self.drop_area(ui, &t) {
            self.check_file(cx, path);
        }
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), Sense::hover());
        spaced(ui, pos2(head.left() + 3.0, head.bottom() - 14.0), "OR CHECK ONE YOU HAVE INSTALLED", bold(9.9), t.muted, 0.6);
        if self.packs.is_empty() {
            if self.listing.is_none() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(3.0);
                    label(ui, "No installed packs found.", 11.1, t.muted);
                });
            }
            return;
        }
        let mut picked = None;
        ScrollArea::vertical().id_salt("packs").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (i, p) in self.packs.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
                let active = matches!(&self.source, Some(Source::Installed(d)) if *d == p.dir);
                r.widget_info(|| WidgetInfo::selected(Role::Button, true, active, &p.name));
                if r.gained_focus() {
                    r.scroll_to_me(None);
                }
                if ui.is_rect_visible(rect) {
                    let hot = r.hovered() || r.has_focus();
                    let color = if active { t.accent_light } else if hot { t.text2 } else { t.muted };
                    if active {
                        ui.painter().rect(rect, 8, t.accent_soft, Stroke::new(1.0, accent_border(&t)), StrokeKind::Inside);
                    } else if hot {
                        ui.painter().rect_filled(rect, 8, t.hover);
                    }
                    let at = Rect::from_center_size(rect.left_center() + vec2(20.75, 0.0), Vec2::splat(26.0));
                    pack_icon(ui, &t, at, 6, p.icon.as_ref());
                    let name = fit(ui, &p.name, FontId::proportional(11.7), color, rect.right() - at.right() - 14.5);
                    ui.painter().galley(pos2(at.right() + 7.5, rect.center().y - name.size().y / 2.0), name, color);
                }
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    picked = Some(i);
                }
            }
        });
        if let Some(i) = picked {
            self.check_installed(cx, i);
        }
    }

    fn drop_area(&self, ui: &mut Ui, t: &Look) -> Option<PathBuf> {
        let (rect, zone) = ui.allocate_exact_size(vec2(ui.available_width(), 108.0), Sense::click());
        let hot = zone.hovered() || zone.has_focus() || ui.input(|i| !i.raw.hovered_files.is_empty());
        ui.painter().rect_filled(rect, 8, t.input);
        if hot {
            ui.painter().rect_filled(rect, 8, t.accent_soft);
        }
        let r = rect.shrink(1.0);
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        ui.painter().extend(Shape::dashed_line(&corners, Stroke::new(2.0, if hot { t.accent } else { t.strong }), 7.0, 5.0));
        let mid = rect.center();
        let checking = self.checking.is_some();
        let main = if checking { format!("Reading {}...", self.file_name) } else { "Drop a .mcpack here".into() };
        let line = fit(ui, &main, FontId::proportional(11.7), t.text2, rect.width() - 26.0);
        let top = if checking { mid.y + 5.0 } else { mid.y - 5.0 };
        ui.painter().galley(pos2(mid.x - line.size().x / 2.0, top), line, t.text2);
        if checking {
            Spinner::new().size(20.0).color(t.accent).paint_at(ui, Rect::from_center_size(mid - vec2(0.0, 12.0), Vec2::splat(20.0)));
        } else {
            ui.painter().text(mid - vec2(0.0, 21.0), Align2::CENTER_CENTER, icon::CLOUD_ARROW_UP, FontId::proportional(24.0), t.accent);
            ui.painter().text(mid + vec2(0.0, 24.0), Align2::CENTER_CENTER, "or click to browse", FontId::proportional(10.5), t.muted);
        }
        zone.widget_info(|| WidgetInfo::labeled(Role::Button, true, &main));
        if zone.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            return rfd::FileDialog::new().add_filter("Supported files", TYPES).add_filter("All files", &["*"]).pick_file();
        }
        // Any file is taken: a .rar gets its own message and anything else is reported as not a pack.
        ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()))
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let rect = ui.max_rect();
        ui.painter().rect(rect, 12, t.input, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect.shrink(1.0)));
        ScrollArea::vertical().id_salt("report").auto_shrink(false).show(&mut ui, |ui| {
            Frame::new().inner_margin(Margin { left: 16, right: 16, top: 15, bottom: 15 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if self.checking.is_some() {
                    blank(ui, rect.height(), 55.0, |ui| {
                        ui.add(Spinner::new().size(30.0).color(t.muted));
                        ui.add_space(7.5);
                        label(ui, "Reading the pack...", 12.75, t.muted);
                    });
                } else if self.result.is_some() {
                    self.report(ui, cx);
                } else {
                    blank(ui, rect.height(), 95.0, |ui| {
                        ui.label(RichText::new(icon::CLIPBOARD_TEXT).size(32.0).color(t.muted));
                        ui.add_space(5.0);
                        label(ui, "Pick a pack to see why it is not working.", 12.75, t.muted);
                        ui.add_space(7.5);
                        ui.set_max_width(320.0);
                        label(ui, "Nothing is uploaded anywhere. The pack is read on this computer.", 10.8, t.muted);
                    });
                }
            });
        });
    }

    fn report(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let Some(result) = &self.result else { return };
        header(ui, &t, result, self.icon.as_ref());
        ui.add_space(12.0);
        label(ui, &summary(result), 12.3, t.text2);
        ui.add_space(12.0);
        for (i, it) in items(&result["issues"]).iter().enumerate() {
            if i > 0 {
                ui.add_space(7.5);
            }
            issue(ui, &t, it);
        }
        let mut fix = false;
        if result["kind"] == "java" {
            ui.add_space(15.0);
            if button(ui, &t, &format!("{}  Open Pack Porter", icon::ARROW_RIGHT), true).clicked() {
                cx.go = Some(PORTER);
            }
        } else if result["fixable"].as_u64() > Some(0) {
            ui.add_space(15.0);
            ui.add_enabled_ui(self.fixing.is_none(), |ui| {
                if self.fixing.is_some() {
                    let r = button(ui, &t, "      Fixing...", true);
                    let at = Rect::from_center_size(r.rect.left_center() + vec2(18.0, 0.0), Vec2::splat(11.0));
                    Spinner::new().color(Color32::WHITE).paint_at(ui, at);
                } else {
                    fix = button(ui, &t, &format!("{}  Fix and save a copy", icon::WRENCH), true).clicked();
                }
            });
            ui.add_space(7.0);
            label(ui, "Fix makes the changes listed above, saves a new .mcpack to your output folder, and leaves the pack you dropped alone.", 10.5, t.muted);
        }
        if let Some(fixed) = &self.fixed {
            ui.add_space(15.0);
            done(ui, cx, fixed);
        }
        if fix {
            self.fix(cx);
        }
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn items(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn error_text(e: String) -> String {
    if e.is_empty() { "Something went wrong.".into() } else { e }
}

fn accent_border(t: &Look) -> Color32 {
    if t.dark { t.accent_dark } else { t.accent.gamma_multiply(0.5) }
}

/// Decodes pack icons off the UI thread into squares of at most `side` pixels, so the full images are never kept.
fn thumbs(ctx: &Context, uris: Vec<String>, side: u32) -> Thumbs {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for (i, uri) in uris.into_iter().enumerate() {
            let Some(image) = data_uri(&uri).and_then(|d| thumb(&d, side)) else { continue };
            if tx.send((i, image)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    rx
}

fn thumb(data: &[u8], side: u32) -> Option<ColorImage> {
    let img = image::load_from_memory(data).ok()?;
    let (w, h) = (img.width(), img.height());
    let least = w.min(h);
    let mut square = img.crop_imm((w - least) / 2, (h - least) / 2, least, least);
    if least > side {
        square = square.thumbnail_exact(side, side);
    }
    let n = square.width() as usize;
    Some(ColorImage::from_rgba_unmultiplied([n, n], &square.into_rgba8()))
}

fn pack_icon(ui: &Ui, t: &Look, rect: Rect, radius: u8, image: Option<&TextureHandle>) {
    match image {
        Some(tex) => {
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().add(epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex.id(), uv));
        }
        None => {
            ui.painter().rect_filled(rect, radius, t.hover);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::PACKAGE, FontId::proportional(12.0), t.muted);
        }
    }
    ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, t.line), StrokeKind::Inside);
}

/// One line of text, cut off with an ellipsis at `width`.
fn fit(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

/// A filled label around one line of text.
fn chip(ui: &mut Ui, galley: Arc<Galley>, pad: Vec2, radius: u8, fill: Color32, edge: Stroke, name: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::hover());
    ui.painter().rect(rect, radius, fill, edge, StrokeKind::Inside);
    ui.painter().galley(rect.min + pad, galley, Color32::PLACEHOLDER);
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
    r
}

/// The centred message shown while there is no report.
fn blank(ui: &mut Ui, room: f32, height: f32, body: impl FnOnce(&mut Ui)) {
    ui.add_space(((room - height) / 2.0 - 15.0).max(0.0));
    ui.vertical_centered(body);
}

/// The checked pack's icon, name, facts and verdict.
fn header(parent: &mut Ui, t: &Look, r: &Value, image: Option<&TextureHandle>) {
    let good = r["kind"] == "ok" && r["clean"] == true;
    let color = if good { GREEN } else { RED };
    let badge_text = badge(r);
    let ui = &mut *parent;
    let badge = fit(ui, &badge_text, bold(10.2), color, f32::INFINITY);
    let width = ui.available_width();
    let badge_size = badge.size() + vec2(16.5, 4.5);
    let info = (width - 52.0 - badge_size.x - 22.5).max(40.0);

    let files = r["files"].as_u64().unwrap_or(0);
    let mut facts = vec![
        text(r, "fileName").to_owned(),
        format!("{files} file{}", if files == 1 { "" } else { "s" }),
        size_text(r["size"].as_u64().unwrap_or(0)),
    ];
    if !text(r, "version").is_empty() {
        facts.push(format!("pack v{}", text(r, "version")));
    }
    if !text(r, "minEngine").is_empty() {
        facts.push(format!("needs {}+", text(r, "minEngine")));
    }
    // The facts are placed by hand because the block is centred on the icon, however many lines it needs.
    let name = fit(ui, text(r, "name"), bold(14.25), t.text, info);
    let (mut x, mut y) = (0.0, name.size().y + 3.0);
    let mut places = vec![];
    let mut height = y;
    for (i, fact) in facts.iter().enumerate() {
        let size = fit(ui, fact, FontId::proportional(10.5), t.muted, if i == 0 { info.min(220.0) } else { info }).size();
        if x > 0.0 && x + size.x > info {
            (x, y) = (0.0, height + 2.25);
        }
        places.push(Rect::from_min_size(pos2(x, y), size));
        height = y + size.y;
        x += size.x + 9.0;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(width, height.max(52.0)), Sense::hover());
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
    pack_icon(&ui, t, Rect::from_center_size(rect.left_center() + vec2(26.0, 0.0), Vec2::splat(52.0)), 8, image);
    let start = pos2(rect.left() + 63.25, rect.center().y - height / 2.0);
    let line = |s: &str, font, color| Label::new(RichText::new(s).font(font).color(color)).truncate();
    ui.put(Rect::from_min_size(start, vec2(name.size().x + 1.0, name.size().y)), line(text(r, "name"), bold(14.25), t.text));
    for (i, (fact, place)) in facts.iter().zip(places).enumerate() {
        let place = place.translate(start.to_vec2());
        let label = line(fact, FontId::proportional(10.5), t.muted);
        if i == 0 {
            ui.put(place.with_max_x(place.right() + 1.0), label.show_tooltip_when_elided(false)).on_hover_text(fact);
        } else {
            ui.put(place.with_max_x(place.right() + 1.0), label);
        }
    }
    let at = Rect::from_center_size(rect.right_center() - vec2(badge_size.x / 2.0, 0.0), badge_size);
    let mut ui = ui.new_child(UiBuilder::new().max_rect(at));
    chip(&mut ui, badge, vec2(8.25, 2.25), 9, color.gamma_multiply(0.12), Stroke::new(1.0, color.gamma_multiply(0.45)), &badge_text);
    ui.painter().hline(rect.x_range(), rect.bottom() + 13.5, Stroke::new(1.0, t.line));
    parent.add_space(14.5);
}

fn issue(ui: &mut Ui, t: &Look, it: &Value) {
    let level = text(it, "level");
    let (glyph, color, edge) = match level {
        "error" => (icon::X_CIRCLE, RED, RED),
        "warn" => (icon::WARNING, ORANGE, ORANGE),
        _ => (icon::INFO, t.muted, t.strong),
    };
    let back = ui.painter().add(Shape::Noop);
    let card = Frame::new().inner_margin(Margin { left: 13, right: 10, top: 9, bottom: 9 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.label(RichText::new(glyph).size(14.0).color(color));
            });
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let count = it["count"].as_u64().unwrap_or(0).to_string();
                    let pill = (count != "0" && count != "1").then(|| fit(ui, &count, bold(9.6), t.muted, f32::INFINITY));
                    let room = pill.as_ref().map_or(0.0, |p| p.size().x + 18.0);
                    ui.scope(|ui| {
                        ui.set_max_width(ui.available_width() - room);
                        heading(ui, text(it, "title"), 12.0, t.text);
                    });
                    if let Some(p) = pill {
                        ui.add_space(6.0);
                        chip(ui, p, vec2(6.0, 0.3), 7, t.input, Stroke::NONE, &count);
                    }
                });
                ui.add_space(2.25);
                label(ui, text(it, "detail"), 11.25, t.muted);
                if it["fixable"] == true {
                    ui.add_space(3.75);
                    let mut job = text::LayoutJob::default();
                    job.append("Fix:", 0.0, TextFormat::simple(bold(10.8), t.accent_light));
                    job.append(&format!(" {}", text(it, "fixNote")), 0.0, TextFormat::simple(FontId::proportional(10.8), t.accent_light));
                    ui.add(Label::new(job).wrap());
                } else if level != "info" {
                    ui.add_space(3.75);
                    label(ui, "Fix cannot change this one for you.", 10.5, t.muted);
                }
                let paths = items(&it["paths"]);
                if !paths.is_empty() {
                    ui.add_space(5.25);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(3.75);
                        ui.spacing_mut().interact_size.y = 0.0;
                        for p in paths.iter().filter_map(Value::as_str) {
                            let line = fit(ui, p, FontId::monospace(9.9), t.muted, ui.max_rect().width() - 11.0);
                            chip(ui, line, vec2(5.25, 1.5), 4, t.input, Stroke::NONE, p).on_hover_text(p);
                        }
                    });
                }
            });
        });
    });
    let rect = card.response.rect;
    let inner = CornerRadius { nw: 5, sw: 5, ne: 8, se: 8 };
    ui.painter().set(back, Shape::Vec(vec![
        Shape::rect_filled(rect.with_max_x(rect.left() + 20.0), 8, edge),
        Shape::rect_filled(rect.with_min_x(rect.left() + 3.0), inner, t.hover),
    ]));
}

/// The "Fixed copy saved" panel.
fn done(ui: &mut Ui, cx: &Cx, fixed: &Value) {
    let t = cx.look;
    let frame = Frame::new().fill(t.accent_soft).stroke(Stroke::new(1.0, accent_border(&t))).corner_radius(10);
    frame.inner_margin(Margin { left: 13, right: 13, top: 12, bottom: 12 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        heading(ui, &format!("{}  Fixed copy saved", icon::CHECK_CIRCLE), 12.3, t.accent_light);
        ui.add_space(4.5);
        let path = text(fixed, "outputPath");
        let mut job = text::LayoutJob::simple(path.into(), FontId::proportional(10.2), t.muted, f32::INFINITY);
        job.wrap.break_anywhere = true;
        ui.add(Label::new(job).wrap());

        let sub = |ui: &mut Ui, title: &str| {
            ui.add_space(9.75);
            let mut job = text::LayoutJob::default();
            job.append(&title.to_uppercase(), 0.0, TextFormat { extra_letter_spacing: 0.6, ..TextFormat::simple(bold(9.9), t.text2) });
            ui.label(job);
            ui.add_space(4.0);
        };
        let bullet = |ui: &mut Ui, line: &str| {
            ui.horizontal_top(|ui| {
                ui.add_space(5.0);
                ui.label(RichText::new("•").size(11.1).color(t.muted));
                ui.add_space(7.0);
                label(ui, line, 11.1, t.muted);
            });
            ui.add_space(2.0);
        };
        sub(ui, "What the fix did");
        for change in items(&fixed["changes"]) {
            bullet(ui, change.as_str().unwrap_or_default());
        }
        sub(ui, "What is left");
        if fixed["clean"] == true {
            label(ui, "Nothing. The fixed pack is clean.", 11.1, GREEN);
        } else {
            for it in items(&fixed["left"]) {
                bullet(ui, text(it, "title"));
            }
        }
        ui.add_space(11.25);
        let open = button(ui, &t, &format!("{}  Open output folder", icon::FOLDER_OPEN), false).clicked();
        if let Some(dir) = Path::new(path).parent().filter(|_| open) {
            drop(cx.call("OpenFolder", json!([dir.to_string_lossy()])));
        }
    });
}

fn size_text(n: u64) -> String {
    // Rounded before formatting because {:.1} takes ties to even and the current app rounds them up.
    let round = |x: f64, unit: f64| (x * unit).round() / unit;
    let kb = n as f64 / 1024.0;
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.1} KB", round(kb, 10.0)),
        _ => format!("{:.2} MB", round(kb / 1024.0, 100.0)),
    }
}

fn levels(r: &Value, level: &str) -> usize {
    items(&r["issues"]).iter().filter(|i| i["level"] == level).count()
}

fn badge(r: &Value) -> String {
    match text(r, "kind") {
        "broken" => return "Not a pack".into(),
        "java" => return "Java pack".into(),
        "bundle" => return "Several packs".into(),
        _ if r["clean"] == true => return "Looks fine".into(),
        _ => {}
    }
    let n = levels(r, "error") + levels(r, "warn");
    let s = if n == 1 { "" } else { "s" };
    if r["fixable"].as_u64() > Some(0) { format!("{n} thing{s} to fix") } else { format!("{n} problem{s}") }
}

fn summary(r: &Value) -> String {
    match (text(r, "kind"), levels(r, "error")) {
        ("java", _) => "Bedrock cannot read a Java pack. Port it first, then check the .mcpack that comes out.".into(),
        ("bundle", _) => "Unzip it once, then drop the single pack you want to check.".into(),
        ("broken", _) => "MEW could not read this file at all.".into(),
        _ if r["clean"] == true => "Nothing wrong that we can find.".into(),
        (_, 1) => "One problem stops the pack from working.".into(),
        (_, 0) => "The pack should load. The rest is worth knowing about.".into(),
        (_, n) => format!("{n} problems stop the pack from working."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(levels: &[&str], fixable: u32) -> Value {
        let issues: Vec<_> = levels.iter().map(|l| json!({ "level": l })).collect();
        json!({ "kind": "ok", "clean": levels.iter().all(|l| *l == "info"), "fixable": fixable, "issues": issues })
    }

    #[test]
    fn verdicts_match_the_current_app() {
        for (r, b, s) in [
            (json!({ "kind": "broken" }), "Not a pack", "MEW could not read this file at all."),
            (report(&["info"], 1), "Looks fine", "Nothing wrong that we can find."),
            (report(&["error", "info"], 0), "1 problem", "One problem stops the pack from working."),
            (report(&["error", "error", "warn"], 0), "3 problems", "2 problems stop the pack from working."),
            (report(&["warn"], 1), "1 thing to fix", "The pack should load. The rest is worth knowing about."),
            (report(&["error", "warn"], 2), "2 things to fix", "One problem stops the pack from working."),
        ] {
            assert_eq!((badge(&r).as_str(), summary(&r).as_str()), (b, s));
        }
    }

    #[test]
    fn sizes_round_like_the_current_app() {
        assert_eq!([0, 1023, 1280, 1_048_576].map(size_text), ["0 B", "1023 B", "1.3 KB", "1.00 MB"]);
    }

    #[test]
    fn thumbs_are_square_and_small() {
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbaImage::new(200, 120).write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert_eq!(thumb(png.get_ref(), 52).unwrap().size(), [52, 52]);
        assert_eq!(thumb(png.get_ref(), 500).unwrap().size(), [120, 120]);
        assert!(thumb(b"not an image", 52).is_none());
    }
}

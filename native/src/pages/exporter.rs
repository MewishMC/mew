//! Pack export panel: the native version of PackExporter.vue.
//!
//! Embedding: keep an `exporter::Page` (it has `Default`), set `page.show = true` to open it, and call
//! `page.ui(ui, cx)` every frame. It draws its own dimmed overlay, and nothing while `show` is false.
//! - prop `show`: the `show` field. Every opening clears the selection and reloads the pack list.
//! - prop `active`: left out, PackExporter.vue never reads it.
//! - emit `close`: `ui` returns true in the frame the user closes the panel. It has set `show` to false by then.
use crate::{icon, backend::*, cx::*, look::*, pages::{recolor::Icons, settings::rule}};
use eframe::egui::*;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

#[derive(Default)]
pub struct Page {
    pub show: bool,
    /// Everything about the open panel, dropped when it closes.
    open: Option<Open>,
    /// An export that was still running when the panel closed.
    exporting: Option<Reply>,
}

#[derive(Default)]
struct Open {
    asked: Option<Reply>,
    path: String,
    found: bool,
    /// Folder name and description.
    packs: Vec<(String, String)>,
    icons: Icons,
    /// Folder names, in the order they were picked.
    selected: Vec<String>,
    picking: Option<Receiver<Option<PathBuf>>>,
    setting: Option<(PathBuf, Option<Reply>)>,
    exporting: Option<Reply>,
    asked_folder: Option<Reply>,
    /// The files written by the last export.
    written: String,
    error: String,
    /// Height of everything but the pack list, as last drawn.
    chrome: f32,
}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let mut closed = false;
        if self.show {
            let open = self.open.get_or_insert_with(|| Open {
                asked: cx.call("GetInstalledPacksDetailed", json!([])),
                exporting: self.exporting.take(),
                ..Default::default()
            });
            open.update(cx);
            closed = open.panel(ui, cx);
            self.show = !closed;
        }
        if !self.show {
            if let Some(open) = self.open.take() {
                self.exporting = open.exporting;
            }
        }
        closed
    }
}

impl Open {
    fn update(&mut self, cx: &mut Cx) {
        self.icons.poll(&cx.ctx);
        if let Some(outcome) = ready(&mut self.asked) {
            let mut info = outcome.unwrap_or_default();
            self.path = info["path"].as_str().unwrap_or_default().into();
            self.found = info["found"] == true;
            let mut icons = vec![];
            let Value::Array(list) = info["packs"].take() else {
                self.packs.clear();
                return;
            };
            self.packs = list.iter().map(|p| {
                let text = |k: &str| p[k].as_str().unwrap_or_default().to_owned();
                icons.push((text("name"), text("icon")));
                (text("name"), text("description"))
            }).collect();
            self.icons.load(&cx.ctx, icons, 40.0);
        }
        match self.picking.as_ref().map(Receiver::try_recv) {
            Some(Ok(Some(dir))) => {
                let reply = cx.call("SetResourcePacksPath", json!([dir.to_string_lossy()]));
                (self.picking, self.setting) = (None, Some((dir, reply)));
            }
            Some(Ok(None) | Err(TryRecvError::Disconnected)) => self.picking = None,
            _ => {}
        }
        if let Some((dir, reply)) = &mut self.setting {
            match ready(reply) {
                Some(Ok(_)) => {
                    // The helper has saved it; this gives the window's own copy of the settings the same value.
                    cx.save(&[("resourcePacksPath", dir.to_string_lossy().into_owned().into())]);
                    self.setting = None;
                    self.asked = cx.call("GetInstalledPacksDetailed", json!([]));
                }
                Some(Err(e)) => {
                    self.setting = None;
                    cx.error(e);
                }
                None => {}
            }
        }
        match ready(&mut self.exporting) {
            Some(Ok(files)) => self.written = files.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            Some(Err(e)) => self.error = e,
            None => {}
        }
        if let Some(Ok(Value::String(dir))) = ready(&mut self.asked_folder) {
            if !dir.is_empty() {
                drop(cx.call("OpenFolder", json!([dir])));
            }
        }
    }

    fn reset(&mut self) {
        self.written.clear();
        self.error.clear();
    }

    /// Returns true when the user closes the panel.
    fn panel(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let t = cx.look;
        let screen = ui.ctx().content_rect();
        let width = (screen.width() - 30.0).min(460.0);
        let mut close = false;
        let frame = Frame::new().fill(t.surface).stroke(Stroke::new(1.0, t.line)).corner_radius(12);
        let modal = Modal::new(ui.scope_id().with("export")).backdrop_color(Color32::from_black_alpha(140)).frame(frame).show(&cx.ctx.clone(), |ui| {
            t.glass_behind(ui, 12);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            let padded = |x: i8, y: i8| Frame::new().inner_margin(Margin::symmetric(x, y));
            padded(19, 13).show(ui, |ui| {
                Sides::new().show(
                    ui,
                    |ui| subhead(ui, &format!("{}  Export Pack", icon::FILE_EXPORT), 15.0, t.accent),
                    |ui| {
                        let (rect, r) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close"));
                        let color = if r.hovered() || r.has_focus() { t.text } else { t.muted };
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "×", FontId::proportional(24.0), color);
                        close |= r.on_hover_cursor(CursorIcon::PointingHand).clicked();
                    },
                );
            });
            rule(ui, &t);
            let list = padded(19, 15).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                self.body(ui, cx, screen.height() * 0.82 - self.chrome)
            }).inner;
            rule(ui, &t);
            padded(19, 15).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                close |= self.buttons(ui, cx);
            });
            if !self.written.is_empty() {
                Frame::new().inner_margin(Margin { left: 19, right: 19, top: 0, bottom: 15 }).show(ui, |ui| {
                    let mut job = text::LayoutJob::default();
                    let plain = TextFormat { font_id: FontId::proportional(12.0), color: GREEN, ..Default::default() };
                    job.append(&format!("{} Exported {} pack(s) to ", icon::CIRCLE_CHECK, self.selected.len()), 0.0, plain);
                    job.append(&self.written, 0.0, TextFormat { font_id: FontId::monospace(12.0), color: t.accent, ..Default::default() });
                    job.wrap.break_anywhere = true;
                    ui.add(Label::new(job).wrap());
                });
            }
            if !self.error.is_empty() {
                Frame::new().inner_margin(Margin { left: 19, right: 19, top: 0, bottom: 15 }).show(ui, |ui| label(ui, &self.error, 12.0, RED));
            }
            list
        });
        let chrome = modal.response.rect.height() - modal.inner;
        if (chrome - self.chrome).abs() > 0.5 {
            self.chrome = chrome;
            ui.ctx().request_repaint();
        }
        close || modal.backdrop_response.clicked()
    }

    /// The folder's packs, or what to do without a folder. Returns the height of the scrolling list.
    fn body(&mut self, ui: &mut Ui, cx: &mut Cx, room: f32) -> f32 {
        let t = cx.look;
        if self.asked.is_some() && !self.found {
            ui.vertical_centered(|ui| ui.add(Spinner::new().size(18.0).color(t.accent)));
            return 0.0;
        }
        if !self.found {
            label(ui, "Couldn't find Minecraft's resource packs folder.", 13.0, t.text2);
            path_box(ui, &t, if self.path.is_empty() { "No path detected" } else { &self.path });
            let busy = self.picking.is_some();
            let choose = ui.add_enabled_ui(!busy, |ui| button(ui, &t, if busy { "Opening..." } else { "Choose Folder" }, true)).inner;
            if choose.clicked() {
                let (tx, rx) = channel();
                let ctx = cx.ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(rfd::FileDialog::new().set_title("Select Output Directory").pick_folder());
                    ctx.request_repaint();
                });
                self.picking = Some(rx);
            }
            return 0.0;
        }
        path_box(ui, &t, &self.path);
        let count = format!("{} pack(s)", self.packs.len());
        Sides::new().height(18.0).show(
            ui,
            |ui| label(ui, &count, 12.0, t.text2),
            |ui| {
                if !self.selected.is_empty() && ui.add(Button::new(RichText::new("UNSELECT ALL").size(13.0).color(t.text)).frame(false)).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.selected.clear();
                    self.reset();
                }
            },
        );
        if self.packs.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(22.0);
                label(ui, "No packs found.", 13.0, t.muted);
                ui.add_space(22.0);
            });
            return 0.0;
        }
        let mut toggled = None;
        let list = ScrollArea::vertical().max_height(room.max(80.0)).show(ui, |ui| {
            let width = ui.available_width() - 4.0;
            for (name, description) in &self.packs {
                let on = self.selected.contains(name);
                if pack_card(ui, &t, width, name, description, &self.icons, on).clicked() {
                    toggled = Some(name.clone());
                }
            }
        });
        if let Some(name) = toggled {
            self.reset();
            match self.selected.iter().position(|s| *s == name) {
                Some(i) => _ = self.selected.remove(i),
                None => self.selected.push(name),
            }
        }
        list.inner_rect.height()
    }

    /// Returns true when Close is clicked.
    fn buttons(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let t = cx.look;
        let count = self.selected.len();
        let busy = self.exporting.is_some();
        let (mut close, mut export) = (false, false);
        let export_text = if busy { format!("{} Exporting...", icon::CIRCLE_NOTCH) } else { format!("{} Export .mcpack", icon::DOWNLOAD) };
        if count > 0 {
            Sides::new().shrink_left().show(
                ui,
                |ui| label(ui, &format!("{} {count} selected", icon::CIRCLE_CHECK), 11.3, t.text2),
                |ui| {
                    export = ui.add_enabled_ui(!busy, |ui| button(ui, &t, &export_text, true)).inner.clicked();
                    close = button(ui, &t, "Close", false).clicked();
                },
            );
        } else {
            ui.horizontal(|ui| {
                close = button(ui, &t, "Close", false).clicked();
                ui.add_enabled_ui(false, |ui| button(ui, &t, &export_text, true));
            });
        }
        if export {
            self.reset();
            self.exporting = cx.call("ExportInstalledPacks", json!([self.selected]));
        }
        if !self.written.is_empty() && button(ui, &t, &format!("{} Open Folder", icon::FOLDER_OPEN), true).clicked() {
            self.asked_folder = cx.call("GetExportOutputDir", json!([]));
        }
        close
    }
}

fn path_box(ui: &mut Ui, t: &Look, path: &str) {
    Frame::new().fill(t.input).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        label(ui, path, 11.3, t.muted);
    });
}

fn pack_card(ui: &mut Ui, t: &Look, width: f32, name: &str, description: &str, icons: &Icons, on: bool) -> Response {
    let rect = panel(ui, t, width, Margin::symmetric(13, 11), |ui| {
        let text = [t.coded(name, semi(12.0), t.text), t.coded(description, FontId::proportional(10.5), t.muted)].into_iter().filter(|j| !j.text.is_empty()).map(|mut job| {
            job.wrap.max_width = ui.available_width() - 51.0;
            ui.painter().layout_job(job)
        }).collect::<Vec<_>>();
        let height = text.iter().map(|g| g.size().y + 2.0).sum::<f32>() - 2.0;
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height.max(40.0)), Sense::hover());
        let face = Rect::from_center_size(area.left_center() + vec2(20.0, 0.0), Vec2::splat(40.0));
        let p = ui.painter();
        if !icons.paint(p, name, face, 4) {
            p.rect_filled(face, 4, t.hover3);
        }
        if on {
            p.rect_filled(face, 4, Color32::from_black_alpha(128));
            // Drawn, because none of the loaded fonts has a plain check mark.
            let c = face.center();
            p.line(vec![c + vec2(-6.0, 0.5), c + vec2(-2.0, 4.5), c + vec2(6.0, -5.0)], Stroke::new(2.5, t.accent));
        }
        let mut at = pos2(face.right() + 11.0, area.center().y - height / 2.0);
        for galley in text {
            let y = galley.size().y + 2.0;
            p.galley(at, galley, t.text);
            at.y += y;
        }
    }).response.rect;
    let r = ui.interact(rect, ui.scope_id().with(("pack", name)), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, t.coded(name, semi(12.0), t.text).text));
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 7, Stroke::new(2.0, t.accent), StrokeKind::Inside);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

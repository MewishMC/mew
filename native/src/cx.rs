//! What every page shares: settings, the look, the helper, popups and the one running job.
use crate::{icon, backend::*, look::*, settings::Settings};
use eframe::egui::{self, *};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::mpsc::Sender};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Success,
    Error,
    Warning,
    Info,
}

pub struct Popup {
    title: String,
    text: String,
    kind: Kind,
    /// Set for a question: this label confirms it, and the page finds the token in `Cx::confirmed`.
    ask: Option<(String, String)>,
    /// Set for a note that needs no answer: when it closes by itself.
    until: Option<f64>,
}

pub struct Cx {
    pub ctx: Context,
    pub settings: Settings,
    pub appearance: Appearance,
    pub look: Look,
    pub helper: Helper,
    discord: Sender<(String, String)>,
    pub job: Progress,
    pub page: &'static str,
    /// True for the first frame after switching pages.
    pub entered: bool,
    pub go: Option<&'static str>,
    pub events: Vec<(String, Value)>,
    pub confirmed: Option<String>,
    /// The texture source the Pack Editor should open, set by its pack picker.
    pub edit: Option<Value>,
    /// The installed pack the Pack Viewer should open, set when the editor closes.
    pub view_pack: Option<String>,
    popups: Vec<Popup>,
}

impl Cx {
    pub fn new(ctx: &Context, settings: Settings, appearance: Appearance, look: Look, page: &'static str) -> Self {
        Self {
            ctx: ctx.clone(), settings, appearance, look, helper: Helper::new(ctx), discord: crate::discord::start(), job: Progress::default(), page, entered: true,
            go: None, events: vec![], confirmed: None, edit: None, view_pack: None, popups: vec![],
        }
    }

    pub fn call(&self, method: &str, args: Value) -> Option<Reply> {
        Some(self.helper.call(method, args))
    }

    pub fn popup(&mut self, kind: Kind, title: &str, text: impl Into<String>) {
        self.popups.push(Popup { title: title.into(), text: text.into(), kind, ask: None, until: None });
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.popup(Kind::Error, "Error", text);
    }

    pub fn ask(&mut self, title: &str, text: &str, button: &str, token: impl Into<String>) {
        let ask = Some((button.into(), token.into()));
        self.popups.push(Popup { title: title.into(), text: text.into(), kind: Kind::Warning, ask, until: None });
    }

    /// A success note without a button, gone after a moment.
    pub fn note(&mut self, title: &str, text: &str) {
        let until = Some(self.ctx.input(|i| i.time) + 1.5);
        self.popups.push(Popup { title: title.into(), text: text.into(), kind: Kind::Success, ask: None, until });
    }

    pub fn save(&mut self, changes: &[(&str, Value)]) {
        match self.settings.set(changes) {
            Ok(()) => self.helper.settings_changed(),
            Err(e) => self.error(format!("Your settings could not be saved: {e}")),
        }
    }

    pub fn save_appearance(&mut self) {
        if let Err(e) = self.appearance.save() {
            self.error(format!("Your appearance settings could not be saved: {e}"));
        }
    }

    pub fn discord(&self, details: &str, state: &str) {
        let _ = self.discord.send((details.into(), state.into()));
    }

    /// Collects events and finishes the job. Runs once per frame, before the page.
    pub fn tick(&mut self) {
        self.events = self.helper.tick();
        // The answer is taken before the events: they were sent first, so none can be missed.
        let outcome = ready(&mut self.job.reply);
        while let Some((name, data)) = self.job.backend.as_ref().and_then(Backend::event) {
            if name == "progress" {
                self.job.update(&data);
            } else {
                self.events.push((name, data));
            }
        }
        let now = self.ctx.input(|i| i.time);
        self.job.finished = None;
        if let Some(outcome) = outcome {
            let crashed = self.job.backend.take().is_some_and(|b| !b.alive());
            if crashed {
                clear_temp();
            }
            self.job.done = true;
            self.job.hide_at = Some(now + 4.0);
            let multi = self.job.source == crate::MULTI;
            match &outcome {
                Ok(_) => {
                    if self.job.icon != "warning" {
                        self.job.percent = 100.0;
                        self.job.completed = self.job.total;
                        self.job.icon = "success".into();
                    }
                    if multi && self.page == crate::MULTI {
                        let warned = self.job.icon == "warning";
                        let (kind, title) = if warned { (Kind::Warning, "Cancelled") } else { (Kind::Success, "All Done!") };
                        self.popup(kind, title, self.job.message.clone());
                    }
                }
                Err(e) => {
                    let (cancelled, message) = (self.job.cancelled || e == "cancelled", self.job.message.clone());
                    let icon = std::mem::take(&mut self.job.icon);
                    self.job.clear();
                    if !cancelled {
                        // The last progress line of a batch says more than its error.
                        self.error(if multi && !crashed && icon == "error" { message } else { e.clone() });
                    } else if icon == "warning" && self.page == crate::MULTI {
                        self.popup(Kind::Warning, "Cancelled", message);
                    }
                }
            }
            self.job.finished = Some(outcome);
        } else if let Some(at) = self.job.hide_at {
            if now >= at {
                self.job.clear();
            } else {
                self.ctx.request_repaint_after_secs((at - now) as f32);
                if self.job.fresh(now) {
                    self.ctx.request_repaint_after_secs((at - now) as f32 - 2.5);
                }
            }
        }
    }

    pub fn show_popups(&mut self) {
        self.confirmed = None;
        let Some(p) = self.popups.last() else { return };
        let t = self.look;
        let mut close = p.until.is_some_and(|at| {
            let left = at - self.ctx.input(|i| i.time);
            self.ctx.request_repaint_after_secs(left.max(0.0) as f32);
            left <= 0.0
        });
        let frame = Frame::new().fill(if t.dark { t.input } else { t.surface }).stroke(Stroke::new(2.0, t.ring)).corner_radius(8)
            .inner_margin(Margin { left: 23, right: 23, top: 37, bottom: 19 });
        let modal = Modal::new(Id::unique("popup")).frame(frame).backdrop_color(Color32::from_black_alpha(102)).show(&self.ctx, |ui| {
            t.glass_behind(ui, 8);
            ui.set_width(430.0);
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                popup_icon(ui, p.kind);
                ui.add_space(22.0);
                heading(ui, &p.title, 16.5, t.accent);
                ui.add_space(14.0);
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| para(ui, &p.text, 14.25, t.text2, 1.5));
                ui.add_space(if p.until.is_some() { 4.0 } else { 14.0 });
            });
            if p.until.is_some() {
                return;
            }
            let ok = p.ask.as_ref().map_or("OK", |a| &a.0);
            // Buttons are measured first so the pair can be centred.
            let width = ui.data(|d| d.get_temp::<f32>(Id::unique("popup-buttons"))).unwrap_or(60.0);
            let pad = vec2(21.0, 6.75);
            let row = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                ui.add_space((ui.available_width() - width) / 2.0);
                let start = ui.cursor().left();
                let confirm = button_in(ui, &t, ok, true, 12.75, pad, None).clicked();
                let cancel = p.ask.is_some().then(|| button_in(ui, &t, "Cancel", false, 12.75, pad, None));
                let enter = ui.input(|i| i.key_pressed(Key::Enter)) && !cancel.as_ref().is_some_and(|c| c.has_focus());
                if confirm || enter {
                    self.confirmed = p.ask.as_ref().map(|a| a.1.clone());
                    close = true;
                }
                if cancel.is_some_and(|c| c.clicked()) {
                    close = true;
                }
                ui.min_rect().right() - start
            });
            ui.data_mut(|d| d.insert_temp(Id::unique("popup-buttons"), row.inner));
        });
        if close || modal.should_close() {
            self.popups.pop();
            self.ctx.request_repaint();
        }
    }
}

/// The dialog's round mark, drawn as SweetAlert draws it.
fn popup_icon(ui: &mut Ui, kind: Kind) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(75.0), Sense::hover());
    let (p, c) = (ui.painter(), rect.center());
    let (ring, color) = match kind {
        Kind::Success => (Color32::from_rgba_unmultiplied(0xa5, 0xdc, 0x86, 77), Color32::from_rgb(0xa5, 0xdc, 0x86)),
        Kind::Error => (Color32::from_rgb(0xf2, 0x74, 0x74), Color32::from_rgb(0xf2, 0x74, 0x74)),
        Kind::Warning => (Color32::from_rgb(0xfa, 0xce, 0xa8), Color32::from_rgb(0xf8, 0xbb, 0x86)),
        Kind::Info => (Color32::from_rgb(0x9d, 0xe0, 0xf6), Color32::from_rgb(0x3f, 0xc3, 0xee)),
    };
    p.circle_stroke(c, 35.5, Stroke::new(4.0, ring));
    let pen = Stroke::new(4.7, color);
    match kind {
        Kind::Success => _ = p.line(vec![c + vec2(-22.0, 2.0), c + vec2(-8.0, 16.0), c + vec2(22.0, -14.0)], pen),
        Kind::Error => {
            p.line_segment([c - vec2(15.5, 15.5), c + vec2(15.5, 15.5)], pen);
            p.line_segment([c + vec2(-15.5, 15.5), c + vec2(15.5, -15.5)], pen);
        }
        Kind::Warning => {
            p.line_segment([c - vec2(0.0, 20.0), c + vec2(0.0, 6.0)], pen);
            p.circle_filled(c + vec2(0.0, 17.0), 3.2, color);
        }
        Kind::Info => {
            p.circle_filled(c - vec2(0.0, 17.0), 3.2, color);
            p.line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 20.0)], pen);
        }
    }
}

/// The one heavy task that can run at a time, in its own helper so its memory is freed afterwards.
#[derive(Default)]
pub struct Progress {
    pub source: &'static str,
    backend: Option<Backend>,
    reply: Option<Reply>,
    pub title: String,
    pub message: String,
    icon: String,
    pub percent: f32,
    pub total: u64,
    pub completed: u64,
    pub packs: Vec<(String, bool)>,
    pub done: bool,
    pub dismissed: bool,
    cancelled: bool,
    hide_at: Option<f64>,
    /// The result, during the one frame it arrives in.
    pub finished: Option<Outcome>,
}

impl Progress {
    pub fn running(&self) -> bool {
        self.reply.is_some()
    }

    pub fn active(&self) -> bool {
        self.running() || self.hide_at.is_some()
    }

    pub fn failed(&self) -> bool {
        matches!(self.icon.as_str(), "error" | "warning")
    }

    pub fn status(&self) -> String {
        if self.done && self.icon == "warning" {
            return self.message.clone();
        }
        [self.title.as_str(), self.message.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(": ")
    }

    /// Cancel was pressed, but the batch has not stopped yet.
    pub fn cancelled(&self) -> bool {
        self.cancelled
    }

    /// Just finished: its page still shows the result for a moment.
    pub fn fresh(&self, now: f64) -> bool {
        self.hide_at.is_some_and(|at| at - now > 2.5)
    }

    /// Keeps the source, so a page can tell that a failed job was its own.
    fn clear(&mut self) {
        *self = Self { source: self.source, ..Self::default() };
    }

    fn update(&mut self, data: &Value) {
        let text = |k: &str| data[k].as_str().unwrap_or_default().to_owned();
        (self.title, self.message, self.icon) = (text("title"), text("message"), text("icon"));
        let (total, completed) = (data["total"].as_u64().unwrap_or(0), data["completed"].as_u64().unwrap_or(0));
        if completed > 0 {
            self.completed = completed;
        }
        if total > 0 {
            self.total = total;
            self.percent = (completed as f32 / total as f32 * 100.0).round();
        }
        let file = text("fileName");
        if matches!(self.icon.as_str(), "done" | "fail") && !file.is_empty() {
            let ok = self.icon == "done";
            match self.packs.iter_mut().find(|p| p.0 == file) {
                Some(p) => p.1 = ok,
                None => self.packs.push((file, ok)),
            }
        }
    }
}

impl Cx {
    pub fn start_job(&mut self, source: &'static str, status: &str, method: &str, args: Value) -> bool {
        if self.job.running() {
            self.error("another porting operation is in progress. Please wait for it to finish.");
            return false;
        }
        match Backend::start("job", &self.ctx) {
            Ok(backend) => {
                let reply = Some(backend.call(method, args));
                self.job = Progress { source, backend: Some(backend), reply, message: status.into(), ..Default::default() };
                true
            }
            Err(e) => {
                self.error(e);
                false
            }
        }
    }

    pub fn cancel_job(&mut self) {
        if self.job.source == crate::MULTI {
            // Lets the pack being written finish, then stops.
            self.job.cancelled = true;
            if let Some(b) = &self.job.backend {
                drop(b.call("CancelPortFolder", json!([])));
            }
        } else {
            self.job.clear();
            clear_temp();
        }
    }
}

/// Deletes the half-done work of a stopped helper; the next batch would port the packs left in there.
pub fn clear_temp() {
    let _ = std::fs::remove_dir_all(crate::settings::data_dir().join("temp"));
}

/// A dashed area to drop a file on or click to browse.
pub fn drop_zone(ui: &mut Ui, t: &Look, hint: &str, types: &[&str], height: f32) -> Option<PathBuf> {
    drop_area(ui, t, hint, types, height, |ui, rect| {
        let (p, mid) = (ui.painter(), rect.center());
        upload_arrow(p, mid - vec2(0.0, 23.0), 28.0, t.accent);
        p.text(mid + vec2(0.0, 6.0), Align2::CENTER_CENTER, hint, FontId::proportional(12.0), t.text2);
        p.text(mid + vec2(0.0, 29.0), Align2::CENTER_CENTER, "or click to browse", FontId::proportional(10.8), t.muted);
    })
}

/// `drop_zone` with other contents.
pub fn drop_area(ui: &mut Ui, t: &Look, name: &str, types: &[&str], height: f32, contents: impl FnOnce(&mut Ui, Rect)) -> Option<PathBuf> {
    let (rect, zone) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let hot = zone.hovered() || zone.has_focus() || ui.input(|i| !i.raw.hovered_files.is_empty());
    if hot {
        ui.painter().rect_filled(rect, 8, t.glow);
    }
    ui.painter().extend(dashes(rect, if hot { t.accent } else { t.strong }));
    contents(ui, rect);
    zone.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if zone.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        return pick(types);
    }
    dropped(ui, types)
}

pub fn pick(types: &[&str]) -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("Supported files", types).pick_file()
}

/// A file of one of these types dropped on the window in this frame.
pub fn dropped(ui: &Ui, types: &[&str]) -> Option<PathBuf> {
    ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).find(|p| has_type(p, types)))
}

pub fn has_type(path: &std::path::Path, types: &[&str]) -> bool {
    types.contains(&path.extension().unwrap_or_default().to_string_lossy().to_lowercase().as_str())
}

pub fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A link box that starts by itself on paste, or on Enter.
pub fn link_box(ui: &mut Ui, link: &mut String, hint: &str) -> Option<String> {
    let (fill, idle, active) = (ui.visuals().extreme_bg_color, ui.visuals().widgets.inactive.bg_stroke, ui.visuals().selection.stroke);
    let back = ui.painter().add(Shape::Noop);
    let row = Frame::new().inner_margin(Margin::symmetric(13, 2)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            ui.label(RichText::new(icon::LINK).size(12.0).weak());
            let edit = TextEdit::singleline(link).hint_text(hint).font(FontId::proportional(13.0)).frame(Frame::new().inner_margin(Margin::symmetric(0, 9)));
            ui.add(edit.desired_width(f32::INFINITY))
        }).inner
    });
    let edit = row.inner;
    let edge = if edit.has_focus() { active } else { idle };
    ui.painter().set(back, epaint::RectShape::new(row.response.rect, 4, fill, edge, StrokeKind::Inside));
    let pasted = edit.has_focus() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
    let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let trimmed = link.trim();
    ((pasted || entered) && !trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_tracks_packs_and_percent() {
        let mut p = Progress::default();
        p.update(&json!({ "title": "Done", "message": "a", "icon": "done", "fileName": "a.zip", "total": 4, "completed": 1 }));
        p.update(&json!({ "title": "Failed", "message": "b", "icon": "fail", "fileName": "b.zip", "total": 4, "completed": 2 }));
        p.update(&json!({ "title": "Failed", "message": "a", "icon": "fail", "fileName": "a.zip", "total": 0, "completed": 0 }));
        assert_eq!((p.percent, p.total, p.completed), (50.0, 4, 2));
        assert_eq!(p.packs, [("a.zip".to_owned(), false), ("b.zip".to_owned(), false)]);
    }

    #[test]
    fn a_pasted_link_starts_once() {
        let (ctx, mut link, mut started) = (Context::default(), String::new(), vec![]);
        for step in 0..7 {
            let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 100.0))), focused: true, ..Default::default() };
            let at = pos2(200.0, 20.0);
            match step {
                1 => raw.events.push(egui::Event::PointerMoved(at)),
                2 | 3 => raw.events.push(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: step == 2, modifiers: Modifiers::NONE }),
                4 => raw.events.push(egui::Event::Paste(" https://x.y/z ".into())),
                _ => {}
            }
            ctx.run_ui(raw, |ui| started.extend(link_box(ui, &mut link, "hint"))).textures_delta.clear();
        }
        assert_eq!(started, ["https://x.y/z"]);
    }
}

//! Controls of the Pack Viewer: rows that wrap around their middle, square icon buttons, and saving pictures.
use super::{viewer_gif, viewer_gl::{Gl, Scene}, viewer_list::background};
use crate::{cx::*, look::*};
use eframe::egui::*;
use image::{ImageFormat, RgbaImage};
use std::{path::PathBuf, sync::mpsc::{Receiver, TryRecvError}};

/// The icon font's own cross is a filled box.
pub const CROSS: &str = "×";
pub const RED_SOFT: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);

pub enum Part<'a> {
    Button { text: String, on: bool, enabled: bool, tip: &'a str },
    Select { width: f32, now: &'a str, options: Vec<(String, String)>, name: &'a str },
    Label(String),
    Line,
}

pub fn choice_button(text: impl Into<String>, on: bool, tip: &str) -> Part<'_> {
    Part::Button { text: text.into(), on, enabled: true, tip }
}

/// Lays parts out in centred rows. Returns what belongs to the used one, and the value picked in it.
pub fn flow<A: Copy>(ui: &mut Ui, t: &Look, parts: &[(Part, A)]) -> Option<(A, String)> {
    const GAP: f32 = 5.25;
    let widths: Vec<f32> = parts.iter().map(|(p, _)| {
        let text = |s: String, font| ui.painter().layout_no_wrap(s, font, t.text).size().x;
        match p {
            Part::Button { text: s, .. } => text(s.to_uppercase(), semi(12.75)) + 26.5 + 0.3825 * s.chars().count() as f32,
            Part::Select { width, .. } => *width,
            Part::Label(s) => text(s.clone(), FontId::proportional(11.25)),
            Part::Line => 5.0,
        }
    }).collect();
    let (room, mut picked, mut from) = (ui.available_width(), None, 0);
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    while from < parts.len() {
        let (mut to, mut width) = (from + 1, widths[from]);
        // A label stays on the same row as what it names.
        let needs = |i: usize| widths[i] + if matches!(parts[i].0, Part::Label(_)) { GAP + widths.get(i + 1).unwrap_or(&0.0) } else { 0.0 };
        while to < parts.len() && width + GAP + needs(to) <= room {
            width += GAP + widths[to];
            to += 1;
        }
        ui.horizontal(|ui| {
            ui.set_min_height(33.6);
            ui.add_space(((room - width) / 2.0).max(0.0));
            for (i, (part, act)) in parts.iter().enumerate().take(to).skip(from) {
                match part {
                    Part::Button { text, on, enabled, tip } => {
                        let r = ui.add_enabled_ui(*enabled, |ui| button_font(ui, t, text, *on, semi(12.75), vec2(11.25, 5.25), None)).inner;
                        let words = text.trim_matches(|c: char| !c.is_ascii()).trim();
                        let name = if words.is_empty() { tip } else { words };
                        r.widget_info(|| WidgetInfo::selected(Role::Button, *enabled, *on, name));
                        let r = if tip.is_empty() { r } else { r.on_hover_text(*tip) };
                        if r.clicked() {
                            picked = Some((*act, String::new()));
                        }
                    }
                    Part::Select { width, now, options, name } => {
                        let shown = options.iter().find(|o| o.0 == *now).map_or("", |o| &o.1);
                        (ui.spacing_mut().interact_size.y, ui.spacing_mut().button_padding) = (32.0, vec2(9.0, 4.0));
                        let r = ComboBox::from_id_salt((i, *name)).width(*width).truncate()
                            .selected_text(RichText::new(shown).font(semi(11.25))).show_ui(ui, |ui| {
                                for (value, text) in options {
                                    if ui.selectable_label(value == now, text).clicked() {
                                        picked = Some((*act, value.clone()));
                                    }
                                }
                            });
                        r.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{name}: {shown}")));
                        r.response.on_hover_text(*name);
                    }
                    Part::Label(s) => _ = label(ui, s, 11.25, t.dim),
                    Part::Line => {
                        let (rect, _) = ui.allocate_exact_size(vec2(5.0, 18.0), Sense::hover());
                        ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, t.track));
                    }
                }
            }
        });
        from = to;
    }
    picked
}

/// Fill, border and icon colours.
pub type Paint = (Color32, Color32, Color32);

pub fn plain(t: &Look) -> Paint {
    (t.body, t.track, t.text2)
}

pub fn lit(t: &Look, on: bool) -> Paint {
    if on { (t.accent, t.accent_dark, Color32::WHITE) } else { (t.button, t.button_edge, t.button_text) }
}

pub fn icon_button(ui: &mut Ui, rect: Rect, glyph: &str, name: &str, (fill, edge, color): Paint) -> Response {
    let r = ui.interact(rect, ui.scope_id().with(name), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let on = ui.is_enabled();
    r.widget_info(|| WidgetInfo::labeled(Role::Button, on, name));
    let hot = r.hovered() || r.has_focus();
    let fill = if hot { fill.lerp_to_gamma(color, 0.12) } else { fill };
    let edge = if hot { edge.lerp_to_gamma(color, 0.5) } else { edge };
    ui.painter().rect(rect, 4, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(rect.height().min(34.0) * if glyph == CROSS { 0.8 } else { 0.5 }), color);
    r.on_hover_text(name)
}

/// A bordered panel in the middle of the window. Returns true when it should close.
pub fn dialog(ui: &Ui, t: &Look, id: &str, width: f32, title: &str, body: impl FnOnce(&mut Ui)) -> bool {
    let frame = Frame::new().fill(t.body).stroke(Stroke::new(1.0, t.track)).corner_radius(14);
    let mut close = false;
    let width = width.min(ui.ctx().content_rect().width() * 0.9);
    let modal = Modal::new(Id::unique(id)).backdrop_color(Color32::from_black_alpha(178)).frame(frame).show(ui.ctx(), |ui| {
        t.glass_behind(ui, 14);
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (head, _) = ui.allocate_exact_size(vec2(width, 57.0), Sense::hover());
        ui.painter().text(head.left_center() + vec2(15.0, 0.0), Align2::LEFT_CENTER, title, semi(14.25), t.text);
        let at = Rect::from_center_size(head.right_center() - vec2(31.0, 0.0), Vec2::splat(32.0));
        close = icon_button(ui, at, CROSS, "Close", plain(t)).clicked();
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, t.track));
        body(ui);
    });
    close || modal.should_close()
}

/// A file name without anything a path could trip over.
pub fn safe_name(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect()
}

/// Pictures being drawn and written to files.
#[derive(Default)]
pub struct Saves(Vec<Receiver<Result<(), String>>>);

impl Saves {
    /// Asks where to save, then draws and writes there. `fps` makes it a GIF.
    pub fn save(&mut self, ctx: &Context, gl: &Gl, name: &str, fps: Option<f64>, frames: impl FnMut() -> Option<Scene> + Send + 'static) {
        let (kind, types) = if fps.is_some() { ("GIF image", ["gif"]) } else { ("PNG image", ["png"]) };
        let path = rfd::FileDialog::new().set_title("Save render").set_file_name(name).add_filter(kind, &types).save_file();
        if let Some(path) = path {
            let pictures = gl.render(frames);
            self.0.push(background(ctx, move || write(path, pictures, fps)));
        }
    }

    pub fn poll(&mut self, cx: &mut Cx) {
        self.0.retain(|r| match r.try_recv() {
            Ok(Err(e)) => {
                cx.error(e);
                false
            }
            Err(TryRecvError::Empty) => true,
            _ => false,
        });
    }
}

fn write(path: PathBuf, pictures: Receiver<RgbaImage>, fps: Option<f64>) -> Result<(), String> {
    let failed = |e: &dyn std::fmt::Display| format!("The render could not be saved: {e}");
    match fps {
        Some(fps) => {
            let data = viewer_gif::encode(pictures.into_iter(), fps).ok_or_else(|| failed(&"there is nothing to draw"))?;
            std::fs::write(path, data).map_err(|e| failed(&e))
        }
        None => {
            let img = pictures.recv().map_err(|_| failed(&"there is nothing to draw"))?;
            img.save_with_format(path, ImageFormat::Png).map_err(|e| failed(&e))
        }
    }
}

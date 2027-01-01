//! What the Pack Editor shows, and what the mouse and keyboard do in it.
use super::{editor::*, editor_art::*, editor_px::*, editor_save::Op};
use crate::{icon, cx::*, look::*};
use eframe::egui::{self, *};
use std::collections::HashSet;

const TOOLS: [(Tool, &str, &str); 7] = [
    (Tool::Brush, icon::PAINTBRUSH, "Brush (B)"),
    (Tool::Eraser, icon::ERASER, "Eraser (E)"),
    (Tool::Bucket, icon::FILL_DRIP, "Paint Bucket (G)"),
    (Tool::Gradient, icon::BLENDER, "Gradient (L)"),
    (Tool::Wand, icon::WAND_MAGIC_SPARKLES, "Magic Wand (W)"),
    (Tool::Select, icon::VECTOR_SQUARE, "Select (S)"),
    (Tool::Picker, icon::EYE_DROPPER, "Color Picker (I)"),
];
const BLUE: Color32 = Color32::from_rgb(0x4d, 0xa6, 0xff);
const GOLD: Color32 = Color32::from_rgb(0xff, 0xd2, 0x4a);
/// Half the reach of a pasted picture's corner handles, in points.
const HANDLE: f64 = 8.0;
const FULL: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };

/// Pictures and places that only matter while the editor is on screen.
#[derive(Default)]
pub struct ViewState {
    checker: Option<(TextureHandle, [Color32; 2])>,
    /// The selection's number, its tint and its outline.
    sel: Option<(u64, TextureHandle, Vec<[u32; 4]>)>,
    canvas: Option<Rect>,
    scroll_to: Option<Vec2>,
    show_layer: bool,
}

impl ViewState {
    /// Another texture is open now.
    pub fn forget_doc(&mut self) {
        (self.sel, self.canvas, self.scroll_to) = (None, None, None);
    }
}

fn dialog_frame(t: &Look) -> Frame {
    Frame::new().fill(t.surface).stroke(Stroke::new(1.0, t.track)).corner_radius(12).inner_margin(Margin::symmetric(18, 15))
}

fn dialog<R>(cx: &Cx, name: &str, width: f32, body: impl FnOnce(&mut Ui) -> R) -> ModalResponse<R> {
    let modal = Modal::new(Id::unique(name.to_owned())).backdrop_color(Color32::from_black_alpha(128)).frame(dialog_frame(&cx.look));
    modal.show(&cx.ctx, |ui| {
        cx.look.glass_behind(ui, 12);
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 11.0;
        body(ui)
    })
}

/// A question with its own answers. Closing it any other way gives the last one.
pub fn question(cx: &Cx, title: &str, text: &str, answers: &[&str]) -> Option<usize> {
    let t = cx.look;
    let modal = dialog(cx, title, 400.0, |ui| {
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(icon::CIRCLE_EXCLAMATION).size(48.0).color(AMBER));
            heading(ui, title, 16.5, t.accent);
            label(ui, text, 13.5, t.text2);
        });
        answer_buttons(ui, &t, answers)
    });
    let enter = (modal.is_top_modal && cx.ctx.input(|i| i.key_pressed(Key::Enter))).then_some(0);
    modal.inner.or(enter).or(modal.should_close().then_some(answers.len() - 1))
}

/// A centred row of buttons, the first one pink. Returns the one clicked.
fn answer_buttons(ui: &mut Ui, t: &Look, answers: &[&str]) -> Option<usize> {
    let mut picked = None;
    // The row is measured while drawn, so it is centred from the next frame on.
    let id = ui.scope_id().with("answers");
    let width = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - width).max(0.0) / 2.0);
        let start = ui.cursor().left();
        for (i, a) in answers.iter().enumerate() {
            if button(ui, t, a, i == 0).clicked() {
                picked = Some(i);
            }
        }
        let now = ui.min_rect().right() - start;
        if now != width {
            ui.data_mut(|d| d.insert_temp(id, now));
            ui.request_repaint();
        }
    });
    picked
}

/// A word in a column of its own.
fn word(ui: &mut Ui, t: &Look, text: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, text, FontId::proportional(10.8), t.muted);
}

/// The dialog's row of buttons, right-aligned and in reading order. Returns the one clicked.
fn actions(ui: &mut Ui, t: &Look, names: &[&str]) -> Option<usize> {
    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        names.iter().enumerate().rev().filter(|(_, n)| button(ui, t, n, false).clicked()).map(|(i, _)| i).last()
    }).inner
}

fn tool_button(ui: &mut Ui, t: &Look, glyph: &str, name: &str, on: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    let (fill, edge, color) = if on { (t.accent, t.accent_dark, Color32::WHITE) } else { (t.button, t.button_edge, t.button_text) };
    let down = r.is_pointer_button_down_on();
    let face = rect.shrink(2.0);
    let fill = if r.hovered() { fill.lerp_to_gamma(Color32::WHITE, 0.06) } else { fill };
    ui.painter().rect_filled(rect, 4, edge);
    ui.painter().rect_filled(if down { face } else { face.with_max_y(face.max.y - 3.0) }, 2, fill);
    let drop = vec2(0.0, if down { 2.0 } else { 0.0 });
    ui.painter().text(rect.center() + drop, Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), color);
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 4, Stroke::new(2.0, t.accent_light), StrokeKind::Outside);
    }
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name).clicked()
}

/// A slider with a plain track, or a rainbow one for hues.
fn range(ui: &mut Ui, t: &Look, name: &str, v: &mut i32, ends: (i32, i32), [width, track, knob]: [f32; 3], rainbow: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(width, knob + 3.0), Sense::click_and_drag());
    let (lo, hi) = (ends.0 as f32, ends.1 as f32);
    let run = rect.shrink2(vec2(knob / 2.0, 0.0)).x_range();
    let old = *v;
    if let Some(p) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on() || r.clicked()) {
        *v = remap_clamp(p.x, run, lo..=hi).round() as i32;
    } else if r.has_focus() {
        // The arrow keys belong to the slider while it has the focus.
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, ..Default::default() }));
        let step = ui.input(|i| i.num_presses(Key::ArrowRight) as i32 - i.num_presses(Key::ArrowLeft) as i32);
        *v = (*v + step).clamp(ends.0, ends.1);
    }
    let bar = Rect::from_center_size(rect.center(), vec2(width, track));
    if rainbow {
        let mut mesh = Mesh::default();
        for i in 0..=6u32 {
            let (x, color) = (bar.left() + bar.width() * i as f32 / 6.0, hsl(i as f32 * 60.0, 100.0, 50.0));
            mesh.colored_vertex(pos2(x, bar.top()), color);
            mesh.colored_vertex(pos2(x, bar.bottom()), color);
            if i > 0 {
                mesh.add_triangle(i * 2 - 2, i * 2 - 1, i * 2);
                mesh.add_triangle(i * 2 - 1, i * 2, i * 2 + 1);
            }
        }
        ui.painter().add(mesh);
    } else {
        ui.painter().rect_filled(bar, 2, t.track);
    }
    let at = pos2(remap_clamp(*v as f32, lo..=hi, run), rect.center().y);
    ui.painter().circle(at, knob / 2.0 - 1.0, t.accent, Stroke::new(knob / 9.0, if r.has_focus() { t.accent_light } else { t.text }));
    let value = *v as f64;
    r.widget_info(|| WidgetInfo::slider(true, value, name));
    r.on_hover_cursor(CursorIcon::PointingHand);
    *v != old
}

fn number(ui: &mut Ui, v: &mut i32, ends: (i32, i32)) -> bool {
    ui.add_sized([52.0, 20.0], DragValue::new(v).range(ends.0..=ends.1)).changed()
}

impl Session {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> Option<Leave> {
        let t = cx.look;
        self.keys(cx);
        let files: Vec<_> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
        if !files.is_empty() {
            self.drop_files(cx, files);
        }
        self.next_drop(cx);
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        let whole = ui.max_rect();
        t.blur_at(ui, whole);
        let edge = Stroke::new(1.0, t.line);
        let pane = |x, y| Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(x, y));
        let mut leave = None;
        let r = Panel::top("ed-top").frame(pane(15, 0).inner_margin(Margin { left: 15, right: 15, top: 10, bottom: 12 })).show_separator_line(false).show(ui, |ui| leave = self.top(ui, cx));
        ui.painter().hline(r.response.rect.x_range(), r.response.rect.bottom(), edge);
        if !self.docs.is_empty() {
            let r = Panel::top("ed-tabs").frame(pane(12, 5)).show_separator_line(false).show(ui, |ui| self.tabs(ui, cx));
            ui.painter().hline(r.response.rect.x_range(), r.response.rect.bottom(), edge);
        }
        let r = Panel::left("ed-rail").frame(pane(8, 7)).exact_size(52.0).resizable(false).show_separator_line(false);
        let r = r.show(ui, |ui| self.rail(ui, cx));
        ui.painter().vline(r.response.rect.right(), r.response.rect.y_range(), edge);
        let tall = ui.ctx().content_rect().height() * 0.6;
        self.bottom = self.bottom.clamp(120.0, tall.max(120.0));
        let r = Panel::bottom("ed-textures").frame(Frame::new().fill(t.surface)).exact_size(self.bottom).resizable(false).show_separator_line(false);
        r.show(ui, |ui| self.textures(ui, cx));
        let r = Panel::top("ed-options").frame(pane(12, 0).inner_margin(Margin { left: 10, right: 12, top: 7, bottom: 10 })).show_separator_line(false).show(ui, |ui| self.options(ui, &t));
        ui.painter().hline(r.response.rect.x_range(), r.response.rect.bottom(), edge);
        let r = Panel::left("ed-layers").frame(Frame::new().fill(t.chrome)).exact_size(176.0).resizable(false).show_separator_line(false);
        let r = r.show(ui, |ui| self.layers(ui, &t));
        ui.painter().vline(r.response.rect.right(), r.response.rect.y_range(), edge);
        let r = Panel::bottom("ed-status").frame(pane(12, 3)).show_separator_line(false).show(ui, |ui| self.status(ui, &t));
        ui.painter().hline(r.response.rect.x_range(), r.response.rect.top(), edge);
        CentralPanel::no_frame().frame(Frame::new().fill(t.body)).show(ui, |ui| self.stage(ui, cx));
        self.dialogs(cx);

        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            let p = ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::unique("ed-drop")));
            p.rect_filled(whole, 0, t.body.gamma_multiply(0.55));
            let card = Rect::from_center_size(whole.center(), vec2(270.0, 130.0));
            p.rect(card, 12, t.surface, Stroke::new(2.0, t.accent), StrokeKind::Inside);
            p.text(card.center() - vec2(0.0, 18.0), Align2::CENTER_CENTER, icon::IMAGES, FontId::proportional(36.0), t.accent);
            p.text(card.center() + vec2(0.0, 26.0), Align2::CENTER_CENTER, "Drop images here", bold(15.7), t.accent_light);
        }
        leave
    }

    fn top(&mut self, ui: &mut Ui, cx: &mut Cx) -> Option<Leave> {
        let t = cx.look;
        let (mut back, mut export) = (false, false);
        let (undo, redo) = self.art().map_or((false, false), |a| (!a.undo.is_empty(), !a.redo.is_empty()));
        let can_save = self.art().is_some() && !self.busy();
        let row = ui.max_rect().x_range();
        let ((), ()) = Sides::new().height(30.0).show(
            ui,
            |ui| back = button(ui, &t, &format!("{} Back", icon::ARROW_LEFT), false).clicked(),
            |ui| {
                let save = ui.add_enabled_ui(can_save, |ui| button_font(ui, &t, &format!("Save {}", icon::CARET_DOWN), false, bold(12.75), vec2(9.0, 4.5), None)).inner;
                egui::Popup::menu(&save).show(|ui| {
                    ui.set_width(170.0);
                    let mut item = |glyph, text| ui.add(Button::new(RichText::new(format!("{glyph}  {text}")).size(12.0)).frame(false).min_size(vec2(170.0, 27.0))).clicked();
                    if item(icon::PEN, "REPLACE") {
                        self.replace(cx);
                    }
                    if item(icon::COPY, "SAVE AS...") {
                        self.ask_save_as();
                    }
                    export = self.src.upload && item(icon::FILE_EXPORT, "EXPORT PACK...");
                });
                let count = if self.multi && !self.picked.is_empty() { format!("  {}", self.picked.len()) } else { String::new() };
                let multi = button(ui, &t, &format!("{} Multi{count}", icon::OBJECT_GROUP), self.multi);
                if multi.on_hover_text("Multi-select: click textures to select them, then every tool edit copies to the selected ones").clicked() {
                    self.multi = !self.multi;
                    self.picked.clear();
                }
                if !self.src.upload && button(ui, &t, icon::FOLDER_OPEN, false).on_hover_text("Open pack folder in File Explorer").clicked() {
                    self.open_folder(cx);
                }
                let step = |ui: &mut Ui, on, glyph, tip| ui.add_enabled_ui(on, |ui| button(ui, &t, glyph, false).on_hover_text(tip).clicked()).inner;
                if step(ui, redo, icon::ROTATE_RIGHT, "Redo (Ctrl+Y)") {
                    self.undo(true);
                }
                if step(ui, undo, icon::ROTATE_LEFT, "Undo (Ctrl+Z)") {
                    self.undo(false);
                }
            },
        );
        // The title sits between the two sides, as wide as its longer line.
        let gap = Rangef::new(row.min + 90.0, row.max - 330.0);
        let p = ui.painter().with_clip_rect(Rect::from_x_y_ranges(gap, ui.min_rect().y_range()));
        let name = p.layout_no_wrap(tidy(self.src.title()), bold(13.5), t.accent);
        let file = p.layout_no_wrap(self.doc().map(|d| d.tex.rel.clone()).unwrap_or_default(), FontId::proportional(10.5), t.muted);
        let wide = name.size().x.max(file.size().x);
        let at = pos2((gap.center() - wide / 2.0).max(gap.min), ui.min_rect().center().y);
        let one = file.text().is_empty();
        p.galley(at - vec2(0.0, if one { name.size().y / 2.0 } else { 17.0 }), name, t.accent);
        p.galley(at + vec2(0.0, 1.0), file, t.muted);
        if back { Some(Leave::Back) } else { export.then_some(Leave::Export) }
    }

    fn undo(&mut self, redo: bool) {
        self.release_pointer();
        if let Some(art) = self.art() {
            if redo { art.redo() } else { art.undo() }
        }
    }

    fn tabs(&mut self, ui: &mut Ui, cx: &Cx) {
        let t = cx.look;
        let (mut switch, mut close, mut all) = (None, None, false);
        ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| ui.horizontal(|ui| {
            for (i, doc) in self.docs.iter().enumerate() {
                let on = self.cur == Some(i);
                let name = doc.tex.name.strip_suffix(".png").unwrap_or(&doc.tex.name);
                let color = if on { t.accent } else { t.muted };
                let mut job = text::LayoutJob::simple(name.to_uppercase(), FontId::proportional(10.5), color, 200.0);
                job.wrap = text::TextWrapping::truncate_at_width(200.0);
                let galley = ui.painter().layout_job(job);
                let dot = if doc.dirty() { 11.0 } else { 0.0 };
                let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + dot + 34.0, 22.0), Sense::click());
                let edge = if on || r.hovered() { t.accent } else { t.track };
                ui.painter().rect(rect, 4, if on { t.accent_soft } else { t.hover }, Stroke::new(1.0, edge), StrokeKind::Inside);
                ui.painter().galley(rect.left_center() + vec2(8.0, -galley.size().y / 2.0), galley.clone(), color);
                if doc.dirty() {
                    ui.painter().circle_filled(rect.left_center() + vec2(galley.size().x + 15.0, 0.0), 3.5, GOLD);
                }
                let cross = Rect::from_center_size(rect.right_center() - vec2(12.0, 0.0), Vec2::splat(18.0));
                r.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, name));
                let r = r.on_hover_cursor(CursorIcon::PointingHand);
                let r = if doc.dirty() { r.on_hover_text("Unsaved changes") } else { r };
                let x = ui.interact(cross, r.id.with("close"), Sense::click()).on_hover_text("Close");
                x.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Close {name}")));
                ui.painter().text(cross.center(), Align2::CENTER_CENTER, "×", FontId::proportional(14.0), if x.hovered() { RED } else { t.muted });
                if x.clicked() || r.middle_clicked() {
                    close = Some(i);
                } else if r.clicked() {
                    switch = Some(i);
                }
            }
            let text = RichText::new("× CLOSE ALL").size(9.7).color(t.muted);
            all = ui.add(Button::new(text).fill(t.hover).stroke(Stroke::new(1.0, t.track))).on_hover_text("Close all tabs").clicked();
        }));
        if let Some(i) = switch {
            self.switch(cx, i);
        }
        if let Some(i) = close {
            self.close(cx, i);
        }
        if all {
            (0..self.docs.len()).for_each(|i| self.close(cx, i));
        }
    }

    fn rail(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let sep = |ui: &mut Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(36.0, 8.0), Sense::hover());
            ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.line));
        };
        ScrollArea::vertical().scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.5;
            for (tool, glyph, name) in TOOLS {
                if tool_button(ui, &t, glyph, name, self.tool == tool) {
                    self.tool = tool;
                }
            }
            sep(ui);
            if tool_button(ui, &t, icon::EXPAND, "Resize", self.tool == Tool::Resize) && let Some(a) = self.art() {
                self.dialog = Some(Dialog::Resize { w: a.w(), h: a.h(), lock: true });
                self.tool = Tool::Resize;
            }
            if tool_button(ui, &t, icon::PALETTE, "Adjust Color (Ctrl+Shift+U)", false) {
                self.open_adjust();
            }
            if tool_button(ui, &t, icon::FILTER, "Sepia (Ctrl+Shift+I)", false) {
                self.sepia(cx);
            }
            sep(ui);
            if tool_button(ui, &t, icon::CROSSHAIRS, "Mark center pixel (C)", false) && let Some(a) = self.art() {
                a.mark_centre();
            }
            self.colors.ui(ui, &t);
            if self.art().is_some_and(|a| a.now.sel.is_some()) && tool_button(ui, &t, icon::SCISSORS, "Clear selection (Esc)", false) {
                self.art().unwrap().deselect();
            }
        });
    }

    fn options(&mut self, ui: &mut Ui, t: &Look) {
        let room = ui.available_width();
        // In a narrow window the sliders shrink, so the zoom buttons keep their place.
        let big = [((room - 365.0) / 2.0).clamp(50.0, 130.0), 5.0, 13.0];
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            let say = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).size(10.8).color(t.dim));
            let slide = |ui: &mut Ui, name: &str, v: &mut i32, ends, unit: &str| {
                say(ui, name);
                range(ui, t, name, v, ends, big, false);
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 16.0), Sense::hover());
                ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, format!("{v}{unit}"), bold(10.8), t.text2);
                ui.add_space(9.0);
            };
            match self.tool {
                Tool::Brush => slide(ui, "Brush", &mut self.brush, (1, 120), "px"),
                Tool::Eraser => slide(ui, "Eraser", &mut self.brush, (1, 120), "px"),
                Tool::Wand | Tool::Bucket => slide(ui, "Tolerance", &mut self.tolerance, (0, 100), ""),
                Tool::Gradient => {
                    say(ui, "Gradient");
                    let name = |radial| if radial { "Radial" } else { "Linear" };
                    ComboBox::from_id_salt("ed-gradient").width(80.0).selected_text(name(self.radial)).show_ui(ui, |ui| {
                        for radial in [false, true] {
                            ui.selectable_value(&mut self.radial, radial, name(radial));
                        }
                    });
                    ui.add_space(9.0);
                }
                Tool::Select => {
                    let text = RichText::new("Selection active — edits apply only inside it").size(10.8).color(t.dim);
                    ui.scope(|ui| {
                        ui.set_max_width((room - 310.0).max(60.0));
                        ui.add(Label::new(text).truncate());
                    });
                }
                _ => {}
            }
            slide(ui, "Opacity", &mut self.opacity, (0, 100), "%");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let zoom = self.doc().map_or(1.0, |d| d.zoom);
                let more = button(ui, t, "+", false).on_hover_text("Zoom in").clicked();
                let fit = button(ui, t, &format!("{:.0}%", zoom * 100.0), false).on_hover_text("Fit to window").clicked();
                let less = button(ui, t, "−", false).on_hover_text("Zoom out").clicked();
                if let Some(doc) = self.doc() {
                    doc.fit |= fit;
                    doc.zoom = (zoom * if more { 1.25 } else if less { 0.8 } else { 1.0 }).clamp(0.05, 64.0);
                }
            });
        });
    }

    fn layers(&mut self, ui: &mut Ui, t: &Look) {
        let head = Frame::new().inner_margin(Margin { left: 7, right: 9, top: 3, bottom: 7 }).show(ui, |ui| Sides::new().show(
            ui,
            |ui| subhead(ui, "Layers", 10.8, t.text2),
            |ui| {
                let glyph = if self.layers_open { icon::CHEVRON_LEFT } else { icon::CHEVRON_RIGHT };
                if button(ui, t, glyph, false).on_hover_text("Toggle layers").clicked() {
                    self.layers_open = !self.layers_open;
                }
            },
        ));
        ui.painter().hline(ui.max_rect().x_range(), head.response.rect.bottom(), Stroke::new(1.0, t.line));
        let show = std::mem::take(&mut self.view_state.show_layer);
        let open = self.layers_open;
        let Some(art) = self.art().filter(|_| open) else { return };
        let buttons = Panel::bottom("ed-layer-actions").frame(Frame::new().inner_margin(6)).show_separator_line(true);
        let mut moved = false;
        buttons.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(3.0);
            let (i, n) = (art.index(), art.now.layers.len());
            let (row, _) = ui.allocate_exact_size(vec2(160.0, 57.0), Sense::hover());
            let mut place = 0;
            // Two rows, because seven buttons are wider than the panel.
            let mut act = |on, glyph: &str, tip| {
                let at = row.min + vec2((place % 4) as f32 * 39.0, (place / 4) as f32 * 30.0);
                place += 1;
                let mut ui = ui.new_child(UiBuilder::new().id_salt(tip).max_rect(Rect::from_min_size(at, vec2(36.0, 27.0))));
                ui.add_enabled_ui(on, |ui| button(ui, t, glyph, false).on_hover_text(tip).clicked()).inner
            };
            if act(true, "+", "New layer (+)") {
                art.add_layer(None, None);
            }
            if act(n > 1, "−", "Delete layer") {
                art.delete_layer();
            }
            if act(true, icon::COPY, "Duplicate layer") {
                art.duplicate_layer();
            }
            if act(i + 1 < n, icon::CHEVRON_UP, "Move layer up") {
                art.move_layer(true);
                moved = true;
            }
            if act(i > 0, icon::CHEVRON_DOWN, "Move layer down") {
                art.move_layer(false);
                moved = true;
            }
            if act(i > 0, icon::COMPRESS, "Merge down onto layer below") {
                art.merge_down();
            }
            if act(n > 1, icon::LAYER_GROUP, "Flatten image") {
                art.flatten();
            }
        });
        let mut changed = false;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| Frame::new().inner_margin(5).show(ui, |ui| {
            let mut pick = None;
            for l in art.now.layers.iter_mut().rev() {
                let on = l.id == art.now.active;
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 51.0), Sense::click());
                r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &l.name));
                let edge = if on { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.track) };
                ui.painter().rect(rect, 6, t.hover, edge, StrokeKind::Inside);
                if on && show {
                    ui.scroll_to_rect(rect, None);
                }
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    pick = Some(l.id);
                }
                let mut ui = ui.new_child(UiBuilder::new().id_salt(l.id).max_rect(rect.shrink2(vec2(6.0, 4.0))));
                ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
                ui.horizontal(|ui| {
                    let (glyph, color) = if l.visible { (icon::EYE, t.text2) } else { (icon::EYE_SLASH, t.muted) };
                    let eye = ui.add(Button::new(RichText::new(glyph).size(12.0).color(color)).frame(false));
                    eye.widget_info(|| WidgetInfo::selected(Role::Button, true, l.visible, "Toggle visibility"));
                    if eye.on_hover_text("Toggle visibility").clicked() {
                        l.visible = !l.visible;
                        changed = true;
                    }
                    ui.add(Label::new(RichText::new(&l.name).size(10.2).color(t.text2)).truncate().selectable(false).sense(Sense::hover()));
                });
                ui.horizontal(|ui| {
                    ui.style_mut().override_font_id = Some(FontId::proportional(9.3));
                    ui.spacing_mut().interact_size.y = 16.0;
                    ui.spacing_mut().button_padding = vec2(3.0, 1.0);
                    ui.spacing_mut().icon_width = 9.0;
                    let now = BLENDS.iter().find(|b| b.0 == l.blend).unwrap().1;
                    let list = ComboBox::from_id_salt("blend").width(70.0).height(300.0).truncate().selected_text(now);
                    let list = list.show_ui(ui, |ui| BLENDS.map(|(b, name)| changed |= ui.selectable_value(&mut l.blend, b, name).changed()));
                    list.response.on_hover_text("Blend mode");
                    let mut v = l.opacity as i32;
                    let width = (ui.available_width() - 32.0).max(20.0);
                    if range(ui, t, "Opacity", &mut v, (0, 100), [width, 3.0, 9.0], false) {
                        l.opacity = v as u8;
                        changed = true;
                    }
                    ui.label(RichText::new(format!("{v}%")).font(bold(9.0)).color(t.muted));
                });
            }
            if let Some(id) = pick {
                art.now.active = id;
            }
        }));
        if changed {
            art.refresh();
        }
        self.view_state.show_layer = moved;
    }

    fn status(&mut self, ui: &mut Ui, t: &Look) {
        let mut parts: Vec<(String, Color32)> = vec![];
        let floating = self.float.is_some();
        if let Some(doc) = self.doc() {
            let dirty = doc.dirty();
            if let Some(art) = &mut doc.art {
                parts.push((format!("{} × {}px", art.w(), art.h()), t.dim));
                if doc.tex.size > 0 {
                    parts.push((format!("{:.1} KB", doc.tex.size as f64 / 1024.0), t.dim));
                }
                parts.push((art.layer().name.clone(), t.text2));
                if art.now.sel.is_some() {
                    parts.push(("selection on".into(), BLUE));
                }
            }
            if dirty {
                parts.push(("● modified".into(), GOLD));
            }
        }
        if parts.is_empty() {
            parts.push(("no image".into(), t.dim));
        }
        if floating {
            parts.push(("pasted — drag to move, corners to resize, Enter confirms, Esc cancels".into(), t.accent_light));
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for (text, color) in parts {
                ui.label(RichText::new(text).size(10.2).color(color));
            }
        });
    }

    fn textures(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        ui.spacing_mut().item_spacing.y = 0.0;
        let line = |ui: &Ui, y| ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, t.line));
        let (grip, r) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::drag());
        r.widget_info(|| WidgetInfo::labeled(Role::Splitter, true, "Drag to resize"));
        ui.painter().rect_filled(grip, 0, t.chrome);
        let hot = r.hovered() || r.dragged();
        ui.painter().rect_filled(Rect::from_center_size(grip.center(), vec2(46.0, 3.0)), 2, if hot { t.accent } else { t.track });
        self.bottom -= r.on_hover_cursor(CursorIcon::ResizeRow).on_hover_text("Drag to resize").drag_delta().y;
        line(ui, grip.top());
        line(ui, grip.bottom());

        let mut refilter = false;
        let row = Frame::new().inner_margin(Margin { left: 7, right: 12, top: 15, bottom: 14 }).show(ui, |ui| Sides::new().show(
            ui,
            |ui| heading(ui, "Textures", 11.2, t.text2),
            |ui| {
                if !self.search.is_empty() && ui.add(Button::new(RichText::new("×").size(14.0)).frame(false)).on_hover_text("Clear search").clicked() {
                    self.search.clear();
                    refilter = true;
                }
                let edit = TextEdit::singleline(&mut self.search).hint_text(RichText::new("Search textures...").size(10.5)).font(FontId::proportional(10.5)).desired_width(150.0);
                refilter |= ui.add(edit.margin(vec2(8.0, 4.0))).changed();
                ui.label(RichText::new(icon::MAGNIFYING_GLASS).size(10.5).color(t.muted));
            },
        ));
        line(ui, row.response.rect.bottom());
        if self.multi {
            let row = Frame::new().inner_margin(Margin::symmetric(10, 4)).show(ui, |ui| ui.horizontal(|ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new(format!("{} selected", self.picked.len())).font(bold(10.8)).color(t.accent_light));
                let hint = match (self.mirror.is_some(), self.picked.is_empty()) {
                    (true, _) => "copying edit…",
                    (_, false) => "tool edits copy to these",
                    _ => "click textures to select them · double-click to open",
                };
                ui.label(RichText::new(hint).size(10.2).color(t.muted));
                if button(ui, &t, "All in view", false).clicked() {
                    self.picked.extend(self.view.iter().map(|i| self.list[*i].rel.clone()));
                }
                if button(ui, &t, "Clear", false).clicked() {
                    self.picked.clear();
                }
            }));
            line(ui, row.response.rect.bottom());
        }
        let row = Frame::new().inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 30.0;
            ui.label(RichText::new(icon::FOLDER).size(11.0).color(t.muted));
            let name = |f: &Option<String>| f.as_ref().map_or("All".to_owned(), |f| if f.is_empty() { "root".into() } else { f.replacen("textures/", "", 1) });
            let list = ComboBox::from_id_salt("ed-folder").width(ui.available_width() - 4.0).height(320.0).selected_text(RichText::new(name(&self.folder)).size(10.8));
            list.show_ui(ui, |ui| {
                for f in std::iter::once(None).chain(self.folders.iter().cloned().map(Some)) {
                    let text = name(&f);
                    refilter |= ui.selectable_value(&mut self.folder, f, text).changed();
                }
            });
        }));
        line(ui, row.response.rect.bottom());
        if refilter {
            self.filter();
        }

        let count = Panel::bottom("ed-count").frame(Frame::new().inner_margin(Margin::symmetric(8, 3))).show_separator_line(true);
        let total = if self.search.trim().is_empty() { self.view.len() } else { self.list.len() };
        count.show(ui, |ui| ui.label(RichText::new(format!("{} / {total}", self.view.len())).size(9.3).color(t.muted)));
        if self.loading() && self.list.is_empty() {
            ui.centered_and_justified(|ui| ui.add(Spinner::new().size(22.0).color(t.accent)));
        } else if self.view.is_empty() {
            ui.add_space(15.0);
            ui.vertical_centered(|ui| label(ui, "No textures match", 10.5, t.muted));
        } else {
            self.grid(ui, cx);
        }
    }

    fn grid(&mut self, ui: &mut Ui, cx: &mut Cx) {
        const GAP: f32 = 6.0;
        const TALL: f32 = 74.0;
        let t = cx.look;
        let wide = ui.available_width() - 15.0;
        let cols = (((wide + GAP) / (84.0 + GAP)) as usize).max(1);
        let cell = vec2((wide + GAP) / cols as f32 - GAP, TALL);
        let rows = self.view.len().div_ceil(cols);
        let mut seen = HashSet::new();
        let (mut open, mut pick) = (None, None);
        ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, shown| {
            let (all, _) = ui.allocate_exact_size(vec2(wide, rows as f32 * (TALL + GAP) + GAP), Sense::hover());
            let first = (shown.min.y / (TALL + GAP)) as usize * cols;
            let last = ((shown.max.y / (TALL + GAP)) as usize + 1) * cols;
            for n in first..last.min(self.view.len()) {
                let tex = self.list[self.view[n]].clone();
                let at = all.min + vec2(7.5 + (n % cols) as f32 * (cell.x + GAP), GAP + (n / cols) as f32 * (TALL + GAP));
                let rect = Rect::from_min_size(at, cell);
                let r = ui.interact(rect, ui.scope_id().with(&tex.rel), Sense::click());
                let on = self.picked.contains(&tex.rel);
                let active = self.cur.is_some_and(|i| self.docs[i].tex.rel == tex.rel);
                r.widget_info(|| WidgetInfo::selected(Role::Button, true, on || active, &tex.name));
                let edge = if on || active { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, if r.hovered() || r.has_focus() { t.accent } else { t.line }) };
                ui.painter().rect(rect, 8, t.body, edge, StrokeKind::Inside);
                let pic = Rect::from_min_size(pos2(rect.center().x - 24.0, rect.top() + 5.0), Vec2::splat(48.0));
                match self.tile(cx, &tex.rel) {
                    Some(id) => {
                        let size = self.thumbs[&tex.rel].as_ref().unwrap().resolution_vec2();
                        let fit = Rect::from_center_size(pic.center(), size * (48.0 / size.max_elem()));
                        ui.painter().image(id, fit, FULL, Color32::WHITE);
                    }
                    None => _ = ui.painter().rect_filled(pic, 6, t.button),
                }
                let mut job = text::LayoutJob::simple(tex.name.clone(), FontId::proportional(8.25), t.muted, cell.x - 5.0);
                job.wrap = text::TextWrapping::truncate_at_width(cell.x - 5.0);
                let name = ui.painter().layout_job(job);
                ui.painter().galley(pos2(rect.center().x - name.size().x / 2.0, pic.bottom() + 4.0), name, t.muted);
                if on {
                    let c = pic.right_top() + vec2(-8.0, 8.0);
                    ui.painter().circle_filled(c, 7.5, t.accent);
                    let tick = vec![c + vec2(-3.5, 0.0), c + vec2(-1.0, 2.5), c + vec2(3.5, -2.5)];
                    ui.painter().add(Shape::line(tick, Stroke::new(1.8, Color32::from_rgb(0x12, 0x06, 0x0c))));
                }
                seen.insert(tex.rel.clone());
                let r = r.on_hover_cursor(CursorIcon::PointingHand);
                if self.multi && r.double_clicked() || !self.multi && r.clicked() {
                    open = Some(tex.clone());
                }
                if self.multi && r.clicked() {
                    pick = Some(tex.rel);
                }
            }
        });
        if let Some(rel) = pick && !self.picked.remove(&rel) {
            self.picked.insert(rel);
        }
        if let Some(tex) = open {
            self.open(cx, &tex);
        }
        self.trim_thumbs(&seen);
    }

    // ---- canvas

    fn stage(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let room = ui.available_rect_before_wrap();
        if self.doc().is_none() {
            let p = ui.painter();
            p.text(room.center() - vec2(0.0, 18.0), Align2::CENTER_CENTER, icon::IMAGE, FontId::proportional(36.0), t.muted);
            let mut job = text::LayoutJob::simple("Select a texture on the right, or pick an open tab at the bottom.".into(), FontId::proportional(12.7), t.dim, room.width() - 20.0);
            job.halign = Align::Center;
            p.galley(pos2(room.center().x, room.center().y + 11.0), p.layout_job(job), t.dim);
            return;
        }
        let Some(art) = self.art() else {
            ui.put(Rect::from_center_size(room.center(), Vec2::splat(24.0)), Spinner::new().size(22.0).color(t.accent));
            return;
        };
        let size = vec2(art.w() as f32, art.h() as f32);
        let around = vec2(40.0, 40.0);
        let doc = self.doc().unwrap();
        if std::mem::take(&mut doc.fit) {
            let free = (room.size() - around).max(Vec2::splat(50.0));
            doc.zoom = (free.x / size.x).min(free.y / size.y).min(1.0);
        }
        // One step per notch of the wheel, keeping the pixel under the pointer where it is.
        let (turns, pointer) = ui.input(|i| {
            let turn = |e: &Event| match e {
                Event::MouseWheel { delta, modifiers, .. } if modifiers.ctrl && delta.y != 0.0 => delta.y.signum(),
                _ => 0.0,
            };
            (i.events.iter().map(turn).sum::<f32>(), i.pointer.hover_pos())
        });
        let old = doc.zoom;
        if let Some(p) = pointer.filter(|p| turns != 0.0 && ui.rect_contains_pointer(room) && room.contains(*p)) {
            doc.zoom = (old * 1.1f32.powf(turns)).clamp(0.05, 64.0);
            let new = doc.zoom;
            if let Some(canvas) = self.view_state.canvas {
                let centred = ((size * new + around).max(room.size()) - size * new) / 2.0;
                self.view_state.scroll_to = Some((room.min.to_vec2() + centred + (p - canvas.min) / old * new - p.to_vec2()).max(Vec2::ZERO));
            }
        }
        let zoom = self.doc().unwrap().zoom;
        let mut area = ScrollArea::both().auto_shrink(false).id_salt("ed-canvas");
        area = area.scroll_source(scroll_area::ScrollSource { drag: scroll_area::DragScroll::Never, ..Default::default() });
        if let Some(to) = self.view_state.scroll_to.take() {
            area = area.scroll_offset(to);
        }
        area.show(ui, |ui| {
            let (outer, _) = ui.allocate_exact_size((size * zoom + around).max(room.size()), Sense::hover());
            let canvas = Rect::from_center_size(outer.center(), size * zoom);
            let canvas = canvas.translate(canvas.min.round() - canvas.min);
            self.view_state.canvas = Some(canvas);
            let r = ui.interact(canvas, ui.scope_id().with("canvas"), Sense::click_and_drag());
            r.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Canvas"));
            self.pointer(ui, cx, &r, canvas, zoom as f64);
            self.sync(cx);
            self.paint(ui, &t, canvas, zoom);
        });
        if self.doc().is_some_and(|d| d.dirty()) {
            let galley = ui.painter().layout_no_wrap("modified".into(), FontId::proportional(9.8), GOLD);
            let rect = Rect::from_min_max(room.max - vec2(10.0, 10.0) - galley.size() - vec2(15.0, 5.0), room.max - vec2(10.0, 10.0));
            ui.painter().rect(rect, 99, GOLD.gamma_multiply(0.15), Stroke::new(1.0, GOLD.gamma_multiply(0.4)), StrokeKind::Inside);
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, GOLD);
        }
    }

    fn pointer(&mut self, ui: &Ui, cx: &mut Cx, r: &Response, canvas: Rect, zoom: f64) {
        let at = |p: Pos2| [(p.x - canvas.min.x) as f64 / zoom, (p.y - canvas.min.y) as f64 / zoom];
        let (events, held, over) = ui.input(|i| {
            let mine = |e: &&Event| matches!(e, Event::PointerButton { .. } | Event::PointerMoved(_));
            (i.events.iter().filter(mine).cloned().collect::<Vec<_>>(), i.pointer.any_down(), i.pointer.hover_pos())
        });
        let hovered = r.contains_pointer();
        for e in events {
            match e {
                Event::PointerButton { pos, button, pressed: true, modifiers } if hovered && self.gesture.is_none() => {
                    // A press on the canvas also ends typing in the search box.
                    ui.memory_mut(|m| m.stop_text_input());
                    self.press(at(pos), button, modifiers);
                    if let Some(op) = self.finished.take() {
                        self.repeat(cx, op);
                    }
                }
                Event::PointerMoved(pos) if self.gesture.is_some() => self.drag(at(pos)),
                Event::PointerButton { pressed: false, .. } => self.release_pointer(),
                _ => {}
            }
        }
        if !held {
            self.release_pointer();
        }
        if let Some(op) = self.finished.take() {
            self.repeat(cx, op);
        }
        let floating = matches!(self.gesture, Some(Gesture::Move { .. } | Gesture::Size { .. }));
        self.hover = over.filter(|_| (hovered || self.gesture.is_some()) && !floating).map(at);
        if hovered {
            let hidden = matches!(self.tool, Tool::Brush | Tool::Eraser) && self.float.is_none();
            ui.set_cursor_icon(if hidden { CursorIcon::None } else { CursorIcon::Crosshair });
        }
    }

    /// A tool colour with the opacity slider applied.
    fn ink(&self, second: bool) -> Px {
        let [r, g, b, _] = if second { self.colors.secondary } else { self.colors.primary };
        [r, g, b, (self.opacity as f64 * 2.55).round() as u8]
    }

    pub fn press(&mut self, at: Point, button: PointerButton, keys: Modifiers) {
        let zoom = self.doc().map_or(1.0, |d| d.zoom as f64);
        if let Some(f) = &self.float {
            let reach = HANDLE / zoom;
            let [x, y] = at;
            for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
                let corner = [f.x + if right { f.w } else { 0.0 }, f.y + if bottom { f.h } else { 0.0 }];
                if (x - corner[0]).abs() <= reach && (y - corner[1]).abs() <= reach {
                    self.gesture = Some(Gesture::Size { right, bottom, keep: keys.shift, was: [f.x, f.y, f.w, f.h] });
                    return;
                }
            }
            if x >= f.x && x <= f.x + f.w && y >= f.y && y <= f.y + f.h {
                self.gesture = Some(Gesture::Move { from: at, x: f.x, y: f.y });
            } else {
                self.place_float();
            }
            return;
        }
        let second = button == PointerButton::Secondary;
        let (ink, other, tolerance, size) = (self.ink(second), self.ink(!second), self.tolerance as u32, self.brush as u32);
        let first = if second { other } else { ink };
        let join = if keys.alt { Join::Subtract } else if keys.ctrl { Join::Add } else { Join::Replace };
        let erase = Dab::Erase(self.opacity as f64 / 100.0);
        let tool = self.tool;
        let Some(art) = self.art() else { return };
        match tool {
            Tool::Brush | Tool::Eraser => {
                let dab = if tool == Tool::Brush { Dab::Paint(ink) } else { erase };
                art.edit(|img, sel| stamp(img, sel, at, size, dab));
                self.gesture = Some(Gesture::Stroke { dab, last: at, points: vec![at] });
            }
            Tool::Picker => {
                let (x, y) = (at[0].floor() as usize, at[1].floor() as usize);
                if x < art.w() && y < art.h() {
                    let [r, g, b, _] = art.comp.row(y)[x];
                    *(if second { &mut self.colors.secondary } else { &mut self.colors.primary }) = [r, g, b, 255];
                }
            }
            Tool::Wand => art.wand(at, tolerance, join, keys.shift),
            Tool::Select => {
                // Here Ctrl wins when both keys are down, for the wand it is Alt.
                let join = if keys.ctrl { Join::Add } else { join };
                art.commit();
                let base = art.now.sel.clone();
                art.select_rect(base.as_ref(), at, at, join);
                self.gesture = Some(Gesture::Select { base, join, from: at });
            }
            Tool::Bucket => {
                // The bucket always takes the foreground colour, whichever button is used.
                art.bucket(at, tolerance, first);
                self.finished = Some(Op::Bucket { at, tolerance, color: first });
            }
            Tool::Gradient => {
                art.commit();
                let before = art.layer().img.clone();
                self.gesture = Some(Gesture::Gradient { from: at, to: None, before });
            }
            Tool::Resize => {}
        }
    }

    pub fn drag(&mut self, at: Point) {
        let (size, radial, colors) = (self.brush as u32, self.radial, [self.ink(false), self.ink(true)]);
        let Some(mut gesture) = self.gesture.take() else { return };
        match (&mut gesture, &mut self.float) {
            (Gesture::Move { from, x, y }, Some(f)) => {
                let (dx, dy) = (at[0] - from[0], at[1] - from[1]);
                let (x, y, half) = ((*x + dx).round(), (*y + dy).round(), [(f.w / 2.0).round(), (f.h / 2.0).round()]);
                let [w, h] = self.cur.and_then(|i| self.docs[i].art.as_ref()).map_or([0.0; 2], |a| [a.w() as f64, a.h() as f64]);
                (f.x, f.y) = (x.min(w - half[0]).max(-half[0]), y.min(h - half[1]).max(-half[1]));
            }
            (Gesture::Size { right, bottom, keep, was: [x, y, w, h] }, Some(f)) => {
                let mut nw = if *right { at[0] - *x } else { *x + *w - at[0] };
                let mut nh = if *bottom { at[1] - *y } else { *y + *h - at[1] };
                if *keep {
                    let ratio = f.img.w as f64 / f.img.h() as f64;
                    if (nw - *w).abs() >= (nh - *h).abs() { nh = nw / ratio } else { nw = nh * ratio }
                }
                // Four times the largest texture is far past anything useful, and still safe to scale.
                (f.w, f.h) = (nw.abs().round().clamp(1.0, 16384.0), nh.abs().round().clamp(1.0, 16384.0));
                f.x = if *right { *x } else { *x + *w - f.w };
                f.y = if *bottom { *y } else { *y + *h - f.h };
            }
            _ => {}
        }
        if let Some(art) = self.art() {
            match &mut gesture {
                Gesture::Stroke { dab, last, points } => {
                    let (dx, dy) = (at[0] - last[0], at[1] - last[1]);
                    let steps = (dx.hypot(dy) / (size as f64 / 2.0).max(1.0)).ceil().max(1.0);
                    let start = points.len();
                    points.extend((1..=steps as u32).map(|i| [last[0] + dx * i as f64 / steps, last[1] + dy * i as f64 / steps]));
                    art.paint(|img, sel| points[start..].iter().for_each(|p| stamp(img, sel, *p, size, *dab)));
                    *last = at;
                }
                Gesture::Select { base, join, from } => art.select_rect(base.as_ref(), *from, at, *join),
                Gesture::Gradient { from, to, before } => {
                    // Every move starts from the untouched pixels, so a see-through gradient does not pile up.
                    art.layer().img = before.clone();
                    art.paint(|img, sel| gradient(img, sel, [*from, at], colors, radial));
                    *to = Some(at);
                }
                _ => {}
            }
        }
        self.gesture = Some(gesture);
    }

    pub fn release_pointer(&mut self) {
        match self.gesture.take() {
            Some(Gesture::Stroke { dab, points, .. }) => self.finished = Some(Op::Stroke { points, size: self.brush as u32, dab }),
            Some(Gesture::Gradient { from, to: Some(to), .. }) => {
                self.finished = Some(Op::Gradient { ends: [from, to], colors: [self.ink(false), self.ink(true)], radial: self.radial });
            }
            _ => {}
        }
    }

    fn checker(&mut self, ctx: &Context, t: &Look) -> TextureId {
        if self.view_state.checker.as_ref().is_none_or(|c| c.1 != t.checker) {
            let [a, b] = t.checker;
            let options = TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::NEAREST };
            self.view_state.checker = Some((ctx.load_texture("checker", ColorImage::new([2, 2], vec![b, a, a, b]), options), t.checker));
        }
        self.view_state.checker.as_ref().unwrap().0.id()
    }

    fn paint(&mut self, ui: &Ui, t: &Look, canvas: Rect, zoom: f32) {
        let checker = self.checker(ui.ctx(), t);
        let p = ui.painter();
        // 16 point tiles, laid out from the middle.
        let start = -(canvas.size() - Vec2::splat(16.0)) / 2.0 / 16.0;
        p.image(checker, canvas, Rect::from_min_size(start.to_pos2(), canvas.size() / 16.0), Color32::WHITE);
        if let Some(gpu) = self.doc().and_then(|d| d.gpu.as_ref()) {
            p.image(gpu.id(), canvas, FULL, Color32::WHITE);
        }
        p.rect_stroke(canvas, 0, Stroke::new(1.0, t.track), StrokeKind::Outside);
        let at = |x: f64, y: f64| canvas.min + vec2(x as f32, y as f32) * zoom;
        self.paint_selection(ui, canvas, zoom);

        let (dark, bright) = (Stroke::new(1.0, Color32::from_black_alpha(140)), Stroke::new(1.0, Color32::from_white_alpha(230)));
        if let Some([x, y]) = self.hover.filter(|_| matches!(self.tool, Tool::Brush | Tool::Eraser | Tool::Select)) {
            for (off, pen) in [(0.0, dark), (1.0, bright)] {
                let c = at(x, y) + Vec2::splat(off);
                if self.brush > 1 {
                    p.circle_stroke(c, (self.brush as f32 / 2.0 - 1.0).max(1.0) * zoom, pen);
                } else {
                    p.hline(c.x - 4.0..=c.x + 4.0, c.y, pen);
                    p.vline(c.x, c.y - 4.0..=c.y + 4.0, pen);
                }
            }
        }
        if let Some(Gesture::Gradient { from, to: Some(to), .. }) = &self.gesture {
            let ends = [at(from[0] + 0.5, from[1] + 0.5), at(to[0] + 0.5, to[1] + 0.5)];
            p.extend(Shape::dashed_line(&ends, Stroke::new(1.0, BLUE), 3.0, 3.0));
        }
        if let Some(f) = &self.float {
            let p = p.with_clip_rect(canvas.intersect(ui.clip_rect()));
            let rect = Rect::from_min_max(at(f.x, f.y), at(f.x + f.w, f.y + f.h));
            p.image(f.gpu.id(), rect, FULL, Color32::from_white_alpha(204));
            let corners = |r: Rect| [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            p.extend(Shape::dashed_line(&corners(rect), bright, 3.0, 3.0));
            p.extend(Shape::dashed_line(&corners(rect.translate(Vec2::splat(1.0))), dark, 3.0, 3.0));
            for c in &corners(rect)[..4] {
                p.rect(Rect::from_center_size(*c, Vec2::splat(HANDLE as f32)), 0, Color32::from_white_alpha(242), dark, StrokeKind::Middle);
            }
        }
    }

    fn paint_selection(&mut self, ui: &Ui, canvas: Rect, zoom: f32) {
        let Some(art) = self.cur.and_then(|i| self.docs[i].art.as_ref()) else { return };
        let Some(mask) = &art.now.sel else {
            self.view_state.sel = None;
            return;
        };
        if self.view_state.sel.as_ref().is_none_or(|s| s.0 != art.sel_no) {
            let tint = Color32::from_rgba_unmultiplied(60, 140, 255, 16);
            let px = mask.iter().map(|m| if *m { tint } else { Color32::TRANSPARENT }).collect();
            let gpu = ui.ctx().load_texture("selection", ColorImage::new([art.w(), art.h()], px), TextureOptions::NEAREST);
            self.view_state.sel = Some((art.sel_no, gpu, outline(mask, art.w())));
        }
        let (_, gpu, lines) = self.view_state.sel.as_ref().unwrap();
        ui.painter().image(gpu.id(), canvas, FULL, Color32::WHITE);
        // Drawn as one mesh, because a wand selection can have a very ragged edge.
        let mut mesh = Mesh::default();
        let clip = ui.clip_rect();
        for [x0, y0, x1, y1] in lines {
            let a = canvas.min + vec2(*x0 as f32, *y0 as f32) * zoom;
            let b = canvas.min + vec2(*x1 as f32, *y1 as f32) * zoom;
            let level = y0 == y1;
            if !Rect::from_two_pos(a, b).expand(1.0).intersects(clip) {
                continue;
            }
            let (from, to, lo, hi) = if level { (a.x, b.x, clip.left(), clip.right()) } else { (a.y, b.y, clip.top(), clip.bottom()) };
            let mut s = from + ((lo - from) / 6.0).floor().max(0.0) * 6.0;
            while s < to.min(hi) {
                let e = (s + 3.0).min(to);
                let dash = if level { Rect::from_min_max(pos2(s, a.y - 0.5), pos2(e, a.y + 0.5)) } else { Rect::from_min_max(pos2(a.x - 0.5, s), pos2(a.x + 0.5, e)) };
                mesh.add_colored_rect(dash, BLUE);
                s += 6.0;
            }
        }
        ui.painter().add(mesh);
    }

    // ---- keyboard

    fn keys(&mut self, cx: &mut Cx) {
        // The dialogs and the colour picker answer to their own keys.
        if self.dialog.is_some() || self.colors.is_open() || cx.ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        let typing = cx.ctx.text_edit_focused();
        for e in cx.ctx.input(|i| i.events.clone()) {
            match e {
                Event::Key { key: Key::Enter, pressed: true, .. } if self.float.is_some() => self.place_float(),
                Event::Key { key: Key::Escape, pressed: true, .. } => {
                    self.release_pointer();
                    if self.float.take().is_none() && let Some(a) = self.art() {
                        a.deselect();
                    }
                }
                _ if typing => {}
                Event::Copy => self.copy(cx),
                Event::Cut if self.art().is_some() => {
                    self.release_pointer();
                    self.copy(cx);
                    self.art().unwrap().erase_selected();
                }
                Event::Paste(_) | Event::PasteImage(_) if self.clip.is_some() => self.paste_clip(cx),
                Event::PasteImage(img) => {
                    let px: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
                    self.paste_image(cx, Img::from_rgba(img.width(), &px));
                }
                Event::Key { key, pressed: true, modifiers, .. } => self.key(cx, key, modifiers),
                _ => {}
            }
        }
        if let Some(op) = self.finished.take() {
            self.repeat(cx, op);
        }
    }

    fn key(&mut self, cx: &mut Cx, key: Key, keys: Modifiers) {
        match (keys.command, keys.shift, key) {
            (true, shift, Key::Z) => self.undo(shift),
            (true, _, Key::Y) => self.undo(true),
            (true, true, Key::S) => self.ask_save_as(),
            (true, false, Key::S) => self.replace(cx),
            (true, true, Key::U) => self.open_adjust(),
            (true, true, Key::I) => self.sepia(cx),
            (true, ..) => {
                if key == Key::A && let Some(a) = self.art() {
                    a.select_all();
                }
            }
            (_, _, Key::Backspace | Key::Delete) => {
                self.release_pointer();
                if let Some(a) = self.art() {
                    a.erase_selected();
                }
            }
            (_, _, Key::C) => {
                if let Some(a) = self.art() {
                    a.mark_centre();
                }
            }
            (_, _, Key::X) => std::mem::swap(&mut self.colors.primary, &mut self.colors.secondary),
            _ => {
                self.tool = match key {
                    Key::B => Tool::Brush,
                    Key::E => Tool::Eraser,
                    Key::G => Tool::Bucket,
                    Key::L => Tool::Gradient,
                    Key::W => Tool::Wand,
                    Key::S => Tool::Select,
                    Key::I => Tool::Picker,
                    _ => return,
                }
            }
        }
    }

    // ---- dialogs

    fn open_adjust(&mut self) {
        self.release_pointer();
        self.place_float();
        let adjust = self.adjust;
        if let Some(art) = self.art() {
            art.preview(&adjust);
            self.dialog = Some(Dialog::Adjust);
        }
    }

    fn sepia(&mut self, cx: &mut Cx) {
        self.release_pointer();
        if let Some(art) = self.art() {
            art.edit(sepia);
            self.repeat(cx, Op::Sepia);
        }
    }

    fn dialogs(&mut self, cx: &mut Cx) {
        let Some(now) = self.dialog.take() else { return };
        self.dialog = match now {
            Dialog::Resize { w, h, lock } => self.resize_dialog(cx, w, h, lock),
            Dialog::Adjust => self.adjust_dialog(cx).then_some(Dialog::Adjust),
            Dialog::SaveAs { folder, name } => self.save_as_dialog(cx, folder, name),
            Dialog::Overwrite(tex) => {
                match question(cx, "Overwrite?", &format!("A texture already exists at {}. Replace it?", tex.rel), &["Overwrite", "Cancel"]) {
                    Some(0) => {
                        self.start_save_as(cx, &tex);
                        None
                    }
                    Some(_) => None,
                    None => Some(Dialog::Overwrite(tex)),
                }
            }
            Dialog::TooBig(img) => {
                let (w, h) = self.art().map_or((0, 0), |a| (a.w(), a.h()));
                let text = format!("Pasted image is {}×{}, but the canvas is {w}×{h}. Resize the canvas and paste?", img.w, img.h());
                match question(cx, "Resize canvas to fit?", &text, &["Resize & paste", "Paste as-is"]) {
                    Some(i) => {
                        self.paste_layer(img, i == 0);
                        None
                    }
                    None => Some(Dialog::TooBig(img)),
                }
            }
            Dialog::Replace(tex, img) => {
                let text = "A texture with this name is already open with unsaved changes. Replacing it will discard those edits.";
                match question(cx, "Replace image?", text, &["Replace", "Cancel"]) {
                    Some(0) => {
                        self.replace_doc(cx, tex, img);
                        None
                    }
                    Some(_) => None,
                    None => Some(Dialog::Replace(tex, img)),
                }
            }
        };
        if self.dialog.is_none() {
            cx.ctx.request_repaint();
        }
    }

    fn resize_dialog(&mut self, cx: &Cx, mut w: usize, mut h: usize, mut lock: bool) -> Option<Dialog> {
        let t = cx.look;
        let limit = cx.ctx.input(|i| i.max_texture_side);
        let (art_w, art_h) = self.art().map_or((1, 1), |a| (a.w(), a.h()));
        let ratio = art_w as f64 / art_h as f64;
        let modal = dialog(cx, "Resize Image", 284.0, |ui| {
            heading(ui, "Resize Image", 15.0, t.text);
            ui.columns(2, |c| {
                let field = |ui: &mut Ui, name: &str, v: &mut usize| {
                    let name = label(ui, name, 10.8, t.muted);
                    let wide = ui.available_width();
                    ui.add_sized([wide, 30.0], DragValue::new(v).range(1..=limit).speed(0.2)).labelled_by(name.id).changed()
                };
                if field(&mut c[0], "Width", &mut w) && lock {
                    h = ((w as f64 / ratio).round() as usize).clamp(1, limit);
                }
                if field(&mut c[1], "Height", &mut h) && lock {
                    w = ((h as f64 * ratio).round() as usize).clamp(1, limit);
                }
            });
            ui.checkbox(&mut lock, RichText::new("Keep aspect ratio").size(11.7));
            label(ui, "Scaling uses nearest-neighbor so pixels stay crisp.", 10.5, t.muted);
            actions(ui, &t, &["Cancel", "Apply"])
        });
        if modal.inner == Some(1) && let Some(doc) = self.doc() && let Some(art) = &mut doc.art {
            art.resize(w, h);
            doc.fit = true;
        }
        (modal.inner.is_none() && !modal.should_close()).then_some(Dialog::Resize { w, h, lock })
    }

    /// Returns whether the dialog stays open.
    fn adjust_dialog(&mut self, cx: &mut Cx) -> bool {
        let t = cx.look;
        let old = self.adjust;
        let modal = dialog(cx, "Adjust Color", 324.0, |ui| {
            heading(ui, "Adjust Color", 15.0, t.text);
            let row = |ui: &mut Ui, name: &str, v: &mut i32, ends: (i32, i32), unit: &str, rainbow| {
                ui.horizontal(|ui| {
                    word(ui, &t, name, 44.0);
                    range(ui, &t, name, v, ends, [190.0, 5.0, 13.0], rainbow);
                    number(ui, v, ends);
                    ui.label(RichText::new(unit).size(10.8).color(t.muted));
                });
            };
            let a = &mut self.adjust;
            row(ui, "Hue", &mut a.hue, (-180, 180), "°", true);
            row(ui, "Sat", &mut a.sat, (-100, 100), "%", false);
            row(ui, "Bright", &mut a.bright, (-100, 100), "%", false);
            ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top() - 3.0, Stroke::new(1.0, t.line));
            ui.horizontal(|ui| {
                word(ui, &t, "Colour", 44.0);
                let [r, g, b] = &mut a.tint;
                let mut rgb = [*r, *g, *b];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    self.tint_hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
                }
                ui.add(TextEdit::singleline(&mut self.tint_hex).desired_width(f32::INFINITY).margin(vec2(9.0, 6.0)));
            });
            a.tint = hex_to_rgb(&self.tint_hex);
            // Choosing a colour is all it takes to recolour.
            if a.tint != old.tint && a.amount == 0 {
                a.amount = 100;
            }
            row(ui, "Amount", &mut a.amount, (0, 100), "%", false);
            label(ui, "Recolours the texture to that colour and keeps its shading. 0% leaves the colours alone; the Hue/Sat/Bright rows above then shift the result.", 10.5, t.muted);
            label(ui, "Live preview — applies this to the active layer (inside the selection if one exists). Numbers carry over as you switch textures.", 10.5, t.muted);
            let done = actions(ui, &t, &["Reset", "Cancel (Esc)", &format!("{} Apply (Enter)", icon::CHECK)]);
            done.or(ui.input(|i| i.key_pressed(Key::Enter)).then_some(2))
        });
        if modal.inner == Some(0) {
            self.adjust = Adjust { tint: self.adjust.tint, ..Default::default() };
        }
        let adjust = self.adjust;
        let Some(art) = self.art() else { return false };
        match modal.inner {
            Some(2) => {
                art.adjust(&adjust);
                if adjust.active() {
                    self.repeat(cx, Op::Adjust(adjust));
                }
                false
            }
            Some(1) => {
                art.cancel_preview();
                false
            }
            _ if modal.should_close() => {
                art.cancel_preview();
                false
            }
            _ => {
                if adjust != old {
                    art.preview(&adjust);
                }
                true
            }
        }
    }

    fn save_as_dialog(&mut self, cx: &Cx, mut folder: String, mut name: String) -> Option<Dialog> {
        let t = cx.look;
        let modal = dialog(cx, "Save As", 360.0, |ui| {
            heading(ui, "Save As", 16.5, t.accent);
            let l = label(ui, "Folder (relative to pack, e.g. textures/blocks)", 12.0, t.muted);
            text_box(ui, &mut folder, "").labelled_by(l.id);
            let l = label(ui, "File name", 12.0, t.muted);
            text_box(ui, &mut name, "").labelled_by(l.id);
            let done = answer_buttons(ui, &t, &["Save", "Cancel"]);
            (done == Some(0) || ui.input(|i| i.key_pressed(Key::Enter)), done == Some(1))
        });
        if modal.inner.0 {
            self.save_as(cx, &folder, &name);
            return None;
        }
        (!modal.inner.1 && !modal.should_close()).then_some(Dialog::SaveAs { folder, name })
    }
}

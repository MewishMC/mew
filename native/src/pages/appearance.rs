use crate::{icon, cx::*, look::*, pages::settings::rule};
use eframe::egui::*;

const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp"];

/// Scales an image to fit 1920x1200 and stores it as JPEG, as the current app does.
fn shrink(data: &[u8]) -> Option<String> {
    let img = image::load_from_memory(data).ok()?;
    let img = if img.width() > 1920 || img.height() > 1200 { img.resize(1920, 1200, image::imageops::FilterType::Triangle) } else { img };
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84).encode_image(&img.into_rgb8()).ok()?;
    Some(to_data_uri("image/jpeg", &out))
}

pub fn ui(ui: &mut Ui, cx: &mut Cx, painter: &crate::look::Painter, ball: &TextureHandle) {
    let t = cx.look;
    let before = cx.appearance.clone();
    let mut a = before.clone();
    page_at(ui, 810.0, false, 16.5, |ui, width| {
        ui.spacing_mut().item_spacing.y = 13.5;
        row_card(ui, &t, "Layout", width, |ui| {
            row(ui, &t, "Sidebar side", "Keep the navigation on the left or the right", |ui| {
                a.right = choice_in(ui, &t, a.right, &[(false, "Left"), (true, "Right")], 0.0, false).unwrap_or(a.right);
            });
        });
        row_card(ui, &t, "Colour", width, |ui| {
            row(ui, &t, "Theme", "Dark or light surfaces", |ui| {
                if let Some(dark) = choice_in(ui, &t, t.dark, &[(true, "Dark"), (false, "Light")], 0.0, false) {
                    cx.save(&[("theme", if dark { "dark" } else { "light" }.into())]);
                }
            });
            rule(ui, &t);
            block(ui, |ui| {
                title(ui, &t, "Accent hue", "The top bar, accents and highlights all follow this colour");
                hue_slider(ui, &t, &mut a.hue);
            });
            rule(ui, &t);
            row(ui, &t, "Neutral colours", "Drop the tint entirely and leave the interface grey", |ui| {
                a.neutral ^= toggle(ui, &t, a.neutral, "Neutral colours").clicked();
            });
            rule(ui, &t);
            row(ui, &t, "Reset", "Back to MEW's default rose", |ui| {
                if button(ui, &t, &format!("{} Reset", icon::ROTATE_LEFT), false).clicked() {
                    (a.hue, a.neutral) = (DEFAULT_HUE, false);
                }
            });
        });
        row_card(ui, &t, "Typography", width, |ui| {
            block(ui, |ui| {
                title(ui, &t, "Interface font", "Any font installed on this PC, or one you upload");
                let note = Id::unique("font-note");
                let uploaded = !a.font_data.is_empty();
                let (mut chosen, mut problem, mut data_uri) = (None, None, String::new());
                let (_, remove) = Sides::new().shrink_left().show(ui, |ui| {
                    let shown = if uploaded { "Uploaded font" } else if a.font.is_empty() { "Default" } else { &a.font }.to_owned();
                    select(ui, "font", ui.available_width(), &shown, |ui| {
                        for name in std::iter::once("").chain(FONTS.iter().map(|f| f.0)) {
                            let on = a.font_data.is_empty() && a.font == name;
                            if ui.selectable_label(on, if name.is_empty() { "Default" } else { name }).clicked() {
                                chosen = Some(name);
                            }
                        }
                    });
                }, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let remove = uploaded && button(ui, &t, "Remove", false).clicked();
                    if button(ui, &t, &format!("{} Upload", icon::UPLOAD), false).clicked() {
                        if let Some(path) = pick(&["ttf", "otf"]) {
                            problem = Some(match std::fs::read(path) {
                                Ok(data) if data.len() > 3_000_000 => "That font is over 3 MB, so it was not loaded.",
                                Ok(data) if is_font(&data) => {
                                    data_uri = to_data_uri("font/ttf", &data);
                                    ""
                                }
                                _ => "That font could not be read.",
                            });
                        }
                    }
                    remove
                });
                if remove {
                    chosen = Some("");
                }
                if let Some(name) = chosen {
                    (a.font, a.font_data, problem) = (name.into(), String::new(), Some(""));
                } else if !data_uri.is_empty() {
                    (a.font, a.font_data) = (String::new(), data_uri);
                }
                if let Some(problem) = problem {
                    ui.data_mut(|d| d.insert_temp(note, problem));
                }
                if let Some(problem) = ui.data(|d| d.get_temp::<&str>(note)).filter(|p| !p.is_empty()) {
                    label(ui, problem, 11.25, t.accent);
                }
                ui.add_space(4.5);
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                dashed(ui, &t, rect);
                ui.painter().with_clip_rect(rect).text(rect.left_center() + vec2(11.0, 0.0), Align2::LEFT_CENTER, "The quick brown fox jumps over the lazy dog", FontId::proportional(14.25), t.text2);
            });
        });
        row_card(ui, &t, "Backdrop", width, |ui| {
            let set = !a.backdrop.is_empty();
            block(ui, |ui| {
                title(ui, &t, "Background image", if set { "Custom image" } else { "None — flat colour" });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if button(ui, &t, &format!("{} Choose image", icon::IMAGE), false).clicked() {
                        if let Some(path) = pick(IMAGES) {
                            match std::fs::read(path).ok().and_then(|d| shrink(&d)) {
                                Some(uri) => a.backdrop = uri,
                                None => cx.error("That image could not be read."),
                            }
                        }
                    }
                    if set && button(ui, &t, "Remove", false).clicked() {
                        a.backdrop.clear();
                    }
                });
                if set {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
                    painter.paint_sample(ui, rect);
                    ui.painter().rect_stroke(rect, 4, Stroke::new(1.0, t.edge), StrokeKind::Inside);
                }
            });
            if set {
                rule(ui, &t);
                block(ui, |ui| {
                    title(ui, &t, "Background blur", "Soften the image so windows and text stay readable over it");
                    let stops = [t.track, t.accent];
                    slider(ui, &t, &mut a.blur, 24.0, "px", "Background blur", &stops);
                });
            }
            rule(ui, &t);
            row(ui, &t, "Glass panels", if set { "Show the background image, blurred, through the cards and the sidebar" } else { "Choose a background image first, so there is something to see through the glass" }, |ui| {
                a.glass ^= toggle(ui, &t, a.glass, "Glass panels").clicked();
            });
            if set && a.glass {
                rule(ui, &t);
                block(ui, |ui| {
                    title(ui, &t, "Glass clearness", "0% is a solid panel, 100% is clear glass with no tint");
                    slider(ui, &t, &mut a.clear, 100.0, "%", "Glass clearness", &[t.track, t.accent]);
                });
            }
        });
        row_card(ui, &t, "Extras", width, |ui| {
            row(ui, &t, "Appearance file", "Export or load every look setting at once. Works with the current MEW too, apart from custom CSS", |ui| {
                if button(ui, &t, "Import", false).clicked() {
                    if let Some(path) = pick(&["json"]) {
                        match std::fs::read(path).ok().and_then(|d| serde_json::from_slice(&d).ok()) {
                            Some(v) => a.merge(&v),
                            None => cx.error("That is not an appearance file."),
                        }
                    }
                }
                if button(ui, &t, "Export", false).clicked() {
                    if let Some(path) = rfd::FileDialog::new().set_file_name("mew-appearance.json").save_file() {
                        if let Err(e) = std::fs::write(path, format!("{:#}", a.to_json())) {
                            cx.error(e.to_string());
                        }
                    }
                }
            });
        });
        row_card(ui, &t, "Preview", width, |ui| preview(ui, &t, ball));
    });
    if a != before {
        cx.appearance = a;
    }
    // Written once a slider is let go, not on every step.
    let id = Id::unique("appearance-unsaved");
    if cx.appearance != before {
        ui.data_mut(|d| d.insert_temp(id, true));
    }
    if ui.data(|d| d.get_temp(id) == Some(true)) && !ui.input(|i| i.pointer.any_down()) {
        ui.data_mut(|d| d.insert_temp(id, false));
        cx.save_appearance();
    }
}

/// One setting: text on the left, its control on the right.
fn row(ui: &mut Ui, t: &Look, name: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    block(ui, |ui| Sides::new().height(38.5).shrink_left().show(ui, |ui| ui.vertical(|ui| title(ui, t, name, desc)), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        control(ui);
    }));
}

fn block<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) {
    Frame::new().inner_margin(Margin::symmetric(0, 11)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.5;
        body(ui)
    });
}

fn title(ui: &mut Ui, t: &Look, name: &str, desc: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        subhead(ui, name, 13.125, t.text2);
        para(ui, desc, 11.25, t.dim, 1.5);
    });
}

fn dashed(ui: &Ui, t: &Look, rect: Rect) {
    let r = rect.shrink(0.5);
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    ui.painter().extend(Shape::dashed_line(&corners, Stroke::new(1.0, t.strong), 3.0, 3.0));
}

/// A slider over the colour wheel, with its value beside it.
pub fn hue_slider(ui: &mut Ui, t: &Look, hue: &mut f32) {
    let stops: Vec<Color32> = (0..=36).map(|i| hsl(i as f32 * 10.0, 80.0, 60.0)).collect();
    slider(ui, t, hue, 360.0, "°", "Accent hue", &stops);
}

/// A slider from 0 to `max` over a track of evenly spaced colours.
fn slider(ui: &mut Ui, t: &Look, value: &mut f32, max: f32, unit: &str, name: &str, stops: &[Color32]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 9.0;
        let (rect, mut r) = ui.allocate_exact_size(vec2(ui.available_width() - 45.0, 18.0), Sense::click_and_drag());
        let bar = rect.shrink2(vec2(0.0, 4.0));
        ui.painter().rect(bar, 5, stops[0], Stroke::new(1.0, t.strong), StrokeKind::Inside);
        let fill = bar.shrink2(vec2(5.0, 1.0));
        ui.painter().rect_filled(Rect::from_min_max(pos2(bar.center().x, fill.top()), pos2(bar.right() - 1.0, fill.bottom())), 4, stops[stops.len() - 1]);
        let mut mesh = Mesh::default();
        for (i, c) in stops.iter().enumerate() {
            let x = fill.left() + fill.width() * i as f32 / (stops.len() - 1) as f32;
            mesh.colored_vertex(pos2(x, fill.top()), *c);
            mesh.colored_vertex(pos2(x, fill.bottom()), *c);
            if i > 0 {
                let n = i as u32 * 2;
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n, n + 1);
            }
        }
        ui.painter().add(mesh);
        let (old, travel) = (*value, rect.shrink2(vec2(8.0, 0.0)));
        if let Some(p) = r.interact_pointer_pos() {
            *value = remap_clamp(p.x, travel.x_range(), 0.0..=max).round();
        }
        if r.has_focus() {
            let arrows = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, arrows));
            let count = |k| ui.input(|i| i.num_presses(k) as f32);
            let step = count(Key::ArrowRight) + count(Key::ArrowUp) - count(Key::ArrowLeft) - count(Key::ArrowDown);
            *value = (*value + step).clamp(0.0, max);
        }
        if *value != old {
            r.mark_changed();
        }
        let knob = pos2(lerp(travel.x_range(), *value / max), rect.center().y);
        ui.painter().circle(knob, 8.5, t.accent, Stroke::new(1.0, if r.has_focus() { t.text } else { t.strong }));
        ui.painter().circle_stroke(knob, 7.0, Stroke::new(2.0, Color32::WHITE));
        r.widget_info(|| WidgetInfo::slider(true, *value as f64, name));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| label(ui, &format!("{value}{unit}"), 11.25, t.muted));
    });
}

/// A small mock-up of the window in the chosen look.
fn preview(ui: &mut Ui, t: &Look, ball: &TextureHandle) {
    ui.add_space(13.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 116.0), Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 10, t.surface);
    let top = rect.with_max_y(rect.top() + 26.0);
    p.rect_filled(top, CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 }, t.accent);
    p.hline(top.x_range(), top.bottom() - 1.0, Stroke::new(2.0, t.accent_dark));
    let mid = top.center().y - 1.0;
    p.image(ball.id(), Rect::from_center_size(pos2(top.left() + 15.0, mid), Vec2::splat(14.0)), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    let end = spaced(ui, pos2(top.left() + 40.0, mid), "HOME", bold(9.0), Color32::WHITE, 1.08);
    p.vline(end + 11.0, top.top()..=top.bottom() - 2.0, Stroke::new(2.0, t.accent_dark));
    let nav = Rect::from_min_max(top.left_bottom(), pos2(rect.left() + 96.0, rect.bottom()));
    p.vline(nav.right(), nav.y_range(), Stroke::new(1.0, t.line));
    for (i, name) in ["Home", "Pack Porter", "Settings"].into_iter().enumerate() {
        let r = Rect::from_min_size(nav.min + vec2(6.0, 8.0 + i as f32 * 25.0), vec2(83.0, 23.0));
        let (font, color) = if i == 0 { (bold(9.75), t.accent_light) } else { (FontId::proportional(9.75), t.muted) };
        if i == 0 {
            p.rect_filled(r, 6, t.accent_soft);
            p.rect_filled(Rect::from_min_max(pos2(nav.left(), r.top() + 5.0), pos2(nav.left() + 3.0, r.bottom() - 5.0)), 2, t.accent);
        }
        p.text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, name, font, color);
    }
    let main = Rect::from_min_size(nav.right_top() + vec2(10.0, 10.0), vec2(rect.right() - nav.right() - 20.0, 57.0));
    p.rect_filled(main.with_max_y(main.top() + 25.0), CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, t.accent);
    p.rect_stroke(main, 8, Stroke::new(1.0, t.ring), StrokeKind::Inside);
    spaced(ui, main.min + vec2(10.0, 12.5), "PACK PORTER", bold(9.75), Color32::WHITE, 0.6);
    p.text(main.min + vec2(10.0, 41.0), Align2::LEFT_CENTER, "Turn Java Edition packs into Bedrock packs.", FontId::proportional(10.2), t.desc);
    p.rect_stroke(rect, 10, Stroke::new(1.0, t.edge), StrokeKind::Inside);
    ui.add_space(14.0);
}

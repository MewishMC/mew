use crate::{cx::*, look::*, pages::settings::{row, rule, title}};
use eframe::egui::*;
use egui_phosphor::fill as icon;

const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp"];

/// Scales an image to fit 1920x1200 and stores it as JPEG, as the current app does.
fn shrink(data: &[u8]) -> Option<String> {
    let img = image::load_from_memory(data).ok()?;
    let img = if img.width() > 1920 || img.height() > 1200 { img.resize(1920, 1200, image::imageops::FilterType::Triangle) } else { img };
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84).encode_image(&img.into_rgb8()).ok()?;
    Some(to_data_uri("image/jpeg", &out))
}

pub fn ui(ui: &mut Ui, cx: &mut Cx) {
    let t = cx.look;
    let before = cx.appearance.clone();
    let mut a = before.clone();
    page(ui, 760.0, false, |ui, width| {
        card(ui, &t, "Layout", width, |ui| {
            row(ui, &t, "Sidebar side", "Keep the navigation on the left or the right", |ui| {
                a.right = choice(ui, &t, a.right, &[(false, "Left"), (true, "Right")]).unwrap_or(a.right);
            });
        });
        card(ui, &t, "Colour", width, |ui| {
            row(ui, &t, "Theme", "Dark or light surfaces", |ui| {
                if let Some(dark) = choice(ui, &t, t.dark, &[(true, "Dark"), (false, "Light")]) {
                    cx.save(&[("theme", if dark { "dark" } else { "light" }.into())]);
                }
            });
            rule(ui, &t);
            title(ui, &t, "Accent hue", "The top bar, accents and highlights all follow this colour");
            hue_slider(ui, &t, &mut a.hue);
            rule(ui, &t);
            row(ui, &t, "Neutral colours", "Drop the tint entirely and leave the interface grey", |ui| {
                a.neutral ^= toggle(ui, &t, a.neutral, "Neutral colours").clicked();
            });
            rule(ui, &t);
            row(ui, &t, "Reset", "Back to MEW's default rose", |ui| {
                if button(ui, &t, &format!("{} Reset", icon::ARROW_COUNTER_CLOCKWISE), false).clicked() {
                    (a.hue, a.neutral) = (DEFAULT_HUE, false);
                }
            });
        });
        card(ui, &t, "Typography", width, |ui| {
            title(ui, &t, "Interface font", "Any font installed on this PC, or one you upload");
            ui.horizontal(|ui| {
                let shown = if !a.font_data.is_empty() { "Uploaded font" } else if a.font.is_empty() { "Default" } else { &a.font };
                ComboBox::from_id_salt("font").width(200.0).selected_text(shown.to_owned()).show_ui(ui, |ui| {
                    for name in std::iter::once("").chain(FONTS.iter().map(|f| f.0)) {
                        let on = a.font_data.is_empty() && a.font == name;
                        if ui.selectable_label(on, if name.is_empty() { "Default" } else { name }).clicked() {
                            a.font = name.into();
                            a.font_data.clear();
                        }
                    }
                });
                if button(ui, &t, &format!("{} Upload", icon::UPLOAD_SIMPLE), false).clicked() {
                    if let Some(path) = pick(&["ttf", "otf"]) {
                        match std::fs::read(path) {
                            Ok(data) if data.len() > 3_000_000 => cx.error("That font is over 3 MB, so it was not loaded."),
                            Ok(data) if is_font(&data) => {
                                a.font_data = to_data_uri("font/ttf", &data);
                                a.font.clear();
                            }
                            _ => cx.error("That font could not be read."),
                        }
                    }
                }
                if !a.font_data.is_empty() && button(ui, &t, "Remove", false).clicked() {
                    a.font_data.clear();
                    a.font.clear();
                }
            });
            label(ui, "The quick brown fox jumps over the lazy dog", 16.0, t.text2);
        });
        card(ui, &t, "Backdrop", width, |ui| {
            let set = !a.backdrop.is_empty();
            title(ui, &t, "Background image", if set { "Custom image" } else { "None — flat colour" });
            ui.horizontal(|ui| {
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
                rule(ui, &t);
                title(ui, &t, "Background blur", "Soften the image so windows and text stay readable over it");
                ui.spacing_mut().slider_width = ui.available_width() - 70.0;
                ui.add(Slider::new(&mut a.blur, 0.0..=24.0).integer().suffix("px"));
            }
            rule(ui, &t);
            row(ui, &t, "Glass panels", "Blur whatever is behind the cards and the sidebar", |ui| {
                a.glass ^= toggle(ui, &t, a.glass, "Glass panels").clicked();
            });
        });
        card(ui, &t, "Extras", width, |ui| {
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
        card(ui, &t, "Preview", width, |ui| preview(ui, &t));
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

/// A slider over the colour wheel, with its value beside it.
pub fn hue_slider(ui: &mut Ui, t: &Look, hue: &mut f32) {
    ui.horizontal(|ui| {
        let (rect, mut r) = ui.allocate_exact_size(vec2(ui.available_width() - 50.0, 18.0), Sense::click_and_drag());
        let track = rect.shrink2(vec2(8.0, 4.0));
        let mut mesh = Mesh::default();
        for i in 0..=36 {
            let x = track.left() + track.width() * i as f32 / 36.0;
            let c = hsl(i as f32 * 10.0, 70.0, 60.0);
            mesh.colored_vertex(pos2(x, track.top()), c);
            mesh.colored_vertex(pos2(x, track.bottom()), c);
            if i > 0 {
                let n = i * 2;
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n, n + 1);
            }
        }
        ui.painter().add(mesh);
        let old = *hue;
        if let Some(p) = r.interact_pointer_pos() {
            *hue = remap_clamp(p.x, track.x_range(), 0.0..=360.0).round();
        }
        if r.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, ..Default::default() }));
            let step = ui.input(|i| i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32);
            *hue = (*hue + step).clamp(0.0, 360.0);
        }
        if *hue != old {
            r.mark_changed();
        }
        let x = lerp(track.x_range(), *hue / 360.0);
        ui.painter().circle(pos2(x, track.center().y), 8.0, hsl(*hue, 70.0, 60.0), Stroke::new(2.0, if r.has_focus() { t.text } else { Color32::WHITE }));
        r.widget_info(|| WidgetInfo::slider(true, *hue as f64, "Hue"));
        label(ui, &format!("{hue}°"), 12.0, t.text2);
    });
}

/// A small mock-up of the window in the chosen look.
fn preview(ui: &mut Ui, t: &Look) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    p.rect(rect, 6, t.body, Stroke::new(1.0, t.track), StrokeKind::Inside);
    let top = rect.with_max_y(rect.top() + 22.0);
    p.rect_filled(top, CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, t.accent);
    p.hline(top.x_range(), top.bottom(), Stroke::new(2.0, t.accent_dark));
    p.circle(top.left_center() + vec2(14.0, 0.0), 6.0, Color32::WHITE, Stroke::new(2.0, t.accent_dark));
    spaced(ui, top.left_center() + vec2(28.0, 0.0), "HOME", bold(9.5), Color32::WHITE, 1.2);
    let nav = Rect::from_min_size(rect.min + vec2(10.0, 32.0), vec2(110.0, 108.0));
    let main = Rect::from_min_max(pos2(nav.right() + 14.0, nav.top()), nav.max.max(rect.max - vec2(10.0, 10.0)));
    for r in [nav, main] {
        p.rect(r, 5, t.surface, Stroke::new(1.0, t.ring), StrokeKind::Inside);
    }
    for (i, name) in ["Home", "Pack Porter", "Settings"].into_iter().enumerate() {
        let r = Rect::from_min_size(nav.min + vec2(6.0, 8.0 + i as f32 * 24.0), vec2(98.0, 20.0));
        if i == 0 {
            p.rect_filled(r, 5, t.accent_soft);
        }
        p.text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(10.5), if i == 0 { t.accent_light } else { t.muted });
    }
    let head = main.with_max_y(main.top() + 22.0);
    p.rect_filled(head, 5, t.accent);
    spaced(ui, head.left_center() + vec2(10.0, 0.0), "PACK PORTER", bold(9.5), Color32::WHITE, 1.0);
    p.text(main.min + vec2(10.0, 34.0), Align2::LEFT_TOP, "Turn Java Edition packs into Bedrock packs.", FontId::proportional(10.5), t.muted);
}

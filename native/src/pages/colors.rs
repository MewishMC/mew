//! Colour picker: the native version of the colour panel in RecolorEditor.vue.
use crate::{icon, look::*};
use eframe::egui::*;

type Rgb = [u8; 3];
type Hsv = [f64; 3];
const FULL: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };

/// Hue in degrees, saturation and value in percent, as in utils/hue.js.
fn rgb_to_hsv(rgb: Rgb) -> Hsv {
    let [r, g, b] = rgb.map(|c| c as f64 / 255.0);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, if max == 0.0 { 0.0 } else { d / max * 100.0 }, max * 100.0]
}

fn hsv_to_rgb([h, s, v]: Hsv) -> Rgb {
    let (h, s, v) = (h / 360.0 * 6.0, s / 100.0, v / 100.0);
    let f = h - h.floor();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let rgb = match h as u32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    };
    rgb.map(|c| (c * 255.0).round() as u8)
}

fn to_hex([r, g, b]: Rgb) -> String {
    format!("{r:02x}{g:02x}{b:02x}")
}

/// Keeps what a hex box may hold: up to six upper-case digits.
fn clean_hex(text: &str) -> String {
    text.to_ascii_uppercase().chars().filter(char::is_ascii_hexdigit).take(6).collect()
}

fn from_hex(hex: &str) -> Option<Rgb> {
    let n = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

fn palette() -> impl Iterator<Item = Rgb> {
    [[50.0, 96.0], [90.0, 96.0], [100.0, 88.0], [100.0, 70.0], [100.0, 50.0], [100.0, 28.0]]
        .into_iter()
        .flat_map(|[s, v]| [0.0, 40.0, 80.0, 120.0, 160.0, 200.0, 240.0, 300.0].map(|h| hsv_to_rgb([h, s, v])))
}

/// The shade at a point of the Shades panel: saturation runs right, brightness runs up.
fn shade(hue: f64, x: f64, y: f64) -> Hsv {
    [hue, (x * 100.0).round(), (100.0 - y * 100.0).round()]
}

/// The wheel's hue and saturation at a point, measured in radii from its centre.
fn wheel_at(x: f64, y: f64) -> (f64, f64) {
    ((y.atan2(x).to_degrees() + 360.0) % 360.0, (x.hypot(y) * 100.0).min(100.0))
}

fn solid([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// A picture of the colour at each point, both axes running 0 to 1.
fn picture(ctx: &Context, w: usize, h: usize, color: impl Fn(f64, f64) -> Hsv) -> TextureHandle {
    let at = |i: usize, n: usize| i as f64 / (n.max(2) - 1) as f64;
    let pixels = (0..w * h).map(|i| solid(hsv_to_rgb(color(at(i % w, w), at(i / w, h))))).collect();
    ctx.load_texture("colors", ColorImage::new([w, h], pixels), TextureOptions::LINEAR)
}

/// The dialog's pictures, kept only while it is open. Two are redrawn when the colour they show changes.
struct Art {
    wheel: TextureHandle,
    hues: TextureHandle,
    shades: TextureHandle,
    bright: TextureHandle,
    hue: f64,
    sat: f64,
}

impl Art {
    fn new(ctx: &Context, hue: f64, sat: f64) -> Self {
        Self {
            wheel: picture(ctx, 280, 280, |x, y| {
                let (h, s) = wheel_at(x * 2.0 - 1.0, y * 2.0 - 1.0);
                [h, s, 100.0]
            }),
            hues: picture(ctx, 361, 1, |x, _| [x * 360.0, 100.0, 100.0]),
            shades: Self::shades(ctx, hue),
            bright: Self::bright(ctx, hue, sat),
            hue,
            sat,
        }
    }

    fn shades(ctx: &Context, hue: f64) -> TextureHandle {
        picture(ctx, 101, 101, |x, y| shade(hue, x, y))
    }

    fn bright(ctx: &Context, hue: f64, sat: f64) -> TextureHandle {
        picture(ctx, 101, 1, |x, _| [hue, sat, x * 100.0])
    }

    fn follow(&mut self, ctx: &Context, hue: f64, sat: f64) {
        if hue != self.hue {
            self.shades = Self::shades(ctx, hue);
        }
        if (hue, sat) != (self.hue, self.sat) {
            self.bright = Self::bright(ctx, hue, sat);
            (self.hue, self.sat) = (hue, sat);
        }
    }
}

/// The two colours in the Pack Editor's tool rail, and the Color Picker dialog they open.
/// Both are opaque: opacity is a brush setting, not part of the colour.
pub struct Panel {
    pub primary: [u8; 4],
    pub secondary: [u8; 4],
    open: bool,
    more: bool,
    /// The dialog edits the secondary colour.
    second: bool,
    /// What the dialog shows. It keeps the hue and saturation that grey and black cannot hold.
    hsv: Hsv,
    /// The colour `hsv` and `hex` stand for; when the edited colour differs, the editor has changed it.
    seen: Rgb,
    hex: String,
    art: Option<Art>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            primary: [255; 4], secondary: [0, 0, 0, 255], open: false, more: false, second: false,
            hsv: [0.0, 0.0, 100.0], seen: [255; 3], hex: "ffffff".into(), art: None,
        }
    }
}

impl Panel {
    /// While the dialog is open the editor's own shortcuts must do nothing.
    pub fn is_open(&self) -> bool {
        self.open
    }

    fn color(&self) -> Rgb {
        let [r, g, b, _] = if self.second { self.secondary } else { self.primary };
        [r, g, b]
    }

    fn write(&mut self, rgb: Rgb) {
        let [r, g, b] = rgb;
        *(if self.second { &mut self.secondary } else { &mut self.primary }) = [r, g, b, 255];
        self.seen = rgb;
        self.hex = to_hex(rgb);
    }

    fn set_rgb(&mut self, rgb: Rgb) {
        self.hsv = rgb_to_hsv(rgb).map(f64::round);
        self.write(rgb);
    }

    fn set_hsv(&mut self, hsv: Hsv) {
        self.hsv = hsv;
        self.write(hsv_to_rgb(hsv));
    }

    fn edit(&mut self, second: bool) {
        self.second = second;
        self.set_rgb(self.color());
    }

    fn swap(&mut self) {
        std::mem::swap(&mut self.primary, &mut self.secondary);
    }

    /// Draws the swatches and swap button (36 wide, for the tool rail), plus the dialog while it is open.
    pub fn ui(&mut self, ui: &mut Ui, t: &Look) {
        let (rect, _) = ui.allocate_exact_size(vec2(36.0, 90.0), Sense::hover());
        let stack = rect.min + vec2(2.0, 4.0);
        for (second, offset, edge, name) in
            [(true, vec2(6.0, 18.0), t.track, "Background (secondary)"), (false, Vec2::ZERO, t.surface, "Foreground (primary)")]
        {
            let [r, g, b, _] = if second { self.secondary } else { self.primary };
            let title = format!("{name}  #{}", to_hex([r, g, b]));
            let rect = Rect::from_min_size(stack + offset, Vec2::splat(26.0));
            let r2 = press(ui, rect, name, &title);
            ui.painter().rect(rect, 4, solid([r, g, b]), Stroke::new(2.0, edge), StrokeKind::Inside);
            focus_ring(ui, t, rect, 4.0, &r2);
            if r2.on_hover_text(title).clicked() {
                (self.open, self.more) = (true, false);
                self.edit(second);
            }
        }
        let rect = Rect::from_min_size(rect.min + vec2(0.0, 54.0), Vec2::splat(36.0));
        let r = press(ui, rect, "swap", "Swap colors (X)");
        let down = r.is_pointer_button_down_on();
        let fill = if r.hovered() { t.button.lerp_to_gamma(Color32::WHITE, 0.04) } else { t.button };
        let face = rect.shrink(2.0);
        ui.painter().rect_filled(rect, 4, t.button_edge);
        ui.painter().rect_filled(if down { face } else { face.with_max_y(face.max.y - 3.0) }, 2, fill);
        let drop = vec2(0.0, if down { 2.0 } else { 0.0 });
        ui.painter().text(rect.center() + drop, Align2::CENTER_CENTER, icon::ARROWS_UP_DOWN, FontId::proportional(14.0), t.button_text);
        focus_ring(ui, t, rect, 4.0, &r);
        if r.on_hover_text("Swap colors (X)").clicked() {
            self.swap();
        }
        if self.open {
            self.dialog(ui, t);
        }
    }

    fn dialog(&mut self, ui: &mut Ui, t: &Look) {
        if self.color() != self.seen {
            self.set_rgb(self.color());
        }
        let before = (self.hsv, self.primary, self.secondary);
        let ctx = ui.ctx().clone();
        let mut art = self.art.take().unwrap_or_else(|| Art::new(&ctx, self.hsv[0], self.hsv[1]));
        art.follow(&ctx, self.hsv[0], self.hsv[1]);
        let frame = Frame::new().fill(t.surface).stroke(Stroke::new(1.0, t.track)).corner_radius(12).inner_margin(Margin::symmetric(18, 15));
        let modal = Modal::new(ui.scope_id().with("picker")).backdrop_color(Color32::from_black_alpha(128)).frame(frame);
        let modal = modal.show(&ctx, |ui| {
            t.glass_behind(ui, 12);
            ui.set_width(362.0);
            // The browser version runs off a short window; this one scrolls.
            let room = ctx.content_rect().height() - 52.0;
            ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(9.0, 0.0);
                self.body(ui, t, &art)
            }).inner
        });
        self.open = !(modal.inner || modal.should_close());
        if self.open {
            self.art = Some(art);
        }
        // The pictures and the rail's swatches were drawn before this change.
        if !self.open || before != (self.hsv, self.primary, self.secondary) {
            ctx.request_repaint();
        }
    }

    /// Everything inside the dialog. Returns true when Close was pressed.
    fn body(&mut self, ui: &mut Ui, t: &Look, art: &Art) -> bool {
        heading(ui, "Color Picker", 15.0, t.text);
        ui.add_space(11.0);
        self.slots(ui, t);
        ui.add_space(20.0);
        self.wheel(ui, t, art);
        ui.add_space(22.0);
        self.hex_row(ui, t);
        ui.add_space(22.0);
        if self.more {
            self.sliders(ui, t, art);
            ui.add_space(22.0);
        }
        panel_label(ui, t, "Shades");
        ui.add_space(4.0);
        self.shades(ui, t, art);
        ui.add_space(22.0);
        self.palette(ui, t);
        ui.add_space(23.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| button(ui, t, &format!("{} Close", icon::XMARK), false).clicked()).inner
        }).inner
    }

    fn slots(&mut self, ui: &mut Ui, t: &Look) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), Sense::hover());
        let wide = (row.width() - 27.0 - 18.0) / 2.0;
        for (second, x, name) in [(false, 0.0, "Foreground"), (true, row.width() - wide, "Background")] {
            let rect = Rect::from_min_size(row.min + vec2(x, 0.0), vec2(wide, row.height()));
            let r = ui.interact(rect, ui.scope_id().with(name), Sense::click());
            let on = self.second == second;
            r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
            let color = if on { t.text } else if r.hovered() { t.text2 } else { t.muted };
            let edge = if on { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.track) };
            let p = ui.painter();
            p.rect(rect, 4, if r.hovered() { t.hover3 } else { t.hover }, edge, StrokeKind::Inside);
            let chip = Rect::from_center_size(rect.left_center() + vec2(17.5, 0.0), Vec2::splat(18.0));
            let [cr, cg, cb, _] = if second { self.secondary } else { self.primary };
            cell(ui, t, chip, [cr, cg, cb]);
            spaced(ui, rect.left_center() + vec2(33.0, 0.0), &name.to_uppercase(), FontId::proportional(10.8), color, 0.3);
            focus_ring(ui, t, rect, 4.0, &r);
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.edit(second);
            }
        }
        let rect = Rect::from_center_size(row.center(), vec2(27.0, 25.0));
        let r = press(ui, rect, "swap", "Swap colors (X)");
        let (fill, color) = if r.hovered() { (t.hover3, t.text2) } else { (t.hover, t.muted) };
        ui.painter().rect(rect, 4, fill, Stroke::new(1.0, t.track), StrokeKind::Inside);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::ARROWS_UP_DOWN, FontId::proportional(12.0), color);
        focus_ring(ui, t, rect, 4.0, &r);
        if r.on_hover_text("Swap colors (X)").clicked() {
            self.swap();
            self.edit(self.second);
        }
    }

    fn wheel(&mut self, ui: &mut Ui, t: &Look, art: &Art) {
        let [h, s, v] = self.hsv;
        let left = (ui.available_width() - 200.0) / 2.0;
        ui.horizontal(|ui| {
            ui.add_space(left);
            let (rect, r, keys) = area(ui, vec2(200.0, 200.0), h, "Color wheel");
            let c = rect.center();
            image(ui, rect, 100.0, &art.wheel);
            ui.painter().circle_stroke(c, 100.5, Stroke::new(1.0, Color32::from_black_alpha(89)));
            focus_ring(ui, t, rect, 100.0, &r);
            let angle = (h as f32).to_radians();
            ring(ui, c + s as f32 * vec2(angle.cos(), angle.sin()), 7.0);
            let inside = ui.input(|i| i.pointer.press_origin()).is_some_and(|p| p.distance(c) <= 100.0);
            if let Some(p) = held(&r).filter(|_| inside) {
                let d = (p - c) / 100.0;
                let (h, s) = wheel_at(d.x as f64, d.y as f64);
                self.set_hsv([h.round(), s.round(), v]);
            } else if keys != Vec2::ZERO {
                self.set_hsv([(h + keys.x as f64).rem_euclid(360.0), (s + keys.y as f64).clamp(0.0, 100.0), v]);
            }
            r.on_hover_cursor(CursorIcon::Crosshair);
        });
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            ui.add_space(left);
            let [h, s, v] = self.hsv;
            let (rect, r, keys) = area(ui, vec2(200.0, 24.0), v, "Brightness");
            image(ui, rect, 6.0, &art.bright);
            let x = rect.left() + rect.width() * v as f32 / 100.0;
            let mark = Rect::from_center_size(pos2(x, rect.center().y), vec2(3.0, 24.0));
            let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            p.rect(mark, 0, Color32::from_white_alpha(242), Stroke::new(1.0, Color32::from_black_alpha(128)), StrokeKind::Outside);
            focus_ring(ui, t, rect, 6.0, &r);
            if let Some(at) = held(&r) {
                self.set_hsv([h, s, (part(at, rect).x * 100.0).round() as f64]);
            } else if keys != Vec2::ZERO {
                self.set_hsv([h, s, (v + (keys.x + keys.y) as f64).clamp(0.0, 100.0)]);
            }
            r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Brightness");
        });
    }

    fn hex_row(&mut self, ui: &mut Ui, t: &Look) {
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.spacing_mut().item_spacing.x = 4.5;
            let name = ui.label(RichText::new("Hex").size(10.8).color(t.muted));
            ui.label(RichText::new("#").size(10.8).color(t.muted));
            let edit = TextEdit::singleline(&mut self.hex).font(FontId::proportional(11.7)).text_color(t.text).desired_width(76.0).margin(vec2(8.0, 6.0));
            if ui.add(edit).labelled_by(name.id).changed() {
                self.hex = clean_hex(&self.hex);
                if let Some(rgb) = from_hex(&self.hex) {
                    self.set_rgb(rgb);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                let text = if self.more { format!("Less {}", icon::CHEVRON_UP) } else { format!("More {}", icon::CHEVRON_DOWN) };
                self.more ^= button(ui, t, &text, false).clicked();
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                ui.painter().rect(rect, 7, solid(self.color()), Stroke::new(1.0, t.track), StrokeKind::Inside);
                r.on_hover_text(format!("#{}", to_hex(self.color())));
            });
        });
    }

    fn sliders(&mut self, ui: &mut Ui, t: &Look, art: &Art) {
        panel_label(ui, t, "RGB");
        for (i, name) in ["Red", "Green", "Blue"].into_iter().enumerate() {
            let mut rgb = self.color();
            if let Some(v) = slider(ui, t, name, rgb[i] as f64, 255.0, "", None) {
                rgb[i] = v as u8;
                self.set_rgb(rgb);
            }
        }
        ui.add_space(18.0);
        panel_label(ui, t, "HSV");
        for (i, (name, max, unit)) in [("Hue", 360.0, "°"), ("Sat", 100.0, "%"), ("Value", 100.0, "%")].into_iter().enumerate() {
            let mut hsv = self.hsv;
            if let Some(v) = slider(ui, t, name, hsv[i], max, unit, (i == 0).then_some(&art.hues)) {
                hsv[i] = v;
                self.set_hsv(hsv);
            }
        }
    }

    fn shades(&mut self, ui: &mut Ui, t: &Look, art: &Art) {
        let [h, s, v] = self.hsv;
        let (rect, r, keys) = area(ui, vec2(ui.available_width(), 64.0), s, "Shades");
        image(ui, rect, 8.0, &art.shades);
        ui.scope(|ui| {
            ui.shrink_clip_rect(rect);
            ring(ui, rect.lerp_inside(vec2(s as f32, 100.0 - v as f32) / 100.0), 6.0);
        });
        focus_ring(ui, t, rect, 8.0, &r);
        if let Some(at) = held(&r) {
            let at = part(at, rect);
            self.set_hsv(shade(h, at.x as f64, at.y as f64));
        } else if keys != Vec2::ZERO {
            self.set_hsv([h, (s + keys.x as f64).clamp(0.0, 100.0), (v + keys.y as f64).clamp(0.0, 100.0)]);
        }
        r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Click or drag to pick a shade");
    }

    fn palette(&mut self, ui: &mut Ui, t: &Look) {
        let size = (ui.available_width() - 7.0 * 4.5) / 8.0;
        let (grid, _) = ui.allocate_exact_size(vec2(ui.available_width(), size * 6.0 + 5.0 * 4.5), Sense::hover());
        for (i, rgb) in palette().enumerate() {
            let rect = Rect::from_min_size(grid.min + vec2((i % 8) as f32, (i / 8) as f32) * (size + 4.5), Vec2::splat(size));
            let r = press(ui, rect, i, &format!("#{}", to_hex(rgb)));
            let shown = if r.hovered() { rect.scale_from_center(1.12) } else { rect };
            cell(ui, t, shown, rgb);
            if self.color() == rgb || r.has_focus() {
                ui.painter().rect_stroke(shown, 4, Stroke::new(2.0, t.accent), StrokeKind::Outside);
            }
            if r.secondary_clicked() {
                self.second ^= true;
            }
            if r.clicked() || r.secondary_clicked() {
                self.set_rgb(rgb);
            }
            r.on_hover_text("Left-click: set active color. Right-click: set the other color.");
        }
    }
}

fn press(ui: &Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, name: &str) -> Response {
    let r = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// Something to drag in. The arrow keys move it too: right and up are positive.
fn area(ui: &mut Ui, size: Vec2, value: f64, name: &str) -> (Rect, Response, Vec2) {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
    r.widget_info(|| WidgetInfo::slider(true, value, name));
    let mut keys = Vec2::ZERO;
    if r.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        keys = ui.input(|i| {
            let n = |k| i.num_presses(k) as f32;
            vec2(n(Key::ArrowRight) - n(Key::ArrowLeft), n(Key::ArrowUp) - n(Key::ArrowDown))
        });
    }
    (rect, r, keys)
}

fn held(r: &Response) -> Option<Pos2> {
    r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on())
}

/// Where a point lies in a rectangle, both ways from 0 to 1.
fn part(p: Pos2, rect: Rect) -> Vec2 {
    ((p - rect.min) / rect.size()).clamp(Vec2::ZERO, Vec2::splat(1.0))
}

fn image(ui: &Ui, rect: Rect, radius: f32, texture: &TextureHandle) {
    ui.painter().add(epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture.id(), FULL));
}

fn focus_ring(ui: &Ui, t: &Look, rect: Rect, radius: f32, r: &Response) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(1.0), radius + 1.0, Stroke::new(2.0, t.accent), StrokeKind::Outside);
    }
}

/// The round white marker with a dark edge.
fn ring(ui: &Ui, at: Pos2, radius: f32) {
    ui.painter().circle_stroke(at, radius - 1.0, Stroke::new(2.0, Color32::WHITE));
    ui.painter().circle_stroke(at, radius + 0.5, Stroke::new(1.0, Color32::from_black_alpha(128)));
}

fn cell(ui: &Ui, t: &Look, rect: Rect, rgb: Rgb) {
    ui.painter().rect_stroke(rect, 4, Stroke::new(1.0, t.track), StrokeKind::Outside);
    ui.painter().rect(rect, 4, solid(rgb), Stroke::new(1.0, Color32::from_black_alpha(89)), StrokeKind::Inside);
}

fn panel_label(ui: &mut Ui, t: &Look, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
    spaced(ui, rect.left_center(), &text.to_uppercase(), bold(10.2), t.muted, 0.4);
}

/// One row of the RGB and HSV panels: a name, a track and a number. Returns the new value when it was moved.
fn slider(ui: &mut Ui, t: &Look, name: &str, value: f64, max: f64, unit: &str, track: Option<&TextureHandle>) -> Option<f64> {
    let mut new = value;
    ui.add_space(7.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.5;
        let row = ui.max_rect();
        let (tag, _) = ui.allocate_exact_size(vec2(48.0, 24.0), Sense::hover());
        ui.painter().text(tag.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(10.8), t.muted);
        let end = if unit.is_empty() { 0.0 } else { 16.5 };
        let (rect, r, keys) = area(ui, vec2(row.width() - 48.0 - 52.0 - 15.0 - end, 14.0), value, name);
        let line = Rect::from_center_size(rect.center(), vec2(rect.width(), 5.0));
        match track {
            Some(tex) => image(ui, line, 3.0, tex),
            None => _ = ui.painter().rect_filled(line, 3, t.track),
        }
        // The knob stays inside the track, so its centre travels a little less than the full width.
        let travel = line.shrink2(vec2(6.5, 0.0));
        if let Some(p) = held(&r) {
            new = (part(p, travel).x as f64 * max).round();
        }
        new = (new + (keys.x + keys.y) as f64).clamp(0.0, max);
        let knob = pos2(travel.left() + travel.width() * (new / max) as f32, line.center().y);
        ui.painter().circle(knob, 5.5, t.accent, Stroke::new(2.0, t.text));
        focus_ring(ui, t, rect, 7.0, &r);
        r.on_hover_cursor(CursorIcon::PointingHand);
        ui.style_mut().override_font_id = Some(FontId::proportional(10.5));
        let number = ui.add_sized([52.0, 22.0], DragValue::new(&mut new).range(0.0..=max).max_decimals(0));
        number.widget_info(|| WidgetInfo::drag_value(true, new));
        if !unit.is_empty() {
            ui.label(RichText::new(unit).font(bold(10.8)).color(t.muted));
        }
    });
    let new = new.round();
    (new != value).then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values were printed by utils/hue.js and the picker code in RecolorEditor.vue.
    #[test]
    fn converts_like_the_vue_editor() {
        for (rgb, hsv) in [
            ([255, 51, 85], [350.0, 80.0, 100.0]), ([128, 128, 128], [0.0, 0.0, 50.0]), ([0, 0, 0], [0.0, 0.0, 0.0]),
            ([18, 52, 86], [210.0, 79.0, 34.0]), ([7, 200, 199], [180.0, 97.0, 78.0]), ([255, 0, 1], [360.0, 100.0, 100.0]),
            ([90, 60, 200], [253.0, 70.0, 78.0]),
        ] {
            assert_eq!(rgb_to_hsv(rgb).map(f64::round), hsv);
        }
        for (hsv, rgb) in [
            ([349.0, 80.0, 100.0], [255, 51, 88]), ([210.0, 79.0, 34.0], [18, 52, 87]), ([360.0, 100.0, 100.0], [255, 0, 0]),
            ([123.0, 45.0, 67.0], [94, 171, 98]), ([299.0, 1.0, 99.0], [252, 250, 252]), ([59.0, 50.0, 50.0], [128, 126, 64]),
        ] {
            assert_eq!(hsv_to_rgb(hsv), rgb);
        }
        assert_eq!(clean_hex("#12xaBcdef"), "12ABCD");
        assert_eq!((from_hex("12ABCD"), from_hex("12ABC"), from_hex("")), (Some([0x12, 0xab, 0xcd]), None, None));
    }

    #[test]
    fn palette_and_shades_match_the_vue_editor() {
        let all: Vec<_> = palette().map(to_hex).collect();
        assert_eq!(all.join(" "), "f57a7a f5cc7a ccf57a 7af57a 7af5cc 7accf5 7a7af5 f57af5 f51818 f5ab18 abf518 18f518 18f5ab 18abf5 1818f5 f518f5 \
            e00000 e09600 96e000 00e000 00e096 0096e0 0000e0 e000e0 b30000 b37700 77b300 00b300 00b377 0077b3 0000b3 b300b3 \
            800000 805500 558000 008000 008055 005580 000080 800080 470000 473000 304700 004700 004730 003047 000047 470047");
        for (x, y, hex) in [(0, 0, "ffffff"), (359, 0, "00aaff"), (180, 32, "3e687d"), (90, 10, "a1c4d6"), (300, 50, "092736"), (359, 63, "000000")] {
            assert_eq!(to_hex(hsv_to_rgb(shade(200.0, x as f64 / 359.0, y as f64 / 63.0))), hex);
        }
    }

    #[test]
    fn black_keeps_its_hue_until_the_colour_changes_elsewhere() {
        let mut p = Panel::default();
        assert_eq!((p.primary, p.secondary), ([255; 4], [0, 0, 0, 255]));
        p.set_rgb([0, 170, 255]);
        p.set_hsv([p.hsv[0], p.hsv[1], 0.0]);
        assert_eq!((p.primary, p.hsv), ([0, 0, 0, 255], [200.0, 100.0, 0.0]));
        assert_eq!(p.color(), p.seen);
        p.edit(true);
        assert_eq!(p.hsv, [0.0; 3]);
        p.set_rgb([255, 0, 0]);
        assert_eq!((p.primary, p.secondary), ([0, 0, 0, 255], [255, 0, 0, 255]));
    }

    /// Runs one frame and returns the centre of every named widget.
    fn frame(p: &mut Panel, ctx: &Context, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 1300.0))), events, focused: true, ..Default::default() };
        let look = Look::new(true, &Appearance::default());
        let mut out = ctx.run_ui(input, |ui| p.ui(ui, &look));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        nodes.iter().filter_map(|(_, n)| {
            let b = n.bounds()?;
            Some((n.label()?.to_owned(), pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)))
        }).collect()
    }

    fn click(p: &mut Panel, ctx: &Context, name: &str, offset: Vec2, button: PointerButton) {
        let all = frame(p, ctx, vec![]);
        let pos = all.iter().find(|w| w.0.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {all:?}")).1 + offset;
        frame(p, ctx, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(p, ctx, vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }
    }

    #[test]
    fn works_with_mouse_and_keyboard() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut fonts = FontDefinitions::default();
        fonts.families.insert(FontFamily::Name("bold".into()), fonts.families[&FontFamily::Proportional].clone());
        ctx.set_fonts(fonts);
        let mut p = Panel::default();
        frame(&mut p, &ctx, vec![]);
        // Tab reaches a swatch and Enter opens it.
        let key = |key| vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
        frame(&mut p, &ctx, key(Key::Tab));
        frame(&mut p, &ctx, key(Key::Enter));
        assert!(p.is_open() && p.second);
        for _ in 0..3 {
            frame(&mut p, &ctx, vec![]);
        }
        p.primary = [0, 170, 255, 255];
        p.edit(false);
        // The editor changes the colour while the dialog is open.
        p.primary = [255, 0, 0, 255];
        frame(&mut p, &ctx, vec![]);
        assert_eq!((p.hsv, p.hex.as_str()), ([0.0, 100.0, 100.0], "ff0000"));
        frame(&mut p, &ctx, key(Key::Escape));
        assert!(!p.is_open() && p.art.is_none());
        let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
        click(&mut p, &ctx, "Foreground (primary)", vec2(-8.0, -8.0), left);
        assert!(p.is_open() && !p.second);
        click(&mut p, &ctx, "Color wheel", vec2(0.0, 50.0), left);
        assert_eq!(p.hsv, [90.0, 50.0, 100.0]);
        click(&mut p, &ctx, "Color wheel", vec2(98.0, 98.0), left);
        assert_eq!(p.hsv, [90.0, 50.0, 100.0], "the corners outside the wheel do nothing");
        click(&mut p, &ctx, "Brightness", Vec2::ZERO, left);
        assert_eq!(p.hsv, [90.0, 50.0, 50.0]);
        click(&mut p, &ctx, "Shades", vec2(0.0, 40.0), left);
        assert_eq!(p.hsv, [90.0, 50.0, 50.0], "below the panel");
        click(&mut p, &ctx, "#e09600", Vec2::ZERO, left);
        click(&mut p, &ctx, "#0096e0", Vec2::ZERO, right);
        assert_eq!((p.primary, p.secondary, p.second), ([0xe0, 0x96, 0, 255], [0, 0x96, 0xe0, 255], true));
        click(&mut p, &ctx, "Foreground", Vec2::ZERO, left);
        click(&mut p, &ctx, "More", Vec2::ZERO, left);
        click(&mut p, &ctx, "Red", Vec2::ZERO, left);
        assert_eq!(p.primary, [128, 0x96, 0, 255]);
        // Tab goes from the top through both slots to the wheel, where the arrow keys turn the hue.
        assert_eq!(p.hsv, [69.0, 100.0, 59.0]);
        frame(&mut p, &ctx, key(Key::Tab));
        for _ in 0..20 {
            frame(&mut p, &ctx, key(Key::ArrowRight));
            if p.hsv[0] != 69.0 {
                break;
            }
            frame(&mut p, &ctx, key(Key::Tab));
        }
        assert_eq!(p.hsv, [70.0, 100.0, 59.0]);
        click(&mut p, &ctx, &format!("{} Close", icon::XMARK), Vec2::ZERO, left);
        assert!(!p.is_open());
    }
}

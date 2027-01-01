#![windows_subsystem = "windows"]
mod backend;
mod cx;
mod discord;
mod icon;
mod local;
mod look;
mod pages;
mod settings;

use backend::{Reply, ready};
use cx::{Cx, clear_temp};
use eframe::egui::{self, viewport::ResizeDirection as Dir, *};
use look::{Appearance, Painter, bold, button, semi, spaced};
use pages::*;
use serde_json::{Value, json};
use settings::Settings;

const NAV: &[(&str, &[(&str, &str)])] = &[
    ("Dashboard", &[(icon::HOUSE, HOME), (icon::CLOCK, "Recent Packs")]),
    ("Tools", &[
        (icon::BOX_OPEN, PORTER), (icon::FOLDER_OPEN, MULTI), (icon::PALETTE, EDITOR),
        (icon::VIDEO, ANIMATOR), (icon::CLOUD_SUN, SKY), (icon::EYE, VIEWER),
        (icon::FILE_LINES, "Manifest"), (icon::CLIPBOARD_CHECK, "Pack Check"),
    ]),
    ("App", &[
        (icon::CIRCLE_INFO, "About"), (icon::CLIPBOARD_LIST, "Changelog"), (icon::SWATCHBOOK, "Appearance"),
        (icon::GEAR, "Settings"), (icon::ENVELOPE, "Contact"),
    ]),
];
pub const HOME: &str = "Home";
pub const PORTER: &str = "Pack Porter";
pub const MULTI: &str = "Multi-Pack Porter";
pub const EDITOR: &str = "Pack Editor";
pub const VIEWER: &str = "Pack Viewer";
pub const SKY: &str = "Sky Converter";
pub const ANIMATOR: &str = "Animated Inventory";

struct Mew {
    cx: Cx,
    painter: Painter,
    update: Update,
    home: info::Home,
    recent: info::Recent,
    changelog: info::Changelog,
    porter: porter::Porter,
    multi: porter::Multi,
    settings: pages::settings::Settings,
    check: check::Page,
    manifest: manifest::Page,
    sky: sky::Page,
    animator: animator::Page,
    recolor: recolor::Page,
    editor: editor::Page,
    viewer: viewer::Page,
    logo: TextureHandle,
    ball: [TextureHandle; 2],
    ball_hue: f32,
}

/// The "new version" notice, shared by the banner and the About page.
#[derive(Default)]
pub struct Update {
    asked: Option<Reply>,
    asked_version: Option<Reply>,
    starting: Option<Reply>,
    version: String,
    current: String,
    failed: String,
    dismissed: bool,
    /// The new build is in place: it starts once this one has closed.
    restart: bool,
}

impl Update {
    /// Returns true once, when MEW has to close for the new build.
    fn poll(&mut self) -> bool {
        if let Some(Ok(v)) = ready(&mut self.asked) {
            if v["needsUpdate"] == true {
                self.version = v["latestVersion"].as_str().unwrap_or_default().into();
            }
        }
        if let Some(Ok(v)) = ready(&mut self.asked_version) {
            self.current = v.as_str().unwrap_or_default().into();
        }
        match self.starting.as_ref().and_then(Reply::take) {
            // `starting` stays set, so the button cannot be pressed again while MEW closes.
            Some(Ok(_)) if !self.restart => self.restart = true,
            Some(Err(e)) if !self.restart => (self.failed, self.starting) = (e, None),
            _ => return false,
        }
        self.restart
    }

    pub fn available(&self) -> bool {
        !self.version.is_empty()
    }

    pub fn start(&mut self, cx: &Cx) {
        if self.starting.is_none() {
            self.failed.clear();
            self.starting = cx.call("StartUpdate", json!([]));
        }
    }

    fn banner(&mut self, ui: &mut Ui, cx: &Cx) {
        let t = cx.look;
        let (mut start, mut close_clicked) = (false, false);
        Sides::new().height(31.0).shrink_left().truncate().show(
            ui,
            |ui| {
                ui.label(RichText::new(icon::DOWNLOAD).size(13.0).color(t.accent));
                let mut text = text::LayoutJob::default();
                let mut add = |s: &str, font, color| text.append(s, 0.0, TextFormat { font_id: font, color, ..Default::default() });
                let plain = FontId::proportional(12.0);
                if !self.failed.is_empty() {
                    add(&format!("Update failed — {}", self.failed), plain, t.text2);
                } else {
                    add("A new version (", plain.clone(), t.text2);
                    add(&format!("v{}", self.version), bold(12.0), t.accent);
                    add(") is available!", plain, t.text2);
                }
                ui.add(Label::new(text).truncate());
            },
            |ui| {
                let close = ui.add(Button::new(RichText::new(icon::XMARK).size(12.75).color(t.dim)).frame(false)).on_hover_text("Dismiss");
                close_clicked = close.clicked();
                let pad = vec2(11.25, 3.75);
                if !self.failed.is_empty() {
                    if look::button_in(ui, &t, "View on GitHub", false, 12.75, pad, None).clicked() {
                        drop(cx.call("OpenDownloadLink", json!([format!("{}/releases", info::GITHUB)])));
                    }
                    if look::button_in(ui, &t, &format!("{} Retry", icon::ROTATE_RIGHT), false, 12.75, pad, None).clicked() {
                        start = true;
                    }
                } else {
                    ui.add_enabled_ui(self.starting.is_none(), |ui| {
                        start = look::button_in(ui, &t, &format!("{} Update now", icon::ARROW_UP), false, 12.75, pad, None).clicked();
                    });
                }
            },
        );
        self.dismissed = close_clicked && self.starting.is_none();
        if start {
            self.start(cx);
        }
    }
}

/// Turns a picture's colours around the wheel, as CSS hue-rotate does.
fn hue_rotate(img: &mut image::RgbaImage, degrees: f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    const LUMA: [f32; 3] = [0.213, 0.715, 0.072];
    const TURN: [[f32; 3]; 3] = [[-0.213, -0.715, 0.928], [0.143, 0.140, -0.283], [-0.787, 0.715, 0.072]];
    for p in img.pixels_mut() {
        let old = p.0.map(f32::from);
        for row in 0..3 {
            let sum: f32 = (0..3).map(|col| {
                let same = if row == col { 1.0 } else { 0.0 };
                old[col] * (LUMA[col] + cos * (same - LUMA[col]) + sin * TURN[row][col])
            }).sum();
            p.0[row] = sum.round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn texture(ctx: &Context, name: &str, png: &[u8], hue: f32, options: TextureOptions) -> TextureHandle {
    let mut img = image::load_from_memory(png).expect("bundled image").into_rgba8();
    hue_rotate(&mut img, hue);
    let size = [img.width() as usize, img.height() as usize];
    ctx.load_texture(name, ColorImage::from_rgba_unmultiplied(size, &img), options)
}

/// The Poke Ball for the light and the dark theme, turned with the accent.
fn balls(ctx: &Context, hue: f32) -> [TextureHandle; 2] {
    [&include_bytes!("../assets/pokeball.png")[..], include_bytes!("../assets/pokeball-dark.png")]
        .map(|png| texture(ctx, "ball", png, hue - look::DEFAULT_HUE, TextureOptions::NEAREST))
}

impl Mew {
    fn new(ctx: &Context) -> Result<Self, String> {
        // The current app has no page zoom either.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (settings, loaded) = Settings::load(settings::data_dir().join("Settings").join("settings.json"));
        let appearance = Appearance::load();
        let mut painter = Painter::default();
        let look = painter.look(ctx, settings.text("theme") != "light", &appearance);
        let mut cx = Cx::new(ctx, settings, appearance, look, HOME);
        if let Err(e) = loaded {
            cx.error(format!("Your settings could not be read, so defaults are shown: {e}"));
        }
        cx.discord("Browsing MEW", "Minecraft Bedrock Texture Pack Manager");
        // Clears old editor sessions and fetches the 3D view's vanilla textures; quick once they are there.
        drop(cx.call("Startup", json!([])));
        let update = Update { asked: cx.call("CheckForUpdate", json!([])), asked_version: cx.call("GetVersion", json!([])), ..Default::default() };
        Ok(Self {
            cx,
            painter,
            update,
            home: Default::default(),
            recent: Default::default(),
            changelog: Default::default(),
            porter: Default::default(),
            multi: Default::default(),
            settings: Default::default(),
            check: Default::default(),
            manifest: Default::default(),
            sky: Default::default(),
            animator: Default::default(),
            recolor: Default::default(),
            editor: Default::default(),
            viewer: Default::default(),
            logo: texture(ctx, "logo", include_bytes!("../assets/logo-small.png"), 0.0, TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear))),
            ball: balls(ctx, look.hue),
            ball_hue: look.hue,
        })
    }

    fn title_bar(&self, ui: &mut Ui) {
        let t = &self.cx.look;
        let bar = ui.max_rect();
        let drag = ui.interact(bar, ui.scope_id().with("drag"), Sense::click_and_drag());
        let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        if drag.double_clicked() {
            ui.send_viewport_cmd(ViewportCommand::Maximized(!max));
        } else if drag.drag_started() {
            ui.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let p = ui.painter();
        let edge = Stroke::new(2.0, t.accent_dark);
        t.blur_at(ui, bar);
        p.rect_filled(bar, 0, t.bar()[0]);
        p.hline(bar.x_range(), bar.bottom() - 1.0, edge);
        let ball = Rect::from_min_size(bar.min + vec2(4.0, 2.0), Vec2::splat(28.0));
        p.image(self.ball[t.dark as usize].id(), ball, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        let mid = bar.center().y - 1.0;
        let end = spaced(ui, pos2(bar.left() + 46.0, mid - 1.0), &self.cx.page.to_uppercase(), bold(11.7), Color32::WHITE, 1.4);
        p.vline(end + 15.0, bar.y_range(), edge);

        let mut x = bar.right() - 36.0;
        for (glyph, name, cmd) in [
            (icon::XMARK, "Close", ViewportCommand::Close),
            if max { (icon::CLONE, "Restore", ViewportCommand::Maximized(false)) } else { (icon::EXPAND, "Maximise", ViewportCommand::Maximized(true)) },
            (icon::MINUS, "Minimise", ViewportCommand::Minimized(true)),
        ] {
            let rect = Rect::from_min_size(pos2(x, mid - 11.0), vec2(28.0, 22.0));
            let r = ui.interact(rect, ui.scope_id().with(name), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            if r.hovered() || r.has_focus() {
                let fill = if name == "Close" { t.accent_dark } else { Color32::from_black_alpha(46) };
                p.rect(rect, 4, fill, edge, StrokeKind::Inside);
            }
            let sink = if r.is_pointer_button_down_on() { 1.0 } else { 0.0 };
            p.text(rect.center() + vec2(0.0, sink), Align2::CENTER_CENTER, glyph, FontId::proportional(12.0), Color32::WHITE);
            if r.on_hover_text(name).clicked() {
                ui.send_viewport_cmd(cmd);
            }
            x -= 32.0;
        }
        p.vline(x + 23.0, bar.y_range(), edge);
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let t = self.cx.look;
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        let frame = Rect::from_min_size(head.min + vec2(4.0, 0.0), Vec2::splat(38.0));
        ui.painter().rect(frame, 10, t.accent_soft, Stroke::new(1.0, t.accent_border), StrokeKind::Inside);
        let size = self.logo.resolution_vec2();
        let logo = Rect::from_center_size(frame.center(), size * (32.0 / size.max_elem()));
        ui.painter().image(self.logo.id(), logo, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        spaced(ui, frame.right_top() + vec2(10.0, 9.0), "MEW", bold(15.0), t.text, 0.2);
        spaced(ui, frame.right_top() + vec2(10.0, 30.4), "BEDROCK PACK TOOLS", FontId::proportional(9.5), t.muted, 0.6);
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, t.line));
        ui.add_space(12.0);

        ui.spacing_mut().item_spacing.y = 1.0;
        let foot = ui.max_rect();
        ui.painter().hline(foot.x_range(), foot.bottom() - 24.0, Stroke::new(1.0, t.line));
        let version = if self.update.current.is_empty() { "—" } else { &self.update.current };
        spaced(ui, foot.left_bottom() + vec2(4.0, -8.4), &format!("v{version}"), FontId::proportional(10.0), t.version, 0.3);
        let room = ui.available_height() - 25.0;
        ScrollArea::vertical().max_height(room).auto_shrink(false).show(ui, |ui| for (title, items) in NAV {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.5), Sense::hover());
            spaced(ui, rect.left_center() + vec2(12.0, -2.5), &title.to_uppercase(), bold(9.0), t.muted, 0.9);
            for (glyph, name) in *items {
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), Sense::click());
                let rect = rect.shrink2(vec2(2.0, 0.0));
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, *name));
                let active = self.cx.page == *name;
                let (font, color) = if active { (semi(12.5), if self.cx.appearance.neutral { t.text } else { t.accent_light })
                } else {
                    (FontId::proportional(12.5), if r.hovered() { t.text2 } else { t.muted })
                };
                let p = ui.painter();
                if active {
                    p.rect_filled(rect, 8, t.accent_soft);
                    p.rect_filled(Rect::from_min_max(rect.min + vec2(0.0, 8.0), pos2(rect.left() + 3.0, rect.bottom() - 8.0)), 2, t.accent);
                } else if r.hovered() {
                    p.rect_filled(rect, 8, t.hover);
                }
                if r.has_focus() {
                    p.rect_stroke(rect, 8, Stroke::new(2.0, t.accent), StrokeKind::Inside);
                }
                p.text(rect.left_center() + vec2(22.0, 0.0), Align2::CENTER_CENTER, *glyph, FontId::proportional(16.0), if active { t.accent } else { color });
                spaced(ui, rect.left_center() + vec2(43.0, -1.2), &name.to_uppercase(), font, color, 0.375);
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.cx.go = Some(name);
                }
            }
            ui.add_space(10.0);
        });
    }

    fn content(&mut self, ui: &mut Ui) {
        let cx = &mut self.cx;
        match cx.page {
            HOME => self.home.ui(ui, cx),
            "Recent Packs" => self.recent.ui(ui, cx),
            PORTER => self.porter.ui(ui, cx),
            MULTI => self.multi.ui(ui, cx),
            "About" => info::about(ui, cx, &mut self.update),
            "Changelog" => self.changelog.ui(ui, cx),
            "Appearance" => appearance::ui(ui, cx, &self.painter, &self.ball[0]),
            "Settings" => self.settings.ui(ui, cx),
            "Contact" => info::contact(ui, cx),
            EDITOR if cx.edit.is_some() => self.editor.ui(ui, cx),
            EDITOR => self.recolor.ui(ui, cx),
            ANIMATOR => self.animator.ui(ui, cx),
            SKY => self.sky.ui(ui, cx),
            VIEWER => self.viewer.ui(ui, cx),
            "Manifest" => self.manifest.ui(ui, cx),
            "Pack Check" => self.check.ui(ui, cx),
            _ => unreachable!("every page in NAV is listed above"),
        }
    }

    /// The small card that follows a job while another page is open.
    fn notification(&mut self, ctx: &Context) {
        let cx = &mut self.cx;
        if cx.job.source == cx.page {
            cx.job.dismissed = false;
            return;
        }
        if !cx.job.active() || cx.job.dismissed {
            return;
        }
        let t = cx.look;
        let area = Area::new(Id::unique("job")).anchor(Align2::RIGHT_BOTTOM, vec2(-17.0, -17.0)).order(Order::Foreground);
        let mut hide = false;
        area.show(ctx, |ui| {
            // The card itself lies under its buttons, so they get their own clicks.
            let card = ui.scope_builder(UiBuilder::new().sense(Sense::click()), |ui| {
                look::panel(ui, &t, 320.0, Margin { left: 17, right: 17, top: 14, bottom: 14 }, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    Sides::new().show(
                        ui,
                        |ui| {
                            look::status_dot(ui, &t, 14.0, cx.job.done.then(|| !cx.job.failed()));
                            look::heading(ui, cx.job.source, 12.75, t.accent);
                        },
                        |ui| hide = ui.add(Button::new(RichText::new(icon::XMARK).size(12.0).color(t.dim)).frame(false)).on_hover_text("Hide").clicked(),
                    );
                    ui.add(Label::new(RichText::new(cx.job.status()).size(11.25).color(t.text2)).truncate().selectable(false));
                    look::bar_in(ui, &t, cx.job.percent, 6.0);
                    let multi = cx.job.source == MULTI;
                    let small = |s: String| Label::new(RichText::new(s).size(10.5).color(t.dim)).selectable(false);
                    Sides::new().show(ui, |ui| ui.add(small(format!("{}%", cx.job.percent))), |ui| if multi && cx.job.total > 0 {
                        ui.add(small(format!("{} / {} packs", cx.job.completed, cx.job.total)));
                    });
                    if !cx.job.packs.is_empty() {
                        porter::pack_list(ui, cx, 110.0);
                    }
                    if multi && cx.job.running() && button(ui, &t, "Cancel", false).clicked() {
                        cx.cancel_job();
                    }
                });
            }).response.on_hover_cursor(CursorIcon::PointingHand);
            card.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Open {}", cx.job.source)));
            if card.clicked() {
                cx.go = Some(cx.job.source);
            }
        });
        cx.job.dismissed = hide;
    }
}

/// The window has no system frame, so its edges have to start resizing themselves.
fn resize_edges(ui: &Ui) {
    let (pos, pressed, max) = ui.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed(), i.viewport().maximized.unwrap_or(false)));
    let (Some(p), false) = (pos, max) else { return };
    let r = ui.ctx().content_rect().shrink(5.0);
    let (w, e, n, s) = (p.x < r.left(), p.x > r.right(), p.y < r.top(), p.y > r.bottom());
    let (dir, cursor) = match (w, e, n, s) {
        (true, _, true, _) => (Dir::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, _, true) => (Dir::SouthEast, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (Dir::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (Dir::SouthWest, CursorIcon::ResizeNeSw),
        (true, ..) => (Dir::West, CursorIcon::ResizeHorizontal),
        (_, true, ..) => (Dir::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (Dir::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (Dir::South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ui.ctx().set_cursor_icon(cursor);
    if pressed {
        ui.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

impl eframe::App for Mew {
    // Runs while minimised too, so the editor's saves go on and closing the window waits for them.
    fn logic(&mut self, _: &Context, _: &mut eframe::Frame) {
        self.editor.tick(&mut self.cx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let dark = self.cx.settings.text("theme") != "light";
        self.cx.look = self.painter.look(ui.ctx(), dark, &self.cx.appearance);
        self.cx.tick();
        if self.update.poll() {
            // Closing waits for the editor's saves, so the restart happens in `on_exit`.
            ui.send_viewport_cmd(ViewportCommand::Close);
        }
        for (name, data) in &self.cx.events {
            match (name.as_str(), data) {
                ("open-url", Value::String(url)) => open_url(url),
                ("quit", _) => ui.send_viewport_cmd(ViewportCommand::Close),
                _ => {}
            }
        }
        self.cx.show_popups();

        if self.ball_hue != self.cx.look.hue {
            self.ball_hue = self.cx.look.hue;
            self.ball = balls(ui.ctx(), self.ball_hue);
        }

        self.painter.paint_backdrop(ui, ui.ctx().content_rect());
        let bare = Frame::new();
        Panel::top("title").frame(bare).exact_size(34.0).show_separator_line(false).show(ui, |ui| self.title_bar(ui));
        if self.update.available() && !self.update.dismissed {
            let t = self.cx.look;
            let banner = Panel::top("update").frame(bare.fill(t.glow2).inner_margin(Margin::symmetric(15, 7))).show_separator_line(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                self.update.banner(ui, &self.cx);
            });
            let rect = banner.response.rect;
            ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.accent_border));
        }
        let right = self.cx.appearance.right;
        let margin = Margin { left: if right { 2 } else { 10 }, right: if right { 10 } else { 2 }, top: 10, bottom: 10 };
        let side = if right { Panel::right("nav-right") } else { Panel::left("nav") };
        side.frame(bare.inner_margin(margin)).exact_size(244.0).resizable(false).show_separator_line(false).show(ui, |ui| {
            let t = self.cx.look;
            let size = ui.available_size();
            look::panel(ui, &t, size.x, Margin { left: 14, right: 14, top: 16, bottom: 14 }, |ui| {
                ui.set_min_height(size.y - 30.0);
                self.sidebar(ui);
            });
        });
        // Before the page, so the page sees every request to leave it and can free its pictures.
        self.notification(ui.ctx());
        // The editor fills the page to its edges.
        let edge = if self.cx.page == EDITOR && self.cx.edit.is_some() { 0 } else { 6 };
        CentralPanel::default().frame(bare.inner_margin(edge)).show(ui, |ui| self.content(ui));
        self.cx.entered = false;
        if let Some(page) = self.cx.go.take().filter(|p| *p != self.cx.page) {
            self.settings.flush(&mut self.cx);
            self.cx.page = page;
            self.cx.entered = true;
            ui.ctx().request_repaint();
        }
        resize_edges(ui);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.settings.flush(&mut self.cx);
        if self.update.restart && let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).spawn();
        }
    }

    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        self.cx.look.body.to_normalized_gamma_f32()
    }
}

/// Opens a web link in the default browser. Anything that is not a web link is ignored.
fn open_url(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = std::process::Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(url).spawn();
    }
}

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo-small.png")).expect("bundled icon");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MEW")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([800.0, 600.0])
            .with_decorations(false)
            .with_icon(icon),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native("mew-native", options, Box::new(|cc| match Mew::new(&cc.egui_ctx) {
        Ok(mew) => Ok(Box::new(mew)),
        Err(e) => {
            rfd::MessageDialog::new().set_title("MEW").set_description(&e).set_level(rfd::MessageLevel::Error).show();
            Err(e.into())
        }
    }));
    clear_temp();
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn hue_turns_like_css() {
        let turned = |deg| {
            let mut img = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 9]));
            super::hue_rotate(&mut img, deg);
            img[(0, 0)].0
        };
        assert_eq!(turned(0.0), [255, 0, 0, 9]);
        assert_eq!(turned(360.0), [255, 0, 0, 9]);
        // What browsers give for red turned by 120 degrees.
        assert_eq!(turned(120.0), [0, 113, 0, 9]);
    }
}

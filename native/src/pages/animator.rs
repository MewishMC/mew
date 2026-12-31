//! Animated Inventory: the native version of AnimatedInventory.vue.
use crate::{ANIMATOR, backend::*, cx::*, look::*};
use eframe::egui::*;
use egui_phosphor::fill as icon;
use image::{AnimationDecoder, DynamicImage, RgbaImage, codecs::gif::GifDecoder, imageops};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        mpsc::{Receiver, channel},
    },
};

const MEDIA: &[&str] = &["gif", "png", "jpg", "jpeg"];
const DURATIONS: &[&str] = &["0.05", "0.06", "0.07", "0.08", "0.09"];
/// The most frames animator.go keeps.
const MAX_FRAMES: usize = 40;
const COLUMNS: usize = 8;
/// The preview's size in points, in the shape of the 352 x 332 inventory frame.
const SHOWN: Vec2 = vec2(70.0, 66.0);

pub struct Page {
    media: Option<Media>,
    preview: Option<Preview>,
    overlay: Option<PathBuf>,
    use_overlay: bool,
    duration: &'static str,
    transparent: bool,
    fill: [u8; 3],
    targets: Vec<Target>,
    drawer: Option<Drawer>,
    /// The uploaded pack being checked. It outlives the drawer so its session is always deleted.
    checking: Option<Reply>,
    checked: PathBuf,
    show_progress: bool,
    reset_at: Option<f64>,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            media: None, preview: None, overlay: None, use_overlay: true, duration: "0.06", transparent: true, fill: [0; 3],
            targets: vec![], drawer: None, checking: None, checked: PathBuf::new(), show_progress: false, reset_at: None,
        }
    }
}

struct Media {
    path: PathBuf,
    size: String,
    still: bool,
}

/// The chosen picture's frames, cropped as the pack will show them, in one texture.
struct Preview {
    decoded: Receiver<(ColorImage, usize)>,
    sheet: Option<(TextureHandle, usize)>,
    /// Dropping this stops the decoder.
    _alive: Arc<()>,
}

impl Preview {
    fn start(ctx: &Context, media: &Media) -> Self {
        let (tx, decoded) = channel();
        let alive = Arc::new(());
        let (path, still, ctx, watch) = (media.path.clone(), media.still, ctx.clone(), Arc::downgrade(&alive));
        std::thread::spawn(move || {
            if let Some(sheet) = decode_frames(&path, still, SHOWN * ctx.pixels_per_point(), &watch) {
                let _ = tx.send(sheet);
                ctx.request_repaint();
            }
        });
        Self { decoded, sheet: None, _alive: alive }
    }

    fn paint(&mut self, ui: &Ui, t: &Look, rect: Rect, fill: Option<Color32>, seconds: f64) {
        if let Ok((image, count)) = self.decoded.try_recv() {
            self.sheet = Some((ui.ctx().load_texture("animator-preview", image, TextureOptions::LINEAR), count));
        }
        let Some((sheet, count)) = &self.sheet else { return };
        let p = ui.painter();
        p.rect_filled(rect, 0, fill.unwrap_or(t.checker[0]));
        if fill.is_none() {
            let half = rect.size() / 10.0;
            for i in (0..100).filter(|i| (i / 10 + i % 10) % 2 == 0) {
                p.rect_filled(Rect::from_min_size(rect.min + half * vec2((i % 10) as f32, (i / 10) as f32), half), 0, t.checker[1]);
            }
        }
        let now = ui.input(|i| i.time);
        let frame = (now / seconds) as usize % count;
        if *count > 1 {
            ui.ctx().request_repaint_after_secs((seconds - now % seconds) as f32);
        }
        let grid = vec2(COLUMNS as f32, count.div_ceil(COLUMNS) as f32);
        let cell = Vec2::splat(1.0) / grid;
        let uv = Rect::from_min_size((cell * vec2((frame % COLUMNS) as f32, (frame / COLUMNS) as f32)).to_pos2(), cell);
        // Half a pixel in, so the neighbouring frames do not bleed over the edge.
        p.image(sheet.id(), rect, uv.shrink2(vec2(0.5, 0.5) / sheet.resolution_vec2()), Color32::WHITE);
    }
}

/// Every frame at `size` pixels, filled and centred like fitFrameToCanvas in animator.go, laid out in rows.
fn decode_frames(path: &Path, still: bool, size: Vec2, alive: &Weak<()>) -> Option<(ColorImage, usize)> {
    let (w, h) = (size.x.round() as u32, size.y.round() as u32);
    let fit = |frame: DynamicImage| frame.resize_to_fill(w, h, imageops::FilterType::Triangle).into_rgba8();
    let file = BufReader::new(File::open(path).ok()?);
    let frames: Vec<RgbaImage> = if still {
        vec![fit(image::ImageReader::new(file).with_guessed_format().ok()?.decode().ok()?)]
    } else {
        let all = GifDecoder::new(file).ok()?.into_frames().take(MAX_FRAMES);
        all.map_while(|f| f.ok().filter(|_| alive.strong_count() > 0)).map(|f| fit(f.into_buffer().into())).collect()
    };
    if frames.is_empty() {
        return None;
    }
    let mut sheet = RgbaImage::new(w * COLUMNS as u32, h * frames.len().div_ceil(COLUMNS) as u32);
    for (i, frame) in frames.iter().enumerate() {
        imageops::replace(&mut sheet, frame, ((i % COLUMNS) as u32 * w).into(), ((i / COLUMNS) as u32 * h).into());
    }
    Some((ColorImage::from_rgba_unmultiplied([sheet.width() as usize, sheet.height() as usize], &sheet), frames.len()))
}

/// A pack to merge into: AnimMergeTarget in animator.go.
#[derive(Clone, Debug, Default, PartialEq)]
struct Target {
    kind: &'static str,
    name: String,
    base: String,
    /// The .mcpack behind an "upload".
    file: PathBuf,
}

impl Target {
    fn is(&self, other: &Self) -> bool {
        (self.kind, &self.name, &self.base) == (other.kind, &other.name, &other.base)
    }

    fn to_json(&self) -> Value {
        let data = if self.kind == "upload" { file(&self.file) } else { "".into() };
        json!({ "kind": self.kind, "name": self.name, "basePath": self.base, "data": data })
    }
}

fn toggle_target(list: &mut Vec<Target>, target: Target) {
    match list.iter().position(|t| t.is(&target)) {
        Some(i) => _ = list.remove(i),
        None => list.push(target),
    }
}

struct Pack {
    name: String,
    desc: String,
    dir: String,
    icon: Option<TextureHandle>,
}

struct Packs {
    list: Vec<Pack>,
    icons: Receiver<(usize, ColorImage)>,
}

impl Packs {
    /// `dir` and `icon` name the fields that differ between the installed and the cache list.
    fn new(ctx: &Context, packs: Value, dir: &str, icon: &str) -> Self {
        let mut uris = vec![];
        let mut list = vec![];
        if let Value::Array(packs) = packs {
            for mut p in packs {
                let text = |k: &str| p[k].as_str().unwrap_or_default().to_owned();
                list.push(Pack { name: text("name"), desc: text("description"), dir: text(dir), icon: None });
                uris.push(p[icon].take());
            }
        }
        let (tx, icons) = channel();
        let (ctx, side) = (ctx.clone(), (40.0 * ctx.pixels_per_point()).round() as u32);
        // Only small copies are kept; the full icons go as soon as they are decoded.
        std::thread::spawn(move || {
            for (i, uri) in uris.into_iter().enumerate() {
                let Some(image) = uri.as_str().and_then(data_uri).and_then(|d| image::load_from_memory(&d).ok()) else { continue };
                let filter = if image.width() < side { imageops::FilterType::Nearest } else { imageops::FilterType::Triangle };
                let small = image.resize_to_fill(side, side, filter).into_rgba8();
                if tx.send((i, ColorImage::from_rgba_unmultiplied([side as usize; 2], &small))).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self { list, icons }
    }

    fn matching(&self, query: &str) -> Vec<&Pack> {
        let q = query.trim().to_lowercase();
        self.list.iter().filter(|p| [&p.name, &p.dir, &p.desc].iter().any(|s| s.to_lowercase().contains(&q))).collect()
    }

    fn load_icons(&mut self, ctx: &Context) {
        for (i, image) in self.icons.try_iter() {
            self.list[i].icon = Some(ctx.load_texture("pack-icon", image, TextureOptions::LINEAR));
        }
    }
}

struct Source {
    name: String,
    path: String,
    asked: Option<Reply>,
    packs: Option<Packs>,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Installed,
    Cache,
    Upload,
}

/// The "Merge into Pack" panel. Its lists and icons live only while it is open.
struct Drawer {
    tab: Tab,
    query: String,
    draft: Vec<Target>,
    asked: Option<Reply>,
    path: String,
    /// None when Minecraft's folder was not found.
    installed: Option<Packs>,
    moving: Option<(Reply, String)>,
    asked_cache: Option<Reply>,
    sources: Vec<Source>,
    upload: Option<(PathBuf, String)>,
    opened: f64,
}

/// Where the mouse is while files are dragged: Windows sends the window no mouse moves then.
fn drag_pos(ui: &Ui) -> Option<Pos2> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    }
    let mut p = [0; 2];
    // SAFETY: GetCursorPos fills one POINT, which is two 32-bit integers.
    let known = unsafe { GetCursorPos(&mut p) } != 0;
    let window = ui.input(|i| i.viewport().inner_rect).filter(|_| known);
    match window {
        Some(w) => Some((pos2(p[0] as f32, p[1] as f32) / ui.pixels_per_point() - w.min.to_vec2()).round()),
        None => ui.input(|i| i.pointer.latest_pos()),
    }
}

/// A dashed area that only draws its frame; the caller fills it and handles its files.
fn zone(ui: &mut Ui, t: &Look, name: &str, height: f32, drag: Option<Pos2>) -> Response {
    let (rect, zone) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let hot = zone.hovered() || zone.has_focus() || drag.is_some_and(|p| rect.contains(p));
    if hot {
        ui.painter().rect_filled(rect, 8, t.accent_soft);
    }
    let r = rect.shrink(1.0);
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    ui.painter().extend(Shape::dashed_line(&corners, Stroke::new(2.0, if hot { t.accent } else { t.strong }), 7.0, 5.0));
    zone.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    zone.on_hover_cursor(CursorIcon::PointingHand)
}

/// A chosen file's name on the left and its size on the right of a zone.
fn file_line(ui: &Ui, t: &Look, rect: Rect, path: &Path, size: &str) {
    let p = ui.painter();
    let mut right = rect.right();
    if !size.is_empty() {
        let galley = p.layout_no_wrap(size.into(), FontId::proportional(13.0), t.text);
        let chip = Align2::RIGHT_CENTER.anchor_size(rect.right_center(), galley.size() + vec2(15.0, 8.0));
        p.rect_filled(chip, 0, t.input);
        p.galley(chip.min + vec2(7.5, 4.0), galley, t.text);
        right = chip.left() - 15.0;
    }
    let mut job = text::LayoutJob::simple_singleline(file_name(path), FontId::proportional(13.0), t.text2);
    job.wrap = text::TextWrapping::truncate_at_width(right - rect.left());
    let galley = p.layout_job(job);
    p.galley(rect.left_center() - vec2(0.0, galley.size().y / 2.0), galley, t.text2);
}

/// A button of a fixed width: raised like look::button, or flat for the drawer's tabs.
fn wide_button(ui: &mut Ui, t: &Look, text: &str, width: f32, on: bool, raised: bool) -> Response {
    let (fill, edge, color) = match (raised, on) {
        (true, true) => (t.accent, t.accent_dark, Color32::WHITE),
        (true, false) => (t.button, t.button_edge, t.button_text),
        (false, true) => (Color32::TRANSPARENT, t.accent, t.accent),
        (false, false) => (t.input, t.strong, t.muted),
    };
    let (rect, r) = ui.allocate_exact_size(vec2(width, 29.0), Sense::click());
    let p = ui.painter();
    if raised {
        let down = if r.is_pointer_button_down_on() { 2.0 } else { 0.0 };
        let face = Rect::from_min_max(rect.min + vec2(2.0, 2.0 + down), rect.max - vec2(2.0, 3.0 - down));
        p.rect_filled(rect, 4, edge);
        p.rect_filled(face, 3, if r.hovered() { fill.lerp_to_gamma(Color32::WHITE, 0.08) } else { fill });
    } else {
        p.rect(rect, 4, if r.hovered() && !on { t.hover } else { fill }, Stroke::new(1.0, edge), StrokeKind::Inside);
    }
    if r.has_focus() {
        p.rect_stroke(rect, 4, Stroke::new(2.0, t.accent_light), StrokeKind::Outside);
    }
    let font = if raised { bold(11.0) } else { FontId::proportional(10.8) };
    p.text(rect.center() - vec2(0.0, if raised { 1.0 } else { 0.0 }), Align2::CENTER_CENTER, text.to_uppercase(), font, color);
    r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, text));
    r.on_hover_cursor(CursorIcon::PointingHand)
}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let now = ui.input(|i| i.time);
        if cx.entered {
            self.show_progress = cx.job.running() && cx.job.source == ANIMATOR;
        }
        if cx.job.source == ANIMATOR {
            if cx.job.finished.is_some() {
                self.reset_at = Some(now + 1.5);
            }
        } else if self.reset_at.is_none() {
            // A failed job is cleared at once, source and all.
            self.show_progress = false;
        }
        match self.reset_at {
            Some(at) if now >= at => self.finish(),
            Some(at) => ui.ctx().request_repaint_after_secs((at - now) as f32),
            None => {}
        }
        self.take_check(cx);

        let dragging = ui.input(|i| !i.raw.hovered_files.is_empty());
        let drop = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        let drag = if dragging || drop.is_some() { drag_pos(ui) } else { None };
        if dragging {
            ui.ctx().request_repaint_after_secs(0.05);
        }
        let mut overlay_zone = Rect::NOTHING;
        page(ui, 520.0, true, |ui, width| {
            card(ui, &t, "Animated Inventory", width, |ui| {
                label(ui, "Turn a .gif or image into an animated inventory for Minecraft Bedrock.", 13.0, t.muted);
                ui.add_space(4.0);
                if self.show_progress {
                    self.progress(ui, cx);
                } else {
                    overlay_zone = self.form(ui, cx, drag.filter(|_| self.drawer.is_none()));
                }
            });
        });
        match drop {
            Some(path) if self.drawer.is_some() => self.set_upload(cx, path),
            Some(_) if self.show_progress => {}
            Some(path) if drag.is_some_and(|p| overlay_zone.contains(p)) => self.set_overlay(cx, path),
            Some(path) => self.set_media(cx, path),
            None => {}
        }
        self.drawer(ui, cx);
        if cx.go.is_some_and(|p| p != ANIMATOR) {
            self.preview = None;
        }
    }

    /// Back to an empty form after a pack was made. The merge targets stay, as in the web version.
    fn finish(&mut self) {
        (self.media, self.preview, self.overlay, self.reset_at) = (None, None, None, None);
        self.show_progress = false;
    }

    fn set_media(&mut self, cx: &mut Cx, path: PathBuf) {
        if !has_type(&path, MEDIA) {
            return cx.error("Must be a .gif, .png, .jpg, or .jpeg file.");
        }
        let bytes = path.metadata().map_or(0, |m| m.len());
        let still = !has_type(&path, &["gif"]);
        self.media = Some(Media { path, size: format!("{:.2} MB", bytes as f64 / 1024.0 / 1024.0), still });
        self.preview = None;
    }

    fn set_overlay(&mut self, cx: &mut Cx, path: PathBuf) {
        if !has_type(&path, &["png"]) {
            return cx.error("Must be a .png file.");
        }
        self.overlay = Some(path);
    }

    fn set_upload(&mut self, cx: &mut Cx, path: PathBuf) {
        let Some(d) = self.drawer.as_mut().filter(|d| d.tab == Tab::Upload) else { return };
        if !has_type(&path, &["mcpack"]) {
            return cx.error("Must be a .mcpack file.");
        }
        d.set_upload(path);
    }

    fn progress(&mut self, ui: &mut Ui, cx: &Cx) {
        let t = cx.look;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 11.0;
            status_dot(ui, &t, 20.0, cx.job.done.then(|| !cx.job.failed()));
            label(ui, &cx.job.status(), 13.0, t.text2);
        });
        bar(ui, &t, cx.job.percent);
        Sides::new().show(
            ui,
            |ui| label(ui, &format!("{}%", cx.job.percent), 11.3, t.muted),
            |ui| if cx.job.done { label(ui, "Complete", 11.3, GREEN); },
        );
        ui.add_space(12.0);
        if button(ui, &t, "Close", false).clicked() {
            self.show_progress = false;
            if self.reset_at.is_some() {
                self.finish();
            }
        }
    }

    /// Returns where the overlay zone is, for files dropped on it.
    fn form(&mut self, ui: &mut Ui, cx: &mut Cx, drag: Option<Pos2>) -> Rect {
        let t = cx.look;
        let still = self.media.as_ref().is_some_and(|m| m.still);
        let hint = "Drop a .gif or image here";
        let r = zone(ui, &t, hint, 104.0, drag);
        if let Some(m) = &self.media {
            let preview = self.preview.get_or_insert_with(|| Preview::start(ui.ctx(), m));
            let inner = r.rect.shrink2(vec2(20.0, 19.0));
            let [red, green, blue] = self.fill;
            let fill = (!self.transparent).then_some(Color32::from_rgb(red, green, blue));
            preview.paint(ui, &t, Rect::from_min_size(inner.min, SHOWN), fill, self.duration.parse().unwrap());
            file_line(ui, &t, inner.with_min_x(inner.left() + SHOWN.x + 15.0), &m.path, &m.size);
        } else {
            let (p, mid) = (ui.painter(), r.rect.center());
            p.text(mid - vec2(0.0, 13.0), Align2::CENTER_CENTER, icon::UPLOAD_SIMPLE, FontId::proportional(18.0), t.text);
            p.text(mid + vec2(0.0, 11.0), Align2::CENTER_CENTER, hint, FontId::proportional(12.0), t.muted);
        }
        if r.clicked() && let Some(path) = pick(MEDIA) {
            self.set_media(cx, path);
        }

        ui.add_space(7.0);
        ui.scope(|ui| {
            if self.use_overlay {
                let v = &mut ui.visuals_mut().widgets;
                for w in [&mut v.inactive, &mut v.hovered, &mut v.active] {
                    (w.bg_fill, w.bg_stroke.color, w.fg_stroke) = (t.accent, t.accent, Stroke::new(2.0, Color32::WHITE));
                }
            }
            ui.checkbox(&mut self.use_overlay, RichText::new("Include overlay PNG").size(13.0).color(t.text2));
        });
        let overlay = ui.scope(|ui| {
            let mut r = zone(ui, &t, "Drop a .png overlay", 60.0, drag);
            if !self.use_overlay {
                // Dimmed but still working, as in the web version.
                ui.painter().rect_filled(r.rect, 8, t.surface.gamma_multiply(0.5));
                ui.set_opacity(0.5);
                r = r.on_hover_cursor(CursorIcon::NotAllowed);
            }
            match &self.overlay {
                Some(path) => file_line(ui, &t, r.rect.shrink2(vec2(17.0, 0.0)), path, ""),
                None => _ = ui.painter().text(r.rect.center(), Align2::CENTER_CENTER, "Drop a .png overlay", FontId::proportional(12.0), t.muted),
            }
            r
        }).inner;
        if overlay.clicked() && let Some(path) = pick(&["png"]) {
            self.set_overlay(cx, path);
        }

        ui.add_space(7.0);
        ui.columns(if still { 1 } else { 2 }, |ui| {
            for ui in ui.iter_mut() {
                ui.spacing_mut().item_spacing.y = 6.0;
            }
            if !still {
                let ui = &mut ui[0];
                label(ui, "Frame Duration", 12.0, t.muted);
                ui.spacing_mut().button_padding = vec2(9.0, 8.0);
                ComboBox::from_id_salt("frame-duration").width(ui.available_width()).selected_text(format!("{}s", self.duration)).show_ui(ui, |ui| {
                    for d in DURATIONS {
                        ui.selectable_value(&mut self.duration, d, format!("{d}s"));
                    }
                });
            }
            let ui = ui.last_mut().unwrap();
            label(ui, "Empty Area Fill", 12.0, t.muted);
            Frame::new().fill(t.input).corner_radius(6).inner_margin(3).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let half = (ui.available_width() - 4.0) / 2.0;
                    for (text, on) in [("Transparent", true), ("Solid", false)] {
                        if wide_button(ui, &t, text, half, self.transparent == on, true).clicked() {
                            self.transparent = on;
                        }
                    }
                });
            });
            if !self.transparent {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size = vec2(36.0, 28.0);
                    let swatch = ui.color_edit_button_srgb(&mut self.fill).rect;
                    ui.painter().rect_stroke(swatch, 4, Stroke::new(1.0, t.strong), StrokeKind::Inside);
                    label(ui, &hex(self.fill), 12.0, t.muted);
                });
            }
        });

        if !still {
            ui.add_space(7.0);
            label(ui, "MCPE UI can only handle up to 40 frames max. Frame duration can be 0.05–0.09, any faster could cause crashes.", 13.0, t.muted);
        }
        ui.add_space(14.0);
        let count = self.targets.len();
        ui.horizontal(|ui| {
            if button(ui, &t, "Clear", false).clicked() {
                (self.media, self.preview) = (None, None);
            }
            let merge = match count {
                0 => "Merge into Pack".to_owned(),
                n => format!("Merge into {n} pack{} {}", if n > 1 { "s" } else { "" }, icon::CHECK_FAT),
            };
            if button(ui, &t, &merge, true).clicked() {
                self.open_drawer(ui, cx);
            }
            if button(ui, &t, "Create Pack", true).clicked() {
                self.create(cx);
            }
        });
        if count > 0 {
            label(ui, &format!("Will merge into {count} selected pack(s) after creating."), 12.0, GREEN);
        }
        overlay.rect
    }

    fn create(&mut self, cx: &mut Cx) {
        let Some(m) = &self.media else { return cx.error("Please choose a .gif file first.") };
        let overlay = self.overlay.as_ref().filter(|_| self.use_overlay).map_or("".into(), |p| file(p));
        let targets: Vec<Value> = self.targets.iter().map(Target::to_json).collect();
        let args = json!([
            file(&m.path), file_name(&m.path), self.duration, overlay, self.use_overlay, self.transparent, targets, hex(self.fill)
        ]);
        if cx.start_job(ANIMATOR, "Starting...", "CreateAnimatedInventory", args) {
            self.show_progress = true;
        }
    }

    fn open_drawer(&mut self, ui: &Ui, cx: &Cx) {
        self.drawer = Some(Drawer {
            tab: Tab::Installed,
            query: String::new(),
            draft: self.targets.clone(),
            asked: cx.call("GetInstalledPacksDetailed", json!([])),
            path: String::new(),
            installed: None,
            moving: None,
            asked_cache: cx.call("GetPackCache", json!([])),
            sources: vec![],
            upload: None,
            opened: ui.input(|i| i.time),
        });
    }

    fn check_upload(&mut self, cx: &Cx, path: &Path) {
        self.checked = path.to_owned();
        self.checking = cx.call("CheckPack", json!([file(path), file_name(path)]));
    }

    fn take_check(&mut self, cx: &mut Cx) {
        match ready(&mut self.checking) {
            Some(Ok(v)) => {
                // Only the verdict is needed, so the unpacked copy goes.
                if let Some(id) = v["sessionId"].as_str().filter(|id| !id.is_empty()) {
                    drop(cx.call("DeleteSession", json!([id])));
                }
                if v["valid"] != true {
                    cx.error(v["errorMsg"].as_str().filter(|e| !e.is_empty()).unwrap_or("Invalid pack"));
                } else if let Some(d) = &mut self.drawer {
                    let file = std::mem::take(&mut self.checked);
                    toggle_target(&mut d.draft, Target { kind: "upload", name: file_name(&file), base: String::new(), file });
                    d.upload = None;
                }
            }
            Some(Err(e)) => cx.error(e),
            None => {}
        }
    }

    fn drawer(&mut self, ui: &Ui, cx: &mut Cx) {
        let Some(mut d) = self.drawer.take() else { return };
        d.poll(cx);
        let t = cx.look;
        let screen = ui.ctx().content_rect();
        let width = f32::min(380.0, screen.width() * 0.9);
        let slide = (((ui.input(|i| i.time) - d.opened) / 0.2) as f32).min(1.0);
        if slide < 1.0 {
            ui.ctx().request_repaint();
        }
        let id = Id::unique("animator-drawer");
        // Below Foreground, so message popups still open on top.
        let area = Modal::default_area(id).order(Order::Middle).constrain(false).anchor(Align2::RIGHT_TOP, vec2(width * (1.0 - slide).powi(2), 0.0));
        let (mut close, mut check) = (false, None);
        let checking = self.checking.is_some();
        let modal = Modal::new(id).area(area).backdrop_color(Color32::from_black_alpha(128)).frame(Frame::new().fill(t.surface)).show(ui.ctx(), |ui| {
            ui.set_width(width);
            ui.set_height(screen.height());
            ui.spacing_mut().item_spacing.y = 0.0;
            let rect = Rect::from_min_size(ui.max_rect().min, vec2(width, screen.height()));
            let side = |m: Margin| Frame::new().inner_margin(Margin { left: 19, right: 19, ..m });
            side(Margin::symmetric(0, 13)).show(ui, |ui| {
                Sides::new().show(
                    ui,
                    |ui| heading(ui, "Merge into Pack", 15.0, t.accent),
                    |ui| {
                        let x = Button::new(RichText::new("×").size(22.0).color(t.muted)).frame(false);
                        let r = ui.add(x);
                        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close"));
                        close = r.on_hover_cursor(CursorIcon::PointingHand).clicked();
                    },
                );
            });
            ui.painter().hline(rect.x_range(), ui.cursor().top(), Stroke::new(1.0, t.line));
            side(Margin { top: 12, ..Margin::ZERO }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.5;
                    let third = (ui.available_width() - 15.0) / 3.0;
                    for (tab, text) in [(Tab::Installed, "Installed"), (Tab::Cache, "Pack Cache"), (Tab::Upload, "Upload .mcpack")] {
                        if wide_button(ui, &t, text, third, d.tab == tab, false).clicked() {
                            d.tab = tab;
                        }
                    }
                });
            });
            const FOOT: f32 = 60.0;
            let body = Rect::from_min_max(ui.cursor().min + vec2(19.0, 15.0), rect.max - vec2(19.0, FOOT + 15.0));
            ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(body.expand(4.0)));
                ui.spacing_mut().item_spacing.y = 8.0;
                match d.tab {
                    Tab::Installed => d.installed_tab(ui, cx),
                    Tab::Cache => d.cache_tab(ui, cx),
                    Tab::Upload => check = d.upload_tab(ui, cx, checking),
                }
            });
            let foot = rect.with_min_y(rect.max.y - FOOT);
            ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, t.line));
            ui.painter().vline(rect.left(), rect.y_range(), Stroke::new(1.0, t.line));
            ui.scope_builder(UiBuilder::new().max_rect(foot.shrink2(vec2(19.0, 15.0))), |ui| {
                ui.horizontal(|ui| {
                    close |= button(ui, &t, "Cancel", false).clicked();
                    if button(ui, &t, &format!("Confirm ({})", d.draft.len()), true).clicked() {
                        self.targets = d.draft.clone();
                        close = true;
                    }
                });
            });
        });
        if let Some(path) = check {
            self.check_upload(cx, &path);
        }
        if !(close || modal.should_close()) {
            self.drawer = Some(d);
        }
    }
}

impl Drawer {
    fn poll(&mut self, cx: &mut Cx) {
        match ready(&mut self.asked) {
            Some(Ok(mut v)) => {
                self.path = v["path"].as_str().unwrap_or_default().into();
                self.installed = (v["found"] == true).then(|| Packs::new(&cx.ctx, v["packs"].take(), "name", "icon"));
            }
            Some(Err(_)) => (self.path, self.installed) = (String::new(), None),
            None => {}
        }
        if let Some(Ok(Value::Array(list))) = ready(&mut self.asked_cache) {
            let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
            self.sources = list.iter().map(|s| Source {
                name: text(s, "name"), path: text(s, "path"), asked: cx.call("GetPackCacheList", json!([s["path"]])), packs: None,
            }).collect();
        }
        for s in &mut self.sources {
            if let Some(Ok(list)) = ready(&mut s.asked) {
                s.packs = Some(Packs::new(&cx.ctx, list, "dirName", "iconURI"));
            }
        }
        for packs in self.installed.iter_mut().chain(self.sources.iter_mut().filter_map(|s| s.packs.as_mut())) {
            packs.load_icons(&cx.ctx);
        }
        if let Some(outcome) = self.moving.as_ref().and_then(|m| m.0.take()) && let Some((_, dir)) = self.moving.take() {
            match outcome {
                Ok(_) => {
                    // The helper has saved it already; this keeps the window's own copy of the settings in step.
                    cx.save(&[("resourcePacksPath", dir.into())]);
                    self.asked = cx.call("GetInstalledPacksDetailed", json!([]));
                }
                Err(e) => cx.error(e),
            }
        }
    }

    fn set_upload(&mut self, path: PathBuf) {
        let kb = path.metadata().map_or(0, |m| m.len()) as f64 / 1024.0;
        self.upload = Some((path, format!("{kb:.1} KB")));
    }

    fn search(&mut self, ui: &mut Ui, t: &Look) {
        let r = text_box(ui, &mut self.query, "Search packs...");
        if !self.query.is_empty() {
            let spot = Rect::from_center_size(r.rect.right_center() - vec2(14.0, 0.0), Vec2::splat(20.0));
            let clear = ui.put(spot, Button::new(RichText::new("×").size(15.0).color(t.muted)).frame(false));
            clear.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Clear search"));
            if clear.on_hover_text("Clear search").clicked() {
                self.query.clear();
            }
        }
    }

    fn installed_tab(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if self.asked.is_some() {
            return;
        }
        if self.installed.is_none() {
            ui.add_space(12.0);
            label(ui, "Couldn't find Minecraft's resource packs folder.", 13.0, t.muted);
            label(ui, if self.path.is_empty() { "No path detected" } else { &self.path }, 11.3, t.muted);
            ui.add_space(12.0);
            if button(ui, &t, "Choose Folder", true).clicked() && let Some(dir) = rfd::FileDialog::new().pick_folder() {
                let dir = dir.to_string_lossy().into_owned();
                self.moving = cx.call("SetResourcePacksPath", json!([dir])).map(|r| (r, dir));
            }
            return;
        }
        Frame::new().fill(t.input).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(RichText::new(&self.path).size(11.3).color(t.muted)).wrap_mode(TextWrapMode::Wrap));
        });
        self.search(ui, &t);
        let packs = self.installed.as_ref().unwrap();
        if packs.list.is_empty() {
            return empty(ui, |ui| label(ui, "No packs found.", 13.0, t.muted));
        }
        let shown = packs.matching(&self.query);
        if shown.is_empty() {
            let mut job = text::LayoutJob::default();
            for (text, font_id) in [("No packs match \"", FontId::proportional(13.0)), (&self.query, bold(13.0)), ("\".", FontId::proportional(13.0))] {
                job.append(text, 0.0, TextFormat { font_id, color: t.muted, ..Default::default() });
            }
            return empty(ui, |ui| ui.label(job));
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for p in shown {
                pack_card(ui, &t, p, Target { kind: "installed", name: p.dir.clone(), ..Default::default() }, &mut self.draft);
            }
        });
    }

    fn cache_tab(&mut self, ui: &mut Ui, cx: &Cx) {
        let t = cx.look;
        label(ui, "Packs from your Minecraft pack cache. Edits write back to the cache in place.", 11.7, t.muted);
        self.search(ui, &t);
        if self.asked_cache.is_some() || self.sources.iter().any(|s| s.asked.is_some()) {
            return empty(ui, |ui| ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 160.0) / 2.0);
                ui.add(Spinner::new().size(13.0).color(t.muted));
                label(ui, "Scanning pack cache...", 13.0, t.muted)
            }).inner);
        }
        let found: Vec<_> = self.sources.iter().filter_map(|s| Some((s, s.packs.as_ref()?.matching(&self.query)))).filter(|s| !s.1.is_empty()).collect();
        if found.is_empty() {
            let text = if self.query.is_empty() { "No Minecraft pack cache found.".into() } else { format!("No packs match \"{}\".", self.query) };
            return empty(ui, |ui| label(ui, &text, 13.0, t.muted));
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (source, packs) in found {
                ui.horizontal(|ui| {
                    heading(ui, &source.name, 10.8, t.text2);
                    ui.add(Label::new(RichText::new(&source.path).size(9.3).color(t.muted)).truncate()).on_hover_text(&source.path);
                });
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().hline(line.x_range(), line.center().y - 4.0, Stroke::new(1.0, t.line));
                for p in packs {
                    let target = Target { kind: "cache", name: p.dir.clone(), base: source.path.clone(), ..Default::default() };
                    pack_card(ui, &t, p, target, &mut self.draft);
                }
                ui.add_space(7.0);
            }
        });
    }

    /// Returns the pack to check once its button is pressed.
    fn upload_tab(&mut self, ui: &mut Ui, cx: &mut Cx, checking: bool) -> Option<PathBuf> {
        let t = cx.look;
        let mut job = text::LayoutJob::default();
        let plain = TextFormat { font_id: FontId::proportional(11.7), color: t.muted, ..Default::default() };
        let code = TextFormat { font_id: FontId::monospace(11.0), color: t.text2, background: t.input, ..Default::default() };
        for (text, format) in [
            ("Upload an .mcpack to merge into it. The result is exported as a new ", plain.clone()),
            ("<name>-animated.mcpack", code),
            (" in your output folder.", plain),
        ] {
            job.append(text, 0.0, format);
        }
        ui.label(job);
        let dragging = if ui.input(|i| i.raw.hovered_files.is_empty()) { None } else { drag_pos(ui) };
        let hint = "Drop a .mcpack here or click to upload";
        let r = zone(ui, &t, hint, 80.0, dragging);
        match &self.upload {
            Some((path, size)) => file_line(ui, &t, r.rect.shrink2(vec2(21.0, 0.0)), path, size),
            None => _ = ui.painter().text(r.rect.center(), Align2::CENTER_CENTER, hint, FontId::proportional(12.0), t.muted),
        }
        if r.clicked() && let Some(path) = pick(&["mcpack"]) {
            self.set_upload(path);
        }
        ui.add_space(3.0);
        let text = if checking { "Checking..." } else { "Add Uploaded Pack" };
        let add = ui.add_enabled_ui(!checking && self.upload.is_some(), |ui| wide_button(ui, &t, text, ui.available_width(), true, true).clicked()).inner;
        ui.add_space(3.0);
        let uploads: Vec<Target> = self.draft.iter().filter(|d| d.kind == "upload").cloned().collect();
        if !uploads.is_empty() {
            label(ui, &format!("{} uploaded pack(s) selected. Click to remove.", uploads.len()), 11.7, t.muted);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for u in uploads {
                    let pack = Pack { name: u.name.clone(), desc: String::new(), dir: String::new(), icon: None };
                    pack_card(ui, &t, &pack, u, &mut self.draft);
                }
            });
        }
        self.upload.as_ref().filter(|_| add).map(|u| u.0.clone())
    }
}

fn empty(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> Response) {
    ui.add_space(26.0);
    ui.vertical_centered(body);
}

/// One pack; a click adds it to the draft or takes it out.
fn pack_card(ui: &mut Ui, t: &Look, pack: &Pack, target: Target, draft: &mut Vec<Target>) {
    let on = draft.iter().any(|d| d.is(&target));
    let width = ui.available_width() - 6.0;
    let inner = panel(ui, t, width, Margin::symmetric(13, 11), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(11.0, 2.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            match &pack.icon {
                Some(icon) => _ = ui.painter().image(icon.id(), rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE),
                None => _ = ui.painter().rect_filled(rect, 4, t.hover3),
            }
            if on {
                ui.painter().rect_filled(rect, 4, Color32::from_black_alpha(128));
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::CHECK_FAT, FontId::proportional(18.0), t.accent);
            }
            ui.vertical(|ui| {
                let mut lines = vec![t.coded(&pack.name, 12.0, t.text)];
                if !pack.desc.is_empty() {
                    lines.push(t.coded(&pack.desc, 10.5, t.muted));
                }
                let lines: Vec<_> = lines.into_iter().map(|mut job| {
                    job.wrap.max_width = ui.available_width();
                    ui.painter().layout_job(job)
                }).collect();
                let height: f32 = lines.iter().map(|l| l.size().y + 2.0).sum();
                ui.add_space(((42.0 - height) / 2.0).max(0.0));
                for line in lines {
                    ui.add(Label::new(line).selectable(false));
                }
            });
        });
    });
    let r = ui.interact(inner.response.rect, ui.scope_id().with((&target.kind, &target.name, &target.base)), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, &pack.name));
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, 7, Stroke::new(2.0, t.accent), StrokeKind::Inside);
    }
    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        toggle_target(draft, target);
    }
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Frame, Rgba, codecs::gif::GifEncoder};

    #[test]
    fn frames_are_cropped_and_capped() {
        let path = std::env::temp_dir().join(format!("mew-animator-{}.gif", std::process::id()));
        let mut gif = GifEncoder::new(File::create(&path).unwrap());
        for i in 0..45u8 {
            // Twice as wide as the preview shape, with a green middle that has to survive the crop.
            let img = RgbaImage::from_fn(40, 20, |x, _| if (10..30).contains(&x) { Rgba([0, 250, i, 255]) } else { Rgba([250, 0, 0, 255]) });
            gif.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(50, 1))).unwrap();
        }
        drop(gif);
        let alive = Arc::new(());
        let (sheet, count) = decode_frames(&path, false, vec2(10.0, 10.0), &Arc::downgrade(&alive)).unwrap();
        assert_eq!((sheet.resolution(), count), ([80, 50], MAX_FRAMES));
        assert!(sheet.pixels().iter().all(|p| p.g() > 200 && p.r() < 50));
        let watch = Arc::downgrade(&alive);
        drop(alive);
        assert!(decode_frames(&path, false, vec2(10.0, 10.0), &watch).is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn targets_toggle_by_kind_name_and_folder() {
        let target = |kind, base: &str| Target { kind, name: "a".into(), base: base.into(), ..Default::default() };
        let mut list = vec![];
        toggle_target(&mut list, target("installed", ""));
        toggle_target(&mut list, target("cache", "x"));
        toggle_target(&mut list, target("cache", "y"));
        toggle_target(&mut list, target("cache", "x"));
        assert_eq!(list, [target("installed", ""), target("cache", "y")]);
        assert_eq!(list[1].to_json(), json!({ "kind": "cache", "name": "a", "basePath": "y", "data": "" }));
        let upload = Target { kind: "upload", name: "b.mcpack".into(), file: "C:/b.mcpack".into(), ..Default::default() };
        assert_eq!(upload.to_json()["data"], json!({ "$file": "C:/b.mcpack" }));
        assert_eq!(hex([1, 171, 0]), "#01ab00");
    }
}

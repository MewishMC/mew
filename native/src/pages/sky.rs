//! Sky Converter: the native version of SkyConverter.vue.
use crate::{SKY, backend::*, cx::*, look::*};
use eframe::egui::{text::LayoutJob, *};
use egui_phosphor::fill as icon;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
};

const IMAGES: &[&str] = &["png", "jpg", "jpeg"];
const ICON: f32 = 48.0;

/// A pack the finished sky is merged into. `kind` and the names are what CreateSkyPack expects.
#[derive(Clone)]
struct Target {
    kind: &'static str,
    name: String,
    base: String,
    file: Option<PathBuf>,
}

impl Target {
    fn is(&self, kind: &str, name: &str, base: &str) -> bool {
        self.kind == kind && self.name == name && self.base == base
    }
}

fn toggle_target(list: &mut Vec<Target>, target: Target) {
    match list.iter().position(|t| t.is(target.kind, &target.name, &target.base)) {
        Some(i) => _ = list.remove(i),
        None => list.push(target),
    }
}

fn job_args(image: &std::path::Path, face: u32, targets: &[Target], cross: bool) -> Value {
    let targets: Vec<Value> = targets.iter().map(|t| {
        json!({ "kind": t.kind, "name": t.name, "basePath": t.base, "data": t.file.as_deref().map(file) })
    }).collect();
    json!([file(image), file_name(image), face, targets, if cross { "cross" } else { "panorama" }, null])
}

pub struct Page {
    cross: bool,
    face: u32,
    image: Option<(PathBuf, u64)>,
    targets: Vec<Target>,
    drawer: Option<Drawer>,
    /// An uploaded pack that CheckPack is looking at.
    checking: Option<(Option<Reply>, PathBuf)>,
    /// Close was clicked while a sky was still being made.
    closed: bool,
    hide_at: Option<f64>,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            cross: false, face: 1024, image: None, targets: vec![], drawer: None, checking: None, closed: false,
            hide_at: None,
        }
    }
}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let now = ui.input(|i| i.time);
        if cx.entered {
            self.closed = !cx.job.running();
        }
        if cx.job.source == SKY && matches!(cx.job.finished, Some(Ok(_))) {
            self.hide_at = Some(now + 1.5);
        }
        if let Some(at) = self.hide_at {
            if now >= at {
                (self.hide_at, self.closed, self.image) = (None, true, None);
            } else {
                ui.ctx().request_repaint_after_secs((at - now) as f32);
            }
        }
        self.poll_upload(cx);
        page(ui, 580.0, true, |ui, width| {
            card(ui, &t, &format!("{}  Sky Converter", icon::CLOUD_SUN), width, |ui| {
                label(ui, if self.cross {
                    "You take a java sky and turn it into a minecraft bedrock sky."
                } else {
                    "You take an image and turn it into a minecraft bedrock sky."
                }, 13.0, t.muted);
                ui.add_space(6.0);
                if cx.job.active() && cx.job.source == SKY && !self.closed {
                    self.progress(ui, cx);
                } else {
                    self.form(ui, cx);
                }
            });
        });
        self.show_drawer(ui, cx);
    }

    fn progress(&mut self, ui: &mut Ui, cx: &Cx) {
        let t = cx.look;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            status_dot(ui, &t, 24.0, cx.job.done.then(|| !cx.job.failed()));
            label(ui, &cx.job.status(), 13.0, t.text2);
        });
        ui.add_space(4.0);
        bar(ui, &t, cx.job.percent);
        Sides::new().show(
            ui,
            |ui| label(ui, &format!("{}%", cx.job.percent), 11.3, t.muted),
            |ui| if cx.job.done { heading(ui, "Complete", 11.3, GREEN); },
        );
        ui.add_space(6.0);
        if button(ui, &t, "Close", false).clicked() {
            self.closed = true;
        }
    }

    fn form(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        caption(ui, &t, "Mode");
        if let Some(cross) = tabs(ui, &t, self.cross, &[(false, "Make a Sky"), (true, "Port a Sky")]) {
            self.cross = cross;
        }
        ui.add_space(3.0);
        let hint = if self.cross { "Drop a java sky image here" } else { "Drop an image here" };
        let shown = self.image.as_ref().map(|(p, size)| (file_name(p), format!("{:.2} MB", *size as f64 / 1024.0 / 1024.0)));
        // While the drawer is open, a dropped file belongs to the drawer.
        if let Some(path) = zone(ui, &t, hint, Some(".png, .jpg, .jpeg"), shown, IMAGES, self.drawer.is_none()) {
            if has_type(&path, IMAGES) {
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                self.image = Some((path, size));
            } else {
                cx.error("Must be a .png, .jpg, or .jpeg file.");
            }
        }
        if !self.cross {
            ui.add_space(3.0);
            caption(ui, &t, "Sky Quality");
            if let Some(face) = tabs(ui, &t, self.face, &[(512, "512px"), (1024, "1024px"), (2048, "2048px")]) {
                self.face = face;
            }
        }
        ui.add_space(6.0);
        let count = self.targets.len();
        ui.horizontal(|ui| {
            if button(ui, &t, "Clear", false).clicked() {
                self.image = None;
            }
            let text = match count {
                0 => "Merge into Pack".into(),
                n => format!("Merge into {n} pack{} {}", if n > 1 { "s" } else { "" }, icon::CHECK_FAT),
            };
            if button(ui, &t, &text, true).clicked() {
                self.drawer = Some(Drawer::open(cx, self.targets.clone()));
            }
            if button(ui, &t, "Create Pack", true).clicked() {
                self.create(cx);
            }
        });
        if count > 0 {
            ui.vertical_centered(|ui| label(ui, &format!("Will merge into {count} selected pack(s) after creating."), 11.3, t.muted));
        }
    }

    fn create(&mut self, cx: &mut Cx) {
        let Some((path, _)) = &self.image else { return cx.error("Add a sky image first") };
        if cx.start_job(SKY, "Starting...", "CreateSkyPack", job_args(path, self.face, &self.targets, self.cross)) {
            (self.closed, self.hide_at) = (false, None);
        }
    }

    fn poll_upload(&mut self, cx: &mut Cx) {
        let Some((slot, path)) = &mut self.checking else { return };
        let Some(outcome) = ready(slot) else { return };
        let path = std::mem::take(path);
        self.checking = None;
        match outcome {
            Ok(v) => {
                // Only the verdict was needed, so the unpacked copy goes away again.
                if let Some(id) = v["sessionId"].as_str().filter(|s| !s.is_empty()) {
                    drop(cx.call("DeleteSession", json!([id])));
                }
                if v["valid"] != true {
                    cx.error(v["errorMsg"].as_str().filter(|e| !e.is_empty()).unwrap_or("Invalid pack"));
                } else if let Some(d) = &mut self.drawer {
                    d.upload = None;
                    toggle_target(&mut d.draft, Target { kind: "upload", name: file_name(&path), base: String::new(), file: Some(path) });
                }
            }
            Err(e) => cx.error(e),
        }
    }

    fn show_drawer(&mut self, ui: &Ui, cx: &mut Cx) {
        let Some(drawer) = &mut self.drawer else { return };
        drawer.poll(cx);
        let t = cx.look;
        let screen = ui.ctx().content_rect();
        let id = Id::unique("sky-drawer");
        let shadow = Shadow { offset: [-4, 0], blur: 20, spread: 0, color: Color32::from_black_alpha(102) };
        let modal = Modal::new(id)
            .area(Modal::default_area(id).anchor(Align2::RIGHT_TOP, Vec2::ZERO))
            .backdrop_color(Color32::from_black_alpha(128))
            .frame(Frame::new().fill(t.body).shadow(shadow))
            .show(ui.ctx(), |ui| {
                let size = vec2(380f32.min(screen.width() * 0.9), screen.height());
                ui.set_min_size(size);
                ui.set_max_size(size);
                ui.painter().vline(screen.right() - size.x, screen.y_range(), Stroke::new(1.0, t.track));
                drawer.ui(ui, cx, &mut self.checking)
            });
        let answer = modal.inner.or(modal.should_close().then_some(false));
        if let Some(confirmed) = answer {
            let draft = self.drawer.take().map(|d| d.draft).unwrap_or_default();
            if confirmed {
                self.targets = draft;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Installed,
    Cache,
    Upload,
}

struct Pack {
    /// Its folder, which is also what Go looks it up by.
    dir: String,
    name: String,
    about: String,
    /// Decoded on another thread, and uploaded once the card is on screen.
    coming: Option<Receiver<ColorImage>>,
    icon: Option<TextureHandle>,
}

impl Pack {
    fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty() || [&self.name, &self.dir, &self.about].iter().any(|s| s.to_lowercase().contains(&q))
    }
}

#[derive(Default)]
struct Source {
    name: String,
    path: String,
    packs: Vec<Pack>,
    asked: Option<Reply>,
}

/// The "Merge into Pack" panel. Closing it drops every icon it loaded.
struct Drawer {
    draft: Vec<Target>,
    tab: Tab,
    query: String,
    found: bool,
    installed: Source,
    cache_asked: Option<Reply>,
    caches: Vec<Source>,
    choosing: Option<(Option<Reply>, String)>,
    upload: Option<(PathBuf, u64)>,
}

impl Drawer {
    fn open(cx: &Cx, draft: Vec<Target>) -> Self {
        Self {
            draft, tab: Tab::Installed, query: String::new(), found: false,
            installed: Source { asked: cx.call("GetInstalledPacksDetailed", json!([])), ..Default::default() },
            cache_asked: cx.call("GetPackCache", json!([])), caches: vec![], choosing: None, upload: None,
        }
    }

    fn poll(&mut self, cx: &mut Cx) {
        match ready(&mut self.installed.asked) {
            Some(Ok(mut v)) => {
                self.found = v["found"] == true;
                self.installed.path = text(&v, "path");
                self.installed.packs = read_packs(&cx.ctx, v["packs"].take(), "name", "icon");
            }
            Some(Err(_)) => (self.found, self.installed) = (false, Source::default()),
            None => {}
        }
        if let Some(Ok(Value::Array(list))) = ready(&mut self.cache_asked) {
            self.caches = list.iter().map(|v| {
                let path = text(v, "path");
                Source { name: text(v, "name"), asked: cx.call("GetPackCacheList", json!([path])), path, packs: vec![] }
            }).collect();
        }
        for source in &mut self.caches {
            if let Some(Ok(v)) = ready(&mut source.asked) {
                source.packs = read_packs(&cx.ctx, v, "dirName", "iconURI");
            }
        }
        if let Some((slot, dir)) = &mut self.choosing {
            match ready(slot) {
                Some(Ok(_)) => {
                    // The helper saved it already; this updates the copy this window keeps.
                    cx.save(&[("resourcePacksPath", std::mem::take(dir).into())]);
                    self.installed.asked = cx.call("GetInstalledPacksDetailed", json!([]));
                    self.choosing = None;
                }
                Some(Err(e)) => {
                    cx.error(e);
                    self.choosing = None;
                }
                None => {}
            }
        }
    }

    /// Some(true) confirms the selection and Some(false) discards it.
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, checking: &mut Option<(Option<Reply>, PathBuf)>) -> Option<bool> {
        let t = cx.look;
        let mut answer = None;
        let line = |ui: &Ui, y: f32| _ = ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, t.track));
        ui.spacing_mut().item_spacing = vec2(7.5, 0.0);
        let head = Frame::new().inner_margin(Margin::symmetric(19, 9)).show(ui, |ui| {
            Sides::new().height(30.0).show(ui, |ui| heading(ui, "Merge into Pack", 15.0, t.text), |ui| {
                let x = ui.add(Button::new(RichText::new("×").size(21.0).color(t.muted)).frame(false));
                x.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close"));
                if x.clicked() {
                    answer = Some(false);
                }
            });
        });
        line(ui, head.response.rect.bottom());
        Frame::new().inner_margin(Margin { left: 19, right: 19, top: 11, bottom: 0 }).show(ui, |ui| {
            let options = [(Tab::Installed, "Installed"), (Tab::Cache, "Pack Cache"), (Tab::Upload, "Upload .mcpack")];
            let width = (ui.available_width() - 15.0) / 3.0;
            ui.horizontal(|ui| {
                for (tab, name) in options {
                    if source_tab(ui, &t, name, self.tab == tab, width).clicked() {
                        self.tab = tab;
                    }
                }
            });
        });
        let foot = 60.0;
        let room = ui.available_height() - foot;
        ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false).max_height(room).min_scrolled_height(room).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(19, 15)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 7.5;
                match self.tab {
                    Tab::Installed => self.installed_tab(ui, cx),
                    Tab::Cache => self.cache_tab(ui, &t),
                    Tab::Upload => self.upload_tab(ui, cx, checking),
                }
            });
        });
        line(ui, ui.max_rect().bottom() - foot);
        let foot = Rect::from_min_max(pos2(ui.max_rect().left(), ui.max_rect().bottom() - foot), ui.max_rect().max).shrink2(vec2(19.0, 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(foot).layout(Layout::right_to_left(Align::Center)), |ui| {
            if button(ui, &t, &format!("Confirm ({})", self.draft.len()), true).clicked() {
                answer = Some(true);
            }
            if button(ui, &t, "Cancel", false).clicked() {
                answer = Some(false);
            }
        });
        answer
    }

    fn installed_tab(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if self.installed.asked.is_some() {
            ui.vertical_centered(|ui| ui.add(Spinner::new().color(t.accent)));
            return;
        }
        if !self.found {
            ui.add_space(8.0);
            label(ui, "Couldn't find Minecraft's resource packs folder.", 13.0, RED);
            label(ui, if self.installed.path.is_empty() { "No path detected" } else { &self.installed.path }, 11.3, t.muted);
            ui.add_space(8.0);
            let busy = self.choosing.is_some();
            let pressed = ui.add_enabled_ui(!busy, |ui| button(ui, &t, if busy { "Opening..." } else { "Choose Folder" }, true).clicked()).inner;
            if pressed && let Some(dir) = rfd::FileDialog::new().pick_folder() {
                let dir = dir.to_string_lossy().into_owned();
                self.choosing = Some((cx.call("SetResourcePacksPath", json!([dir])), dir));
            }
            return;
        }
        label(ui, &self.installed.path, 11.3, t.muted);
        search(ui, &t, &mut self.query);
        ui.horizontal(|ui| {
            ui.set_height(18.0);
            heading(ui, &format!("{} selected", self.draft.len()), 12.0, t.accent);
            if !self.draft.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Button::new(RichText::new("UNSELECT ALL").size(11.3).color(t.muted)).frame(false)).clicked() {
                        self.draft.clear();
                    }
                });
            }
        });
        if self.installed.packs.is_empty() {
            return empty(ui, &t, "No packs found.");
        }
        if !pack_grid(ui, &t, &mut self.installed, "installed", &self.query, &mut self.draft) {
            let mut job = LayoutJob::default();
            for (part, font_id) in [("No packs match \"", FontId::proportional(13.0)), (&self.query, bold(13.0)), ("\".", FontId::proportional(13.0))] {
                job.append(part, 0.0, TextFormat { font_id, color: t.muted, ..Default::default() });
            }
            empty(ui, &t, job);
        }
    }

    fn cache_tab(&mut self, ui: &mut Ui, t: &Look) {
        label(ui, "Packs from your Minecraft pack cache. Edits write back to the cache in place.", 11.7, t.muted);
        search(ui, t, &mut self.query);
        if self.cache_asked.is_some() || self.caches.iter().any(|s| s.asked.is_some()) {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.add(Spinner::new().color(t.accent));
                label(ui, "Scanning pack cache...", 13.0, t.muted);
            });
            return;
        }
        let mut any = false;
        for source in &mut self.caches {
            if !source.packs.iter().any(|p| p.matches(&self.query)) {
                continue;
            }
            any = true;
            let row = ui.horizontal(|ui| {
                ui.add(Label::new(RichText::new(&source.name).font(bold(10.8)).color(t.text2)));
                ui.add(Label::new(RichText::new(&source.path).size(9.3).color(t.muted)).truncate()).on_hover_text(&source.path);
            });
            ui.painter().hline(ui.max_rect().x_range(), row.response.rect.bottom() + 4.0, Stroke::new(1.0, t.line));
            ui.add_space(5.0);
            pack_grid(ui, t, source, "cache", &self.query, &mut self.draft);
            ui.add_space(7.5);
        }
        if !any {
            let none = "No Minecraft pack cache found.".to_owned();
            empty(ui, t, if self.query.is_empty() { none } else { format!("No packs match \"{}\".", self.query) });
        }
    }

    fn upload_tab(&mut self, ui: &mut Ui, cx: &mut Cx, checking: &mut Option<(Option<Reply>, PathBuf)>) {
        let t = cx.look;
        let mut job = LayoutJob::default();
        let plain = TextFormat { font_id: FontId::proportional(11.7), color: t.muted, ..Default::default() };
        let code = TextFormat { font_id: FontId::monospace(11.0), color: t.text2, background: t.input, ..Default::default() };
        job.append("Upload an .mcpack to merge into it. The result is exported as a new ", 0.0, plain.clone());
        job.append("<name>-sky.mcpack", 0.0, code);
        job.append(" in your output folder.", 0.0, plain);
        ui.add(Label::new(job).wrap());

        let shown = self.upload.as_ref().map(|(p, size)| (file_name(p), format!("{:.1} KB", *size as f64 / 1024.0)));
        if let Some(path) = zone(ui, &t, "Drop a .mcpack here or click to upload", None, shown, &["mcpack"], true) {
            if has_type(&path, &["mcpack"]) {
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                self.upload = Some((path, size));
            } else {
                cx.error("Must be a .mcpack file.");
            }
        }
        let busy = checking.is_some();
        let width = ui.available_width();
        ui.add_enabled_ui(!busy && self.upload.is_some(), |ui| {
            if wide_button(ui, &t, if busy { "Checking..." } else { "Add Uploaded Pack" }, true, width).clicked() && let Some((path, _)) = &self.upload {
                *checking = Some((cx.call("CheckPack", json!([file(path), file_name(path)])), path.clone()));
            }
        });
        let uploads: Vec<Target> = self.draft.iter().filter(|d| d.kind == "upload").cloned().collect();
        if !uploads.is_empty() {
            label(ui, &format!("{} uploaded pack(s) selected. Click to remove.", uploads.len()), 11.7, t.muted);
        }
        for target in uploads {
            if pack_card(ui, &t, "upload", &target.name, "", None, true) {
                toggle_target(&mut self.draft, target);
            }
        }
    }
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

fn read_packs(ctx: &Context, list: Value, dir: &str, icon: &str) -> Vec<Pack> {
    let Value::Array(list) = list else { return vec![] };
    let mut jobs = vec![];
    let packs = list.into_iter().map(|mut v| {
        let coming = match v[icon].take() {
            Value::String(uri) if !uri.is_empty() => {
                let (tx, rx) = channel();
                jobs.push((tx, uri));
                Some(rx)
            }
            _ => None,
        };
        Pack { dir: text(&v, dir), name: text(&v, "name"), about: text(&v, "description"), coming, icon: None }
    }).collect();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for (tx, uri) in jobs {
            let Some(img) = thumbnail(&uri) else { continue };
            // Nobody listens any more once the drawer is closed.
            if tx.send(img).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    packs
}

/// A pack icon, no bigger than it is ever shown.
fn thumbnail(uri: &str) -> Option<ColorImage> {
    let mut img = image::load_from_memory(&data_uri(uri)?).ok()?;
    let most = ICON as u32 * 2;
    if img.width().max(img.height()) > most {
        img = img.thumbnail(most, most);
    }
    let img = img.into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img))
}

/// The packs that match, as cards. False when none does.
fn pack_grid(ui: &mut Ui, t: &Look, source: &mut Source, kind: &'static str, query: &str, draft: &mut Vec<Target>) -> bool {
    let base = if kind == "cache" { source.path.as_str() } else { "" };
    let mut any = false;
    for pack in source.packs.iter_mut().filter(|p| p.matches(query)) {
        any = true;
        let visible = ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, vec2(1.0, ICON)));
        if visible && let Some(img) = pack.coming.as_ref().and_then(|c| c.try_recv().ok()) {
            let small = img.width() < ICON as usize;
            pack.icon = Some(ui.ctx().load_texture("pack-icon", img, if small { TextureOptions::NEAREST } else { TextureOptions::LINEAR }));
            pack.coming = None;
        }
        let on = draft.iter().any(|d| d.is(kind, &pack.dir, base));
        if ui.push_id((base, &pack.dir), |ui| pack_card(ui, t, kind, &pack.name, &pack.about, pack.icon.as_ref(), on)).inner {
            toggle_target(draft, Target { kind, name: pack.dir.clone(), base: base.into(), file: None });
        }
    }
    any
}

fn pack_card(ui: &mut Ui, t: &Look, kind: &str, name: &str, about: &str, icon: Option<&TextureHandle>, on: bool) -> bool {
    let width = ui.available_width();
    let card = panel(ui, t, width, Margin::same(11), |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = vec2(11.0, 2.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(ICON), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, 6, t.hover3);
            if let Some(i) = icon {
                let size = i.resolution_vec2();
                let uv = Rect::from_center_size(pos2(0.5, 0.5), Vec2::splat(size.min_elem()) / size);
                p.add(epaint::RectShape::filled(rect, 6, Color32::WHITE).with_texture(i.id(), uv));
            }
            if on {
                p.rect_filled(rect, 6, Color32::from_black_alpha(128));
                p.text(rect.center(), Align2::CENTER_CENTER, icon::CHECK_FAT, FontId::proportional(18.0), t.accent);
            }
            ui.vertical(|ui| {
                coded_lines(ui, t, name, 12.0, t.text);
                if !about.is_empty() {
                    coded_lines(ui, t, about, 10.5, t.muted);
                }
            });
        });
    }).response;
    let r = ui.interact(card.rect, ui.scope_id().with((kind, name)), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, 7, Stroke::new(2.0, t.accent), StrokeKind::Inside);
    }
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Text with § codes, each line cut off on its own while its colours carry on into the next.
fn coded_lines(ui: &mut Ui, t: &Look, text: &str, size: f32, color: Color32) {
    let mut carried = String::new();
    for line in text.lines() {
        ui.add(Label::new(t.coded(&format!("{carried}{line}"), size, color)).truncate().selectable(false));
        for (i, _) in line.match_indices('§') {
            let code: String = line[i..].chars().take(2).collect();
            if t.coded(&code, size, color).text.is_empty() {
                carried += &code;
            }
        }
    }
}

fn caption(ui: &mut Ui, t: &Look, text: &str) {
    ui.add(Label::new(RichText::new(text.to_uppercase()).size(11.3).extra_letter_spacing(0.6).color(t.muted)));
}

fn empty(ui: &mut Ui, t: &Look, text: impl Into<WidgetText>) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| ui.add(Label::new(text.into().color(t.muted)).wrap()));
}

fn search(ui: &mut Ui, t: &Look, query: &mut String) {
    let edit = text_box(ui, query, "Search packs...");
    if !query.is_empty() {
        let rect = Rect::from_center_size(edit.rect.right_center() - vec2(14.0, 0.0), Vec2::splat(18.0));
        let clear = ui.place(rect, Button::new(RichText::new("×").size(15.0).color(t.muted)).frame(false));
        clear.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Clear search"));
        if clear.on_hover_text("Clear search").clicked() {
            query.clear();
        }
    }
}

/// The dashed box for one file: a hint while empty, then the file's name and size. Any dropped file is returned,
/// so the caller can say what is wrong with it.
fn zone(ui: &mut Ui, t: &Look, hint: &str, types_hint: Option<&str>, chosen: Option<(String, String)>, types: &[&str], active: bool) -> Option<PathBuf> {
    let height = match (&chosen, types_hint) {
        (Some(_), _) => 69.0,
        (None, Some(_)) => 131.0,
        (None, None) => 80.0,
    };
    let (rect, zone) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let hot = zone.has_focus() || active && ui.input(|i| !i.raw.hovered_files.is_empty());
    let (r, p) = (rect.shrink(1.0), ui.painter());
    p.rect_filled(rect, 8, if hot { t.accent_soft } else { t.surface });
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    p.extend(Shape::dashed_line(&corners, Stroke::new(2.0, if hot { t.accent } else { t.strong }), 7.0, 5.0));
    let mid = rect.center();
    let centred = |y: f32, text: &str, size: f32, color| _ = p.text(mid + vec2(0.0, y), Align2::CENTER_CENTER, text, FontId::proportional(size), color);
    let name = match &chosen {
        Some((name, size)) => {
            let inner = rect.shrink2(vec2(24.0, 0.0));
            let size = p.text(inner.right_center(), Align2::RIGHT_CENTER, size, FontId::proportional(11.3), t.muted);
            let mut job = LayoutJob::simple(name.clone(), FontId::proportional(13.0), t.text2, size.left() - 15.0 - inner.left());
            (job.wrap.max_rows, job.wrap.break_anywhere) = (3, true);
            let galley = p.layout_job(job);
            p.galley(inner.left_center() - vec2(0.0, galley.size().y / 2.0), galley, t.text2);
            name
        }
        None => {
            if let Some(types) = types_hint {
                centred(-30.0, icon::CLOUD_ARROW_UP, 29.0, t.muted);
                centred(8.0, hint, 13.0, t.text2);
                centred(31.0, types, 11.3, t.muted);
            } else {
                centred(0.0, hint, 13.0, t.text2);
            }
            hint
        }
    };
    zone.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if zone.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        return pick(types);
    }
    ui.input(|i| i.raw.dropped_files.first().filter(|_| active).map(|f| f.path().to_owned()))
}

/// Equally wide choice buttons that fill the row; returns the one clicked.
fn tabs<T: Copy + PartialEq>(ui: &mut Ui, t: &Look, now: T, options: &[(T, &str)]) -> Option<T> {
    let gap = 5.6;
    let width = (ui.available_width() - gap * (options.len() - 1) as f32) / options.len() as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        options.iter().filter(|(value, name)| wide_button(ui, t, name, *value == now, width).clicked()).last().map(|o| o.0)
    }).inner
}

/// `look::button` at a given width.
fn wide_button(ui: &mut Ui, t: &Look, text: &str, main: bool, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 29.0), Sense::click());
    let (fill, edge, color) =
        if main { (t.accent, t.accent_dark, Color32::WHITE) } else { (t.button, t.button_edge, t.button_text) };
    let down = response.is_pointer_button_down_on();
    let face = rect.with_max_y(rect.max.y - 3.0).translate(vec2(0.0, if down { 2.0 } else { 0.0 })).shrink2(vec2(2.0, 0.0));
    let fill = if response.hovered() { fill.lerp_to_gamma(Color32::WHITE, 0.08) } else { fill };
    let p = ui.painter();
    p.rect_filled(rect, 4, edge);
    p.rect_filled(face.with_min_y(face.min.y + 2.0), 3, fill);
    p.text(face.center(), Align2::CENTER_CENTER, text.to_uppercase(), bold(11.3), color);
    if response.has_focus() {
        p.rect_stroke(rect, 4, Stroke::new(2.0, t.accent_light), StrokeKind::Outside);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn source_tab(ui: &mut Ui, t: &Look, text: &str, on: bool, width: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 31.0), Sense::click());
    let lit = r.hovered() || r.has_focus();
    let (fill, edge, color) = match (on, lit) {
        (true, _) => (Color32::TRANSPARENT, t.accent, t.accent),
        (_, true) => (t.hover, t.strong, t.text2),
        _ => (t.input, t.strong, t.muted),
    };
    ui.painter().rect(rect, 4, fill, Stroke::new(if r.has_focus() { 2.0 } else { 1.0 }, edge), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text.to_uppercase(), FontId::proportional(10.8), color);
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, text));
    r.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggling_and_the_job_arguments() {
        let target = |kind, name: &str, base: &str, file: Option<&str>| Target { kind, name: name.into(), base: base.into(), file: file.map(Into::into) };
        let mut list = vec![];
        toggle_target(&mut list, target("installed", "A", "", None));
        toggle_target(&mut list, target("cache", "A", "C:/cache", None));
        toggle_target(&mut list, target("upload", "u.mcpack", "", Some("C:/u.mcpack")));
        toggle_target(&mut list, target("installed", "A", "", None));
        let args = job_args(std::path::Path::new("C:/x/sky.png"), 512, &list, true);
        assert_eq!(args, json!([
            { "$file": "C:/x/sky.png" }, "sky.png", 512,
            [
                { "kind": "cache", "name": "A", "basePath": "C:/cache", "data": null },
                { "kind": "upload", "name": "u.mcpack", "basePath": "", "data": { "$file": "C:/u.mcpack" } },
            ],
            "cross", null,
        ]));
    }

    #[test]
    fn search_looks_at_name_folder_and_description() {
        let pack = Pack { dir: "folder1".into(), name: "Blue §aSky".into(), about: "By Someone".into(), coming: None, icon: None };
        assert!(["", "  ", "SKY", "folder", "someone "].iter().all(|q| pack.matches(q)));
        assert!(!pack.matches("red"));
    }
}

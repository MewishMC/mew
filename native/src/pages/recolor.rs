//! Pack Editor start page: the native version of RecolorTool.vue.
//!
//! Opening a pack sets `cx.edit` to the object RecolorTool.vue emits with `open-display`:
//! - `{ kind: "installed", dirName }`
//! - `{ kind: "cache", dirName, basePath }`
//! - `{ kind: "upload", folders, packName, sessionId }`
use crate::{backend::*, cx::*, look::*};
use chrono::{DateTime, Local, Utc};
use eframe::egui::{self, *};
use egui_phosphor::fill as icon;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
};

const DISCARD: &str = "recolor-discard:";

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Installed,
    Cache,
    Upload,
}

struct Pack {
    dir: String,
    name: String,
    description: String,
    size: u64,
}

impl Pack {
    fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        [&self.name, &self.dir, &self.description].iter().any(|s| s.to_lowercase().contains(&q))
    }
}

/// A folder of cached packs. `asked` is set until its list arrives.
struct Source {
    name: String,
    path: String,
    asked: Option<Reply>,
    packs: Vec<Pack>,
}

struct Upload {
    path: PathBuf,
    name: String,
    size: String,
    kind: &'static str,
    modified: String,
}

#[derive(Default)]
pub struct Page {
    tab: Tab,
    search: String,
    upload: Option<Upload>,
    /// What came from the helper. Dropped whenever the page is left, so it is empty until the page loads again.
    lists: Option<Lists>,
    /// Checking an upload, in its own helper so the pack's memory is freed afterwards.
    checking: Option<(Backend, Option<Reply>)>,
}

#[derive(Default)]
struct Lists {
    asked: Option<Reply>,
    packs: Vec<Pack>,
    asked_cache: Option<Reply>,
    cache: Vec<Source>,
    asked_sessions: Option<Reply>,
    sessions: Vec<Value>,
    deleting: Option<Reply>,
    icons: Icons,
}

/// Pack icons, decoded off the UI thread and shrunk to the size they are shown at.
#[derive(Default)]
pub struct Icons {
    decoding: Vec<Receiver<(String, ColorImage)>>,
    shown: HashMap<String, TextureHandle>,
}

impl Icons {
    /// `icons` are keys with data URIs, `size` is in points.
    pub fn load(&mut self, ctx: &Context, icons: Vec<(String, String)>, size: f32) {
        let (tx, rx) = channel();
        self.decoding.push(rx);
        let (ctx, size) = (ctx.clone(), (size * ctx.pixels_per_point()).round() as u32);
        std::thread::spawn(move || {
            for (key, uri) in icons {
                if let Some(img) = thumbnail(&uri, size) {
                    if tx.send((key, img)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        });
    }

    pub fn poll(&mut self, ctx: &Context) {
        for rx in &self.decoding {
            for (key, img) in rx.try_iter() {
                self.shown.insert(key.clone(), ctx.load_texture(key, img, TextureOptions::NEAREST));
            }
        }
    }

    pub fn paint(&self, p: &egui::Painter, key: &str, rect: Rect, radius: u8) -> bool {
        let Some(icon) = self.shown.get(key) else { return false };
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        p.add(epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(icon.id(), uv));
        true
    }
}

/// The middle square of an image, at most `size` pixels wide, with hard pixels as in the current app.
fn thumbnail(uri: &str, size: u32) -> Option<ColorImage> {
    let img = image::load_from_memory(&data_uri(uri)?).ok()?;
    let side = img.width().min(img.height());
    let mut img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    if side > size {
        img = img.resize_exact(size, size, image::imageops::FilterType::Nearest);
    }
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img.into_rgba8()))
}

/// Splits the helper's pack list into packs and icons; `base` keeps icon keys of different folders apart.
fn packs(list: Value, base: &str) -> (Vec<Pack>, Vec<(String, String)>) {
    let mut icons = vec![];
    let Value::Array(list) = list else { return Default::default() };
    let packs = list.into_iter().map(|v| {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let pack = Pack { dir: text("dirName"), name: text("name"), description: text("description"), size: v["size"].as_u64().unwrap_or(0) };
        icons.push((format!("{base}/{}", pack.dir), text("iconURI")));
        pack
    }).collect();
    (packs, icons)
}

fn bytes(n: u64) -> String {
    let (mut n, mut i) = (n as f64, 0);
    while n >= 1024.0 && i < 3 {
        n /= 1024.0;
        i += 1;
    }
    format!("{n:.*} {}", (i > 0) as usize, ["B", "KB", "MB", "GB"][i])
}

fn ago(now: i64, then: i64) -> String {
    let mins = (now - then).div_euclid(60_000);
    match mins {
        _ if then == 0 => String::new(),
        ..1 => "just now".into(),
        1..60 => format!("{mins}m ago"),
        60..1440 => format!("{}h ago", mins / 60),
        _ => format!("{}d ago", mins / 1440),
    }
}

/// The pack's file name without its extension.
fn session_name(s: &Value) -> String {
    let name = pack_name(s);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !ext.is_empty() => stem.into(),
        _ => name.into(),
    }
}

fn pack_name(s: &Value) -> &str {
    s["packName"].as_str().filter(|n| !n.is_empty()).unwrap_or("Uploaded Pack")
}

fn session_source(s: &Value) -> Value {
    let folders = if s["folders"].is_array() { s["folders"].clone() } else { json!([]) };
    json!({ "kind": "upload", "folders": folders, "packName": pack_name(s), "sessionId": s["id"] })
}

fn read_upload(path: PathBuf) -> Upload {
    let meta = std::fs::metadata(&path).ok();
    let size = meta.as_ref().map_or(0, |m| m.len());
    let modified = meta.and_then(|m| m.modified().ok()).map(DateTime::<Local>::from);
    Upload {
        name: file_name(&path),
        size: format!("{:.2} MB", size as f64 / 1024.0 / 1024.0),
        kind: if has_type(&path, &["zip"]) { "application/x-zip-compressed" } else { "application/x-mcpack" },
        modified: modified.map(|d| format!("modified {}", d.format("%-m/%-d/%Y"))).unwrap_or_default(),
        path,
    }
}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let lists = self.lists.get_or_insert_with(|| Lists {
            asked: cx.call("GetPackListWithInfo", json!([])),
            asked_cache: cx.call("GetPackCache", json!([])),
            asked_sessions: cx.call("ListSessions", json!([])),
            ..Default::default()
        });
        lists.update(cx);
        self.check(cx);

        page(ui, 560.0, true, |ui, width| {
            card(ui, &t, "Pack Editor", width, |ui| {
                label(ui, "Edit textures in an installed pack or upload a pack to recolor it.", 13.0, t.muted);
                ui.add_space(6.0);
                self.tabs(ui, &t);
                ui.add_space(10.0);
                match self.tab {
                    Tab::Installed => self.installed(ui, cx),
                    Tab::Cache => self.cache(ui, cx),
                    Tab::Upload => self.upload(ui, cx),
                }
            });
        });
        if cx.edit.is_some() || cx.go.is_some_and(|p| p != cx.page) {
            self.lists = None;
        }
    }

    fn check(&mut self, cx: &mut Cx) {
        let Some((_, reply)) = &mut self.checking else { return };
        if let Some(outcome) = ready(reply) {
            self.checking = None;
            match outcome {
                Ok(v) if v["valid"] == true => {
                    let name = self.upload.as_ref().map(|u| u.name.as_str());
                    cx.edit = Some(json!({ "kind": "upload", "folders": v["folders"], "packName": name, "sessionId": v["sessionId"] }));
                }
                Ok(v) => cx.error(v["errorMsg"].as_str().unwrap_or("Invalid pack")),
                Err(e) => cx.error(e),
            }
            return;
        }
        let t = cx.look;
        let frame = Frame::new().fill(t.surface).stroke(Stroke::new(2.0, t.ring)).corner_radius(8).inner_margin(22);
        Modal::new(Id::unique("recolor-checking")).frame(frame).show(&cx.ctx, |ui| {
            ui.set_width(360.0);
            ui.vertical_centered(|ui| {
                heading(ui, "Checking", 20.0, t.text);
                ui.add_space(4.0);
                label(ui, "Loading pack...", 13.5, t.text2);
                ui.add_space(12.0);
                ui.add(Spinner::new().size(34.0).color(t.accent));
            });
        });
    }

    fn tabs(&mut self, ui: &mut Ui, t: &Look) {
        ui.columns(3, |cols| {
            for (ui, (tab, name)) in cols.iter_mut().zip([(Tab::Installed, "Installed Pack"), (Tab::Cache, "Pack Cache"), (Tab::Upload, "Upload .mcpack")]) {
                if wide_button(ui, t, name, self.tab == tab).clicked() {
                    self.tab = tab;
                }
            }
        });
    }

    fn installed(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let Some(lists) = &self.lists else { return };
        search_box(ui, &t, &mut self.search);
        let shown: Vec<&Pack> = lists.packs.iter().filter(|p| p.matches(&self.search)).collect();
        if lists.asked.is_some() {
            loading(ui, &t, "Loading packs...");
        } else if lists.packs.is_empty() {
            note(ui, &t, "No packs found in your resource packs folder.", None);
        } else if shown.is_empty() {
            note(ui, &t, "No packs match \"", Some(&self.search));
        } else {
            ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                if let Some(p) = grid(ui, &t, &shown, &lists.icons, "", false) {
                    cx.edit = Some(json!({ "kind": "installed", "dirName": p.dir }));
                }
            });
        }
    }

    fn cache(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let Some(lists) = &self.lists else { return };
        label(ui, "Packs found in your Minecraft pack cache. Edits write back to the cache in place. Change the cache path in Settings for custom clients.", 13.0, t.muted);
        ui.add_space(6.0);
        search_box(ui, &t, &mut self.search);
        if lists.asked_cache.is_some() || lists.cache.iter().any(|s| s.asked.is_some()) {
            loading(ui, &t, "Scanning pack cache...");
            return;
        }
        if lists.cache.is_empty() {
            note(ui, &t, "No Minecraft pack cache found.", None);
            return;
        }
        ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
            for source in &lists.cache {
                let shown: Vec<&Pack> = source.packs.iter().filter(|p| p.matches(&self.search)).collect();
                // The current app leaves out a source with nothing to show.
                if shown.is_empty() {
                    continue;
                }
                ui.horizontal(|ui| {
                    heading(ui, &source.name, 10.8, t.text2);
                    ui.add(Label::new(RichText::new(&source.path).size(9.3).color(t.muted)).truncate()).on_hover_text(&source.path);
                });
                crate::pages::settings::rule(ui, &t);
                if let Some(p) = grid(ui, &t, &shown, &lists.icons, &source.path, true) {
                    cx.edit = Some(json!({ "kind": "cache", "dirName": p.dir, "basePath": source.path }));
                }
            }
        });
    }

    fn upload(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if let Some(lists) = self.lists.as_ref().filter(|l| !l.sessions.is_empty()) {
            sessions(ui, cx, &lists.sessions);
            ui.add_space(6.0);
        }
        label(ui, "Drag and drop your pack here or click to upload.", 13.0, t.muted);
        ui.add_space(6.0);
        if let Some(path) = upload_zone(ui, &t, self.upload.as_ref()) {
            self.upload = Some(read_upload(path));
        }
        ui.add_space(6.0);
        label(ui, "After uploading click confirm to start editing your pack.", 13.0, t.muted);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if button(ui, &t, "Cancel", false).clicked() {
                self.upload = None;
            }
            if button(ui, &t, "Confirm", true).clicked() {
                match &self.upload {
                    None => cx.error("Please upload a file first."),
                    Some(u) => match Backend::start("job", &cx.ctx) {
                        Ok(helper) => {
                            let reply = helper.call("CheckPack", json!([file(&u.path), u.name]));
                            self.checking = Some((helper, Some(reply)));
                        }
                        Err(e) => cx.error(e),
                    },
                }
            }
        });
    }
}

impl Lists {
    fn update(&mut self, cx: &mut Cx) {
        self.icons.poll(&cx.ctx);
        match ready(&mut self.asked) {
            Some(Ok(list)) => {
                let (packs, icons) = packs(list, "");
                self.packs = packs;
                self.icons.load(&cx.ctx, icons, 56.0);
            }
            Some(Err(e)) => cx.error(e),
            None => {}
        }
        match ready(&mut self.asked_cache) {
            Some(Ok(list)) => {
                self.cache = list.as_array().into_iter().flatten().map(|s| {
                    let text = |k: &str| s[k].as_str().unwrap_or_default().to_owned();
                    Source { name: text("name"), path: text("path"), asked: cx.call("GetPackCacheList", json!([s["path"]])), packs: vec![] }
                }).collect();
            }
            Some(Err(e)) => cx.error(e),
            None => {}
        }
        for source in &mut self.cache {
            if let Some(Ok(list)) = ready(&mut source.asked) {
                let (packs, icons) = packs(list, &source.path);
                source.packs = packs;
                self.icons.load(&cx.ctx, icons, 56.0);
            }
        }
        if let Some(outcome) = ready(&mut self.asked_sessions) {
            self.sessions = match outcome {
                Ok(Value::Array(list)) => list.into_iter().filter(|s| s["id"].as_str().is_some_and(|id| !id.is_empty())).collect(),
                _ => vec![],
            };
        }
        if let Some(id) = cx.confirmed.as_deref().and_then(|c| c.strip_prefix(DISCARD)) {
            self.deleting = cx.call("DeleteSession", json!([id]));
        }
        if let Some(outcome) = ready(&mut self.deleting) {
            if let Err(e) = outcome {
                cx.error(e);
            }
            self.asked_sessions = cx.call("ListSessions", json!([]));
        }
    }
}

/// `button` with its row's full width.
fn wide_button(ui: &mut Ui, t: &Look, text: &str, on: bool) -> Response {
    let (fill, edge, color) = if on { (t.accent, t.accent_dark, Color32::WHITE) } else { (t.button, t.button_edge, t.button_text) };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, text));
    let down = r.is_pointer_button_down_on();
    let face = rect.with_max_y(rect.max.y - 3.0).translate(vec2(0.0, if down { 2.0 } else { 0.0 })).shrink2(vec2(2.0, 0.0));
    let p = ui.painter();
    p.rect_filled(rect, 4, edge);
    p.rect_filled(face.with_min_y(face.min.y + 2.0), 3, if r.hovered() { fill.lerp_to_gamma(Color32::WHITE, 0.08) } else { fill });
    p.text(face.center(), Align2::CENTER_CENTER, text.to_uppercase(), bold(11.3), color);
    if r.has_focus() {
        p.rect_stroke(rect, 4, Stroke::new(2.0, t.accent_light), StrokeKind::Outside);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

fn search_box(ui: &mut Ui, t: &Look, query: &mut String) {
    let margin = Margin { left: 31, right: 31, top: 9, bottom: 9 };
    let hint = RichText::new("Search packs...").color(t.muted);
    let edit = ui.add(TextEdit::singleline(query).hint_text(hint).desired_width(f32::INFINITY).margin(margin));
    let p = edit.rect.left_center() + vec2(18.0, 0.0);
    ui.painter().text(p, Align2::CENTER_CENTER, icon::MAGNIFYING_GLASS, FontId::proportional(13.0), t.muted);
    if !query.is_empty() {
        let rect = Rect::from_center_size(edit.rect.right_center() - vec2(17.0, 0.0), Vec2::splat(20.0));
        let r = ui.interact(rect, edit.id.with("clear"), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Clear search"));
        let color = if r.hovered() || r.has_focus() { t.text2 } else { t.muted };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "×", FontId::proportional(18.0), color);
        if r.on_hover_text("Clear search").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            query.clear();
        }
    }
    ui.add_space(6.0);
}

fn loading(ui: &mut Ui, t: &Look, text: &str) {
    ui.add_space(26.0);
    let width = ui.painter().layout_no_wrap(text.into(), FontId::proportional(13.0), t.muted).size().x + 22.0;
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - width) / 2.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add(Spinner::new().size(14.0).color(t.muted));
        label(ui, text, 13.0, t.muted);
    });
    ui.add_space(26.0);
}

/// A centred line. `query` is added in bold, and closes the quote that `text` opens.
fn note(ui: &mut Ui, t: &Look, text: &str, query: Option<&str>) {
    let mut job = text::LayoutJob::default();
    let plain = TextFormat { font_id: FontId::proportional(13.0), color: t.muted, ..Default::default() };
    job.append(text, 0.0, plain.clone());
    if let Some(q) = query {
        job.append(q, 0.0, TextFormat { font_id: bold(13.0), ..plain.clone() });
        job.append("\".", 0.0, plain);
    }
    ui.vertical_centered(|ui| {
        ui.add_space(26.0);
        ui.add(Label::new(job).wrap());
        ui.add_space(26.0);
    });
}

/// Pack cards in columns of at least 140 points. Returns the one clicked.
fn grid<'a>(ui: &mut Ui, t: &Look, packs: &[&'a Pack], icons: &Icons, base: &str, cached: bool) -> Option<&'a Pack> {
    const GAP: f32 = 11.0;
    const HEIGHT: f32 = 128.0;
    let width = ui.available_width() - 4.0;
    let columns = ((width + GAP) / (140.0 + GAP)).floor().max(1.0);
    let each = (width - GAP * (columns - 1.0)) / columns;
    let rows = packs.len().div_ceil(columns as usize) as f32;
    let (area, _) = ui.allocate_exact_size(vec2(width + 4.0, rows * (HEIGHT + GAP) - GAP + 8.0), Sense::hover());
    let mut picked = None;
    for (i, pack) in packs.iter().enumerate() {
        let (column, row) = (i % columns as usize, i / columns as usize);
        let at = area.min + vec2(2.0 + column as f32 * (each + GAP), 4.0 + row as f32 * (HEIGHT + GAP));
        let slot = Rect::from_min_size(at, vec2(each, HEIGHT));
        let r = ui.interact(slot, ui.scope_id().with((base, &pack.dir)), Sense::click());
        if r.gained_focus() {
            r.scroll_to_me(None);
        }
        if !ui.is_rect_visible(slot) {
            continue;
        }
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, t.coded(&pack.name, 12.0, t.text).text));
        let rect = slot.translate(vec2(0.0, if r.hovered() { -2.0 } else { 0.0 }));
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| panel(ui, t, each, Margin::ZERO, |ui| ui.allocate_space(rect.size())));
        let p = ui.painter();
        let face = Rect::from_center_size(rect.center_top() + vec2(0.0, 45.0), Vec2::splat(56.0));
        if !icons.paint(p, &format!("{base}/{}", pack.dir), face, 10) {
            p.rect_filled(face, 10, t.hover);
            p.text(face.center(), Align2::CENTER_CENTER, icon::PACKAGE, FontId::proportional(18.0), t.muted);
        }
        p.rect_stroke(face, 10, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let mut job = t.coded(&pack.name, 12.0, t.text);
        // The current app shows these names in semibold.
        for section in &mut job.sections {
            section.format.font_id = bold(12.0);
        }
        job.wrap = text::TextWrapping::truncate_at_width(each - 34.0);
        let name = p.layout_job(job);
        p.galley(pos2(rect.center().x - name.size().x / 2.0, rect.top() + 82.0), name, t.text);
        let size = if cached { format!("from cache · {}", bytes(pack.size)) } else { bytes(pack.size) };
        p.text(pos2(rect.center().x, rect.top() + 101.0), Align2::CENTER_TOP, size, FontId::proportional(9.0), t.muted);
        if r.has_focus() {
            p.rect_stroke(rect, 7, Stroke::new(2.0, t.accent), StrokeKind::Outside);
        }
        let r = r.on_hover_cursor(CursorIcon::PointingHand);
        let r = if cached && !pack.description.is_empty() { r.on_hover_text(&pack.description) } else { r };
        if r.clicked() {
            picked = Some(*pack);
        }
    }
    picked
}

fn sessions(ui: &mut Ui, cx: &mut Cx, list: &[Value]) {
    let t = cx.look;
    Frame::new().fill(t.input).stroke(Stroke::new(1.0, t.line)).corner_radius(8).inner_margin(11).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        label(ui, &format!("{} Unfinished edits", icon::CLOCK_COUNTER_CLOCKWISE), 12.2, t.muted);
        ui.add_space(7.0);
        for s in list {
            let id = s["id"].as_str().unwrap_or_default();
            let name = session_name(s);
            let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
            row.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Continue editing {name}")));
            let bin = Rect::from_center_size(rect.right_center() - vec2(22.0, 0.0), vec2(30.0, 28.0));
            let del = ui.interact(bin, row.id.with("discard"), Sense::click());
            del.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Discard session {name}")));
            let p = ui.painter();
            if row.hovered() || row.has_focus() || del.hovered() {
                p.rect_filled(rect, 6, t.body);
            }
            p.text(rect.left_center() + vec2(15.0, 0.0), Align2::CENTER_CENTER, icon::NOTE_PENCIL, FontId::proportional(16.0), t.accent);
            let mut job = text::LayoutJob::simple_singleline(name.clone(), FontId::proportional(13.0), t.text);
            job.wrap = text::TextWrapping::truncate_at_width(bin.left() - rect.left() - 42.0);
            p.galley(rect.left_top() + vec2(32.0, 7.0), p.layout_job(job), t.text);
            let edited = format!("edited {}", ago(Utc::now().timestamp_millis(), s["updatedAt"].as_i64().unwrap_or(0)));
            p.text(rect.left_top() + vec2(32.0, 26.0), Align2::LEFT_TOP, edited, FontId::proportional(11.3), t.muted);
            let hot = del.hovered() || del.has_focus();
            p.text(bin.center(), Align2::CENTER_CENTER, icon::TRASH, FontId::proportional(15.0), if hot { Color32::from_rgb(0xe5, 0x53, 0x4b) } else { t.muted });
            if del.on_hover_text("Discard session").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                cx.ask("Discard session?", &format!("The working copy of {name} and all edits in it will be deleted."), "Discard", format!("{DISCARD}{id}"));
            } else if row.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                cx.edit = Some(session_source(s));
            }
        }
    });
}

/// The dashed area: an icon until a file is chosen, then the file's details.
fn upload_zone(ui: &mut Ui, t: &Look, chosen: Option<&Upload>) -> Option<PathBuf> {
    let (rect, zone) = ui.allocate_exact_size(vec2(ui.available_width(), if chosen.is_some() { 124.0 } else { 100.0 }), Sense::click());
    zone.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Upload a .mcpack"));
    let hot = zone.hovered() || zone.has_focus() || ui.input(|i| !i.raw.hovered_files.is_empty());
    let p = ui.painter();
    if hot {
        p.rect_filled(rect, 8, t.accent_soft);
    }
    let r = rect.shrink(1.0);
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    p.extend(Shape::dashed_line(&corners, Stroke::new(2.0, if hot { t.accent } else { t.strong }), 7.0, 5.0));
    if let Some(u) = chosen {
        let inner = rect.shrink2(vec2(32.0, 30.0));
        let chip = |right: bool, pos: Pos2, text: &str, size: f32, color: Color32| {
            let galley = p.layout_no_wrap(text.into(), FontId::proportional(size), color);
            let size = galley.size() + vec2(14.0, 6.0);
            let at = Rect::from_min_size(pos2(if right { pos.x - size.x } else { pos.x }, pos.y - size.y / 2.0), size);
            p.rect_filled(at, 0, t.input);
            p.galley(at.min + vec2(7.0, 3.0), galley, color);
            at
        };
        let (top, bottom) = (inner.top() + 14.0, inner.bottom() - 12.0);
        let size = chip(true, pos2(inner.right(), top), &u.size, 13.0, t.text);
        let mut job = text::LayoutJob::simple_singleline(u.name.clone(), FontId::proportional(15.0), t.text2);
        job.wrap = text::TextWrapping::truncate_at_width((size.left() - 15.0 - inner.left()).min(300.0));
        let name = p.layout_job(job);
        p.galley(pos2(inner.left(), top - name.size().y / 2.0), name, t.text2);
        chip(false, pos2(inner.left(), bottom), u.kind, 13.0, t.muted);
        p.text(pos2(inner.right(), bottom), Align2::RIGHT_CENTER, &u.modified, FontId::proportional(13.0), t.muted);
    } else {
        p.text(rect.center(), Align2::CENTER_CENTER, icon::UPLOAD_SIMPLE, FontId::proportional(18.0), t.text);
    }
    if zone.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        return pick(&["mcpack"]);
    }
    // Any file can be dropped, as in the current app: CheckPack reports what is not a pack.
    ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_ages_read_like_the_current_app() {
        assert_eq!([0, 1023, 1024, 1_572_864, 5 << 40].map(bytes), ["0 B", "1023 B", "1.0 KB", "1.5 MB", "5120.0 GB"]);
        let min = 60_000;
        let now = 10_000 * min;
        assert_eq!([0, now + min, now - 59_999, now - 59 * min, now - 60 * min, now - 1440 * min].map(|t| ago(now, t)), ["", "just now", "just now", "59m ago", "1h ago", "1d ago"]);
    }

    #[test]
    fn sessions_open_as_the_same_object() {
        let s = json!({ "id": "a", "packName": "My.Pack.mcpack", "folders": ["textures\\items"], "updatedAt": 1 });
        assert_eq!(session_name(&s), "My.Pack");
        assert_eq!(session_source(&s), json!({ "kind": "upload", "folders": ["textures\\items"], "packName": "My.Pack.mcpack", "sessionId": "a" }));
        assert_eq!(session_source(&json!({ "id": "b", "packName": "", "folders": null })), json!({ "kind": "upload", "folders": [], "packName": "Uploaded Pack", "sessionId": "b" }));
    }

    #[test]
    fn search_covers_name_folder_and_description() {
        let p = Pack { dir: "Folder".into(), name: "§aNice".into(), description: "by Me".into(), size: 0 };
        assert!(["", " nice ", "FOLD", "by me"].iter().all(|q| p.matches(q)));
        assert!(!p.matches("other"));
    }
}

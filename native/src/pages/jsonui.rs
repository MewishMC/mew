//! JSON UI preview: the native version of JsonUiStage.vue, shown inside the Pack Viewer.
//!
//! ```ignore
//! // In the viewer: `ui: Option<jsonui::Page>`, set to `Some(Page::new(pack))` to open it.
//! if self.ui.as_mut().is_some_and(|p| p.ui(ui, cx)) { self.ui = None; }
//! ```
//! `pack` is the Vue prop: the installed pack's folder name. Changing it loads the new pack. `ui` fills the space it
//! is given and returns true when the user goes back (the `close` event); drop the Page then, as it holds the pack.
//! `PackHasUiScreens` tells whether to offer the preview at all; the viewer asks that, as in Vue.
//!
//! The Vue version hands the work to jsonui_editor_bg.wasm, a Rust module built from tools/jsonui-editor of
//! github.com/cinnabar-mc/cinnabar. It imports nothing but error reporting: files and a view go in as bytes and JSON,
//! boxes, messages and RGBA pixels come out. It takes 78 MB and more once vanilla is loaded, so the jsonui_*.rs files
//! here do the same job with our own code, checked against that module's boxes and pictures. Like there, no game font
//! is loaded, so text shows as bars, and data the game would fill in stays empty.
use super::{jsonui_layout::place, jsonui_paint::*, jsonui_parse::*, jsonui_tree::*};
use crate::{backend::*, cx::*, look::*};
use base64::{Engine, prelude::BASE64_STANDARD};
use eframe::egui::{self, *};
use egui_phosphor::fill as icon;
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, channel},
    },
};

const SIZES: &[(&str, [usize; 2])] = &[("1920×1080", [1920, 1080]), ("1280×720", [1280, 720]), ("800×600", [800, 600]), ("400×240", [400, 240])];
const SCALES: &[&str] = &["Auto", "1", "2", "3", "4"];
const CONTEXTS: &[&str] = &["Desktop (Windows)", "Desktop (macOS)", "Pocket (touch)", "Console", "Empty"];
/// A real screen is preferred over a fragment for the first picture.
const WELL_KNOWN: &[&str] = &["start_screen", "pause_screen", "hud_screen", "inventory_screen", "world_templates_screen"];
const OK: Color32 = Color32::from_rgb(0x3f, 0xb9, 0x50);
const BAD: Color32 = Color32::from_rgb(0xf8, 0x51, 0x49);

/// Variables the game sets for a Windows desktop: first those that are true, then those that are false.
const FLAGS: [&str; 2] = [
    "can_quit desktop_screen file_picking_supported is_creative_enabled is_desktop is_dynamic_textures_platform_supported \
     is_improve_input_response_platform_supported is_multiplayer_enabled is_packs_enabled is_publish is_realms_enabled \
     is_seeds_enabled is_server_enabled is_store_enabled is_xboxlive_enabled microsoft_os mouse ms_platform \
     new_video_settings supports_add_friend supports_clipboard_set supports_xbl_achievements test_infrastructure_disabled \
     win10_edition world_archive_support",
    "apple_os beta_build build_platform_UWP built_with_ore_ui_docs_and_tests can_splitscreen console_edition creator_build \
     device_must_be_removed_for_xbl_signin disable_gamertag_controls edu_save_to_cloud_general_toggle_on \
     edu_save_to_cloud_on education_edition fire_tv game_pad gear_vr google_os hide_xbox_live_icon ignore_3rd_party_servers \
     ignore_add_servers image_picking_not_supported is_android is_chromebook is_console is_editor_mode_enabled \
     is_editor_playtest_roundtrip is_holographic is_ios is_living_room_mode is_low_memory_device is_mobile_vr \
     is_on_3p_server is_pregame is_preview_app is_ps4 is_ps5 is_reality_mode is_secondary_client is_settopbox is_win10_arm \
     is_windows_10_mobile multiplayer_requires_live_gold nx_os oculus_rift osx_edition pocket_edition pocket_screen \
     pre_release psvr requires_xbl_signin_to_play screen_transitions_enabled store_disabled supports_hand_controllers \
     supports_share thirdpartyconsole touch trial use_normalized_font_size vibration_supported xbox_one",
];

fn context(name: &str) -> Map<String, Value> {
    let mut vars = Map::new();
    if name == "Empty" {
        return vars;
    }
    for (flags, on) in FLAGS.iter().zip([true, false]) {
        vars.extend(flags.split_whitespace().map(|f| (f.to_owned(), on.into())));
    }
    for (side, size) in [("top_vertical", json!(["100%", 0])), ("bottom_vertical", json!(["100%", 0])), ("left_horizontal", json!([0, "100%"])), ("right_horizontal", json!([0, "100%"]))] {
        vars.insert(format!("{side}_safezone_size"), size);
    }
    let changed: &[&str] = match name {
        "Desktop (macOS)" => &["microsoft_os", "ms_platform", "win10_edition", "osx_edition", "apple_os"],
        "Pocket (touch)" => &["desktop_screen", "win10_edition", "pocket_screen", "pocket_edition", "touch"],
        "Console" => &["win10_edition", "console_edition"],
        _ => &[],
    };
    for flag in changed {
        vars.insert((*flag).into(), (!truthy(&vars[*flag])).into());
    }
    vars
}

/// Bedrock's own rule: the largest whole scale that leaves at least 376 by 250 units.
fn auto_scale(size: [usize; 2]) -> usize {
    (size[0] / 376).min(size[1] / 250).max(1)
}

struct Loaded {
    catalog: Arc<Catalog>,
    screens: Vec<Screen>,
    /// What the pack defines itself; the rest is vanilla.
    own: HashSet<String>,
}

struct View {
    reference: String,
    size: [usize; 2],
    scale: usize,
    context: &'static str,
}

/// A texture's answer: its reference, and the file's path and base64 content when it exists.
type Fetched = (String, Option<(String, String)>);

struct Drawn {
    textures: Arc<Textures>,
    missing: Vec<String>,
    picture: Option<ColorImage>,
    notes: Vec<String>,
    info: String,
    boxes: String,
    controls: usize,
}

pub struct Page {
    pub pack: String,
    loaded_pack: String,
    vanilla: bool,
    only_pack: bool,
    filter: String,
    screen: String,
    size: usize,
    scale: usize,
    context: usize,
    /// The helper's answers while loading.
    vanilla_files: Option<Reply>,
    pack_files: Option<Reply>,
    layers: Vec<Vec<(String, String)>>,
    files: usize,
    building: Option<Receiver<Loaded>>,
    data: Option<Loaded>,
    error: String,
    loading: bool,
    status: String,
    cache: Option<Reply>,
    clearing: Option<Reply>,
    cache_text: String,
    downloading: bool,
    asking: Vec<(String, Reply, bool)>,
    fetched: Vec<Fetched>,
    textures: Arc<Textures>,
    drawing: Option<Receiver<Drawn>>,
    shown: Option<(TextureHandle, [usize; 2])>,
    checker: Option<TextureHandle>,
    notes: Vec<String>,
    info: String,
    boxes: String,
    zoom: f32,
    pan: Vec2,
    adjusted: bool,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            pack: String::new(), loaded_pack: String::new(), vanilla: true, only_pack: true, filter: String::new(), screen: String::new(),
            size: 1, scale: 0, context: 0, vanilla_files: None, pack_files: None, layers: vec![], files: 0, building: None, data: None,
            error: String::new(), loading: false, status: String::new(), cache: None, clearing: None, cache_text: String::new(),
            downloading: false, asking: vec![], fetched: vec![], textures: Arc::default(), drawing: None, shown: None, checker: None,
            notes: vec![], info: "—".into(), boxes: "—".into(), zoom: 1.0, pan: Vec2::ZERO, adjusted: false,
        }
    }
}

fn arrived<T>(slot: &mut Option<Receiver<T>>) -> Option<Result<T, ()>> {
    let result = match slot.as_ref()?.try_recv() {
        Ok(v) => Ok(v),
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err(()),
    };
    *slot = None;
    Some(result)
}

/// Runs slow work off the window's thread and wakes the window when it is done.
fn run<T: Send + 'static>(ctx: &Context, work: impl FnOnce() -> T + Send + 'static) -> Option<Receiver<T>> {
    let ((tx, rx), ctx) = (channel(), ctx.clone());
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        if let Ok(v) = result {
            let _ = tx.send(v);
        } else {
            drop(tx);
        }
        ctx.request_repaint();
    });
    Some(rx)
}

fn files(v: Value) -> Vec<(String, String)> {
    let Value::Array(list) = v else { return vec![] };
    list.into_iter().filter_map(|mut f| {
        let text = |v: Value| if let Value::String(s) = v { Some(s) } else { None };
        Some((text(f["path"].take())?, text(f["content"].take())?))
    }).collect()
}

/// The names of the controls a pack's own files define.
fn own_controls(files: &[(String, String)]) -> HashSet<String> {
    let mut out = HashSet::new();
    for (_, text) in files.iter().filter(|f| f.0.starts_with("ui/") && f.0.ends_with(".json") && f.0 != "ui/_ui_defs.json") {
        let Some(members) = Parser::new(text).members() else { continue };
        let Some(space) = members.iter().find(|m| m.key == "namespace").and_then(|m| parse(&text[m.span.clone()])) else { continue };
        let Some(space) = space.as_str() else { continue };
        for m in &members {
            let key = m.key.split('@').next().unwrap_or_default().trim();
            if !key.is_empty() && key != "namespace" && key != "ui_defs" && !key.starts_with(['$', '#']) {
                out.insert(format!("{space}.{key}"));
            }
        }
    }
    out
}

fn default_screen(screens: &[&Screen]) -> String {
    let ends = |s: &&&Screen, name: &str| s.reference == name || s.reference.ends_with(&format!(".{name}"));
    let known = || WELL_KNOWN.iter().find_map(|name| screens.iter().find(|s| ends(s, name)));
    screens.iter().find(|s| s.screen)
        .or_else(known)
        .or_else(|| screens.iter().find(|s| s.reference.to_lowercase().ends_with("screen")))
        .or(screens.first())
        .map(|s| s.reference.clone())
        .unwrap_or_default()
}

fn decode(path: &str, content: &str) -> Option<image::RgbaImage> {
    let data = BASE64_STANDARD.decode(content).ok()?;
    let image = if path.to_lowercase().ends_with(".tga") {
        image::load_from_memory_with_format(&data, image::ImageFormat::Tga)
    } else {
        image::load_from_memory(&data)
    };
    image.ok().map(|i| i.into_rgba8())
}

/// Lays a screen out and, once every texture it names was looked up, draws it.
fn draw(catalog: &Catalog, view: &View, mut textures: Arc<Textures>, fetched: Vec<Fetched>) -> Drawn {
    if !fetched.is_empty() {
        let map = Arc::make_mut(&mut textures);
        for (key, file) in fetched {
            map.insert(key, file.and_then(|(path, content)| decode(&path, &content)));
        }
    }
    let (root, mut notes) = catalog.build(&view.reference, &context(view.context));
    let room = view.size.map(|s| s as f64 / view.scale as f64);
    let placed = root.as_ref().map_or(vec![], |r| place(r, room));
    let wanted = wanted(&placed);
    let missing: Vec<String> = wanted.iter().filter(|k| !textures.contains_key(*k)).cloned().collect();
    let mut frame = Drawn { textures, missing, picture: None, notes: vec![], info: String::new(), boxes: String::new(), controls: placed.len() };
    if !frame.missing.is_empty() {
        return frame;
    }
    // Only this screen's textures stay in memory.
    if frame.textures.len() > wanted.len() {
        Arc::make_mut(&mut frame.textures).retain(|k, _| wanted.contains(k));
    }
    notes.extend(wanted.iter().filter(|k| frame.textures[*k].is_none()).map(|k| format!("texture `{k}` is in no loaded layer (or failed to decode)")));
    frame.notes = notes.into_iter().map(|n| format!("warning: {n}")).collect();
    let shown = visible(&placed).into_iter().filter(|v| *v).count();
    frame.info = format!(
        "Size: {}×{}\nGUI scale: {}\nControls: {} ({shown} visible)\nAnimated: {}",
        view.size[0], view.size[1], view.scale, placed.len(), placed.iter().any(|p| p.node.animated()),
    );
    frame.boxes = placed.iter().take(40).map(|p| {
        let kind = if p.node.kind.is_empty() { "?" } else { &p.node.kind };
        format!("{} [{kind}] {}", p.node.name, p.rect.map(|v| format!("{v:.1}")).join("×"))
    }).collect::<Vec<_>>().join("\n");
    if placed.len() > 40 {
        frame.boxes += &format!("\n… and {} more", placed.len() - 40);
    }
    let pixels = paint(&placed, view.scale as f64, view.size, &frame.textures);
    frame.picture = Some(ColorImage::from_rgba_premultiplied(view.size, &pixels));
    frame
}

impl Page {
    pub fn new(pack: String) -> Self {
        Self { pack, ..Self::default() }
    }

    fn load(&mut self, cx: &mut Cx) {
        *self = Self {
            pack: self.pack.clone(), loaded_pack: self.pack.clone(), vanilla: self.vanilla, only_pack: self.only_pack,
            filter: std::mem::take(&mut self.filter), size: self.size, scale: self.scale, context: self.context,
            checker: self.checker.take(), cache_text: std::mem::take(&mut self.cache_text), loading: true,
            status: "Loading pack UI…".into(), ..Self::default()
        };
        self.cache = cx.call("GetVanillaCacheStatus", json!([]));
        if self.vanilla {
            self.downloading = true;
            self.vanilla_files = cx.call("GetVanillaUiFiles", json!([]));
        } else {
            self.pack_files = cx.call("GetPackAllUiResources", json!([self.pack]));
        }
    }

    fn poll(&mut self, cx: &mut Cx) {
        for (name, data) in &cx.events {
            if name == "jsonuiVanillaProgress" && data["total"].as_u64().unwrap_or(0) > 0 && self.vanilla_files.is_some() {
                self.downloading = true;
                self.cache_text = format!("Downloading vanilla UI {}/{}…", data["done"], data["total"]);
            }
        }
        if let Some(outcome) = ready(&mut self.vanilla_files) {
            self.downloading = false;
            match outcome {
                Ok(v) => self.layers.push(files(v)),
                Err(_) => self.cache_text = "Vanilla unavailable (offline?)".into(),
            }
            self.pack_files = cx.call("GetPackAllUiResources", json!([self.pack]));
        }
        match ready(&mut self.pack_files) {
            Some(Ok(v)) => {
                let all = files(v);
                self.files = all.len();
                let text = |path: &str| path.to_lowercase().ends_with(".json") || path.to_lowercase().contains("texts/");
                let own: Vec<_> = all.into_iter().filter(|f| text(&f.0)).collect();
                let mut layers = std::mem::take(&mut self.layers);
                self.building = run(&cx.ctx, move || {
                    let names = own_controls(&own);
                    layers.push(own);
                    let catalog = Catalog::new(layers);
                    Loaded { screens: catalog.screens(), catalog: Arc::new(catalog), own: names }
                });
                if self.vanilla && self.cache_text != "Vanilla unavailable (offline?)" {
                    self.cache = cx.call("GetVanillaCacheStatus", json!([]));
                }
            }
            Some(Err(e)) => self.fail(&e),
            None => {}
        }
        match arrived(&mut self.building) {
            Some(Ok(data)) => {
                self.loading = false;
                self.status = format!("{} screens · {} pack files", data.screens.len(), self.files);
                let own: Vec<&Screen> = data.screens.iter().filter(|s| self.only_pack && data.own.contains(&s.reference)).collect();
                self.screen = if own.is_empty() { default_screen(&data.screens.iter().collect::<Vec<_>>()) } else { default_screen(&own) };
                self.data = Some(data);
                self.render(cx);
            }
            Some(Err(())) => self.fail("the UI files could not be read"),
            None => {}
        }
        match ready(&mut self.cache) {
            Some(Ok(v)) if v["ready"] == true => {
                let size = v["sizeKb"].as_f64().unwrap_or(0.0) / 1024.0;
                self.cache_text = format!("Vanilla cached ({} files, {size:.1} MB)", v["cached"]);
            }
            Some(Ok(_)) if !self.downloading => self.cache_text = "Vanilla not cached yet".into(),
            Some(Err(_)) => self.cache_text = "Vanilla status unavailable".into(),
            _ => {}
        }
        match ready(&mut self.clearing) {
            Some(Ok(_)) => self.cache = cx.call("GetVanillaCacheStatus", json!([])),
            Some(Err(e)) => cx.error(format!("The vanilla files could not be deleted: {e}")),
            None => {}
        }
        self.poll_textures(cx);
        match arrived(&mut self.drawing) {
            Some(Ok(frame)) => self.show(cx, frame),
            Some(Err(())) => self.status = "Paint failed".into(),
            None => {}
        }
    }

    /// A texture comes from the pack when it has one, else from vanilla.
    fn poll_textures(&mut self, cx: &mut Cx) {
        if self.asking.is_empty() {
            return;
        }
        for (key, reply, from_vanilla) in std::mem::take(&mut self.asking) {
            match reply.take() {
                None => self.asking.push((key, reply, from_vanilla)),
                Some(Ok(mut v)) if v["content"].as_str().is_some_and(|c| !c.is_empty()) => {
                    let text = |v: Value| v.as_str().unwrap_or_default().to_owned();
                    self.fetched.push((key, Some((text(v["path"].take()), text(v["content"].take())))));
                }
                Some(_) if !from_vanilla && self.vanilla => {
                    let reply = cx.helper.call("GetVanillaFile", json!([key]));
                    self.asking.push((key, reply, true));
                }
                Some(_) => self.fetched.push((key, None)),
            }
        }
        if self.asking.is_empty() {
            self.start(cx);
        }
    }

    fn fail(&mut self, e: &str) {
        self.loading = false;
        self.error = format!("Load failed: {e}");
    }

    fn render(&mut self, cx: &mut Cx) {
        if self.data.is_none() || self.screen.is_empty() {
            return;
        }
        self.asking.clear();
        self.status = "Rendering…".into();
        self.start(cx);
    }

    fn start(&mut self, cx: &mut Cx) {
        let Some(data) = &self.data else { return };
        let size = SIZES[self.size].1;
        let scale = if self.scale == 0 { auto_scale(size) } else { self.scale };
        let view = View { reference: self.screen.clone(), size, scale, context: CONTEXTS[self.context] };
        let (catalog, textures, fetched) = (data.catalog.clone(), std::mem::take(&mut self.textures), std::mem::take(&mut self.fetched));
        self.drawing = run(&cx.ctx, move || draw(&catalog, &view, textures, fetched));
    }

    fn show(&mut self, cx: &mut Cx, frame: Drawn) {
        self.textures = frame.textures;
        if let Some(picture) = frame.picture {
            let size = picture.resolution();
            if self.shown.as_ref().is_none_or(|s| s.1 != size) {
                self.adjusted = false;
            }
            self.status = format!("Rendered {}×{} · {} controls", size[0], size[1], frame.controls);
            // Set in place, so the old picture and the new one never sit in video memory together.
            match &mut self.shown {
                Some((texture, old)) => {
                    texture.set(picture, TextureOptions::NEAREST);
                    *old = size;
                }
                None => self.shown = Some((cx.ctx.load_texture("json-ui", picture, TextureOptions::NEAREST), size)),
            }
            (self.notes, self.info, self.boxes) = (frame.notes, frame.info, frame.boxes);
        } else {
            self.asking = frame.missing.into_iter().map(|key| {
                let reply = cx.helper.call("GetPackFile", json!([self.pack, key]));
                (key, reply, false)
            }).collect();
        }
    }

    /// The picker's choices under the current filter.
    fn choices(&self) -> Vec<&Screen> {
        let Some(data) = &self.data else { return vec![] };
        let query = self.filter.trim().to_lowercase();
        let own = self.only_pack && !data.own.is_empty();
        data.screens.iter().filter(|s| (!own || data.own.contains(&s.reference)) && s.reference.to_lowercase().contains(&query)).collect()
    }

    /// Returns true when the user goes back to the viewer.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        if self.loaded_pack != self.pack {
            self.load(cx);
        }
        self.poll(cx);
        let t = cx.look;
        let all = ui.available_rect_before_wrap();
        ui.painter().rect_filled(all, 0, t.body);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let band = |ui: &mut Ui, fill: Color32, body: &mut dyn FnMut(&mut Ui)| {
            let r = Frame::new().fill(fill).inner_margin(Margin::symmetric(11, 7)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
                body(ui);
            });
            ui.painter().hline(r.response.rect.x_range(), r.response.rect.bottom(), Stroke::new(1.0, t.line));
        };
        let (mut close, mut again) = (false, false);
        band(ui, t.surface, &mut |ui| close |= self.head(ui, cx));
        if !self.error.is_empty() {
            band(ui, t.body, &mut |ui| _ = label(ui, &self.error, 12.0, BAD));
            return close;
        }
        band(ui, t.body, &mut |ui| again |= self.controls(ui, &t));
        if again {
            self.render(cx);
        }
        let body = ui.available_rect_before_wrap();
        let dock = 180f32.min(body.height() * 0.45).max(90.0);
        self.canvas(ui, &t, body.with_max_y((body.bottom() - dock).max(body.top() + 1.0)));
        self.dock(ui, &t, body.with_min_y(body.bottom() - dock));
        ui.advance_cursor_after_rect(body);
        close
    }

    fn head(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let t = cx.look;
        let (mut close, mut reload) = (false, false);
        let mono = |text: &str, size: f32, color| RichText::new(text).font(FontId::monospace(size)).color(color);
        ui.horizontal(|ui| {
            close = small(ui, &t, icon::ARROW_LEFT, "Back to pack viewer", 11.5).clicked();
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(RichText::new(icon::TEXT_ALIGN_LEFT).size(13.0).color(t.accent));
                    ui.label(RichText::new("UI Renderer").font(bold(12.0)).color(t.text));
                });
                ui.set_max_width(270f32.min(ui.available_width() * 0.25));
                ui.add(Label::new(mono(&self.pack, 9.75, t.muted)).truncate());
            });
            let check = |ui: &mut Ui, on: &mut bool, glyph: &str, text: &str, tip: &str| {
                let mut job = text::LayoutJob::default();
                let part = |color, size| TextFormat { font_id: FontId::proportional(size), color, valign: Align::Center, ..Default::default() };
                job.append(glyph, 0.0, part(t.accent, 12.0));
                job.append(text, 5.0, part(t.text2, 10.5));
                let r = ui.checkbox(on, job).on_hover_text(tip);
                r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, text));
                r.changed()
            };
            check(ui, &mut self.only_pack, icon::FUNNEL, "Pack only", "Show only screens this pack defines");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let status = if self.status.is_empty() { "Ready" } else { &self.status };
                let room = ui.available_width();
                ui.scope(|ui| {
                    ui.set_max_width(300f32.min(room * 0.4));
                    ui.add(Label::new(RichText::new(status).size(10.2).color(t.muted)).truncate());
                });
                if small(ui, &t, icon::TRASH, "Delete cached vanilla files", 9.75).clicked() {
                    self.clearing = cx.call("ClearVanillaCache", json!([]));
                }
                let text = if self.cache_text.is_empty() { "Vanilla status…" } else { &self.cache_text };
                let room = (ui.available_width() - 110.0).clamp(0.0, 240.0);
                ui.scope(|ui| {
                    ui.set_max_width(room);
                    ui.add(Label::new(mono(text, 9.75, t.muted)).truncate());
                });
                if self.downloading {
                    ui.add(Spinner::new().size(10.0).color(t.muted));
                }
                reload = check(ui, &mut self.vanilla, icon::STACK, "Vanilla base", "Render on top of vanilla Bedrock UI definitions");
            });
        });
        if reload {
            self.load(cx);
        }
        close
    }

    /// The picker row. Returns true when the picture has to be drawn again.
    fn controls(&mut self, ui: &mut Ui, t: &Look) -> bool {
        let caption = |ui: &mut Ui, text: &str| _ = ui.label(RichText::new(text.to_uppercase()).size(9.0).extra_letter_spacing(0.45).color(t.muted));
        let total = self.data.as_ref().map_or(0, |d| d.screens.len());
        let list: Vec<(String, bool)> = self.choices().into_iter().map(|s| (s.reference.clone(), s.screen)).collect();
        let mut again = false;
        const REST: f32 = 520.0;
        let room = ui.available_width();
        let one_row = room >= REST + 200.0;
        let screen_width = if one_row { room - REST } else { room };
        ui.spacing_mut().interact_size.y = 21.0;
        ui.spacing_mut().button_padding = vec2(6.0, 3.0);
        ui.style_mut().override_font_id = Some(FontId::proportional(11.0));
        let text_of = |s: &(String, bool)| format!("{}{}", s.0, if s.1 { " [screen]" } else { "" });
        let screen_field = |page: &mut Self, ui: &mut Ui| {
            let mut picked = false;
            ui.vertical(|ui| {
                ui.set_width(screen_width);
                caption(ui, "Screen");
                let hint = RichText::new("filter screens…").color(t.muted);
                let edit = ui.add(TextEdit::singleline(&mut page.filter).font(FontId::monospace(10.5)).hint_text(hint).desired_width(f32::INFINITY).margin(vec2(6.0, 3.0)).vertical_align(Align::Center));
                edit.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Filter screens"));
                let now = list.iter().find(|s| s.0 == page.screen).map(text_of).unwrap_or_default();
                ui.add_enabled_ui(!page.loading, |ui| {
                    let combo = ComboBox::from_id_salt("json-ui-screen").selected_text(now).width(screen_width).truncate().show_ui(ui, |ui| {
                        ScrollArea::vertical().max_height(300.0).show_rows(ui, 21.0, list.len(), |ui, rows| {
                            for s in &list[rows] {
                                if ui.selectable_label(s.0 == page.screen, text_of(s)).clicked() {
                                    page.screen = s.0.clone();
                                    picked = true;
                                    ui.close();
                                }
                            }
                        });
                    });
                    combo.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Screen"));
                });
                if list.is_empty() {
                    let text = if total > 0 { "no screens match this filter" } else { "no screens loaded" };
                    ui.label(RichText::new(text).size(9.75).italics().color(t.muted));
                }
            });
            picked
        };
        if !one_row {
            again |= screen_field(self, ui);
            ui.add_space(5.0);
        }
        // The fields stand on one baseline, as tall as the screen picker when that is beside them.
        let height = if one_row { 62.0 + if list.is_empty() { 14.0 } else { 0.0 } } else { 36.0 };
        ui.allocate_ui_with_layout(vec2(room, height), Layout::left_to_right(Align::Max), |ui| {
            if one_row {
                again |= screen_field(self, ui);
            }
            for (name, options, value, width) in [
                ("Size", SIZES.iter().map(|s| s.0).collect::<Vec<_>>(), &mut self.size, 90.0),
                ("Scale", SCALES.to_vec(), &mut self.scale, 90.0),
                ("Context", CONTEXTS.to_vec(), &mut self.context, 130.0),
            ] {
                ui.allocate_ui_with_layout(vec2(width, 36.0), Layout::top_down(Align::Min), |ui| {
                    caption(ui, name);
                    let combo = ComboBox::from_id_salt(name).selected_text(options[*value]).width(width).show_ui(ui, |ui| {
                        for (i, text) in options.iter().enumerate() {
                            again |= ui.selectable_value(value, i, *text).changed();
                        }
                    });
                    combo.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
                });
            }
            ui.add_enabled_ui(!self.screen.is_empty() && !self.loading, |ui| {
                let text = RichText::new(format!("{} Render", icon::PLAY)).color(t.accent_light);
                again |= ui.add(Button::new(text).fill(t.accent_soft).stroke(Stroke::new(1.0, t.accent_dark)).corner_radius(6)).clicked();
            });
            let count = if list.len() == total { format!("{total} screens") } else { format!("{} / {total} screens", list.len()) };
            ui.with_layout(Layout::right_to_left(Align::Max), |ui| {
                ui.add(Label::new(RichText::new(count).font(FontId::monospace(9.75)).color(t.muted)).truncate());
            });
        });
        again
    }

    fn zoom_at(&mut self, factor: f32, from_centre: Vec2) {
        let next = (self.zoom * factor).clamp(0.05, 16.0);
        self.pan += (from_centre - self.pan) * (1.0 - next / self.zoom);
        self.zoom = next;
        self.adjusted = true;
    }

    fn canvas(&mut self, ui: &mut Ui, t: &Look, area: Rect) {
        let checker = self.checker.get_or_insert_with(|| {
            let image = ColorImage::new([2, 2], vec![Color32::WHITE, Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::WHITE]);
            ui.ctx().load_texture("json-ui-checker", image, TextureOptions::NEAREST_REPEAT)
        });
        let p = ui.painter().with_clip_rect(area);
        p.image(checker.id(), area, Rect::from_min_size(Pos2::ZERO, area.size() / 16.0), t.hover);
        let r = ui.interact(area, ui.scope_id().with("json-ui-canvas"), Sense::click_and_drag());
        r.widget_info(|| WidgetInfo::labeled(Role::Image, true, "UI preview"));
        let bar = Rect::from_min_size(area.left_bottom() + vec2(11.0, -37.0), vec2(168.0, 26.0));
        let Some((texture, size)) = self.shown.as_ref().filter(|_| !self.loading).map(|s| (s.0.id(), vec2(s.1[0] as f32, s.1[1] as f32))) else {
            let text = match (self.loading, self.status.as_str()) {
                (true, "") => "Loading…",
                (true, status) => status,
                _ if self.drawing.is_some() || !self.asking.is_empty() => "Rendering…",
                _ => "Pick a screen and press Render",
            };
            let at = p.text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.75), t.muted);
            if self.loading {
                Spinner::new().size(13.0).color(t.muted).paint_at(ui, Rect::from_center_size(at.left_center() - vec2(14.0, 0.0), Vec2::splat(13.0)));
            }
            return;
        };
        if r.double_clicked() {
            self.adjusted = false;
        } else if r.dragged_by(PointerButton::Primary) {
            self.pan += r.drag_delta();
            self.adjusted |= r.drag_delta() != Vec2::ZERO;
        }
        if let Some(at) = r.hover_pos().filter(|at| !bar.contains(*at)) {
            let turns: Vec<f32> = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::MouseWheel { delta, .. } = e { Some(delta.y) } else { None }).collect());
            for turn in turns.into_iter().filter(|t| *t != 0.0) {
                self.zoom_at(if turn > 0.0 { 1.15 } else { 1.0 / 1.15 }, at - area.center());
            }
        }
        if !self.adjusted {
            let fit = (area.size() - Vec2::splat(28.0)) / size;
            (self.zoom, self.pan) = (fit.min_elem().clamp(0.05, 16.0), Vec2::ZERO);
        }
        let picture = Rect::from_center_size(area.center() + self.pan, size * self.zoom);
        p.add(Shadow { offset: [0, 4], blur: 24, spread: 0, color: Color32::from_black_alpha(128) }.as_shape(picture, 0));
        // The shadow lies under a see-through picture on the web too, but only outside its edges.
        let under = picture.intersect(area);
        p.rect_filled(under, 0, t.body);
        p.image(checker_id(&self.checker), under, Rect::from_min_size(((under.min - area.min) / 16.0).to_pos2(), under.size() / 16.0), t.hover);
        p.image(texture, picture, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        p.rect_stroke(picture, 0, Stroke::new(1.0, t.strong), StrokeKind::Outside);
        r.on_hover_cursor(if ui.input(|i| i.pointer.primary_down()) { CursorIcon::Grabbing } else { CursorIcon::Grab });

        p.rect(bar, 6, t.surface, Stroke::new(1.0, t.strong), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(bar.shrink2(vec2(5.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let press = |ui: &mut Ui, glyph: &str, name: &str| {
                let r = ui.add_sized(vec2(23.0, 20.0), Button::new(RichText::new(glyph).size(12.0).color(t.text2)).frame_when_inactive(false)).on_hover_text(name);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
                r.clicked()
            };
            if press(ui, icon::MINUS, "Zoom out") {
                self.zoom_at(1.0 / 1.25, Vec2::ZERO);
            }
            let text = RichText::new(format!("{}%", (self.zoom * 100.0).round())).font(FontId::monospace(9.75)).color(t.muted);
            ui.add_sized(vec2(48.0, 20.0), Label::new(text));
            if press(ui, icon::PLUS, "Zoom in") {
                self.zoom_at(1.25, Vec2::ZERO);
            }
            if press(ui, icon::ARROWS_IN, "Fit to view") {
                self.adjusted = false;
            }
            if press(ui, icon::CROSSHAIR, "Actual size") {
                (self.zoom, self.pan, self.adjusted) = (1.0, Vec2::ZERO, true);
            }
        });
    }

    fn dock(&self, ui: &mut Ui, t: &Look, area: Rect) {
        ui.painter().rect_filled(area, 0, t.line);
        let notes = match (self.shown.is_some(), self.notes.is_empty()) {
            (false, _) => String::new(),
            (_, true) => "(none)".into(),
            _ => self.notes.join("\n"),
        };
        let width = area.width() - 2.0;
        let mut left = area.left();
        for (title, text, color, share) in [
            ("Diagnostics", notes.as_str(), if self.notes.is_empty() { OK } else { BAD }, 1.4),
            ("Frame", &self.info, OK, 0.8),
            ("Controls", &self.boxes, OK, 1.0),
        ] {
            let pane = Rect::from_min_size(pos2(left, area.top() + 1.0), vec2(width * share / 3.2, area.height() - 1.0));
            left = pane.right() + 1.0;
            let p = ui.painter().with_clip_rect(pane);
            p.rect_filled(pane, 0, t.surface);
            let head = pane.with_max_y(pane.top() + 20.0);
            p.rect_filled(head, 0, t.hover);
            p.hline(head.x_range(), head.bottom(), Stroke::new(1.0, t.line));
            spaced(ui, head.left_center() + vec2(12.0, 0.0), &title.to_uppercase(), FontId::proportional(9.0), t.muted, 0.5);
            let inner = Rect::from_min_max(head.left_bottom() + vec2(12.0, 5.0), pane.max - vec2(2.0, 4.0));
            ui.scope_builder(UiBuilder::new().max_rect(inner).id_salt(title), |ui| {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.add(Label::new(RichText::new(text).font(FontId::monospace(10.0)).line_height(Some(15.0)).color(color)).wrap());
                });
            });
        }
    }
}

fn checker_id(checker: &Option<TextureHandle>) -> TextureId {
    checker.as_ref().map_or(TextureId::default(), TextureHandle::id)
}

/// The header's small outlined icon buttons.
fn small(ui: &mut Ui, t: &Look, glyph: &str, name: &str, size: f32) -> Response {
    let r = ui.add(Button::new(RichText::new(glyph).size(size).color(t.text2)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, t.strong)).corner_radius(6)).on_hover_text(name);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_like_the_game() {
        assert_eq!(SIZES.iter().map(|s| auto_scale(s.1)).collect::<Vec<_>>(), [4, 2, 2, 1]);
    }

    #[test]
    fn contexts_change_only_their_flags() {
        let (windows, touch) = (context("Desktop (Windows)"), context("Pocket (touch)"));
        assert_eq!((windows.len(), touch.len(), context("Empty").len()), (88, 88, 0));
        assert_eq!((&touch["touch"], &touch["desktop_screen"], &windows["touch"]), (&json!(true), &json!(false), &json!(false)));
    }

    #[test]
    fn picks_what_the_pack_defines() {
        let file = |p: &str, t: &str| (p.to_owned(), t.to_owned());
        let own = own_controls(&[
            file("ui/a.json", r##"{ // note
                "namespace": "a", "one@b.two": {}, "$v": 1, "#x": 2, "main": {} }"##),
            file("ui/_ui_defs.json", r#"{ "ui_defs": [] }"#),
        ]);
        assert_eq!(own, ["a.one", "a.main"].map(str::to_owned).into());
        let s = |r: &str, screen| Screen { reference: r.into(), screen };
        assert_eq!(default_screen(&[&s("a.x", false), &s("a.hud_screen", false), &s("b.start_screen", false)]), "b.start_screen");
        assert_eq!(default_screen(&[&s("a.hud_screen", false), &s("b.any", true)]), "b.any");
    }
}

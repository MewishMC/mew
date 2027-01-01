//! Manifest: the native version of ManifestTool.vue.
use crate::{icon, backend::*, cx::*, look::*};
use eframe::egui::*;
use serde_json::{Map, Value, json};
use std::{collections::VecDeque, path::PathBuf};

const MODULE_TYPES: &[&str] = &["resources", "data", "client_data", "interface", "world_template", "skin_pack", "entity"];
const WARN: Color32 = Color32::from_rgb(0xff, 0xb4, 0x54);
const CONFIRM: &str = "manifest-save";
const TEXTURE: usize = 128;

#[derive(Clone, Copy, Default, PartialEq)]
enum Source {
    #[default]
    Installed,
    Cache,
    Upload,
}

/// What a manifest is read from and saved to.
#[derive(Clone, PartialEq)]
struct Item {
    source: Source,
    /// The pack's folder, or the uploaded file's name.
    name: String,
    /// The cache folder a pack is in, or the uploaded file's path.
    base: String,
    /// Tells two uploads of the same file apart.
    uid: usize,
    label: String,
    display: String,
}

impl Item {
    fn installed(dir: &str, label: &str, display: &str) -> Self {
        Self { source: Source::Installed, name: dir.into(), base: String::new(), uid: 0, label: label.into(), display: display.into() }
    }

    fn same(&self, other: &Self) -> bool {
        (self.source, &self.name, &self.base, self.uid) == (other.source, &other.name, &other.base, other.uid)
    }

    fn dir(&self) -> String {
        format!("{}/{}", self.base, self.name)
    }
}

/// One row of the list on the left.
struct Pack {
    item: Item,
    desc: String,
    badge: String,
    warn: bool,
    uri: String,
    icon: Option<TextureHandle>,
}

impl Pack {
    fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        [&self.item.display, &self.item.name, &self.desc].iter().any(|s| s.to_lowercase().contains(&q))
    }
}

struct Cache {
    name: String,
    path: String,
    asked: Option<Reply>,
    packs: Vec<Pack>,
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

fn version_text(v: &Value) -> String {
    let part = |v: &Value| match v {
        Value::Number(n) if n.is_f64() => format!("{}", (n.as_f64().unwrap_or(0.0) + 0.5).floor()),
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    match v {
        Value::Array(a) => a.iter().map(part).collect::<Vec<_>>().join("."),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

/// Reads each part's leading number and counts anything else as 0, like the current app's parseInt.
fn parse_version(text: &str) -> Value {
    let number = |part: &str| {
        let part = part.trim_start();
        let digits = part.strip_prefix(['-', '+']).unwrap_or(part);
        let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
        let n = digits[..end].parse::<i64>().unwrap_or(0);
        if part.starts_with('-') { -n } else { n }
    };
    text.trim().split('.').map(number).collect::<Vec<_>>().into()
}

/// The version to save: an untouched one exactly as it was, and an edited one in the style of the old, text or list.
fn version_value(old: &Value, text: &str) -> Value {
    if text.trim().is_empty() {
        parse_version(text)
    } else if text == version_text(old) {
        old.clone()
    } else if old.is_string() {
        text.trim().into()
    } else {
        parse_version(text)
    }
}

/// A manifest typed as JSON, when it is valid and an object.
fn parse_object(raw: &str) -> Option<Value> {
    serde_json::from_str(raw).ok().filter(Value::is_object)
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn or(text: String, default: &str) -> String {
    if text.is_empty() { default.into() } else { text }
}

#[derive(Clone)]
struct Module {
    kind: String,
    desc: String,
    uuid: String,
    version: String,
    /// The module as it was read, with the fields the form does not show.
    old: Map<String, Value>,
}

impl Default for Module {
    fn default() -> Self {
        Self { kind: "resources".into(), desc: String::new(), uuid: String::new(), version: "1.0.0".into(), old: Map::new() }
    }
}

#[derive(Default)]
struct Form {
    name: String,
    desc: String,
    uuid: String,
    version: String,
    engine: String,
    modules: Vec<Module>,
}

impl Form {
    fn read(m: &Value) -> Self {
        let h = &m["header"];
        let mut modules: Vec<Module> = m["modules"].as_array().into_iter().flatten().map(|m| Module {
            kind: or(text(m, "type"), "resources"),
            desc: text(m, "description"),
            uuid: text(m, "uuid"),
            version: or(version_text(&m["version"]), "1.0.0"),
            old: m.as_object().cloned().unwrap_or_default(),
        }).collect();
        if modules.is_empty() {
            modules.push(Module::default());
        }
        Self {
            name: text(h, "name"),
            desc: text(h, "description"),
            uuid: text(h, "uuid"),
            version: or(version_text(&h["version"]), "1.0.0"),
            engine: or(version_text(&h["min_engine_version"]), "1.12.1"),
            modules,
        }
    }

    /// Puts the form's values into the manifest they came from, so fields the form does not show survive.
    fn write(&self, manifest: &Value) -> Value {
        let mut m = manifest.as_object().cloned().unwrap_or_default();
        if m.get("format_version").is_none_or(Value::is_null) {
            m.insert("format_version".into(), 1.into());
        }
        if !m.get("header").is_some_and(Value::is_object) {
            m.insert("header".into(), json!({}));
        }
        let h = &mut m["header"];
        h["name"] = self.name.trim().into();
        h["description"] = self.desc.clone().into();
        h["uuid"] = self.uuid.trim().into();
        h["version"] = version_value(&h["version"], &self.version);
        h["min_engine_version"] = version_value(&h["min_engine_version"], &self.engine);
        let modules = self.modules.iter().map(|row| {
            let mut m = row.old.clone();
            m.insert("type".into(), or(row.kind.clone(), "resources").into());
            if row.desc.is_empty() {
                m.shift_remove("description");
            } else {
                m.insert("description".into(), row.desc.clone().into());
            }
            m.insert("uuid".into(), row.uuid.trim().into());
            let version = version_value(row.old.get("version").unwrap_or(&Value::Null), &row.version);
            m.insert("version".into(), version);
            Value::from(m)
        });
        let modules: Vec<Value> = modules.filter(|m| m["uuid"] != "").collect();
        m.insert("modules".into(), modules.into());
        m.into()
    }
}

/// Where freshly made UUIDs go.
enum Regen {
    Header,
    Module(usize),
    NewModule,
    All,
    Raw(Value),
}

/// The header and modules of a manifest that take a new UUID.
fn uuid_owners(m: &mut Value) -> Vec<&mut Value> {
    let mut owners = vec![];
    for (key, v) in m.as_object_mut().into_iter().flatten() {
        match v {
            Value::Object(_) if key == "header" => owners.push(v),
            Value::Array(list) if key == "modules" => owners.extend(list.iter_mut().filter(|m| m.is_object())),
            _ => {}
        }
    }
    owners
}

struct Opening {
    item: Item,
    reply: Reply,
    /// Set once the pack turned out to have no manifest and a template was asked for instead.
    template: Option<&'static str>,
}

struct Saving {
    reply: Reply,
    edited: Value,
    created: bool,
}

#[derive(Default)]
pub struct Page {
    tab: Source,
    query: String,
    packs: Vec<Pack>,
    asked: Option<Reply>,
    caches: Vec<Cache>,
    asked_caches: Option<Reply>,
    uploads: Vec<Pack>,
    uploaded: usize,
    file: Option<(PathBuf, String)>,
    checking: Option<(PathBuf, Reply)>,

    selected: Option<Item>,
    source_text: String,
    manifest: Option<Value>,
    is_new: bool,
    advanced: bool,
    raw: String,
    form: Form,
    opening: Option<Opening>,
    regen: Option<(Regen, VecDeque<Reply>, Vec<String>)>,
    /// The manifest waiting for its confirmation.
    pending: Option<Value>,
    saving: Option<Saving>,
    actions_width: f32,
}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if cx.entered {
            self.asked = cx.call("GetInstalledManifestPacks", json!([]));
            self.asked_caches = cx.call("GetPackCache", json!([]));
        }
        self.poll(cx);
        if cx.confirmed.as_deref() == Some(CONFIRM) {
            self.confirmed(cx);
        }

        let area = whole(ui);
        let shell = Rect::from_center_size(area.center(), vec2(area.width().min(1180.0), area.height()));
        ui.scope_builder(UiBuilder::new().max_rect(shell), |ui| {
            panel(ui, &t, shell.width(), Margin::ZERO, |ui| {
                ui.set_min_height(shell.height());
                self.toolbar(ui, cx, shell);
            });
        });
        let body = Rect::from_min_max(shell.min + vec2(24.5, 60.5), shell.max - vec2(24.5, 24.5));
        let (list, editor) = body.split_left_right_at_x(body.left() + 280.0);
        for (rect, is_list) in [(list, true), (editor.with_min_x(editor.left() + 15.0), false)] {
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                panel(ui, &t, rect.width(), Margin::same(2), |ui| {
                    ui.set_height(rect.height() - 4.0);
                    if is_list { self.list(ui, cx) } else { self.editor(ui, cx) }
                });
            });
        }

        if cx.go.is_some_and(|page| page != cx.page) {
            // The lists hold every pack's icon, and are read again on the way back.
            (self.packs, self.caches) = (vec![], vec![]);
        }
    }

    fn poll(&mut self, cx: &mut Cx) {
        if let Some(outcome) = ready(&mut self.asked) {
            self.packs = outcome.ok().as_ref().and_then(Value::as_array).into_iter().flatten().map(|v| {
                let (dir, has) = (text(v, "dirName"), v["hasManifest"] == true);
                let version = text(v, "packVersion");
                let mut badge = if has { or(text(v, "moduleType"), "manifest") } else { "no manifest".into() };
                if has && !version.is_empty() {
                    badge += &format!(" · {version}");
                }
                Pack { item: Item::installed(&dir, &dir, &text(v, "name")), desc: text(v, "description"), badge, warn: !has, uri: text(v, "iconURI"), icon: None }
            }).collect();
        }
        if let Some(outcome) = ready(&mut self.asked_caches) {
            self.caches = outcome.ok().as_ref().and_then(Value::as_array).into_iter().flatten().map(|v| {
                let path = text(v, "path");
                Cache { name: text(v, "name"), asked: cx.call("GetPackCacheList", json!([path])), path, packs: vec![] }
            }).collect();
        }
        for c in &mut self.caches {
            if let Some(Ok(Value::Array(list))) = ready(&mut c.asked) {
                c.packs = list.iter().map(|v| {
                    let name = text(v, "name");
                    let item = Item { source: Source::Cache, name: text(v, "dirName"), base: c.path.clone(), uid: 0, label: format!("{} / {name}", c.name), display: name };
                    Pack { item, desc: text(v, "description"), badge: "cache".into(), warn: false, uri: text(v, "iconURI"), icon: None }
                }).collect();
            }
        }
        if let Some((path, outcome)) = self.checking.as_ref().and_then(|(p, r)| Some((p.clone(), r.take()?))) {
            self.checking = None;
            self.checked(cx, path, outcome);
        }
        if let Some(outcome) = self.opening.as_ref().and_then(|o| o.reply.take()) {
            let o = self.opening.take().unwrap();
            self.opened(cx, o, outcome);
        }
        self.poll_uuids(cx);
        if let Some(outcome) = self.saving.as_ref().and_then(|s| s.reply.take()) {
            let s = self.saving.take().unwrap();
            self.saved(cx, s, outcome);
        }
    }

    fn checked(&mut self, cx: &mut Cx, path: PathBuf, outcome: Outcome) {
        let v = match outcome {
            Ok(v) => v,
            Err(e) => return cx.error(e),
        };
        // Only the verdict was needed, so the extracted copy can go.
        let session = text(&v, "sessionId");
        if !session.is_empty() {
            drop(cx.call("DeleteSession", json!([session])));
        }
        if v["valid"] != true {
            return cx.error(or(text(&v, "errorMsg"), "Invalid pack"));
        }
        self.uploaded += 1;
        let name = file_name(&path);
        let item = Item {
            source: Source::Upload, base: path.to_string_lossy().into_owned(), uid: self.uploaded,
            label: format!("{name} (uploaded .mcpack)"), display: name.clone(), name,
        };
        self.uploads.push(Pack { item: item.clone(), desc: String::new(), badge: "upload".into(), warn: false, uri: String::new(), icon: None });
        self.file = None;
        self.open(cx, item);
    }

    fn busy(&self) -> bool {
        self.opening.is_some() || self.saving.is_some()
    }

    fn open(&mut self, cx: &Cx, item: Item) {
        // All uploads share one extraction folder, so a second one must not start while it is in use.
        if self.busy() {
            return;
        }
        let reply = match item.source {
            Source::Installed => cx.call("GetPackManifest", json!([item.name])),
            Source::Cache => cx.call("GetPackManifestFromDir", json!([item.dir()])),
            Source::Upload => cx.call("GetManifestFromUpload", json!([file(item.base.as_ref())])),
        };
        self.selected = Some(item.clone());
        self.opening = reply.map(|reply| Opening { item, reply, template: None });
    }

    fn opened(&mut self, cx: &mut Cx, o: Opening, outcome: Outcome) {
        let Item { source, label, display, .. } = o.item.clone();
        match (outcome, o.template) {
            (Ok(m), None) => {
                self.is_new = false;
                self.source_text = label;
                self.show(m);
            }
            (Ok(m), Some(note)) => {
                self.is_new = source == Source::Installed;
                self.source_text = format!("{label} ({note})");
                self.show(m);
                // A brand new pack keeps the template's own name.
                if !o.item.name.is_empty() {
                    self.form.name = display;
                    self.sync_raw();
                }
            }
            (Err(_), None) if source != Source::Upload => {
                let note = if source == Source::Installed { "new manifest" } else { "no manifest yet" };
                self.template(cx, o.item, note);
            }
            (Err(e), _) => {
                cx.popup(Kind::Error, "Read failed", e);
                (self.manifest, self.selected) = (None, None);
            }
        }
    }

    fn template(&mut self, cx: &Cx, item: Item, note: &'static str) {
        self.selected = Some(item.clone());
        self.opening = cx.call("NewManifestTemplate", json!([])).map(|reply| Opening { item, reply, template: Some(note) });
    }

    /// Puts a manifest in the form, and in the JSON editor while that is open.
    fn show(&mut self, manifest: Value) {
        self.form = Form::read(&manifest);
        self.manifest = Some(manifest).filter(|m| !m.is_null());
        self.regen = None;
        self.sync_raw();
    }

    fn sync_raw(&mut self) {
        if self.advanced {
            self.raw = self.preview();
        }
    }

    fn preview(&self) -> String {
        self.manifest.as_ref().map_or(String::new(), |m| pretty(&self.form.write(m)))
    }

    fn toggle_advanced(&mut self, cx: &mut Cx) {
        if !self.advanced {
            self.advanced = true;
            self.sync_raw();
        } else if let Some(m) = parse_object(&self.raw) {
            self.advanced = false;
            self.show(m);
        } else {
            cx.popup(Kind::Error, "Invalid JSON", "Fix the JSON before switching back to the form.");
        }
    }

    fn regenerate(&mut self, cx: &Cx, target: Regen) {
        let count = match &target {
            Regen::All => 1 + self.form.modules.len(),
            Regen::Raw(m) => uuid_owners(&mut m.clone()).len(),
            _ => 1,
        };
        self.regen = Some((target, (0..count).filter_map(|_| cx.call("RegenerateUuid", json!([]))).collect(), vec![]));
    }

    fn regenerate_all(&mut self, cx: &mut Cx) {
        if !self.advanced {
            self.regenerate(cx, Regen::All);
        } else if let Some(m) = parse_object(&self.raw) {
            self.regenerate(cx, Regen::Raw(m));
        } else {
            cx.popup(Kind::Error, "Invalid JSON", "Fix the JSON before regenerating UUIDs.");
        }
    }

    fn poll_uuids(&mut self, cx: &mut Cx) {
        let Some((_, waiting, got)) = &mut self.regen else { return };
        while let Some(outcome) = waiting.front().and_then(Reply::take) {
            waiting.pop_front();
            match outcome {
                Ok(v) => got.push(v.as_str().unwrap_or_default().into()),
                Err(e) => {
                    self.regen = None;
                    return cx.error(e);
                }
            }
        }
        if !waiting.is_empty() {
            return;
        }
        let (target, _, got) = self.regen.take().unwrap();
        let mut got = got.into_iter();
        let all = matches!(target, Regen::All | Regen::Raw(_));
        match target {
            Regen::Raw(mut m) => {
                for (owner, uuid) in uuid_owners(&mut m).into_iter().zip(got) {
                    owner["uuid"] = uuid.into();
                }
                self.raw = pretty(&m);
            }
            Regen::Header => self.form.uuid = got.next().unwrap_or_default(),
            Regen::NewModule => self.form.modules.push(Module { uuid: got.next().unwrap_or_default(), ..Default::default() }),
            Regen::Module(i) => {
                if let (Some(m), Some(uuid)) = (self.form.modules.get_mut(i), got.next()) {
                    m.uuid = uuid;
                }
            }
            Regen::All => {
                let slots = std::iter::once(&mut self.form.uuid).chain(self.form.modules.iter_mut().map(|m| &mut m.uuid));
                for (slot, uuid) in slots.zip(got) {
                    *slot = uuid;
                }
            }
        }
        if all {
            cx.popup(Kind::Success, "UUIDs regenerated", "All header and module UUIDs were replaced.");
        }
    }

    fn save(&mut self, cx: &mut Cx) {
        let (Some(manifest), Some(target)) = (&self.manifest, &self.selected) else { return };
        let edited = if self.advanced {
            let Some(m) = parse_object(&self.raw) else {
                return cx.popup(Kind::Error, "Invalid JSON", "The manifest.json text is not valid JSON.");
            };
            m
        } else {
            if self.form.name.trim().is_empty() {
                return cx.popup(Kind::Error, "Missing name", "Pack name is required.");
            }
            if self.form.uuid.trim().is_empty() {
                return cx.popup(Kind::Error, "Missing header UUID", "Regenerate or enter a header UUID first.");
            }
            self.form.write(manifest)
        };
        if self.is_new {
            let name = text(&edited["header"], "name");
            if name.trim().is_empty() {
                return cx.popup(Kind::Error, "Missing name", "Pack name is required.");
            }
            cx.ask("Make a Pack?", &format!("Create a new pack \"{name}\" from this manifest?"), "Make a Pack", CONFIRM);
        } else {
            let label = &target.label;
            let question = match target.source {
                Source::Cache => format!("Overwrite manifest.json in the cache pack \"{label}\"? The old file will be backed up as manifest.json.bak."),
                Source::Upload => format!("Apply the manifest to \"{label}\"? A new pack will be exported to your output folder."),
                Source::Installed => format!("Overwrite manifest.json in \"{label}\"? The old file will be backed up as manifest.json.bak."),
            };
            cx.ask("Apply manifest?", &question, "Apply", CONFIRM);
        }
        self.pending = Some(edited);
    }

    fn confirmed(&mut self, cx: &Cx) {
        let (Some(edited), Some(target)) = (self.pending.take(), &self.selected) else { return };
        let reply = match target.source {
            _ if self.is_new => cx.call("CreatePackFromManifest", json!([edited])),
            Source::Cache => cx.call("ApplyManifestToDir", json!([target.dir(), edited])),
            Source::Upload => cx.call("ApplyManifestToUpload", json!([edited, target.name])),
            Source::Installed => cx.call("ApplyManifestToPack", json!([target.name, edited])),
        };
        self.saving = reply.map(|reply| Saving { reply, edited, created: self.is_new });
    }

    fn saved(&mut self, cx: &mut Cx, s: Saving, outcome: Outcome) {
        let result = match outcome {
            Ok(v) => v,
            Err(e) => return cx.popup(Kind::Error, if s.created { "Failed to create pack" } else { "Failed to apply" }, e),
        };
        let result = result.as_str().unwrap_or_default();
        if s.created {
            let name = text(&s.edited["header"], "name");
            self.selected = Some(Item::installed(result, result, &name));
            cx.popup(Kind::Success, "Pack created", format!("Created \"{name}\" in your resource packs folder."));
        } else if let Some(target) = &self.selected {
            match target.source {
                Source::Upload => cx.popup(Kind::Success, "Pack exported", format!("Saved to {result}")),
                _ => cx.popup(Kind::Success, "Manifest applied", format!("Saved to {}", target.label)),
            }
        }
        (self.is_new, self.advanced) = (false, false);
        self.source_text = self.selected.as_ref().map_or(String::new(), |i| i.label.clone());
        self.show(s.edited);
        self.asked = cx.call("GetInstalledManifestPacks", json!([]));
    }

    fn copy(&self, cx: &mut Cx) {
        let text = if self.advanced { self.raw.clone() } else { self.preview() };
        if text.is_empty() {
            return cx.popup(Kind::Warning, "Nothing to copy", "Edit a manifest first.");
        }
        cx.ctx.copy_text(text);
        cx.popup(Kind::Success, "Copied", "manifest.json content copied to clipboard.");
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut Cx, shell: Rect) {
        let t = cx.look;
        let count = self.packs.len();
        tall_strip(ui, &t, 45.6);
        let mid = shell.top() + 21.8;
        let end = spaced(ui, pos2(shell.left() + 17.0, mid), icon::FILE_LINES, FontId::proportional(12.0), Color32::WHITE, 0.0);
        let end = spaced(ui, pos2(end + 10.5, mid), "MANIFEST", bold(12.0), Color32::WHITE, 1.44);
        let end = pill(ui, pos2(end + 11.4, mid), &format!("{count} pack{}", if count == 1 { "" } else { "s" }));
        let right = Rect::from_min_max(pos2(end, shell.top()), pos2(shell.right() - 17.0, shell.top() + 43.6));
        ui.scope_builder(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.add_enabled_ui(!self.busy(), |ui| {
                if button_font(ui, &t, &format!("{} Make New Manifest", icon::PLUS), true, semi(10.8), vec2(9.0, 1.7), None).clicked() {
                    self.template(cx, Item::installed("", "New pack", "New Pack"), "will be created from this manifest");
                }
            });
        });
    }

    fn list(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        Frame::new().inner_margin(Margin { left: 9, right: 9, top: 10, bottom: 0 }).show(ui, |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.25;
            for (tab, name) in [(Source::Installed, "Installed"), (Source::Cache, "Pack Cache"), (Source::Upload, "Upload")] {
                if tab_button(ui, &t, name, self.tab == tab, (width - 28.5) / 3.0) {
                    self.tab = tab;
                }
            }
        }));
        if self.tab != Source::Upload {
            Frame::new().inner_margin(Margin { left: 9, right: 9, top: 9, bottom: 6 }).show(ui, |ui| {
                let margin = Margin { left: 26, right: 30, top: 8, bottom: 8 };
                let edit = ui.add(TextEdit::singleline(&mut self.query).hint_text(RichText::new("Search packs...").size(12.0)).font(FontId::proportional(12.0)).desired_width(f32::INFINITY).margin(margin).min_size(vec2(0.0, 34.0)).align(Align2::LEFT_CENTER));
                ui.painter().text(edit.rect.left_center() + vec2(13.0, 0.0), Align2::CENTER_CENTER, icon::MAGNIFYING_GLASS, FontId::proportional(12.0), t.muted);
                if !self.query.is_empty() {
                    let spot = Rect::from_center_size(edit.rect.right_center() - vec2(14.0, 0.0), Vec2::splat(20.0));
                    let clear = ui.put(spot, Button::new(RichText::new("×").size(15.0).color(t.muted)).frame(false)).on_hover_text("Clear search");
                    clear.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Clear search"));
                    if clear.clicked() {
                        self.query.clear();
                    }
                }
            });
        }
        let mut open = None;
        ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false).show(ui, |ui| {
            let none = |ui: &mut Ui, other: &str| {
                let text = if self.query.is_empty() { other.into() } else { format!("No packs match \"{}\".", self.query) };
                empty(ui, &t, &text);
            };
            let mut rows = |ui: &mut Ui, packs: &mut [Pack]| {
                let mut shown = false;
                for p in packs.iter_mut().filter(|p| p.matches(&self.query)) {
                    let active = self.selected.as_ref().is_some_and(|s| s.same(&p.item));
                    if pack_row(ui, &t, p, active, shown).clicked() {
                        open = Some(p.item.clone());
                    }
                    shown = true;
                }
                shown
            };
            match self.tab {
                Source::Installed => {
                    if self.packs.is_empty() && self.asked.is_some() {
                        empty(ui, &t, "Loading packs...");
                    } else if !rows(ui, &mut self.packs) {
                        none(ui, "No installed packs found.");
                    }
                }
                Source::Cache if self.asked_caches.is_some() || self.caches.iter().any(|c| c.asked.is_some()) => {
                    ui.add_space(15.0);
                    ui.horizontal(|ui| {
                        ui.add_space(15.0);
                        ui.add(Spinner::new().size(12.0).color(t.muted));
                        label(ui, "Scanning pack cache...", 12.0, t.muted);
                    });
                }
                Source::Cache => {
                    let mut any = false;
                    for c in &mut self.caches {
                        if c.packs.iter().any(|p| p.matches(&self.query)) {
                            cache_head(ui, &t, c);
                            any |= rows(ui, &mut c.packs);
                        }
                    }
                    if !any {
                        none(ui, "No Minecraft pack cache found.");
                    }
                }
                Source::Upload => self.upload(ui, cx, &mut open),
            }
        });
        if let Some(item) = open {
            self.open(cx, item);
        }
    }

    fn upload(&mut self, ui: &mut Ui, cx: &mut Cx, open: &mut Option<Item>) {
        let t = cx.look;
        Frame::new().inner_margin(Margin { left: 10, right: 10, top: 11, bottom: 12 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 9.0;
            let mut job = text::LayoutJob::default();
            for (text, code) in [
                ("Upload an .mcpack to read and edit its manifest. Saving exports a new ", false),
                ("<name>-updated.mcpack", true),
                (" to your output folder.", false),
            ] {
                let (font_id, color, background) = if code { (FontId::monospace(10.5), t.text2, t.input) } else { (FontId::proportional(11.3), t.muted, Color32::TRANSPARENT) };
                job.append(text, 0.0, TextFormat { font_id, color, background, ..Default::default() });
            }
            ui.add(Label::new(job).wrap());

            if let Some(path) = upload_zone(ui, &t, self.file.as_ref()) {
                if has_type(&path, &["mcpack"]) {
                    let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                    self.file = Some((path, format!("{:.1} KB", size as f64 / 1024.0)));
                } else {
                    cx.error("Must be a .mcpack file.");
                }
            }
            let checking = self.checking.is_some();
            ui.add_enabled_ui(!checking && self.file.is_some() && !self.busy(), |ui| ui.vertical_centered(|ui| {
                let name = if checking { "Checking..." } else { "Open Uploaded Pack" };
                // Buttons are as wide as their text, so spaces stretch this one across the list.
                let width = |text: &str| ui.painter().layout_no_wrap(text.to_uppercase(), bold(11.5), t.text).size().x;
                let pad = " ".repeat(((ui.available_width() - 22.0 - width(name)) / 2.0 / width(" ")).max(0.0) as usize);
                let r = button(ui, &t, &format!("{pad}{name}{pad}"), true);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
                if r.clicked()
                    && let Some((path, _)) = &self.file
                {
                    self.checking = cx.call("CheckPack", json!([file(path), file_name(path)])).map(|r| (path.clone(), r));
                }
            }));
        });
        let mut remove = None;
        for (i, p) in self.uploads.iter_mut().enumerate() {
            let active = self.selected.as_ref().is_some_and(|s| s.same(&p.item));
            let row = pack_row(ui, &t, p, active, i > 0);
            let spot = Rect::from_center_size(row.rect.right_center() - vec2(28.0, 0.0), vec2(36.0, 30.0));
            let bin = ui.scope_builder(UiBuilder::new().max_rect(spot), |ui| icon_button(ui, &t, icon::TRASH, "Remove")).inner;
            if bin.clicked() {
                remove = Some(i);
            } else if row.clicked() {
                *open = Some(p.item.clone());
            }
        }
        if let Some(i) = remove.filter(|_| !self.busy()) {
            let gone = self.uploads.remove(i).item;
            if self.selected.as_ref().is_some_and(|s| s.same(&gone)) {
                (self.selected, self.manifest) = (None, None);
                self.source_text.clear();
            }
        }
    }

    fn editor(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if self.manifest.is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() / 2.0 - 34.0).max(0.0));
                ui.spacing_mut().item_spacing.y = 9.0;
                ui.label(RichText::new(icon::ID_CARD).size(36.0).line_height(Some(36.0)).color(t.dim));
                label(ui, "Select a pack to view or edit its manifest, or click \"Make New Manifest\".", 15.0, t.dim);
            });
            return;
        }
        ScrollArea::vertical().id_salt("editor").auto_shrink(false).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(17, 14)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                self.head(ui, cx);
                if self.advanced {
                    self.json_editor(ui, &t);
                } else {
                    self.fields(ui, cx);
                    preview(ui, &t, &self.preview());
                }
            });
        });
    }

    fn head(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let width = ui.available_width();
        let t = cx.look;
        let source = tidy(&self.source_text);
        let sub = ui.painter().layout_no_wrap(source.clone(), FontId::proportional(10.8), t.muted).size().x.max(80.0);
        // The buttons go under the title when they do not fit beside it.
        let beside = sub + 15.0 + self.actions_width <= width;
        let title = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            heading(ui, "Manifest", 15.8, t.text);
            label(ui, &source, 10.8, t.muted);
        };
        if beside {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(width - self.actions_width - ui.spacing().item_spacing.x);
                    title(ui);
                });
                self.actions(ui, cx);
            });
        } else {
            ui.vertical(title);
            ui.horizontal_wrapped(|ui| self.actions(ui, cx));
        }
    }

    fn actions(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let start = ui.cursor().left();
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let small = |ui: &mut Ui, text: &str, main| button_font(ui, &t, text, main, semi(10.5), vec2(8.25, 3.3), None);
        let (glyph, hint) = if self.advanced { (icon::SLIDERS, "Switch to form mode") } else { (icon::CODE, "Switch to raw JSON editor") };
        if small(ui, &format!("{glyph} \u{2009}Advanced"), self.advanced).on_hover_text(hint).clicked() {
            self.toggle_advanced(cx);
        }
        ui.add_enabled_ui(!self.advanced || !self.raw.is_empty(), |ui| {
            if small(ui, &format!("{} \u{2009}Regenerate UUIDs", icon::DICE), false).clicked() {
                self.regenerate_all(cx);
            }
        });
        if small(ui, &format!("{} \u{2009}Copy", icon::COPY), false).clicked() {
            self.copy(cx);
        }
        let upload = self.selected.as_ref().is_some_and(|s| s.source == Source::Upload);
        let name = if self.is_new { "Make a Pack" } else if upload { "Export Pack" } else { "Save to Pack" };
        ui.add_enabled_ui(!self.busy(), |ui| {
            if small(ui, &format!("{} \u{2009}{name}", icon::FLOPPY_DISK), true).clicked() {
                self.save(cx);
            }
        });
        let used = ui.min_rect().right() - start;
        if (used - self.actions_width).abs() > 0.5 {
            self.actions_width = used;
            ui.ctx().request_repaint();
        }
    }

    fn fields(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let mut regen = None;
        let f = &mut self.form;
        ui.style_mut().text_styles.insert(TextStyle::Body, FontId::proportional(12.75));
        ui.add_space(4.3);
        ui.vertical(|ui| field(ui, &t, "Pack Name *", |ui| entry(ui, &mut f.name, "Pack name")));
        ui.vertical(|ui| field(ui, &t, "Description", |ui| {
            ui.add(TextEdit::multiline(&mut f.desc).hint_text("Pack description").font(FontId::proportional(12.75)).desired_rows(2).desired_width(f32::INFINITY).min_size(vec2(0.0, 57.0)).margin(vec2(11.0, 9.5)))
        }));
        flow(ui, 12.0, &[(2.0, 220.0), (1.0, 120.0), (1.0, 120.0)], |ui, i| match i {
            0 => if uuid_field(ui, &t, "Header UUID", &mut f.uuid) { regen = Some(Regen::Header) },
            1 => field(ui, &t, "Version", |ui| entry(ui, &mut f.version, "1.0.0")),
            _ => field(ui, &t, "Min Engine", |ui| entry(ui, &mut f.engine, "1.12.1")),
        });
        ui.add_space(5.8);
        ui.spacing_mut().item_spacing.y = 7.5;
        Sides::new().height(37.0).show(ui, |ui| heading(ui, "Modules", 12.3, t.text), |ui| {
            if button_font(ui, &t, &format!("{} Add", icon::PLUS), false, semi(12.75), vec2(12.75, 6.75), None).clicked() {
                regen = Some(Regen::NewModule);
            }
        });
        let mut remove = None;
        ui.spacing_mut().item_spacing.y = 7.5;
        for (i, m) in f.modules.iter_mut().enumerate() {
            Frame::new().fill(t.hover).stroke(Stroke::new(1.0, t.line)).corner_radius(10).inner_margin(Margin { left: 11, right: 11, top: 11, bottom: 9 }).show(ui, |ui| ui.push_id(i, |ui| {
                flow(ui, 9.0, &[(1.0, 120.0), (2.0, 160.0), (2.0, 200.0), (1.0, 120.0), (0.0, 36.0)], |ui, cell| match cell {
                    0 => field(ui, &t, "Type", |ui| {
                        ui.spacing_mut().button_padding = vec2(9.75, 8.0);
                        ui.spacing_mut().interact_size.y = 38.0;
                        ComboBox::from_id_salt("type").width(ui.available_width()).selected_text(m.kind.as_str()).truncate().show_ui(ui, |ui| {
                            for kind in MODULE_TYPES {
                                ui.selectable_value(&mut m.kind, (*kind).into(), *kind);
                            }
                        }).response
                    }),
                    1 => field(ui, &t, "Description", |ui| entry(ui, &mut m.desc, "Module description")),
                    2 => if uuid_field(ui, &t, "UUID", &mut m.uuid) { regen = Some(Regen::Module(i)) },
                    3 => field(ui, &t, "Version", |ui| entry(ui, &mut m.version, "")),
                    _ => {
                        // Lines the button up with the boxes, which sit under a label.
                        label(ui, "", 10.8, t.text2);
                        if icon_button(ui, &t, icon::TRASH, "Remove module").clicked() {
                            remove = Some(i);
                        }
                    }
                });
            }));
        }
        if let Some(i) = remove {
            f.modules.remove(i);
            if f.modules.is_empty() {
                f.modules.push(Module::default());
            }
        }
        if let Some(target) = regen {
            self.regenerate(cx, target);
        }
    }

    fn json_editor(&mut self, ui: &mut Ui, t: &Look) {
        ui.spacing_mut().item_spacing.y = 6.0;
        let name = ui.horizontal(|ui| {
            let name = subhead(ui, "MANIFEST.JSON", 10.8, t.text2);
            label(ui, "edit as JSON", 10.8, t.muted);
            name.id
        }).inner;
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - 16.0).max(420.0);
        let id = Id::unique("manifest-json");
        let focused = ui.memory(|m| m.has_focus(id));
        let edge = Stroke::new(1.0, if focused { t.accent } else { t.strong });
        Frame::new().fill(t.input).stroke(edge).corner_radius(4).inner_margin(1).show(ui, |ui| {
            ScrollArea::both().id_salt("json").auto_shrink(false).max_height(height).min_scrolled_height(height).show(ui, |ui| {
                let mut layout = |ui: &Ui, text: &dyn TextBuffer, _: f32| {
                    let job = text::LayoutJob::simple(text.as_str().into(), FontId::monospace(11.7), t.text, f32::INFINITY);
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                let edit = TextEdit::multiline(&mut self.raw).id(id).layouter(&mut layout).frame(Frame::new().inner_margin(Margin::symmetric(14, 11)));
                ui.add_sized(ui.available_size(), edit.desired_width(f32::INFINITY)).labelled_by(name);
            });
        });
    }
}

fn empty(ui: &mut Ui, t: &Look, text: &str) {
    Frame::new().inner_margin(15).show(ui, |ui| label(ui, text, 12.0, t.muted));
}

fn tab_button(ui: &mut Ui, t: &Look, name: &str, active: bool, width: f32) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 30.2), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, active, name));
    let hot = r.hovered() || r.has_focus();
    let (fill, edge, color) = match (active, hot) {
        (true, _) => (t.accent, t.accent_dark, Color32::WHITE),
        (_, true) => (t.hover, t.line, t.text2),
        _ => (t.input, t.line, t.muted),
    };
    let edge = if r.has_focus() { t.accent_light } else { edge };
    ui.painter().rect(rect, 4, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let wide = ui.painter().layout_no_wrap(name.to_uppercase(), semi(10.8), color).size().x + 0.32 * name.len() as f32;
    spaced(ui, rect.center() - vec2(wide / 2.0, 0.0), &name.to_uppercase(), semi(10.8), color, 0.32);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn cache_head(ui: &mut Ui, t: &Look, c: &Cache) {
    let r = Frame::new().inner_margin(Margin { left: 10, right: 10, top: 11, bottom: 5 }).show(ui, |ui| ui.horizontal(|ui| {
        ui.add(Label::new(RichText::new(&c.name).font(bold(10.8)).color(t.text2)).extend());
        ui.add(Label::new(RichText::new(&c.path).size(9.3).color(t.muted)).truncate()).on_hover_text(&c.path);
    })).response.rect;
    ui.painter().hline(ui.max_rect().x_range(), r.bottom(), Stroke::new(1.0, t.line));
}

fn pack_row(ui: &mut Ui, t: &Look, p: &mut Pack, active: bool, rule: bool) -> Response {
    let height = if p.desc.is_empty() { 61.0 } else { 79.5 };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, active, &p.item.display));
    if !ui.is_rect_visible(rect) {
        p.icon = None;
        return r;
    }
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 0, if t.dark { t.accent_dark.gamma_multiply(0.7) } else { t.accent_soft });
        painter.rect_filled(rect.with_max_x(rect.left() + 3.0), 0, t.accent);
    } else if r.hovered() || r.has_focus() {
        painter.rect_filled(rect, 0, t.hover);
    }
    if rule {
        painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, t.line));
    }
    let left = rect.left() + if active { 13.0 } else { 10.0 };
    let spot = Rect::from_min_size(pos2(left, rect.top() + 9.0), Vec2::splat(40.0));
    if p.icon.is_none() && !p.uri.is_empty() {
        p.icon = thumbnail(&p.uri).map(|img| ui.ctx().load_texture("pack-icon", img, TextureOptions::NEAREST));
        if p.icon.is_none() {
            p.uri.clear();
        }
    }
    if let Some(tex) = &p.icon {
        let size = tex.resolution_vec2();
        let uv = Rect::from_center_size(pos2(0.5, 0.5), Vec2::splat(size.min_elem()) / size);
        painter.add(epaint::RectShape::filled(spot, 8, Color32::WHITE).with_texture(tex.id(), uv));
    } else {
        painter.rect_filled(spot, 8, t.hover);
        painter.text(spot.center(), Align2::CENTER_CENTER, icon::BOX, FontId::proportional(16.0), t.muted);
    }
    painter.rect_stroke(spot, 8, Stroke::new(1.0, t.line), StrokeKind::Inside);

    let room = rect.right() - 6.0 - spot.right() - 9.0 - if p.item.source == Source::Upload { 42.0 } else { 0.0 };
    let mut at = spot.right_top() + vec2(9.0, 0.7);
    let line = |text: &str, font: FontId, color: Color32| {
        // One line only, however the pack's description is written.
        WidgetText::from(RichText::new(text.replace('\n', " ")).font(font).color(color)).into_galley(ui, Some(TextWrapMode::Truncate), room, FontSelection::Default)
    };
    painter.galley(at, line(&tidy(&p.item.display), semi(12.3), t.text), t.text);
    at.y += 21.0;
    if !p.desc.is_empty() {
        painter.galley(at, line(&tidy(&p.desc), FontId::proportional(10.8), t.dim), t.dim);
        at.y += 18.5;
    }
    let (color, back, edge) = if p.warn { (WARN, WARN.gamma_multiply(0.12), WARN.gamma_multiply(0.4)) } else { (t.accent_light, t.accent_soft, t.accent.gamma_multiply(0.5)) };
    let badge = line(&p.badge, semi(9.9), color);
    let pill = Rect::from_min_size(at, vec2(badge.size().x + 17.0, 19.8));
    painter.rect(pill, pill.height() / 2.0, back, Stroke::new(1.0, edge), StrokeKind::Inside);
    painter.galley(pill.center() - badge.size() / 2.0, badge, color);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

fn thumbnail(uri: &str) -> Option<ColorImage> {
    let mut img = image::load_from_memory(&data_uri(uri)?).ok()?;
    if img.width().max(img.height()) > TEXTURE as u32 {
        img = img.thumbnail(TEXTURE as u32, TEXTURE as u32);
    }
    let img = img.into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img))
}

/// The dashed area, which shows the chosen file once there is one. Any dropped file is returned.
fn upload_zone(ui: &mut Ui, t: &Look, chosen: Option<&(PathBuf, String)>) -> Option<PathBuf> {
    let (rect, zone) = ui.allocate_exact_size(vec2(ui.available_width(), if chosen.is_some() { 48.0 } else { 78.0 }), Sense::click());
    zone.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Drop a .mcpack here or click to upload"));
    let hot = zone.hovered() || zone.has_focus() || ui.input(|i| !i.raw.hovered_files.is_empty());
    let p = ui.painter();
    p.rect_filled(rect, 8, if hot { t.accent_soft } else { t.input });
    p.extend(dashes(rect, if hot { t.accent } else { t.strong }));
    if let Some((path, size)) = chosen {
        ui.scope_builder(UiBuilder::new().max_rect(rect.shrink2(vec2(15.0, 0.0))), |ui| {
            Sides::new().height(rect.height()).shrink_left().truncate().show(
                ui,
                |ui| ui.add(Label::new(RichText::new(file_name(path)).size(11.7).color(t.text2)).selectable(false).truncate()),
                |ui| ui.add(Label::new(RichText::new(size).size(10.5).color(t.muted)).selectable(false)),
            );
        });
    } else {
        p.text(rect.center() - vec2(0.0, 11.0), Align2::CENTER_CENTER, icon::CLOUD_ARROW_UP, FontId::proportional(23.0), t.muted);
        p.text(rect.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, "Drop a .mcpack here or click to upload", FontId::proportional(10.8), t.muted);
    }
    if zone.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        return pick(&["mcpack"]);
    }
    ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()))
}

/// A square button with only an icon; `name` is its tooltip and its accessible name.
fn icon_button(ui: &mut Ui, t: &Look, glyph: &str, name: &str) -> Response {
    // The button's own text size is too small for a lone icon.
    let r = button_font(ui, t, "", false, FontId::proportional(12.75), vec2(12.0, 5.5), Some(34.0)).on_hover_text(name);
    ui.painter().text(r.rect.center() - vec2(0.0, 1.0), Align2::CENTER_CENTER, glyph, FontId::proportional(12.75), t.button_text);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    r
}

fn entry(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    // A line break in a one-line box would be drawn as a square.
    let mut flat = |ui: &Ui, text: &dyn TextBuffer, _: f32| {
        let text = text.as_str().replace(['\n', '\r'], " ");
        ui.painter().layout_no_wrap(text, FontId::proportional(12.75), ui.visuals().text_color())
    };
    ui.add(TextEdit::singleline(text).layouter(&mut flat).hint_text(hint).font(FontId::proportional(12.75)).desired_width(f32::INFINITY).margin(vec2(10.75, 8.0)).min_size(vec2(0.0, 36.1)).align(Align2::LEFT_CENTER))
}

fn field(ui: &mut Ui, t: &Look, name: &str, control: impl FnOnce(&mut Ui) -> Response) {
    ui.spacing_mut().item_spacing.y = 4.5;
    let mut job = text::LayoutJob::default();
    let (name, star) = name.split_once('*').map_or((name, ""), |(n, _)| (n, "*"));
    for (text, color) in [(name, t.text2), (star, t.accent)] {
        job.append(&text.to_uppercase(), 0.0, TextFormat { font_id: semi(10.8), color, extra_letter_spacing: 0.3, line_height: Some(16.2), ..Default::default() });
    }
    let id = ui.add(Label::new(job).extend()).id;
    control(ui).labelled_by(id);
}

/// A UUID box with its regenerate button. Returns whether that was clicked.
fn uuid_field(ui: &mut Ui, t: &Look, name: &str, uuid: &mut String) -> bool {
    let mut clicked = false;
    field(ui, t, name, |ui| ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let width = ui.available_width() - 42.0;
        let edit = ui.scope(|ui| {
            ui.set_max_width(width);
            entry(ui, uuid, "")
        }).inner;
        clicked = icon_button(ui, t, icon::DICE, "Regenerate UUID").clicked();
        edit
    }).inner);
    clicked
}

fn preview(ui: &mut Ui, t: &Look, json: &str) {
    let edge = Stroke::new(1.0, t.line);
    ui.add_space(6.5);
    Frame::new().stroke(edge).corner_radius(10).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 }, t.hover);
        ui.painter().hline(rect.x_range(), rect.bottom(), edge);
        spaced(ui, rect.left_center() + vec2(12.0, 0.0), "MANIFEST.JSON PREVIEW", semi(10.8), t.text2, 0.3);
        ScrollArea::both().id_salt("preview").max_height(300.0).min_scrolled_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
            Frame::new().inner_margin(12).show(ui, |ui| ui.add(Label::new(RichText::new(json).monospace().size(11.25).line_height(Some(16.9)).color(t.text2)).extend()));
        });
    });
}

/// Lays cells out like a wrapping flex row; each has how much it grows and its smallest width.
fn flow(ui: &mut Ui, gap: f32, cells: &[(f32, f32)], mut draw: impl FnMut(&mut Ui, usize)) {
    for line in lines(ui.available_width(), gap, cells) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (i, width) in line {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    draw(ui, i);
                });
            }
        });
    }
}

fn lines(width: f32, gap: f32, cells: &[(f32, f32)]) -> Vec<Vec<(usize, f32)>> {
    let mut out: Vec<Vec<(usize, f32)>> = vec![];
    let mut used = f32::INFINITY;
    for (i, &(_, min)) in cells.iter().enumerate() {
        if used + gap + min > width {
            out.push(vec![]);
            used = -gap;
        }
        used += gap + min;
        out.last_mut().unwrap().push((i, min));
    }
    for line in &mut out {
        // A cell whose share is below its smallest width keeps that width; the others share the rest.
        let mut growing: Vec<usize> = (0..line.len()).filter(|&c| cells[line[c].0].0 > 0.0).collect();
        loop {
            let fixed: f32 = (0..line.len()).filter(|c| !growing.contains(c)).map(|c| line[c].1).sum();
            let total: f32 = growing.iter().map(|&c| cells[line[c].0].0).sum();
            let share = (width - gap * (line.len() - 1) as f32 - fixed) / total;
            let before = growing.len();
            growing.retain(|&c| share * cells[line[c].0].0 >= line[c].1);
            if growing.len() == before {
                for c in growing {
                    line[c].1 = share * cells[line[c].0].0;
                }
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        serde_json::from_str(r#"{
            "metadata": { "authors": ["me"] }, "format_version": 2,
            "header": { "pack_scope": "global", "name": "A", "description": "d", "uuid": "h", "version": [1, 2, 3], "min_engine_version": [1, 20, 0], "lock": true },
            "modules": [
                { "language": "javascript", "type": "script", "description": "x", "uuid": "m1", "version": [1, 0, 0], "entry": "main.js" },
                { "type": "resources", "uuid": "m2", "version": [2, 0, 0] }
            ],
            "capabilities": ["raytraced"]
        }"#).unwrap()
    }

    #[test]
    fn an_untouched_form_changes_nothing() {
        let m = sample();
        assert_eq!(pretty(&Form::read(&m).write(&m)), pretty(&m));
    }

    #[test]
    fn edits_keep_unknown_fields_and_order() {
        let m = sample();
        let mut f = Form::read(&m);
        (f.name, f.desc, f.version) = (" B ".into(), String::new(), "3.1".into());
        (f.modules[0].desc, f.modules[1].desc) = (String::new(), "new".into());
        let e = f.write(&m);
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>().join(" ");
        assert_eq!((e["header"]["name"].as_str(), &e["header"]["version"]), (Some("B"), &json!([3, 1])));
        assert_eq!((&e["header"]["lock"], &e["capabilities"], &e["metadata"]), (&json!(true), &m["capabilities"], &m["metadata"]));
        assert_eq!(keys(&e), keys(&m));
        assert_eq!(keys(&e["header"]), keys(&m["header"]));
        assert_eq!(keys(&e["modules"][0]), "language type uuid version entry");
        assert_eq!(e["modules"][1]["description"], "new");
    }

    #[test]
    fn adding_and_removing_modules_keeps_the_others_whole() {
        let m = sample();
        let mut f = Form::read(&m);
        f.modules.push(Module { uuid: "m3".into(), ..Default::default() });
        // Without a UUID a row is left out.
        f.modules.push(Module::default());
        let e = f.write(&m);
        assert_eq!(e["modules"], json!([m["modules"][0], m["modules"][1], { "type": "resources", "uuid": "m3", "version": [1, 0, 0] }]));
        f.modules.remove(0);
        assert_eq!(f.write(&m)["modules"][0], m["modules"][1]);
    }

    #[test]
    fn versions_keep_their_style() {
        let m = json!({ "format_version": 3, "header": { "name": "A", "description": "", "uuid": "h", "version": "2.5.0", "min_engine_version": "1.21.0-beta" },
            "modules": [{ "type": "data", "uuid": "m", "version": "2.5.0" }, { "type": "data", "uuid": "n", "version": [1, 0, "beta"] }] });
        let mut f = Form::read(&m);
        assert_eq!((f.version.as_str(), f.modules[0].version.as_str()), ("2.5.0", "2.5.0"));
        assert_eq!(f.write(&m), m);
        (f.version, f.engine, f.modules[1].version) = (" 2.6.0 ".into(), String::new(), "1.1.0".into());
        let e = f.write(&m);
        assert_eq!((&e["header"]["version"], &e["header"]["min_engine_version"], &e["modules"][1]["version"]), (&json!("2.6.0"), &json!([0]), &json!([1, 1, 0])));
    }

    #[test]
    fn a_bare_manifest_gets_defaults() {
        let f = Form::read(&json!({}));
        assert_eq!((f.version.as_str(), f.engine.as_str(), f.modules.len()), ("1.0.0", "1.12.1", 1));
        let e = f.write(&json!({ "format_version": null, "header": 5 }));
        assert_eq!(e, json!({ "format_version": 1, "header": { "name": "", "description": "", "uuid": "", "version": [1, 0, 0], "min_engine_version": [1, 12, 1] }, "modules": [] }));
    }

    #[test]
    fn versions_are_read_leniently() {
        for (text, want) in [("1.2.3", json!([1, 2, 3])), (" 1.20.0-beta ", json!([1, 20, 0])), ("", json!([0])), ("1..x", json!([1, 0, 0])), ("-2.+3", json!([-2, 3]))] {
            assert_eq!(parse_version(text), want, "{text}");
        }
        assert_eq!(version_text(&json!([1, 2.5, "beta", null])), "1.3.beta.");
        assert_eq!(version_text(&json!("1.2.3")), "1.2.3");
    }

    #[test]
    fn only_objects_leave_the_json_editor() {
        assert!(parse_object("{}").is_some());
        assert!(["[]", "3", "null", "{", ""].iter().all(|s| parse_object(s).is_none()));
        let mut m = sample();
        m["modules"][1] = 7.into();
        assert_eq!(uuid_owners(&mut m).len(), 2);
    }

    #[test]
    fn cells_wrap_and_fill_each_line() {
        assert_eq!(lines(400.0, 10.0, &[(2.0, 100.0), (1.0, 100.0), (0.0, 30.0)]), [vec![(0, 700.0 / 3.0), (1, 350.0 / 3.0), (2, 30.0)]]);
        assert_eq!(lines(250.0, 10.0, &[(2.0, 100.0), (1.0, 100.0), (1.0, 100.0)]), [vec![(0, 140.0), (1, 100.0)], vec![(2, 250.0)]]);
    }
}

use crate::{icon, backend::*, cx::*, look::*};
use eframe::egui::*;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Settings {
    paths: Vec<(String, String)>,
    asked: Option<Reply>,
    clearing: Option<Reply>,
    /// Text being typed, until it is saved.
    names: Option<String>,
    description: Option<String>,
    /// The Minecraft folder is picked by hand instead of from the detected ones.
    custom: Option<bool>,
}

/// One setting: text on the left, its control on the right.
pub fn row(ui: &mut Ui, t: &Look, name: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    Sides::new().height(37.7).shrink_left().show(
        ui,
        |ui| ui.vertical(|ui| title(ui, t, name, desc)),
        control,
    );
}

pub fn title(ui: &mut Ui, t: &Look, name: &str, desc: &str) {
    ui.spacing_mut().item_spacing.y = 2.25;
    subhead(ui, name, 12.75, t.text);
    para(ui, desc, 11.25, t.dim, 1.45);
}

/// The space around one setting, which lights up under the pointer.
fn item(ui: &mut Ui, t: &Look, body: impl FnOnce(&mut Ui)) {
    let back = ui.painter().add(Shape::Noop);
    let rect = ui.scope(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(10.5);
        body(ui);
        ui.add_space(10.5);
    }).response.rect;
    if ui.rect_contains_pointer(rect) {
        ui.painter().set(back, Shape::rect_filled(rect.expand2(vec2(8.0, 0.0)), 8, t.hover));
    }
}

pub fn rule(ui: &mut Ui, t: &Look) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, t.line));
}

fn switch(ui: &mut Ui, cx: &mut Cx, key: &str, name: &str, desc: &str) {
    let t = cx.look;
    item(ui, &t, |ui| row(ui, &t, name, desc, |ui| {
        let on = cx.settings.on(key);
        if toggle(ui, &t, on, name).clicked() {
            let mut changes = vec![(key, Value::from(!on))];
            // The two sky modes exclude each other.
            let other = match key { "portAllSkies" => "skyPresets", "skyPresets" => "portAllSkies", _ => "" };
            if !on && !other.is_empty() {
                changes.push((other, false.into()));
            }
            cx.save(&changes);
        }
    }));
}

fn folder(ui: &mut Ui, cx: &mut Cx, key: &str, name: &str, desc: &str, default: &str) {
    let t = cx.look;
    item(ui, &t, |ui| {
        title(ui, &t, name, desc);
        let path = cx.settings.text(key);
        path_row(ui, cx, key, &path, default, if path.is_empty() { "" } else { "Clear" });
    });
}

/// A folder's path with its buttons. Returns whether the one named `other` was clicked, after clearing the setting.
fn path_row(ui: &mut Ui, cx: &mut Cx, key: &str, path: &str, default: &str, other: &str) -> bool {
    let t = cx.look;
    let mut clear = false;
    ui.add_space(7.0);
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        let shown = if path.is_empty() { RichText::new(default).italics().color(t.dim) } else { RichText::new(path).color(t.muted) };
        ui.scope(|ui| {
            ui.set_max_width(260.0);
            ui.add(Label::new(shown.size(12.0)).truncate());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            clear = !other.is_empty() && button(ui, &t, other, false).clicked();
            if clear {
                cx.save(&[(key, "".into())]);
            }
            if button(ui, &t, &format!("{} Browse", icon::FOLDER_OPEN), true).clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_title("Select Output Directory").pick_folder() {
                    cx.save(&[(key, dir.to_string_lossy().into_owned().into())]);
                }
            }
        });
    });
    clear
}

/// A titled text box. True once the user finishes editing.
fn field(ui: &mut Ui, t: &Look, name: &str, desc: &str, hint: &str, draft: &mut Option<String>, saved: String) -> bool {
    let mut left = false;
    item(ui, t, |ui| {
        title(ui, t, name, desc);
        ui.add_space(7.0);
        let typed = draft.is_some();
        let mut text = draft.take().unwrap_or(saved);
        let edit = text_box(ui, &mut text, hint);
        left = edit.lost_focus();
        if typed || edit.changed() {
            *draft = Some(text);
        }
    });
    left
}

impl Settings {
    /// Saves text that is still being typed. Runs when a box, the page or the window is left.
    pub fn flush(&mut self, cx: &mut Cx) {
        if let Some(text) = self.names.take().filter(|t| *t != cx.settings.text("skyPresetNames")) {
            let list: Vec<&str> = text.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
            cx.save(&[("skyPresetNames", list.into())]);
        }
        if let Some(text) = self.description.take().filter(|t| *t != cx.settings.text("manifestDescription")) {
            cx.save(&[("manifestDescription", text.into())]);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if cx.entered {
            self.asked = cx.call("DetectMinecraftPaths", json!([]));
            self.custom = None;
            if let Err(e) = cx.settings.reload() {
                cx.error(format!("Your settings could not be read: {e}"));
            }
        }
        if let Some(Ok(Value::Array(list))) = ready(&mut self.asked) {
            let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
            self.paths = list.iter().map(|v| (text(v, "name"), text(v, "path"))).collect();
            let path = cx.settings.text("resourcePacksPath");
            self.custom = Some(!path.is_empty() && !self.paths.iter().any(|p| p.1 == path));
        }
        match ready(&mut self.clearing) {
            Some(Ok(_)) => cx.note("Cleared", "Cache cleared successfully."),
            Some(Err(e)) => cx.error(e),
            None => {}
        }
        if cx.confirmed.as_deref() == Some("clear-cache") {
            self.clearing = cx.call("ClearCache", json!([]));
        }

        page_at(ui, 900.0, true, 12.75, |ui, width| {
            ui.spacing_mut().item_spacing.y = 13.5;
            ui.spacing_mut().item_spacing.y = 13.5;
            card(ui, &t, &format!("{}  Import & Output", icon::DOWNLOAD), width, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                switch(ui, cx, "autoImport", "Auto-Import to Bedrock", "Automatically import ported packs into Minecraft's resource_packs folder");
                rule(ui, &t);
                if cx.settings.on("autoImport") {
                    self.minecraft_path(ui, cx);
                    rule(ui, &t);
                    switch(ui, cx, "deleteMcpack", "Delete .mcpack", "Delete the .mcpack file after importing so it doesn't show up in the output");
                    rule(ui, &t);
                }
                switch(ui, cx, "autoOpenFolder", "Open Folder After Export", "Automatically open the output folder when porting is complete");
                rule(ui, &t);
                switch(ui, cx, "deleteOriginals", "Delete Originals", "Output packs directly instead of creating Java/ and Bedrock/ folders");
                rule(ui, &t);
                folder(ui, cx, "customOutputDir", "Custom Output Directory", "Where Bedrock/ and Java/ folders are created. Default: app directory", "Default (app directory)");
            });
            card(ui, &t, &format!("{}  Sky Subpacks", icon::CLOUD_SUN), width, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                switch(ui, cx, "portAllSkies", "Port All Sky Images as Subpacks", "When porting a pack, convert every sky image in it as selectable subpacks (overrides preset names below)");
                rule(ui, &t);
                switch(ui, cx, "skyPresets", "Port Preset Sky Names as Subpacks", "Port specific sky names from a pack as selectable subpacks");
                if cx.settings.on("skyPresets") {
                    rule(ui, &t);
                    let saved = cx.settings.text("skyPresetNames");
                    if field(ui, &t, "Sky Preset Names", "Comma-separated sky names to port as subpacks. Only skies present in the pack are used.", "starfield, sky1, sky2, starfield02, starfield03", &mut self.names, saved) {
                        self.flush(cx);
                    }
                }
            });
            card(ui, &t, &format!("{}  Pack Content", icon::BOX_OPEN), width, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let saved = cx.settings.text("manifestDescription");
                if field(ui, &t, "Manifest Description", "Custom description injected into all ported pack manifests", "Leave empty to skip", &mut self.description, saved) {
                    self.flush(cx);
                }
                rule(ui, &t);
                switch(ui, cx, "addPromoTexts", "Add MEW Promo Files", "Add loading messages and splash texts to each ported pack");
                rule(ui, &t);
                switch(ui, cx, "recolorAutosave", "Recolor Autosave", "Save texture edits shortly after you stop editing, so switching tools or crashing can't lose your work. Applies to installed packs too");
            });
            card(ui, &t, &format!("{}  App & Data", icon::DATABASE), width, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                switch(ui, cx, "discordRPC", "Discord Rich Presence", "Show what you're doing in MEW on your Discord profile");
                rule(ui, &t);
                folder(ui, cx, "packCachePath", "Pack Cache Path", "Where the Pack Editor finds cached packs. Default: %LOCALAPPDATA%\\Temp\\Minecraft Bedrock\\minecraftpe\\packcache\\resource. Set this for custom clients with different paths.", "Default (Minecraft Bedrock pack cache)");
                rule(ui, &t);
                item(ui, &t, |ui| row(ui, &t, "Clear Cache", "Delete recent packs history and temporary files", |ui| {
                    if button(ui, &t, &format!("{} Clear Cache", icon::TRASH_CAN), false).clicked() {
                        cx.ask("Clear Cache?", "This will delete recent packs history and temporary files. Settings will not be affected.", "Clear", "clear-cache");
                    }
                }));
                rule(ui, &t);
                item(ui, &t, |ui| row(ui, &t, "App Data Location", "Open the MEW data folder in Explorer (%LOCALAPPDATA%/mew)", |ui| {
                    if button(ui, &t, &format!("{} Open Folder", icon::FOLDER_OPEN), true).clicked() {
                        drop(cx.call("OpenMewDataDir", json!([])));
                    }
                }));
            });
        });
    }

    fn minecraft_path(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let path = cx.settings.text("resourcePacksPath");
        item(ui, &t, |ui| {
            title(ui, &t, "Minecraft Install Path", "Where to import packs. Detected paths are shown first.");
            if self.custom == Some(true) {
                if path_row(ui, cx, "resourcePacksPath", &path, "No path selected", "Back") {
                    self.custom = Some(false);
                }
                return;
            }
            // With nothing saved, the Go code uses the first detected folder.
            let known = self.paths.iter().find(|p| p.1 == path || path.is_empty());
            let now = known.map(|p| p.1.clone());
            ui.add_space(7.0);
            select(ui, "mc-path", ui.available_width(), known.map_or(path.as_str(), |p| &p.0), |ui| {
                for (name, p) in &self.paths {
                    if ui.selectable_label(Some(p) == now.as_ref(), name).clicked() {
                        cx.save(&[("resourcePacksPath", p.clone().into())]);
                    }
                }
                if ui.selectable_label(false, "Custom path...").clicked() {
                    self.custom = Some(true);
                    cx.save(&[("resourcePacksPath", "".into())]);
                }
            });
        });
    }
}

use crate::{backend::*, cx::*, look::*};
use eframe::egui::*;
use egui_phosphor::fill as icon;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Settings {
    paths: Vec<(String, String)>,
    asked: Option<Reply>,
    clearing: Option<Reply>,
    names: Option<String>,
    description: Option<String>,
}

/// One setting: text on the left, its control on the right.
pub fn row(ui: &mut Ui, t: &Look, name: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    Sides::new().shrink_left().show(
        ui,
        |ui| ui.vertical(|ui| title(ui, t, name, desc)),
        control,
    );
}

pub fn title(ui: &mut Ui, t: &Look, name: &str, desc: &str) {
    ui.spacing_mut().item_spacing.y = 2.0;
    heading(ui, name, 12.8, t.text);
    label(ui, desc, 11.3, t.muted);
}

pub fn rule(ui: &mut Ui, t: &Look) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, t.line));
}

fn switch(ui: &mut Ui, cx: &mut Cx, key: &str, name: &str, desc: &str) {
    let t = cx.look;
    row(ui, &t, name, desc, |ui| {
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
    });
}

fn folder(ui: &mut Ui, cx: &mut Cx, key: &str, name: &str, desc: &str, default: &str) {
    let t = cx.look;
    title(ui, &t, name, desc);
    ui.add_space(4.0);
    let path = cx.settings.text(key);
    Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            let shown = if path.is_empty() { RichText::new(default).italics() } else { RichText::new(&path) };
            ui.add(Label::new(shown.size(12.0).color(t.muted)).truncate());
        },
        |ui| {
            if !path.is_empty() && button(ui, &t, "Clear", false).clicked() {
                cx.save(&[(key, "".into())]);
            }
            browse(ui, cx, key);
        },
    );
}

fn browse(ui: &mut Ui, cx: &mut Cx, key: &str) {
    if button(ui, &cx.look, &format!("{} Browse", icon::FOLDER_OPEN), true).clicked() {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            cx.save(&[(key, dir.to_string_lossy().into_owned().into())]);
        }
    }
}

/// A titled text box. Returns the text once the user finishes editing.
fn field(ui: &mut Ui, t: &Look, name: &str, desc: &str, hint: &str, draft: &mut Option<String>, saved: String) -> Option<String> {
    title(ui, t, name, desc);
    ui.add_space(4.0);
    let mut text = draft.take().unwrap_or(saved);
    if text_box(ui, &mut text, hint).lost_focus() {
        return Some(text);
    }
    *draft = Some(text);
    None
}

impl Settings {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if cx.entered {
            self.asked = cx.call("DetectMinecraftPaths", json!([]));
        }
        if let Some(Ok(Value::Array(list))) = ready(&mut self.asked) {
            let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
            self.paths = list.iter().map(|v| (text(v, "name"), text(v, "path"))).collect();
        }
        match ready(&mut self.clearing) {
            Some(Ok(_)) => cx.popup(Kind::Success, "Cleared", "Cache cleared successfully."),
            Some(Err(e)) => cx.error(e),
            None => {}
        }
        if cx.confirmed.as_deref() == Some("clear-cache") {
            self.clearing = cx.call("ClearCache", json!([]));
        }

        page(ui, 900.0, false, |ui, width| {
            card(ui, &t, &format!("{}  Import & Output", icon::DOWNLOAD_SIMPLE), width, |ui| {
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
                switch(ui, cx, "portAllSkies", "Port All Sky Images as Subpacks", "When porting a pack, convert every sky image in it as selectable subpacks (overrides preset names below)");
                rule(ui, &t);
                switch(ui, cx, "skyPresets", "Port Preset Sky Names as Subpacks", "Port specific sky names from a pack as selectable subpacks");
                if cx.settings.on("skyPresets") {
                    rule(ui, &t);
                    let saved = cx.settings.text("skyPresetNames");
                    if let Some(text) = field(ui, &t, "Sky Preset Names", "Comma-separated sky names to port as subpacks. Only skies present in the pack are used.", "starfield, sky1, sky2, starfield02, starfield03", &mut self.names, saved) {
                        let list: Vec<&str> = text.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
                        cx.save(&[("skyPresetNames", list.into())]);
                    }
                }
            });
            card(ui, &t, &format!("{}  Pack Content", icon::PACKAGE), width, |ui| {
                let saved = cx.settings.text("manifestDescription");
                if let Some(text) = field(ui, &t, "Manifest Description", "Custom description injected into all ported pack manifests", "Leave empty to skip", &mut self.description, saved) {
                    cx.save(&[("manifestDescription", text.into())]);
                }
                rule(ui, &t);
                switch(ui, cx, "addPromoTexts", "Add MEW Promo Files", "Add loading messages and splash texts to each ported pack");
                rule(ui, &t);
                switch(ui, cx, "recolorAutosave", "Recolor Autosave", "Save texture edits shortly after you stop editing, so switching tools or crashing can't lose your work. Applies to installed packs too");
            });
            card(ui, &t, &format!("{}  App & Data", icon::DATABASE), width, |ui| {
                switch(ui, cx, "discordRPC", "Discord Rich Presence", "Show what you're doing in MEW on your Discord profile");
                rule(ui, &t);
                folder(ui, cx, "packCachePath", "Pack Cache Path", "Where the Pack Editor finds cached packs. Default: %LOCALAPPDATA%\\Temp\\Minecraft Bedrock\\minecraftpe\\packcache\\resource. Set this for custom clients with different paths.", "Default (Minecraft Bedrock pack cache)");
                rule(ui, &t);
                row(ui, &t, "Clear Cache", "Delete recent packs history and temporary files", |ui| {
                    if button(ui, &t, &format!("{} Clear Cache", icon::TRASH), false).clicked() {
                        cx.ask("Clear Cache?", "This will delete recent packs history and temporary files. Settings will not be affected.", "Clear", "clear-cache");
                    }
                });
                rule(ui, &t);
                row(ui, &t, "App Data Location", "Open the MEW data folder in Explorer (%LOCALAPPDATA%/mew)", |ui| {
                    if button(ui, &t, &format!("{} Open Folder", icon::FOLDER_OPEN), true).clicked() {
                        drop(cx.call("OpenMewDataDir", json!([])));
                    }
                });
            });
        });
    }

    fn minecraft_path(&self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let path = cx.settings.text("resourcePacksPath");
        title(ui, &t, "Minecraft Install Path", "Where to import packs. Detected paths are shown first.");
        ui.add_space(4.0);
        // With nothing saved, the Go code uses the first detected folder.
        let known = self.paths.iter().find(|p| p.1 == path || path.is_empty());
        let shown = known.map_or(path.as_str(), |p| &p.0);
        Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ComboBox::from_id_salt("mc-path").width(ui.available_width() - 8.0).selected_text(shown).truncate().show_ui(ui, |ui| {
                    for (name, p) in &self.paths {
                        if ui.selectable_label(*p == path, name).clicked() {
                            cx.save(&[("resourcePacksPath", p.clone().into())]);
                        }
                    }
                    if ui.selectable_label(false, "Custom path...").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            cx.save(&[("resourcePacksPath", dir.to_string_lossy().into_owned().into())]);
                        }
                    }
                });
            },
            |_| {},
        );
    }
}

//! Pack Porter and Multi-Pack Porter.
use crate::{MULTI, PORTER, backend::*, cx::*, look::*};
use eframe::egui::*;
use serde_json::{Value, json};

const JAVA: &[&str] = &["zip", "rar"];
const BEDROCK: &[&str] = &["mcpack", "mcaddon", "zip"];

#[derive(Default)]
pub struct Porter {
    to_java: bool,
    versions: Vec<(String, String)>,
    asked: Option<Reply>,
    link: String,
}

impl Porter {
    fn start(&mut self, cx: &mut Cx, source: Value, name: Option<String>) {
        let version = cx.appearance.java_version.clone();
        if self.to_java && version.is_empty() {
            return;
        }
        let (method, args) = match (name, self.to_java) {
            (Some(n), false) => ("PortPack", json!([source, n])),
            (Some(n), true) => ("PortPackToJava", json!([source, n, version])),
            (None, false) => ("PortPackFromURL", json!([source])),
            (None, true) => ("PortPackToJavaFromURL", json!([source, version])),
        };
        cx.start_job(PORTER, "Starting...", method, args);
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if cx.entered && self.versions.is_empty() {
            self.asked = cx.call("JavaVersions", json!([]));
        }
        match ready(&mut self.asked) {
            Some(Ok(Value::Array(list))) => {
                let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
                self.versions = list.iter().map(|v| (text(v, "id"), text(v, "label"))).collect();
                if !self.versions.iter().any(|v| v.0 == cx.appearance.java_version) {
                    cx.appearance.java_version = self.versions.first().map(|v| v.0.clone()).unwrap_or_default();
                }
            }
            Some(Err(e)) => cx.error(e),
            _ => {}
        }
        if matches!(cx.job.finished, Some(Ok(_))) && cx.job.source == PORTER {
            self.link.clear();
        }
        page(ui, 480.0, true, |ui, width| {
            card(ui, &t, "Port Pack", width, |ui| {
                label(ui, if self.to_java {
                    "Drop a Bedrock pack or paste a MediaFire, Google Drive or MEGA link. Pick the Java version you play first. Custom skies need OptiFine."
                } else {
                    "Drop a .zip/.rar pack or paste a MediaFire, Google Drive, MEGA or Modrinth link — porting starts automatically, no buttons."
                }, 13.0, t.muted);
                if cx.job.active() && cx.job.source == PORTER {
                    ui.add_space(8.0);
                    status(ui, cx);
                    ui.horizontal(|ui| label(ui, &format!("{}%", cx.job.percent), 11.0, t.muted));
                    return;
                }
                if let Some(java) = choice(ui, &t, self.to_java, &[(false, "Java to Bedrock"), (true, "Bedrock to Java")]) {
                    self.to_java = java;
                }
                if self.to_java {
                    ui.horizontal(|ui| {
                        label(ui, "Java version", 13.0, t.text2);
                        let now = cx.appearance.java_version.clone();
                        let shown = self.versions.iter().find(|v| v.0 == now).map_or("", |v| &v.1);
                        ComboBox::from_id_salt("java-version").selected_text(shown).show_ui(ui, |ui| {
                            for (id, text) in &self.versions {
                                if ui.selectable_value(&mut cx.appearance.java_version, id.clone(), text).changed() {
                                    cx.save_appearance();
                                }
                            }
                        });
                    });
                }
                let (hint, types) = if self.to_java { ("Drop .mcpack or .zip here", BEDROCK) } else { ("Drop .zip or .rar here", JAVA) };
                if let Some(path) = drop_zone(ui, &t, hint, types, 124.0) {
                    self.start(cx, file(&path), Some(file_name(&path)));
                }
                let hint = if self.to_java { "...or paste a MediaFire, Google Drive or MEGA link" } else { "...or paste a MediaFire, Google Drive, MEGA or Modrinth link" };
                if let Some(link) = link_box(ui, &mut self.link, hint) {
                    self.start(cx, link.into(), None);
                }
            });
        });
    }
}

fn status(ui: &mut Ui, cx: &Cx) {
    ui.horizontal(|ui| {
        status_dot(ui, &cx.look, 20.0, cx.job.done.then(|| !cx.job.failed()));
        label(ui, &cx.job.status(), 13.0, cx.look.text2);
    });
    bar(ui, &cx.look, cx.job.percent);
}

#[derive(Default)]
pub struct Multi {
    link: String,
}

impl Multi {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if cx.job.finished.is_some() && cx.job.source == MULTI {
            self.link.clear();
        }
        page(ui, 480.0, true, |ui, width| {
            card(ui, &t, "Multi-Pack Porter", width, |ui| {
                label(ui, "Drop an archive of packs or paste a MediaFire, Google Drive or MEGA folder link — porting starts automatically, no buttons.", 13.0, t.muted);
                if cx.job.running() && cx.job.source == MULTI {
                    ui.add_space(8.0);
                    status(ui, cx);
                    Sides::new().show(
                        ui,
                        |ui| label(ui, &if cx.job.total > 0 { format!("{}%", cx.job.percent) } else { String::new() }, 11.0, t.muted),
                        |ui| label(ui, &if cx.job.total > 0 { format!("{} / {} packs", cx.job.completed, cx.job.total) } else { "Processing...".into() }, 11.0, t.muted),
                    );
                    ScrollArea::vertical().max_height(220.0).stick_to_bottom(true).show(ui, |ui| pack_list(ui, cx));
                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                        if button(ui, &t, "Cancel", false).clicked() {
                            cx.cancel_job();
                        }
                    });
                    return;
                }
                if let Some(path) = drop_zone(ui, &t, "Drop a .zip or .rar of packs here", JAVA, 124.0) {
                    cx.start_job(MULTI, "Connecting...", "PortLocalArchive", json!([file(&path), file_name(&path)]));
                }
                if let Some(link) = link_box(ui, &mut self.link, "...or paste a MediaFire, Google Drive or MEGA folder link") {
                    cx.start_job(MULTI, "Connecting...", "PortFolder", json!([link]));
                }
            });
        });
    }
}

pub fn pack_list(ui: &mut Ui, cx: &Cx) {
    for (name, ok) in &cx.job.packs {
        let (mark, color) = if *ok { ("✓", GREEN) } else { ("✗", RED) };
        ui.add(Label::new(RichText::new(format!("{mark}  {name}")).size(12.0).color(color)).truncate());
    }
}

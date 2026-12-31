//! Pack Porter and Multi-Pack Porter.
use crate::{MULTI, PORTER, backend::*, cx::*, look::*};
use chrono::{DateTime, Local};
use eframe::egui::*;
use egui_phosphor::fill as icon;
use serde_json::{Value, json};
use std::path::Path;

const JAVA: &[&str] = &["zip", "rar"];
const BEDROCK: &[&str] = &["mcpack", "mcaddon", "zip"];

#[derive(Default)]
pub struct Porter {
    to_java: bool,
    versions: Vec<(String, String)>,
    asked: Option<Reply>,
    link: String,
    /// The last file, its size and its details; shown until it has been ported.
    file: Option<[String; 3]>,
    /// The progress was closed, or belongs to an earlier visit.
    closed: bool,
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
        self.closed = !cx.start_job(PORTER, "Starting...", method, args);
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
        let mine = cx.job.source == PORTER;
        if cx.entered {
            self.closed = !cx.job.running();
        }
        if mine && matches!(cx.job.finished, Some(Ok(_))) {
            self.link.clear();
            self.file = None;
        }
        let running = mine && cx.job.running();
        let show = mine && !self.closed && (running || cx.job.fresh(ui.input(|i| i.time)));
        page_at(ui, 480.0, true, 18.0, |ui, width| {
            card(ui, &t, "Port Pack", width, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                para(ui, if self.to_java {
                    "Drop a Bedrock pack or paste a MediaFire, Google Drive or MEGA link. Pick the Java version you play first. Custom skies need OptiFine."
                } else {
                    "Drop a .zip/.rar pack or paste a MediaFire, Google Drive, MEGA or Modrinth link — porting starts automatically, no buttons."
                }, 13.0, t.muted, 1.5);
                ui.add_space(15.0);
                if show {
                    ui.add_space(7.0);
                    status(ui, cx);
                    Sides::new().show(ui, |ui| label(ui, &format!("{}%", cx.job.percent), 11.25, t.dim), |ui| {
                        if cx.job.done {
                            label(ui, "Complete", 11.25, GREEN);
                        }
                    });
                    ui.add_space(20.0);
                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                        self.closed = button_in(ui, &t, "Close", false, 12.75, vec2(15.0, 7.5), None).clicked();
                    });
                    return;
                }
                // Nothing here can be changed while a closed job still runs.
                ui.add_enabled_ui(!running, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.form(ui, cx);
                });
            });
        });
    }

    fn form(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if let Some(java) = choice_in(ui, &t, self.to_java, &[(false, "Java to Bedrock"), (true, "Bedrock to Java")], 6.0, true) {
            self.to_java = java;
        }
        ui.add_space(13.5);
        if self.to_java {
            Sides::new().show(ui, |ui| label(ui, "Java version", 12.75, t.text2), |ui| {
                let now = cx.appearance.java_version.clone();
                let shown = self.versions.iter().find(|v| v.0 == now).map_or("", |v| &v.1);
                select(ui, "java-version", 150.0, shown, |ui| {
                    for (id, text) in &self.versions {
                        if ui.selectable_value(&mut cx.appearance.java_version, id.clone(), text).changed() {
                            cx.save_appearance();
                        }
                    }
                });
            });
            ui.add_space(13.5);
        }
        let (hint, types) = if self.to_java { ("Drop .mcpack or .zip here", BEDROCK) } else { ("Drop .zip or .rar here", JAVA) };
        // Any dropped file is tried, so a wrong one is answered with a reason.
        let path = file_zone(ui, &t, hint, types, self.file.as_ref()).or_else(|| any_dropped(ui));
        if let Some(path) = path {
            self.file = Some(details(&path));
            self.start(cx, file(&path), Some(file_name(&path)));
        }
        ui.add_space(15.0);
        let hint = if self.to_java { "...or paste a MediaFire, Google Drive or MEGA link" } else { "...or paste a MediaFire, Google Drive, MEGA or Modrinth link" };
        if let Some(link) = link_box(ui, &mut self.link, hint) {
            self.link = link.clone();
            self.start(cx, link.into(), None);
        }
    }
}

fn any_dropped(ui: &Ui) -> Option<std::path::PathBuf> {
    ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned())).filter(|_| ui.is_enabled())
}

fn details(path: &Path) -> [String; 3] {
    let meta = std::fs::metadata(path);
    let size = meta.as_ref().map_or(0.0, |m| m.len() as f64 / 1024.0 / 1024.0);
    let changed = meta.and_then(|m| m.modified()).map(|t| DateTime::<Local>::from(t).format("%-m/%-d/%Y").to_string()).unwrap_or_default();
    let kind = if has_type(path, &["zip"]) { "application/x-zip-compressed" } else { "application/zip" };
    [file_name(path), format!("{size:.2} MB"), format!("{kind} · modified {changed}")]
}

/// The drop area, or the chosen file inside it.
fn file_zone(ui: &mut Ui, t: &Look, hint: &str, types: &[&str], file: Option<&[String; 3]>) -> Option<std::path::PathBuf> {
    let Some([name, size, info]) = file else { return drop_zone(ui, t, hint, types, 138.0) };
    drop_area(ui, t, name, types, 124.0, |ui, rect| {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(32.0, 41.0))));
        Sides::new().shrink_left().truncate().show(
            &mut ui,
            |ui| ui.add(Label::new(RichText::new(name).size(12.75).color(t.text2)).truncate().selectable(false)),
            |ui| Frame::new().fill(t.input).corner_radius(4).inner_margin(Margin::symmetric(7, 2)).show(ui, |ui| label(ui, size, 11.25, t.text)),
        );
        ui.add(Label::new(RichText::new(info).size(10.8).color(t.muted)).truncate().selectable(false));
    })
}

fn status(ui: &mut Ui, cx: &Cx) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 11.0;
        status_dot(ui, &cx.look, 20.0, cx.job.done.then(|| !cx.job.failed()));
        para(ui, &cx.job.status(), 13.0, cx.look.text2, 1.43);
    });
    ui.add_space(11.0);
    bar(ui, &cx.look, cx.job.percent);
    ui.add_space(15.0);
}

#[derive(Default)]
pub struct Multi {
    link: String,
}

impl Multi {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if cx.job.source == MULTI && matches!(cx.job.finished, Some(Ok(_))) {
            self.link.clear();
        }
        page_at(ui, 480.0, true, 18.0, |ui, width| {
            card(ui, &t, "Multi-Pack Porter", width, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                para(ui, "Drop an archive of packs or paste a MediaFire, Google Drive or MEGA folder link — porting starts automatically, no buttons.", 13.0, t.muted, 1.5);
                ui.add_space(15.0);
                // After Cancel the pack being written still finishes, but the page is ready again at once.
                if cx.job.running() && cx.job.source == MULTI && !cx.job.cancelled() {
                    status(ui, cx);
                    let (percent, count) = match (cx.job.total, cx.job.completed) {
                        (0, _) => (String::new(), "Processing...".to_owned()),
                        (all, done) => (format!("{}%", cx.job.percent), format!("{done} / {all} packs")),
                    };
                    Sides::new().show(ui, |ui| label(ui, &percent, 11.25, t.dim), |ui| label(ui, &count, 11.25, t.dim));
                    ui.add_space(11.0);
                    pack_list(ui, cx, 184.0);
                    ui.add_space(11.0);
                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                        if button_in(ui, &t, &format!("{} Cancel", icon::PROHIBIT), false, 12.75, vec2(15.0, 7.5), None).clicked() {
                            cx.cancel_job();
                            self.link.clear();
                        }
                    });
                    return;
                }
                if let Some(path) = file_zone(ui, &t, "Drop a .zip or .rar of packs here", JAVA, None).or_else(|| any_dropped(ui)) {
                    if has_type(&path, JAVA) {
                        cx.start_job(MULTI, "Connecting...", "PortLocalArchive", json!([file(&path), file_name(&path)]));
                    } else {
                        cx.error("Please provide a .zip or .rar file.");
                    }
                }
                ui.add_space(15.0);
                if let Some(link) = link_box(ui, &mut self.link, "...or paste a MediaFire, Google Drive or MEGA folder link") {
                    self.link = link.clone();
                    cx.start_job(MULTI, "Connecting...", "PortFolder", json!([link]));
                }
            });
        });
    }
}

/// The packs done so far, in a box at most `height` high.
pub fn pack_list(ui: &mut Ui, cx: &Cx, height: f32) {
    let t = cx.look;
    Frame::new().stroke(Stroke::new(1.0, t.edge)).corner_radius(4).inner_margin(7).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        ScrollArea::vertical().max_height(height).stick_to_bottom(true).show(ui, |ui| for (name, ok) in &cx.job.packs {
            let (mark, color) = if *ok { ("✓", GREEN) } else { ("✗", RED) };
            ui.add(Label::new(RichText::new(format!("{mark}  {name}")).size(11.25).color(color)).truncate().selectable(false));
        });
    });
}

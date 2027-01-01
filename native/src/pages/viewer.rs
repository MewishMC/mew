//! Pack Viewer: the native version of PackViewer.vue.
use super::{
    exporter, jsonui,
    viewer_gl::{Gl, Sky},
    viewer_items::{Items, Place, title_case},
    viewer_list::{List, background, done, load, thumbnail},
    viewer_model::{Adjust, Bounds, Camera, Player, Stance, animations, frame_count},
    viewer_parts::*,
    viewer_sky::{self, FACES, Face, SMALL},
};
use crate::{icon, backend::*, cx::*, look::*};
use eframe::egui::*;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::{Arc, mpsc::Receiver}};

const MATERIALS: [(&str, &str); 7] = [
    ("naked", "Naked"), ("cloth", "Leather"), ("chain", "Chainmail"), ("iron", "Iron"),
    ("gold", "Gold"), ("diamond", "Diamond"), ("netherite", "Netherite"),
];
const TOOLS: [&str; 5] = ["sword", "pickaxe", "axe", "shovel", "hoe"];
const FOOD: [&str; 3] = ["bread", "apple", "golden_apple"];
const MODELS: [(&str, &str, &str); 3] = [("auto", "Auto", icon::ROBOT), ("wide", "Wide", icon::PERSON), ("slim", "Slim", icon::PERSON_DRESS)];
/// The player and its GIFs move in steps of these many a second. GIF players treat more than 50 as slow.
const FPS: f64 = 60.0;
const GIF_FPS: f64 = 50.0;
/// Text on the dark strips over the 3D view, which look the same in both themes.
const PALE: Color32 = Color32::from_gray(209);
const VEIL: Color32 = Color32::from_rgba_premultiplied(8, 8, 14, 199);

#[derive(Clone, Copy)]
enum Act {
    Nothing,
    Material(usize),
    Elytra,
    Gear,
    Model(usize),
    Animate,
    Png,
    Gif,
    Skin,
    SaveSkin,
    PackSkin,
    Reload,
    Export,
    Hand(usize),
    Tune(usize),
}

/// What the player wears and how it is seen. It stays the same while moving from pack to pack.
struct Outfit {
    material: usize,
    elytra: bool,
    gear_only: bool,
    hands: [String; 2],
    adjust: [Adjust; 2],
    tuning: [bool; 2],
    animation: String,
    started: f64,
}

impl Default for Outfit {
    fn default() -> Self {
        Self {
            material: 5, elytra: false, gear_only: false, hands: Default::default(), adjust: Default::default(),
            tuning: [false; 2], animation: String::new(), started: 0.0,
        }
    }
}

impl Outfit {
    /// The texture name of what a hand holds. Tools come in the armor's material where the game has one.
    fn held(&self, hand: usize) -> String {
        let item = &self.hands[hand];
        if !TOOLS.contains(&item.as_str()) {
            return item.clone();
        }
        let tier = match MATERIALS[self.material].0 {
            "cloth" | "chain" => "stone",
            "naked" => "diamond",
            other => other,
        };
        format!("{tier}_{item}")
    }

    fn stance(&self) -> Stance {
        Stance { animation: self.animation.clone(), hide_skin: self.gear_only, hands: self.adjust }
    }
}

struct Orbit {
    camera: Camera,
    /// Degrees per second it still turns after a drag.
    spin: [f64; 2],
}

impl Default for Orbit {
    fn default() -> Self {
        Self { camera: Camera { yaw: 0.0, pitch: 10.0, margin: 1.5 }, spin: [0.0; 2] }
    }
}

impl Orbit {
    fn turn(&mut self, yaw: f64, pitch: f64) {
        self.camera.yaw += yaw;
        self.camera.pitch = (self.camera.pitch + pitch).clamp(-60.0, 60.0);
    }

    fn zoom_by(&mut self, more: f64) {
        self.camera.margin = (self.camera.margin + more).clamp(0.6, 3.0);
    }

    /// Lets go of the view at a speed in degrees per second; a slow one stops at once.
    fn release(&mut self, spin: [f64; 2]) {
        self.spin = if spin.iter().any(|s| s.abs() > 0.6 * 60.0) { spin } else { [0.0; 2] };
    }

    /// Coasts on for a moment. True while it still moves.
    fn coast(&mut self, seconds: f64) -> bool {
        // The Vue viewer keeps 94% of the speed each 60th of a second.
        self.spin = self.spin.map(|s| s * 0.94_f64.powf(seconds * 60.0));
        if self.spin.iter().all(|s| s.abs() < 0.08 * 60.0) {
            self.spin = [0.0; 2];
            return false;
        }
        self.turn(self.spin[0] * seconds, self.spin[1] * seconds);
        true
    }
}

enum SkinChange {
    Preview,
    Save,
    Clear,
}

/// The open pack.
#[derive(Default)]
struct Open {
    place: Place,
    title: String,
    description: String,
    picture: Option<TextureHandle>,
    info: Option<Reply>,
    screens: Option<Reply>,
    has_screens: bool,

    /// What the player's textures were last asked for with. Null asks again.
    asked_with: Value,
    textures: Option<Reply>,
    building: Option<Receiver<Option<Player>>>,
    player: Option<Arc<Player>>,
    bounds: Option<(Stance, Option<Bounds>)>,

    skin_known: Option<Reply>,
    skin_saved: bool,
    previewing: bool,
    skin_change: Option<(SkinChange, Reply)>,

    /// The shown subpack's sky, or None for the pack's own.
    sub: Option<usize>,
    slider: usize,
    subpacks: Vec<(String, String)>,
    asked_subpacks: Option<Reply>,
    asked_sky: Option<Reply>,
    building_sky: Option<Receiver<Arc<Sky>>>,
    sky: Option<Arc<Sky>>,
    /// The pack has no sky at its top level, so a subpack's or plain daylight is needed.
    bare: bool,

    items: Items,
    confirm_until: f64,
    json_ui: bool,
}

impl Open {
    fn new(place: Place, outfit: &Outfit, cx: &Cx) -> Self {
        Self {
            title: place.pack.clone(),
            info: place.read(cx, "GetPackPreviewInfo", &[]),
            screens: place.read(cx, "PackHasUiScreens", &[]),
            skin_known: cx.call("HasPackSkin", json!([place.pack, place.base])),
            asked_subpacks: place.read(cx, "GetPackSkySubpacks", &[]),
            asked_sky: place.read(cx, "GetPackSkyTextures", &[]),
            sky: Some(viewer_sky::fallback()),
            items: Items::open(place.clone(), MATERIALS[outfit.material].0, cx),
            place,
            ..Default::default()
        }
    }

    fn ask_sky(&mut self, cx: &Cx) {
        self.building_sky = None;
        self.asked_sky = match self.sub {
            Some(i) => self.place.read(cx, "GetPackSkySubpackTextures", &[&self.subpacks[i].0]),
            None => self.place.read(cx, "GetPackSkyTextures", &[]),
        };
    }

    fn poll_sky(&mut self, cx: &mut Cx, faces: [Face; 6], full: bool) {
        if let Some(Ok(v)) = ready(&mut self.asked_subpacks) {
            let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
            self.subpacks = v.as_array().into_iter().flatten().map(|s| (text(s, "folderName"), text(s, "name"))).collect();
        }
        match ready(&mut self.asked_sky) {
            Some(Ok(v)) if viewer_sky::has_faces(&v) => {
                let cap = (!full).then_some(SMALL);
                self.building_sky = Some(background(&cx.ctx, move || viewer_sky::build(&v, &faces, cap)));
            }
            Some(_) => self.bare = self.sub.is_none(),
            None => {}
        }
        if self.bare && self.asked_subpacks.is_none() {
            self.bare = false;
            if !self.subpacks.is_empty() {
                self.sub = Some(0);
                self.ask_sky(cx);
            }
        }
        if let Some(sky) = done(&mut self.building_sky) {
            self.sky = Some(sky);
        }
    }

    fn poll(&mut self, cx: &mut Cx, outfit: &Outfit, model: usize, list: &mut List) {
        if let Some(Ok(v)) = ready(&mut self.info) {
            let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
            if !text("name").is_empty() {
                self.title = text("name");
            }
            self.description = text("description");
            self.picture = thumbnail(&text("iconURI"), 88).map(|i| load(&cx.ctx, &i));
        }
        if let Some(Ok(v)) = ready(&mut self.screens) {
            self.has_screens = v == true;
        }
        if let Some(Ok(v)) = ready(&mut self.skin_known) {
            self.skin_saved = v == true;
        }

        let want = json!({
            "pack": self.place.pack, "base": self.place.base, "model": MODELS[model].0, "elytra": outfit.elytra,
            "material": if outfit.material == 0 { "none" } else { MATERIALS[outfit.material].0 },
            "right": outfit.held(0), "left": outfit.held(1),
        });
        if self.textures.is_none() && self.building.is_none() && self.asked_with != want {
            self.textures = cx.call("GetPlayerTextures", json!([want]));
            self.asked_with = want;
        }
        if let Some(Ok(v)) = ready(&mut self.textures) {
            self.building = Some(background(&cx.ctx, move || Player::new(&v)));
        }
        if let Some(Some(player)) = done(&mut self.building) {
            (self.player, self.bounds) = (Some(Arc::new(player)), None);
        }

        if let Some(answer) = self.skin_change.as_ref().and_then(|c| c.1.take()) {
            let (change, _) = self.skin_change.take().unwrap();
            match (answer, change) {
                (Err(e), _) => cx.error(e),
                (_, SkinChange::Preview) => {
                    self.previewing = true;
                    self.asked_with = Value::Null;
                }
                (_, SkinChange::Save) => {
                    (self.previewing, self.skin_saved) = (false, true);
                    list.refresh(&self.place.pack);
                }
                (_, SkinChange::Clear) => {
                    (self.previewing, self.skin_saved) = (false, false);
                    self.asked_with = Value::Null;
                    list.refresh(&self.place.pack);
                }
            }
        }
        self.items.poll(cx);
    }

    fn change_skin(&mut self, cx: &mut Cx) {
        let Some(path) = pick(&["png"]) else { return };
        match std::fs::read(&path) {
            Ok(data) => {
                let args = json!([self.place.pack, self.place.base, to_data_uri("image/png", &data)]);
                self.skin_change = cx.call("PreviewPackSkin", args).map(|r| (SkinChange::Preview, r));
            }
            Err(e) => cx.error(format!("The skin could not be read: {e}")),
        }
    }

    fn bounds(&mut self, stance: &Stance) -> Option<Bounds> {
        if self.bounds.as_ref().is_none_or(|b| b.0 != *stance) {
            self.bounds = Some((stance.clone(), self.player.as_ref()?.bounds(stance, FPS)));
        }
        self.bounds.as_ref()?.1
    }
}

#[derive(Default)]
pub struct Page {
    list: List,
    gl: Gl,
    saves: Saves,
    open: Option<Open>,
    outfit: Outfit,
    model: usize,
    orbit: Orbit,
    full: bool,
    moved_at: f64,
    deleting: Option<Reply>,
    exporting: Option<Reply>,
    exporter: exporter::Page,
    /// Only while it is shown, as it holds the pack's and the vanilla UI files.
    stage: Option<jsonui::Page>,
    asked_debug: Option<Reply>,
    debug: bool,
    sky_debug: bool,
    faces: Option<[Face; 6]>,
}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        // A skin that is only being tried on is kept by the helper.
        cx.helper.hold.set(self.open.as_ref().is_some_and(|o| o.previewing));
        if cx.entered {
            self.list.reload(cx);
            self.asked_debug = cx.call("IsDebug", json!([]));
        }
        if let Some(Ok(v)) = ready(&mut self.asked_debug) {
            self.debug = v == true;
        }
        if let Some(pack) = cx.view_pack.take() {
            self.list.server = false;
            self.open(pack, cx);
        }
        self.poll(cx);
        let (opened, switched) = self.list.ui(ui, cx);
        if switched {
            self.close(cx);
        }
        if let Some(pack) = opened {
            self.open(pack, cx);
        }
        if self.full && self.open.is_some() {
            self.fullscreen(ui, cx);
        } else if self.open.is_some() {
            self.window(ui, cx);
        }
        if let Some(open) = &mut self.open {
            open.items.dialogs(ui, cx, &self.gl, &mut self.saves);
        }
        self.exporter.ui(ui, cx);
        self.gl.work(ui);
        if cx.go.is_some_and(|p| p != cx.page) {
            // Nothing is drawn while another page is open, so this is the last chance to free video memory.
            self.close(cx);
            self.gl.clear(ui);
            *self = Self::default();
        }
    }

    fn poll(&mut self, cx: &mut Cx) {
        self.list.poll(cx, &self.gl);
        self.saves.poll(cx);
        let refresh = cx.events.iter().any(|e| e.0 == "vanillaRenderReady");
        let faces = self.faces();
        if let Some(open) = &mut self.open {
            if refresh {
                // The picture may be showing a placeholder for a texture that has now arrived.
                open.asked_with = Value::Null;
            }
            open.poll(cx, &self.outfit, self.model, &mut self.list);
            open.poll_sky(cx, faces, self.full);
        }
        match ready(&mut self.deleting) {
            Some(Ok(_)) => {
                self.close(cx);
                self.list.reload(cx);
            }
            Some(Err(e)) => cx.error(e),
            None => {}
        }
        match ready(&mut self.exporting) {
            Some(Ok(v)) => {
                let written = v.as_array().map_or(0, Vec::len);
                let place = if written == 1 { v[0].as_str().unwrap_or_default() } else { "the output folder" };
                cx.popup(Kind::Success, "Exported", format!("Exported {written} server pack(s) to {place}"));
            }
            Some(Err(e)) => cx.popup(Kind::Error, "Export Failed", e),
            None => {}
        }
    }

    fn open(&mut self, pack: String, cx: &Cx) {
        self.outfit = Outfit::default();
        self.show(pack, cx);
    }

    /// Shows a pack in the outfit there is.
    fn show(&mut self, pack: String, cx: &Cx) {
        self.drop_preview(cx);
        self.stage = Default::default();
        let place = Place { pack, base: self.list.base().to_owned() };
        self.open = Some(Open::new(place, &self.outfit, cx));
    }

    fn drop_preview(&mut self, cx: &Cx) {
        if self.open.as_ref().is_some_and(|o| o.previewing || o.skin_change.is_some()) {
            drop(cx.call("ClearPreviewSkins", json!([])));
        }
    }

    fn close(&mut self, cx: &Cx) {
        self.drop_preview(cx);
        (self.open, self.full) = (None, false);
        self.orbit.spin = [0.0; 2];
        self.stage = Default::default();
    }

    /// Moves to the next or previous pack in the list.
    fn step(&mut self, by: isize, ui: &Ui, cx: &Cx) {
        let (now, names) = (ui.input(|i| i.time), self.list.names());
        let Some(open) = &self.open else { return };
        if names.is_empty() || now - self.moved_at < 0.5 {
            return;
        }
        self.moved_at = now;
        let at = names.iter().position(|n| *n == open.place.pack).unwrap_or(0) as isize;
        let next = names[(at + by).rem_euclid(names.len() as isize) as usize].clone();
        // The last player stays until the next one is there.
        let (player, ui) = (open.player.clone(), open.json_ui);
        self.show(next, cx);
        let open = self.open.as_mut().unwrap();
        (open.player, open.json_ui) = (player, ui);
    }

    fn window(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let screen = ui.ctx().content_rect();
        let wide = self.open.as_ref().unwrap().json_ui;
        if !wide {
            self.stage = None;
        }
        let width = if wide { (screen.width() * 0.95).min(1500.0) } else { (screen.width() * 0.9).min(600.0) } - 30.0;
        let height = screen.height() * 0.9 - 30.0;
        let frame = Frame::new().fill(t.surface).stroke(Stroke::new(2.0, t.ring)).corner_radius(6).inner_margin(15);
        let mut close = false;
        let modal = Modal::new(Id::unique("viewer")).backdrop_color(Color32::from_black_alpha(153)).frame(frame).show(ui.ctx(), |ui| {
            t.glass_behind(ui, 6);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 11.0;
            if wide {
                ui.set_height(height);
                close = self.head(ui, cx);
                let open = self.open.as_mut().unwrap();
                let stage = self.stage.get_or_insert_with(|| jsonui::Page::new(open.place.pack.clone()));
                stage.pack.clone_from(&open.place.pack);
                open.json_ui &= !stage.ui(ui, cx);
                return;
            }
            ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                ui.set_width(width);
                close = self.head(ui, cx);
                // The view gives up height until the controls and items fit, and the whole player stays in sight.
                let top = ui.cursor().top();
                let id = ui.scope_id().with("below");
                let below = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
                let tall = (height - (top - ui.min_rect().top()) - below - 4.0).clamp(236.0, 400.0);
                let (rect, _) = ui.allocate_exact_size(vec2(width, tall), Sense::hover());
                // In its own Ui, so what lies over the view does not move the controls below it.
                self.view(&mut ui.new_child(UiBuilder::new().max_rect(rect)), rect, cx);
                // The 3D view has square corners; this covers them.
                if !t.is_glass() {
                    ui.painter().rect_stroke(rect, 10, Stroke::new(4.3, t.surface), StrokeKind::Outside);
                }
                self.controls(ui, cx);
                self.open.as_mut().unwrap().items.ui(ui, cx);
                let used = ui.min_rect().bottom() - rect.bottom();
                if (used - below).abs() > 0.5 {
                    ui.data_mut(|d| d.insert_temp(id, used));
                    ui.ctx().request_repaint();
                }
            });
        });
        if close || modal.should_close() {
            self.close(cx);
        }
    }

    /// The pack's name and the window's buttons. Returns true to close.
    fn head(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let t = cx.look;
        let open = self.open.as_mut().unwrap();
        let now = ui.input(|i| i.time);
        let confirming = now < open.confirm_until;
        if confirming {
            ui.ctx().request_repaint_after_secs((open.confirm_until - now) as f32);
        }
        let json_name = if open.json_ui { "Back to texture viewer" } else { "Open UI renderer" };
        let danger = if confirming { (RED_SOFT, RED_SOFT, Color32::from_gray(26)) } else { plain(&t) };
        let mut buttons = vec![];
        if self.debug {
            buttons.push((icon::CLOUD_SUN, "Sky debug", lit(&t, self.sky_debug)));
        }
        if open.has_screens {
            buttons.push((icon::BARS_STAGGERED, json_name, lit(&t, open.json_ui)));
        }
        buttons.push((icon::EXPAND, "Fullscreen preview", plain(&t)));
        buttons.push((icon::FOLDER_OPEN, "Open pack folder", plain(&t)));
        if self.list.server {
            let glyph = if self.exporting.is_some() { icon::CIRCLE_NOTCH } else { icon::FILE_EXPORT };
            buttons.push((glyph, "Export all visible server packs", plain(&t)));
        } else {
            let (glyph, name) = if confirming { (icon::TRIANGLE_EXCLAMATION, "Click again to delete") } else { (icon::TRASH, "Delete pack") };
            buttons.push((glyph, name, danger));
        }
        buttons.push((CROSS, "Close", plain(&t)));

        let room = buttons.len() as f32 * 37.0;
        let row = ui.horizontal(|ui| {
            let left = ui.cursor().left();
            ui.set_min_height(44.0);
            ui.spacing_mut().item_spacing.x = 11.0;
            if let Some(p) = &open.picture {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                let all = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                ui.painter().add(epaint::RectShape::filled(rect, 8, Color32::WHITE).with_texture(p.id(), all));
                ui.painter().rect_stroke(rect, 8, Stroke::new(1.0, t.track), StrokeKind::Inside);
            }
            let width = ui.available_width() - room - 8.0;
            ui.allocate_ui_with_layout(vec2(width, 44.0), Layout::top_down(Align::Min).with_main_align(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut name = t.coded(&open.title, semi(15.0), t.text);
                name.sections.iter_mut().for_each(|s| s.format.font_id = semi(15.0));
                ui.add(Label::new(name).wrap());
                if !open.description.is_empty() {
                    ui.add(Label::new(t.coded(&open.description, FontId::proportional(10.5), t.muted)).wrap());
                }
            });
            left
        });
        let right = row.inner + ui.available_width();
        let mid = row.response.rect.center().y;
        let mut clicked = None;
        let count = buttons.len();
        for (i, (glyph, name, paint)) in buttons.into_iter().enumerate() {
            let rect = Rect::from_center_size(pos2(right - (count - i) as f32 * 37.0 + 21.0, mid), Vec2::splat(32.0));
            if icon_button(ui, rect, glyph, name, paint).clicked() {
                clicked = Some(name);
            }
        }
        match clicked {
            Some("Sky debug") => self.sky_debug = !self.sky_debug,
            Some("Back to texture viewer" | "Open UI renderer") => open.json_ui = !open.json_ui,
            Some("Fullscreen preview") => self.set_full(true, cx),
            Some("Open pack folder") => {
                let path = PathBuf::from(self.list.path()).join(&open.place.pack);
                drop(cx.call("OpenFolder", json!([path.to_string_lossy()])));
            }
            Some("Export all visible server packs") if self.exporting.is_none() => {
                self.exporting = cx.call("ExportCachePacks", json!([self.list.names(), self.list.path()]));
            }
            Some("Delete pack") => open.confirm_until = now + 3.0,
            Some("Click again to delete") if self.deleting.is_none() => {
                open.confirm_until = 0.0;
                self.deleting = cx.call("DeleteInstalledPack", json!([open.place.pack]));
            }
            Some("Close") => return true,
            _ => {}
        }
        false
    }

    fn set_full(&mut self, full: bool, cx: &Cx) {
        self.full = full;
        self.orbit.spin = [0.0; 2];
        // Fullscreen shows the sky at its own size.
        self.open.as_mut().unwrap().ask_sky(cx);
    }

    /// The 3D view: the sky, the player, and what lies over them.
    fn view(&mut self, ui: &mut Ui, rect: Rect, cx: &mut Cx) {
        let area = ui.interact(rect, ui.scope_id().with("3d"), Sense::click_and_drag());
        area.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Player preview"));
        let area = area.on_hover_and_drag_cursor(if ui.input(|i| i.pointer.any_down()) { CursorIcon::Grabbing } else { CursorIcon::Grab });
        if area.drag_started() || area.is_pointer_button_down_on() {
            self.orbit.spin = [0.0; 2];
        }
        if let Some(touch) = ui.input(|i| i.multi_touch()) {
            self.orbit.camera.margin = (self.orbit.camera.margin / touch.zoom_delta as f64).clamp(0.6, 3.0);
        } else if area.dragged() {
            let by = area.drag_delta();
            self.orbit.turn(-by.x as f64 * 0.3, by.y as f64 * 0.3);
        } else if area.drag_stopped() {
            let speed = ui.input(|i| i.pointer.velocity());
            self.orbit.release([-speed.x as f64 * 0.3, speed.y as f64 * 0.3]);
        }
        if area.contains_pointer() {
            let wheel: f32 = ui.input(|i| i.events.iter().map(|e| match e {
                // A browser reports 100 pixels for one notch.
                Event::MouseWheel { unit: MouseWheelUnit::Line, delta, .. } => delta.y * 100.0,
                Event::MouseWheel { unit: MouseWheelUnit::Point, delta, .. } => delta.y,
                _ => 0.0,
            }).sum());
            self.orbit.zoom_by(-wheel as f64 * 0.0015);
            // The panel around it must not scroll too.
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
        if self.orbit.spin != [0.0; 2] && self.orbit.coast(ui.input(|i| i.stable_dt.min(0.1)) as f64) {
            ui.ctx().request_repaint();
        }

        ui.painter().rect_filled(rect, 0, Color32::from_rgb(0x1a, 0x3a, 0x6a));
        let open = self.open.as_mut().unwrap();
        let (camera, stance) = (self.orbit.camera, self.outfit.stance());
        let mut time = 0.0;
        if !stance.animation.is_empty() {
            let frame = ((ui.input(|i| i.time) - self.outfit.started) * FPS) as u32 % frame_count(&stance.animation, FPS);
            time = frame as f64 / FPS;
            // Faster screens would only draw the same step again.
            ui.ctx().request_repaint_after_secs(1.0 / FPS as f32);
        }
        let size = (rect.size().min_elem() * ui.pixels_per_point()).round().clamp(64.0, 2048.0) as u32;
        let bounds = open.bounds(&stance);
        let scene = bounds.zip(open.player.as_ref()).map(|(b, p)| p.scene(&stance, time, camera, b, size));
        self.gl.paint(ui, rect, open.sky.clone().map(|s| (s, camera)), scene);
        if let Some(e) = self.gl.failed() {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, format!("The 3D view could not start: {e}"), FontId::proportional(12.0), PALE);
        }

        if open.asked_sky.is_some() || open.building_sky.is_some() {
            let pill = Rect::from_center_size(rect.center_top() + vec2(0.0, 21.0), vec2(116.0, 25.0));
            ui.painter().rect_filled(pill, 12, Color32::from_black_alpha(140));
            ui.put(Rect::from_center_size(pill.left_center() + vec2(17.0, 0.0), Vec2::splat(12.0)), Spinner::new().size(12.0).color(PALE));
            ui.painter().text(pill.left_center() + vec2(29.0, 0.0), Align2::LEFT_CENTER, "Loading sky…", FontId::proportional(11.25), PALE);
        }
        let mut step = 0;
        let glass = (Color32::from_rgba_unmultiplied(10, 10, 18, 140), Color32::from_white_alpha(46), PALE);
        for (x, glyph, name, by) in [(rect.left() + 29.0, icon::CHEVRON_LEFT, "Previous pack", -1), (rect.right() - 29.0, icon::CHEVRON_RIGHT, "Next pack", 1)] {
            if icon_button(ui, Rect::from_center_size(pos2(x, rect.center().y), vec2(40.0, 56.0)), glyph, name, glass).clicked() {
                step = by;
            }
        }
        self.subpack_bar(ui, rect, cx);
        if self.debug && self.sky_debug && !self.full {
            self.sky_panel(ui, rect, cx);
        }
        if step != 0 {
            self.step(step, ui, cx);
        }
    }

    fn subpack_bar(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx) {
        let t = cx.look;
        let open = self.open.as_mut().unwrap();
        let Some((_, name)) = open.subpacks.get(open.slider) else { return };
        let bar = if self.full {
            Rect::from_min_size(rect.right_top() + vec2(-311.0, 11.0), vec2(300.0, 54.0))
        } else {
            Rect::from_min_max(rect.left_bottom() + vec2(7.5, -61.5), rect.right_bottom() - vec2(7.5, 7.5))
        };
        ui.painter().rect(bar, 12, VEIL, Stroke::new(1.0, t.line), StrokeKind::Inside);
        // Clicks on the bar must not turn the camera.
        ui.interact(bar, ui.scope_id().with("sky bar"), Sense::click_and_drag());
        let top = bar.top() + 16.0;
        ui.painter().text(pos2(bar.left() + 18.0, top), Align2::CENTER_CENTER, icon::CLOUD_SUN, FontId::proportional(13.0), t.accent_light);
        spaced(ui, pos2(bar.left() + 30.0, top), "SUBPACKS", semi(10.5), PALE, 0.2);
        // Codes are drawn in the colours meant for a dark background.
        let mut night = t;
        night.dark = true;
        let mut job = night.coded(name, semi(10.8), t.accent_light);
        job.wrap = text::TextWrapping::truncate_at_width(bar.width() - 120.0);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(pos2(bar.right() - 11.0 - galley.size().x, top - galley.size().y / 2.0), galley, t.accent_light);
        let (last, mut now) = (open.subpacks.len() - 1, open.slider);
        let track = Rect::from_min_max(pos2(bar.left() + 11.0, bar.bottom() - 27.0), pos2(bar.right() - 11.0, bar.bottom() - 7.0));
        let moved = ui.scope_builder(UiBuilder::new().max_rect(track), |ui| {
            ui.spacing_mut().slider_width = track.width();
            let r = ui.add_enabled(last > 0, Slider::new(&mut now, 0..=last).show_value(false));
            r.widget_info(|| WidgetInfo::slider(true, now as f64, "Sky subpack"));
            r.changed()
        }).inner;
        if moved && now != open.slider {
            (open.slider, open.sub) = (now, Some(now));
            open.ask_sky(cx);
        }
    }

    // ---- adjusting how sky faces are turned, shown only in debug builds ----

    fn faces_file() -> PathBuf {
        crate::settings::data_dir().join("Settings").join("sky-debug.json")
    }

    fn faces(&mut self) -> [Face; 6] {
        if !self.debug {
            return FACES;
        }
        *self.faces.get_or_insert_with(|| {
            let saved: Value = std::fs::read(Self::faces_file()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
            read_faces(&saved)
        })
    }

    fn sky_panel(&mut self, ui: &mut Ui, rect: Rect, cx: &mut Cx) {
        let t = cx.look;
        let before = self.faces();
        let mut faces = before;
        let panel = Rect::from_min_size(rect.right_top() + vec2(-228.0, 8.0), vec2(220.0, 200.0));
        ui.painter().rect(panel, 8, Color32::from_rgba_unmultiplied(12, 12, 20, 235), Stroke::new(1.0, Color32::from_white_alpha(25)), StrokeKind::Inside);
        ui.interact(panel, ui.scope_id().with("sky panel"), Sense::click_and_drag());
        ui.painter().text(panel.min + vec2(10.0, 18.0), Align2::LEFT_CENTER, format!("{} Sky Cubemap", icon::CLOUD_SUN), semi(10.5), PALE);
        let small = |i: f32| Rect::from_min_size(panel.right_top() + vec2(-8.0 - 25.0 * i, 7.0), Vec2::splat(22.0));
        let paint = (Color32::TRANSPARENT, Color32::from_white_alpha(25), PALE);
        if icon_button(ui, small(2.0), icon::COPY, "Copy config", paint).clicked() {
            ui.ctx().copy_text(serde_json::to_string_pretty(&write_faces(&faces)).unwrap_or_default());
        }
        if icon_button(ui, small(1.0), icon::ROTATE_LEFT, "Reset defaults", paint).clicked() {
            faces = FACES;
        }
        for (i, (face, side)) in faces.iter_mut().zip(["-X", "+Z", "+X", "-Z", "+Y", "-Y"]).enumerate() {
            let row = Rect::from_min_size(panel.min + vec2(8.0, 36.0 + 26.0 * i as f32), vec2(204.0, 24.0));
            ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.add_sized(vec2(98.0, 20.0), Label::new(RichText::new(format!("cubemap_{i} ({side})")).monospace().size(9.0).color(PALE)));
                ComboBox::from_id_salt(("turn", i)).width(48.0).selected_text(format!("{}°", face.turn)).show_ui(ui, |ui| {
                    for turn in [0, 90, 180, 270] {
                        ui.selectable_value(&mut face.turn, turn, format!("{turn}°"));
                    }
                });
                let color = if face.flip { t.accent_light } else { t.muted };
                let r = ui.add(Button::new(RichText::new(icon::LEFT_RIGHT).size(12.0).color(color)).frame(false)).on_hover_text("Flip horizontal");
                r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, face.flip, format!("Flip cubemap_{i}")));
                if r.clicked() {
                    face.flip = !face.flip;
                }
            });
        }
        if faces != before {
            self.faces = Some(faces);
            if let Err(e) = std::fs::write(Self::faces_file(), write_faces(&faces).to_string()) {
                cx.error(format!("The sky settings could not be saved: {e}"));
            }
            self.open.as_mut().unwrap().ask_sky(cx);
        }
    }

    // ---- the controls under the view ----

    fn hand_choice(&self, hand: usize, empty: &str, width: f32) -> (Part<'_>, Act) {
        let mut options = vec![(String::new(), empty.to_owned())];
        options.extend(TOOLS.iter().chain(&FOOD).map(|i| (i.to_string(), title_case(i))));
        (Part::Select { width, now: &self.outfit.hands[hand], options, name: ["Right hand", "Left hand"][hand] }, Act::Hand(hand))
    }

    fn motion_choice(&self) -> (Part<'_>, Act) {
        let mut options = vec![(String::new(), "Still".to_owned())];
        options.extend(animations().into_iter().map(|a| {
            let name = title_case(a.strip_prefix("animation.player.").unwrap_or(&a));
            (a, name)
        }));
        (Part::Select { width: 113.0, now: &self.outfit.animation, options, name: "Animation" }, Act::Animate)
    }

    fn controls(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let (o, open) = (&self.outfit, self.open.as_ref().unwrap());
        let line = || (Part::Line, Act::Nothing);
        let with = |glyph: &str, text: &str| format!("{glyph} {text}");
        let mut parts: Vec<(Part, Act)> = MATERIALS.iter().enumerate().map(|(i, m)| (choice_button(m.1, o.material == i, ""), Act::Material(i))).collect();
        parts.push(line());
        parts.push((choice_button(with(icon::FEATHER, "Elytra"), o.elytra, "Wings in place of the chestplate"), Act::Elytra));
        parts.push((choice_button(with(icon::SHIRT, "Gear"), o.gear_only, "Hide the skin and show only armor, wings and items"), Act::Gear));
        parts.push(line());
        parts.extend(MODELS.iter().enumerate().map(|(i, m)| (choice_button(with(m.2, m.1), self.model == i, ""), Act::Model(i))));
        parts.push(line());
        parts.push((Part::Label(icon::FILM.into()), Act::Nothing));
        parts.push(self.motion_choice());
        parts.push(line());
        parts.push((choice_button(with(icon::IMAGE, "PNG"), false, "Save a high-resolution PNG"), Act::Png));
        parts.push((Part::Button { text: with(icon::FILM, "GIF"), on: false, enabled: !o.animation.is_empty(), tip: "Save the current animation as a GIF" }, Act::Gif));
        parts.push(line());
        parts.push((choice_button(with(icon::USER_PEN, "Change Skin"), false, ""), Act::Skin));
        if open.previewing {
            parts.push((choice_button(with(icon::FLOPPY_DISK, "Save Skin"), false, "Keep this skin for this pack"), Act::SaveSkin));
        }
        if open.previewing || open.skin_saved {
            parts.push((choice_button(with(icon::ROTATE_LEFT, "Pack Skin"), false, "Show the pack's own skin again"), Act::PackSkin));
        }
        parts.push((choice_button(with(icon::ROTATE, "Reload"), false, "Reload this pack from disk"), Act::Reload));
        if !self.list.server {
            parts.push(line());
            parts.push((choice_button(with(icon::FILE_EXPORT, "Export .mcpack"), false, "Export this pack as a .mcpack file"), Act::Export));
        }
        let tune = "Fine-tune where the item sits";
        let hands = [
            (Part::Label(with(icon::HAND, "Right")), Act::Nothing),
            self.hand_choice(0, "Empty", 109.0),
            (choice_button(icon::SLIDERS, o.tuning[0], tune), Act::Tune(0)),
            (Part::Label(with(icon::HAND, "Left")), Act::Nothing),
            self.hand_choice(1, "Empty", 109.0),
            (choice_button(icon::SLIDERS, o.tuning[1], tune), Act::Tune(1)),
        ];
        let used = ui.push_id("wear", |ui| flow(ui, &t, &parts)).inner;
        ui.add_space(5.8);
        let held = ui.push_id("hold", |ui| flow(ui, &t, &hands)).inner;
        for (act, value) in used.into_iter().chain(held) {
            self.act(act, value, ui, cx);
        }
        for hand in 0..2 {
            if self.outfit.tuning[hand] {
                ui.push_id(("tune", hand), |ui| tune_panel(ui, &t, ["Right hand placement", "Left hand placement"][hand], &mut self.outfit.adjust[hand]));
            }
        }
    }

    fn act(&mut self, act: Act, value: String, ui: &Ui, cx: &mut Cx) {
        let o = &mut self.outfit;
        let open = self.open.as_mut().unwrap();
        match act {
            Act::Nothing => {}
            Act::Material(i) => {
                o.material = i;
                o.elytra &= i != 0;
            }
            Act::Elytra => o.elytra = !o.elytra,
            Act::Gear => o.gear_only = !o.gear_only,
            Act::Model(i) => self.model = i,
            Act::Animate => (o.animation, o.started) = (value, ui.input(|i| i.time)),
            Act::Hand(i) => o.hands[i] = value,
            Act::Tune(i) => o.tuning[i] = !o.tuning[i],
            Act::Png | Act::Gif => self.save(matches!(act, Act::Gif), ui),
            Act::Skin => open.change_skin(cx),
            Act::SaveSkin | Act::PackSkin => {
                let (method, change) = if matches!(act, Act::SaveSkin) { ("SavePackSkin", SkinChange::Save) } else { ("ClearPackSkin", SkinChange::Clear) };
                self.open.as_mut().unwrap().skin_change = cx.call(method, json!([open.place.pack, open.place.base])).map(|r| (change, r));
            }
            Act::Reload => {
                let (player, previewing) = (open.player.take(), open.previewing);
                *open = Open::new(open.place.clone(), o, cx);
                (open.player, open.previewing) = (player, previewing);
            }
            Act::Export => self.exporter.show = true,
        }
    }

    /// Saves the pose as a picture, or the animation as a GIF, seen as it is now.
    fn save(&mut self, gif: bool, ui: &Ui) {
        let (o, open) = (&self.outfit, self.open.as_ref().unwrap());
        let Some(player) = open.player.clone() else { return };
        let mut stance = o.stance();
        let motion = if stance.animation.is_empty() { "pose" } else { stance.animation.rsplit('.').next().unwrap() };
        let name = format!("{}-{}-{motion}.{}", safe_name(&open.place.pack), MATERIALS[o.material].0, if gif { "gif" } else { "png" });
        if !gif {
            stance.animation.clear();
        }
        let (camera, size, frames) = (self.orbit.camera, if gif { 512 } else { 1024 }, frame_count(&stance.animation, GIF_FPS));
        let (mut frame, mut bounds) = (0, None);
        self.saves.save(ui.ctx(), &self.gl, &name, gif.then_some(GIF_FPS), move || {
            frame += 1;
            let bounds = *bounds.get_or_insert_with(|| player.bounds(&stance, GIF_FPS));
            (frame <= frames).then(|| Some(player.scene(&stance, (frame - 1) as f64 / GIF_FPS, camera, bounds?, size)))?
        });
    }

    fn fullscreen(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        let screen = ui.ctx().content_rect();
        let bar_id = Id::unique("viewer-full-bar");
        let bar = ui.data(|d| d.get_temp::<f32>(bar_id)).unwrap_or(52.0);
        let mut close = false;
        let modal = Modal::new(Id::unique("viewer-full")).backdrop_color(Color32::BLACK).frame(Frame::NONE).show(ui.ctx(), |ui| {
            ui.set_min_size(screen.size());
            self.view(ui, screen.with_max_y(screen.bottom() - bar), cx);
            let below = screen.with_min_y(screen.bottom() - bar);
            ui.painter().rect_filled(below, 0, Color32::from_rgb(8, 8, 16));
            ui.painter().hline(below.x_range(), below.top(), Stroke::new(1.0, t.line));

            let o = &self.outfit;
            let line = || (Part::Line, Act::Nothing);
            let mut parts: Vec<(Part, Act)> = MATERIALS.iter().enumerate().map(|(i, m)| (choice_button(m.1, o.material == i, ""), Act::Material(i))).collect();
            parts.push(line());
            parts.push((choice_button(icon::FEATHER, o.elytra, "Elytra"), Act::Elytra));
            parts.push((choice_button(icon::SHIRT, o.gear_only, "Gear only"), Act::Gear));
            parts.push(line());
            parts.extend(MODELS.iter().enumerate().map(|(i, m)| (choice_button(m.2, self.model == i, m.1), Act::Model(i))));
            parts.push(line());
            parts.push(self.hand_choice(0, "Right: empty", 110.0));
            parts.push(self.hand_choice(1, "Left: empty", 110.0));
            parts.push(line());
            parts.push(self.motion_choice());
            parts.push(line());
            parts.push((choice_button(icon::IMAGE, false, "Save PNG"), Act::Png));
            parts.push((Part::Button { text: icon::FILM.into(), on: false, enabled: !o.animation.is_empty(), tip: "Save GIF" }, Act::Gif));
            parts.push((choice_button(icon::USER_PEN, false, "Change Skin"), Act::Skin));
            parts.push((choice_button(icon::ROTATE, false, "Reload this pack from disk"), Act::Reload));
            let inside = below.shrink2(vec2(60.0, 9.0));
            let used = ui.scope_builder(UiBuilder::new().max_rect(inside), |ui| flow(ui, &t, &parts));
            let need = used.response.rect.height() + 18.0;
            if (need - bar).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(bar_id, need));
                ui.ctx().request_repaint();
            }
            if let Some((act, value)) = used.inner {
                self.act(act, value, ui, cx);
            }
            let red = Color32::from_rgb(0xe7, 0x4c, 0x3c);
            let at = Rect::from_center_size(below.right_center() - vec2(32.0, 0.0), Vec2::splat(38.0));
            close = icon_button(ui, at, CROSS, "Close (Esc)", (red.gamma_multiply(0.8), red, Color32::WHITE)).clicked();
        });
        // Arrow keys belong to a slider or menu that has the focus.
        if modal.is_top_modal && !modal.any_popup_open && ui.memory(|m| m.focused().is_none()) {
            let (left, right) = ui.input(|i| (i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight)));
            if left || right {
                self.step(if left { -1 } else { 1 }, ui, cx);
            }
        }
        if close || modal.should_close() {
            self.set_full(false, cx);
        }
    }
}

fn read_faces(v: &Value) -> [Face; 6] {
    std::array::from_fn(|i| {
        let (saved, default) = (&v[i.to_string()], FACES[i]);
        Face {
            turn: saved["rotation"].as_u64().map_or(default.turn, |t| t as u16),
            flip: saved["flipH"].as_bool().unwrap_or(default.flip),
        }
    })
}

fn write_faces(faces: &[Face; 6]) -> Value {
    faces.iter().enumerate().map(|(i, f)| (i.to_string(), json!({ "rotation": f.turn, "flipH": f.flip }))).collect::<serde_json::Map<_, _>>().into()
}

fn tune_panel(ui: &mut Ui, t: &Look, title: &str, a: &mut Adjust) {
    Frame::new().fill(t.hover).stroke(Stroke::new(1.0, t.line)).corner_radius(10).inner_margin(Margin::symmetric(11, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.vertical_centered(|ui| heading(ui, title, 10.8, t.muted));
        let [x, y, z] = &mut a.offset;
        let [rx, ry, rz] = &mut a.rotation;
        let mut rows = [
            ("X", x, 4.0, 0.05), ("Y", y, 4.0, 0.05), ("Z", z, 4.0, 0.05),
            ("RX", rx, 180.0, 1.0), ("RY", ry, 180.0, 1.0), ("RZ", rz, 180.0, 1.0),
            ("Size", &mut a.scale, 3.0, 0.05),
        ];
        let mut reset = false;
        let room = ui.available_width();
        for row in rows.chunks_mut(3) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.spacing_mut().slider_width = 110.0;
                ui.add_space((room - 3.0 * 155.0) / 2.0);
                let last = row.len() == 1;
                for (name, value, max, step) in row {
                    let (rect, _) = ui.allocate_exact_size(vec2(28.0, 18.0), Sense::hover());
                    ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, *name, FontId::proportional(10.5), t.muted);
                    let min = if *name == "Size" { 0.1 } else { -*max };
                    let r = ui.add(Slider::new(*value, min..=*max).step_by(*step).show_value(false));
                    r.widget_info(|| WidgetInfo::slider(true, **value, format!("{title}: {name}")));
                    ui.add_space(2.0);
                }
                reset = last && button(ui, t, "Reset", false).clicked();
            });
        }
        if reset {
            *a = Adjust::default();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_turns_zooms_and_coasts_within_limits() {
        let mut o = Orbit::default();
        o.turn(-30.0, 100.0);
        assert_eq!((o.camera.yaw, o.camera.pitch), (-30.0, 60.0));
        o.zoom_by(-9.0);
        assert_eq!(o.camera.margin, 0.6);
        o.release([20.0, 0.0]);
        assert!(!o.coast(0.016), "a slow release stops at once");
        o.release([-300.0, 0.0]);
        let mut frames = 0;
        while o.coast(1.0 / 60.0) {
            frames += 1;
        }
        assert!((60..75).contains(&frames), "{frames}");
        assert!(o.camera.yaw < -90.0);
    }

    #[test]
    fn tools_follow_the_armor_and_food_does_not() {
        let mut o = Outfit { hands: ["sword".into(), "golden_apple".into()], ..Default::default() };
        for (material, tool) in [(0, "diamond_sword"), (1, "stone_sword"), (2, "stone_sword"), (4, "gold_sword"), (6, "netherite_sword")] {
            o.material = material;
            assert_eq!((o.held(0).as_str(), o.held(1).as_str()), (tool, "golden_apple"));
        }
        o.hands[0].clear();
        assert_eq!(o.held(0), "");
    }

    #[test]
    fn sky_faces_survive_saving() {
        let mut faces = FACES;
        faces[3] = Face { turn: 180, flip: true };
        assert_eq!(read_faces(&write_faces(&faces)), faces);
        assert_eq!(read_faces(&json!({ "4": { "flipH": true } }))[4], Face { turn: 90, flip: true });
    }
}

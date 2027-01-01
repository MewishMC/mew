//! The Pack Viewer's list of installed and server packs.
use super::{viewer_gl::Gl, viewer_model::{Camera, Player, Stance}};
use crate::{icon, backend::*, cx::*, look::*};
use eframe::egui::*;
use image::{ImageFormat, RgbaImage, imageops};
use serde_json::{Value, json};
use std::{cmp::Ordering, io::Cursor, sync::mpsc::{Receiver, channel}};

const ALL: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };
/// How many player pictures are asked for at once.
const BATCH: usize = 16;

/// Runs slow work off the UI thread.
pub fn background<T: Send + 'static>(ctx: &Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let ((tx, rx), ctx) = (channel(), ctx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

/// Takes a background result out of its slot when it is there.
pub fn done<T>(slot: &mut Option<Receiver<T>>) -> Option<T> {
    let value = slot.as_ref()?.try_recv().ok()?;
    *slot = None;
    Some(value)
}

/// A small picture, kept compressed and turned into a texture only while it is on screen.
pub struct Picture {
    png: Vec<u8>,
    texture: Option<TextureHandle>,
}

impl Picture {
    fn new(img: &RgbaImage) -> Option<Self> {
        let mut png = Cursor::new(vec![]);
        img.write_to(&mut png, ImageFormat::Png).ok()?;
        Some(Self { png: png.into_inner(), texture: None })
    }

    fn texture(&mut self, ctx: &Context) -> Option<TextureId> {
        if self.texture.is_none() {
            let img = image::load_from_memory(&self.png).ok()?.into_rgba8();
            self.texture = Some(load(ctx, &img));
        }
        self.texture.as_ref().map(|t| t.id())
    }
}

pub fn load(ctx: &Context, img: &RgbaImage) -> TextureHandle {
    let size = [img.width() as usize, img.height() as usize];
    ctx.load_texture("viewer", ColorImage::from_rgba_unmultiplied(size, img), TextureOptions::NEAREST)
}

/// Shrinks a data URI's picture to a square, as the Vue viewer does so big icons cost no memory.
pub fn thumbnail(uri: &str, size: u32) -> Option<RgbaImage> {
    let img = image::load_from_memory(&data_uri(uri)?).ok()?.into_rgba8();
    Some(imageops::resize(&img, size, size, imageops::FilterType::Nearest))
}

enum Skin {
    Unknown,
    Asked,
    Missing,
    Ready(Picture),
}

pub struct Pack {
    pub name: String,
    pub description: String,
    pub folder: String,
    size: u64,
    modified: String,
    icon: Option<Picture>,
    skin: Skin,
    /// The card's height at one width.
    height: (f32, f32),
}

impl Pack {
    fn new(v: &Value) -> Self {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        Self {
            name: text("name"), description: text("description"), folder: text("dirName"), modified: text("modTime"),
            size: v["size"].as_u64().unwrap_or(0),
            icon: thumbnail(v["iconURI"].as_str().unwrap_or_default(), 64).and_then(|i| Picture::new(&i)),
            skin: Skin::Unknown, height: (0.0, 0.0),
        }
    }

    fn matches(&self, query: &str) -> bool {
        [&self.name, &self.description, &self.folder].iter().any(|s| s.to_lowercase().contains(query))
    }
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Sort {
    #[default]
    Name,
    Date,
    Size,
}

/// Compares names much as a browser's localeCompare does: signs, then digits, then letters, whatever their case.
fn by_locale(a: &str, b: &str) -> Ordering {
    let key = |s: &str| s.chars().map(|c| (c.is_alphanumeric() as u8 + c.is_alphabetic() as u8, c.to_lowercase().next())).collect::<Vec<_>>();
    // Lower case comes first when nothing else differs.
    key(a).cmp(&key(b)).then_with(|| b.cmp(a))
}

/// The packs to show, in order. A search keeps the order of the folder, as in the Vue viewer.
fn arrange(packs: &[Pack], query: &str, sort: Sort) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut out: Vec<usize> = (0..packs.len()).filter(|i| query.is_empty() || packs[*i].matches(&query)).collect();
    if query.is_empty() {
        out.sort_by(|a, b| {
            let (a, b) = (&packs[*a], &packs[*b]);
            match sort {
                Sort::Name => by_locale(&a.name, &b.name),
                Sort::Date => b.modified.cmp(&a.modified),
                Sort::Size => b.size.cmp(&a.size),
            }
        });
    }
    out
}

pub fn format_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

#[derive(Default)]
struct Source {
    packs: Vec<Pack>,
    path: String,
    asked: Option<Reply>,
    reading: Option<Receiver<Vec<Pack>>>,
}

impl Source {
    fn poll(&mut self, cx: &mut Cx) {
        match ready(&mut self.asked) {
            Some(Ok(v)) => self.reading = Some(background(&cx.ctx, move || v.as_array().into_iter().flatten().map(Pack::new).collect())),
            Some(Err(e)) => cx.error(e),
            None => {}
        }
        if let Some(packs) = done(&mut self.reading) {
            self.packs = packs;
        }
    }

    fn busy(&self) -> bool {
        self.asked.is_some() || self.reading.is_some()
    }
}

/// Player pictures on their way to the cards: asked for, then built, then drawn.
#[derive(Default)]
struct Portraits {
    server: bool,
    names: Vec<String>,
    asked: Option<Reply>,
    building: Option<Receiver<Vec<(String, Player)>>>,
    drawing: Vec<(String, Receiver<RgbaImage>)>,
}

#[derive(Default)]
pub struct List {
    /// Installed packs, then server packs.
    sources: [Source; 2],
    pub server: bool,
    installed: Option<Reply>,
    cache: Option<Reply>,
    query: String,
    sort: Sort,
    portraits: Portraits,
}

impl List {
    pub fn reload(&mut self, cx: &Cx) {
        self.sources[0].asked = cx.call("GetPackListWithInfo", json!([]));
        self.installed = cx.call("GetInstalledPacks", json!([]));
        self.cache = cx.call("GetPackCache", json!([]));
        self.portraits = Default::default();
    }

    /// The folder the shown packs are in, and the `base` the helper wants for them: empty for installed packs.
    pub fn path(&self) -> &str {
        &self.sources[self.server as usize].path
    }

    pub fn base(&self) -> &str {
        if self.server { self.path() } else { "" }
    }

    pub fn names(&self) -> Vec<String> {
        let packs = &self.sources[self.server as usize].packs;
        arrange(packs, &self.query, self.sort).into_iter().map(|i| packs[i].folder.clone()).collect()
    }

    /// Draws a pack's picture again after its skin changed.
    pub fn refresh(&mut self, folder: &str) {
        if let Some(p) = self.sources[self.server as usize].packs.iter_mut().find(|p| p.folder == folder) {
            p.skin = Skin::Unknown;
        }
    }

    pub fn poll(&mut self, cx: &mut Cx, gl: &Gl) {
        if let Some(Ok(v)) = ready(&mut self.installed) {
            self.sources[0].path = v["path"].as_str().unwrap_or_default().into();
        }
        if let Some(Ok(v)) = ready(&mut self.cache) {
            let s = &mut self.sources[1];
            s.path = v[0]["path"].as_str().filter(|_| v[0]["found"] == true).unwrap_or_default().into();
            if s.path.is_empty() {
                s.packs.clear();
            } else {
                s.asked = cx.call("GetPackCacheList", json!([s.path]));
            }
        }
        self.sources.iter_mut().for_each(|s| s.poll(cx));
        self.poll_portraits(cx, gl);
    }

    fn poll_portraits(&mut self, cx: &Cx, gl: &Gl) {
        let p = &mut self.portraits;
        let packs = &mut self.sources[p.server as usize].packs;
        let mut set = |name: &str, skin: Skin| {
            if let Some(pack) = packs.iter_mut().find(|p| p.folder == name) {
                pack.skin = skin;
            }
        };
        match ready(&mut p.asked) {
            Some(Ok(v)) => {
                p.names.iter().filter(|n| v.get(n.as_str()).is_none()).for_each(|n| set(n, Skin::Missing));
                let names = std::mem::take(&mut p.names);
                p.building = Some(background(&cx.ctx, move || {
                    names.into_iter().filter_map(|n| Player::new(v.get(&n)?).map(|p| (n, p))).collect()
                }));
            }
            Some(Err(_)) => p.names.drain(..).for_each(|n| set(&n, Skin::Missing)),
            None => {}
        }
        let size = (64.0 * cx.ctx.pixels_per_point()).round() as u32;
        for (name, player) in done(&mut p.building).into_iter().flatten() {
            let mut once = Some(player);
            let picture = gl.render(move || {
                let (player, stance) = (once.take()?, Stance::default());
                Some(player.scene(&stance, 0.0, Camera::iso(1.6), player.bounds(&stance, 1.0)?, size))
            });
            p.drawing.push((name, picture));
        }
        p.drawing.retain(|(name, picture)| match picture.try_recv() {
            Ok(img) => {
                set(name, Picture::new(&img).map_or(Skin::Missing, Skin::Ready));
                false
            }
            Err(e) => e == std::sync::mpsc::TryRecvError::Empty,
        });
    }

    /// Asks for the pictures of cards that are on screen and have none yet.
    fn ask_portraits(&mut self, cx: &Cx) {
        let p = &mut self.portraits;
        if p.asked.is_some() || p.building.is_some() || !p.drawing.is_empty() {
            return;
        }
        let source = &mut self.sources[self.server as usize];
        let wanted = source.packs.iter_mut().filter(|p| matches!(p.skin, Skin::Asked)).take(BATCH);
        p.names = wanted.map(|p| p.folder.clone()).collect();
        if !p.names.is_empty() {
            p.server = self.server;
            p.asked = cx.call("GetPackThumbnailTextures", json!([p.names, if self.server { &source.path } else { "" }]));
        }
    }

    /// Returns the folder of the pack that was opened, and whether the kind of packs was switched.
    pub fn ui(&mut self, ui: &mut Ui, cx: &Cx) -> (Option<String>, bool) {
        let t = cx.look;
        let (mut opened, mut switched) = (None, false);
        let source = &mut self.sources[self.server as usize];
        let shown = arrange(&source.packs, &self.query, self.sort);
        let room = whole(ui);
        let width = room.width().min(1180.0);
        let area = Rect::from_center_size(room.center(), vec2(width, room.height()));
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| panel(ui, &t, width, Margin::ZERO, |ui| {
            ui.set_min_height(area.height());
            ui.spacing_mut().item_spacing.y = 0.0;
            let head = Rect::from_min_size(ui.cursor().min, vec2(width, 48.6));
            tall_strip(ui, &t, 48.6);
            let mid = head.center().y - 1.5;
            let end = spaced(ui, pos2(head.left() + 17.0, mid), icon::IMAGES, FontId::proportional(12.0), Color32::WHITE, 0.0);
            let end = spaced(ui, pos2(end + 9.0, mid), "PACK VIEWER", bold(12.0), Color32::WHITE, 1.44);
            let count = format!("{} pack{}", shown.len(), if shown.len() == 1 { "" } else { "s" });
            let end = pill(ui, pos2(end + 11.9, mid), &count.to_uppercase());
            let tools = Rect::from_min_max(pos2(end + 8.0, head.top()), pos2(head.right() - 18.0, head.bottom() - 3.0));
            ui.scope_builder(UiBuilder::new().max_rect(tools).layout(Layout::right_to_left(Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (sort, glyph, name) in [(Sort::Size, icon::HARD_DRIVE, "Size"), (Sort::Date, icon::CLOCK, "Date Added"), (Sort::Name, icon::ARROW_DOWN_A_Z, "Name")] {
                    let r = button_font(ui, &t, glyph, self.sort == sort, bold(10.8), vec2(9.0, 2.7), Some(33.1)).on_hover_text(name);
                    r.widget_info(|| WidgetInfo::selected(Role::Button, true, self.sort == sort, format!("Sort by {name}")));
                    if r.clicked() {
                        self.sort = sort;
                    }
                }
                let sorts = Align2::RIGHT_CENTER.anchor_size(tools.right_center() + vec2(1.0, 0.0), vec2(101.3, 27.6));
                ui.painter().rect_stroke(sorts, 10, Stroke::new(1.0, Color32::from_black_alpha(115)), StrokeKind::Inside);
                ui.add_space(8.5);
                let label = format!("{} Server Packs", icon::SERVER);
                if button_font(ui, &t, &label, self.server, bold(10.8), vec2(9.0, 2.7), None).on_hover_text("Toggle server packs from cache").clicked() {
                    self.server = !self.server;
                    switched = true;
                }
            });
            if switched {
                return;
            }
            Frame::new().inner_margin(Margin { left: 24, right: 24, top: 17, bottom: 24 }).show(ui, |ui| {
                ui.set_width(width - 48.0);
                if source.packs.is_empty() {
                    if source.busy() {
                        return;
                    }
                    let (glyph, title, more) = if self.server {
                        (icon::SERVER, "No server packs found.", "Download a resource pack from a server to see it here.")
                    } else {
                        (icon::BOX, "No installed packs found.", "Install a pack from the Pack Porter first.")
                    };
                    return empty(ui, &t, ui.available_height(), glyph, title, more);
                }
                search(ui, &t, &mut self.query, 340.0, "Search packs...");
                ui.add_space(9.25);
                if shown.is_empty() {
                    return empty(ui, &t, 160.0, icon::MAGNIFYING_GLASS, "No packs match your search.", "");
                }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| opened = grid(ui, &t, &mut source.packs, &shown));
            });
        }));
        self.ask_portraits(cx);
        if self.sources.iter().any(Source::busy) || self.cache.is_some() {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0, Color32::from_black_alpha(102));
            ui.put(Rect::from_center_size(rect.center(), Vec2::splat(32.0)), Spinner::new().size(32.0).color(t.accent));
        }
        (opened, switched)
    }
}

fn empty(ui: &mut Ui, t: &Look, height: f32, glyph: &str, title: &str, more: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((height / 2.0 - 50.0).max(20.0));
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new(glyph).size(if more.is_empty() { 30.0 } else { 45.0 }).color(t.muted));
        label(ui, title, 15.0, t.muted);
        label(ui, more, 12.0, t.accent_light);
    });
}

/// A search box with its icon inside and a button that empties it.
pub fn search(ui: &mut Ui, t: &Look, query: &mut String, width: f32, hint: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(width.min(ui.available_width()), 35.0), Sense::hover());
    let edit = TextEdit::singleline(query).hint_text(RichText::new(hint).size(12.0)).font(FontId::proportional(12.0)).desired_width(rect.width()).margin(Margin { left: 31, right: 26, top: 9, bottom: 9 }).min_size(rect.size()).align(Align2::LEFT_CENTER);
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            (w.corner_radius, w.bg_stroke.width) = (10.into(), 1.0);
        }
        v.selection.stroke.width = 1.0;
        ui.put(rect, edit);
    });
    ui.painter().text(rect.left_center() + vec2(17.0, 0.0), Align2::CENTER_CENTER, icon::MAGNIFYING_GLASS, FontId::proportional(13.0), t.muted);
    if !query.is_empty() {
        let clear = Rect::from_center_size(rect.right_center() - vec2(15.0, 0.0), Vec2::splat(18.0));
        let r = ui.put(clear, Button::new(RichText::new("×").size(17.0).color(t.muted)).frame(false));
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Clear search"));
        if r.clicked() {
            query.clear();
        }
    }
}

/// How many columns at least `min` wide fit, and how wide each is.
pub fn columns(width: f32, min: f32, gap: f32) -> (usize, f32) {
    let n = (((width + gap) / (min + gap)) as usize).max(1);
    (n, (width - gap * (n - 1) as f32) / n as f32)
}

fn grid(ui: &mut Ui, t: &Look, packs: &mut [Pack], shown: &[usize]) -> Option<String> {
    const GAP: f32 = 11.25;
    let mut opened = None;
    // Cards have a ring around them that the scroll area would cut off.
    let left = ui.cursor().left();
    let (n, width) = columns(ui.available_width() - 1.0, 180.0, GAP);
    for row in shown.chunks(n) {
        let text = |ui: &Ui, p: &Pack| {
            let lay = |text: &str, font, color| {
                let mut job = t.coded(text, font, color);
                job.wrap.max_width = width - 34.0;
                job.halign = Align::Center;
                ui.painter().layout_job(job)
            };
            let name = if p.name.is_empty() { &p.folder } else { &p.name };
            [lay(name, semi(12.0), t.text), lay(&p.description, FontId::proportional(9.75), t.dim), lay(&format_size(p.size), FontId::proportional(9.0), t.muted)]
        };
        for i in row {
            if packs[*i].height.0 != width {
                let g = text(ui, &packs[*i]);
                let about = if packs[*i].description.is_empty() { 0.0 } else { g[1].size().y + 2.25 };
                packs[*i].height = (width, 34.0 + 56.0 + 9.0 + g[0].size().y + about + 3.75 + g[2].size().y);
            }
        }
        let height = row.iter().map(|i| packs[*i].height.1).fold(0.0, f32::max);
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), height + GAP), Sense::hover());
        if !ui.is_rect_visible(line) {
            for i in row {
                let p = &mut packs[*i];
                p.icon.iter_mut().for_each(|p| p.texture = None);
                match &mut p.skin {
                    Skin::Ready(p) => p.texture = None,
                    // It scrolled away before its turn came.
                    Skin::Asked => p.skin = Skin::Unknown,
                    _ => {}
                }
            }
            continue;
        }
        for (k, i) in row.iter().enumerate() {
            let p = &mut packs[*i];
            let rect = Rect::from_min_size(pos2(left + (width + GAP) * k as f32, line.top()), vec2(width, height));
            let r = ui.interact(rect, ui.scope_id().with(("pack", &p.folder)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let g = text(ui, p);
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, g[0].text()));
            if r.clicked() {
                opened = Some(p.folder.clone());
            }
            let rect = rect.translate(vec2(0.0, if r.hovered() { -2.0 } else { 0.0 }));
            let edge = Stroke::new(2.0, if r.has_focus() { t.accent } else { t.ring });
            ui.painter().rect(rect, 6, t.surface, edge, StrokeKind::Inside);
            let art = Rect::from_min_size(pos2(rect.center().x - 28.0, rect.top() + 17.0), Vec2::splat(56.0));
            if let Some(id) = p.icon.as_mut().and_then(|p| p.texture(ui.ctx())) {
                ui.painter().add(epaint::RectShape::filled(art, 10, Color32::WHITE).with_texture(id, ALL));
            } else {
                ui.painter().rect_filled(art, 10, t.hover);
                ui.painter().text(art.center(), Align2::CENTER_CENTER, icon::BOX, FontId::proportional(22.0), t.muted);
            }
            ui.painter().rect_stroke(art, 10, Stroke::new(1.0, t.line), StrokeKind::Inside);
            if matches!(p.skin, Skin::Unknown) {
                p.skin = Skin::Asked;
            }
            if let Skin::Ready(skin) = &mut p.skin {
                if let Some(id) = skin.texture(ui.ctx()) {
                    let at = Rect::from_center_size(art.right_top() + vec2(10.0, 32.0), Vec2::splat(56.0));
                    ui.painter().image(id, at.translate(vec2(0.0, 2.0)), ALL, Color32::from_black_alpha(70));
                    ui.painter().image(id, at, ALL, Color32::WHITE);
                    ui.interact(at, r.id.with("skin"), Sense::hover()).on_hover_text("Pack preview: skin, diamond armor and sword");
                }
            }
            let mut y = art.bottom() + 9.0;
            for (i, galley) in g.into_iter().enumerate() {
                if i == 1 && p.description.is_empty() {
                    continue;
                }
                y += if i == 2 { 1.5 } else { 0.0 };
                let next = y + galley.size().y + 2.25;
                ui.painter().galley(pos2(rect.center().x, y), galley, t.text);
                y = next;
            }
        }
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(name: &str, modified: &str, size: u64) -> Pack {
        Pack::new(&json!({ "name": name, "dirName": format!("{name} folder"), "modTime": modified, "size": size }))
    }

    #[test]
    fn packs_sort_and_search_as_in_the_browser() {
        let packs = [pack("beta", "2026-01-02 00:00:00", 5), pack("§aZed", "2026-03-01 00:00:00", 9), pack("Alpha", "2025-01-01 00:00:00", 7), pack("10k", "", 0), pack("Beta", "", 0)];
        let names = |query: &str, sort| arrange(&packs, query, sort).into_iter().map(|i| packs[i].name.as_str()).collect::<Vec<_>>();
        assert_eq!(names("", Sort::Name), ["§aZed", "10k", "Alpha", "beta", "Beta"]);
        assert_eq!(names("", Sort::Date)[..3], ["§aZed", "beta", "Alpha"]);
        assert_eq!(names("", Sort::Size)[..3], ["§aZed", "Alpha", "beta"]);
        assert_eq!(names(" BETA ", Sort::Size), ["beta", "Beta"]);
        assert_eq!(names("alpha folder", Sort::Name), ["Alpha"]);
    }

    #[test]
    fn sizes_and_columns() {
        assert_eq!([format_size(1023), format_size(1536), format_size(5 << 20)], ["1023 B", "1.5 KB", "5.0 MB"]);
        assert_eq!(columns(570.0, 64.0, 6.0), (8, 66.0));
        assert_eq!(columns(50.0, 64.0, 6.0).0, 1);
    }
}

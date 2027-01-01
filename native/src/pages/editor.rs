//! Pack Editor: the native version of RecolorEditor.vue. This file holds what is open and keeps it safe on disk;
//! editor_view.rs draws it.
use super::{colors, editor_art::*, editor_px::*, editor_save::*};
use crate::{backend::*, cx::*};
use eframe::egui::*;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const AUTOSAVE_DELAY: Duration = Duration::from_millis(1500);
/// Thumbnails kept in memory besides those on screen.
const THUMBS: usize = 300;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Brush,
    Eraser,
    Bucket,
    Gradient,
    Wand,
    Select,
    Picker,
    Resize,
}

pub struct Doc {
    pub tex: Tex,
    read: Option<Reply>,
    pub art: Option<Art>,
    pub gpu: Option<TextureHandle>,
    pub zoom: f32,
    pub fit: bool,
    write: Option<Write>,
    /// Save now, even without autosave.
    want: bool,
    announce: bool,
    due: Option<Instant>,
    /// Goes away as soon as nothing is unsaved.
    closing: bool,
}

impl Doc {
    fn new(tex: Tex, art: Option<Art>, read: Option<Reply>) -> Self {
        Self { tex, read, art, gpu: None, zoom: 1.0, fit: true, write: None, want: false, announce: false, due: None, closing: false }
    }

    pub fn dirty(&self) -> bool {
        self.art.as_ref().is_some_and(Art::dirty)
    }

    fn idle(&self) -> bool {
        self.write.is_none() && !self.announce && !self.dirty()
    }

    /// Moves this texture's save along. Returns false when one failed.
    fn save(&mut self, cx: &mut Cx, src: &Source) -> bool {
        let Some(art) = &mut self.art else { return true };
        if let Some(outcome) = self.write.as_mut().and_then(|w| w.poll(cx, src)) {
            let w = self.write.take().unwrap();
            match outcome {
                Ok(()) => {
                    art.saved = w.img;
                    if w.announce {
                        cx.popup(Kind::Success, "Saved", format!("Replaced {}", self.tex.name));
                    }
                }
                Err(e) => {
                    (self.want, self.announce, self.closing, self.due) = (false, false, false, None);
                    if w.announce {
                        cx.error(format!("Save failed: {e}"));
                    } else {
                        cx.popup(Kind::Error, "Autosave failed", format!("Your last edit could not be written to disk: {e}"));
                    }
                    return false;
                }
            }
        }
        if self.write.is_some() {
            return true;
        }
        let dirty = art.dirty();
        let due = self.due.is_some_and(|d| d <= Instant::now()) && cx.settings.on("recolorAutosave");
        if self.announce || dirty && (self.want || due) {
            self.write = Some(Write::new(cx, &self.tex, art.comp.clone(), std::mem::take(&mut self.announce)));
            (self.want, self.due) = (false, None);
        } else if !dirty {
            (self.want, self.due) = (false, None);
        } else if let Some(d) = self.due.filter(|_| !due) {
            cx.ctx.request_repaint_after(d.saturating_duration_since(Instant::now()));
        }
        true
    }
}

/// A press of the mouse on the canvas, until it is let go.
pub enum Gesture {
    Stroke { dab: Dab, last: Point, points: Vec<Point> },
    Select { base: Option<Mask>, join: Join, from: Point },
    Gradient { from: Point, to: Option<Point>, before: Img },
    Move { from: Point, x: f64, y: f64 },
    Size { right: bool, bottom: bool, keep: bool, was: [f64; 4] },
}

/// Pasted pixels that can still be moved and sized.
pub struct Float {
    pub img: Img,
    pub gpu: TextureHandle,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub enum Dialog {
    Resize { w: usize, h: usize, lock: bool },
    Adjust,
    SaveAs { folder: String, name: String },
    Overwrite(Tex),
    TooBig(Img),
    Replace(Tex, Img),
}

/// Everything about one pack. It outlives the editor, so opening the pack again brings back its tabs and undo steps.
pub struct Session {
    pub src: Source,
    listing: Option<Reply>,
    pub list: Vec<Tex>,
    pub folders: Vec<String>,
    /// None shows every folder.
    pub folder: Option<String>,
    pub search: String,
    /// The textures in view, as places in `list`.
    pub view: Vec<usize>,
    pub thumbs: HashMap<String, Option<TextureHandle>>,
    thumbs_asked: Vec<(String, Reply)>,
    pub docs: Vec<Doc>,
    pub cur: Option<usize>,
    pub tool: Tool,
    pub colors: colors::Panel,
    pub opacity: i32,
    pub brush: i32,
    pub tolerance: i32,
    pub radial: bool,
    pub layers_open: bool,
    pub bottom: f32,
    pub multi: bool,
    pub picked: HashSet<String>,
    pub mirror: Option<Mirror>,
    mirror_told: bool,
    pub gesture: Option<Gesture>,
    pub float: Option<Float>,
    pub hover: Option<Point>,
    pub clip: Option<Img>,
    pub adjust: Adjust,
    pub tint_hex: String,
    pub dialog: Option<Dialog>,
    /// Save As looks for a texture of that name first.
    save_check: Option<(Tex, Reply)>,
    save_as: Option<Write>,
    folder_asked: Option<Reply>,
    export: Option<Reply>,
    pub drops: Vec<(Tex, Img)>,
    /// The edit that just ended, for the other selected textures.
    pub finished: Option<Op>,
    pub view_state: super::editor_view::ViewState,
}

impl Session {
    fn new(src: Source) -> Self {
        Self {
            src, listing: None, list: vec![], folders: vec![], folder: None, search: String::new(), view: vec![],
            thumbs: HashMap::new(), thumbs_asked: vec![], docs: vec![], cur: None, tool: Tool::Brush,
            colors: Default::default(), opacity: 100, brush: 4, tolerance: 20, radial: false, layers_open: true, bottom: 230.0,
            multi: false, picked: HashSet::new(), mirror: None, mirror_told: false, gesture: None, float: None, hover: None,
            clip: None, adjust: Adjust { tint: [255, 51, 85], ..Default::default() }, tint_hex: "#ff3355".into(), dialog: None,
            save_check: None, save_as: None, folder_asked: None, export: None, drops: vec![], finished: None, view_state: Default::default(),
        }
    }

    pub fn doc(&mut self) -> Option<&mut Doc> {
        self.cur.map(|i| &mut self.docs[i])
    }

    /// The open texture, once it has loaded.
    pub fn art(&mut self) -> Option<&mut Art> {
        self.doc()?.art.as_mut()
    }

    pub fn loading(&self) -> bool {
        self.listing.is_some()
    }

    pub fn busy(&self) -> bool {
        self.save_check.is_some() || self.save_as.is_some() || self.export.is_some()
            || self.docs.iter().any(|d| d.announce || d.write.as_ref().is_some_and(|w| w.announce))
    }

    fn unsaved(&self) -> usize {
        self.docs.iter().filter(|d| d.dirty()).count()
    }

    fn idle(&self) -> bool {
        self.docs.iter().all(Doc::idle) && self.save_as.is_none() && self.mirror.is_none()
    }

    fn reload(&mut self, cx: &Cx) {
        self.listing = self.src.list(cx);
        self.thumbs.clear();
        self.thumbs_asked.clear();
    }

    /// Frees what only the screen needs.
    fn release(&mut self) {
        self.thumbs.clear();
        self.thumbs_asked.clear();
        self.view_state = Default::default();
        self.docs.iter_mut().for_each(|d| d.gpu = None);
    }

    /// Ends whatever is half done, so the open texture holds its real pixels.
    pub fn settle(&mut self) {
        self.release_pointer();
        self.place_float();
        if let Some(art) = self.art() {
            art.cancel_preview();
        }
        if matches!(self.dialog, Some(Dialog::Adjust)) {
            self.dialog = None;
        }
    }

    pub fn filter(&mut self) {
        let q = self.search.trim().to_lowercase();
        let shows = |t: &Tex| if q.is_empty() { self.folder.as_ref().is_none_or(|f| *f == t.folder) } else { t.rel.to_lowercase().contains(&q) };
        self.view = (0..self.list.len()).filter(|i| shows(&self.list[*i])).collect();
    }

    // ---- tabs

    pub fn open(&mut self, cx: &Cx, tex: &Tex) {
        let i = self.docs.iter().position(|d| d.tex.rel == tex.rel).unwrap_or_else(|| {
            self.docs.push(Doc::new(tex.clone(), None, self.src.read(cx, &tex.rel)));
            self.docs.len() - 1
        });
        self.docs[i].closing = false;
        self.switch(cx, i);
    }

    /// Opens pixels that are not in the pack yet, in place of a tab with that name.
    fn open_image(&mut self, cx: &Cx, tex: Tex, img: Img) {
        let doc = Doc::new(tex, Some(Art::new(img)), None);
        let i = match self.docs.iter().position(|d| d.tex.same_file(&doc.tex)) {
            Some(i) => {
                self.settle();
                self.docs[i] = doc;
                self.view_state.forget_doc();
                i
            }
            None => {
                self.docs.push(doc);
                self.docs.len() - 1
            }
        };
        self.thumbs.remove(&self.docs[i].tex.rel);
        self.switch(cx, i);
    }

    pub fn switch(&mut self, cx: &Cx, i: usize) {
        if self.cur == Some(i) {
            return;
        }
        self.settle();
        if let Some(doc) = self.doc() {
            doc.want |= cx.settings.on("recolorAutosave");
            doc.gpu = None;
            let rel = doc.tex.rel.clone();
            self.thumbs.remove(&rel);
        }
        self.cur = Some(i);
        self.view_state.forget_doc();
        cx.ctx.request_repaint();
    }

    pub fn close(&mut self, cx: &Cx, i: usize) {
        if self.cur == Some(i) {
            self.settle();
        }
        (self.docs[i].closing, self.docs[i].want) = (true, true);
        cx.ctx.request_repaint();
    }

    fn drop_closed(&mut self) {
        while let Some(i) = self.docs.iter().position(|d| d.closing && d.idle()) {
            self.docs.remove(i);
            self.cur = match self.cur {
                Some(c) if c == i => {
                    (self.gesture, self.float) = (None, None);
                    self.view_state.forget_doc();
                    Some(i.min(self.docs.len().saturating_sub(1))).filter(|_| !self.docs.is_empty())
                }
                Some(c) if c > i => Some(c - 1),
                c => c,
            };
        }
    }

    // ---- background work

    /// Runs on every frame of the app, whatever page it shows. Returns false when a save failed.
    fn tick(&mut self, cx: &mut Cx) -> bool {
        let mut fine = true;
        let preview = matches!(self.dialog, Some(Dialog::Adjust));
        for (i, doc) in self.docs.iter_mut().enumerate() {
            if let Some(reply) = ready(&mut doc.read) {
                let limit = cx.ctx.input(|i| i.max_texture_side);
                match decode_reply(reply) {
                    Ok(img) if img.w.max(img.h()) > limit => {
                        cx.error(format!("Failed to open texture: it is larger than {limit} pixels"));
                        doc.closing = true;
                    }
                    Ok(img) => doc.art = Some(Art::new(img)),
                    Err(e) => {
                        cx.error(format!("Failed to open texture: {e}"));
                        doc.closing = true;
                    }
                }
            }
            let held = self.cur == Some(i) && (preview || self.gesture.is_some());
            if !held {
                fine &= doc.save(cx, &self.src);
            }
        }
        self.drop_closed();
        match ready(&mut self.listing) {
            Some(Ok(v)) => {
                self.list = self.src.textures(&v);
                self.folders = self.list.iter().map(|t| t.folder.clone()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
                self.folder.take_if(|f| !self.folders.contains(f));
                self.filter();
            }
            Some(Err(e)) => cx.error(format!("Failed to list textures: {e}")),
            None => {}
        }
        match ready(&mut self.folder_asked) {
            Some(Ok(root)) => drop(cx.call("OpenFolder", json!([root]))),
            Some(Err(e)) => cx.error(format!("Failed to open folder: {e}")),
            None => {}
        }
        self.tick_thumbs(cx);
        fine &= self.tick_save_as(cx);
        self.tick_mirror(cx);
        fine
    }

    fn tick_thumbs(&mut self, cx: &Cx) {
        let mut arrived = vec![];
        self.thumbs_asked.retain(|(rel, reply)| match reply.take() {
            Some(r) => {
                arrived.push((rel.clone(), r));
                false
            }
            None => true,
        });
        for (rel, reply) in arrived {
            let thumb = decode_reply(reply).ok().map(|img| thumb(&cx.ctx, &img));
            self.thumbs.entry(rel).or_insert(thumb);
        }
    }

    /// A tile's picture, asked for when it first comes into view. An open texture shows its unsaved pixels.
    pub fn tile(&mut self, cx: &Cx, rel: &str) -> Option<TextureId> {
        if !self.thumbs.contains_key(rel) {
            if let Some(art) = self.docs.iter().find(|d| d.tex.rel == rel).and_then(|d| d.art.as_ref()) {
                self.thumbs.insert(rel.into(), Some(thumb(&cx.ctx, &art.comp)));
            } else if self.thumbs_asked.len() < 16 && !self.thumbs_asked.iter().any(|a| a.0 == rel) {
                self.thumbs_asked.extend(self.src.thumb(cx, rel).map(|r| (rel.to_owned(), r)));
            }
        }
        self.thumbs.get(rel)?.as_ref().map(TextureHandle::id)
    }

    pub fn trim_thumbs(&mut self, seen: &HashSet<String>) {
        if self.thumbs.len() > THUMBS + seen.len() {
            self.thumbs.retain(|k, _| seen.contains(k));
        }
    }

    /// Sends the open texture's changed rows to the screen and starts its autosave timer. Runs after every edit.
    pub fn sync(&mut self, cx: &Cx) {
        let Some(doc) = self.cur.map(|i| &mut self.docs[i]) else { return };
        let Some(art) = &mut doc.art else { return };
        let picture = |rows: std::ops::Range<usize>| {
            let px: Vec<Color32> = rows.clone().flat_map(|y| art.comp.row(y)).map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(*r, *g, *b, *a)).collect();
            ColorImage::new([art.comp.w, rows.len()], px)
        };
        let rows = std::mem::take(&mut art.changed);
        match doc.gpu.as_mut().filter(|g| g.resolution() == [art.w(), art.h()]) {
            Some(gpu) if !rows.is_empty() => gpu.set_partial([0, rows.start], picture(rows.clone()), TextureOptions::NEAREST),
            Some(_) => {}
            None => doc.gpu = Some(cx.ctx.load_texture("canvas", picture(0..art.h()), TextureOptions::NEAREST)),
        }
        if !rows.is_empty() {
            self.thumbs.remove(&doc.tex.rel);
            if art.dirty() {
                doc.due = Some(Instant::now() + AUTOSAVE_DELAY);
            }
            cx.ctx.request_repaint();
        }
    }

    // ---- saving

    pub fn replace(&mut self, cx: &Cx) {
        self.settle();
        if !self.busy() && let Some(doc) = self.doc().filter(|d| d.art.is_some()) {
            doc.announce = true;
            cx.ctx.request_repaint();
        }
    }

    pub fn ask_save_as(&mut self) {
        self.settle();
        if !self.busy() && self.dialog.is_none() && let Some(doc) = self.doc().filter(|d| d.art.is_some()) {
            let (folder, name) = (doc.tex.folder.clone(), format!("{}-copy", stem(&doc.tex.name)));
            self.dialog = Some(Dialog::SaveAs { folder, name });
        }
    }

    pub fn save_as(&mut self, cx: &Cx, folder: &str, name: &str) {
        let Some(doc) = self.doc() else { return };
        let tex = save_target(folder, name, &format!("{}-copy", stem(&doc.tex.name)));
        if doc.tex.same_file(&tex) {
            return self.replace(cx);
        }
        self.save_check = self.src.list(cx).map(|r| (tex, r));
    }

    pub fn start_save_as(&mut self, cx: &Cx, tex: &Tex) {
        if let Some(art) = self.art() {
            let img = art.comp.clone();
            self.save_as = Some(Write::new(cx, tex, img, true));
        }
    }

    fn tick_save_as(&mut self, cx: &mut Cx) -> bool {
        if let Some((tex, found)) = self.save_check.take() {
            match found.take() {
                None => self.save_check = Some((tex, found)),
                Some(Ok(v)) if self.src.textures(&v).iter().any(|t| t.same_file(&tex)) => self.dialog = Some(Dialog::Overwrite(tex)),
                Some(_) => self.start_save_as(cx, &tex),
            }
        }
        let Some(outcome) = self.save_as.as_mut().and_then(|w| w.poll(cx, &self.src)) else { return true };
        let w = self.save_as.take().unwrap();
        if let Err(e) = outcome {
            cx.error(format!("Save As failed: {e}"));
            return false;
        }
        cx.popup(Kind::Success, "Saved", format!("Saved as {}", w.tex.rel));
        self.reload(cx);
        // An upload stays on the texture it was saved from, as before.
        if !self.src.upload || self.docs.iter().any(|d| d.tex.same_file(&w.tex)) {
            self.open_image(cx, w.tex, w.img);
        }
        true
    }

    pub fn open_folder(&mut self, cx: &Cx) {
        self.folder_asked = self.src.root(cx);
    }

    // ---- multi-select

    pub fn repeat(&mut self, cx: &mut Cx, op: Op) {
        if self.picked.is_empty() {
            return;
        }
        let open = |t: &Tex| self.docs.iter().any(|d| d.tex.rel == t.rel);
        let todo: Vec<Tex> = self.list.iter().filter(|t| self.picked.contains(&t.rel) && !open(t)).cloned().collect();
        if todo.is_empty() {
            if !std::mem::replace(&mut self.mirror_told, true) {
                cx.popup(Kind::Warning, "Nothing mirrored", "Every selected texture is open in a tab, so there is no closed copy to mirror into. Close those tabs or pick other textures.");
            }
        } else if self.mirror.is_none() {
            // An edit made during a run is left out: a queue would replay strokes long after the user stopped drawing.
            self.mirror = Some(Mirror::new(op, todo));
            cx.ctx.request_repaint();
        }
    }

    fn tick_mirror(&mut self, cx: &mut Cx) {
        let Some(m) = &mut self.mirror else { return };
        if let Some((rel, img)) = m.poll(cx, &self.src, |rel| self.docs.iter().any(|d| d.tex.rel == rel)) {
            self.thumbs.insert(rel, Some(thumb(&cx.ctx, &img)));
        }
        if m.finished() {
            if m.failed > 0 {
                cx.error(format!("The edit could not be copied to {} of the selected textures.", m.failed));
            }
            self.mirror = None;
        }
    }

    // ---- pasting and dropping

    pub fn paste_image(&mut self, cx: &mut Cx, img: Img) {
        self.place_float();
        let Some(art) = self.art() else { return self.paste_as_tab(cx, img) };
        if img.w > art.w() || img.h() > art.h() {
            self.dialog = Some(Dialog::TooBig(img));
        } else {
            self.paste_layer(img, false);
        }
    }

    pub fn paste_layer(&mut self, img: Img, resize: bool) {
        let Some(doc) = self.doc() else { return };
        let Some(art) = &mut doc.art else { return };
        if resize {
            art.resize_canvas(img.w, img.h());
            doc.fit = true;
        }
        art.add_layer(Some("Pasted"), Some(img));
    }

    fn paste_as_tab(&mut self, cx: &mut Cx, img: Img) {
        if self.doc().is_some() {
            return; // still loading
        }
        self.open_image(cx, Tex::at("paste", &format!("pasted-{}.png", chrono::Utc::now().timestamp_millis())), img);
    }

    pub fn paste_clip(&mut self, cx: &mut Cx) {
        let Some(img) = self.clip.clone() else { return };
        let Some(art) = self.art() else { return self.paste_as_tab(cx, img) };
        let (w, h) = (img.w as f64, img.h() as f64);
        let (x, y) = (((art.w() as f64 - w) / 2.0).floor(), ((art.h() as f64 - h) / 2.0).floor());
        let gpu = cx.ctx.load_texture("paste", color_image(&img), TextureOptions::NEAREST);
        self.float = Some(Float { img, gpu, x, y, w, h });
    }

    pub fn place_float(&mut self) {
        let Some(f) = self.float.take() else { return };
        if let Some(art) = self.art() {
            art.edit(|img, _| img.draw(&f.img.resized(f.w as usize, f.h as usize), f.x as i64, f.y as i64));
        }
    }

    pub fn copy(&mut self, cx: &Cx) {
        if let Some(art) = self.art() {
            let img = art.copied();
            cx.ctx.copy_image(color_image(&img));
            self.clip = Some(img);
        }
    }

    pub fn drop_files(&mut self, cx: &mut Cx, files: Vec<std::path::PathBuf>) {
        let images: Vec<_> = files.into_iter().filter(|p| has_type(p, &["png", "jpg", "jpeg", "gif", "webp", "bmp"])).collect();
        if images.is_empty() {
            return cx.error("No images found in the dropped files");
        }
        let folder = self.folder.clone().filter(|f| !f.is_empty()).unwrap_or("paste".into());
        for path in images {
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|d| Ok((d.len() as u64, Img::decode(&d)?))) {
                Ok((size, img)) => self.drops.push((Tex { size, ..Tex::at(&folder, &dropped_name(&file_name(&path))) }, img)),
                Err(e) => cx.error(format!("Could not load dropped image: {e}")),
            }
        }
        self.drops.reverse();
    }

    /// Opens dropped images one by one, asking before one takes the place of unsaved work.
    pub fn next_drop(&mut self, cx: &Cx) {
        while self.dialog.is_none() && let Some((tex, img)) = self.drops.pop() {
            if self.docs.iter().any(|d| d.tex.same_file(&tex) && !d.idle()) {
                self.dialog = Some(Dialog::Replace(tex, img));
            } else {
                self.open_image(cx, tex, img);
            }
        }
    }

    pub fn replace_doc(&mut self, cx: &Cx, tex: Tex, img: Img) {
        self.open_image(cx, tex, img);
    }
}

fn dropped_name(name: &str) -> String {
    let mut name: String = name.trim().chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    if name.to_lowercase().ends_with(".bmp") {
        name.replace_range(name.len() - 3.., "png");
    }
    name
}

pub fn color_image(img: &Img) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.w, img.h()], &img.rgba())
}

/// Tiles are 48 points wide; more pixels than a sharp screen shows would only take memory.
fn thumb(ctx: &Context, img: &Img) -> TextureHandle {
    let side = 48.0 * ctx.pixels_per_point();
    let scale = (side / img.w.max(img.h()).max(1) as f32).min(1.0);
    let size = |v: usize| ((v as f32 * scale) as usize).max(1);
    ctx.load_texture("tile", color_image(&img.resized(size(img.w), size(img.h()))), TextureOptions::NEAREST)
}

/// What happens once everything is on disk.
#[derive(Clone, Copy, PartialEq)]
pub enum Leave {
    Back,
    Export,
    Quit,
}

#[derive(Default)]
pub struct Page {
    sessions: Vec<Session>,
    shown: Option<usize>,
    leaving: Option<Leave>,
    asking: Option<Leave>,
    may_quit: bool,
}

impl Page {
    /// Keeps saves going on every page and while minimised, and holds the window open until edits are safe.
    pub fn tick(&mut self, cx: &mut Cx) {
        let autosave = cx.settings.on("recolorAutosave");
        if cx.ctx.input(|i| i.viewport().close_requested()) && !self.may_quit {
            self.sessions.iter_mut().for_each(Session::settle);
            if self.sessions.iter().any(|s| !s.idle()) {
                cx.ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                if autosave || self.unsaved(None) == 0 {
                    self.leaving = Some(Leave::Quit);
                } else {
                    self.ask_quit(cx);
                }
            }
        }
        let scope = if self.leaving == Some(Leave::Quit) { None } else { self.shown };
        let mut fine = true;
        for (i, s) in self.sessions.iter_mut().enumerate() {
            if self.leaving.is_some() && scope.is_none_or(|x| x == i) {
                s.docs.iter_mut().for_each(|d| d.want |= d.dirty());
                if self.leaving == Some(Leave::Quit) && let Some(m) = &mut s.mirror {
                    m.stop();
                }
            }
            fine &= s.tick(cx);
        }
        if !fine && let Some(leave) = self.leaving.take() && leave == Leave::Quit {
            self.ask_quit(cx);
        }
        self.leave(cx);
        self.finish_export(cx);
        if cx.page != crate::EDITOR && let Some(i) = self.shown.take() {
            self.sessions[i].release();
        }
    }

    fn unsaved(&self, only: Option<usize>) -> usize {
        self.sessions.iter().enumerate().filter(|(i, _)| only.is_none_or(|o| o == *i)).map(|(_, s)| s.unsaved()).sum()
    }

    /// The question is shown in the editor, on a pack that still has something to lose.
    fn ask_quit(&mut self, cx: &mut Cx) {
        self.asking = Some(Leave::Quit);
        if let Some(s) = self.sessions.iter().find(|s| !s.idle()) {
            cx.edit = Some(s.src.value.clone());
        }
        cx.go = Some(crate::EDITOR);
        cx.ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        cx.ctx.request_repaint();
    }

    fn leave(&mut self, cx: &mut Cx) {
        match (self.leaving, self.shown) {
            (Some(Leave::Quit), _) if self.sessions.iter().all(Session::idle) => {
                self.may_quit = true;
                cx.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            (Some(Leave::Back), Some(i)) if self.sessions[i].docs.iter().all(Doc::idle) => self.close(cx),
            (Some(Leave::Export), Some(i)) if self.sessions[i].idle() => {
                self.leaving = None;
                let s = &mut self.sessions[i];
                s.export = cx.call("ExportPack", json!([s.src.dir, s.src.value["packName"].as_str().unwrap_or_default()]));
            }
            _ => {}
        }
    }

    fn finish_export(&mut self, cx: &mut Cx) {
        for i in (0..self.sessions.len()).rev() {
            match ready(&mut self.sessions[i].export) {
                Some(Ok(text)) if self.sessions[i].idle() => {
                    // The work is in the .mcpack now, so the working copy can go.
                    drop(cx.call("DeleteSession", json!([self.sessions[i].src.dir])));
                    cx.popup(Kind::Success, "Exported!", text.as_str().unwrap_or_default());
                    self.sessions[i].docs.clear();
                    self.sessions[i].cur = None;
                    if self.shown == Some(i) {
                        self.close(cx);
                    }
                }
                // Something was edited during the export; it is not in the file, so nothing is thrown away.
                Some(Ok(text)) => cx.popup(Kind::Success, "Exported!", text.as_str().unwrap_or_default()),
                Some(Err(e)) => cx.error(format!("Export failed: {e}")),
                None => {}
            }
        }
    }

    /// Back to where the pack was picked. The session stays, unless it is empty.
    fn close(&mut self, cx: &mut Cx) {
        (self.leaving, self.asking) = (None, None);
        cx.edit = None;
        cx.ctx.request_repaint();
        let Some(i) = self.shown.take() else { return };
        let s = &mut self.sessions[i];
        s.release();
        if s.src.installed && !s.src.dir.is_empty() {
            cx.view_pack = Some(s.src.dir.clone());
            cx.go = Some(crate::VIEWER);
        }
        if s.docs.is_empty() && s.idle() {
            self.sessions.remove(i);
        }
    }

    fn start_leaving(&mut self, cx: &Cx, i: usize, leave: Leave) {
        self.sessions[i].settle();
        let ask = leave == Leave::Back && !cx.settings.on("recolorAutosave") && self.unsaved(Some(i)) > 0;
        *(if ask { &mut self.asking } else { &mut self.leaving }) = Some(leave);
        cx.ctx.request_repaint();
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let showing = self.shown.filter(|i| cx.edit.as_ref() == Some(&self.sessions[*i].src.value));
        let i = showing.unwrap_or_else(|| {
            if let Some(old) = self.shown {
                self.sessions[old].settle();
                self.sessions[old].release();
            }
            let src = Source::new(cx.edit.as_ref().unwrap_or(&Value::Null));
            let found = self.sessions.iter().position(|s| s.src.same(&src));
            let i = found.unwrap_or(self.sessions.len());
            match found {
                // A resumed upload can be described a little differently.
                Some(i) => self.sessions[i].src = src,
                None => self.sessions.push(Session::new(src)),
            }
            self.sessions[i].reload(cx);
            i
        });
        self.shown = Some(i);
        if let Some(leave) = self.sessions[i].ui(ui, cx) {
            self.start_leaving(cx, i, leave);
        }
        if let Some(leave) = self.asking {
            let n = self.unsaved(if leave == Leave::Quit { None } else { Some(i) });
            let text = format!("{n} texture{} edits that aren't written to disk yet.", if n == 1 { " has" } else { "s have" });
            match super::editor_view::question(cx, "Unsaved changes", &text, &["Save and close", "Close without saving", "Cancel"]) {
                Some(0) => (self.asking, self.leaving) = (None, Some(leave)),
                Some(1) if leave == Leave::Quit => {
                    self.may_quit = true;
                    cx.ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Some(1) => self.close(cx),
                Some(_) => self.asking = None,
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(names: &[&str]) -> Session {
        let mut s = Session::new(Source::new(&json!({ "kind": "installed", "dirName": "P" })));
        let img = Img::from_rgba(4, &[255; 64]);
        s.docs = names.iter().map(|n| Doc::new(Tex::at("", n), Some(Art::new(img.clone())), None)).collect();
        s.cur = Some(0);
        s
    }

    #[test]
    fn a_tab_with_unsaved_pixels_never_closes() {
        let mut s = session(&["a.png", "b.png", "c.png"]);
        s.docs[1].art.as_mut().unwrap().mark_centre();
        s.cur = Some(2);
        s.docs.iter_mut().for_each(|d| d.closing = true);
        s.drop_closed();
        assert_eq!((s.docs.len(), &*s.docs[0].tex.rel, s.cur), (1, "b.png", Some(0)));
        assert_eq!(s.unsaved(), 1);
        let art = s.docs[0].art.as_mut().unwrap();
        art.saved = art.comp.clone();
        s.drop_closed();
        assert_eq!((s.docs.len(), s.cur), (0, None));
    }

    #[test]
    fn closing_an_earlier_tab_keeps_the_open_one() {
        let mut s = session(&["a.png", "b.png", "c.png"]);
        s.cur = Some(1);
        s.docs[0].closing = true;
        s.drop_closed();
        assert_eq!((s.cur, &*s.doc().unwrap().tex.rel), (Some(0), "b.png"));
    }

    #[test]
    fn settling_keeps_a_stroke_and_drops_a_preview() {
        let mut s = session(&["a.png"]);
        s.adjust.bright = -50;
        let adjust = s.adjust;
        s.art().unwrap().preview(&adjust);
        s.dialog = Some(Dialog::Adjust);
        s.settle();
        assert!(s.dialog.is_none() && s.idle());
        s.colors.primary = [1, 2, 3, 255];
        s.press([1.5, 1.5], PointerButton::Primary, Modifiers::NONE);
        s.drag([3.0, 1.5]);
        s.settle();
        assert!(s.gesture.is_none() && s.unsaved() == 1);
    }

    #[test]
    fn dropped_names_are_safe() {
        assert_eq!(dropped_name("my sword (1).BMP"), "my_sword__1_.png");
        assert_eq!(dropped_name("ü.png"), "_.png");
    }
}

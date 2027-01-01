//! Where the Pack Editor's textures live, and the background work that reads and writes them.
use super::{editor_art::Point, editor_px::*};
use crate::{backend::*, cx::Cx, look::data_uri};
use base64::{Engine, prelude::BASE64_STANDARD};
use eframe::egui::Context;
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// The pack being edited: an installed or cached one, or an upload's working copy.
#[derive(Clone)]
pub struct Source {
    pub value: Value,
    pub upload: bool,
    pub installed: bool,
    /// The folder's name, which is the session id for an upload.
    pub dir: String,
    base: String,
}

impl Source {
    pub fn new(value: &Value) -> Self {
        let text = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
        let upload = value["kind"] == "upload";
        // The working copies are pack folders too, so the same calls list and read them without sending every picture.
        let sessions = || crate::settings::data_dir().join("sessions").to_string_lossy().into_owned();
        Self {
            upload,
            installed: value["kind"] == "installed",
            dir: text(if upload { "sessionId" } else { "dirName" }),
            base: if upload { sessions() } else { text("basePath") },
            value: value.clone(),
        }
    }

    pub fn same(&self, o: &Self) -> bool {
        (self.upload, &self.dir, &self.base) == (o.upload, &o.dir, &o.base)
    }

    pub fn title(&self) -> &str {
        if !self.upload {
            return &self.dir;
        }
        self.value["packName"].as_str().filter(|n| !n.is_empty()).unwrap_or("Uploaded Pack")
    }

    pub fn list(&self, cx: &Cx) -> Option<Reply> {
        cx.call("ListPackTextures", json!([self.dir, self.base]))
    }

    pub fn read(&self, cx: &Cx, rel: &str) -> Option<Reply> {
        cx.call("GetPackTexture", json!([self.dir, rel, self.base]))
    }

    pub fn thumb(&self, cx: &Cx, rel: &str) -> Option<Reply> {
        // The helper caches thumbnails, and saving an upload's texture does not clear that cache.
        if self.upload { self.read(cx, rel) } else { cx.call("GetPackThumb", json!([self.dir, rel, self.base])) }
    }

    pub fn root(&self, cx: &Cx) -> Option<Reply> {
        cx.call("GetPackRoot", json!([self.dir, self.base]))
    }

    fn write(&self, cx: &Cx, tex: &Tex, data: &str) -> Option<Reply> {
        if self.upload {
            let image = json!({ "imageName": tex.name, "imagePath": "", "relPath": tex.rel, "imageData": data, "done": false });
            return cx.call("SaveImage", json!([self.dir, image]));
        }
        cx.call("SavePackTexture", json!([self.dir, tex.rel, data, self.base]))
    }

    /// The textures in a listing. An upload shows no .tga files, and its names without their ending.
    pub fn textures(&self, list: &Value) -> Vec<Tex> {
        let all = list.as_array().into_iter().flatten().map(|v| {
            let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
            Tex { folder: text("folder"), name: text("filename"), rel: text("relPath"), size: v["size"].as_u64().unwrap_or(0) }
        });
        if !self.upload {
            return all.collect();
        }
        all.filter(|t| !t.rel.to_lowercase().ends_with(".tga")).map(|t| Tex { name: stem(&t.name).into(), ..t }).collect()
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Tex {
    pub folder: String,
    pub name: String,
    pub rel: String,
    pub size: u64,
}

impl Tex {
    pub fn at(folder: &str, name: &str) -> Self {
        let rel = if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
        Self { folder: folder.into(), name: name.into(), rel, size: 0 }
    }

    /// Windows does not tell file names apart by case.
    pub fn same_file(&self, o: &Tex) -> bool {
        self.rel.to_lowercase() == o.rel.to_lowercase()
    }
}

/// A name without its ending.
pub fn stem(name: &str) -> &str {
    name.rfind('.').filter(|i| i + 1 < name.len()).map_or(name, |i| &name[..i])
}

/// The file a Save As dialog's two boxes stand for.
pub fn save_target(folder: &str, name: &str, fallback: &str) -> Tex {
    let folder = folder.trim().replace('\\', "/");
    let name = Some(name.trim()).filter(|n| !n.is_empty()).unwrap_or(fallback);
    let mut tex = Tex::at(folder.trim_matches('/'), &format!("{}.png", stem(name)));
    tex.folder = tex.rel.rsplit_once('/').map_or(String::new(), |(f, _)| f.into());
    tex
}

/// Runs `f` on its own thread; the answer arrives with a repaint.
fn work<T: Send + 'static>(ctx: &Context, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Receiver<Result<T, String>> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        _ = tx.send(f());
        ctx.request_repaint();
    });
    rx
}

fn done<T>(rx: &Receiver<Result<T, String>>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Ok(r) => Some(r),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("the picture could not be processed".into())),
    }
}

/// One texture on its way to disk.
pub struct Write {
    pub tex: Tex,
    pub img: Img,
    /// The user pressed Save, so they are told how it went.
    pub announce: bool,
    encoded: Receiver<Result<String, String>>,
    sent: Option<Reply>,
}

impl Write {
    pub fn new(cx: &Cx, tex: &Tex, img: Img, announce: bool) -> Self {
        let (copy, rel) = (img.clone(), tex.rel.clone());
        let encoded = work(&cx.ctx, move || copy.encode(&rel).map(|d| BASE64_STANDARD.encode(d)));
        Self { tex: tex.clone(), img, announce, encoded, sent: None }
    }

    pub fn poll(&mut self, cx: &Cx, src: &Source) -> Option<Result<(), String>> {
        if self.sent.is_some() {
            return ready(&mut self.sent).map(|r| r.map(drop));
        }
        match done(&self.encoded)? {
            Ok(data) => {
                self.sent = src.write(cx, &self.tex, &data);
                None
            }
            Err(e) => Some(Err(e)),
        }
    }
}

pub fn decode_reply(reply: Outcome) -> Result<Img, String> {
    let uri = reply?;
    let data = uri.as_str().and_then(data_uri).filter(|d| !d.is_empty()).ok_or("no image data")?;
    Img::decode(&data)
}

/// What a tool just did, so it can be repeated on other textures.
pub enum Op {
    Stroke { points: Vec<Point>, size: u32, dab: Dab },
    Bucket { at: Point, tolerance: u32, color: Px },
    Gradient { ends: [Point; 2], colors: [Px; 2], radial: bool },
    Adjust(Adjust),
    Sepia,
}

impl Op {
    fn apply(&self, img: &mut Img) {
        match self {
            Op::Stroke { points, size, dab } => points.iter().for_each(|p| stamp(img, None, *p, *size, *dab)),
            Op::Bucket { at: [x, y], tolerance, color } => {
                let mask = similar(img, x.floor(), y.floor(), *tolerance, false);
                fill(img, &mask, *color);
            }
            Op::Gradient { ends, colors, radial } => gradient(img, None, *ends, *colors, *radial),
            Op::Adjust(a) => a.apply(img, None),
            Op::Sepia => sepia(img, None),
        }
    }
}

enum Step {
    Read(Option<Reply>),
    Work(Receiver<Result<Img, String>>),
    Save(Write),
}

/// Repeats one edit on closed textures, one at a time.
pub struct Mirror {
    op: std::sync::Arc<Op>,
    todo: Vec<Tex>,
    now: Option<(Tex, Step)>,
    pub failed: usize,
}

impl Mirror {
    pub fn new(op: Op, todo: Vec<Tex>) -> Self {
        Self { op: op.into(), todo, now: None, failed: 0 }
    }

    /// Lets a write that has begun finish, but starts no more.
    pub fn stop(&mut self) {
        self.todo.clear();
    }

    /// Takes the next step. Returns a texture once it is written; `finished` tells when all are.
    pub fn poll(&mut self, cx: &Cx, src: &Source, is_open: impl Fn(&str) -> bool) -> Option<(String, Img)> {
        let Some((tex, step)) = &mut self.now else {
            // One opened meanwhile would hide the change behind its own copy.
            while let Some(tex) = self.todo.pop() {
                if !is_open(&tex.rel) {
                    let reply = src.read(cx, &tex.rel);
                    self.now = Some((tex, Step::Read(reply)));
                    break;
                }
            }
            return None;
        };
        let next = match step {
            Step::Read(reply) => {
                let (reply, op) = (ready(reply)?, self.op.clone());
                Ok(Step::Work(work(&cx.ctx, move || {
                    let mut img = decode_reply(reply)?;
                    op.apply(&mut img);
                    Ok(img)
                })))
            }
            Step::Work(rx) => done(rx)?.map(|img| Step::Save(Write::new(cx, tex, img, false))),
            Step::Save(w) => match w.poll(cx, src)? {
                Ok(()) => {
                    let written = (tex.rel.clone(), std::mem::take(&mut w.img));
                    self.now = None;
                    cx.ctx.request_repaint();
                    return Some(written);
                }
                Err(e) => Err(e),
            },
        };
        match next {
            Ok(step) => *self.now.as_mut().map(|n| &mut n.1).unwrap() = step,
            Err(_) => {
                self.failed += 1;
                self.now = None;
                cx.ctx.request_repaint();
            }
        }
        None
    }

    pub fn finished(&self) -> bool {
        self.now.is_none() && self.todo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_as_names() {
        let rel = |f, n| save_target(f, n, "apple-copy").rel;
        assert_eq!(rel("textures/items", "sword.jpg"), "textures/items/sword.png");
        assert_eq!(rel("/textures\\items/", ""), "textures/items/apple-copy.png");
        assert_eq!(rel("", " my.sword.png "), "my.sword.png");
        assert_eq!(save_target("a", "b/c", "").folder, "a/b");
        assert_eq!(stem("noending."), "noending.");
    }

    #[test]
    fn uploads_list_like_the_old_session_view() {
        let list = json!([
            { "folder": "textures", "filename": "a.b.png", "relPath": "textures/a.b.png", "size": 9 },
            { "folder": "", "filename": "x.tga", "relPath": "x.tga", "size": 1 },
        ]);
        let up = Source::new(&json!({ "kind": "upload", "sessionId": "id", "packName": "" }));
        let tex = up.textures(&list);
        assert_eq!((tex.len(), &*tex[0].name, &*tex[0].rel, up.title()), (1, "a.b", "textures/a.b.png", "Uploaded Pack"));
        let pack = Source::new(&json!({ "kind": "installed", "dirName": "P" }));
        assert_eq!((pack.textures(&list).len(), pack.title(), pack.installed), (2, "P", true));
        assert!(!pack.same(&up) && pack.same(&pack.clone()));
    }
}

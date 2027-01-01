//! The player and item models of the Pack Viewer: geometry, poses, animations and the camera. The numbers and
//! the order things are drawn in come from bedrock-skin, the library the Vue viewer draws with.
use super::viewer_gl::{Draw, Scene, Texture};
use crate::look::data_uri;
use image::RgbaImage;
use serde_json::Value;
use std::{collections::BTreeMap, sync::{Arc, LazyLock}};

pub type V = [f64; 3];
type M = [[f64; 4]; 4];
pub type Bounds = (V, V);

pub const FOV: f64 = 35.0;
pub const MOTIONS: [&str; 4] = ["walk", "idle", "wave", "sneak"];
const NEAR: f64 = 1.0;
const FAR: f64 = 500.0;

static MODELS: LazyLock<Vec<Geo>> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(include_str!("../../assets/player/models.json")).expect("bundled models");
    v.as_array().unwrap().iter().map(Geo::new).collect()
});
static ANIMATIONS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/player/animations.json")).expect("bundled animations")
});

// ---- matrices ----

fn mul(a: &M, b: &M) -> M {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum()))
}

fn product(all: &[M]) -> M {
    all[1..].iter().fold(all[0], |a, b| mul(&a, b))
}

fn at(m: &M, p: V) -> V {
    std::array::from_fn(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
}

fn shift(v: V) -> M {
    [[1.0, 0.0, 0.0, v[0]], [0.0, 1.0, 0.0, v[1]], [0.0, 0.0, 1.0, v[2]], [0.0, 0.0, 0.0, 1.0]]
}

fn scale(v: V) -> M {
    [[v[0], 0.0, 0.0, 0.0], [0.0, v[1], 0.0, 0.0], [0.0, 0.0, v[2], 0.0], [0.0, 0.0, 0.0, 1.0]]
}

/// A right-handed turn about one axis, in degrees.
fn turn(axis: usize, degrees: f64) -> M {
    let (s, c) = degrees.to_radians().sin_cos();
    let mut m = scale([1.0; 3]);
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    (m[a][a], m[a][b], m[b][a], m[b][b]) = (c, -s, s, c);
    m
}

/// A bone's rotation, in the signs Bedrock's files use.
fn bone_turn(r: V) -> M {
    product(&[turn(2, -r[2]), turn(1, r[1]), turn(0, -r[0])])
}

// ---- geometry ----

struct Bone {
    name: String,
    parent: Option<usize>,
    pivot: V,
    quads: Vec<Quad>,
}

pub struct Geo {
    id: String,
    bones: Vec<Bone>,
}

/// One textured face. A bone's corners are relative to its pivot.
#[derive(Clone)]
struct Quad {
    p: [V; 4],
    uv: [[f64; 2]; 4],
}

fn numbers<const N: usize>(v: &Value) -> [f64; N] {
    std::array::from_fn(|i| v[i].as_f64().unwrap_or(0.0))
}

impl Geo {
    fn new(v: &Value) -> Self {
        let list = v["bones"].as_array().unwrap();
        let size: [f64; 2] = numbers(&v["size"]);
        let bones = list.iter().map(|b| {
            let pivot = numbers(&b["pivot"]);
            let mut quads = vec![];
            for c in b["cubes"].as_array().into_iter().flatten() {
                let mirror = c["mirror"] == true || b["mirror"] == true;
                box_quads(numbers(&c["origin"]), numbers(&c["size"]), numbers(&c["uv"]), c["inflate"].as_f64().unwrap_or(0.0), mirror, pivot, size, &mut quads);
            }
            let name = b["name"].as_str().unwrap().to_ascii_lowercase();
            Bone { name, parent: list.iter().position(|p| p["name"] == b["parent"]), pivot, quads }
        }).collect();
        Self { id: v["id"].as_str().unwrap().into(), bones }
    }

    fn named(id: &str) -> &'static Geo {
        MODELS.iter().find(|g| g.id == id).expect("bundled model")
    }

    fn bone(&self, name: &str) -> usize {
        self.bones.iter().position(|b| b.name == name).expect("bundled bone")
    }

    fn worlds(&self, pose: &Pose) -> Vec<M> {
        fn world(g: &Geo, i: usize, pose: &Pose, done: &mut [Option<M>]) -> M {
            if let Some(m) = done[i] {
                return m;
            }
            let b = &g.bones[i];
            let (parent, from) = b.parent.map_or((scale([1.0; 3]), [0.0; 3]), |p| (world(g, p, pose, done), g.bones[p].pivot));
            let m = pose.0.get(&b.name).copied().unwrap_or_default();
            let offset = std::array::from_fn(|k| b.pivot[k] - from[k] + m.position[k]);
            let out = product(&[parent, shift(offset), bone_turn(m.rotation), scale(m.scale)]);
            done[i] = Some(out);
            out
        }
        let mut done = vec![None; self.bones.len()];
        (0..self.bones.len()).map(|i| world(self, i, pose, &mut done)).collect()
    }
}

/// The six faces of a box in Bedrock's unwrapped layout. The model is mirrored in X when it is drawn, so U is flipped here.
#[expect(clippy::too_many_arguments)]
fn box_quads(origin: V, size: V, [u, v]: [f64; 2], inflate: f64, mirror: bool, pivot: V, tex: [f64; 2], out: &mut Vec<Quad>) {
    let [w, h, d] = size;
    let half: V = std::array::from_fn(|i| size[i] / 2.0 + inflate);
    let mut faces = [
        [u + d, v, w, d], [u + d + w, v, w, d], [u + d, v + d, w, h],
        [u + d + w + d, v + d, w, h], [u + d + w, v + d, d, h], [u, v + d, d, h],
    ];
    if mirror {
        faces.swap(4, 5);
    }
    for (face, [x, y, fw, fh]) in faces.into_iter().enumerate() {
        let (u0, u1) = if mirror { (x, x + fw) } else { (x + fw, x) };
        let p = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[a, b]: [f64; 2]| {
            let k = match face {
                0 => [a, 1.0, b],
                1 => [-a, -1.0, b],
                2 => [-a, b, -1.0],
                3 => [a, b, 1.0],
                4 => [1.0, b, -a],
                _ => [-1.0, b, a],
            };
            std::array::from_fn(|i| origin[i] + size[i] / 2.0 + k[i] * half[i] - pivot[i])
        });
        out.push(Quad { p, uv: [[u0, y + fh], [u1, y + fh], [u1, y], [u0, y]].map(|[a, b]| [a / tex[0], b / tex[1]]) });
    }
}

/// An item's sprite one texel deep: a front and a back, then a strip along every edge of its solid part.
fn sprite_quads(img: &RgbaImage) -> Vec<Quad> {
    let (w, h) = img.dimensions();
    let t = 1.0 / w.max(h) as f64;
    let (x1, y1) = (-(w as f64) * t, h as f64 * t);
    let mut out: Vec<_> = [0.0, -t].map(|z| Quad {
        p: [[0.0, 0.0, z], [x1, 0.0, z], [x1, y1, z], [0.0, y1, z]],
        uv: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    }).into();
    let solid = |c: i64, r: i64| c >= 0 && r >= 0 && c < w as i64 && r < h as i64 && img.get_pixel(c as u32, r as u32)[3] >= 128;
    for r in 0..h as i64 {
        for c in 0..w as i64 {
            if !solid(c, r) {
                continue;
            }
            let uv = [[(c as f64 + 0.5) / w as f64, (r as f64 + 0.5) / h as f64]; 4];
            let (left, right) = (-c as f64 * t, -(c + 1) as f64 * t);
            let (top, bottom) = ((h as i64 - r) as f64 * t, (h as i64 - r - 1) as f64 * t);
            for (dc, dr, a, b) in [
                (-1, 0, [left, bottom], [left, top]), (1, 0, [right, bottom], [right, top]),
                (0, -1, [left, top], [right, top]), (0, 1, [left, bottom], [right, bottom]),
            ] {
                if !solid(c + dc, r + dr) {
                    out.push(Quad { p: [[a[0], a[1], 0.0], [a[0], a[1], -t], [b[0], b[1], -t], [b[0], b[1], 0.0]], uv });
                }
            }
        }
    }
    out
}

// ---- poses ----

#[derive(Clone, Copy)]
struct Move {
    rotation: V,
    position: V,
    scale: V,
}

impl Default for Move {
    fn default() -> Self {
        Self { rotation: [0.0; 3], position: [0.0; 3], scale: [1.0; 3] }
    }
}

/// How bones move from rest, by lower-case name.
#[derive(Default)]
struct Pose(BTreeMap<String, Move>);

impl Pose {
    fn add(&mut self, bone: &str, rotation: V, position: V, scale: V) {
        let m = self.0.entry(bone.to_ascii_lowercase()).or_default();
        for i in 0..3 {
            m.rotation[i] += rotation[i];
            m.position[i] += position[i];
            m.scale[i] *= scale[i];
        }
    }

    fn of(name: &str, t: f64) -> Self {
        let mut pose = Self::default();
        let mut turn = |bone, r| pose.add(bone, r, [0.0; 3], [1.0; 3]);
        let phase = std::f64::consts::TAU * t / duration(name);
        match name {
            "walk" => {
                let (arm, leg) = (40.0 * phase.sin(), 56.0 * phase.sin());
                turn("rightarm", [-arm, 0.0, 0.0]);
                turn("leftarm", [arm, 0.0, 0.0]);
                turn("rightleg", [leg, 0.0, 0.0]);
                turn("leftleg", [-leg, 0.0, 0.0]);
            }
            "idle" => {
                let out = 2.865 + 2.865 * phase.cos();
                turn("rightarm", [0.0, 0.0, out]);
                turn("leftarm", [0.0, 0.0, -out]);
            }
            "wave" => turn("rightarm", [-10.0, 0.0, 150.0 + 20.0 * phase.sin()]),
            "sneak" => {
                let step = 12.0 * phase.sin();
                turn("rightarm", [-5.7, 0.0, 0.0]);
                turn("leftarm", [-5.7, 0.0, 0.0]);
                turn("rightleg", [-28.0 - step, 0.1, 0.1]);
                turn("leftleg", [-28.0 + step, -0.1, -0.1]);
                pose.add("root", [28.0, 0.0, 0.0], [0.0, 1.25, 9.0], [1.0; 3]);
                pose.add("body", [0.0; 3], [0.0, -2.0, 0.0], [1.0; 3]);
                pose.add("head", [0.0; 3], [0.0, -1.0, 0.0], [1.0; 3]);
            }
            _ => {
                let a = &ANIMATIONS[name];
                let length = duration(name);
                let now = if a["loop"] == true { t % length } else { t.min(length) };
                for (bone, channels) in a["bones"].as_object().into_iter().flatten() {
                    let read = |k: &str| channels.get(k).map_or([0.0; 3], |c| channel(c, now));
                    pose.add(bone, read("rotation"), read("position"), [1.0; 3]);
                }
            }
        }
        pose
    }
}

/// Every animation: the motions first, then the bundled examples by name.
pub fn animations() -> Vec<String> {
    let bundled = ANIMATIONS.as_object().unwrap().keys().cloned();
    MOTIONS.iter().map(|m| m.to_string()).chain(bundled).collect()
}

/// The length of one loop, in seconds.
pub fn duration(name: &str) -> f64 {
    match name {
        "walk" | "wave" => 1.0,
        "idle" => 4.0,
        "sneak" => 1.6,
        _ => ANIMATIONS[name]["animation_length"].as_f64().unwrap_or(1.0),
    }
}

pub fn frame_count(name: &str, fps: f64) -> u32 {
    if name.is_empty() { 1 } else { (duration(name) * fps).round().max(1.0) as u32 }
}

/// A bone's rotation or position at one moment: one value for all time, or keyframes.
fn channel(v: &Value, t: f64) -> V {
    let vector = |v: &Value| std::array::from_fn(|i| v[i].as_f64().unwrap_or_else(|| evaluate(v[i].as_str().unwrap_or("0"), t)));
    let Some(keys) = v.as_object() else { return vector(v) };
    let value = |v: &Value| vector(v.get("post").unwrap_or(v));
    let mut keys: Vec<(f64, &Value)> = keys.iter().map(|(k, v)| (k.parse().unwrap_or(0.0), v)).collect();
    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    let next = keys.partition_point(|k| k.0 <= t);
    if next == 0 || next == keys.len() {
        return value(keys[next.min(keys.len() - 1)].1);
    }
    let ((t1, k1), (t2, k2)) = (keys[next - 1], keys[next]);
    let (from, to) = (value(k1), value(k2));
    if k1["lerp_mode"] == "step" {
        return from;
    }
    let f = (t - t1) / (t2 - t1);
    if k1["lerp_mode"] != "catmullrom" && k2["lerp_mode"] != "catmullrom" {
        return std::array::from_fn(|i| from[i] + (to[i] - from[i]) * f);
    }
    let before = if next > 1 { value(keys[next - 2].1) } else { from };
    let after = keys.get(next + 1).map_or(to, |k| value(k.1));
    std::array::from_fn(|i| {
        let (a, b, c, d) = (before[i], from[i], to[i], after[i]);
        0.5 * (2.0 * b + (c - a) * f + (2.0 * a - 5.0 * b + 4.0 * c - d) * f * f + (3.0 * b - a - 3.0 * c + d) * f * f * f)
    })
}

/// Runs a Molang expression or script. It covers what the bundled animations use, not the whole language.
fn evaluate(src: &str, t: f64) -> f64 {
    let mut vars: Vec<(&str, f64)> = vec![];
    for line in src.split(';').map(str::trim).filter(|l| !l.is_empty()) {
        if let Some((name, value)) = line.split_once('=') {
            let value = Molang { rest: value, t, vars: &vars }.sum();
            vars.push((name.trim(), value));
        } else {
            return Molang { rest: line.strip_prefix("return ").unwrap_or(line), t, vars: &vars }.sum();
        }
    }
    0.0
}

struct Molang<'a> {
    rest: &'a str,
    t: f64,
    vars: &'a [(&'a str, f64)],
}

impl<'a> Molang<'a> {
    fn eat(&mut self, c: char) -> bool {
        self.rest = self.rest.trim_start();
        self.rest.strip_prefix(c).map(|r| self.rest = r).is_some()
    }

    fn take(&mut self, part: impl Fn(char) -> bool) -> &'a str {
        let (word, rest) = self.rest.split_at(self.rest.find(|c| !part(c)).unwrap_or(self.rest.len()));
        self.rest = rest;
        word
    }

    fn sum(&mut self) -> f64 {
        let mut v = self.term();
        loop {
            if self.eat('+') {
                v += self.term();
            } else if self.eat('-') {
                v -= self.term();
            } else {
                return v;
            }
        }
    }

    fn term(&mut self) -> f64 {
        let mut v = self.unary();
        loop {
            if self.eat('*') {
                v *= self.unary();
            } else if self.eat('/') {
                v /= self.unary();
            } else {
                return v;
            }
        }
    }

    fn unary(&mut self) -> f64 {
        if self.eat('-') {
            return -self.unary();
        }
        if self.eat('(') {
            let v = self.sum();
            self.eat(')');
            return v;
        }
        if self.rest.starts_with(|c: char| c.is_ascii_digit()) {
            return self.take(|c| c.is_ascii_digit() || c == '.').parse().unwrap_or(0.0);
        }
        let name = self.take(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
        if !self.eat('(') {
            return if name == "q.anim_time" { self.t } else { self.vars.iter().rev().find(|v| v.0 == name).map_or(0.0, |v| v.1) };
        }
        let mut a = [0.0; 3];
        for slot in &mut a {
            *slot = self.sum();
            if !self.eat(',') {
                break;
            }
        }
        self.eat(')');
        match name {
            "math.sin" => a[0].to_radians().sin(),
            "math.cos" => a[0].to_radians().cos(),
            "math.abs" => a[0].abs(),
            "math.min" => a[0].min(a[1]),
            "math.clamp" => a[0].min(a[2]).max(a[1]),
            "math.hermite_blend" => 3.0 * a[0] * a[0] - 2.0 * a[0] * a[0] * a[0],
            _ => 0.0,
        }
    }
}

// ---- the camera ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub yaw: f64,
    pub pitch: f64,
    /// Room around the subject: smaller is closer.
    pub margin: f64,
}

impl Camera {
    /// The angled view of the pack cards and the item dialog.
    pub const fn iso(margin: f64) -> Self {
        Self { yaw: 35.0, pitch: 25.0, margin: margin * 1.25 }
    }

    /// The direction the camera looks in.
    pub fn forward(&self) -> V {
        let ((sy, cy), (sp, cp)) = (self.yaw.to_radians().sin_cos(), self.pitch.to_radians().sin_cos());
        [-sy * cp, -sp, -cy * cp]
    }

    /// The camera's right and up directions.
    pub fn axes(&self) -> (V, V) {
        let f = self.forward();
        let len = (f[0] * f[0] + f[2] * f[2]).sqrt();
        let right = [-f[2] / len, 0.0, f[0] / len];
        (right, [right[1] * f[2] - right[2] * f[1], right[2] * f[0] - right[0] * f[2], right[0] * f[1] - right[1] * f[0]])
    }

    /// The matrix to clip space, from a distance at which the bounds fit.
    fn matrix(&self, (lo, hi): Bounds) -> M {
        let half = (0..3).map(|i| (hi[i] - lo[i]) / 2.0).fold(0.0, f64::max);
        let tan = (FOV / 2.0).to_radians().tan();
        let distance = if half > 0.0 { half } else { 1.0 } / tan * self.margin;
        // The camera is on the -Z side and looks at +Z, where the sky's yaw 0 looks at -Z.
        let ((sy, cy), (sp, cp)) = (self.yaw.to_radians().sin_cos(), self.pitch.to_radians().sin_cos());
        let back = [-sy * cp, sp, -cy * cp];
        let eye: V = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0 + back[i] * distance);
        let right = [-cy, 0.0, sy];
        let up = [back[1] * right[2] - back[2] * right[1], back[2] * right[0] - back[0] * right[2], back[0] * right[1] - back[1] * right[0]];
        let row = |a: V, k: f64| [a[0] * k, a[1] * k, a[2] * k, -(a[0] * eye[0] + a[1] * eye[1] + a[2] * eye[2]) * k];
        let depth = row(back, (-FAR - NEAR) / (FAR - NEAR));
        [
            row(right, 1.0 / tan),
            row(up, 1.0 / tan),
            [depth[0], depth[1], depth[2], depth[3] - 2.0 * FAR * NEAR / (FAR - NEAR)],
            row(back, -1.0),
        ]
    }
}

// ---- what the player wears ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Adjust {
    pub offset: V,
    pub rotation: V,
    pub scale: f64,
}

impl Default for Adjust {
    fn default() -> Self {
        Self { offset: [0.0; 3], rotation: [0.0; 3], scale: 1.0 }
    }
}

impl Adjust {
    fn matrix(&self) -> M {
        product(&[shift(self.offset), bone_turn(self.rotation), scale([self.scale; 3])])
    }
}

/// Everything about the player that needs no new textures.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Stance {
    pub animation: String,
    pub hide_skin: bool,
    pub hands: [Adjust; 2],
}

enum Kind {
    Skin,
    Armor,
    Elytra,
    /// In the right (0) or left (1) hand, with where the game puts it.
    Item(usize, M),
}

struct Layer {
    texture: Arc<Texture>,
    geo: &'static Geo,
    kind: Kind,
    /// An item's faces; every other layer draws its model's.
    sprite: Vec<Quad>,
}

pub struct Player(Vec<Layer>);

const ARMS: [&str; 2] = ["rightarm", "leftarm"];
const ITEMS: [&str; 2] = ["rightitem", "leftitem"];

/// Where the game holds an item: a tool upright, anything else flat. The left hand is not a mirror of the right.
fn display(hand: usize, flat: bool) -> M {
    let left = shift([-0.125 * hand as f64, 0.0, 0.0]);
    let sprite = product(&[scale([1.5; 3]), turn(1, 50.0), turn(2, 335.0), shift([0.075, -0.245, -0.1])]);
    let mirrored = scale([-1.0, -1.0, 1.0]);
    if flat {
        product(&[mirrored, left, shift([0.3125, 0.1875, -0.1875]), scale([0.375; 3]), turn(2, 60.0), turn(0, -90.0), turn(2, 20.0), sprite])
    } else {
        let grip = shift([if hand == 0 { 0.1 } else { 0.0 }, 0.265, 0.0]);
        product(&[mirrored, left, turn(1, 180.0), grip, scale([0.625; 3]), turn(0, 80.0), turn(1, 45.0), sprite])
    }
}

/// Sprites are one block wide and mirrored in X, and a block is 16 model units.
fn sprite_scale() -> M {
    scale([-16.0, 16.0, 16.0])
}

fn texture(uri: &Value) -> Option<Arc<Texture>> {
    let data = data_uri(uri.as_str()?)?;
    Some(Texture::new(image::load_from_memory(&data).ok()?.into_rgba8()))
}

struct Extent(Bounds);

impl Extent {
    fn new() -> Self {
        Self(([f64::MAX; 3], [f64::MIN; 3]))
    }

    fn add(&mut self, p: V) {
        for i in 0..3 {
            self.0.0[i] = self.0.0[i].min(p[i]);
            self.0.1[i] = self.0.1[i].max(p[i]);
        }
    }
}

/// Places a face in the scene. The model faces the other way in X.
fn place(m: &M, p: V) -> V {
    let q = at(m, p);
    [-q[0], q[1], q[2]]
}

fn push(verts: &mut Vec<[f32; 6]>, quad: &Quad, m: &M, clip: &M) {
    let corners: [[f32; 6]; 4] = std::array::from_fn(|i| {
        let p = place(m, quad.p[i]);
        let c: [f32; 4] = std::array::from_fn(|r| (clip[r][0] * p[0] + clip[r][1] * p[1] + clip[r][2] * p[2] + clip[r][3]) as f32);
        [c[0], c[1], c[2], c[3], quad.uv[i][0] as f32, quad.uv[i][1] as f32]
    });
    verts.extend([0, 1, 2, 0, 2, 3].map(|i| corners[i]));
}

impl Player {
    /// Builds the player from the helper's PlayerTextures. Slow for HD items, so it runs off the UI thread.
    pub fn new(tex: &Value) -> Option<Self> {
        let skin = Geo::named(if tex["slim"] == true { "geometry.humanoid.customSlim" } else { "geometry.humanoid.custom" });
        let mut layers = vec![Layer { texture: texture(&tex["skin"])?, geo: skin, kind: Kind::Skin, sprite: vec![] }];
        let elytra = texture(&tex["elytra"]);
        let mut wear = |texture: &Option<Arc<Texture>>, id: &str, kind| {
            if let Some(texture) = texture.clone() {
                layers.push(Layer { texture, geo: Geo::named(id), kind, sprite: vec![] });
            }
        };
        if let (Some(one), Some(two)) = (texture(&tex["layer1"]), texture(&tex["layer2"])) {
            let (one, two) = (Some(one), Some(two));
            wear(&one, "geometry.humanoid.armor.helmet", Kind::Armor);
            if elytra.is_none() {
                wear(&one, "geometry.humanoid.armor.chestplate", Kind::Armor);
            }
            wear(&two, "geometry.humanoid.armor.leggings", Kind::Armor);
            wear(&one, "geometry.humanoid.armor.boots", Kind::Armor);
        }
        wear(&elytra, "geometry.elytra", Kind::Elytra);
        for (i, side) in ["right", "left"].into_iter().enumerate() {
            if let Some(texture) = texture(&tex[side]["item"]) {
                let sprite = sprite_quads(&texture.image);
                layers.push(Layer { texture, geo: skin, kind: Kind::Item(i, display(i, tex[side]["flat"] == true)), sprite });
            }
        }
        Some(Self(layers))
    }

    /// Hands out every face with its transform, layer by layer.
    fn each<'a>(&'a self, s: &Stance, t: f64, mut face: impl FnMut(&'a Layer, &'a Quad, &M)) {
        let mut pose = if s.animation.is_empty() { Pose::default() } else { Pose::of(&s.animation, t) };
        for l in &self.0 {
            if let Kind::Item(hand, _) = l.kind {
                // An arm that holds something swings half as far and is held forward.
                let x = pose.0.get(ARMS[hand]).map_or(0.0, |m| m.rotation[0]);
                pose.add(ARMS[hand], [-x * 0.5 - 18.0, 0.0, 0.0], [0.0; 3], [1.0; 3]);
            }
        }
        for l in &self.0 {
            match &l.kind {
                Kind::Skin if s.hide_skin => {}
                Kind::Item(hand, display) => {
                    let world = l.geo.worlds(&pose)[l.geo.bone(ITEMS[*hand])];
                    let m = product(&[world, s.hands[*hand].matrix(), sprite_scale(), *display]);
                    l.sprite.iter().for_each(|q| face(l, q, &m));
                }
                kind => {
                    let mut own = Pose(pose.0.clone());
                    if matches!(kind, Kind::Elytra) {
                        own.add("body", [0.0; 3], [0.0; 3], [1.067; 3]);
                        own.add("left_wing", [15.0, 0.0, -13.0], [4.5, 4.0, -2.0], [1.0, 1.0, 2.0]);
                        own.add("right_wing", [15.0, 0.0, 13.0], [-4.5, 4.0, -2.0], [1.0, 1.0, 2.0]);
                    }
                    for (b, m) in l.geo.bones.iter().zip(l.geo.worlds(&own)) {
                        b.quads.iter().for_each(|q| face(l, q, &m));
                    }
                }
            }
        }
    }

    /// The box around the player over the whole animation, so the camera holds still while it plays.
    /// None when there is nothing to draw.
    pub fn bounds(&self, s: &Stance, fps: f64) -> Option<Bounds> {
        let mut e = Extent::new();
        for i in 0..frame_count(&s.animation, fps) {
            self.each(s, i as f64 / fps, |_, q, m| q.p.iter().for_each(|p| e.add(place(m, *p))));
        }
        (e.0.0[0] <= e.0.1[0]).then_some(e.0)
    }

    pub fn scene(&self, s: &Stance, t: f64, camera: Camera, bounds: Bounds, size: u32) -> Scene {
        let clip = camera.matrix(bounds);
        let mut draws: Vec<Draw> = vec![];
        self.each(s, t, |l, q, m| {
            if draws.last().is_none_or(|d| !Arc::ptr_eq(&d.texture, &l.texture)) {
                draws.push(Draw { texture: l.texture.clone(), verts: vec![] });
            }
            push(&mut draws.last_mut().unwrap().verts, q, m, &clip);
        });
        Scene { size, draws }
    }
}

/// One item on its own, turning about its upright axis.
pub struct Item {
    texture: Arc<Texture>,
    quads: Vec<Quad>,
    middle: M,
    sweep: Bounds,
    still: Bounds,
}

pub const SPIN_FPS: f64 = 20.0;
pub const SPIN_FRAMES: u32 = 60;
pub const ITEM_MARGIN: f64 = 1.2;

impl Item {
    pub fn new(uri: &Value) -> Option<Self> {
        let texture = texture(uri)?;
        let (w, h) = texture.image.dimensions();
        let t = 1.0 / w.max(h) as f64;
        let middle = mul(&sprite_scale(), &shift([w as f64 * t / 2.0, -(h as f64) * t / 2.0, t / 2.0]));
        let quads = sprite_quads(&texture.image);
        let bounds = |frames: u32| {
            let mut e = Extent::new();
            for i in 0..frames {
                let m = mul(&turn(1, Self::angle(i)), &middle);
                // The front and back reach as far as any edge does.
                quads[..2].iter().flat_map(|q| q.p).for_each(|p| e.add(place(&m, p)));
            }
            e.0
        };
        Some(Self { sweep: bounds(SPIN_FRAMES), still: bounds(1), middle, quads, texture })
    }

    fn angle(frame: u32) -> f64 {
        360.0 * frame as f64 / SPIN_FRAMES as f64
    }

    /// A still view, or with a frame, one step of the turn.
    pub fn scene(&self, frame: Option<u32>, camera: Camera, size: u32) -> Scene {
        let m = mul(&turn(1, Self::angle(frame.unwrap_or(0))), &self.middle);
        let clip = camera.matrix(if frame.is_some() { self.sweep } else { self.still });
        let mut verts = vec![];
        self.quads.iter().for_each(|q| push(&mut verts, q, &m, &clip));
        Scene { size, draws: vec![Draw { texture: self.texture.clone(), verts }] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::to_data_uri;
    use serde_json::json;

    fn picture(w: u32, h: u32) -> Value {
        let img = RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 4) as u8, (y * 4) as u8, (x * 7 + y * 13) as u8, if (x + y) % 5 > 0 { 255 } else { 0 }]));
        let mut png = std::io::Cursor::new(vec![]);
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        to_data_uri("image/png", png.get_ref()).into()
    }

    #[derive(Default)]
    struct Sums([f64; 5], usize);

    impl Sums {
        fn add(&mut self, q: &Quad, m: &M) {
            self.1 += 2;
            for i in [0, 1, 2, 0, 2, 3] {
                let (p, [u, v]) = (place(m, q.p[i]), q.uv[i]);
                let more = [p[0] * (1.0 + u), p[1] * (1.0 + u), p[2] * (2.0 - v), u, v];
                (0..5).for_each(|k| self.0[k] += more[k]);
            }
        }

        fn check(&self, want: &Value, what: &str) {
            let want: [f64; 5] = numbers(want);
            assert!((0..5).all(|k| (self.0[k] - want[k]).abs() < 1e-4), "{what}: {:?} is not {want:?}", self.0);
        }
    }

    /// reference.json was written with bedrock-skin itself, from the same textures.
    #[test]
    fn models_and_poses_match_bedrock_skin() {
        let reference: Value = serde_json::from_str(include_str!("../../assets/player/reference.json")).unwrap();
        let adjust = Adjust { offset: [1.0, 2.0, -1.0], rotation: [10.0, 20.0, -30.0], scale: 1.5 };
        let (skin, armor, sword, food) = (picture(64, 64), picture(64, 32), picture(16, 16), picture(8, 16));
        for case in reference["cases"].as_array().unwrap() {
            let slim = case["slim"] == true;
            let player = Player::new(&json!({
                "skin": skin, "slim": slim, "layer1": armor, "layer2": armor, "elytra": if case["elytra"] == true { armor.clone() } else { "".into() },
                "right": { "item": sword, "flat": false }, "left": { "item": food, "flat": true },
            })).unwrap();
            let hands = if slim { [adjust, Adjust::default()] } else { [Adjust::default(), adjust] };
            let stance = Stance { animation: case["name"].as_str().unwrap().into(), hide_skin: false, hands };
            let mut sums = Sums::default();
            player.each(&stance, 0.37, |_, q, m| sums.add(q, m));
            assert_eq!(sums.1 as u64, case["count"].as_u64().unwrap());
            sums.check(&case["sums"], &case.to_string());
        }
        let item = Item::new(&food).unwrap();
        let mut sums = Sums::default();
        item.quads.iter().for_each(|q| sums.add(q, &mul(&turn(1, 48.0), &item.middle)));
        sums.check(&reference["item"], "item");
    }

    #[test]
    fn the_camera_fits_the_player_and_looks_where_the_sky_does() {
        let bounds = ([-4.0, 0.0, -3.0], [5.0, 32.0, 3.0]);
        let to_clip = |c: Camera, p: V| {
            let m = c.matrix(bounds);
            let [x, y, z, w] = std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3]);
            [x / w, y / w, z / w]
        };
        // From the front, the model's own right side (-X) is on the viewer's right.
        let front = Camera { yaw: 0.0, pitch: 0.0, margin: 1.0 };
        let [x, y, _] = to_clip(front, [0.5, 32.0, 0.0]);
        assert!(x.abs() < 1e-9 && (y - 1.0).abs() < 1e-9);
        assert!(to_clip(front, [-4.0, 16.0, 0.0])[0] > 0.0);
        // The reference camera sits exactly here, so this point is on its near side of the middle.
        let reference: Value = serde_json::from_str(include_str!("../../assets/player/reference.json")).unwrap();
        let (eye, mid): (V, V) = (numbers(&reference["eye"]), [0.5, 16.0, 0.0]);
        let [x, y, _] = to_clip(Camera::iso(1.6), std::array::from_fn(|i| mid[i] + (eye[i] - mid[i]) * 0.5));
        assert!(x.abs() < 1e-6 && y.abs() < 1e-6);
        let sky = Camera { yaw: 0.0, pitch: 0.0, margin: 1.0 };
        assert_eq!((sky.forward(), sky.axes().1), ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]));
    }

    #[test]
    fn every_animation_is_listed_and_loops_or_holds() {
        let names = animations();
        assert_eq!((names.len(), names[4].as_str()), (37, "animation.player.airplane"));
        assert_eq!((frame_count("idle", 60.0), frame_count("", 60.0)), (240, 1));
        let bow = |t| Pose::of("animation.player.dance", t).0["rightarm"].rotation[2];
        assert!((bow(0.25) - bow(1.25)).abs() < 1e-9 && (bow(0.5) - 120.0).abs() < 1e-9);
        assert_eq!(evaluate("t.p = math.clamp((q.anim_time - 0.2) / 0.8, 0, 1); return 2 * t.p - -1;", 0.6), 2.0);
    }
}

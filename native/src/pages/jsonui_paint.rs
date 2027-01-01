//! Draws placed controls into a picture: images with their UV, slicing, tiling and clipping, and labels as bars.
use super::{jsonui_layout::*, jsonui_tree::pair};
use image::RgbaImage;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// Textures by their reference without an extension; None when neither the pack nor vanilla has one.
pub type Textures = HashMap<String, Option<RgbaImage>>;

pub fn texture_key(path: &str) -> &str {
    let path = path.trim_start_matches('/');
    [".png", ".tga", ".jpg", ".jpeg"].iter().find_map(|e| path.strip_suffix(e)).unwrap_or(path)
}

/// Whether each control and everything around it is visible.
pub fn visible(placed: &[Placed]) -> Vec<bool> {
    let mut out: Vec<bool> = vec![];
    for p in placed {
        out.push(p.node.visible.get() && p.parent.is_none_or(|i| out[i]));
    }
    out
}

fn texture<'a>(p: &'a Placed) -> Option<&'a str> {
    p.node.text("texture").filter(|t| p.node.kind == "image" && !t.is_empty()).map(texture_key)
}

/// Every texture these controls name.
pub fn wanted(placed: &[Placed]) -> BTreeSet<String> {
    placed.iter().filter_map(texture).map(str::to_owned).collect()
}

struct Canvas {
    width: usize,
    height: usize,
    /// Premultiplied RGBA.
    pixels: Vec<u8>,
}

/// One rectangle of a texture stretched over one rectangle of the canvas, both as [x0, y0, x1, y1].
struct Quad {
    to: [f64; 4],
    from: [f64; 4],
}

fn mul(a: u8, b: u8) -> u8 {
    ((a as u32 * b as u32 + 127) / 255) as u8
}

impl Canvas {
    fn quad(&mut self, q: &Quad, clip: [f64; 4], tint: [u8; 4], sample: &dyn Fn(f64, f64) -> [u8; 4]) {
        let [x0, y0, x1, y1] = q.to.map(f64::round);
        let range = |low: f64, high: f64, clip_low: f64, clip_high: f64, size: usize| {
            (low.max(clip_low.round()).max(0.0) as usize)..(high.min(clip_high.round()).clamp(0.0, size as f64) as usize)
        };
        for y in range(y0, y1, clip[1], clip[3], self.height) {
            let v = q.from[1] + (q.from[3] - q.from[1]) * (y as f64 + 0.5 - y0) / (y1 - y0);
            for x in range(x0, x1, clip[0], clip[2], self.width) {
                let u = q.from[0] + (q.from[2] - q.from[0]) * (x as f64 + 0.5 - x0) / (x1 - x0);
                let texel = sample(u, v);
                let alpha = mul(texel[3], tint[3]);
                if alpha == 0 {
                    continue;
                }
                let at = (y * self.width + x) * 4;
                let to = &mut self.pixels[at..at + 4];
                for c in 0..3 {
                    to[c] = mul(mul(texel[c], tint[c]), alpha).saturating_add(mul(to[c], 255 - alpha));
                }
                to[3] = alpha.saturating_add(mul(to[3], 255 - alpha));
            }
        }
    }
}

/// Paints everything visible, `px` pixels to one interface unit. The result is premultiplied RGBA.
pub fn paint(placed: &[Placed], px: f64, size: [usize; 2], textures: &Textures) -> Vec<u8> {
    let mut canvas = Canvas { width: size[0], height: size[1], pixels: vec![0; size[0] * size[1] * 4] };
    let shown = visible(placed);
    let mut order: Vec<usize> = (0..placed.len()).filter(|i| shown[*i]).collect();
    order.sort_by_key(|i| placed[*i].layer);
    for p in order.into_iter().map(|i| &placed[i]) {
        let [r, g, b, a] = color(p.node.props.get("color"));
        let alpha = a * p.node.number("alpha").unwrap_or(1.0) * p.alpha;
        let mut tint = [r, g, b, alpha].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        let clip = p.clip.map_or([0.0, 0.0, f64::MAX, f64::MAX], |c| [c[0], c[1], c[0] + c[2], c[1] + c[3]].map(|v| v * px));
        let quads;
        let sample: Box<dyn Fn(f64, f64) -> [u8; 4]>;
        if p.node.kind == "label" {
            tint[3] /= 2;
            quads = bars(p);
            sample = Box::new(|_, _| [255; 4]);
        } else if let Some(Some(image)) = texture(p).and_then(|t| textures.get(t)) {
            quads = picture(p, [image.width() as f64, image.height() as f64]);
            let edge = [image.width() as i64 - 1, image.height() as i64 - 1];
            sample = Box::new(move |u, v| image.get_pixel((u.floor() as i64).clamp(0, edge[0]) as u32, (v.floor() as i64).clamp(0, edge[1]) as u32).0);
        } else {
            continue;
        }
        for q in quads {
            canvas.quad(&Quad { to: q.to.map(|v| v * px), ..q }, clip, tint, &*sample);
        }
    }
    canvas.pixels
}

fn color(v: Option<&Value>) -> [f64; 4] {
    let part = |i: usize| v.and_then(|v| v.get(i)).and_then(Value::as_f64).unwrap_or(1.0);
    [0, 1, 2, 3].map(part)
}

/// Without the game's font a line of text is a bar over the middle 60% of its rows.
fn bars(p: &Placed) -> Vec<Quad> {
    let [x, y, w, _] = p.rect;
    let scale = font_scale(p.node);
    let align = match p.node.text("text_alignment") {
        Some("center") => 0.5,
        Some("right") => 1.0,
        _ => 0.0,
    };
    let mut top = y;
    lines(p.node).into_iter().map(|line| {
        let line = line / scale;
        let rows = wrapped(line, w, 1.0);
        let wide = if rows > 1.0 { (w / CHAR[0] + 0.0001).floor() * CHAR[0] } else { line };
        let (left, high) = (x + (w - wide) * align, rows * CHAR[1]);
        let bar = [left, top + high * 0.2, left + wide, top + high * 0.8];
        top += high;
        Quad { to: bar, from: [0.0, 0.0, 1.0, 1.0] }
    }).collect()
}

fn picture(p: &Placed, texture: [f64; 2]) -> Vec<Quad> {
    let node = p.node;
    let [x, y, w, h] = p.rect;
    let uv = pair(node.props.get("uv")).unwrap_or([0.0, 0.0]);
    let part = pair(node.props.get("uv_size")).unwrap_or(texture);
    let from = [uv[0], uv[1], uv[0] + part[0], uv[1] + part[1]];
    let whole = [x, y, x + w, y + h];
    if part[0] <= 0.0 || part[1] <= 0.0 || w <= 0.0 || h <= 0.0 {
        return vec![];
    }
    if let Some(edge) = slices(node.props.get("nineslice_size")) {
        return sliced(whole, from, edge);
    }
    if let Some(tiled) = node.props.get("tiled").filter(|t| **t != Value::Bool(false)) {
        let scale = pair(node.props.get("tiled_scale")).unwrap_or([1.0, 1.0]);
        let along = |axis: &str| tiled.as_str().is_none_or(|t| t == axis);
        let step = [if along("x") { part[0] * scale[0] } else { w }, if along("y") { part[1] * scale[1] } else { h }];
        let count = [0, 1].map(|a| ([w, h][a] / step[a]).ceil().min(4096.0) as usize);
        return (0..count[1]).flat_map(|j| (0..count[0]).map(move |i| [i as f64, j as f64])).map(|cell| {
            let low = [x + cell[0] * step[0], y + cell[1] * step[1]];
            let shown = [(x + w - low[0]).min(step[0]) / step[0], (y + h - low[1]).min(step[1]) / step[1]];
            Quad {
                to: [low[0], low[1], low[0] + shown[0] * step[0], low[1] + shown[1] * step[1]],
                from: [from[0], from[1], from[0] + shown[0] * part[0], from[1] + shown[1] * part[1]],
            }
        }).collect();
    }
    if let (Some(side), Some(ratio)) = (node.text("clip_direction"), node.number("clip_ratio")) {
        return vec![clipped(whole, from, side, 1.0 - ratio.clamp(0.0, 1.0))];
    }
    let (fit, fill) = ([w / part[0], h / part[1]], node.props.get("fill") == Some(&Value::Bool(true)));
    if fill {
        let scale = fit[0].max(fit[1]);
        let seen = [w / scale, h / scale];
        let low = [uv[0] + (part[0] - seen[0]) / 2.0, uv[1] + (part[1] - seen[1]) / 2.0];
        return vec![Quad { to: whole, from: [low[0], low[1], low[0] + seen[0], low[1] + seen[1]] }];
    }
    if node.props.get("keep_ratio") == Some(&Value::Bool(false)) {
        return vec![Quad { to: whole, from }];
    }
    let scale = fit[0].min(fit[1]);
    let half = [part[0] * scale / 2.0, part[1] * scale / 2.0];
    let mid = [x + w / 2.0, y + h / 2.0];
    vec![Quad { to: [mid[0] - half[0], mid[1] - half[1], mid[0] + half[0], mid[1] + half[1]], from }]
}

/// The uncut edges of a nine-slice picture: left, top, right, bottom.
fn slices(v: Option<&Value>) -> Option<[f64; 4]> {
    let v = v?;
    if let Some(n) = v.as_f64() {
        return Some([n; 4]).filter(|_| n > 0.0);
    }
    let part = |i: usize| v.get(i).and_then(Value::as_f64);
    Some([part(0)?, part(1)?, part(2)?, part(3)?])
}

fn sliced(to: [f64; 4], from: [f64; 4], edge: [f64; 4]) -> Vec<Quad> {
    let cuts = |a: usize, r: [f64; 4]| [r[a], r[a] + edge[a], r[a + 2] - edge[a + 2], r[a + 2]];
    let (tx, ty, fx, fy) = (cuts(0, to), cuts(1, to), cuts(0, from), cuts(1, from));
    (0..9).map(|i| (i % 3, i / 3)).map(|(i, j)| Quad {
        to: [tx[i], ty[j], tx[i + 1], ty[j + 1]],
        from: [fx[i], fy[j], fx[i + 1], fy[j + 1]],
    }).collect()
}

/// Keeps `part` of a picture at the side it is named after.
fn clipped(to: [f64; 4], from: [f64; 4], side: &str, part: f64) -> Quad {
    let keep = |r: [f64; 4]| match side {
        "left" => [r[0], r[1], r[0] + (r[2] - r[0]) * part, r[3]],
        "right" => [r[2] - (r[2] - r[0]) * part, r[1], r[2], r[3]],
        "up" => [r[0], r[1], r[2], r[1] + (r[3] - r[1]) * part],
        "down" => [r[0], r[3] - (r[3] - r[1]) * part, r[2], r[3]],
        _ => r,
    };
    Quad { to: keep(to), from: keep(from) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::jsonui_tree::tests::catalog;
    use image::Rgba;

    /// Draws one control on a 16 by 8 screen with a 4 by 4 texture whose red and green are its x and y.
    fn draw(control: &str) -> impl Fn(usize, usize) -> [u8; 4] {
        let ui = format!(r#"{{ "namespace": "t", "main": {{ "type": "screen", "controls": [ {{ "a": {control} }} ] }} }}"#);
        let (root, _) = catalog(&ui, None).build("t.main", &Default::default());
        let root = root.unwrap();
        let image = RgbaImage::from_fn(4, 4, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        let textures = Textures::from([("textures/t".to_owned(), Some(image))]);
        let pixels = paint(&place(&root, [16.0, 8.0]), 1.0, [16, 8], &textures);
        move |x, y| pixels[(y * 16 + x) * 4..][..4].try_into().unwrap()
    }

    #[test]
    fn pictures_keep_their_shape() {
        let at = draw(r#"{ "type": "image", "texture": "textures/t.png" }"#);
        assert_eq!([at(3, 0), at(4, 0), at(11, 7), at(12, 7)], [[0; 4], [0, 0, 0, 255], [3, 3, 0, 255], [0; 4]]);
        let at = draw(r#"{ "type": "image", "texture": "textures/t", "keep_ratio": false }"#);
        assert_eq!([at(0, 0), at(15, 7)], [[0, 0, 0, 255], [3, 3, 0, 255]]);
        let at = draw(r#"{ "type": "image", "texture": "textures/t", "uv": [2, 1], "uv_size": [2, 1] }"#);
        assert_eq!([at(0, 0), at(15, 7)], [[2, 1, 0, 255], [3, 1, 0, 255]]);
    }

    #[test]
    fn slices_tiles_and_clips() {
        let at = draw(r#"{ "type": "image", "texture": "textures/t", "nineslice_size": 1 }"#);
        assert_eq!([0, 1, 7, 8, 14, 15].map(|x| at(x, 0)[0]), [0, 1, 1, 2, 2, 3]);
        let at = draw(r#"{ "type": "image", "texture": "textures/t", "tiled": true }"#);
        assert_eq!([at(5, 6), at(15, 7)], [[1, 2, 0, 255], [3, 3, 0, 255]]);
        let at = draw(r#"{ "type": "image", "texture": "textures/t", "clip_direction": "right", "clip_ratio": 0.25 }"#);
        assert_eq!([at(3, 0), at(4, 0), at(15, 0)], [[0; 4], [1, 0, 0, 255], [3, 0, 0, 255]]);
    }

    #[test]
    fn text_becomes_half_clear_bars() {
        let at = draw(r#"{ "type": "label", "text": "ab", "color": [1, 0, 0] }"#);
        assert_eq!([at(1, 4), at(2, 4), at(13, 4), at(14, 4), at(5, 0)], [[0; 4], [127, 0, 0, 127], [127, 0, 0, 127], [0; 4], [0; 4]]);
    }
}

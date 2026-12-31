//! Turns a pack's sky textures into the cube the Pack Viewer's camera looks around in.
use super::viewer_gl::Sky;
use crate::look::data_uri;
use image::{Rgba, RgbaImage, imageops};
use serde_json::Value;
use std::sync::Arc;

/// How a face is turned (clockwise) and mirrored to fit the cube, by its cubemap number.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Face {
    pub turn: u16,
    pub flip: bool,
}

const fn turned(turn: u16) -> Face {
    Face { turn, flip: false }
}

pub const FACES: [Face; 6] = [turned(0), turned(0), turned(0), turned(0), turned(90), turned(270)];
/// The cubemap number of each side, in OpenGL's order: right, left, top, bottom, front, behind.
const SIDES: [usize; 6] = [2, 0, 4, 5, 1, 3];
/// The largest face outside fullscreen.
pub const SMALL: u32 = 512;

const ZENITH: [f32; 3] = [58.0, 124.0, 194.0];
const HORIZON: [f32; 3] = [188.0, 217.0, 242.0];
const NADIR: [f32; 3] = [111.0, 143.0, 106.0];

pub fn has_faces(tex: &Value) -> bool {
    (0..6).any(|i| tex[format!("cubemap{i}")].as_str().is_some_and(|s| !s.is_empty()))
}

/// One side of the plain daylight sky, shown while a sky loads and where a pack has none.
fn gradient(size: u32, side: usize) -> RgbaImage {
    RgbaImage::from_fn(size, size, |_, y| {
        let k = match side {
            2 => 0.0,
            3 => 1.0,
            _ => (y as f32 + 0.5) / size as f32,
        };
        let (a, b, f) = if k < 0.55 { (ZENITH, HORIZON, k / 0.55) } else { (HORIZON, NADIR, (k - 0.55) / 0.45) };
        let c: [u8; 3] = std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * f).round() as u8);
        Rgba([c[0], c[1], c[2], 255])
    })
}

pub fn fallback() -> Arc<Sky> {
    Sky::new(std::array::from_fn(|side| gradient(128, side)))
}

pub fn build(tex: &Value, faces: &[Face; 6], cap: Option<u32>) -> Arc<Sky> {
    let mut images = SIDES.map(|n| {
        let data = data_uri(tex[format!("cubemap{n}")].as_str()?)?;
        let mut img = image::load_from_memory(&data).ok()?.into_rgba8();
        img = match faces[n].turn {
            90 => imageops::rotate90(&img),
            180 => imageops::rotate180(&img),
            270 => imageops::rotate270(&img),
            _ => img,
        };
        if faces[n].flip {
            imageops::flip_horizontal_in_place(&mut img);
        }
        Some(img)
    });
    let native = images.iter().flatten().map(|i| i.width()).fold(128, u32::max);
    // OpenGL needs six squares of one size.
    let size = native.min(cap.unwrap_or(4096));
    Sky::new(std::array::from_fn(|side| match images[side].take() {
        Some(img) if img.dimensions() == (size, size) => img,
        Some(img) => imageops::resize(&img, size, size, imageops::FilterType::Triangle),
        None => gradient(size, side),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::to_data_uri;
    use serde_json::json;

    #[test]
    fn faces_land_on_their_sides_turned_and_mirrored() {
        // Red in the top left corner, blue elsewhere.
        let img = RgbaImage::from_fn(128, 128, |x, y| if x < 64 && y < 64 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 0, 255, 255]) });
        let mut png = std::io::Cursor::new(vec![]);
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let uri = to_data_uri("image/png", png.get_ref());
        let tex = json!({ "cubemap2": uri, "cubemap4": uri, "cubemap5": "" });
        assert!(has_faces(&tex) && !has_faces(&json!({ "cubemap0": "" })));
        let mut faces = FACES;
        faces[2].flip = true;
        let sky = build(&tex, &faces, Some(64));
        let out = sky.take().unwrap();
        let red = |side: usize, x, y| out[side].get_pixel(x, y)[0] > 200;
        assert!(out.iter().all(|f| f.dimensions() == (64, 64)));
        assert!(red(0, 60, 3) && !red(0, 3, 3), "the right side is mirrored");
        assert!(red(2, 60, 3) && !red(2, 3, 60), "the top is turned a quarter clockwise");
        assert_eq!(out[1].get_pixel(0, 0).0, [60, 125, 195, 255], "a missing side is daylight");
        assert_eq!(out[3].get_pixel(5, 5).0, [111, 143, 106, 255]);
    }
}

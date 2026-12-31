//! Pixel work for the Pack Editor, on straight RGBA, with the maths of utils/image.js and utils/hue.js.
use std::sync::Arc;

pub type Px = [u8; 4];

/// A picture whose copies share every row that is still the same, so an undo step holds only the rows it changed.
/// A fully transparent pixel is always [0; 4], as on a browser canvas.
#[derive(Clone, Default)]
pub struct Img {
    pub w: usize,
    rows: Vec<Arc<[Px]>>,
}

fn same(a: &Arc<[Px]>, b: &Arc<[Px]>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

impl PartialEq for Img {
    fn eq(&self, o: &Self) -> bool {
        self.w == o.w && self.h() == o.h() && self.rows.iter().zip(&o.rows).all(|(a, b)| same(a, b))
    }
}

impl Img {
    pub fn from_rgba(w: usize, rgba: &[u8]) -> Self {
        let rows = rgba.chunks_exact(w * 4).map(|r| r.as_chunks().0.iter().map(|p| if p[3] == 0 { [0; 4] } else { *p }).collect()).collect();
        Self { w, rows }
    }

    pub fn decode(data: &[u8]) -> Result<Self, String> {
        let img = image::load_from_memory(data).map_err(|e| e.to_string())?.into_rgba8();
        Ok(Self::from_rgba(img.width() as usize, &img))
    }

    pub fn blank(w: usize, h: usize) -> Self {
        Self { w, rows: vec![vec![[0; 4]; w].into(); h] }
    }

    pub fn h(&self) -> usize {
        self.rows.len()
    }

    pub fn row(&self, y: usize) -> &[Px] {
        &self.rows[y]
    }

    pub fn row_mut(&mut self, y: usize) -> &mut [Px] {
        Arc::make_mut(&mut self.rows[y])
    }

    /// Takes over a row of `o`. Returns whether it looks different.
    fn adopt(&mut self, y: usize, row: Arc<[Px]>) -> bool {
        if same(&self.rows[y], &row) {
            return false;
        }
        self.rows[y] = row;
        true
    }

    pub fn rgba(&self) -> Vec<u8> {
        self.rows.iter().flat_map(|r| r.as_flattened()).copied().collect()
    }

    /// Runs `f` on every row, on several threads when the picture is big.
    fn each_row(&mut self, f: impl Fn(usize, &mut [Px]) + Sync) {
        let threads = if self.w * self.h() < 1 << 16 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get().min(8)) };
        let chunk = self.h().div_ceil(threads).max(1);
        std::thread::scope(|s| {
            for (i, rows) in self.rows.chunks_mut(chunk).enumerate() {
                let f = &f;
                let mut run = move || rows.iter_mut().enumerate().for_each(|(y, r)| f(i * chunk + y, Arc::make_mut(r)));
                if threads == 1 { run() } else { _ = s.spawn(run) }
            }
        });
    }

    /// Nearest-neighbour scaling, sampling pixel centres as a canvas does with smoothing off.
    pub fn resized(&self, w: usize, h: usize) -> Self {
        let from = |i: usize, new: usize, old: usize| (2 * i + 1) * old / (2 * new);
        let rows = (0..h).map(|y| {
            let row = self.row(from(y, h, self.h()));
            (0..w).map(|x| row[from(x, w, self.w)]).collect()
        });
        Self { w, rows: rows.collect() }
    }

    /// The same pixels on a canvas of another size, from the top left corner.
    pub fn on_canvas(&self, w: usize, h: usize) -> Self {
        let mut out = Self::blank(w, h);
        out.draw(self, 0, 0);
        out
    }

    pub fn draw(&mut self, img: &Img, x: i64, y: i64) {
        for sy in 0..img.h() {
            let Ok(dy) = usize::try_from(y + sy as i64) else { continue };
            if dy >= self.h() {
                break;
            }
            let row = self.row_mut(dy);
            for (sx, p) in img.row(sy).iter().enumerate() {
                if let Some(d) = usize::try_from(x + sx as i64).ok().and_then(|x| row.get_mut(x)) {
                    over(d, *p);
                }
            }
        }
    }

    /// Clears every pixel where `mask` equals `on`.
    pub fn clear(&mut self, mask: &[bool], on: bool) {
        let w = self.w;
        self.each_row(|y, row| row.iter_mut().zip(&mask[y * w..]).filter(|(_, m)| **m == on).for_each(|(p, _)| *p = [0; 4]));
    }

    /// The bytes to store at `path`. A .tga keeps its format, because PNG data under that name can no longer be read.
    pub fn encode(&self, path: &str) -> Result<Vec<u8>, String> {
        use image::ImageEncoder;
        if path.to_lowercase().ends_with(".tga") {
            let ([w0, w1], [h0, h1]) = ((self.w as u16).to_le_bytes(), (self.h() as u16).to_le_bytes());
            let mut out = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, w0, w1, h0, h1, 32, 8];
            out.extend(self.rows.iter().rev().flat_map(|r| r.iter()).flat_map(|[r, g, b, a]| [b, g, r, a]));
            return Ok(out);
        }
        let mut out = vec![];
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(&self.rgba(), self.w as u32, self.h() as u32, image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        Ok(out)
    }
}

/// Paints one colour over a pixel.
fn over(d: &mut Px, s: Px) {
    if s[3] == 255 {
        *d = s;
        return;
    }
    let (sa, da) = (s[3] as f64 / 255.0, d[3] as f64 / 255.0);
    let out = sa + da * (1.0 - sa);
    if out > 0.0 {
        for i in 0..3 {
            d[i] = ((s[i] as f64 * sa + d[i] as f64 * da * (1.0 - sa)) / out).round() as u8;
        }
    }
    d[3] = (out * 255.0).round() as u8;
}

#[derive(Clone, Copy)]
pub enum Dab {
    Paint(Px),
    /// How much opacity goes away, 0 to 1.
    Erase(f64),
}

/// One brush or eraser mark, `size` pixels wide.
pub fn stamp(img: &mut Img, mask: Option<&[bool]>, [cx, cy]: [f64; 2], size: u32, dab: Dab) {
    let [cx, cy] = if size == 1 { [cx.floor(), cy.floor()] } else { [cx, cy] };
    let r = (size as f64 / 2.0).max(0.5);
    let w = img.w;
    let span = |c: f64, max: usize| (c - r).floor().max(0.0) as usize..((c + r).ceil() + 1.0).clamp(0.0, max as f64) as usize;
    for y in span(cy, img.h()) {
        let row = img.row_mut(y);
        for x in span(cx, w) {
            let (dx, dy) = (x as f64 - cx, y as f64 - cy);
            if dx * dx + dy * dy > r * r || mask.is_some_and(|m| !m[y * w + x]) {
                continue;
            }
            match dab {
                Dab::Paint(c) => over(&mut row[x], c),
                Dab::Erase(strength) => {
                    let a = (row[x][3] as f64 * (1.0 - strength)).round() as u8;
                    row[x] = if a == 0 { [0; 4] } else { [row[x][0], row[x][1], row[x][2], a] };
                }
            }
        }
    }
}

/// The pixels close in colour to the one at `x`, `y`: connected ones, or all of them when `global`.
pub fn similar(img: &Img, x: f64, y: f64, tolerance: u32, global: bool) -> Vec<bool> {
    let (w, h) = (img.w, img.h());
    let mut mask = vec![false; w * h];
    if x < 0.0 || y < 0.0 || x as usize >= w || y as usize >= h {
        return mask;
    }
    let (x, y) = (x as usize, y as usize);
    let target = img.row(y)[x];
    let max = (tolerance as f64 / 100.0 * 441.67).powi(2);
    let close = |x: usize, y: usize| {
        let p = img.row(y)[x];
        let d: i32 = (0..4).map(|i| (p[i] as i32 - target[i] as i32).pow(2)).sum();
        d as f64 <= max
    };
    if global {
        for (i, m) in mask.iter_mut().enumerate() {
            *m = close(i % w, i / w);
        }
        return mask;
    }
    let mut stack = vec![(x, y)];
    mask[y * w + x] = true;
    while let Some((x, y)) = stack.pop() {
        for (x, y) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
            if x < w && y < h && !mask[y * w + x] && close(x, y) {
                mask[y * w + x] = true;
                stack.push((x, y));
            }
        }
    }
    mask
}

pub fn fill(img: &mut Img, mask: &[bool], color: Px) {
    let w = img.w;
    img.each_row(|y, row| row.iter_mut().zip(&mask[y * w..]).filter(|(_, m)| **m).for_each(|(p, _)| over(p, color)));
}

pub fn gradient(img: &mut Img, mask: Option<&[bool]>, [[x0, y0], [x1, y1]]: [[f64; 2]; 2], colors: [Px; 2], radial: bool) {
    let (vx, vy) = (x1 - x0, y1 - y0);
    let or1 = |v: f64| if v == 0.0 { 1.0 } else { v };
    let (len2, reach) = (or1(vx * vx + vy * vy), or1(vx.abs().max(vy.abs())));
    let w = img.w;
    img.each_row(|y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            if mask.is_some_and(|m| !m[y * w + x]) {
                continue;
            }
            let (dx, dy) = (x as f64 - x0, y as f64 - y0);
            let t = if radial { (dx * dx + dy * dy).sqrt() / reach } else { (dx * vx + dy * vy) / len2 }.clamp(0.0, 1.0);
            over(p, std::array::from_fn(|i| (colors[0][i] as f64 + (colors[1][i] as f64 - colors[0][i] as f64) * t).round() as u8));
        }
    });
}

/// The Adjust Color dialog's numbers. `amount` is a percentage.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Adjust {
    pub hue: i32,
    pub sat: i32,
    pub bright: i32,
    pub tint: [u8; 3],
    pub amount: i32,
}

impl Adjust {
    pub fn active(&self) -> bool {
        self.hue != 0 || self.sat != 0 || self.bright != 0 || self.amount > 0
    }

    fn pixel(&self, p: Px) -> Px {
        let [mut r, mut g, mut b, a] = p.map(|c| c as f64);
        if self.amount > 0 {
            let t = (self.amount as f64 / 100.0).min(1.0);
            let peak = (*self.tint.iter().max().unwrap()).max(1) as f64;
            let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
            let pull = |c: f64, to: u8| (c + ((to as f64 / peak * lum * 255.0).round().min(255.0) - c) * t).round();
            (r, g, b) = (pull(r, self.tint[0]), pull(g, self.tint[1]), pull(b, self.tint[2]));
        }
        let [h, s, v] = rgb_to_hsv([r, g, b]);
        let h = ((h + self.hue as f64) % 360.0 + 360.0) % 360.0;
        let [r, g, b] = hsv_to_rgb([h, (s + self.sat as f64).clamp(0.0, 100.0), (v + self.bright as f64).clamp(0.0, 100.0)]);
        [r, g, b, a as u8]
    }

    pub fn apply(&self, img: &mut Img, mask: Option<&[bool]>) {
        recolor(img, mask, |p| self.pixel(p));
    }
}

fn recolor(img: &mut Img, mask: Option<&[bool]>, f: impl Fn(Px) -> Px + Sync) {
    let w = img.w;
    img.each_row(|y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            if p[3] != 0 && mask.is_none_or(|m| m[y * w + x]) {
                *p = f(*p);
            }
        }
    });
}

pub fn sepia(img: &mut Img, mask: Option<&[bool]>) {
    recolor(img, mask, |[r, g, b, a]| {
        let (r, g, b) = (r as f64, g as f64, b as f64);
        let mix = |x: f64, y: f64, z: f64| (x * r + y * g + z * b).round().min(255.0) as u8;
        [mix(0.393, 0.769, 0.189), mix(0.349, 0.686, 0.168), mix(0.272, 0.534, 0.131), a]
    });
}

// The divisions stay in the order of utils/hue.js, so rounding falls the same way.
fn rgb_to_hsv(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|c| c / 255.0);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h * 360.0, if max == 0.0 { 0.0 } else { d / max } * 100.0, max * 100.0]
}

fn hsv_to_rgb([h, s, v]: [f64; 3]) -> [u8; 3] {
    let (h, s, v) = (h / 360.0, s / 100.0, v / 100.0);
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    match i as u32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
    .map(|c| (c * 255.0).round() as u8)
}

/// Reads a typed colour as utils/image.js does: what is not a number is white.
pub fn hex_to_rgb(hex: &str) -> [u8; 3] {
    let mut h = hex.replacen('#', "", 1);
    if h.chars().count() == 3 {
        h = h.chars().flat_map(|c| [c, c]).collect();
    }
    let digits: String = h.trim_start().chars().take_while(char::is_ascii_hexdigit).collect();
    if digits.is_empty() {
        return [255; 3];
    }
    let n = digits.chars().fold(0u32, |n, c| (n << 4) | c.to_digit(16).unwrap());
    [(n >> 16) as u8, (n >> 8) as u8, n as u8]
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Blend {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Add,
    Difference,
    Exclusion,
    ColorDodge,
    ColorBurn,
    SoftLight,
    HardLight,
}

pub const BLENDS: [(Blend, &str); 13] = [
    (Blend::Normal, "Normal"),
    (Blend::Multiply, "Multiply"),
    (Blend::Screen, "Screen"),
    (Blend::Overlay, "Overlay"),
    (Blend::Darken, "Darken"),
    (Blend::Lighten, "Lighten"),
    (Blend::Add, "Add"),
    (Blend::Difference, "Difference"),
    (Blend::Exclusion, "Exclusion"),
    (Blend::ColorDodge, "Color Dodge"),
    (Blend::ColorBurn, "Color Burn"),
    (Blend::SoftLight, "Soft Light"),
    (Blend::HardLight, "Hard Light"),
];

impl Blend {
    /// The W3C formula for one channel: backdrop `b`, source `s`.
    fn channel(self, b: f64, s: f64) -> f64 {
        match self {
            Blend::Normal | Blend::Add => s,
            Blend::Multiply => b * s,
            Blend::Screen => b + s - b * s,
            Blend::Overlay => Blend::HardLight.channel(s, b),
            Blend::Darken => b.min(s),
            Blend::Lighten => b.max(s),
            Blend::Difference => (b - s).abs(),
            Blend::Exclusion => b + s - 2.0 * b * s,
            Blend::ColorDodge if b == 0.0 => 0.0,
            Blend::ColorDodge if s == 1.0 => 1.0,
            Blend::ColorDodge => (b / (1.0 - s)).min(1.0),
            Blend::ColorBurn if b == 1.0 => 1.0,
            Blend::ColorBurn if s == 0.0 => 0.0,
            Blend::ColorBurn => 1.0 - ((1.0 - b) / s).min(1.0),
            Blend::SoftLight if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
            Blend::SoftLight => {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
            Blend::HardLight if s <= 0.5 => 2.0 * b * s,
            Blend::HardLight => Blend::Screen.channel(b, 2.0 * s - 1.0),
        }
    }

    fn mix(self, d: &mut Px, s: Px, opacity: f64) {
        let (sa, da) = (s[3] as f64 / 255.0 * opacity, d[3] as f64 / 255.0);
        if sa == 0.0 {
            return;
        }
        let out = if self == Blend::Add { (sa + da).min(1.0) } else { sa + da * (1.0 - sa) };
        for i in 0..3 {
            let (cs, cb) = (s[i] as f64 / 255.0, d[i] as f64 / 255.0);
            let c = if self == Blend::Add {
                (sa * cs + da * cb).min(1.0)
            } else {
                sa * (1.0 - da) * cs + sa * da * self.channel(cb, cs) + (1.0 - sa) * da * cb
            };
            d[i] = (c / out * 255.0).round().min(255.0) as u8;
        }
        d[3] = (out * 255.0).round() as u8;
        if d[3] == 0 {
            *d = [0; 4];
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Layer {
    pub id: u32,
    pub name: String,
    pub visible: bool,
    pub opacity: u8,
    pub blend: Blend,
    pub img: Img,
}

impl Layer {
    pub fn new(id: u32, name: impl Into<String>, img: Img) -> Self {
        Self { id, name: name.into(), visible: true, opacity: 100, blend: Blend::Normal, img }
    }
}

/// Redraws `onto` from the layers, bottom first. Returns the rows that changed.
pub fn composite(onto: &mut Img, layers: &[Layer]) -> std::ops::Range<usize> {
    let shown: Vec<_> = layers.iter().filter(|l| l.visible).collect();
    let (w, h) = (layers[0].img.w, layers[0].img.h());
    let blank: Arc<[Px]> = vec![[0; 4]; w].into();
    let mut changed = usize::MAX..0;
    for y in 0..h {
        let row = match shown[..] {
            // A lone plain layer lends its rows, so a texture without layers is in memory only once.
            [l] if l.opacity == 100 => l.img.rows[y].clone(),
            _ => {
                let mut row = blank.clone();
                for l in &shown {
                    let to = Arc::make_mut(&mut row);
                    to.iter_mut().zip(l.img.row(y)).for_each(|(d, s)| l.blend.mix(d, *s, l.opacity as f64 / 100.0));
                }
                row
            }
        };
        if onto.adopt(y, row) {
            changed = changed.start.min(y)..y + 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: usize, px: &[Px]) -> Img {
        Img::from_rgba(w, px.as_flattened())
    }

    #[test]
    fn brush_blends_like_the_browser_and_respects_the_mask() {
        let mut a = img(3, &[[10, 20, 30, 255], [0, 0, 0, 0], [100, 100, 100, 128]]);
        stamp(&mut a, None, [0.7, 0.2], 1, Dab::Paint([200, 0, 0, 128]));
        assert_eq!(a.row(0)[0], [105, 10, 15, 255]);
        stamp(&mut a, Some(&[true, false, true]), [1.0, 0.0], 4, Dab::Paint([1, 2, 3, 255]));
        assert_eq!(a.row(0), [[1, 2, 3, 255], [0; 4], [1, 2, 3, 255]]);
        stamp(&mut a, None, [0.0, 0.0], 1, Dab::Erase(0.5));
        stamp(&mut a, None, [2.0, 0.0], 1, Dab::Erase(1.0));
        assert_eq!(a.row(0), [[1, 2, 3, 128], [0; 4], [0; 4]]);
        // A mark that hangs over the edge, or lies outside, is safe.
        stamp(&mut a, None, [-40.0, 90.0], 7, Dab::Erase(1.0));
        assert_eq!(a.row(0)[0], [1, 2, 3, 128]);
    }

    #[test]
    fn brush_shape_matches_the_radius_rule() {
        let mut a = Img::blank(5, 5);
        stamp(&mut a, None, [2.0, 2.0], 4, Dab::Paint([9, 9, 9, 255]));
        let on: Vec<_> = (0..5).map(|y| a.row(y).iter().filter(|p| p[3] > 0).count()).collect();
        assert_eq!(on, [1, 3, 5, 3, 1]);
    }

    #[test]
    fn wand_takes_connected_or_all_similar_pixels() {
        let (r, k) = ([255, 0, 0, 255], [0, 0, 0, 255]);
        let a = img(3, &[r, k, r, r, k, [250, 0, 0, 255]]);
        assert_eq!(similar(&a, 0.0, 0.0, 0, false), [true, false, false, true, false, false]);
        assert_eq!(similar(&a, 0.0, 0.0, 0, true), [true, false, true, true, false, false]);
        assert_eq!(similar(&a, 2.0, 0.0, 2, false), [false, false, true, false, false, true]);
        assert!(!similar(&a, 3.0, 0.0, 100, true).contains(&true));
    }

    #[test]
    fn gradients_run_between_their_ends() {
        let mut a = Img::blank(5, 1);
        gradient(&mut a, None, [[0.0, 0.0], [4.0, 0.0]], [[0, 0, 0, 255], [255, 255, 255, 255]], false);
        assert_eq!(a.row(0).iter().map(|p| p[0]).collect::<Vec<_>>(), [0, 64, 128, 191, 255]);
        gradient(&mut a, Some(&[true, true, false, true, true]), [[2.0, 0.0], [4.0, 0.0]], [[0, 0, 0, 255], [200, 0, 0, 255]], true);
        assert_eq!(a.row(0).iter().map(|p| p[0]).collect::<Vec<_>>(), [200, 100, 128, 100, 200]);
    }

    /// Expected values come from running utils/hue.js in Node on the same pixels.
    #[test]
    fn colour_adjustments_match_hue_js() {
        let src = [[200, 100, 50, 255], [17, 230, 99, 40], [128, 128, 128, 255], [9, 9, 200, 1], [0, 0, 0, 0]];
        let run = |a: Adjust| { let mut i = img(5, &src); a.apply(&mut i, None); i.row(0).to_vec() };
        let shifted = run(Adjust { hue: 47, sat: -20, bright: 15, ..Default::default() });
        let tinted = run(Adjust { hue: -130, sat: 10, bright: -5, tint: [255, 51, 85], amount: 60 });
        let mut s = img(5, &src);
        sepia(&mut s, None);
        assert_eq!(shifted, HUE_SHIFT);
        assert_eq!(tinted, HUE_TINT);
        assert_eq!(s.row(0), HUE_SEPIA);
        let mut m = img(5, &src);
        Adjust { hue: 90, ..Default::default() }.apply(&mut m, Some(&[false; 5]));
        assert!(m == img(5, &src));
    }
    const HUE_SHIFT: [Px; 5] = [[223, 238, 107, 255], [70, 224, 255, 40], [166, 166, 166, 255], [199, 58, 238, 1], [0, 0, 0, 0]];
    const HUE_TINT: [Px; 5] = [[27, 36, 141, 255], [97, 52, 90, 40], [49, 71, 115, 255], [0, 73, 2, 1], [0, 0, 0, 0]];
    const HUE_SEPIA: [Px; 5] = [[165, 147, 114, 255], [202, 180, 140, 40], [173, 154, 120, 255], [48, 43, 33, 1], [0, 0, 0, 0]];

    #[test]
    fn typed_colours() {
        assert_eq!(hex_to_rgb("#ff3355"), [255, 51, 85]);
        assert_eq!(hex_to_rgb("#f35"), [255, 51, 85]);
        assert_eq!(hex_to_rgb(""), [255; 3]);
        assert_eq!(hex_to_rgb("#12zz"), [0, 0, 18]);
    }

    #[test]
    fn layers_blend_by_the_w3c_rules() {
        let on = |blend, opacity, top: Px, below: Px| {
            let mut out = Img::blank(1, 1);
            let layers = [Layer::new(1, "", img(1, &[below])), Layer { blend, opacity, ..Layer::new(2, "", img(1, &[top])) }];
            composite(&mut out, &layers);
            out.row(0)[0]
        };
        let (a, b) = ([200, 100, 50, 255], [100, 200, 50, 255]);
        assert_eq!(on(Blend::Normal, 50, a, b), [150, 150, 50, 255]);
        assert_eq!(on(Blend::Multiply, 100, a, b), [78, 78, 10, 255]);
        assert_eq!(on(Blend::Screen, 100, a, b), [222, 222, 90, 255]);
        assert_eq!(on(Blend::Add, 100, a, b), [255, 255, 100, 255]);
        assert_eq!(on(Blend::Difference, 100, a, b), [100, 100, 0, 255]);
        assert_eq!(on(Blend::Multiply, 100, a, [0; 4]), a);
        assert_eq!(on(Blend::Normal, 100, [0; 4], [0; 4]), [0; 4]);
    }

    #[test]
    fn resizing_and_drawing() {
        let (r, g) = ([255, 0, 0, 255], [0, 255, 0, 255]);
        assert_eq!(img(2, &[r, g]).resized(4, 1).row(0), [r, r, g, g]);
        assert_eq!(img(4, &[r, r, g, g]).resized(2, 1).row(0), [r, g]);
        assert_eq!(img(3, &[r, g, r]).resized(1, 1).row(0), [g]);
        let mut a = Img::blank(3, 2);
        a.draw(&img(2, &[r, g]), -1, 1);
        assert_eq!((a.row(0), a.row(1)), (&[[0; 4]; 3][..], &[g, [0; 4], [0; 4]][..]));
    }

    #[test]
    fn files_keep_their_pixels() {
        let a = img(2, &[[1, 2, 3, 255], [40, 50, 60, 7], [0, 0, 0, 0], [9, 8, 7, 200]]);
        assert!(Img::decode(&a.encode("x.png").unwrap()).unwrap() == a);
        let tga = a.encode("X.TGA").unwrap();
        assert_eq!((&tga[12..18], &tga[18..22], tga.len()), (&[2, 0, 2, 0, 32, 8][..], &[0, 0, 0, 0][..], 34));
        assert_eq!(&tga[26..30], [3, 2, 1, 255]);
    }
}

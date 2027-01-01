//! The Appearance settings and everything painted with them. Colours come from MEW's theme.css.
use base64::{Engine, prelude::BASE64_STANDARD};
use eframe::egui::{self, *};
use serde_json::{Value, json};
use std::{
    io,
    path::PathBuf,
    sync::atomic::{AtomicU8, Ordering},
};

pub const DEFAULT_HUE: f32 = 336.0;
pub const FONTS: &[(&str, &str, &str)] = &[
    ("Segoe UI", "segoeui", "segoeuib"),
    ("Calibri", "calibri", "calibrib"),
    ("Candara", "candara", "candarab"),
    ("Bahnschrift", "bahnschrift", "bahnschrift"),
    ("Cascadia Code", "CascadiaCode", "CascadiaCode"),
    ("Consolas", "consola", "consolab"),
    ("Courier New", "cour", "courbd"),
    ("Georgia", "georgia", "georgiab"),
    ("Palatino Linotype", "pala", "palab"),
    ("Trebuchet MS", "trebuc", "trebucbd"),
    ("Verdana", "verdana", "verdanab"),
    ("Tahoma", "tahoma", "tahomabd"),
    ("Comic Sans MS", "comic", "comicbd"),
    ("Impact", "impact", "impact"),
    ("Arial Black", "ariblk", "ariblk"),
];

/// What the current app keeps in browser storage, in the same shape as its exported appearance file.
#[derive(Clone, PartialEq)]
pub struct Appearance {
    pub hue: f32,
    pub neutral: bool,
    pub right: bool,
    pub glass: bool,
    /// How much of the picture glass lets through, in percent.
    pub clear: f32,
    pub backdrop: String,
    pub blur: f32,
    pub font: String,
    pub font_data: String,
    /// Kept only so an exported file still works in the current app: there is no CSS here.
    pub css: String,
    pub java_version: String,
    pub home_animated: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            hue: DEFAULT_HUE, neutral: false, right: false, glass: false, clear: 50.0, backdrop: String::new(), blur: 0.0,
            font: String::new(), font_data: String::new(), css: String::new(), java_version: String::new(),
            home_animated: false,
        }
    }
}

impl Appearance {
    fn path() -> PathBuf {
        crate::settings::data_dir().join("Settings").join("appearance.json")
    }

    pub fn load() -> Self {
        let mut a = Self::default();
        if let Some(v) = std::fs::read(Self::path()).ok().and_then(|d| serde_json::from_slice(&d).ok()) {
            a.merge(&v);
        }
        a
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.to_json().to_string())?;
        std::fs::rename(tmp, path)
    }

    /// Takes over every valid field, as the current app's Import does.
    pub fn merge(&mut self, v: &Value) {
        let text = |k: &str, to: &mut String| if let Some(s) = v[k].as_str() { *to = s.into() };
        let flag = |k: &str, to: &mut bool| if let Some(b) = v[k].as_bool() { *to = b };
        if let Some(h) = v["hue"].as_f64().filter(|h| (0.0..=360.0).contains(h)) {
            self.hue = h.round() as f32;
        }
        if let Some(b) = v["blur"].as_f64().filter(|b| (0.0..=24.0).contains(b)) {
            self.blur = b.round() as f32;
        }
        if let Some(c) = v["glassClear"].as_f64().filter(|c| (0.0..=100.0).contains(c)) {
            self.clear = c.round() as f32;
        }
        match v["side"].as_str() {
            Some("right") => self.right = true,
            Some("left") => self.right = false,
            _ => {}
        }
        flag("neutral", &mut self.neutral);
        flag("glass", &mut self.glass);
        flag("homeAnimated", &mut self.home_animated);
        text("backdrop", &mut self.backdrop);
        text("font", &mut self.font);
        text("fontData", &mut self.font_data);
        text("css", &mut self.css);
        text("javaVersion", &mut self.java_version);
    }

    pub fn to_json(&self) -> Value {
        json!({
            "version": 1, "hue": self.hue, "neutral": self.neutral, "side": if self.right { "right" } else { "left" },
            "glass": self.glass, "glassClear": self.clear, "backdrop": self.backdrop, "blur": self.blur, "font": self.font,
            "fontData": self.font_data, "css": self.css, "javaVersion": self.java_version,
            "homeAnimated": self.home_animated,
        })
    }
}

pub fn data_uri(uri: &str) -> Option<Vec<u8>> {
    BASE64_STANDARD.decode(uri.split_once(',')?.1).ok()
}

pub fn to_data_uri(mime: &str, data: &[u8]) -> String {
    format!("data:{mime};base64,{}", BASE64_STANDARD.encode(data))
}

#[derive(Clone, Copy)]
struct Glass {
    image: TextureId,
    size: Vec2,
    clear: f32,
}

#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    pub hue: f32,
    pub body: Color32,
    pub chrome: Color32,
    pub surface: Color32,
    pub input: Color32,
    pub hover: Color32,
    pub hover3: Color32,
    pub track: Color32,
    pub line: Color32,
    pub ring: Color32,
    pub strong: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_dark: Color32,
    pub accent_light: Color32,
    pub accent_soft: Color32,
    pub accent_border: Color32,
    pub glow: Color32,
    pub glow2: Color32,
    pub version: Color32,
    /// --border-focus, --border-default, --text-desc and --text-dim.
    pub focus: Color32,
    pub edge: Color32,
    pub desc: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub button: Color32,
    pub button_edge: Color32,
    pub button_text: Color32,
    pub checker: [Color32; 2],
    glass: Option<Glass>,
    screen: Rect,
}

pub const GREEN: Color32 = Color32::from_rgb(0x22, 0xc5, 0x5e);
pub const RED: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);
pub const AMBER: Color32 = Color32::from_rgb(0xf5, 0x9e, 0x0b);

pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let (s, l) = (s / 100.0, l / 100.0);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        ((l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u8
    };
    Color32::from_rgb(f(0.0), f(8.0), f(4.0))
}

fn grey(l: f32) -> Color32 {
    hsl(0.0, 0.0, l)
}

impl Look {
    pub fn new(dark: bool, a: &Appearance) -> Self {
        let hue = |s: f32, l: f32| hsl(a.hue, if a.neutral { 0.0 } else { s }, l);
        let soft = |x| hue(60.0, 65.0).gamma_multiply(x);
        let (glass, screen) = (None, Rect::ZERO);
        if dark {
            Self {
                dark, hue: a.hue, body: grey(2.0), chrome: grey(3.0), surface: grey(4.0), input: grey(5.0), hover: grey(8.0), hover3: grey(12.0),
                track: grey(15.0), line: grey(12.0), ring: grey(12.0), strong: grey(25.0), text: Color32::WHITE,
                text2: grey(82.0), muted: grey(66.0), accent: hue(71.0, 69.0), accent_dark: hue(60.0, 35.0),
                accent_light: hue(60.0, 70.0), accent_soft: soft(0.15), accent_border: hue(60.0, 40.0),
                glow: soft(0.1), glow2: soft(0.15), version: hue(50.0, 65.0), focus: hue(60.0, 55.0), edge: grey(15.0),
                desc: grey(64.0), dim: grey(60.0), faint: grey(52.0), button: grey(10.0), button_edge: grey(7.0),
                button_text: grey(80.0), checker: [grey(15.0), grey(10.0)], glass, screen,
            }
        } else {
            Self {
                dark, hue: a.hue, body: grey(97.0), chrome: grey(95.0), surface: Color32::WHITE, input: grey(96.0), hover: grey(93.0), hover3: grey(89.0),
                track: grey(85.0), line: grey(92.0), ring: grey(90.0), strong: grey(80.0), text: grey(10.0),
                text2: grey(32.0), muted: grey(40.0), accent: hue(57.0, 60.0), accent_dark: hue(55.0, 38.0),
                accent_light: hue(60.0, 50.0), accent_soft: soft(0.12), accent_border: soft(0.5),
                glow: soft(0.12), glow2: soft(0.18), version: hue(40.0, 48.0), focus: hue(60.0, 55.0), edge: grey(90.0),
                desc: grey(42.0), dim: grey(43.0), faint: grey(44.0), button: grey(93.0), button_edge: grey(78.0),
                button_text: grey(25.0), checker: [grey(88.0), grey(91.0)], glass, screen,
            }
        }
    }

    /// `menu` fills drop-downs, which stay solid because they open over text.
    fn apply(&self, ctx: &Context, menu: Color32) {
        let mut v = if self.dark { Visuals::dark() } else { Visuals::light() };
        v.panel_fill = self.body;
        v.window_fill = menu;
        v.window_stroke = Stroke::new(2.0, self.ring);
        v.extreme_bg_color = self.input;
        v.text_edit_bg_color = Some(self.input);
        v.override_text_color = Some(self.text2);
        v.selection.bg_fill = self.accent.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(2.0, self.accent);
        v.slider_trailing_fill = true;
        for (w, edge) in [
            (&mut v.widgets.inactive, self.edge),
            (&mut v.widgets.hovered, self.edge),
            (&mut v.widgets.active, self.accent),
            (&mut v.widgets.open, self.accent),
        ] {
            w.bg_fill = self.input;
            w.weak_bg_fill = self.input;
            w.bg_stroke = Stroke::new(2.0, edge);
            w.corner_radius = 4.into();
            w.expansion = 0.0;
        }
        let theme = if self.dark { egui::Theme::Dark } else { egui::Theme::Light };
        ctx.set_theme(theme);
        ctx.set_visuals_of(theme, v);
    }

    /// Bedrock's colour codes, darkened or lifted to stay readable, as in theme.css.
    fn code(&self, c: char) -> Option<Color32> {
        const KEYS: &str = "0123456789abcdefghijmnpqstuvw";
        const LIGHT: [u32; 29] = [
            0x000000, 0x0000aa, 0x008700, 0x008181, 0xaa0000, 0xaa00aa, 0x9f6a00, 0x757575, 0x555555, 0x5555ff,
            0x008800, 0x008282, 0xea0000, 0xcf00cf, 0x787800, 0x757575, 0x7b7703, 0x9a685e, 0x7c7373, 0x443a3b,
            0x971607, 0xa96147, 0x907117, 0x0e872e, 0x1f8275, 0x21497b, 0x9757c4, 0xba5910, 0x1e6aff,
        ];
        const DARK: [u32; 29] = [
            0x7a7a7a, 0x6767ff, 0x00aa00, 0x00aaaa, 0xf50000, 0xd900d9, 0xffaa00, 0xc6c6c6, 0x7a7a7a, 0x6767ff,
            0x55ff55, 0x55ffff, 0xff5555, 0xff55ff, 0xffff55, 0xffffff, 0xddd605, 0xe3d4d1, 0xcecaca, 0x8a7678,
            0xef230b, 0xb4684d, 0xdeb12d, 0x119f36, 0x2cbaa8, 0x3c7bcb, 0x9d61c8, 0xeb7114, 0x8cb3ff,
        ];
        let rgb = (if self.dark { DARK } else { LIGHT })[KEYS.find(c)?];
        Some(Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
    }

    /// Pack names carry § codes for colour, bold and italics.
    pub fn coded(&self, text: &str, base: FontId, color: Color32) -> text::LayoutJob {
        let mut job = text::LayoutJob::default();
        let (mut fg, mut strong, mut italics) = (color, false, false);
        let (mut run, mut last) = (String::new(), None::<char>);
        let mut flush = |run: &mut String, fg, strong, italics| {
            let font_id = if strong { bold(base.size) } else { base.clone() };
            if !run.is_empty() {
                let line_height = Some(base.size * 1.5);
                job.append(run, 0.0, TextFormat { font_id, color: fg, italics, line_height, ..Default::default() });
                run.clear();
            }
        };
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let code = if c == '§' { chars.peek().map(|c| c.to_ascii_lowercase()) } else { None };
            let known = code.and_then(|k| self.code(k));
            if !(known.is_some() || matches!(code, Some('l' | 'o' | 'k' | 'r'))) {
                // A browser shows a run of blanks as one space, also across codes.
                let blank = |c: char| c.is_whitespace() && c != '\n';
                if !(blank(c) && last.is_none_or(char::is_whitespace)) {
                    run.push(c);
                    last = Some(c);
                }
                continue;
            }
            chars.next();
            flush(&mut run, fg, strong, italics);
            match (known, code) {
                (Some(c), _) => (fg, strong, italics) = (c, false, false),
                (_, Some('l')) => strong = true,
                (_, Some('o')) => italics = true,
                (_, Some('r')) => (fg, strong, italics) = (color, false, false),
                _ => {}
            }
        }
        flush(&mut run, fg, strong, italics);
        job
    }

    /// A panel's background: solid, or the blurred backdrop behind glass.
    fn panel_shape(&self, rect: Rect, radius: CornerRadius) -> Shape {
        let ring = Shape::rect_stroke(rect, radius, Stroke::new(2.0, self.ring), StrokeKind::Outside);
        let shade = Color32::from_black_alpha(if self.dark { 89 } else { 15 });
        let blurred = Shadow { offset: [0, 6], blur: 14, spread: 0, color: shade }.as_shape(rect, radius).into();
        let mut shapes = vec![blurred, Shape::rect_filled(rect.translate(vec2(0.0, 5.0)).expand2(vec2(2.0, 0.0)), 8, shade)];
        let Some(g) = self.glass else {
            shapes.extend([Shape::rect_filled(rect, radius, self.surface), ring]);
            return Shape::Vec(shapes);
        };
        shapes.extend([self.pane(&g, rect, radius), ring]);
        Shape::Vec(shapes)
    }

    fn pane(&self, g: &Glass, rect: Rect, radius: CornerRadius) -> Shape {
        let fill = if self.dark { Color32::from_rgb(12, 12, 14) } else { Color32::WHITE }.gamma_multiply(1.0 - g.clear / 100.0);
        Shape::Vec(vec![self.blurred(g, rect, radius), Shape::rect_filled(rect, radius, fill)])
    }

    fn blurred(&self, g: &Glass, rect: Rect, radius: CornerRadius) -> Shape {
        epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(g.image, cover(g.size, self.screen, rect)).into()
    }

    /// The blurred picture alone, under something that brings its own tint. Does nothing while glass is off.
    pub fn blur_at(&self, ui: &Ui, rect: Rect) {
        if let Some(g) = &self.glass {
            ui.painter().add(self.blurred(g, rect, CornerRadius::ZERO));
        }
    }

    /// Glass under the dialog or drawer this `ui` belongs to; call it before drawing the contents.
    pub fn glass_behind(&self, ui: &Ui, radius: u8) {
        let rect = ui.ctx().memory(|m| m.area_rect(ui.layer_id().id));
        if let (Some(g), Some(rect)) = (&self.glass, rect) {
            ui.painter().add(self.pane(g, rect.shrink(1.5), radius.into()));
        }
    }

    pub fn is_glass(&self) -> bool {
        self.glass.is_some()
    }

    /// The pink of title bars, which lets a little of the picture through with glass.
    pub fn bar(&self) -> [Color32; 2] {
        let by = self.glass.map_or(0.0, |g| g.clear / 100.0 * 0.45);
        [self.accent, self.accent_dark].map(|c| c.gamma_multiply(1.0 - by))
    }
}

/// The part of a `size` image, scaled to cover `screen`, that lies behind `rect`.
fn cover(size: Vec2, screen: Rect, rect: Rect) -> Rect {
    let shown = size * (screen.width() / size.x).max(screen.height() / size.y);
    let full = Rect::from_center_size(screen.center(), shown);
    let uv = |p: Pos2| ((p - full.min) / shown).to_pos2();
    Rect::from_min_max(uv(rect.min), uv(rect.max))
}

/// Windows' fonts for the scripts Segoe UI lacks, as (file, first bit of `WANTED`). They are 13 to 20 MB each,
/// so one is loaded only once the helper has sent text that needs it.
const ASIAN: [(&str, u8); 2] = [("msyh.ttc", 1), ("malgun.ttf", 2)];
static WANTED: AtomicU8 = AtomicU8::new(0);

fn script(c: char) -> u8 {
    match c {
        '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{ac00}'..='\u{d7af}' => 2,
        '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' => 1,
        _ => 0,
    }
}

/// Notes which extra fonts this text needs; the next frame loads them.
pub fn want_fonts(text: &str) {
    // Nearly every line is plain ASCII, often a large picture.
    if !text.is_ascii() {
        WANTED.fetch_or(text.chars().fold(0, |all, c| all | script(c)), Ordering::Relaxed);
    }
}

/// The same for every text in an answer, apart from pictures.
pub fn want_fonts_in(v: &Value) {
    match v {
        Value::String(s) => want_fonts(s),
        Value::Array(a) => a.iter().for_each(want_fonts_in),
        Value::Object(o) => o.values().for_each(want_fonts_in),
        _ => {}
    }
}

/// Owns the fonts and textures behind a Look, and rebuilds only what changed.
#[derive(Default)]
pub struct Painter {
    fonts: Option<(String, String, u8)>,
    /// The decoded picture, kept only while its blur is being changed.
    source: Option<image::RgbImage>,
    source_uri: String,
    /// The picture cannot be read, so it is not tried again on every frame.
    broken: bool,
    blur: Option<f32>,
    backdrop: Option<TextureHandle>,
    glass: Option<TextureHandle>,
}

impl Painter {
    pub fn look(&mut self, ctx: &Context, dark: bool, a: &Appearance) -> Look {
        let wanted = WANTED.load(Ordering::Relaxed);
        if self.fonts.as_ref().is_none_or(|f| f.0 != a.font || f.1 != a.font_data || f.2 != wanted) {
            self.fonts = Some((a.font.clone(), a.font_data.clone(), wanted));
            ctx.set_fonts(fonts(a, wanted));
        }
        if self.source_uri != a.backdrop {
            self.source_uri = a.backdrop.clone();
            (self.source, self.broken, self.blur, self.backdrop, self.glass) = (None, false, None, None, None);
        }
        if self.broken || a.backdrop.is_empty() || self.blur == Some(a.blur) && (self.glass.is_some() || !a.glass) {
            if !ctx.input(|i| i.pointer.any_down()) {
                self.source = None;
            }
        } else if self.source.is_none() {
            self.source = data_uri(&a.backdrop).and_then(|d| image::load_from_memory(&d).ok()).map(|i| i.into_rgb8());
            self.broken = self.source.is_none();
        }
        if let Some(img) = &self.source {
            let upload = |name: &str, blur: f32| {
                // A blurred image has no fine detail left, so a smaller texture looks the same.
                let scale = if blur > 0.0 { (3.0 / blur).min(1.0) } else { 1.0 };
                let (w, h) = ((img.width() as f32 * scale).max(1.0) as u32, (img.height() as f32 * scale).max(1.0) as u32);
                let mut small = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
                if blur > 0.0 {
                    small = image::imageops::fast_blur(&small, blur * scale);
                }
                ctx.load_texture(name, ColorImage::from_rgb([w as usize, h as usize], &small), TextureOptions::LINEAR)
            };
            if self.blur != Some(a.blur) {
                self.backdrop = Some(upload("backdrop", a.blur));
                self.blur = Some(a.blur);
            }
            if a.glass && self.glass.is_none() {
                self.glass = Some(upload("glass", 14.0));
            }
        }
        let mut look = Look::new(dark, a);
        look.screen = ctx.content_rect();
        let menu = look.surface;
        look.glass = self.glass.as_ref().filter(|_| a.glass).map(|g| Glass { image: g.id(), size: g.resolution_vec2(), clear: a.clear });
        if look.glass.is_some() {
            // Grey text would sink into the picture, so it nears the main text colour as the glass clears.
            let by = a.clear / 100.0;
            for c in [&mut look.text2, &mut look.muted, &mut look.dim, &mut look.desc, &mut look.faint, &mut look.version] {
                *c = c.lerp_to_gamma(look.text, by);
            }
            look.accent_light = look.accent_light.lerp_to_gamma(look.text, by * 0.7);
            // Every box inside a panel is glass as well: its own tint comes on top of the panel's, so it is darker.
            for c in [&mut look.body, &mut look.chrome, &mut look.surface, &mut look.input, &mut look.hover, &mut look.hover3] {
                *c = c.gamma_multiply(1.0 - by * 0.65);
            }
            for c in [&mut look.button, &mut look.button_edge] {
                *c = c.gamma_multiply(1.0 - by * 0.5);
            }
        }
        look.apply(ctx, menu);
        look
    }

    /// The backdrop cropped into a small preview.
    pub fn paint_sample(&self, ui: &Ui, rect: Rect) {
        if let Some(b) = &self.backdrop {
            let uv = cover(b.resolution_vec2(), rect, rect);
            ui.painter().add(epaint::RectShape::filled(rect, 4, Color32::WHITE).with_texture(b.id(), uv));
        }
    }

    pub fn paint_backdrop(&self, ui: &Ui, rect: Rect) {
        if let Some(b) = &self.backdrop {
            let uv = cover(b.resolution_vec2(), ui.ctx().content_rect(), rect);
            ui.painter().image(b.id(), rect, uv, Color32::WHITE);
        }
    }
}

fn fonts(a: &Appearance, wanted: u8) -> FontDefinitions {
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
    let mut fonts = FontDefinitions::empty();
    let (mut body, mut strong) = (vec![], vec![]);
    fonts.font_data.insert("icons".into(), FontData::from_static(include_bytes!("../assets/fontawesome/fa-solid-900.ttf")).into());
    fonts.font_data.insert("brands".into(), FontData::from_static(include_bytes!("../assets/fontawesome/fa-brands-400.ttf")).into());
    let custom = data_uri(&a.font_data).filter(|d| is_font(d));
    if let Some(data) = custom {
        fonts.font_data.insert("custom".into(), FontData::from_owned(data).into());
        body.push("custom".to_owned());
        strong.push("custom".to_owned());
    }
    let chosen = FONTS.iter().find(|f| f.0 == a.font);
    // Segoe UI stays behind any other font, for the characters that font lacks.
    for (_, regular, heavy) in chosen.into_iter().chain(&FONTS[..1]) {
        for (file, list) in [(regular, &mut body), (heavy, &mut strong)] {
            let name = (*file).to_owned();
            if !fonts.font_data.contains_key(&name) {
                let Ok(data) = std::fs::read(dir.join(format!("{file}.ttf"))) else { continue };
                fonts.font_data.insert(name.clone(), FontData::from_owned(data).into());
            }
            if !list.contains(&name) {
                list.push(name);
            }
        }
    }
    for list in [&mut body, &mut strong] {
        list.extend(["icons".into(), "brands".into()]);
    }
    // Marks and stars, in pack names too, that Segoe UI itself lacks.
    if let Ok(data) = std::fs::read(dir.join("seguisym.ttf")) {
        fonts.font_data.insert("symbols".into(), FontData::from_owned(data).into());
        body.push("symbols".into());
        strong.push("symbols".into());
    }
    let mut mono = body.clone();
    if let Ok(data) = std::fs::read(dir.join("consola.ttf")) {
        fonts.font_data.insert("mono".into(), FontData::from_owned(data).into());
        mono.insert(0, "mono".into());
    }
    for (file, _) in ASIAN.iter().filter(|f| wanted & f.1 != 0) {
        if let Ok(data) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert((*file).into(), FontData::from_owned(data).into());
            [&mut body, &mut strong, &mut mono].into_iter().for_each(|list| list.push((*file).into()));
        }
    }
    // Windows has a real 600 weight of Segoe UI only; for the other fonts a browser takes bold.
    let mut semi = strong.clone();
    if strong.first().is_some_and(|f| f == FONTS[0].2) && let Ok(data) = std::fs::read(dir.join("seguisb.ttf")) {
        fonts.font_data.insert("semi".into(), FontData::from_owned(data).into());
        semi.insert(0, "semi".into());
    }
    fonts.families.insert(FontFamily::Name("semi".into()), semi);
    fonts.families.insert(FontFamily::Monospace, mono);
    fonts.families.insert(FontFamily::Proportional, body);
    fonts.families.insert(FontFamily::Name("bold".into()), strong);
    fonts
}

/// Only plain TrueType and OpenType files can be drawn; a bad file would crash the text renderer.
pub fn is_font(data: &[u8]) -> bool {
    if !matches!(data.get(..4), Some([0, 1, 0, 0] | b"OTTO" | b"true")) {
        return false;
    }
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert("test".into(), FontData::from_owned(data.to_vec()).into());
    fonts.families.insert(FontFamily::Proportional, vec!["test".into()]);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        epaint::text::Fonts::new(Default::default(), fonts)
            .with_pixels_per_point(1.0)
            .layout_no_wrap("Aa".into(), FontId::proportional(12.0), Color32::WHITE);
    })).is_ok()
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// CSS font-weight 600.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

/// Text as a browser shows it: every run of blanks is one space.
pub fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text with the 1.5 line height the current app gives everything that sets no other.
pub fn label(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    para(ui, text, size, color, 1.5)
}

pub fn heading(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    ui.add(Label::new(RichText::new(text).font(bold(size)).color(color).line_height(Some(size * 1.5))).wrap())
}

pub fn subhead(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    ui.add(Label::new(RichText::new(text).font(semi(size)).color(color).line_height(Some(size * 1.5))).wrap())
}

/// A paragraph with the current app's line height, a multiple of its size.
pub fn para(ui: &mut Ui, text: &str, size: f32, color: Color32, line: f32) -> Response {
    ui.add(Label::new(RichText::new(text).size(size).color(color).line_height(Some(size * line))).wrap())
}

/// The dashed outline of a drop zone, with MEW's rounded corners.
pub fn dashes(rect: Rect, color: Color32) -> Vec<Shape> {
    let r = rect.shrink(1.0);
    let mut line = vec![];
    for (corner, from) in [(r.right_top() + vec2(-7.0, 7.0), -90.0_f32), (r.right_bottom() - vec2(7.0, 7.0), 0.0), (r.left_bottom() + vec2(7.0, -7.0), 90.0), (r.left_top() + vec2(7.0, 7.0), 180.0)] {
        line.extend((0..=4).map(|i| corner + 7.0 * Vec2::angled((from + 22.5 * i as f32).to_radians())));
    }
    line.push(line[0]);
    Shape::dashed_line(&line, Stroke::new(2.0, color), 7.0, 5.0)
}

/// The outlined upload arrow of the drop zones, which is a drawing and not a Font Awesome icon there.
pub fn upload_arrow(p: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let at = |x: f32, y: f32| center + (vec2(x, y) - Vec2::splat(12.0)) * size / 24.0;
    let pen = Stroke::new(size / 12.0, color);
    for line in [
        vec![at(3.0, 15.0), at(3.0, 19.0), at(3.6, 20.4), at(5.0, 21.0), at(19.0, 21.0), at(20.4, 20.4), at(21.0, 19.0), at(21.0, 15.0)],
        vec![at(7.0, 8.0), at(12.0, 3.0), at(17.0, 8.0)],
        vec![at(12.0, 3.0), at(12.0, 15.0)],
    ] {
        p.line(line, pen);
    }
}

/// A bare panel of a fixed width.
pub fn panel<R>(ui: &mut Ui, t: &Look, width: f32, margin: Margin, body: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let back = ui.painter().add(Shape::Noop);
    let inner = Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_width(width - margin.leftf() - margin.rightf());
        ui.with_layout(Layout::top_down(Align::Min), body).inner
    });
    ui.painter().set(back, t.panel_shape(inner.response.rect, 6.into()));
    inner
}

/// The pink strip that opens a card.
pub fn strip(ui: &mut Ui, t: &Look, title: &str) {
    strip_in(ui, t, title, vec2(17.0, 39.0), 12.0, 1.44);
}

/// The strip over a page that fills the window; its title and buttons are drawn by the page.
pub fn tall_strip(ui: &mut Ui, t: &Look, height: f32) {
    strip_in(ui, t, "", vec2(17.0, height), 12.0, 1.44);
}

/// Where a page that fills the window goes.
pub fn whole(ui: &Ui) -> Rect {
    Rect::from_min_max(ui.available_rect_before_wrap().min + vec2(7.0, 12.75), ui.available_rect_before_wrap().max - vec2(9.0, 12.75))
}

/// A count in the strip, as a pill. Returns its right edge.
pub fn pill(ui: &Ui, left: Pos2, text: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(text.into(), semi(10.5), Color32::WHITE);
    let rect = Align2::LEFT_CENTER.anchor_size(left, vec2(galley.size().x + 17.0, 20.75));
    ui.painter().rect_stroke(rect, 11, Stroke::new(1.0, Color32::from_white_alpha(115)), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    rect.right()
}

/// `size` is the text's left edge and the strip's height.
fn strip_in(ui: &mut Ui, t: &Look, title: &str, size: Vec2, font: f32, spacing: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
    let shape = CornerRadius { nw: 6, ne: 6, sw: 10, se: 10 };
    let [fill, edge] = t.bar();
    ui.painter().rect_filled(rect, shape, edge);
    ui.painter().rect_filled(rect.with_max_y(rect.max.y - 3.0), shape, fill);
    let mut pos = rect.left_center() + vec2(size.x, -1.5);
    let mut title = title.to_uppercase();
    // A leading icon stands 7.5 before the text.
    if let Some((glyph, rest)) = title.split_once("  ") {
        pos.x = spaced(ui, pos, glyph, bold(font), Color32::WHITE, 0.0) + 7.5;
        // Sky Converter's icon brings its own margin on top of that.
        pos.x += if rest.starts_with(' ') { 7.5 } else { 0.0 };
        title = rest.trim_start().into();
    }
    spaced(ui, pos + vec2(0.0, 1.0), &title, bold(font), Color32::from_black_alpha(56), spacing);
    spaced(ui, pos, &title, bold(font), Color32::WHITE, spacing);
}

/// A panel that opens with a pink title strip.
pub fn card<R>(ui: &mut Ui, t: &Look, title: &str, width: f32, body: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    card_in(ui, t, width, Margin { left: 24, right: 24, top: 15, bottom: 24 }, |ui| strip(ui, t, title), body)
}

/// A Home card, whose title is larger.
pub fn home_card<R>(ui: &mut Ui, t: &Look, title: &str, width: f32, body: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    card_in(ui, t, width, Margin { left: 24, right: 24, top: 15, bottom: 24 }, |ui| strip_in(ui, t, title, vec2(15.5, 40.2), 14.25, 0.86), body)
}

/// An Appearance card: its rows bring their own padding.
pub fn row_card<R>(ui: &mut Ui, t: &Look, title: &str, width: f32, body: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    card_in(ui, t, width, Margin { left: 18, right: 20, top: 6, bottom: 2 }, |ui| strip_in(ui, t, title, vec2(18.5, 39.0), 12.0, 1.44), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        body(ui)
    })
}

fn card_in<R>(ui: &mut Ui, t: &Look, width: f32, margin: Margin, strip: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    panel(ui, t, width, Margin::ZERO, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        strip(ui);
        Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_width(width - margin.sum().x);
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui)
        }).inner
    })
}

/// A scrolling page with one centred column. `middle` also centres it vertically when it fits.
pub fn page<R>(ui: &mut Ui, max_width: f32, middle: bool, body: impl FnOnce(&mut Ui, f32) -> R) -> R {
    page_at(ui, max_width, middle, 14.0, body)
}

/// `page` with `edge` of space above and below the column.
pub fn page_at<R>(ui: &mut Ui, max_width: f32, middle: bool, edge: f32, body: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let id = ui.scope_id().with("height");
    let room = ui.available_height();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let width = (ui.available_width() - 18.0).min(max_width);
        let last = ui.data(|d| d.get_temp::<f32>(id));
        let pad = if middle { ((room - last.unwrap_or(room)) / 2.0).max(edge) } else { edge };
        ui.add_space(pad);
        let inner = ui.vertical_centered(|ui| {
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing.y = 14.0;
            body(ui, width)
        });
        let height = inner.response.rect.height();
        if last.is_none_or(|l| (l - height).abs() > 0.5) {
            ui.data_mut(|d| d.insert_temp(id, height));
            ui.ctx().request_repaint();
        }
        ui.add_space(edge);
        inner.inner
    }).inner
}

/// Letter-spaced text, vertically centred on `pos`. Returns its right edge.
pub fn spaced(ui: &Ui, pos: Pos2, text: &str, font: FontId, color: Color32, spacing: f32) -> f32 {
    let mut job = text::LayoutJob::default();
    job.append(text, 0.0, TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    let galley = ui.painter().layout_job(job);
    let size = galley.size();
    ui.painter().galley(pos - vec2(0.0, size.y / 2.0), galley, color);
    pos.x + size.x
}

/// MEW's bevelled button; `main` is the pink one.
pub fn button(ui: &mut Ui, t: &Look, text: &str, main: bool) -> Response {
    button_in(ui, t, text, main, 12.75, vec2(9.0, 4.5), None)
}

/// A button with its own font size, padding and, if wanted, width.
pub fn button_in(ui: &mut Ui, t: &Look, text: &str, main: bool, size: f32, pad: Vec2, width: Option<f32>) -> Response {
    button_font(ui, t, text, main, FontId::proportional(size), pad, width)
}

pub fn button_font(ui: &mut Ui, t: &Look, text: &str, main: bool, font_id: FontId, pad: Vec2, width: Option<f32>) -> Response {
    let font = font_id.size;
    let (fill, edge, color, glow) =
        if main { (t.accent, t.accent_dark, Color32::WHITE, 1.06) } else { (t.button, t.button_edge, t.button_text, 1.04) };
    let on = ui.is_enabled();
    let mut job = text::LayoutJob::default();
    let format = TextFormat { font_id, color, extra_letter_spacing: font * 0.03, ..Default::default() };
    job.append(&text.to_uppercase(), 0.0, format);
    let galley = ui.painter().layout_job(job);
    let size = vec2(width.unwrap_or(galley.size().x + pad.x * 2.0 + 4.0), font * 1.5 + pad.y * 2.0 + 4.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let down = response.is_pointer_button_down_on();
    let lit = |c: Color32| if response.hovered() { Color32::from_rgba_premultiplied((c.r() as f32 * glow) as u8, (c.g() as f32 * glow) as u8, (c.b() as f32 * glow) as u8, c.a()) } else { c };
    let rect = rect.translate(vec2(0.0, if down { 2.0 } else { 0.0 }));
    let face = Rect::from_min_max(rect.min + vec2(2.0, 2.0), rect.max - vec2(2.0, if down { 2.0 } else { 5.0 }));
    ui.painter().rect_filled(rect, 4, lit(edge));
    ui.painter().rect_filled(face, 2, lit(fill));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(1.0), 5, Stroke::new(2.0, t.accent), StrokeKind::Outside);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, on, text));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// `gap` lies between the buttons; `fill` shares the row's width equally.
pub fn choice_in<T: Copy + PartialEq>(ui: &mut Ui, t: &Look, now: T, options: &[(T, &str)], gap: f32, fill: bool) -> Option<T> {
    let (mut picked, mut all) = (None, Rect::NOTHING);
    // A row's right-aligned side fills from the right, so the options go in backwards there.
    let backwards = ui.layout().prefer_right_to_left();
    let body = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let count = options.len() as f32;
        let width = fill.then(|| (ui.available_width() - gap * (count - 1.0)) / count);
        for i in 0..options.len() {
            let (value, text) = &options[if backwards { options.len() - 1 - i } else { i }];
            // Joined buttons show the chosen one in semibold.
            let font = if gap == 0.0 && *value == now { semi(11.25) } else { FontId::proportional(11.25) };
            let r = button_font(ui, t, text, *value == now, font, vec2(9.0, 4.8), width);
            all |= r.rect;
            if r.clicked() && *value != now {
                picked = Some(*value);
            }
        }
    };
    if backwards {
        // Joined buttons sit in a thin frame.
        ui.add_space(1.0);
        ui.scope(body);
        ui.painter().rect_stroke(all, 5, Stroke::new(1.0, t.strong), StrokeKind::Outside);
    } else {
        ui.horizontal(body);
    }
    picked
}

/// A drop-down as wide as `width`.
pub fn select(ui: &mut Ui, id: &str, width: f32, shown: &str, list: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(11.0, 6.0);
        ui.style_mut().override_font_id = Some(FontId::proportional(12.0));
        ComboBox::from_id_salt(id).width(width).selected_text(shown).truncate().show_ui(ui, |ui| {
            ui.spacing_mut().button_padding = vec2(8.0, 3.0);
            list(ui);
        });
    });
}

pub fn toggle(ui: &mut Ui, t: &Look, on: bool, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    let k = ui.ctx().animate_bool(response.id, on);
    let edge = if on || response.has_focus() { t.accent } else { t.focus };
    let fill = t.track.lerp_to_gamma(t.surface.blend(t.glow2), k);
    ui.painter().rect(rect, 11, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let knob = pos2(egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, k), rect.center().y);
    ui.painter().circle_filled(knob, 8.0, t.dim.lerp_to_gamma(t.accent, k));
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn text_box(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    ui.add(TextEdit::singleline(text).hint_text(RichText::new(hint).size(12.0)).desired_width(f32::INFINITY).margin(vec2(12.0, 8.0)).min_size(vec2(0.0, 35.5)).align(Align2::LEFT_CENTER).font(FontId::proportional(12.0)))
}

pub fn bar(ui: &mut Ui, t: &Look, percent: f32) {
    bar_in(ui, t, percent, 8.0);
}

pub fn bar_in(ui: &mut Ui, t: &Look, percent: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let percent = ui.ctx().animate_value_with_time(ui.scope_id().with("bar"), percent, 0.3);
    ui.painter().rect(rect, 4, t.button, Stroke::new(2.0, t.edge), StrokeKind::Inside);
    let inner = rect.shrink(2.0);
    ui.painter().rect_filled(inner.with_max_x(inner.left() + inner.width() * (percent / 100.0).clamp(0.0, 1.0)), 2, t.accent);
}

/// A spinner while working, then a green or red dot.
pub fn status_dot(ui: &mut Ui, t: &Look, size: f32, done: Option<bool>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let (pen, radius) = (size * 0.15, size * 0.425);
    let color = match done { None => t.strong, Some(true) => GREEN, Some(false) => RED };
    ui.painter().circle_stroke(rect.center(), radius, Stroke::new(pen, color));
    if done.is_none() {
        let turn = (ui.input(|i| i.time) / 0.8).fract() as f32 - 0.375;
        let arc = (0..=10).map(|i| rect.center() + radius * Vec2::angled(std::f32::consts::TAU * (turn + i as f32 / 40.0))).collect();
        ui.painter().add(Shape::line(arc, Stroke::new(pen, t.accent)));
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_round_trips_and_rejects_bad_values() {
        let mut a = Appearance { hue: 120.0, glass: true, clear: 80.0, right: true, ..Default::default() };
        let mut b = Appearance::default();
        b.merge(&a.to_json());
        assert!(a == b);
        a.merge(&json!({ "hue": 900, "blur": -1, "glassClear": 101, "side": "up", "glass": "yes" }));
        assert!(a == b);
    }

    #[test]
    fn every_character_in_the_source_can_be_drawn() {
        let mut fonts = epaint::text::Fonts::new(Default::default(), fonts(&Appearance::default(), 0));
        for dir in ["src", "src/pages"] {
            for file in std::fs::read_dir(dir).unwrap().flatten().filter(|f| f.path().is_file()) {
                let code = std::fs::read_to_string(file.path()).unwrap();
                let missing: String = code.chars().filter(|c| !c.is_control() && !fonts.has_glyph(&FontId::proportional(12.0), *c)).collect();
                assert!(missing.is_empty(), "{:?}: {missing}", file.path());
            }
        }
    }

    #[test]
    fn a_broken_font_is_refused() {
        let mut data = vec![7; 4096];
        data[..4].copy_from_slice(&[0, 1, 0, 0]);
        assert!(!is_font(&data) && !is_font(&data[..4]) && !is_font(b"wOFF"));
        let real = std::fs::read("C:/Windows/Fonts/segoeui.ttf").unwrap();
        assert!(is_font(&real) && !is_font(&real[..200]));
    }

    #[test]
    fn asian_pack_names_can_be_drawn() {
        let name = "\u{6f22}\u{304b}\u{30ab}\u{ff76}\u{7b80}\u{d55c}";
        let wanted = name.chars().fold(0, |all, c| all | script(c));
        assert_eq!((wanted, script('é'), script('§')), (3, 0, 0));
        let mut fonts = epaint::text::Fonts::new(Default::default(), fonts(&Appearance::default(), wanted));
        let mut fonts = fonts.with_pixels_per_point(1.0);
        for c in name.chars() {
            assert!(fonts.has_glyph(&FontId::proportional(12.0), c), "{c}");
        }
    }

    #[test]
    fn pack_names_lose_their_codes() {
        let look = Look::new(true, &Appearance::default());
        assert_eq!(look.coded(" §aGreen  §l §zBold§r §", FontId::proportional(12.0), Color32::RED).text, "Green §zBold §");
    }
}

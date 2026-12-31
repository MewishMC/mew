//! Draws the Pack Viewer's player, items and sky with egui's own OpenGL. OpenGL can only be used while egui paints, so
//! pictures to keep are queued and drawn into an offscreen buffer by the next paint.
use super::viewer_model::{Camera, FOV};
use eframe::{
    egui::{Context, PaintCallback, PaintCallbackInfo, Rect, Ui, mutex::Mutex},
    egui_glow::{CallbackFn, ShaderVersion},
    glow::{self, HasContext as _},
};
use image::RgbaImage;
use std::{
    collections::VecDeque,
    sync::{Arc, Weak, mpsc::{Receiver, Sender, channel}},
    time::{Duration, Instant},
};

/// An image to draw with. Its copy in video memory is freed after this is dropped.
pub struct Texture {
    pub image: RgbaImage,
    key: Arc<()>,
}

impl Texture {
    pub fn new(image: RgbaImage) -> Arc<Self> {
        Arc::new(Self { image, key: Arc::default() })
    }
}

/// A sky's six faces, in the order +X, -X, +Y, -Y, +Z, -Z. They leave normal memory once uploaded.
pub struct Sky {
    faces: Mutex<Option<[RgbaImage; 6]>>,
    pub bytes: usize,
    key: Arc<()>,
}

impl Sky {
    pub fn new(faces: [RgbaImage; 6]) -> Arc<Self> {
        let bytes = faces.iter().map(|f| f.len()).sum();
        Arc::new(Self { faces: Mutex::new(Some(faces)), bytes, key: Arc::default() })
    }

    /// Hands over the faces, once.
    pub fn take(&self) -> Option<[RgbaImage; 6]> {
        self.faces.lock().take()
    }
}

/// Triangles that share a texture: each corner is x, y, z, w in clip space, then u and v.
pub struct Draw {
    pub texture: Arc<Texture>,
    pub verts: Vec<[f32; 6]>,
}

pub struct Scene {
    pub size: u32,
    pub draws: Vec<Draw>,
}

type Frames = Box<dyn FnMut() -> Option<Scene> + Send>;

struct Job {
    next: Frames,
    out: Sender<RgbaImage>,
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    made: Option<Made>,
    failed: Option<String>,
}

#[derive(Clone, Default)]
pub struct Gl(Arc<Mutex<State>>);

impl Gl {
    /// Queues pictures to draw offscreen. The receiver gets each one, and hangs up after the last.
    pub fn render(&self, frames: impl FnMut() -> Option<Scene> + Send + 'static) -> Receiver<RgbaImage> {
        let (out, pictures) = channel();
        self.0.lock().jobs.push_back(Job { next: Box::new(frames), out });
        pictures
    }

    pub fn failed(&self) -> Option<String> {
        self.0.lock().failed.clone()
    }

    fn call(ui: &Ui, rect: Rect, f: impl Fn(PaintCallbackInfo, &glow::Context) + Send + Sync + 'static) {
        let callback = Arc::new(CallbackFn::new(move |info, painter| f(info, painter.gl())));
        ui.painter().add(PaintCallback { rect, callback });
    }

    /// Paints a sky over `rect`, and the player or an item over the square in its middle.
    pub fn paint(&self, ui: &Ui, rect: Rect, sky: Option<(Arc<Sky>, Camera)>, scene: Option<Scene>) {
        let state = self.0.clone();
        Self::call(ui, rect, move |info, gl| {
            state.lock().draw(gl, |made, gl| unsafe { made.view(gl, &info, sky.as_ref(), scene.as_ref()) });
        });
    }

    /// Draws queued pictures when nothing else on the page is painted with OpenGL.
    pub fn work(&self, ui: &Ui) {
        if self.0.lock().jobs.is_empty() {
            return;
        }
        let (state, ctx) = (self.0.clone(), ui.ctx().clone());
        Self::call(ui, ui.clip_rect(), move |info, gl| {
            let mut state = state.lock();
            let mut jobs = std::mem::take(&mut state.jobs);
            state.draw(gl, |made, gl| unsafe { made.work(gl, &info, &mut jobs, &ctx) });
            if state.failed.is_none() {
                state.jobs = jobs;
            }
        });
    }

    /// Frees everything in video memory.
    pub fn clear(&self, ui: &Ui) {
        let state = self.0.clone();
        Self::call(ui, ui.clip_rect(), move |_, gl| {
            if let Some(made) = std::mem::take(&mut *state.lock()).made {
                unsafe { made.free(gl) };
            }
        });
    }
}

impl State {
    fn draw(&mut self, gl: &glow::Context, f: impl FnOnce(&mut Made, &glow::Context)) {
        if self.failed.is_some() {
            return;
        }
        if self.made.is_none() {
            match unsafe { Made::new(gl) } {
                Ok(made) => self.made = Some(made),
                Err(e) => {
                    self.failed = Some(e);
                    return;
                }
            }
        }
        let made = self.made.as_mut().unwrap();
        f(made, gl);
        made.textures.retain(|(key, texture)| {
            let used = key.strong_count() > 0;
            if !used {
                unsafe { gl.delete_texture(*texture) };
            }
            used
        });
    }
}

/// Everything made in OpenGL.
struct Made {
    model: glow::Program,
    blit: glow::Program,
    sky: glow::Program,
    corners: glow::VertexArray,
    buffer: glow::Buffer,
    empty: glow::VertexArray,
    target: Option<Target>,
    textures: Vec<(Weak<()>, glow::Texture)>,
}

struct Target {
    size: u32,
    frame: glow::Framebuffer,
    color: glow::Texture,
    depth: glow::Renderbuffer,
}

/// The first row of the target is the top of the picture, so Y is flipped here.
const MODEL: [&str; 2] = [
    "in vec4 pos; in vec2 uv; out vec2 at;
     void main() { at = uv; gl_Position = vec4(pos.x, -pos.y, pos.z, pos.w); }",
    "uniform sampler2D tex; in vec2 at; out vec4 color;
     void main() { vec4 c = texture(tex, at); if (c.a < 0.5) discard; color = vec4(c.rgb * c.a, c.a); }",
];
const FULL: &str = "out vec2 at; void main() { at = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); gl_Position = vec4(at * 2.0 - 1.0, 0.0, 1.0); }";
const BLIT: &str = "uniform sampler2D tex; in vec2 at; out vec4 color; void main() { color = texture(tex, vec2(at.x, 1.0 - at.y)); }";
/// The Vue viewer lets three.js brighten the sky from linear to sRGB, and mirrors the cube in X; so does this.
const SKY: &str = "uniform samplerCube tex; uniform vec3 forward, right, up; in vec2 at; out vec4 color;
    void main() {
        vec2 p = at * 2.0 - 1.0;
        vec3 d = forward + right * p.x + up * p.y;
        vec3 c = texture(tex, vec3(-d.x, d.y, d.z)).rgb;
        color = vec4(mix(pow(c, vec3(0.41666)) * 1.055 - vec3(0.055), c * 12.92, vec3(lessThanEqual(c, vec3(0.0031308)))), 1.0);
    }";

unsafe fn program(gl: &glow::Context, sources: [&str; 2]) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        for (kind, source) in [glow::VERTEX_SHADER, glow::FRAGMENT_SHADER].into_iter().zip(sources) {
            let shader = gl.create_shader(kind)?;
            let version = ShaderVersion::get(gl).version_declaration();
            gl.shader_source(shader, &format!("{version}precision highp float;\n{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(program, shader);
            // It is freed with the program.
            gl.delete_shader(shader);
        }
        gl.bind_attrib_location(program, 0, "pos");
        gl.bind_attrib_location(program, 1, "uv");
        gl.link_program(program);
        if gl.get_program_link_status(program) { Ok(program) } else { Err(gl.get_program_info_log(program)) }
    }
}

impl Made {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let (corners, buffer) = (gl.create_vertex_array()?, gl.create_buffer()?);
            gl.bind_vertex_array(Some(corners));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            for (i, size, offset) in [(0, 4, 0), (1, 2, 16)] {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, size, glow::FLOAT, false, 24, offset);
            }
            Ok(Self {
                model: program(gl, MODEL)?, blit: program(gl, [FULL, BLIT])?, sky: program(gl, [FULL, SKY])?,
                corners, buffer, empty: gl.create_vertex_array()?, target: None, textures: vec![],
            })
        }
    }

    unsafe fn free(mut self, gl: &glow::Context) {
        unsafe {
            self.free_target(gl);
            self.textures.iter().for_each(|t| gl.delete_texture(t.1));
            [self.model, self.blit, self.sky].into_iter().for_each(|p| gl.delete_program(p));
            [self.corners, self.empty].into_iter().for_each(|v| gl.delete_vertex_array(v));
            gl.delete_buffer(self.buffer);
        }
    }

    unsafe fn free_target(&mut self, gl: &glow::Context) {
        if let Some(t) = self.target.take() {
            unsafe {
                gl.delete_framebuffer(t.frame);
                gl.delete_texture(t.color);
                gl.delete_renderbuffer(t.depth);
            }
        }
    }

    unsafe fn bind(&mut self, gl: &glow::Context, texture: &Texture) {
        unsafe {
            if let Some(t) = self.textures.iter().find(|t| t.0.as_ptr() == Arc::as_ptr(&texture.key)) {
                return gl.bind_texture(glow::TEXTURE_2D, Some(t.1));
            }
            let Ok(t) = gl.create_texture() else { return };
            self.textures.push((Arc::downgrade(&texture.key), t));
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            upload(gl, glow::TEXTURE_2D, &texture.image);
            filter(gl, glow::TEXTURE_2D, glow::NEAREST, glow::NEAREST);
        }
    }

    /// Draws a scene into the offscreen buffer, which stays bound.
    unsafe fn offscreen(&mut self, gl: &glow::Context, scene: &Scene) -> Result<(), String> {
        unsafe {
            let size = scene.size as i32;
            if self.target.as_ref().is_none_or(|t| t.size != scene.size) {
                self.free_target(gl);
                let t = Target { size: scene.size, frame: gl.create_framebuffer()?, color: gl.create_texture()?, depth: gl.create_renderbuffer()? };
                gl.bind_texture(glow::TEXTURE_2D, Some(t.color));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, size, size, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                filter(gl, glow::TEXTURE_2D, glow::LINEAR, glow::LINEAR);
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(t.depth));
                gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, size, size);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.frame));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t.color), 0);
                gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::RENDERBUFFER, Some(t.depth));
                self.target = Some(t);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.target.as_ref().map(|t| t.frame));
            gl.viewport(0, 0, size, size);
            gl.disable(glow::SCISSOR_TEST);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.depth_mask(true);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.use_program(Some(self.model));
            gl.bind_vertex_array(Some(self.corners));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.buffer));
            for d in &scene.draws {
                self.bind(gl, &d.texture);
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, d.verts.as_flattened().align_to::<u8>().1, glow::STREAM_DRAW);
                gl.draw_arrays(glow::TRIANGLES, 0, d.verts.len() as i32);
            }
            gl.disable(glow::DEPTH_TEST);
            Ok(())
        }
    }

    unsafe fn view(&mut self, gl: &glow::Context, info: &PaintCallbackInfo, sky: Option<&(Arc<Sky>, Camera)>, scene: Option<&Scene>) {
        unsafe {
            let screen = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
            let drawn = scene.is_some_and(|s| self.offscreen(gl, s).is_ok());
            back(gl, info, screen);
            let v = info.viewport_in_pixels();
            gl.bind_vertex_array(Some(self.empty));
            if let Some((sky, camera)) = sky {
                self.bind_sky(gl, sky);
                gl.enable(glow::TEXTURE_CUBE_MAP_SEAMLESS);
                gl.use_program(Some(self.sky));
                let tan = (FOV / 2.0).to_radians().tan();
                let (right, up) = camera.axes();
                for (name, axis, k) in [
                    ("forward", camera.forward(), 1.0), ("up", up, tan),
                    ("right", right, tan * v.width_px as f64 / v.height_px.max(1) as f64),
                ] {
                    let [x, y, z] = axis.map(|a| (a * k) as f32);
                    gl.uniform_3_f32(gl.get_uniform_location(self.sky, name).as_ref(), x, y, z);
                }
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.disable(glow::TEXTURE_CUBE_MAP_SEAMLESS);
                gl.bind_texture(glow::TEXTURE_CUBE_MAP, None);
            }
            if let Some(t) = self.target.as_ref().filter(|_| drawn) {
                let side = v.width_px.min(v.height_px);
                gl.viewport(v.left_px + (v.width_px - side) / 2, v.from_bottom_px + (v.height_px - side) / 2, side, side);
                gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                gl.use_program(Some(self.blit));
                gl.bind_texture(glow::TEXTURE_2D, Some(t.color));
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
        }
    }

    unsafe fn bind_sky(&mut self, gl: &glow::Context, sky: &Sky) {
        unsafe {
            const CUBE: u32 = glow::TEXTURE_CUBE_MAP;
            if let Some(t) = self.textures.iter().find(|t| t.0.as_ptr() == Arc::as_ptr(&sky.key)) {
                return gl.bind_texture(CUBE, Some(t.1));
            }
            let (Some(faces), Ok(t)) = (sky.take(), gl.create_texture()) else { return };
            self.textures.push((Arc::downgrade(&sky.key), t));
            gl.bind_texture(CUBE, Some(t));
            for (i, face) in faces.iter().enumerate() {
                upload(gl, glow::TEXTURE_CUBE_MAP_POSITIVE_X + i as u32, face);
            }
            gl.generate_mipmap(CUBE);
            filter(gl, CUBE, glow::LINEAR_MIPMAP_LINEAR, glow::LINEAR);
        }
    }

    /// Draws queued pictures for a few milliseconds, so a long animation does not freeze the window.
    unsafe fn work(&mut self, gl: &glow::Context, info: &PaintCallbackInfo, jobs: &mut VecDeque<Job>, ctx: &Context) {
        unsafe {
            let (start, screen) = (Instant::now(), gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING));
            while let Some(job) = jobs.front_mut().filter(|_| start.elapsed() < Duration::from_millis(8)) {
                let picture = (job.next)().and_then(|scene| {
                    self.offscreen(gl, &scene).ok()?;
                    let mut img = RgbaImage::new(scene.size, scene.size);
                    let size = scene.size as i32;
                    gl.read_pixels(0, 0, size, size, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut img)));
                    Some(img)
                });
                if picture.is_none_or(|p| job.out.send(p).is_err()) {
                    jobs.pop_front();
                }
            }
            back(gl, info, screen);
            ctx.request_repaint();
        }
    }
}

/// Returns to painting on egui's own surface.
unsafe fn back(gl: &glow::Context, info: &PaintCallbackInfo, screen: Option<glow::Framebuffer>) {
    let (v, c) = (info.viewport_in_pixels(), info.clip_rect_in_pixels());
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(c.left_px, c.from_bottom_px, c.width_px, c.height_px);
        gl.viewport(v.left_px, v.from_bottom_px, v.width_px, v.height_px);
    }
}

unsafe fn upload(gl: &glow::Context, target: u32, img: &RgbaImage) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    unsafe { gl.tex_image_2d(target, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(img))) };
}

unsafe fn filter(gl: &glow::Context, target: u32, min: u32, mag: u32) {
    for (name, value) in [
        (glow::TEXTURE_MIN_FILTER, min), (glow::TEXTURE_MAG_FILTER, mag),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_R, glow::CLAMP_TO_EDGE),
    ] {
        unsafe { gl.tex_parameter_i32(target, name, value as i32) };
    }
}

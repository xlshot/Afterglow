//! GPU shaders: the living background, plus textured art helpers.
use crate::audio::Analysis;
use eframe::egui::{self, pos2, Color32, Mesh, Pos2, Rect, TextureId};
use eframe::{egui_glow, glow};
use glow::HasContext;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Frame {
    pub time: f32,
    pub dim: f32,
    pub colors: [Color32; 3],
    /// Bass, mid, treble and beat.
    pub level: [f32; 4],
}
impl Frame {
    pub fn new(time: f32, dim: f32, colors: [Color32; 3], a: &Analysis) -> Self { Frame { time, dim, colors, level: [a.bass, a.mid, a.treble, a.beat] } }
}

type Place = Option<glow::UniformLocation>;
/// The drifting clouds are soft and slow, and by far the most work. They are drawn at half size,
/// at most 30 times a second, into a picture that the rest of the backdrop is laid over.
#[derive(Default)]
struct Clouds { fbo: Option<glow::Framebuffer>, tex: Option<glow::Texture>, size: (i32, i32), at: f32 }

pub struct Shader {
    clouds: glow::Program, clouds_at: [Place; 2],
    stage: glow::Program, stage_at: [Place; 8],
    vao: glow::VertexArray,
    drawn: Mutex<Clouds>,
}

fn build(gl: &glow::Context, version: &str, frag: &str) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, src) in [(glow::VERTEX_SHADER, VERT), (glow::FRAGMENT_SHADER, frag)] {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, &format!("{version}{src}"));
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) { return Err(gl.get_shader_info_log(s)); }
            gl.attach_shader(program, s);
            shaders.push(s);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) { return Err(gl.get_program_info_log(program)); }
        for s in shaders { gl.detach_shader(program, s); gl.delete_shader(s); }
        Ok(program)
    }
}

impl Clouds {
    fn fit(&mut self, gl: &glow::Context, size: (i32, i32)) -> Result<(), String> {
        if self.size == size { return Ok(()); }
        unsafe {
            let tex = match self.tex { Some(t) => t, None => *self.tex.insert(gl.create_texture()?) };
            let fbo = match self.fbo { Some(f) => f, None => *self.fbo.insert(gl.create_framebuffer()?) };
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            // Half floats keep the dark parts free of bands; plain bytes where those can't be drawn to.
            for (kept, kind) in [(glow::RGBA16F, glow::HALF_FLOAT), (glow::RGBA8, glow::UNSIGNED_BYTE)] {
                gl.tex_image_2d(glow::TEXTURE_2D, 0, kept as i32, size.0, size.1, 0, glow::RGBA, kind, glow::PixelUnpackData::Slice(None));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
                if gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE {
                    (self.size, self.at) = (size, f32::MIN);
                    return Ok(());
                }
            }
        }
        Err("no picture to draw the clouds in".into())
    }
}

impl Shader {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        let header = egui_glow::ShaderVersion::get(gl);
        let version = if header.is_embedded() { "#version 300 es\nprecision highp float;\n" } else { "#version 330 core\n" };
        let (clouds, stage) = (build(gl, version, &format!("{NOISE}{CLOUDS}"))?, build(gl, version, &format!("{NOISE}{STAGE}"))?);
        let at = |p, n: &str| unsafe { gl.get_uniform_location(p, n) };
        Ok(Self {
            clouds_at: ["res", "time"].map(|n| at(clouds, n)),
            stage_at: ["res", "time", "dim", "c1", "c2", "c3", "lvl", "clouds"].map(|n| at(stage, n)),
            clouds, stage, vao: unsafe { gl.create_vertex_array()? }, drawn: Default::default(),
        })
    }

    fn draw(&self, gl: &glow::Context, f: &Frame, view: [i32; 4], target: Option<glow::Framebuffer>) {
        let [x, y, w, h] = view;
        if w < 1 || h < 1 { return; }
        let mut c = self.drawn.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            let small = ((w + 1) / 2, (h + 1) / 2);
            let ready = c.fit(gl, small);
            if ready.is_ok() && (f.time - c.at).abs() >= 0.030 {
                c.at = f.time;
                gl.bind_framebuffer(glow::FRAMEBUFFER, c.fbo);
                gl.disable(glow::SCISSOR_TEST);
                gl.disable(glow::BLEND);
                gl.viewport(0, 0, small.0, small.1);
                gl.use_program(Some(self.clouds));
                gl.uniform_2_f32(self.clouds_at[0].as_ref(), w as f32, h as f32);
                gl.uniform_1_f32(self.clouds_at[1].as_ref(), f.time);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.enable(glow::BLEND);
                gl.enable(glow::SCISSOR_TEST);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, target);
            gl.viewport(x, y, w, h);
            gl.bind_texture(glow::TEXTURE_2D, c.tex);
            gl.use_program(Some(self.stage));
            let at = &self.stage_at;
            gl.uniform_2_f32(at[0].as_ref(), w as f32, h as f32);
            gl.uniform_1_f32(at[1].as_ref(), f.time);
            gl.uniform_1_f32(at[2].as_ref(), f.dim);
            for (i, c) in f.colors.iter().enumerate() { gl.uniform_3_f32(at[3 + i].as_ref(), c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0); }
            let [bass, mid, treble, beat] = f.level;
            gl.uniform_4_f32(at[6].as_ref(), bass, mid, treble, beat);
            gl.uniform_1_i32(at[7].as_ref(), 0);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

pub fn paint(ui: &egui::Ui, rect: Rect, shader: &Arc<Shader>, frame: Frame) {
    let shader = shader.clone();
    let cb = egui_glow::CallbackFn::new(move |info, painter| {
        let v = info.viewport_in_pixels();
        shader.draw(painter.gl(), &frame, [v.left_px, v.from_bottom_px, v.width_px, v.height_px], painter.intermediate_fbo());
    });
    ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(cb) });
}

/// Textured cover in perspective with rounded corners. Returns its outline, for a smooth edge.
pub fn quad(ui: &egui::Ui, tex: TextureId, p: [Pos2; 4], tint_top: Color32, tint_bottom: Color32, flip_v: bool) -> Vec<Pos2> {
    card(ui, tex, p, tint_top, tint_bottom, flip_v, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), (0.045, 0.045))
}

/// `quad` showing only the `part` of the texture, with corner radii given as fractions of each side.
#[allow(clippy::too_many_arguments)]
pub fn card(ui: &egui::Ui, tex: TextureId, p: [Pos2; 4], tint_top: Color32, tint_bottom: Color32, flip_v: bool, part: Rect, radius: (f32, f32)) -> Vec<Pos2> {
    let steps = |r: f32| {
        let r = r.clamp(0.001, 0.49);
        // Evenly spaced around the corner's arc, so big covers stay smooth.
        let arc = |i: i32| r * (1.0 - (i as f32 / 7.0 * std::f32::consts::FRAC_PI_4).tan());
        let mut v: Vec<f32> = (0..=7).rev().map(arc).collect();
        v.extend((1..10).map(|i| r + (1.0 - 2.0 * r) * i as f32 / 10.0));
        v.extend((0..=7).map(|i| 1.0 - arc(i)));
        (r, v)
    };
    let ((rx, across), (ry, down)) = (steps(radius.0), steps(radius.1));
    let n = across.len() as u32;
    let mut m = Mesh::with_texture(tex);
    let mut outline_at = Vec::new();
    let h_l = p[3].y - p[0].y;
    let h_r = p[2].y - p[1].y;
    for &v0 in &down {
        for &s0 in &across {
            // Pull points in the corner boxes onto the corner ellipse.
            let (cs, cv) = (s0.clamp(rx, 1.0 - rx), v0.clamp(ry, 1.0 - ry));
            let (dx, dy) = ((s0 - cs) / rx, (v0 - cv) / ry);
            let len = (dx * dx + dy * dy).sqrt();
            let k = if len > 1.0 { 1.0 / len } else { 1.0 };
            let (s, v) = (cs + dx * k * rx, cv + dy * k * ry);
            // Perspective correction for a vertically symmetric trapezoid.
            let w = (h_l + (h_r - h_l) * s).max(0.001);
            let u = if h_l > 0.0 { s * h_r / w } else { s };
            let top = p[0].lerp(p[1], s);
            let bot = p[3].lerp(p[2], s);
            let color = crate::theme::mix_rgba(tint_top, tint_bottom, v);
            m.vertices.push(egui::epaint::Vertex { pos: top.lerp(bot, v), uv: pos2(part.min.x + u * part.width(), part.min.y + if flip_v { 1.0 - v } else { v } * part.height()), color });
        }
    }
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = j * n + i;
            m.add_triangle(a, a + 1, a + n);
            m.add_triangle(a + 1, a + n + 1, a + n);
        }
    }
    let at = |i: u32, j: u32| (j * n + i) as usize;
    outline_at.extend((0..n).map(|i| at(i, 0)));
    outline_at.extend((1..n).map(|j| at(n - 1, j)));
    outline_at.extend((0..n - 1).rev().map(|i| at(i, n - 1)));
    outline_at.extend((1..n - 1).rev().map(|j| at(0, j)));
    let mut outline: Vec<Pos2> = outline_at.into_iter().map(|i| m.vertices[i].pos).collect();
    outline.dedup_by(|a, b| a.distance(*b) < 0.3);
    ui.painter().add(egui::Shape::mesh(m));
    outline
}

const VERT: &str = r#"
out vec2 uv;
void main() {
    vec2 p = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    uv = p * 0.5 + 0.5;
    gl_Position = vec4(p, 0.0, 1.0);
}
"#;

const NOISE: &str = r#"
in vec2 uv;
out vec4 o;
uniform vec2 res;
uniform float time;
float hash(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
float fbm(vec2 p) {
    float v = 0.0, a = 0.5;
    for (int i = 0; i < 5; i++) { v += a * noise(p); p = mat2(1.6, 1.2, -1.2, 1.6) * p; a *= 0.5; }
    return v;
}
"#;

/// How thick each of the three layers of cloud is.
const CLOUDS: &str = r#"
void main() {
    vec2 u = vec2(uv.x, 1.0 - uv.y);
    float wide = res.x / res.y, t = time * 0.02;
    vec2 q = vec2(u.x * wide, u.y) * 2.1 + vec2(t, -t * 0.7);
    float warp = fbm(q * 1.4 + 3.0);
    float n = fbm(q + warp * 1.5);
    float wisps = fbm(vec2((q.x + q.y) * 0.9, (q.y - q.x) * 0.35) * 1.8 + warp);
    o = vec4(n, wisps, fbm(q * 0.8 + 9.0), 1.0);
}
"#;

const STAGE: &str = r#"
uniform float dim;
uniform vec3 c1, c2, c3;
uniform vec4 lvl;          // bass mid treble beat
uniform sampler2D clouds;

// The app's backdrop: a violet night with drifting clouds and strands of light over a dark floor.
float strand(float d, float core, float soft) { return exp(-abs(d) * core) + 0.30 * exp(-abs(d) * soft); }
float hot(float x, float at, float w) { float k = (x - at) / w; return exp(-k * k); }
vec3 stage() {
    vec2 u = vec2(uv.x, 1.0 - uv.y);
    vec3 col = mix(vec3(0.006, 0.005, 0.010) + c1 * 0.022, vec3(0.003, 0.002, 0.006) + c3 * 0.010, u.y);
    // Clouds, thickest along a diagonal from the lower left to the upper right.
    vec3 fog = texture(clouds, uv).rgb;
    float n = fog.x, wisps = fog.y;
    float lane = u.y - (0.78 - 0.80 * u.x);
    float band = exp(-lane * lane * 11.0);
    col += c1 * pow(max(n - 0.18, 0.0), 2.4) * band * (2.0 + lvl.x * 0.9);
    col += c2 * pow(max(wisps - 0.15, 0.0), 3.6) * band * (3.4 + lvl.y * 1.5);
    col += c3 * pow(max(fog.z - 0.25, 0.0), 2.4) * 0.75;
    col += c1 * exp(-dot(u - vec2(0.36, 0.40), u - vec2(0.36, 0.40)) * 12.0) * (0.05 + lvl.x * 0.07);
    // Strands of light. Each has a bright core, a soft body and a faint veil hanging below it.
    float sway = sin(time * 0.21) * 0.008, lift = lvl.x * 0.010;
    float f1 = 0.38 + 0.47 * (1.0 - exp(-(u.x - 0.06) * 3.4)) + sway;
    float f2 = 0.700 + 1.05 * (u.x - 0.62) * (u.x - 0.62) - sway - lift;
    float f3 = 0.83 - 0.62 * pow(max(u.x - 0.34, 0.0), 1.25) + sway;
    float f4 = f1 + 0.035 + 0.10 * (u.x - 0.3);
    vec3 pale = mix(c1, vec3(1.0), 0.35);
    float a1 = 0.10 + hot(u.x, 0.17, 0.11) + hot(u.x, 0.60, 0.14) * 0.55;
    col += pale * strand(u.y - f1, 330.0, 38.0) * a1 * (0.42 + lvl.x * 0.45);
    col += c1 * exp(-max(u.y - f1, 0.0) * 9.0) * step(f1, u.y) * a1 * 0.16;
    col += c2 * strand(u.y - f4, 420.0, 60.0) * hot(u.x, 0.30, 0.14) * 0.26;
    col += mix(c3, vec3(1.0), 0.22) * strand(u.y - f2, 210.0, 26.0) * (hot(u.x, 0.62, 0.17) + hot(u.x, 0.9, 0.12) * 0.4) * (0.6 + lvl.y * 0.7);
    col += c3 * exp(-max(u.y - f2, 0.0) * 12.0) * step(f2, u.y) * hot(u.x, 0.62, 0.2) * 0.20;
    col += pale * strand(u.y - f3, 300.0, 30.0) * (hot(u.x, 0.95, 0.22) * 0.8 + 0.08 * smoothstep(0.36, 0.62, u.x)) * (0.45 + lvl.z * 0.6);
    // A shaft of light standing on the floor under the records.
    float shaft = exp(-abs(u.x - 0.44) * 120.0) + 0.22 * exp(-abs(u.x - 0.44) * 22.0);
    col += pale * shaft * smoothstep(0.50, 0.62, u.y) * exp(-max(u.y - 0.62, 0.0) * 7.0) * (0.10 + lvl.w * 0.16);
    // Stars.
    vec2 g = gl_FragCoord.xy / 1.6;
    float star = step(0.9992, hash(floor(g))) * hash(floor(g) + 7.0);
    col += mix(c1, vec3(1.0), 0.65) * star * 0.5 * (1.0 - u.y);
    return col;
}
void main() {
    vec3 col = stage();
    col *= 1.0 - 0.45 * pow(length(uv - 0.5) * 1.25, 2.4);
    col *= 1.0 - dim;
    col += (hash(uv * res + fract(time)) - 0.5) / 180.0;
    o = vec4(col, 1.0);
}
"#;

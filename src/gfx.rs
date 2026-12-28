//! GPU shaders: the living background and the visualizers, plus textured art helpers.
use crate::audio::{Analysis, BANDS, WAVE};
use eframe::egui::{self, pos2, Color32, Mesh, Pos2, Rect, TextureId};
use eframe::{egui_glow, glow};
use glow::HasContext;
use std::sync::Arc;

pub const VISUALS: [&str; 6] = ["Nebula", "Warp Tunnel", "Neon Horizon", "Liquid Chrome", "Solar Ring", "Laser Scope"];

#[derive(Clone)]
pub struct Frame {
    pub mode: i32,
    pub time: f32,
    pub energy_time: f32,
    pub dim: f32,
    pub colors: [Color32; 3],
    pub audio: Analysis,
}

pub struct Shader { program: glow::Program, vao: glow::VertexArray }

impl Shader {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        let header = egui_glow::ShaderVersion::get(gl);
        let version = if header.is_embedded() { "#version 300 es\nprecision highp float;\n" } else { "#version 330 core\n" };
        unsafe {
            let program = gl.create_program()?;
            let mut shaders = Vec::new();
            for (kind, src) in [(glow::VERTEX_SHADER, VERT), (glow::FRAGMENT_SHADER, FRAG)] {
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
            Ok(Self { program, vao: gl.create_vertex_array()? })
        }
    }

    fn draw(&self, gl: &glow::Context, f: &Frame, w: f32, h: f32) {
        unsafe {
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            let loc = |n: &str| gl.get_uniform_location(self.program, n);
            gl.uniform_2_f32(loc("res").as_ref(), w, h);
            gl.uniform_1_i32(loc("mode").as_ref(), f.mode);
            gl.uniform_1_f32(loc("time").as_ref(), f.time);
            gl.uniform_1_f32(loc("etime").as_ref(), f.energy_time);
            gl.uniform_1_f32(loc("dim").as_ref(), f.dim);
            for (i, n) in ["c1", "c2", "c3"].iter().enumerate() {
                let c = f.colors[i];
                gl.uniform_3_f32(loc(n).as_ref(), c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0);
            }
            gl.uniform_4_f32(loc("lvl").as_ref(), f.audio.bass, f.audio.mid, f.audio.treble, f.audio.beat);
            let spec: [f32; BANDS] = f.audio.spectrum;
            gl.uniform_1_f32_slice(loc("spec[0]").as_ref(), &spec);
            let wave: [f32; WAVE / 2] = std::array::from_fn(|i| f.audio.wave[i * 2]);
            gl.uniform_1_f32_slice(loc("wav[0]").as_ref(), &wave);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

pub fn paint(ui: &egui::Ui, rect: Rect, shader: &Arc<Shader>, frame: Frame) {
    let shader = shader.clone();
    let cb = egui_glow::CallbackFn::new(move |info, painter| {
        let v = info.viewport_in_pixels();
        shader.draw(painter.gl(), &frame, v.width_px as f32, v.height_px as f32);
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

const FRAG: &str = r#"
in vec2 uv;
out vec4 o;
uniform vec2 res;
uniform int mode;
uniform float time, etime, dim;
uniform vec3 c1, c2, c3;
uniform vec4 lvl;          // bass mid treble beat
uniform float spec[64];
uniform float wav[128];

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
float band(float x) {
    float f = clamp(x, 0.0, 1.0) * 63.0;
    int i = int(floor(f));
    return mix(spec[i], spec[min(i + 1, 63)], fract(f));
}
float wave(float x) {
    float f = clamp(x, 0.0, 1.0) * 127.0;
    int i = int(floor(f));
    return mix(wav[i], wav[min(i + 1, 127)], fract(f));
}
vec3 pal(float t) {
    t = fract(t) * 3.0;
    if (t < 1.0) return mix(c1, c2, t);
    if (t < 2.0) return mix(c2, c3, t - 1.0);
    return mix(c3, c1, t - 2.0);
}
float stars(vec2 p, float scale) {
    vec2 g = p * scale, i = floor(g), f = fract(g) - 0.5;
    float h = hash(i);
    if (h < 0.93) return 0.0;
    vec2 off = vec2(hash(i + 7.1), hash(i + 3.3)) - 0.5;
    return smoothstep(0.09, 0.0, length(f - off * 0.7)) * (0.5 + 0.5 * sin(time * 2.0 + h * 60.0));
}

vec3 nebula(vec2 p) {
    float t = etime * 0.08;
    vec2 q = vec2(fbm(p * 1.3 + t), fbm(p * 1.3 - t + 4.0));
    vec2 r = vec2(fbm(p * 1.6 + q * 2.2 + vec2(1.7, 9.2) + t), fbm(p * 1.6 + q * 2.2 + vec2(8.3, 2.8) - t));
    float n = fbm(p * 1.2 + r * 2.0);
    vec3 col = mix(vec3(0.015, 0.012, 0.035), c1 * 0.55, smoothstep(0.25, 0.85, n));
    col = mix(col, c2 * 0.75, smoothstep(0.45, 0.95, r.x) * 0.7);
    col += c3 * pow(max(r.y - 0.45, 0.0), 2.0) * (1.4 + lvl.x * 2.5);
    col += vec3(stars(p + q * 0.05, 38.0) + stars(p, 71.0) * 0.6) * (0.5 + lvl.z);
    return col * (0.75 + 0.35 * lvl.x);
}

vec3 tunnel(vec2 p) {
    float r = length(p) + 1e-3, a = atan(p.y, p.x);
    float z = 0.35 / r + etime * 0.55;
    float seg = (a / 6.28318 + 0.5);
    float s = band(abs(fract(seg * 2.0 + z * 0.03) - 0.5) * 1.7);
    float rings = pow(1.0 - abs(fract(z * 2.0) - 0.5) * 2.0, 8.0);
    float spokes = pow(1.0 - abs(fract(seg * 24.0 + z * 0.15) - 0.5) * 2.0, 10.0);
    vec3 col = pal(z * 0.08) * (rings * (0.35 + s * 2.2) + spokes * (0.12 + s));
    col += pal(seg + time * 0.03) * s * s * 0.35;
    col *= smoothstep(0.02, 0.45, r);
    col += c2 * exp(-r * 9.0) * (0.4 + lvl.w * 1.4);
    return col;
}

vec3 horizon(vec2 p) {
    float h = 0.02;
    vec3 col = mix(vec3(0.02, 0.005, 0.06), c2 * 0.35, smoothstep(0.55, 0.0, p.y - h));
    col += vec3(stars(p, 45.0)) * smoothstep(0.1, 0.4, p.y);
    vec2 sc = p - vec2(0.0, 0.2);
    float sr = 0.2 + lvl.x * 0.025;
    float sun = smoothstep(sr, sr - 0.004, length(sc));
    float cut = step(0.35, fract((sc.y - time * 0.02) * 28.0) + smoothstep(-0.08, 0.14, sc.y));
    col = mix(col, mix(c1, c3, smoothstep(-0.2, 0.2, sc.y)) * 1.15, sun * cut);
    col += c1 * exp(-max(length(sc) - sr, 0.0) * 11.0) * 0.35;
    // Mountains follow the spectrum.
    float mx = abs(p.x) * 0.8;
    float m = h + 0.012 + band(mx) * 0.2 * smoothstep(0.02, 0.3, abs(p.x));
    if (p.y < m && p.y > h) col = vec3(0.01, 0.0, 0.03);
    col += c3 * exp(-abs(p.y - m) * 260.0) * step(h, p.y);
    if (p.y < h) {
        float d = 0.12 / (h - p.y + 0.004);
        float gx = abs(fract(p.x * d * 2.2) - 0.5);
        float gz = abs(fract(d * 1.2 + etime * 0.9) - 0.5);
        float fw = d * 0.012;
        float line = smoothstep(0.5 - fw, 0.5, gx) + smoothstep(0.5 - fw * 1.6, 0.5, gz);
        col = vec3(0.012, 0.0, 0.03) + c2 * line * (0.55 + lvl.x) * exp(-d * 0.11);
        col += c1 * exp(-(h - p.y) * 22.0) * 0.5;
    }
    return col;
}

vec3 chrome(vec2 p) {
    float t = etime * 0.45;
    float field = 0.0;
    for (int i = 0; i < 7; i++) {
        float fi = float(i);
        float e = band(fi / 8.0 + 0.04);
        vec2 c = vec2(sin(t * (0.7 + fi * 0.13) + fi * 2.1), cos(t * (0.5 + fi * 0.17) + fi * 4.2)) * (0.16 + 0.045 * fi);
        float rad = 0.055 + e * 0.085;
        field += rad * rad / (dot(p - c, p - c) + 1e-4);
    }
    vec3 bg = nebula(p * 0.6) * 0.3;
    float edge = smoothstep(0.9, 1.05, field);
    float depth = clamp((field - 1.0) * 0.45, 0.0, 1.0);
    vec3 liquid = pal(depth * 0.9 + p.y * 0.6 + time * 0.04);
    liquid += 0.55 * pow(0.5 + 0.5 * sin(field * 5.0 - time * 1.5), 6.0);
    liquid *= 0.55 + 0.6 * sqrt(depth);
    vec3 col = mix(bg, liquid, edge);
    col += c2 * exp(-abs(field - 1.0) * 7.0) * 0.6;
    return col;
}

vec3 ring(vec2 p) {
    p *= 1.2;
    float r = length(p), a = atan(p.x, p.y) / 3.14159;
    float s = band(abs(a));
    vec3 col = nebula(p) * 0.25;
    float base = 0.19 + lvl.x * 0.025;
    float bars = smoothstep(0.42, 0.28, abs(fract(a * 90.0) - 0.5));
    float len = base + s * 0.24;
    col += pal(abs(a) + time * 0.05) * bars * step(base, r) * step(r, len) * 1.2;
    col += pal(abs(a)) * exp(-abs(r - len) * 60.0) * s * 0.7;
    float w = wave(abs(a)) * 0.035;
    col += vec3(1.0) * exp(-abs(r - base + 0.025 - w) * 320.0) * 0.8;
    col += c1 * exp(-r * 7.0) * (0.25 + lvl.w);
    col += c3 * exp(-abs(r - 0.47 - lvl.w * 0.08) * 90.0) * lvl.w;
    return col;
}

vec3 scope(vec2 p) {
    float x = uv.x;
    vec3 col = vec3(0.008, 0.006, 0.02);
    vec2 g = abs(fract(p * 10.0) - 0.5);
    col += c1 * 0.05 * (smoothstep(0.47, 0.5, g.x) + smoothstep(0.47, 0.5, g.y));
    for (int i = 0; i < 5; i++) {
        float fi = float(i);
        float y = wave(x * 0.85 + fi * 0.03) * (0.24 - fi * 0.025) * sin(x * 3.14159) + sin(x * 9.0 + time + fi) * 0.006 * fi;
        float d = abs(p.y - y);
        col += pal(fi * 0.21 + x * 0.4) * (0.0022 / (d + 0.0015)) * (1.0 - fi * 0.16);
    }
    float b = band(x);
    col += pal(x) * step(uv.y, b * 0.16) * step(0.2, fract(x * 96.0)) * 0.45;
    return col;
}

// The app's backdrop: a violet night with drifting clouds and strands of light over a dark floor.
float strand(float d, float core, float soft) { return exp(-abs(d) * core) + 0.30 * exp(-abs(d) * soft); }
float hot(float x, float at, float w) { float k = (x - at) / w; return exp(-k * k); }
vec3 stage(vec2 p) {
    float wide = res.x / res.y;
    vec2 u = vec2(uv.x, 1.0 - uv.y);
    float t = time * 0.02;
    vec3 col = mix(vec3(0.006, 0.005, 0.010) + c1 * 0.022, vec3(0.003, 0.002, 0.006) + c3 * 0.010, u.y);
    // Clouds, thickest along a diagonal from the lower left to the upper right.
    vec2 q = vec2(u.x * wide, u.y) * 2.1 + vec2(t, -t * 0.7);
    float warp = fbm(q * 1.4 + 3.0);
    float n = fbm(q + warp * 1.5);
    float wisps = fbm(vec2((q.x + q.y) * 0.9, (q.y - q.x) * 0.35) * 1.8 + warp);
    float lane = u.y - (0.78 - 0.80 * u.x);
    float band = exp(-lane * lane * 11.0);
    col += c1 * pow(max(n - 0.18, 0.0), 2.4) * band * (2.0 + lvl.x * 0.9);
    col += c2 * pow(max(wisps - 0.15, 0.0), 3.6) * band * (3.4 + lvl.y * 1.5);
    col += c3 * pow(max(fbm(q * 0.8 + 9.0) - 0.25, 0.0), 2.4) * 0.75;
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
    vec2 p = (uv - 0.5) * vec2(res.x / res.y, 1.0);
    vec3 col;
    if (mode == 0) col = nebula(p);
    else if (mode == 1) col = tunnel(p);
    else if (mode == 2) col = horizon(p);
    else if (mode == 3) col = chrome(p);
    else if (mode == 4) col = ring(p);
    else if (mode == 5) col = scope(p);
    else col = stage(p);
    col *= 1.0 - 0.45 * pow(length(uv - 0.5) * 1.25, 2.4);
    col *= 1.0 - dim;
    col += (hash(uv * res + fract(time)) - 0.5) / 180.0;
    o = vec4(col, 1.0);
}
"#;

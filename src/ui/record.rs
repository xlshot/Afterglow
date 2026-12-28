//! The vinyl behind a cover, and the optional record drop: when the song changes the old record
//! slides out and the next one drops in. On the big screen a needle comes down on it, too.
use crate::app::App;
use crate::theme::{alpha, mix};
use crate::ui::kit::tone_lit;
use eframe::egui::{self, Color32, Pos2, Shape, Stroke, Ui, pos2, vec2};

/// When each part ends, in seconds after the song changed.
const OUT: f32 = 0.4;
const DOWN: f32 = 1.0;
/// The needle touches the record.
const LANDS: f32 = 1.45;

/// Where the record is on its way in or out, in cover widths, and how far the needle is down.
#[derive(Clone, Copy)]
pub struct Disc { shift: egui::Vec2, fade: f32, arm: Option<f32> }
impl Disc {
    pub const STILL: Disc = Disc { shift: vec2(0.0, 0.0), fade: 1.0, arm: None };
}

/// The record's place `t` seconds after the song changed.
fn pose(t: f32) -> (egui::Vec2, f32) {
    if t < OUT {
        let u = t / OUT;
        (vec2(0.5 * u * u, 0.0), 1.0 - u)
    } else if t < DOWN {
        let u = (t - OUT) / (DOWN - OUT);
        // Falls, then bounces once.
        let fall = if u < 0.68 { 1.0 - (u / 0.68).powi(2) } else { let b = (u - 0.68) / 0.32; 0.055 * 4.0 * b * (1.0 - b) };
        (vec2(0.0, -1.3 * fall), (u * 5.0).min(1.0))
    } else { (vec2(0.0, 0.0), 1.0) }
}

/// The playing record right now.
pub fn disc(app: &App, ui: &Ui) -> Disc {
    if !app.store.record_drop { return Disc::STILL; }
    let t = app.changed_at.map_or(f32::MAX, |c| c.elapsed().as_secs_f32());
    let (shift, fade) = pose(t);
    let arm = ui.ctx().animate_bool_with_time(egui::Id::unique("needle"), app.pb.playing && t >= DOWN, LANDS - DOWN);
    Disc { shift, fade, arm: Some(arm * arm * (3.0 - 2.0 * arm)) }
}

/// The vinyl peeking out by `out` (0 to 1) behind the cover of width `w` at `at`, turning while it plays.
pub fn vinyl(app: &App, ui: &Ui, at: Pos2, w: f32, out: f32, disc: Disc, turning: bool) {
    let c = at + vec2(w * (0.02 + 0.26 * out), 0.0) + disc.shift * w;
    let (r, k) = (w * 0.455, out * disc.fade);
    if k <= 0.0 { return; }
    let p = ui.painter();
    p.circle_filled(c, r, Color32::from_rgb(6, 4, 14).gamma_multiply(k));
    for i in 0..9 {
        let g = r * (0.42 + i as f32 * 0.062);
        p.circle_stroke(c, g, Stroke::new(1.0, alpha(mix(app.colors[0], Color32::WHITE, 0.2), (0.07 + 0.04 * (i % 3) as f32) * k)));
    }
    // Light catches the grooves in two opposite wedges.
    let spin = if turning { ui.ctx().input(|i| i.time) as f32 * 0.5 } else { 0.4 };
    for turn in [0.0, std::f32::consts::PI] {
        let mut m = egui::Mesh::default();
        for i in 0..=12 {
            let u = i as f32 / 12.0 - 0.5;
            let (s, co) = (0.35 * spin.sin() + turn - 0.5 + u * 0.75).sin_cos();
            let shine = alpha(mix(app.colors[0], Color32::WHITE, 0.35), (0.5 - u.abs()) * 0.55 * k);
            m.colored_vertex(c + vec2(co, s) * r * 0.36, Color32::TRANSPARENT);
            m.colored_vertex(c + vec2(co, s) * r * 0.97, shine);
            if i > 0 { let n = m.vertices.len() as u32; m.add_triangle(n - 4, n - 3, n - 2); m.add_triangle(n - 3, n - 2, n - 1); }
        }
        p.add(Shape::mesh(m));
    }
    p.circle_stroke(c, r, Stroke::new(5.0, alpha(tone_lit(), 0.10 * k)));
    p.circle_stroke(c, r, Stroke::new(1.5, alpha(tone_lit(), 0.75 * k)));
}

/// The arm beside the cover. Its needle works its way inward as the song goes on.
pub fn arm(app: &App, ui: &Ui, at: Pos2, w: f32, disc: Disc) {
    let Some(down) = disc.arm else { return };
    let played = app.pb.track.as_ref().map_or(0.0, |t| app.progress() as f32 / t.duration_ms.max(1) as f32).clamp(0.0, 1.0);
    let pivot = at + vec2(0.775, -0.40) * w;
    let rest = at + vec2(0.79, 0.13) * w;
    let groove = at + vec2(0.28, 0.0) * w + egui::Vec2::angled(0.24) * w * 0.455 * (0.88 - 0.27 * played);
    let tip = rest + (groove - rest) * down;
    // Raised off the record, its shadow falls farther away.
    let drop = vec2(0.006, 0.010) * w * (1.0 + 2.5 * (1.0 - down));
    let along = (tip - pivot).normalized();
    let across = along.rot90();
    let bend = pivot + (tip - pivot) * 0.62 - across * w * 0.022;
    let tube: Vec<Pos2> = (0..=20).map(|i| {
        let u = i as f32 / 20.0;
        pos2((1.0 - u).powi(2) * pivot.x + 2.0 * u * (1.0 - u) * bend.x + u * u * tip.x, (1.0 - u).powi(2) * pivot.y + 2.0 * u * (1.0 - u) * bend.y + u * u * tip.y)
    }).collect();
    let p = ui.painter();
    let ink = |c: Color32, a: f32| alpha(c, a);
    let steel = mix(tone_lit(), Color32::from_gray(214), 0.7);
    p.add(Shape::line(tube.iter().map(|q| *q + drop).collect(), Stroke::new(w * 0.016, ink(Color32::BLACK, 0.4))));
    // The counterweight behind the pivot, and the base.
    p.line_segment([pivot, pivot - along * w * 0.055], Stroke::new(w * 0.030, ink(Color32::from_gray(60), 1.0)));
    p.circle(pivot, w * 0.036, ink(Color32::from_rgb(22, 18, 34), 1.0), Stroke::new((w * 0.004).max(1.0), ink(tone_lit(), 0.8)));
    p.add(Shape::line(tube.clone(), Stroke::new(w * 0.013, ink(mix(steel, Color32::BLACK, 0.35), 1.0))));
    p.add(Shape::line(tube.iter().map(|q| *q - vec2(w * 0.002, 0.0)).collect(), Stroke::new(w * 0.005, ink(Color32::WHITE, 0.8))));
    p.circle_filled(pivot, w * 0.014, ink(steel, 1.0));
    // The head carrying the needle.
    let (a, b) = (tip - along * w * 0.035, tip + along * w * 0.022);
    let (n, f) = (across * w * 0.017, across * w * 0.012);
    p.add(Shape::convex_polygon(vec![a - n, a + n, b + f, b - f], ink(Color32::from_rgb(30, 26, 44), 1.0), Stroke::new((w * 0.003).max(1.0), ink(tone_lit(), 0.9))));
    if down > 0.98 { p.circle_filled(b, w * 0.007, ink(tone_lit(), 0.9)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_record_leaves_drops_and_settles() {
        assert_eq!(pose(0.0), (vec2(0.0, 0.0), 1.0));
        assert!(pose(OUT - 0.001).1 < 0.01);
        assert!(pose(OUT).0.y < -1.2);
        // Never below its place, and back in it when the needle comes.
        for i in 0..200 { assert!(pose(i as f32 * 0.01).0.y <= 1e-4); }
        assert_eq!(pose(DOWN), (vec2(0.0, 0.0), 1.0));
        assert!((pose(DOWN - 0.001).0.y).abs() < 0.01);
    }
}

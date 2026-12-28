//! Building blocks shared by the pages: the look (deep navy, violet neon).
#![allow(dead_code)]
use crate::app::App;
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, alpha, f, fb, mix, TEXT};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui};

pub const BG: Color32 = Color32::from_rgb(4, 2, 12);
pub const PANEL: Color32 = Color32::from_rgb(8, 5, 20);
pub const CARD: Color32 = Color32::from_rgb(18, 12, 40);
pub const MUTED: Color32 = Color32::from_rgb(158, 148, 190);

/// The app's accent in its four strengths, all taken from the album art.
#[derive(Clone, Copy)]
struct Tones { main: Color32, lit: Color32, edge: Color32, line: Color32 }

impl Tones {
    fn of(c: Color32) -> Self {
        let h = egui::ecolor::Hsva::from_srgb([c.r(), c.g(), c.b()]);
        // Black-and-white art gives silver rather than a made-up color.
        let vivid = (h.s / 0.6).min(1.0);
        let tone = |s: f32, v: f32, most: f32| {
            let mut v = v;
            loop {
                let [r, g, b] = egui::ecolor::Hsva::new(h.h, s * vivid, v, 1.0).to_srgb();
                let c = Color32::from_rgb(r, g, b);
                // Yellows and greens look far brighter than violets: bring them down to match.
                if brightness(c) <= most || v < 0.1 { return c; }
                v -= 0.02;
            }
        };
        Tones { main: tone(0.82, 0.96, 0.19), lit: tone(0.45, 1.0, 0.62), edge: tone(0.74, 0.80, 0.17), line: tone(0.70, 0.38, 0.045) }
    }
}

/// How bright a color looks, 0 to 1 (WCAG relative luminance).
fn brightness(c: Color32) -> f32 {
    let l = egui::Rgba::from(c);
    0.2126 * l.r() + 0.7152 * l.g() + 0.0722 * l.b()
}

thread_local!(static TONES: std::cell::Cell<Tones> = std::cell::Cell::new(Tones::of(Color32::from_rgb(150, 90, 255))));
/// Take the accent for this frame from the art's main color.
pub fn tint(c: Color32) { TONES.set(Tones::of(c)); }
/// Fills and glows; dark enough for white text.
pub fn tone() -> Color32 { TONES.get().main }
/// Highlights and lit text.
pub fn tone_lit() -> Color32 { TONES.get().lit }
/// The glowing edge of the floating panels.
pub fn tone_edge() -> Color32 { TONES.get().edge }
/// Quiet outlines and dividers.
pub fn tone_line() -> Color32 { TONES.get().line }

/// A bordered dark panel.
pub fn panel(ui: &Ui, r: Rect, radius: u8) {
    ui.painter().rect(r, radius, PANEL, Stroke::new(1.0, tone_line()), StrokeKind::Inside);
}

/// A floating panel: near-black glass with a neon edge in the art's color.
pub fn neon(ui: &Ui, r: Rect, radius: f32) {
    theme::halo(ui, r, radius, tone(), 0.28);
    // Solid: a light cover sliding by underneath would show through even a little glass.
    theme::gradient(ui, r, radius, Color32::from_rgb(13, 8, 32), Color32::from_rgb(6, 4, 17));
    ui.painter().rect_stroke(r, radius.round() as u8, Stroke::new(1.2, tone_edge()), StrokeKind::Inside);
}

/// A soft round blob of light, fading to nothing at its edge.
pub fn glow(ui: &Ui, c: Pos2, rx: f32, ry: f32, color: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, color);
    const N: u32 = 36;
    for i in 0..=N {
        let a = i as f32 / N as f32 * std::f32::consts::TAU;
        m.colored_vertex(c + vec2(a.cos() * rx, a.sin() * ry), Color32::TRANSPARENT);
    }
    for i in 0..N { m.add_triangle(0, 1 + i, 2 + i); }
    ui.painter().add(Shape::mesh(m));
}

/// The glowing neon ring of the hero art.
pub fn ring(ui: &Ui, c: Pos2, r: f32, color: Color32) {
    for (w, a) in [(r * 0.28, 0.04), (r * 0.16, 0.08), (r * 0.08, 0.16), (r * 0.035, 0.6)] {
        ui.painter().circle_stroke(c, r, Stroke::new(w, alpha(color, a)));
    }
    ui.painter().circle_stroke(c, r, Stroke::new((r * 0.012).max(1.0), mix(color, Color32::WHITE, 0.75)));
}

/// Night sky: violet and blue clouds with stars, clipped to `r`.
pub fn nebula(ui: &Ui, r: Rect, a: Color32, b: Color32, seed: u32) {
    let ui_p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    ui_p.rect_filled(r, 0, Color32::from_rgb(10, 7, 28));
    let mut k = seed.wrapping_mul(2654435761).wrapping_add(17);
    let mut rnd = move || { k ^= k << 13; k ^= k >> 17; k ^= k << 5; (k % 10_000) as f32 / 10_000.0 };
    let mut child = Ui::new(ui.ctx().clone(), ui.scope_id().with(("neb", seed)), egui::UiBuilder::new().layer_id(ui.layer_id()).max_rect(r));
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    child.set_opacity(ui.opacity());
    for i in 0..16 {
        let c = r.min + vec2(rnd() * r.width(), r.height() * (0.25 + rnd() * 0.85));
        let col = if i % 3 == 0 { b } else { a };
        glow(&child, c, r.width() * (0.10 + rnd() * 0.2), r.height() * (0.15 + rnd() * 0.3), alpha(col, 0.10 + rnd() * 0.16));
    }
    for _ in 0..(r.area() / 2600.0).min(220.0) as usize {
        let c = r.min + vec2(rnd() * r.width(), rnd() * r.height());
        child.painter().circle_filled(c, 0.4 + rnd() * rnd() * 1.4, Color32::from_white_alpha((40.0 + rnd() * 150.0) as u8));
    }
}

/// Fade the bottom of a picture into the page.
pub fn fade_down(ui: &Ui, r: Rect, to: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), Color32::TRANSPARENT);
    m.colored_vertex(r.right_top(), Color32::TRANSPARENT);
    m.colored_vertex(r.right_bottom(), to);
    m.colored_vertex(r.left_bottom(), to);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(m));
}

fn stand_in(seed: &str) -> (Color32, Color32) {
    let k = seed.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let hues = [(139, 61, 245), (70, 90, 230), (190, 60, 220), (50, 130, 210), (120, 40, 170)];
    let (r, g, b) = hues[k as usize % hues.len()];
    (Color32::from_rgb(r, g, b), Color32::from_rgb(r / 5, g / 5, b / 4))
}

/// Cover art filling `r` (cropped to its shape, never stretched), or a violet stand-in.
pub fn art(app: &mut App, ui: &mut Ui, r: Rect, url: Option<&str>, radius: f32, seed: &str) {
    if !ui.is_rect_visible(r) { return; }
    match app.cover(ui.ctx(), url) {
        Some(tex) => {
            let a = r.width() / r.height().max(1.0);
            let uv = if a >= 1.0 { Rect::from_center_size(pos2(0.5, 0.5), vec2(1.0, 1.0 / a)) } else { Rect::from_center_size(pos2(0.5, 0.5), vec2(a, 1.0)) };
            egui::Image::new((tex, r.size())).uv(uv).corner_radius(radius.round() as u8).paint_at(ui, r);
        }
        None => {
            let (top, bottom) = stand_in(seed);
            theme::gradient(ui, r, radius, top, bottom);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, ic::MUSIC_NOTES, fb((r.height() * 0.3).max(1.0)), Color32::from_white_alpha(110));
        }
    }
}

pub fn circle_art(app: &mut App, ui: &mut Ui, c: Pos2, r: f32, url: Option<&str>, seed: &str) {
    art(app, ui, Rect::from_center_size(c, vec2(r, r) * 2.0), url, r, seed);
}

/// Violet pill button with a label. `primary` is filled and glowing.
pub fn button(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, r: Rect, label: &str, primary: bool) -> Response {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    let h = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    let radius = r.height() / 2.0;
    if primary {
        theme::halo(ui, r, radius, tone(), 0.5 + h * 0.5);
        theme::gradient(ui, r, radius, mix(tone(), tone_lit(), 0.3 + h * 0.15), tone());
    } else {
        ui.painter().rect(r, radius, alpha(tone(), 0.10 + h * 0.18), Stroke::new(1.0, tone_line()), StrokeKind::Inside);
    }
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, fb((r.height() * 0.39).clamp(11.0, 15.0)), TEXT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The round play / pause button.
pub fn play_fab(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, c: Pos2, r: f32, playing: bool) -> Response {
    let resp = ui.interact(Rect::from_center_size(c, vec2(r, r) * 2.0), ui.scope_id().with(id), Sense::click());
    let h = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    let r = r * (1.0 + h * 0.07);
    for (grow, a) in [(r * 0.55, 0.07), (r * 0.3, 0.12), (r * 0.12, 0.3)] { ui.painter().circle_filled(c, r + grow, alpha(tone(), a * (0.7 + h * 0.3))); }
    ui.painter().circle(c, r, mix(mix(tone(), Color32::BLACK, 0.25), tone(), h * 0.6), Stroke::new((r * 0.07).max(1.2), tone_lit()));
    ui.painter().text(c, Align2::CENTER_CENTER, if playing { ic::PAUSE } else { ic::PLAY }, theme::icon(ic::PLAY, r * 0.95, true), Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Selectable chip; returns its response. Its width is in `response.rect`.
pub fn chip(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, pos: Pos2, label: &str, selected: bool) -> Response {
    let g = ui.painter().layout_no_wrap(label.to_owned(), f(13.0), TEXT);
    let r = Rect::from_min_size(pos, vec2(g.size().x + 26.0, 30.0));
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    if selected {
        theme::halo(ui, r, 15.0, tone(), 0.5);
        ui.painter().rect(r, 15, tone(), Stroke::new(1.0, tone_lit()), StrokeKind::Inside);
    } else {
        ui.painter().rect(r, 15, alpha(tone(), if resp.hovered() { 0.22 } else { 0.07 }), Stroke::new(1.0, tone_line()), StrokeKind::Inside);
    }
    ui.painter().galley(pos2(r.min.x + 13.0, r.center().y - g.size().y / 2.0), g, TEXT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Underlined text tabs starting at `pos` (row height 30). Returns true if the choice changed.
pub fn tabs(ui: &mut Ui, id: &str, pos: Pos2, labels: &[&str], chosen: &mut usize) -> bool {
    let mut x = pos.x;
    let mut changed = false;
    for (i, label) in labels.iter().enumerate() {
        let g = ui.painter().layout_no_wrap(label.to_string(), fb(14.0), TEXT);
        let r = Rect::from_min_size(pos2(x, pos.y), vec2(g.size().x, 30.0));
        let resp = ui.interact(r.expand2(vec2(8.0, 0.0)), ui.scope_id().with((id, i)), Sense::click());
        let on = *chosen == i;
        ui.painter().galley_with_override_text_color(pos2(x, pos.y + 5.0), g, if on || resp.hovered() { TEXT } else { MUTED });
        if on { ui.painter().line_segment([pos2(x, r.max.y), pos2(r.max.x, r.max.y)], Stroke::new(2.5, tone())); }
        x = r.max.x + 22.0;
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on { *chosen = i; changed = true; }
    }
    changed
}

/// Section title with an optional "See all" at the right edge. Returns true when that is clicked.
pub fn section(ui: &mut Ui, r: Rect, title: &str, see_all: bool) -> bool {
    theme::clip_text(ui, r.left_center(), Align2::LEFT_CENTER, title, fb(18.0), TEXT, r.width() - 90.0);
    if !see_all { return false; }
    let at = Rect::from_min_max(pos2(r.max.x - 72.0, r.min.y), r.max);
    let resp = ui.interact(at, ui.scope_id().with(("seeall", title)), Sense::click());
    ui.painter().text(at.right_center(), Align2::RIGHT_CENTER, format!("See all {}", ic::ARROW_RIGHT), f(13.0), if resp.hovered() { TEXT } else { tone_lit() });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A picture card: art with a title and line over its lower part, and a small play button.
/// Returns (card clicked, play clicked).
#[allow(clippy::too_many_arguments)]
pub fn tile(app: &mut App, ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug + Copy, r: Rect, url: Option<&str>, title: &str, sub: &str, play: bool) -> (bool, bool) {
    if !ui.is_rect_visible(r) { return (false, false); }
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    let h = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    if h > 0.0 { theme::halo(ui, r, 12.0, tone(), h); }
    art(app, ui, r, url, 12.0, title);
    let shade = Rect::from_min_max(pos2(r.min.x, r.max.y - r.height() * 0.5), r.max);
    let edge = Color32::from_rgba_unmultiplied(8, 5, 20, 235);
    theme::gradient(ui, shade, 12.0, Color32::TRANSPARENT, edge);
    ui.painter().rect_stroke(r, 12, Stroke::new(1.0, mix(tone_line(), tone_lit(), h)), StrokeKind::Inside);
    let room = r.width() - if play { 46.0 } else { 16.0 };
    theme::clip_text(ui, pos2(r.min.x + 10.0, r.max.y - 30.0), Align2::LEFT_CENTER, title, fb(13.5), TEXT, room);
    theme::clip_text(ui, pos2(r.min.x + 10.0, r.max.y - 13.0), Align2::LEFT_CENTER, sub, f(11.5), MUTED, room);
    let mut played = false;
    if play {
        let c = pos2(r.max.x - 20.0, r.max.y - 24.0);
        let pr = ui.interact(Rect::from_center_size(c, vec2(26.0, 26.0)), ui.scope_id().with((id, "p")), Sense::click());
        ui.painter().circle_filled(c, if pr.hovered() { 14.0 } else { 12.5 }, if pr.hovered() { tone() } else { mix(tone_lit(), Color32::WHITE, 0.55) });
        ui.painter().text(c, Align2::CENTER_CENTER, ic::PLAY, theme::icon(ic::PLAY, 12.0, true), if pr.hovered() { Color32::WHITE } else { mix(tone(), Color32::BLACK, 0.65) });
        played = pr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    }
    let clicked = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    (clicked && !played, played)
}

/// One song in a list, 48 high. Click plays it (the caller decides what list); right-click has
/// queue, like and never-play. Returns true when it should play.
pub fn track_row(app: &mut App, ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, r: Rect, t: &Track) -> bool {
    if !ui.is_rect_visible(r) { return false; }
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    let plus = Rect::from_center_size(pos2(r.max.x - 48.0, r.center().y), vec2(28.0, 32.0));
    let queue = ui.interact(plus, resp.id.with("queue"), Sense::click());
    let near = resp.hovered() || queue.hovered();
    let now = app.pb.track.as_ref().is_some_and(|p| p.id == t.id);
    if near || now { ui.painter().rect_filled(r, 10, alpha(tone(), if now { 0.18 } else { 0.10 })); }
    let art_r = Rect::from_min_size(pos2(r.min.x + 6.0, r.center().y - 19.0), vec2(38.0, 38.0));
    art(app, ui, art_r, t.art_url.as_deref(), 8.0, &t.album);
    let room = r.width() - 120.0;
    theme::clip_text(ui, pos2(art_r.max.x + 12.0, r.center().y - 8.0), Align2::LEFT_CENTER, &t.name, fb(13.5), if now { tone_lit() } else { TEXT }, room);
    let by = theme::clip_text(ui, pos2(art_r.max.x + 12.0, r.center().y + 10.0), Align2::LEFT_CENTER, &t.artist_line(), f(12.0), MUTED, room - 24.0);
    if t.explicit {
        let e = Rect::from_center_size(pos2(by.max.x + 15.0, by.center().y), vec2(13.0, 13.0));
        ui.painter().rect_filled(e, 3, mix(tone_lit(), Color32::from_gray(70), 0.6));
        ui.painter().text(e.center(), Align2::CENTER_CENTER, "E", fb(9.0), PANEL);
    }
    let end = pos2(r.max.x - 14.0, r.center().y);
    if near || now {
        let glyph = if now && app.pb.playing { ic::WAVEFORM } else { ic::PLAY };
        ui.painter().text(end, Align2::RIGHT_CENTER, glyph, theme::icon(glyph, 14.0, true), tone_lit());
    } else {
        ui.painter().text(end, Align2::RIGHT_CENTER, theme::mmss(t.duration_ms), f(12.5), MUTED);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut play = resp.clicked();
    if near {
        let ink = if queue.hovered() { TEXT } else { tone_lit() };
        if queue.hovered() { ui.painter().circle_filled(plus.center(), 13.0, alpha(tone(), 0.35)); }
        ui.painter().text(plus.center(), Align2::CENTER_CENTER, ic::PLUS, theme::icon(ic::PLUS, 16.0, false), ink);
    }
    if queue.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Add to queue").clicked() { app.queue_track(t); }
    resp.context_menu(|ui| play |= track_menu(app, ui, t));
    play
}

/// What can be done with a song, for its right-click menu. Returns true for "Play".
pub fn track_menu(app: &mut App, ui: &mut Ui, t: &Track) -> bool {
    let mut play = false;
    if ui.button("Play").clicked() { play = true; ui.close(); }
    if ui.button("Add to queue").clicked() { app.queue_track(t); ui.close(); }
    let lists: Vec<(String, String)> = app.library.iter().filter(|c| c.kind == Kind::Playlist && c.access != Access::View).map(|c| (c.id.clone(), c.name.clone())).collect();
    if !lists.is_empty() {
        ui.menu_button("Add to playlist", |ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| for (playlist_id, name) in lists {
                if ui.button(name).clicked() { app.send(Cmd::AddToPlaylist { playlist_id, uri: t.uri.clone() }); ui.close(); }
            });
        });
    }
    ui.menu_button("Rate", |ui| for n in (0..=5u8).rev() {
        if ui.button(if n == 0 { "Clear".to_string() } else { "★".repeat(n as usize) }).clicked() {
            if n == 0 { app.store.ratings.remove(&t.id); } else { app.store.ratings.insert(t.id.clone(), n); }
            app.store.dirty = true;
            ui.close();
        }
    });
    if ui.button("Like").clicked() { app.liked.insert(t.uri.clone(), true); app.send(Cmd::SetLiked { uri: t.uri.clone(), liked: true }); ui.close(); }
    if ui.button("Go to album").clicked() { app.open_album(t); ui.close(); }
    if ui.button("Go to artist").clicked() { app.open_artist(t); ui.close(); }
    if ui.button("Never play this song").clicked() { app.block_track(t); ui.close(); }
    play
}

/// An on/off switch centred at `c`. Returns true when flipped.
pub fn toggle(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, c: Pos2, on: bool) -> bool {
    let r = Rect::from_center_size(c, vec2(38.0, 22.0));
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    let t = ui.ctx().animate_bool(resp.id.with("on"), on);
    ui.painter().rect_filled(r, 11, mix(Color32::from_rgb(48, 42, 70), tone(), t));
    ui.painter().circle_filled(pos2(r.min.x + 11.0 + 16.0 * t, c.y), 8.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A vertically scrolling page. `add` gets the page's left edge, top and usable width, and must
/// return the height it used; it paints with absolute positions.
pub fn page(ui: &mut Ui, area: Rect, id: &str, add: impl FnOnce(&mut Ui, Pos2, f32) -> f32) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    child.set_clip_rect(area);
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(&mut child, |ui| {
        let pad = if area.width() < 600.0 { 14.0 } else { 26.0 };
        let top = ui.cursor().min;
        let width = area.width() - pad * 2.0;
        let used = add(ui, pos2(area.min.x + pad, top.y), width);
        ui.allocate_rect(Rect::from_min_size(top, vec2(area.width(), used + 24.0)), Sense::hover());
    });
}

/// Live spectrum: thin bars standing on a line, with a short reflection under it.
pub fn bars(ui: &Ui, r: Rect, audio: &crate::audio::Analysis, color: Color32) {
    let n = (r.width() / 4.6) as usize;
    if n < 4 { return; }
    let bands = &audio.spectrum;
    let step = r.width() / n as f32;
    let floor = r.min.y + r.height() * 0.78;
    let mut m = Mesh::default();
    let mut bar = |x: f32, y0: f32, y1: f32, c0: Color32, c1: Color32| {
        let i = m.vertices.len() as u32;
        let w = (step * 0.6).min(3.0) / 2.0;
        m.colored_vertex(pos2(x - w, y0), c0);
        m.colored_vertex(pos2(x + w, y0), c0);
        m.colored_vertex(pos2(x + w, y1), c1);
        m.colored_vertex(pos2(x - w, y1), c1);
        m.add_triangle(i, i + 1, i + 2);
        m.add_triangle(i, i + 2, i + 3);
    };
    for i in 0..n {
        let u = i as f32 / (n - 1) as f32;
        // The low notes stand in the middle and the high ones run out to both ends.
        let d = (u * 2.0 - 1.0).abs();
        let v = bands[((d * (bands.len() - 1) as f32) as usize).min(bands.len() - 1)];
        let ripple = 0.62 + 0.38 * (i as f32 * 2.4).sin() * (i as f32 * 0.7).cos();
        let h = ((v * ripple * (1.0 - d * d * 0.8) + 0.03) * (floor - r.min.y)).clamp(1.5, floor - r.min.y);
        let x = r.min.x + step * (i as f32 + 0.5);
        let fade = 1.0 - d.powi(4);
        bar(x, floor - h, floor, alpha(mix(color, tone_lit(), 0.45), 0.95 * fade), alpha(color, 0.75 * fade));
        bar(x, floor + 1.5, floor + 1.5 + h * 0.28, alpha(color, 0.30 * fade), Color32::TRANSPARENT);
    }
    ui.painter().add(Shape::mesh(m));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_album_color_stays_readable() {
        for i in 0..36 {
            let [r, g, b] = egui::ecolor::Hsva::new(i as f32 / 36.0, 0.9, 1.0, 1.0).to_srgb();
            let t = Tones::of(Color32::from_rgb(r, g, b));
            // White text on the fill, and lit text on a panel, both reach at least 4:1.
            assert!(1.05 / (brightness(t.main) + 0.05) >= 4.0, "{i}");
            assert!((brightness(t.lit) + 0.05) / (brightness(PANEL) + 0.05) >= 4.0, "{i}");
        }
        let gray = Tones::of(Color32::from_gray(180)).edge;
        assert!(gray.r() == gray.g() && gray.g() == gray.b());
    }
}

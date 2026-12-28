//! The control deck: a glass console leaning back in perspective, with glowing keys, a waveform
//! selector and a Now Playing readout. It is drawn flat, then the whole drawing is tilted.
//! It can also lie flat as an ordinary bar.
use crate::app::{App, Drawer, Scene};
use crate::audio::{Analysis, BANDS};
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, TEXT, DIM, alpha, fb, f};
use eframe::egui::{self, Align2, Color32, Mesh, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use std::f32::consts::TAU;

/// Height the deck takes at the bottom of the window.
pub const HEIGHT: f32 = 194.0 + LIFT;
/// How far it floats above the bottom of the window.
const LIFT: f32 = 16.0;
/// Waveforms of the Visuals screen; the full-screen visualizers follow them.
pub const WAVES: [&str; 3] = ["Flow", "Pulse", "React"];

/// Width of the far edge compared with the near one.
const FAR: f32 = 0.88;
/// How much the slab's height shrinks on screen.
const SQUASH: f32 = 0.8;
/// Size of the drawing when it lies flat.
const FLAT: f32 = 0.85;

/// The tilt: maps the flat drawing onto the leaning slab, and the pointer back again.
#[derive(Clone, Copy)]
struct Tilt { cx: f32, top: f32, flat: f32, far: f32, squash: f32, wide: f32 }
impl Tilt {
    /// `level` runs from 0 (leaning back) to 1 (flat).
    fn new(cx: f32, top: f32, flat: f32, level: f32) -> Self {
        let to = |a: f32, b: f32| a + (b - a) * level;
        Tilt { cx, top, flat, far: to(FAR, 1.0), squash: to(SQUASH, FLAT), wide: to(1.0, FLAT) }
    }
    fn scale(&self, v: f32) -> f32 { self.far / (1.0 - v * (1.0 - self.far)) }
    fn p(&self, q: Pos2) -> Pos2 {
        let v = (q.y - self.top) / self.flat;
        let k = self.scale(v);
        pos2(self.cx + (q.x - self.cx) * k * self.wide, self.top + self.flat * self.squash * v * k)
    }
    fn back(&self, q: Pos2) -> Pos2 {
        let d = (q.y - self.top) / (self.flat * self.squash);
        let v = d / (self.far + d * (1.0 - self.far));
        pos2(self.cx + (q.x - self.cx) / (self.scale(v) * self.wide), self.top + v * self.flat)
    }
    /// Screen area covering a flat rectangle, for clicks and hovers.
    fn hit(&self, r: Rect) -> Rect {
        Rect::from_points(&[self.p(r.left_top()), self.p(r.right_top()), self.p(r.left_bottom()), self.p(r.right_bottom())])
    }
}

fn lay_back(ui: &Ui, layer: egui::LayerId, tilt: Tilt) { warp(ui, layer, |p| tilt.p(p)); }

/// Take what was painted on `layer`, bend it with `map`, and paint it onto `ui`.
pub fn warp(ui: &Ui, layer: egui::LayerId, map: impl Fn(Pos2) -> Pos2) {
    let ctx = ui.ctx().clone();
    let shapes: Vec<egui::epaint::ClippedShape> = ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let shapes: Vec<_> = list.all_entries().cloned().collect();
        for i in 0..shapes.len() { list.reset_shape(egui::layers::ShapeIdx(i)); }
        shapes
    });
    for prim in ctx.tessellate(shapes, ctx.pixels_per_point()) {
        if let egui::epaint::Primitive::Mesh(mut mesh) = prim.primitive {
            for v in &mut mesh.vertices { v.pos = map(v.pos); }
            ui.painter().add(Shape::mesh(mesh));
        }
    }
}

fn light(c: Color32) -> Color32 { theme::mix(c, Color32::WHITE, 0.45) }

fn poly(ui: &Ui, pts: &[Pos2], colors: &[Color32]) {
    let mut m = Mesh::default();
    for (p, c) in pts.iter().zip(colors) { m.colored_vertex(*p, *c); }
    for i in 1..pts.len() as u32 - 1 { m.add_triangle(0, i, i + 1); }
    ui.painter().add(Shape::mesh(m));
}

fn glow_line(ui: &Ui, a: Pos2, b: Pos2, width: f32, color: Color32) {
    for (grow, k) in [(5.0, 0.08), (2.6, 0.16), (1.0, 1.0)] {
        ui.painter().line_segment([a, b], Stroke::new(width * grow, alpha(color, k)));
    }
}

/// A round key ringed with light while it is the active one.
#[allow(clippy::too_many_arguments)]
fn key(ui: &mut Ui, art: &Ui, tilt: Tilt, id: &str, c: Pos2, r: f32, icon: &str, lit: bool, accent: Color32, tip: &str) -> bool {
    let resp = ui.interact(tilt.hit(Rect::from_center_size(c, vec2(r, r) * 2.0)), ui.scope_id().with(id), Sense::click());
    let h = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    let on = ui.ctx().animate_bool(resp.id.with("on"), lit);
    let r = r * if resp.is_pointer_button_down_on() { 0.94 } else { 1.0 + h * 0.04 };
    let ring = theme::mix(Color32::from_gray(120), light(accent), on.max(h * 0.6));
    let p = art.painter();
    for (grow, k) in [(11.0, 0.07), (6.0, 0.12), (2.5, 0.22)] { p.circle_stroke(c, r, Stroke::new(grow, alpha(accent, k * on))); }
    p.circle_filled(c, r, Color32::from_rgba_unmultiplied(20, 17, 32, 225));
    p.circle_filled(c, r, alpha(accent, 0.10 * on + 0.08 * h));
    p.circle_stroke(c, r, Stroke::new(1.6 + on, ring));
    p.text(c, Align2::CENTER_CENTER, icon, theme::icon(icon, r * 0.78, true), theme::mix(Color32::from_gray(190), Color32::WHITE, on.max(h)));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

/// A bare icon for the small tools.
#[allow(clippy::too_many_arguments)]
fn tool(ui: &mut Ui, art: &Ui, tilt: Tilt, id: &str, c: Pos2, icon: &str, lit: bool, tip: &str) -> egui::Response {
    let resp = ui.interact(tilt.hit(Rect::from_center_size(c, vec2(28.0, 30.0))), ui.scope_id().with(id), Sense::click_and_drag());
    let h = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    if h > 0.0 { art.painter().circle_filled(c, 14.0, Color32::from_white_alpha((h * 26.0) as u8)); }
    // Switched on: a filled, glowing button, so it can't be mistaken whatever colors the art gives.
    let on = ui.ctx().animate_bool(resp.id.with("on"), lit);
    if on > 0.0 {
        let fill = crate::ui::kit::tone();
        for (grow, k) in [(5.0, 0.14), (2.5, 0.26)] { art.painter().circle_filled(c, 12.0 + grow, alpha(fill, k * on)); }
        art.painter().circle(c, 12.0, alpha(fill, on), Stroke::new(1.2, alpha(crate::ui::kit::tone_lit(), on)));
    }
    let ink = if lit { Color32::WHITE } else { Color32::from_white_alpha(160 + (h * 90.0) as u8) };
    art.painter().text(c, Align2::CENTER_CENTER, icon, theme::icon(icon, 18.0 - 3.0 * on, lit), ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// Thin glowing progress line; click or drag to seek.
fn seek(app: &mut App, ui: &mut Ui, art: &Ui, tilt: Tilt, id: &str, a: Pos2, width: f32) {
    let Some(t) = app.pb.track.clone() else { return };
    let dur = t.duration_ms.max(1);
    let hit = Rect::from_min_size(pos2(a.x, a.y - 9.0), vec2(width, 18.0));
    let resp = ui.interact(tilt.hit(hit), ui.scope_id().with(id), Sense::click_and_drag());
    let drag = (resp.dragged() || resp.clicked() || resp.drag_stopped()).then(|| resp.interact_pointer_pos()).flatten()
        .map(|p| ((tilt.back(p).x - a.x) / width).clamp(0.0, 1.0));
    if let Some(v) = drag { if resp.clicked() || resp.drag_stopped() { app.seek((v * dur as f32) as u32); } }
    let v = drag.unwrap_or(app.progress() as f32 / dur as f32).clamp(0.0, 1.0);
    let at = |v: f32| pos2(a.x + width * v, a.y);
    let color = light(app.colors[0]);
    art.painter().line_segment([a, at(1.0)], Stroke::new(3.0, Color32::from_white_alpha(40)));
    if let (Some(from), to) = app.ab {
        let to = to.unwrap_or(from + 1000);
        art.painter().line_segment([at((from as f32 / dur as f32).min(1.0)), at((to as f32 / dur as f32).min(1.0))], Stroke::new(8.0, alpha(app.colors[2], 0.45)));
    }
    glow_line(art, a, at(v), 3.0, color);
    for &b in app.store.bookmarks.get(&t.id).into_iter().flatten() {
        art.painter().circle_filled(at((b as f32 / dur as f32).min(1.0)) - vec2(0.0, 7.0), 2.5, app.colors[2]);
    }
    if resp.hovered() || resp.dragged() {
        art.painter().circle_filled(at(v), 6.0, Color32::WHITE);
        art.painter().text(at(v) - vec2(0.0, 9.0), Align2::CENTER_BOTTOM, theme::mmss((v * dur as f32) as u32), fb(11.0), TEXT);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
}

pub fn draw(app: &mut App, ui: &mut Ui, full: Rect, audio: &Analysis) {
    let level = app.deck_flat;
    let (cx, top) = (full.center().x, full.max.y - HEIGHT + 6.0);
    let tall = (HEIGHT - LIFT - 20.0) / SQUASH;
    let tilt = Tilt::new(cx, top, tall, level);
    let w = (full.width() - 20.0).min(1700.0) / tilt.wide;
    let slab = Rect::from_min_size(pos2(cx - w / 2.0, top), vec2(w, tall));
    let accent = app.colors[0];
    ui.interact(tilt.hit(slab), ui.scope_id().with("deckbg"), Sense::click());

    let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("deck-art"));
    let mut art = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(full));
    art.set_clip_rect(Rect::from_min_max(pos2(-4000.0, -4000.0), pos2(8000.0, 8000.0)));
    art.set_opacity(ui.opacity());

    // The slab, with its thickness showing along the near edge.
    theme::halo(&art, slab, 26.0, accent, 0.45);
    theme::gradient(&art, slab.translate(vec2(0.0, 11.0 * (1.0 - level))), 26.0, theme::mix(accent, Color32::BLACK, 0.62), theme::mix(accent, Color32::BLACK, 0.25));
    let face = theme::gradient(&art, slab, 26.0, Color32::from_rgba_unmultiplied(24, 15, 50, 244), Color32::from_rgba_unmultiplied(8, 5, 20, 252));
    // A soft beam falling across the glass.
    let spot = pos2(cx, top + 3.0);
    for (spread, k) in [(190.0, 0.07), (100.0, 0.10), (36.0, 0.18)] {
        let c = alpha(light(accent), k * (0.8 + audio.bass * 0.4) * (1.0 - level));
        poly(&art, &[spot, pos2(cx + spread, top + 90.0), pos2(cx - spread, top + 90.0)], &[c, Color32::TRANSPARENT, Color32::TRANSPARENT]);
    }
    art.painter().add(Shape::closed_line(face, Stroke::new(1.6, theme::mix(crate::ui::kit::tone_edge(), accent, 0.45))));

    let (left, right) = (slab.left() + 34.0, slab.right() - 34.0);
    let inner = right - left;

    // Header: where you are, and the small tools.
    let narrow = inner < 640.0;
    // The volume slider gives way to a small button only when there is truly no room.
    let length = (inner - 382.0 - if narrow { 0.0 } else { 170.0 }).min(150.0);
    let slider = length >= 56.0;
    let words = if slider { (inner - 392.0 - length).min(inner * 0.4) } else { inner * 0.4 };
    if !narrow {
        let title = if app.scene == Scene::Home { "JUKEBOX".to_string() } else { app.scene.label().to_uppercase() };
        theme::clip_text(&art, pos2(left, top + 30.0), Align2::LEFT_CENTER, &title, fb(25.0), light(accent), words);
        // Where the sound is, or why there is none; a click shows the choices.
        let (mode, alert) = app.sound_status();
        let ink = if alert { Color32::from_rgb(255, 200, 130) } else { DIM };
        let line = theme::clip_text(&art, pos2(left, top + 55.0), Align2::LEFT_CENTER, &mode, f(14.0), ink, words);
        let resp = ui.interact(tilt.hit(line.expand(3.0)), ui.scope_id().with("deck-sound"), Sense::click());
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Choose where to play").clicked() {
            app.open_drawer(if app.is_demo() { Drawer::Account } else { Drawer::Devices });
        }
    }
    let step = if narrow && !slider { inner / 11.0 } else { 32.0 };
    // With the slider showing, the small volume button gives up its place.
    let at = |i: usize| pos2(right - step * (10.5 - i as f32 - if slider && i < 4 { 1.0 } else { 0.0 }), top + 40.0);
    let tip = format!("Shuffle (style: {}, S to change)", app.store.shuffle.label());
    if tool(ui, &art, tilt, "shuf", at(0), ic::SHUFFLE, app.wall || (app.juke.solo().is_some() && app.pb.shuffle), &tip).clicked() {
        app.toggle_wall();
    }
    let rep = if app.pb.repeat == Repeat::Track { ic::REPEAT_ONCE } else { ic::REPEAT };
    if tool(ui, &art, tilt, "rep", at(1), rep, app.pb.repeat != Repeat::Off, "Repeat (R)").clicked() { app.cycle_repeat(); }
    let liked = app.pb.track.as_ref().is_some_and(|t| app.liked.get(&t.uri).copied().unwrap_or(false));
    if tool(ui, &art, tilt, "like", at(2), ic::HEART, liked, "Like (L)").clicked() { app.toggle_like(); }
    if tool(ui, &art, tilt, "lyrics", at(3), ic::MICROPHONE_STAGE, false, "Lyrics").clicked() { app.go(Scene::Home); app.lyrics_big = !app.lyrics_big; }
    let speaker = if app.pb.volume == 0 { ic::SPEAKER_X } else { ic::SPEAKER_HIGH };
    if !slider {
    let vol = tool(ui, &art, tilt, "vol", at(4), speaker, false, &format!("Volume {}% (click, drag or scroll)", app.pb.volume));
    egui::Popup::menu(&vol).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let mut v = app.pb.volume;
        if ui.add(egui::Slider::new(&mut v, 0..=100).suffix("%")).changed() { app.set_volume(v); }
    });
    if vol.dragged() { app.nudge_volume(-vol.drag_delta().y * 0.7); }
    scroll_volume(app, &vol);
    if vol.hovered() || vol.dragged() {
        art.painter().rect_filled(Rect::from_min_size(at(4) + vec2(-12.0, 15.0), vec2(24.0 * app.pb.volume as f32 / 100.0, 3.0)), 2, app.colors[2]);
    }
    }
    let panels = [(ic::QUEUE, Drawer::Queue, "Next Up (Q)"), (ic::DEVICES, Drawer::Devices, "Speakers and devices"), (ic::SLIDERS_HORIZONTAL, Drawer::Song, "This song: loop, bookmarks, skips"), (ic::MOON, Drawer::Sleep, "Sleep timer")];
    for (i, (icon, drawer, tip)) in panels.into_iter().enumerate() {
        let lit = app.drawer == Some(drawer);
        if tool(ui, &art, tilt, tip, at(i + 5), icon, lit, tip).clicked() { app.open_drawer(drawer); }
    }

    let (icon, tip) = if app.store.flat_deck { (ic::PERSPECTIVE, "Tilt everything in (T)") } else { (ic::RECTANGLE, "Lay everything flat (T)") };
    if tool(ui, &art, tilt, "level", at(9), icon, false, tip).clicked() { app.toggle_deck(); }
    let more = tool(ui, &art, tilt, "more", at(10), ic::DOTS_THREE, false, "Add to playlist and more");
    if let Some(t) = app.pb.track.clone() { song_menu(app, &more, &t); }

    // A real volume slider when the header has room for it.
    if slider {
        let line = Rect::from_min_size(pos2(right - step * 10.0 - 28.0 - length, top + 30.0), vec2(length, 20.0));
        let resp = ui.interact(tilt.hit(line), ui.scope_id().with("deck-volume"), Sense::click_and_drag());
        if let Some(p) = resp.interact_pointer_pos() {
            let v = (((tilt.back(p).x - line.min.x) / line.width()).clamp(0.0, 1.0) * 100.0).round() as u8;
            if v != app.pb.volume { app.set_volume(v); }
        }
        scroll_volume(app, &resp);
        let y = line.center().y;
        let knob = pos2(line.min.x + line.width() * app.pb.volume as f32 / 100.0, y);
        art.painter().line_segment([line.left_center(), line.right_center()], Stroke::new(4.0, Color32::from_rgb(44, 32, 80)));
        glow_line(&art, line.left_center(), knob, 4.0, accent);
        art.painter().circle_filled(knob, 7.0, Color32::from_rgb(238, 226, 255));
        art.painter().text(pos2(line.min.x - 22.0, y), Align2::CENTER_CENTER, speaker, theme::icon(speaker, 19.0, false), TEXT);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("Volume {}%", app.pb.volume));
    }

    seek(app, ui, &art, tilt, "deck-seek", pos2(left, top + 80.0), inner);

    let cy = top + 147.0;
    let playing = app.pb.playing;
    // With nothing beside them, the keys sit in the middle.
    let keys = if inner < 395.0 { left + (inner - 178.0) / 2.0 } else { left };
    let (icon, tip) = if playing { (ic::PAUSE, "Pause (Space)") } else { (ic::PLAY, "Play (Space)") };
    if key(ui, &art, tilt, "deck-play", pos2(keys + 38.0, cy), 37.0, icon, true, accent, tip) { app.toggle_play(); }
    if key(ui, &art, tilt, "deck-prev", pos2(keys + 106.0, cy), 21.0, ic::SKIP_BACK, false, accent, "Previous (Shift+←)") { app.juke.touched = None; app.send(Cmd::Prev); }
    if key(ui, &art, tilt, "deck-next", pos2(keys + 157.0, cy), 21.0, ic::SKIP_FORWARD, false, accent, "Next (Shift+→)") { app.juke.touched = None; app.send(Cmd::Next); }

    let rule = |art: &Ui, x: f32| { art.painter().line_segment([pos2(x, cy - 36.0), pos2(x, cy + 36.0)], Stroke::new(1.2, Color32::from_white_alpha(55))); };
    let show_now = inner >= 780.0;
    let room_end = if show_now { right - 348.0 } else { right };
    let from = left + 195.0;

    // Waveform select
    if room_end - from >= 200.0 {
        rule(&art, from);
        let width = (room_end - from - 40.0).min(340.0);
        let seg = Rect::from_min_size(pos2(from + 20.0, cy - 8.0), vec2(width, 42.0));
        art.painter().text(pos2(seg.min.x, cy - 28.0), Align2::LEFT_CENTER, "Waveform Select:", f(14.0), DIM);
        art.painter().rect_stroke(seg, 21, Stroke::new(1.3, Color32::from_white_alpha(65)), egui::StrokeKind::Inside);
        let each = width / WAVES.len() as f32;
        for (i, name) in WAVES.iter().enumerate() {
            let r = Rect::from_min_size(pos2(seg.min.x + each * i as f32, seg.min.y), vec2(each, 42.0));
            let resp = ui.interact(tilt.hit(r), ui.scope_id().with(("wave", i)), Sense::click());
            let on = app.store.visual % WAVES.len() == i;
            if on {
                for (grow, k) in [(5.0, 0.10), (2.5, 0.20)] { art.painter().rect_stroke(r.shrink(2.0), 19, Stroke::new(grow, alpha(accent, k)), egui::StrokeKind::Middle); }
                art.painter().rect_filled(r.shrink(2.0), 19, alpha(accent, 0.30));
                art.painter().rect_stroke(r.shrink(2.0), 19, Stroke::new(1.5, light(accent)), egui::StrokeKind::Inside);
            }
            art.painter().text(r.center(), Align2::CENTER_CENTER, *name, fb(16.0), if on || resp.hovered() { TEXT } else { DIM });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                app.store.visual = i;
                app.store.dirty = true;
            }
        }
    }

    // The live spectrum fills whatever is left in the middle.
    let gap = Rect::from_min_max(pos2(from + 384.0, cy - 34.0), pos2(room_end - 26.0, cy + 40.0));
    if show_now && gap.width() > 120.0 { crate::ui::kit::bars(&art, gap, audio, accent); }

    // Now playing
    if show_now {
        let x = right - 250.0;
        rule(&art, x - 98.0);
        if let Some(t) = app.pb.track.clone() {
            let cover = Rect::from_min_size(pos2(x - 82.0, cy - 36.0), vec2(68.0, 72.0));
            crate::ui::kit::art(app, &mut art, cover, t.art_url.as_deref(), 8.0, &t.album);
            art.painter().rect_stroke(cover, 8, Stroke::new(1.2, crate::ui::kit::tone_edge()), egui::StrokeKind::Outside);
        }
        art.painter().text(pos2(x, cy - 34.0), Align2::LEFT_CENTER, "Now Playing:", f(14.0), DIM);
        if let Some(t) = app.pb.track.clone() {
            let name = theme::clip_text(&art, pos2(x, cy - 11.0), Align2::LEFT_CENTER, &t.name.to_uppercase(), fb(18.0), TEXT, 250.0);
            let by = theme::clip_text(&art, pos2(x, cy + 10.0), Align2::LEFT_CENTER, &t.artist_line(), f(13.0), DIM, 250.0);
            let open = ui.interact(tilt.hit(name.union(by)), ui.scope_id().with("deck-open"), Sense::click());
            if open.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { app.go(Scene::Home); }
            seek(app, ui, &art, tilt, "deck-mini", pos2(x, cy + 28.0), 250.0);
            art.painter().text(pos2(x, cy + 45.0), Align2::LEFT_CENTER, format!("{} / {}", theme::mmss(app.progress()), theme::mmss(t.duration_ms)), f(13.0), DIM);
        } else {
            art.painter().text(pos2(x, cy - 8.0), Align2::LEFT_CENTER, "NOTHING YET", fb(17.0), TEXT);
        }
    }

    lay_back(ui, layer, tilt);
}

/// The chosen waveform, filling `body` above the deck.
pub fn waves(app: &App, ui: &Ui, body: Rect, audio: &Analysis, wave: usize) {
    let t = ui.ctx().input(|i| i.time) as f32;
    let accent = app.colors[0];
    let cx = body.center().x;
    let heart = body.center();
    let size = (body.height() * 0.45).min(body.width() * 0.25).min(260.0);
    let p = ui.painter();
    match wave {
        // Flow: silk ribbons of the waveform streaming across the screen.
        0 => for i in 0..9 {
            let k = i as f32 / 9.0;
            let col = theme::mix(accent, app.colors[1 + i % 2], k);
            let points: Vec<Pos2> = (0..=140).map(|n| {
                let u = n as f32 / 140.0;
                let x = body.left() + body.width() * u;
                let calm = (u * std::f32::consts::PI).sin();
                let w = audio.wave[(n * 3 + i * 9) % audio.wave.len()];
                let y = heart.y + ((u * (7.0 + i as f32) + t * (0.9 + k) + k * 9.0).sin() * (14.0 + audio.bass * 40.0) * (0.4 + k) + w * 70.0) * calm + (k - 0.5) * 70.0;
                pos2(x, y)
            }).collect();
            p.add(Shape::line(points.clone(), Stroke::new(7.0, alpha(col, 0.06))));
            p.add(Shape::line(points, Stroke::new(1.4, alpha(col, 0.75))));
        },
        // Pulse: rings spreading out in time with the low end.
        1 => for i in 0..9 {
            let k = (t * 0.35 + i as f32 / 9.0).fract();
            let r = size * 0.15 + k * body.width().max(body.height()) * 0.5;
            let col = theme::mix(accent, app.colors[2], k);
            let strength = (1.0 - k) * (0.35 + audio.bass * 0.65 + audio.beat * 0.4);
            let points: Vec<Pos2> = (0..=96).map(|n| {
                let a = n as f32 / 96.0 * TAU;
                let band = audio.spectrum[(n % 48).min(BANDS - 1)];
                let rr = r + band * 34.0 * (1.0 - k);
                heart + vec2(a.cos() * rr, a.sin() * rr * 0.62)
            }).collect();
            p.add(Shape::line(points.clone(), Stroke::new(9.0, alpha(col, strength * 0.12))));
            p.add(Shape::line(points, Stroke::new(1.6, alpha(col, strength.min(1.0)))));
        },
        // React: the spectrum mirrored out from the middle.
        _ => {
            let n = 44;
            let reach = body.width() * 0.46;
            for side in [-1.0f32, 1.0] {
                for i in 0..n {
                    let u = i as f32 / n as f32;
                    let v = audio.spectrum[i * BANDS / n];
                    let x = cx + side * (4.0 + u * reach);
                    let h = 4.0 + v * body.height() * 0.3;
                    let col = theme::mix(accent, app.colors[2], u);
                    glow_line(ui, pos2(x, heart.y - h), pos2(x, heart.y + h), 3.0, alpha(col, 0.35 + v * 0.65));
                }
            }
        }
    }

}

fn song_menu(app: &mut App, button: &egui::Response, t: &Track) {
    egui::Popup::menu(button).show(|ui| {
        ui.set_max_height(320.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            if ui.button("Go to album").clicked() { app.open_album(t); ui.close(); }
            if ui.button("Go to artist").clicked() { app.open_artist(t); ui.close(); }
            if ui.button("Add to queue again").clicked() { app.send(Cmd::Queue(t.uri.clone())); app.toast("Queued"); ui.close(); }
            if ui.button("Bookmark this moment (B)").clicked() { app.add_bookmark(); ui.close(); }
            if ui.button("A–B loop (A)").clicked() { app.cycle_ab(); ui.close(); }
            if ui.button("Never play this song").clicked() { app.block_track(t); ui.close(); }
            ui.separator();
            ui.label("Add to playlist");
            let lists: Vec<Collection> = app.library.iter().filter(|c| c.access >= Access::Songs).cloned().collect();
            for c in lists {
                if ui.button(&c.name).clicked() { app.add_to_playlist(&c, t); ui.close(); }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_pointer_finds_its_way_back_at_any_lean() {
        for level in [0.0, 0.4, 1.0] {
            let t = Tilt::new(500.0, 100.0, 217.0, level);
            for q in [pos2(20.0, 110.0), pos2(900.0, 300.0), pos2(500.0, 200.0)] {
                assert!((t.back(t.p(q)) - q).length() < 0.05, "{level} {q:?}");
            }
        }
    }
}

/// One notch of the wheel is about five percent.
fn scroll_volume(app: &mut App, over: &egui::Response) {
    if !over.hovered() || app.drawer.is_some() { return; }
    let y = over.ctx.input(|i| i.smooth_scroll_delta().y);
    if y != 0.0 { app.nudge_volume(y * 0.06); }
}

//! Big screen mode: the cover, the lyrics and the light, filling the screen with nothing else.
use super::{deck, kit, lyrics, record};
use crate::app::App;
use crate::audio::Analysis;
use crate::gfx;
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, alpha, f, fb, TEXT};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, UiBuilder, lerp, pos2, vec2};

pub fn draw(app: &mut App, ui: &mut Ui, full: Rect, audio: &Analysis, bare: bool) {
    let ctx = ui.ctx().clone();
    let (w, h) = (full.width(), full.height());
    let controls = ctx.animate_bool_with_time(egui::Id::unique("big-controls"), !bare && app.last_move.elapsed().as_secs_f32() < 2.5, 0.25);
    if !bare && controls == 0.0 { ctx.set_cursor_icon(egui::CursorIcon::None); }

    let Some(t) = app.pb.track.clone() else {
        ui.painter().text(full.center(), Align2::CENTER_CENTER, "Nothing playing", fb(h * 0.05), kit::MUTED);
        return buttons(app, ui, full, controls);
    };

    // With lyrics the cover moves aside for them; without, it has the middle to itself.
    let sung = matches!(&app.lyrics, Some((_, Some(l))) if !l.lines.is_empty());
    let k = ctx.animate_bool_with_time(egui::Id::unique("big-lyrics"), sung, 0.7);
    let k = k * k * (3.0 - 2.0 * k);
    let wide = w > h * 1.25;
    let (z, at) = if wide {
        let z = (h * 0.56).min(w * 0.32);
        // The record and its arm stick out on the right, so the middle is a little to the left.
        (z, pos2(full.min.x + lerp(w * 0.5 - z * 0.13..=w * 0.265, k), full.min.y + h * 0.42))
    } else {
        let z = lerp((h * 0.5).min(w * 0.58)..=(h * 0.34).min(w * 0.5), k);
        (z, pos2(full.center().x - z * 0.13, full.min.y + lerp(h * 0.40..=h * 0.25, k)))
    };
    // The waves keep quiet behind words.
    let mut back = ui.new_child(UiBuilder::new().max_rect(full));
    back.set_opacity(lerp(0.5..=0.22, k));
    deck::waves(app, &back, full, audio, app.store.visual % deck::WAVES.len());
    cover(app, ui, &t, at, z);

    let room = if wide { lerp(w * 0.8..=w * 0.46, k) } else { w * 0.9 };
    let y = at.y + z * 0.5;
    theme::shadow_text(ui, pos2(at.x, y + z * 0.12), Align2::CENTER_CENTER, &t.name, fb(z * 0.092), TEXT, room);
    theme::shadow_text(ui, pos2(at.x, y + z * 0.215), Align2::CENTER_CENTER, &t.artist_line(), f(z * 0.05), Color32::from_white_alpha(230), room);

    if k > 0.02 {
        let area = if wide { Rect::from_min_max(pos2(full.min.x + w * 0.57, full.min.y + h * 0.14), pos2(full.max.x - w * 0.045, full.max.y - h * 0.17)) }
            else { Rect::from_min_max(pos2(full.min.x + w * 0.08, y + z * 0.32), pos2(full.max.x - w * 0.08, full.max.y - h * 0.15)) };
        let mut side = ui.new_child(UiBuilder::new().max_rect(area));
        side.set_opacity(k);
        if sung { lyrics::draw(app, &mut side, area, (h * 0.046).min(w * 0.05).max(12.0)); }
    }

    // How far along the song is, with the controls; the picture is left alone otherwise.
    let line = Rect::from_center_size(pos2(full.center().x, full.max.y - h * 0.045), vec2(w * 0.91, (h * 0.005).max(3.0)));
    if controls > 0.0 {
        let done = (app.progress() as f32 / t.duration_ms.max(1) as f32).clamp(0.0, 1.0);
        let end = pos2(line.min.x + line.width() * done, line.center().y);
        ui.painter().rect_filled(line, 3, Color32::WHITE.gamma_multiply(0.16 * controls));
        ui.painter().rect_filled(Rect::from_min_max(line.min, pos2(end.x, line.max.y)), 3, alpha(kit::tone_lit(), controls));
        let hit = ui.interact(line.expand2(vec2(0.0, 12.0)), ui.scope_id().with("big-seek"), Sense::click());
        ui.painter().circle_filled(end, line.height() * 1.5 * controls, Color32::WHITE);
        let ink = Color32::from_white_alpha((150.0 * controls) as u8);
        let size = (h * 0.018).max(11.0);
        ui.painter().text(line.left_top() - vec2(0.0, size * 0.6), Align2::LEFT_BOTTOM, theme::mmss(app.progress()), f(size), ink);
        ui.painter().text(line.right_top() - vec2(0.0, size * 0.6), Align2::RIGHT_BOTTOM, theme::mmss(t.duration_ms), f(size), ink);
        if let Some(p) = hit.on_hover_cursor(egui::CursorIcon::PointingHand).interact_pointer_pos().filter(|_| ctx.input(|i| i.pointer.primary_clicked())) {
            app.seek(((p.x - line.min.x) / line.width() * t.duration_ms as f32).max(0.0) as u32);
        }
    }

    // The next song, as this one ends.
    let left = t.duration_ms.saturating_sub(app.progress());
    let soon = ctx.animate_bool_with_time(egui::Id::unique("big-next"), left < 20_000 && app.pb.playing && !app.queue.is_empty() && controls < 0.5, 0.6);
    if soon > 0.0 && let Some(n) = app.queue.first().cloned() {
        let size = h * 0.026;
        let art = Rect::from_min_size(pos2(line.min.x, line.min.y - size * 3.6), vec2(size, size) * 2.6);
        let mut next = ui.new_child(UiBuilder::new().max_rect(full));
        next.set_opacity(soon);
        kit::art(app, &mut next, art, n.art_url.as_deref(), 6.0, &n.album);
        let x = art.max.x + size * 0.7;
        theme::shadow_text(&next, pos2(x, art.min.y + size * 0.7), Align2::LEFT_CENTER, "Next", f(size * 0.72), Color32::from_white_alpha(170), w * 0.3);
        theme::shadow_text(&next, pos2(x, art.min.y + size * 1.85), Align2::LEFT_CENTER, &format!("{} · {}", n.name, n.artist_line()), fb(size * 0.9), TEXT, w * 0.34);
    }
    buttons(app, ui, full, controls);
}

/// The playing cover with its record. A new one fades up in place of the old.
fn cover(app: &mut App, ui: &mut Ui, t: &Track, at: Pos2, z: f32) {
    let new = app.changed_at.map_or(1.0, |c| (c.elapsed().as_secs_f32() / 0.55).min(1.0));
    let new = 1.0 - (1.0 - new).powi(3);
    let disc = record::disc(app, ui);
    record::vinyl(app, ui, at, z, 1.0, disc, app.pb.playing);
    let tilt = 1.0 - app.deck_flat;
    let s = 0.94 + 0.06 * new;
    let (hw, hl, hr) = (z * 0.5 * s, z * 0.5 * s * (1.0 + 0.025 * tilt), z * 0.5 * s * (1.0 - 0.05 * tilt));
    let q = [at + vec2(-hw, -hl), at + vec2(hw, -hr), at + vec2(hw, hr), at + vec2(-hw, hl)];
    let gap = vec2(0.0, z * 0.02);
    let low = [q[3] + gap, q[2] + gap, q[2] + gap + vec2(0.0, hr * 0.6), q[3] + gap + vec2(0.0, hl * 0.6)];
    let base = theme::mix(app.colors[0], Color32::BLACK, 0.6);
    let outline = gfx::quad(ui, egui::TextureId::default(), q, base, theme::mix(base, Color32::BLACK, 0.5), false);
    if let Some(tex) = app.cover(ui.ctx(), t.art_url.as_deref()) {
        gfx::quad(ui, tex, low, Color32::from_rgba_premultiplied(64, 64, 64, 70).gamma_multiply(new), Color32::TRANSPARENT, true);
        let tint = Color32::WHITE.gamma_multiply(new);
        gfx::quad(ui, tex, q, tint, tint, false);
    }
    for (grow, glow) in [(z * 0.034, 0.06), (z * 0.016, 0.16), (z * 0.004, 0.95)] {
        ui.painter().add(Shape::closed_line(outline.clone(), Stroke::new(grow.max(1.2), alpha(kit::tone_lit(), glow))));
    }
    record::arm(app, ui, at, z, disc);
}

/// Shown while the mouse is moving.
fn buttons(app: &mut App, ui: &mut Ui, full: Rect, show: f32) {
    if show <= 0.0 { return; }
    let mut ui = ui.new_child(UiBuilder::new().max_rect(full));
    ui.set_opacity(show);
    let r = (full.height() * 0.028).clamp(16.0, 40.0);
    if theme::round_button(&mut ui, "big-out", pos2(full.max.x - r * 2.0, full.min.y + r * 2.0), r, ic::X, true, None, "Leave the big screen (Esc)").clicked() { app.big = false; }
    let y = full.max.y - full.height() * 0.045 - r * 2.0;
    let x = full.center().x;
    if theme::round_button(&mut ui, "big-prev", pos2(x - r * 2.8, y), r * 0.85, ic::SKIP_BACK, true, None, "Previous").clicked() { app.send(Cmd::Prev); }
    let (icon, tip) = if app.pb.playing { (ic::PAUSE, "Pause (Space)") } else { (ic::PLAY, "Play (Space)") };
    if theme::round_button(&mut ui, "big-play", pos2(x, y), r * 1.2, icon, true, None, tip).clicked() { app.toggle_play(); }
    if theme::round_button(&mut ui, "big-next", pos2(x + r * 2.8, y), r * 0.85, ic::SKIP_FORWARD, true, None, "Next").clicked() { app.send(Cmd::Next); }
}

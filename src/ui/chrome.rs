//! Top island, mini player, toasts.
use crate::app::App;
use crate::audio::{Analysis, BANDS};
use crate::gfx;
use crate::icons as ic;
use crate::model::Cmd;
use crate::theme::{self, TEXT, DIM, alpha, fb, f, icon_btn};
use eframe::egui::{self, Align2, Color32, Rect, Sense, Ui, pos2, vec2};

pub fn mini(app: &mut App, ui: &mut Ui, full: Rect, audio: &Analysis) {
    let drag = ui.interact(full, ui.scope_id().with("minidrag"), Sense::drag());
    if drag.drag_started() { ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag); }
    let n = 48;
    for i in 0..n {
        let v = audio.spectrum[i * BANDS / n];
        let x = full.min.x + i as f32 * full.width() / n as f32;
        let r = Rect::from_min_max(pos2(x + 1.0, full.max.y - v * 24.0), pos2(x + full.width() / n as f32 - 1.0, full.max.y));
        ui.painter().rect_filled(r, 2, alpha(app.colors[i * 3 / n], 0.5));
    }
    let side = (full.height() - 24.0).min(110.0);
    let art = Rect::from_min_size(full.min + vec2(12.0, 12.0), vec2(side, side));
    let Some(t) = app.pb.track.clone() else { return };
    let tex = app.cover(ui.ctx(), t.art_url.as_deref());
    theme::cover_card(ui, art, tex, 14.0, app.colors[0], false);
    let x = art.max.x + 14.0;
    let w = full.max.x - x - 16.0;
    theme::clip_text(ui, pos2(x, art.min.y + 2.0), Align2::LEFT_TOP, &t.name, fb(18.0), TEXT, w - 34.0);
    theme::clip_text(ui, pos2(x, art.min.y + 28.0), Align2::LEFT_TOP, &t.artist_line(), f(13.0), DIM, w - 34.0);
    if icon_btn(ui, "unmini", pos2(full.max.x - 22.0, art.min.y + 12.0), 15.0, ic::ARROWS_OUT, None, "Full player (M)").clicked() { let c = ui.ctx().clone(); app.toggle_mini(&c); }
    let cy = art.min.y + 70.0;
    if theme::round_button(ui, "mprev", pos2(x + 16.0, cy), 16.0, ic::SKIP_BACK, true, None, "Previous").clicked() { app.send(Cmd::Prev); }
    if theme::round_button(ui, "mplay", pos2(x + 62.0, cy), 22.0, if app.pb.playing { ic::PAUSE } else { ic::PLAY }, true, None, "Play / pause").clicked() { app.toggle_play(); }
    if theme::round_button(ui, "mnext", pos2(x + 108.0, cy), 16.0, ic::SKIP_FORWARD, true, None, "Next").clicked() { app.send(Cmd::Next); }
    let liked = app.liked.get(&t.uri).copied().unwrap_or(false);
    if icon_btn(ui, "mlike", pos2(x + 154.0, cy), 17.0, ic::HEART, liked.then_some(app.colors[1]), "Like").clicked() { app.toggle_like(); }
    let bar = Rect::from_min_size(pos2(x, art.max.y - 14.0), vec2(w, 14.0));
    let dur = t.duration_ms.max(1);
    let (resp, val) = theme::slider(ui, "mseek", bar, app.progress() as f32 / dur as f32, app.colors[0]);
    if let Some(v) = val { if resp.clicked() || resp.drag_stopped() { app.seek((v * dur as f32) as u32); } }
    let _ = gfx::VISUALS;
}

pub fn toasts(app: &mut App, ui: &mut Ui, full: Rect) {
    app.toasts.retain(|t| t.1.elapsed().as_secs_f32() < 4.0);
    let mut y = full.min.y + if app.mini { 6.0 } else { 70.0 };
    for (msg, at) in &app.toasts {
        let a = (4.0 - at.elapsed().as_secs_f32()).min(1.0).min(at.elapsed().as_secs_f32() * 6.0);
        let g = ui.painter().layout(msg.clone(), fb(13.0), alpha(TEXT, a), (full.width() - 60.0).min(620.0));
        let r = Rect::from_center_size(pos2(full.center().x, y + g.size().y / 2.0 + 9.0), g.size() + vec2(32.0, 18.0));
        ui.painter().rect_filled(r, 17, Color32::from_rgba_unmultiplied(20, 16, 34, (a * 240.0) as u8));
        ui.painter().galley(r.min + vec2(16.0, 9.0), g, TEXT);
        y = r.max.y + 8.0;
    }
}

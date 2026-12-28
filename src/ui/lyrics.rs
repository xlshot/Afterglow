//! Synced lyrics inside a card. Click a line to jump there.
use crate::app::App;
use crate::theme::{alpha, f, fb, TEXT};
use crate::ui::kit::MUTED;
use eframe::egui::{self, Align2, Rect, Sense, Ui, pos2, vec2};

pub fn draw(app: &mut App, ui: &mut Ui, area: Rect, size: f32) {
    if area.height() < 24.0 { return; }
    let message = |ui: &Ui, s: &str| { ui.painter().text(area.center(), Align2::CENTER_CENTER, s, f(15.0), MUTED); };
    let Some(t) = app.pb.track.clone() else { return message(ui, "Nothing playing") };
    let lyrics = match &app.lyrics {
        None => return message(ui, "Looking for lyrics…"),
        Some((_, None)) => return message(ui, "No lyrics found for this one"),
        Some((_, Some(l))) => l.clone(),
    };
    if lyrics.lines.is_empty() { return message(ui, "Instrumental"); }
    let offset = app.store.lyric_offsets.get(&t.id).copied().unwrap_or(0);
    let now = (app.progress() as i64 + offset as i64).max(0) as u32;
    let current = if lyrics.synced { lyrics.lines.iter().rposition(|l| l.0 <= now) } else { None };

    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let mut rows = Vec::with_capacity(lyrics.lines.len());
    let mut y = 0.0;
    for (_, text) in &lyrics.lines {
        let shown = if text.trim().is_empty() { "♪" } else { text.as_str() };
        let g = painter.layout(shown.to_owned(), fb(size), egui::Color32::PLACEHOLDER, area.width());
        let h = g.size().y;
        rows.push((y, h, g));
        y += h + size * 0.6;
    }
    let hovered = ui.rect_contains_pointer(area) && app.drawer.is_none() && !app.palette.open;
    let wheel = if hovered { ui.ctx().input(|i| i.smooth_scroll_delta().y) } else { 0.0 };
    // Timed lyrics follow the song; the rest are scrolled by hand.
    let scroll = if lyrics.synced {
        let target = current.map_or(0.0, |i| (rows[i].0 - area.height() * 0.3).max(0.0));
        ui.ctx().animate_value_with_time(egui::Id::unique(("lyrscroll", &t.id, size as u32)), target, 0.35)
    } else {
        app.lyric_scroll = (app.lyric_scroll - wheel).clamp(0.0, (y - area.height() * 0.6).max(0.0));
        app.lyric_scroll
    };
    for (i, (ry, h, g)) in rows.into_iter().enumerate() {
        let top = area.min.y + ry - scroll;
        if top + h < area.min.y || top > area.max.y { continue; }
        let r = Rect::from_min_size(pos2(area.min.x, top), vec2(area.width(), h));
        let resp = ui.interact(r.intersect(area), ui.scope_id().with(("line", i, size as u32)), Sense::click());
        let color = match current {
            Some(c) if i == c => TEXT,
            Some(c) if i + 1 == c => alpha(TEXT, 0.7),
            Some(c) => alpha(TEXT, (0.45 - (i as f32 - c as f32).abs() * 0.06).max(0.18)),
            None => alpha(TEXT, 0.85),
        };
        let edge = ((area.max.y - top - h) / (size * 1.1) + 0.1).clamp(0.0, 1.0) * ((top + h - area.min.y) / h).clamp(0.0, 1.0);
        let color = if resp.hovered() && lyrics.synced { TEXT } else { color }.gamma_multiply(edge);
        // Big screen lyrics lie straight on the background.
        if app.big { crate::theme::text_shadow(&painter, pos2(area.min.x, top), &g, color.a() as f32 / 255.0); }
        painter.galley_with_override_text_color(pos2(area.min.x, top), g, color);
        if lyrics.synced && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            app.seek((lyrics.lines[i].0 as i64 - offset as i64).max(0) as u32);
        }
    }
}

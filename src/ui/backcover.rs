//! The back of an album's case: spines, track list and barcode. Click a track to play it,
//! or anywhere else to turn the case back around.
use crate::app::App;
use crate::gfx;
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, TEXT, alpha, f, fb};
use crate::ui::kit::tone_lit;
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

/// Which album the list is scrolled for, how far, and the song it last brought into view.
#[derive(Default)]
pub struct Scroll { album: String, song: String, row: f32, menu: Option<Track>, menu_open: bool }

/// Height of the case at `x`: it opens toward the viewer on the right, mirroring the front cover.
/// `tilt` is 1 when the covers stand at an angle and 0 when they lie flat.
fn swing(r: Rect, x: f32, tilt: f32) -> f32 { 1.0 + tilt * (0.07 * ((x - r.min.x) / r.width()).clamp(0.0, 1.0) - 0.045) }

pub fn album_of(t: &Track) -> Collection {
    Collection {
        kind: Kind::Album, id: t.album_id.clone(), uri: format!("spotify:album:{}", t.album_id),
        name: t.album.clone(), subtitle: t.artist_line(), art_url: t.art_url.clone(), access: Access::View,
    }
}

/// First row to show so that `song` is visible, moving as little as possible.
fn reveal(first: f32, song: usize, shown: usize, total: usize) -> f32 {
    let top = (first.round() as usize).min(total.saturating_sub(shown));
    if song < top { song as f32 } else if song >= top + shown { (song + 1 - shown) as f32 } else { top as f32 }
}

/// Draw the back for the record `t` at place `slot`. `r` is where it rests; `turn` runs from 0.5
/// (edge on) to 1 (facing us and usable).
pub fn draw(app: &mut App, ui: &mut Ui, r: Rect, slot: usize, turn: f32, t: &Track) {
    let album = album_of(t);
    let playing = app.pb.track.clone().filter(|p| p.album_id == t.album_id);
    let tracks = app.tracks_of(&album);
    let accent = app.colors[0];
    let tilt = 1.0 - app.deck_flat;
    // Its right edge comes around toward us as it turns.
    let (lean, thin) = (turn * std::f32::consts::PI).sin_cos();
    let thin = (-thin).max(0.004);
    let map = |p: Pos2| {
        let side = (p.x - r.center().x) / (r.width() / 2.0);
        pos2(r.center().x + (p.x - r.center().x) * thin, r.center().y + (p.y - r.center().y) * (swing(r, p.x, tilt) + 0.16 * lean * side))
    };
    let resp = ui.interact(r, ui.scope_id().with(("back-cover", slot)), Sense::click_and_drag());

    // The case itself: the album art, very dark, with its reflection.
    let q = [map(r.left_top()), map(r.right_top()), map(r.right_bottom()), map(r.left_bottom())];
    let radius = (0.028, 0.032);
    let part = Rect::from_min_max(pos2(0.12, 0.16), pos2(0.88, 0.84));
    let none = Rect::from_min_max(Pos2::ZERO, Pos2::ZERO);
    let veil = |a: f32| Color32::from_rgba_unmultiplied(7, 5, 14, (a * 255.0) as u8);
    let tex = app.cover(ui.ctx(), t.art_url.as_deref());
    if let Some(tex) = tex {
        let gap = vec2(0.0, r.height() * 0.02);
        let low = [q[3] + gap, q[2] + gap, q[2] + gap + vec2(0.0, r.height() * 0.4), q[3] + gap + vec2(0.0, r.height() * 0.4)];
        gfx::card(ui, tex, low, Color32::from_rgba_premultiplied(26, 26, 26, 40), Color32::TRANSPARENT, true, part, radius);
        gfx::card(ui, tex, q, Color32::WHITE, Color32::WHITE, false, part, radius);
        gfx::card(ui, egui::TextureId::default(), q, veil(0.74), veil(0.88), false, none, radius);
    }
    let edge = gfx::card(ui, egui::TextureId::default(), q, veil(if tex.is_some() { 0.0 } else { 0.9 }), veil(0.2), false, none, radius);
    for (grow, glow) in [(9.0, 0.05), (4.5, 0.12), (1.4, 0.8)] { ui.painter().add(Shape::closed_line(edge.clone(), Stroke::new(grow, alpha(tone_lit(), glow)))); }

    // Everything printed on it is drawn flat, then swung with the case.
    let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("back-art"));
    let mut art = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(r));
    art.set_clip_rect(r.expand(2000.0));
    art.set_opacity(ui.opacity());
    let u = (r.height() / 236.0).max(0.8);
    let spine = 15.0 * u;
    for (x, line, turn) in [(r.min.x + spine / 2.0, r.min.x + spine, -1.0), (r.max.x - spine / 2.0, r.max.x - spine, 1.0)] {
        art.painter().line_segment([pos2(line, r.min.y + 1.0), pos2(line, r.max.y - 1.0)], Stroke::new(1.0, Color32::from_white_alpha(38)));
        let mut job = egui::text::LayoutJob::simple_singleline(format!("{}   {}", album.subtitle, album.name).to_uppercase(), fb(7.5 * u), Color32::from_white_alpha(170));
        job.wrap = egui::text::TextWrapping { max_width: r.height() - 24.0 * u, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        let g = art.painter().layout_job(job);
        let (w, h) = (g.size().x, g.size().y);
        let at = pos2(x - turn * -h / 2.0, r.center().y - turn * w / 2.0);
        art.painter().add(egui::epaint::TextShape::new(at, g, TEXT).with_angle(turn * std::f32::consts::FRAC_PI_2));
    }
    let inner = Rect::from_min_max(r.min + vec2(spine + 11.0 * u, 9.0 * u), r.max - vec2(spine + 11.0 * u, 8.0 * u));
    theme::clip_text(&art, pos2(inner.min.x, inner.min.y + 9.0 * u), Align2::LEFT_CENTER, &album.name, fb(14.5 * u), TEXT, inner.width());
    let mut about = album.subtitle.clone();
    if !tracks.is_empty() {
        let minutes = tracks.iter().map(|t| t.duration_ms as u64).sum::<u64>() / 60_000;
        about = format!("{} · {} min · {about}", if tracks.len() == 1 { "1 track".into() } else { format!("{} tracks", tracks.len()) }, minutes.max(1));
    }
    theme::clip_text(&art, pos2(inner.min.x, inner.min.y + 26.0 * u), Align2::LEFT_CENTER, &about, f(10.0 * u), Color32::from_white_alpha(165), inner.width());

    // Foot: a hint and the barcode, when the case is big enough for them.
    let foot = if r.height() > 170.0 { 24.0 * u } else { 0.0 };
    if foot > 0.0 {
        let bars = Rect::from_min_max(pos2(inner.max.x - 56.0 * u, inner.max.y - 17.0 * u), inner.max);
        art.painter().rect_filled(bars, 2, Color32::from_white_alpha(225));
        let mut seed = album.id.bytes().fold(7u32, |a, b| a.wrapping_mul(33) ^ b as u32) | 1;
        let mut x = bars.min.x + 3.0 * u;
        while x < bars.max.x - 4.0 * u {
            seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5;
            let w = (0.8 + (seed % 3) as f32 * 0.7) * u;
            art.painter().rect_filled(Rect::from_min_max(pos2(x, bars.min.y + 2.0 * u), pos2(x + w, bars.max.y - 2.0 * u)), 0, Color32::from_rgb(12, 10, 20));
            x += w + (0.9 + (seed >> 8) as f32 % 2.0 * 0.8) * u;
        }
        theme::clip_text(&art, pos2(inner.min.x, bars.center().y), Align2::LEFT_CENTER, "Click to play, + to queue", f(9.5 * u), Color32::from_white_alpha(130), inner.width() - 66.0 * u);
    }

    // The tracks. Rows snap, so none is ever cut in half.
    let list = Rect::from_min_max(pos2(inner.min.x - 5.0 * u, inner.min.y + 38.0 * u), pos2(inner.max.x + 5.0 * u, inner.max.y - foot));
    let shown = ((list.height() / (19.0 * u)) as usize).max(1);
    let high = list.height() / shown as f32;
    let current = playing.as_ref().and_then(|p| tracks.iter().position(|t| t.id == p.id).or_else(|| tracks.iter().position(|t| t.name == p.name)));
    let most = tracks.len().saturating_sub(shown) as f32;
    let s = &mut app.juke.back;
    if s.album != album.id { *s = Scroll { album: album.id.clone(), ..Default::default() }; }
    if let (Some(p), Some(i)) = (&playing, current) && s.song != p.id {
        s.row = reveal(s.row, i, shown, tracks.len());
        s.song = p.id.clone();
    }
    if resp.hovered() && app.drawer.is_none() && !app.palette.open { s.row -= ui.ctx().input(|i| i.smooth_scroll_delta().y) / high; }
    if resp.dragged() { s.row -= resp.drag_delta().y / high; }
    s.row = s.row.clamp(0.0, most);
    let first = s.row.round() as usize;
    if tracks.is_empty() {
        let msg = if app.cache.contains_key(&album.id) { "No track list for this one" } else { "Loading the tracks…" };
        art.painter().text(list.center(), Align2::CENTER_CENTER, msg, f(12.0 * u), Color32::from_white_alpha(150));
    }
    let over = resp.hover_pos().filter(|_| turn > 0.97 && !resp.dragged())
        .map(|p| pos2(p.x, r.center().y + (p.y - r.center().y) / swing(r, p.x, tilt)))
        .filter(|p| list.contains(*p));
    // A plus takes the place of the time on the row being pointed at.
    let plus = list.max.x - 34.0 * u;
    let on_plus = over.is_some_and(|p| p.x >= plus);
    let over = over.map(|p| first + ((p.y - list.min.y) / high) as usize).filter(|i| *i < tracks.len());
    for (n, t) in tracks.iter().enumerate().skip(first).take(shown) {
        let row = Rect::from_min_size(pos2(list.min.x, list.min.y + (n - first) as f32 * high), vec2(list.width(), high));
        let (on, hot, blocked) = (current == Some(n), over == Some(n), app.store.is_blocked(t));
        if on || hot { art.painter().rect_filled(row.shrink2(vec2(0.0, 0.5)), 5, alpha(accent, if on { 0.34 } else { 0.18 })); }
        let ink = if blocked { Color32::from_white_alpha(80) } else if on || hot { TEXT } else { Color32::from_white_alpha(205) };
        let y = row.center().y;
        let num = pos2(row.min.x + 14.0 * u, y);
        if on || hot {
            let glyph = if on && app.pb.playing { ic::WAVEFORM } else { ic::PLAY };
            art.painter().text(num, Align2::CENTER_CENTER, glyph, theme::icon(glyph, 11.0 * u, true), TEXT);
        } else {
            art.painter().text(num, Align2::CENTER_CENTER, format!("{}", n + 1), f(10.0 * u), Color32::from_white_alpha(140));
        }
        theme::clip_text(&art, pos2(row.min.x + 28.0 * u, y), Align2::LEFT_CENTER, &t.name, if on { fb(11.5 * u) } else { f(11.5 * u) }, ink, row.width() - 68.0 * u);
        if hot && !blocked {
            let c = pos2(row.max.x - 16.0 * u, y);
            art.painter().circle_filled(c, 8.0 * u, alpha(accent, if on_plus { 0.95 } else { 0.4 }));
            art.painter().text(c, Align2::CENTER_CENTER, ic::PLUS, theme::icon(ic::PLUS, 11.0 * u, false), TEXT);
        } else {
            art.painter().text(pos2(row.max.x - 7.0 * u, y), Align2::RIGHT_CENTER, theme::mmss(t.duration_ms), f(10.0 * u), Color32::from_white_alpha(150));
        }
    }
    if most > 0.0 {
        // A thin marker for how far down a long album is.
        let x = r.max.x - spine - 3.0 * u;
        let len = list.height() * shown as f32 / tracks.len() as f32;
        let y = list.min.y + (list.height() - len) * first as f32 / most;
        art.painter().line_segment([pos2(x, y), pos2(x, y + len)], Stroke::new(2.0 * u, alpha(accent, 0.8)));
    }
    super::deck::warp(ui, layer, map);

    if turn < 0.97 { return; }
    let mut resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if on_plus && over.is_some() { resp = resp.on_hover_text_at_pointer("Add to queue"); }
    if resp.secondary_clicked() { app.juke.back.menu = over.map(|i| tracks[i].clone()); }
    let mut play = None;
    if let Some(t) = app.juke.back.menu.clone() {
        let menu = resp.context_menu(|ui| if super::kit::track_menu(app, ui, &t) { play = tracks.iter().position(|x| x.id == t.id); });
        // A click on the case while the menu is up only puts the menu away.
        let was_open = std::mem::replace(&mut app.juke.back.menu_open, menu.is_some());
        if (was_open || menu.is_some()) && play.is_none() { return; }
    }
    if play.is_none() && !resp.clicked() { return; }
    match play.or(over) {
        None => app.juke.turned = None,
        Some(i) if on_plus && play.is_none() => app.queue_track(&tracks[i]),
        Some(i) if current == Some(i) => app.toggle_play(),
        Some(i) if app.store.is_blocked(&tracks[i]) => app.toast(format!("{} is on your never-play list", tracks[i].name)),
        Some(i) => {
            // From here on it is the album that plays, so it gets the jukebox to itself.
            if app.wall { app.juke.stay(); } else { super::jukebox::put_on(app, &album); }
            app.play_list(&tracks, i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::reveal;
    #[test]
    fn the_playing_track_is_brought_into_view() {
        assert_eq!(reveal(0.0, 3, 8, 20), 0.0);
        assert_eq!(reveal(0.0, 12, 8, 20), 5.0);
        assert_eq!(reveal(9.0, 2, 8, 20), 2.0);
        assert_eq!(reveal(30.0, 19, 8, 20), 12.0);
        assert_eq!(reveal(0.0, 2, 8, 3), 0.0);
    }
}

//! An artist's page: picture, songs, albums, singles and where else they appear.
use crate::app::App;
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, alpha, f, fb, TEXT};
use crate::ui::kit::{self, tone, tone_lit, tone_line, MUTED};
use crate::ui::library::collection_grid;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder};
use std::collections::HashMap;
use std::sync::Arc;

const ROW: f32 = 52.0;

/// What you have heard of one artist.
#[derive(Clone, Default)]
struct Heard { plays: usize, ms: u64, top: Arc<Vec<(Track, usize)>> }

fn tally(plays: &[crate::store::Play], id: &str, name: &str) -> Heard {
    let mut out = Heard::default();
    let mut songs: HashMap<&str, (usize, &crate::store::Play)> = HashMap::new();
    for p in plays.iter().filter(|p| if p.artist_id.is_empty() { p.artist == name } else { p.artist_id == id }) {
        out.plays += 1;
        out.ms += p.ms as u64;
        let e = songs.entry(&p.id).or_insert((0, p));
        // The latest entry knows the most about the song.
        *e = (e.0 + 1, p);
    }
    let mut top: Vec<_> = songs.into_values().collect();
    top.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.at.cmp(&a.1.at)));
    out.top = Arc::new(top.into_iter().take(5).map(|(n, p)| (p.track(), n)).collect());
    out
}

/// Counted again only when something new has been played.
fn heard(app: &App, ui: &Ui, col: &Collection) -> Heard {
    let key = Id::unique(("artist-heard", &col.id, app.is_demo(), app.plays().last().map(|p| p.at), app.plays().len()));
    if let Some(h) = ui.ctx().data(|d| d.get_temp::<Heard>(key)) { return h; }
    let h = tally(app.plays(), &col.id, &col.name);
    ui.ctx().data_mut(|d| d.insert_temp(key, h.clone()));
    h
}

fn count(n: usize, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }

fn span(ms: u64) -> String {
    let m = ms / 60_000;
    if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{} min", m.max(1)) }
}

/// Picture, name, numbers and buttons. Returns the height used.
fn hero(app: &mut App, ui: &mut Ui, at: Pos2, width: f32, a: &Artist, h: &Heard) -> f32 {
    let small = width < 620.0;
    let r = Rect::from_min_size(at, vec2(width, if small { 236.0 } else { 272.0 }));
    let url = a.col.art_url.clone().or_else(|| a.albums.first().and_then(|c| c.art_url.clone()));
    theme::halo(ui, r, 20.0, tone(), 0.35);
    theme::gradient(ui, r, 20.0, theme::mix(tone(), Color32::BLACK, 0.62), Color32::from_rgb(10, 6, 24));
    // Their picture again, wide and faint, as the light behind them.
    let mut back = ui.new_child(UiBuilder::new().max_rect(r));
    back.set_opacity(0.22);
    kit::art(app, &mut back, r, url.as_deref(), 20.0, &a.col.name);
    theme::gradient(ui, r, 20.0, Color32::from_rgba_unmultiplied(12, 6, 30, 110), Color32::from_rgba_unmultiplied(6, 4, 16, 235));
    ui.painter().rect_stroke(r, 20, Stroke::new(1.2, kit::tone_edge()), StrokeKind::Inside);
    if theme::round_button(ui, "artist-back", r.min + vec2(28.0, 28.0), 17.0, ic::ARROW_LEFT, true, None, "Back").clicked() { app.back(); }

    let size = if small { 100.0 } else { 188.0 };
    let c = if small { r.min + vec2(66.0, 104.0) } else { pos2(r.min.x + 160.0, r.center().y) };
    let pic = Rect::from_center_size(c, vec2(size, size));
    theme::halo(ui, pic, size / 2.0, tone(), 1.0);
    kit::circle_art(app, ui, c, size / 2.0, url.as_deref(), &a.col.name);
    ui.painter().circle_stroke(c, size / 2.0, Stroke::new(2.0, tone_lit()));

    let x = pic.max.x + if small { 16.0 } else { 32.0 };
    let room = r.max.x - x - 16.0;
    let top = if small { c.y - 30.0 } else { c.y - 62.0 };
    if !small { theme::clip_text(ui, pos2(x, top - 24.0), Align2::LEFT_CENTER, "Artist", f(13.0), MUTED, room); }
    theme::clip_text(ui, pos2(x, top + if small { 0.0 } else { 10.0 }), Align2::LEFT_CENTER, &a.col.name, fb(if small { 23.0 } else { 42.0 }), TEXT, room);
    let mut made = Vec::new();
    if !a.albums.is_empty() { made.push(count(a.albums.len(), "album", "albums")); }
    if !a.singles.is_empty() { made.push(count(a.singles.len(), "single or EP", "singles and EPs")); }
    let y = top + if small { 28.0 } else { 52.0 };
    theme::clip_text(ui, pos2(x, y), Align2::LEFT_CENTER, &made.join(" · "), f(13.0), Color32::from_white_alpha(200), room);
    let mine = if h.plays == 0 { "You haven’t played them here yet".to_string() } else if small { format!("{} · {}", count(h.plays, "play", "plays"), span(h.ms)) }
        else { format!("You’ve played them {} · {}", count(h.plays, "time", "times"), span(h.ms)) };
    theme::clip_text(ui, pos2(x, y + 22.0), Align2::LEFT_CENTER, &mine, f(13.0), tone_lit(), room);

    // Buttons
    let (mut bx, by) = if small { (r.min.x + 14.0, r.max.y - 52.0) } else { (x, y + 46.0) };
    let each = if small { ((width - 28.0 - 16.0) / 3.0).min(120.0) } else { 112.0 };
    let mut next = || { let b = Rect::from_min_size(pos2(bx, by), vec2(each, 38.0)); bx += each + 8.0; b };
    if kit::button(ui, "artist-play", next(), &format!("{}  Play", ic::PLAY), true).clicked() { app.play_collection(&a.col); }
    if kit::button(ui, "artist-shuffle", next(), &format!("{}  Shuffle", ic::SHUFFLE), false).clicked() {
        if a.songs.is_empty() { app.toast("No songs to shuffle"); } else { app.shuffle_play(&a.songs); }
    }
    let uri = a.col.uri.clone();
    let asked = Id::unique(("artist-followed", &uri));
    if !app.liked.contains_key(&uri) && !ui.ctx().data(|d| d.get_temp::<bool>(asked).unwrap_or(false)) {
        ui.ctx().data_mut(|d| d.insert_temp(asked, true));
        app.send(Cmd::CheckLiked(uri.clone()));
    }
    let on = app.liked.get(&uri).copied().unwrap_or(false);
    let label = if on { format!("{}  Following", ic::CHECK) } else { format!("{}  Follow", ic::PLUS) };
    if kit::button(ui, "artist-follow", next(), &label, false).clicked() {
        app.liked.insert(uri.clone(), !on);
        app.send(Cmd::SetLiked { uri, liked: !on });
    }
    r.height()
}

/// Section title with a link at the right edge. True when the link is clicked.
fn header(ui: &mut Ui, at: Pos2, width: f32, title: &str, link: Option<&str>) -> bool {
    kit::section(ui, Rect::from_min_size(at, vec2(width, 28.0)), title, false);
    let Some(link) = link else { return false };
    let r = Rect::from_min_size(at + vec2(width - 84.0, 0.0), vec2(84.0, 28.0));
    let resp = ui.interact(r, ui.scope_id().with(("artist-link", title)), Sense::click());
    ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, link, f(13.0), if resp.hovered() { TEXT } else { tone_lit() });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Songs in one or two columns, read down each. Returns the height used.
fn songs(app: &mut App, ui: &mut Ui, at: Pos2, width: f32, list: &[Track]) -> f32 {
    let cols = if width >= 760.0 { 2 } else { 1 };
    let shown = list.len().min(if cols == 2 { 10 } else { 6 });
    let rows = shown.div_ceil(cols);
    let w = (width - 20.0 * (cols as f32 - 1.0)) / cols as f32;
    let mut chosen = None;
    for (i, t) in list.iter().take(shown).enumerate() {
        let r = Rect::from_min_size(at + vec2((i / rows) as f32 * (w + 20.0), (i % rows) as f32 * ROW), vec2(w, 48.0));
        if kit::track_row(app, ui, ("artist-song", i), r, t) { chosen = Some(i); }
    }
    if let Some(i) = chosen { app.play_list(list, i); }
    rows as f32 * ROW
}

/// Your five most played songs of theirs, with counts.
fn favorites(app: &mut App, ui: &mut Ui, at: Pos2, width: f32, top: &[(Track, usize)]) -> f32 {
    let list: Vec<Track> = top.iter().map(|t| t.0.clone()).collect();
    let most = top.first().map_or(1, |t| t.1).max(1) as f32;
    let tail = if width < 460.0 { 78.0 } else { 190.0 };
    let mut chosen = None;
    for (i, (t, n)) in top.iter().enumerate() {
        let r = Rect::from_min_size(at + vec2(0.0, i as f32 * ROW), vec2(width, 48.0));
        if kit::track_row(app, ui, ("artist-fav", i), r.with_max_x(r.max.x - tail), t) { chosen = Some(i); }
        let y = r.center().y;
        ui.painter().text(pos2(r.max.x, y), Align2::RIGHT_CENTER, count(*n, "play", "plays"), f(12.5), MUTED);
        if tail > 100.0 {
            let a = pos2(r.max.x - tail + 14.0, y);
            let len = tail - 86.0;
            ui.painter().line_segment([a, a + vec2(len, 0.0)], Stroke::new(4.0, tone_line()));
            ui.painter().line_segment([a, a + vec2(len * *n as f32 / most, 0.0)], Stroke::new(4.0, alpha(tone_lit(), 0.85)));
        }
    }
    if let Some(i) = chosen { app.play_list(&list, i); }
    top.len() as f32 * ROW
}

/// Tiles, two rows until opened up. Returns the height used.
fn records(app: &mut App, ui: &mut Ui, at: Pos2, width: f32, artist: &str, title: &str, items: &[Collection]) -> f32 {
    // The same columns collection_grid uses, to know whether two rows hold everything.
    let cols = (((width + 14.0) / (if width < 600.0 { 140.0 } else { 160.0 } + 14.0)).floor() as usize).max(1);
    let id = Id::unique(("artist-all", artist, title));
    let all = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let link = if items.len() <= cols * 2 { None } else if all { Some("Show less") } else { Some("See all") };
    if header(ui, at, width, title, link) { ui.ctx().data_mut(|d| d.insert_temp(id, !all)); }
    40.0 + collection_grid(app, ui, title, at + vec2(0.0, 40.0), width, items, if all { usize::MAX } else { 2 })
}

pub fn draw(app: &mut App, ui: &mut Ui, area: Rect) {
    let Some(col) = app.open.as_ref().map(|o| o.0.clone()) else { return };
    let Some(Some(artist)) = app.artists.get(&col.id).cloned() else { return waiting(app, ui, area, &col) };
    let heard = heard(app, ui, &artist.col);
    kit::page(ui, area, &format!("artist-{}", col.id), |ui, at, width| {
        const GAP: f32 = 30.0;
        let mut y = 6.0;
        y += hero(app, ui, at + vec2(0.0, y), width, &artist, &heard) + GAP;
        if !artist.songs.is_empty() {
            if header(ui, at + vec2(0.0, y), width, "Songs", Some("See all")) { app.open_artist_songs(); }
            y += 38.0;
            y += songs(app, ui, at + vec2(0.0, y), width, &artist.songs) + GAP;
        }
        if !heard.top.is_empty() {
            header(ui, at + vec2(0.0, y), width, "Your favorites", None);
            y += 38.0;
            y += favorites(app, ui, at + vec2(0.0, y), width, &heard.top) + GAP;
        }
        let mut any = !artist.songs.is_empty();
        for (title, items) in [("Albums", &artist.albums), ("Singles and EPs", &artist.singles), ("Compilations", &artist.compilations), ("Appears on", &artist.appears_on)] {
            if items.is_empty() { continue; }
            any = true;
            y += records(app, ui, at + vec2(0.0, y), width, &col.id, title, items) + GAP;
        }
        if !any {
            theme::clip_text(ui, at + vec2(width / 2.0, y + 20.0), Align2::CENTER_CENTER, "Spotify has nothing listed for this artist", f(14.0), MUTED, width);
            y += 50.0;
        }
        y
    });
}

/// Still loading, or it failed.
fn waiting(app: &mut App, ui: &mut Ui, area: Rect, col: &Collection) {
    if theme::round_button(ui, "artist-back", area.min + vec2(if area.width() < 600.0 { 31.0 } else { 43.0 }, 28.0), 17.0, ic::ARROW_LEFT, true, None, "Back").clicked() { app.back(); return; }
    let c = area.center();
    if !app.artists.contains_key(&col.id) {
        egui::Spinner::new().color(tone_lit()).paint_at(ui, Rect::from_center_size(c, vec2(32.0, 32.0)));
        theme::clip_text(ui, c + vec2(0.0, 36.0), Align2::CENTER_CENTER, &col.name, f(14.0), MUTED, area.width() - 40.0);
        return;
    }
    theme::clip_text(ui, c - vec2(0.0, 26.0), Align2::CENTER_CENTER, &format!("Couldn’t load {}", col.name), fb(17.0), TEXT, area.width() - 40.0);
    if kit::button(ui, "artist-retry", Rect::from_center_size(c + vec2(0.0, 14.0), vec2(120.0, 36.0)), "Try again", true).clicked() {
        app.artists.remove(&col.id);
        app.send(Cmd::LoadArtist(col.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Play;
    #[test]
    fn counts_one_artist_and_ranks_their_songs() {
        let p = |at, id: &str, artist: &str, artist_id: &str| Play { at, id: id.into(), artist: artist.into(), artist_id: artist_id.into(), ms: 60_000, ..Default::default() };
        // Older entries only know the name; a namesake with another id doesn't count.
        let h = tally(&[p(1, "a", "X", ""), p(2, "b", "X", "x1"), p(3, "b", "X", "x1"), p(4, "c", "X", "other"), p(5, "d", "Y", "y")], "x1", "X");
        assert_eq!((h.plays, h.ms), (3, 180_000));
        assert_eq!(h.top.iter().map(|t| (t.0.id.as_str(), t.1)).collect::<Vec<_>>(), [("b", 2), ("a", 1)]);
    }
}

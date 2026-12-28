//! Your Library page and collection detail.
use crate::app::App;
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, alpha, f, fb, TEXT};
use crate::ui::kit::{self, tone, tone_lit, tone_line, MUTED};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};

const GAP: f32 = 14.0;
const ROW: f32 = 52.0;

/// Columns and card width for a grid `width` wide whose cards are at least `min` wide.
fn columns(width: f32, min: f32) -> (usize, f32) {
    let n = (((width + GAP) / (min + GAP)).floor() as usize).max(1);
    (n, (width - GAP * (n as f32 - 1.0)) / n as f32)
}

/// Cards for collections: artists as circles, everything else as picture tiles.
/// Clicking opens, the small button plays. Returns the height used.
pub(super) fn collection_grid(app: &mut App, ui: &mut Ui, tag: &str, pos: Pos2, width: f32, items: &[Collection], max_rows: usize) -> f32 {
    if items.is_empty() { return 0.0; }
    let round = items.iter().all(|c| c.kind == Kind::Artist);
    let (cols, w) = columns(width, if round { if width < 600.0 { 96.0 } else { 118.0 } } else if width < 600.0 { 140.0 } else { 160.0 });
    // A lone card shouldn't swallow the whole width.
    let w = w.min(240.0);
    let h = if round { w + 30.0 } else { w };
    let shown = items.len().min(cols.saturating_mul(max_rows));
    for (i, c) in items.iter().take(shown).enumerate() {
        let r = Rect::from_min_size(pos + vec2((i % cols) as f32 * (w + GAP), (i / cols) as f32 * (h + GAP)), vec2(w, h));
        if !ui.is_rect_visible(r) { continue; }
        if round {
            let resp = ui.interact(r, ui.scope_id().with((tag, i)), Sense::click());
            let center = pos2(r.center().x, r.min.y + w / 2.0);
            if resp.hovered() { theme::halo(ui, Rect::from_center_size(center, vec2(w - 8.0, w - 8.0)), (w - 8.0) / 2.0, tone(), 1.0); }
            kit::circle_art(app, ui, center, w / 2.0 - 4.0, c.art_url.as_deref(), &c.name);
            theme::clip_text(ui, pos2(center.x, r.max.y - 12.0), Align2::CENTER_CENTER, &c.name, fb(13.0), TEXT, w);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { app.open_collection(c.clone()); }
        } else {
            let (open, play) = kit::tile(app, ui, (tag, i), r, c.art_url.as_deref(), &c.name, &c.subtitle, true);
            if open { app.open_collection(c.clone()); }
            if play { app.play_collection(c); }
        }
    }
    let rows = shown.div_ceil(cols);
    rows as f32 * (h + GAP) - GAP
}

/// The "Create Playlist" and "Liked Songs" cards, then the playlists.
fn playlists(app: &mut App, ui: &mut Ui, pos: Pos2, width: f32) -> f32 {
    let (cols, w) = columns(width, if width < 600.0 { 140.0 } else { 160.0 });
    let liked = app.library.iter().find(|c| c.kind == Kind::Liked).cloned();
    let lists: Vec<Collection> = app.library.iter().filter(|c| matches!(c.kind, Kind::Playlist | Kind::Top)).cloned().collect();
    let cell = |i: usize| Rect::from_min_size(pos + vec2((i % cols) as f32 * (w + GAP), (i / cols) as f32 * (w + GAP)), vec2(w, w));

    let r = cell(0);
    let resp = ui.interact(r, ui.scope_id().with("lib-new"), Sense::click());
    let hot = resp.hovered();
    ui.painter().rect(r, 12, alpha(tone(), if hot { 0.18 } else { 0.07 }), Stroke::new(1.0, if hot { tone_lit() } else { tone_line() }), StrokeKind::Inside);
    ui.painter().text(r.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, ic::PLUS, fb(30.0), if hot { TEXT } else { tone_lit() });
    theme::clip_text(ui, r.center() + vec2(0.0, 26.0), Align2::CENTER_CENTER, "Create Playlist", fb(13.5), TEXT, w - 12.0);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { app.create_playlist(); }

    let mut n = 1;
    if let Some(c) = liked {
        let r = cell(n);
        n += 1;
        let resp = ui.interact(r, ui.scope_id().with("lib-liked"), Sense::click());
        if resp.hovered() { theme::halo(ui, r, 12.0, tone(), 1.0); }
        theme::gradient(ui, r, 12.0, tone_lit(), theme::mix(tone(), Color32::BLACK, 0.32));
        ui.painter().text(r.center() - vec2(0.0, 14.0), Align2::CENTER_CENTER, ic::HEART, fb((w * 0.28).max(1.0)), Color32::WHITE);
        theme::clip_text(ui, pos2(r.min.x + 10.0, r.max.y - 30.0), Align2::LEFT_CENTER, "Liked Songs", fb(13.5), TEXT, w - 46.0);
        theme::clip_text(ui, pos2(r.min.x + 10.0, r.max.y - 13.0), Align2::LEFT_CENTER, &c.subtitle, f(11.5), alpha(TEXT, 0.75), w - 46.0);
        let play = kit::play_fab(ui, "lib-liked-play", pos2(r.max.x - 21.0, r.max.y - 24.0), 12.5, false).clicked();
        if play { app.play_collection(&c); } else if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { app.open_collection(c); }
    }
    for (i, c) in lists.iter().enumerate() {
        let r = cell(n + i);
        if !ui.is_rect_visible(r) { continue; }
        let (open, play) = kit::tile(app, ui, ("lib-pl", i), r, c.art_url.as_deref(), &c.name, &c.subtitle, true);
        if open { app.open_collection(c.clone()); }
        if play { app.play_collection(c); }
    }
    let rows = (n + lists.len()).div_ceil(cols);
    rows as f32 * (w + GAP) - GAP
}

fn recent(app: &mut App, ui: &mut Ui, pos: Pos2, width: f32) -> f32 {
    let (_, songs) = app.songs_of_kind(Kind::Recent);
    kit::section(ui, Rect::from_min_size(pos, vec2(width, 28.0)), "Recently Played", false);
    let mut y = 36.0;
    if songs.is_empty() {
        ui.painter().text(pos + vec2(0.0, y + 12.0), Align2::LEFT_CENTER, "Nothing yet", f(13.0), MUTED);
        return y + 30.0;
    }
    for (i, t) in songs.iter().take(12).enumerate() {
        let r = Rect::from_min_size(pos + vec2(0.0, y), vec2(width, 48.0));
        if kit::track_row(app, ui, ("lib-recent", i), r, t) { app.play_list(&songs, i); }
        y += ROW;
    }
    y
}

fn overview(app: &mut App, ui: &mut Ui, area: Rect) {
    let id = Id::unique("library-tab");
    let mut tab: usize = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0);
    kit::page(ui, area, &format!("library-{tab}"), |ui, at, width| {
        theme::clip_text(ui, at + vec2(0.0, 22.0), Align2::LEFT_CENTER, "Your Library", fb(26.0), TEXT, width);
        kit::tabs(ui, "lib-tabs", at + vec2(0.0, 48.0), &["Playlists", "Albums", "Artists"], &mut tab);
        let top = 96.0;
        let side = if width >= 860.0 { (width * 0.32).min(400.0) } else { 0.0 };
        let main = if side > 0.0 { width - side - 26.0 } else { width };
        let grid_at = at + vec2(0.0, top);
        let used = if tab == 0 {
            playlists(app, ui, grid_at, main)
        } else {
            let kind = if tab == 1 { Kind::Album } else { Kind::Artist };
            let items: Vec<Collection> = app.library.iter().filter(|c| c.kind == kind).cloned().collect();
            if items.is_empty() {
                let msg = if tab == 1 { "No saved albums yet" } else { "No artists yet" };
                ui.painter().text(grid_at + vec2(0.0, 20.0), Align2::LEFT_CENTER, msg, f(13.0), MUTED);
                40.0
            } else {
                collection_grid(app, ui, "lib-grid", grid_at, main, &items, usize::MAX)
            }
        };
        if side > 0.0 {
            let h = recent(app, ui, grid_at + vec2(main + 26.0, 0.0), side);
            top + used.max(h)
        } else {
            let h = recent(app, ui, grid_at + vec2(0.0, used + 26.0), width);
            top + used + 26.0 + h
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, tab));
}

/// A change to the open playlist, made once the list is back in place.
enum Edit { Remove(usize), Move(usize, usize), Undo, Rename(String) }

/// The song being dragged: its place in the list, and where in the row it was grabbed.
#[derive(Clone, Copy)]
struct Drag { from: usize, grab: f32 }

/// The playlist's name with a pencil beside it, or a field while it is being renamed.
fn title(ui: &mut Ui, col: &Collection, at: Pos2, size: f32, room: f32) -> Option<Edit> {
    if col.access != Access::Full {
        theme::clip_text(ui, at, Align2::LEFT_CENTER, &col.name, fb(size), TEXT, room);
        return None;
    }
    let id = Id::unique(("rename", &col.id));
    let draft: Option<String> = ui.ctx().data(|d| d.get_temp(id));
    let Some(mut text) = draft else {
        let shown = theme::clip_text(ui, at, Align2::LEFT_CENTER, &col.name, fb(size), TEXT, room - 40.0);
        let pen = pos2(shown.max.x + 22.0, at.y);
        if theme::round_button(ui, "lib-rename", pen, 14.0, ic::PENCIL, false, None, "Rename").clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(id, col.name.clone()));
            ui.ctx().memory_mut(|m| m.request_focus(id.with("field")));
        }
        return None;
    };
    let h = size * 1.3;
    let field = Rect::from_min_size(pos2(at.x, at.y - h / 2.0), vec2(room.min(460.0), h));
    ui.painter().rect(field, 12, Color32::from_rgb(16, 10, 36), Stroke::new(1.4, tone()), StrokeKind::Inside);
    let inner = field.shrink2(vec2(12.0, 0.0));
    let resp = ui.put(inner, egui::TextEdit::singleline(&mut text).id(id.with("field")).font(fb(size * 0.86)).frame(egui::Frame::NONE)
        .char_limit(100).desired_width(inner.width()).align(egui::Align2::LEFT_CENTER));
    let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if resp.lost_focus() || cancel {
        ui.ctx().data_mut(|d| d.remove::<String>(id));
        let text = text.trim();
        return (!cancel && !text.is_empty() && text != col.name).then(|| Edit::Rename(text.to_string()));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, text));
    None
}

/// Place a dragged row lands in, from the pointer's height over the list.
fn landing(y: f32, len: usize) -> usize { ((y / ROW).round().max(0.0) as usize).min(len.saturating_sub(1)) }

/// The collection in `app.open`: header, controls and its songs.
fn detail(app: &mut App, ui: &mut Ui, area: Rect) {
    // Borrow the list for this frame instead of copying thousands of songs.
    let Some((col, list)) = app.open.take() else { app.detail = false; return overview(app, ui, area) };
    let loading = app.loading.as_deref() == Some(col.id.as_str()) && list.is_empty();
    let sort_id = Id::unique(("lib-sort", &col.id));
    let mut sort: usize = ui.ctx().data(|d| d.get_temp(sort_id)).unwrap_or(0);

    let mut edit = None;
    kit::page(ui, area, &format!("detail-{}", col.id), |ui, at, width| {
        let small = width < 560.0;
        if theme::round_button(ui, "lib-back", at + vec2(17.0, 22.0), 17.0, ic::ARROW_LEFT, true, None, "Back").clicked() { app.back(); }
        let mut y = 50.0;
        let art = if small { 96.0 } else { 180.0 };
        let cover = Rect::from_min_size(at + vec2(0.0, y), vec2(art, art));
        theme::halo(ui, cover, if col.kind == Kind::Artist { art / 2.0 } else { 14.0 }, tone(), 0.7);
        if col.kind == Kind::Liked {
            theme::gradient(ui, cover, 14.0, tone_lit(), theme::mix(tone(), Color32::BLACK, 0.32));
            ui.painter().text(cover.center(), Align2::CENTER_CENTER, ic::HEART, fb(art * 0.4), Color32::WHITE);
        } else {
            let url = col.art_url.clone().or_else(|| list.first().and_then(|t| t.art_url.clone()));
            kit::art(app, ui, cover, url.as_deref(), if col.kind == Kind::Artist { art / 2.0 } else { 14.0 }, &col.name);
        }
        let x = cover.max.x + if small { 14.0 } else { 24.0 };
        let room = at.x + width - x;
        let cy = cover.center().y - if small { 0.0 } else { 26.0 };
        theme::clip_text(ui, pos2(x, cy - if small { 22.0 } else { 34.0 }), Align2::LEFT_CENTER, &col.subtitle, f(13.0), MUTED, room);
        if let Some(e) = title(ui, &col, pos2(x, cy + if small { 2.0 } else { 0.0 }), if small { 22.0 } else { 36.0 }, room) { edit = Some(e); }
        let total: u64 = list.iter().map(|t| t.duration_ms as u64).sum();
        let count = if loading { "Loading…".to_string() } else if list.is_empty() { String::new() } else { format!("{} songs · {} min", list.len(), total / 60_000) };
        theme::clip_text(ui, pos2(x, cy + if small { 26.0 } else { 34.0 }), Align2::LEFT_CENTER, &count, f(12.5), MUTED, room);

        let (bx, by) = if small { (at.x, cover.max.y + 14.0) } else { (x, cover.max.y - 40.0) };
        let play = Rect::from_min_size(pos2(bx, by), vec2(96.0, 38.0));
        let shuffle = Rect::from_min_size(pos2(play.max.x + 8.0, by), vec2(108.0, 38.0));
        let export = Rect::from_min_size(pos2(shuffle.max.x + 8.0, by), vec2(112.0, 38.0));
        if kit::button(ui, "lib-play", play, &format!("{}  Play", ic::PLAY), true).clicked() { app.play_collection(&col); }
        if kit::button(ui, "lib-shuffle", shuffle, &format!("{}  Shuffle", ic::SHUFFLE), false).clicked() && !list.is_empty() { super::jukebox::load(app, &col); app.shuffle_play(&list); }
        if kit::button(ui, "lib-export", export, &format!("{}  Export CSV", ic::EXPORT), false).clicked() && !list.is_empty() { crate::ui::drawer::export(app, &col, &list); }
        y = if small { play.max.y - at.y + 18.0 } else { cover.max.y - at.y + 24.0 };

        // Filter and sort.
        let fw = if small { width } else { 300.0 };
        let field = Rect::from_min_size(at + vec2(0.0, y), vec2(fw, 34.0));
        ui.painter().rect(field, 17, alpha(tone(), 0.07), Stroke::new(1.0, tone_line()), StrokeKind::Inside);
        ui.painter().text(pos2(field.min.x + 18.0, field.center().y), Align2::CENTER_CENTER, ic::MAGNIFYING_GLASS, fb(13.0), MUTED);
        let input = Rect::from_min_max(pos2(field.min.x + 34.0, field.min.y + 8.0), pos2(field.max.x - 12.0, field.max.y - 6.0));
        ui.put(input, egui::TextEdit::singleline(&mut app.filter).id(Id::unique("lib-filter")).font(f(13.0)).frame(egui::Frame::NONE).hint_text("Filter these songs…").desired_width(input.width()));
        let mut cx = if small { at.x } else { field.max.x + 16.0 };
        if small { y += 42.0; }
        for (i, label) in ["Original", "Title", "Artist", "Length"].iter().enumerate() {
            let chip = kit::chip(ui, ("lib-sort", i), pos2(cx, at.y + y + 2.0), label, sort == i);
            cx = chip.rect.max.x + 8.0;
            if chip.clicked() { sort = i; }
        }
        y += 48.0;

        // Editing: in the playlist's own order, with every song on show.
        // Not while the list is still being looked up: the answer would undo what you just did.
        let editable = col.access >= Access::Songs && !list.is_empty() && app.loading.as_deref() != Some(col.id.as_str());
        let movable = editable && sort == 0 && app.filter.is_empty();
        if app.removed.as_ref().is_some_and(|r| r.3.elapsed().as_secs() >= 12) { app.removed = None; }
        let gone = app.removed.as_ref().filter(|r| r.0.id == col.id).map(|r| r.2.name.clone());
        if let Some(name) = gone {
            let bar = Rect::from_min_size(at + vec2(0.0, y), vec2(width.min(520.0), 38.0));
            ui.painter().rect(bar, 12, alpha(tone(), 0.16), Stroke::new(1.0, tone_line()), StrokeKind::Inside);
            theme::clip_text(ui, pos2(bar.min.x + 14.0, bar.center().y), Align2::LEFT_CENTER, &format!("Removed “{name}”"), f(13.0), TEXT, bar.width() - 120.0);
            let undo = Rect::from_min_size(pos2(bar.max.x - 92.0, bar.min.y + 5.0), vec2(86.0, 28.0));
            if kit::button(ui, "lib-undo", undo, &format!("{}  Undo", ic::UNDO), true).clicked() { edit = Some(Edit::Undo); }
            y += 50.0;
        } else if editable {
            let hint = if movable { "Drag the dots to reorder. Point at a song to remove it." } else { "To reorder, choose Original and clear the filter." };
            theme::clip_text(ui, at + vec2(2.0, y + 2.0), Align2::LEFT_CENTER, hint, f(12.0), MUTED, width);
            y += 20.0;
        }

        let q = app.filter.to_lowercase();
        let mut view: Vec<usize> = (0..list.len())
            .filter(|&i| q.is_empty() || format!("{} {} {}", list[i].name, list[i].artist_line(), list[i].album).to_lowercase().contains(&q))
            .collect();
        match sort {
            1 => view.sort_by_cached_key(|&i| list[i].name.to_lowercase()),
            2 => view.sort_by_cached_key(|&i| (list[i].artist_line().to_lowercase(), list[i].album.to_lowercase())),
            3 => view.sort_by_key(|&i| list[i].duration_ms),
            _ => {}
        }
        if view.is_empty() {
            let c = at + vec2(width / 2.0, y + 40.0);
            if loading {
                egui::Spinner::new().color(tone_lit()).paint_at(ui, Rect::from_center_size(c, vec2(28.0, 28.0)));
            } else {
                let msg = if list.is_empty() { "No song list to show" } else { "No songs match" };
                theme::clip_text(ui, c, Align2::CENTER_CENTER, msg, f(14.0), MUTED, width);
            }
            return y + 80.0;
        }
        // Only the rows on screen are built.
        let clip = ui.clip_rect();
        let first = ((clip.min.y - at.y - y) / ROW).floor().max(0.0) as usize;
        let last = (((clip.max.y - at.y - y) / ROW).ceil().max(0.0) as usize).min(view.len());
        let mut chosen = None;
        let drag_id = Id::unique("lib-drag");
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let mut drag: Option<Drag> = ui.ctx().data(|d| d.get_temp(drag_id)).filter(|d: &Drag| movable && d.from < view.len());
        // Height of the dragged row within the list, and the place it would land.
        let float = drag.zip(pointer).map(|(d, p)| (p.y - d.grab - at.y - y).clamp(0.0, (view.len() - 1) as f32 * ROW));
        let to = float.map(|y| landing(y, view.len()));
        let (left, right) = (if movable { 26.0 } else { 0.0 }, if editable { 38.0 } else { 0.0 });
        for n in first.min(view.len())..last {
            let i = view[n];
            // The rows between make way for the one being dragged.
            let mut place = n as f32;
            if let (Some(d), Some(to)) = (drag, to) {
                if n == d.from { continue; }
                if n > d.from && n <= to { place -= 1.0; } else if n < d.from && n >= to { place += 1.0; }
            }
            let shift = if drag.is_some() { ui.ctx().animate_value_with_time(Id::unique(("lib-shift", n)), place - n as f32, 0.12) } else { 0.0 };
            if drag.is_none() { ui.ctx().animate_value_with_time(Id::unique(("lib-shift", n)), 0.0, 0.0); }
            let whole = Rect::from_min_size(at + vec2(0.0, y + (n as f32 + shift) * ROW), vec2(width, 48.0));
            let row = Rect::from_min_max(whole.min + vec2(left, 0.0), whole.max - vec2(right, 0.0));
            if kit::track_row(app, ui, ("lib-row", i), row, &list[i]) { chosen = Some(n); }
            let over = drag.is_none() && pointer.is_some_and(|p| whole.contains(p) && clip.contains(p));
            if movable {
                let grip = Rect::from_min_size(whole.min, vec2(left, 48.0));
                let resp = ui.interact(grip, ui.scope_id().with(("lib-grip", i)), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
                let ink = if resp.hovered() { TEXT } else { alpha(MUTED, if over { 0.9 } else { 0.4 }) };
                ui.painter().text(grip.center() - vec2(3.0, 0.0), Align2::CENTER_CENTER, ic::DOTS_SIX, theme::icon(ic::DOTS_SIX, 18.0, false), ink);
                if resp.drag_started() { if let Some(p) = ui.input(|i| i.pointer.press_origin()) { drag = Some(Drag { from: n, grab: p.y - whole.min.y }); } }
            }
            if editable {
                let c = pos2(whole.max.x - 17.0, whole.center().y);
                if over || small {
                    if theme::round_button(ui, &format!("lib-rm-{i}"), c, 13.0, ic::X, false, None, "Remove from this playlist").clicked() { edit = Some(Edit::Remove(i)); }
                }
            }
        }
        if let (Some(d), Some(float), Some(to)) = (drag, float, to) {
            // The dragged row rides on top, following the pointer.
            let r = Rect::from_min_size(at + vec2(0.0, y + float), vec2(width, 48.0));
            theme::halo(ui, r, 12.0, tone(), 0.7);
            ui.painter().rect(r, 12, kit::CARD, Stroke::new(1.2, tone_lit()), StrokeKind::Inside);
            ui.painter().text(pos2(r.min.x + 10.0, r.center().y), Align2::CENTER_CENTER, ic::DOTS_SIX, theme::icon(ic::DOTS_SIX, 18.0, false), TEXT);
            let row = Rect::from_min_max(r.min + vec2(left, 0.0), r.max - vec2(right, 0.0));
            kit::track_row(app, ui, "lib-dragged", row, &list[d.from]);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            // Near the top or bottom, the list scrolls along.
            if let Some(p) = pointer {
                let near = (clip.min.y + 50.0 - p.y).max(0.0) - (p.y - clip.max.y + 50.0).max(0.0);
                if near != 0.0 { ui.scroll_with_delta(vec2(0.0, near.clamp(-50.0, 50.0) * 0.25)); ui.ctx().request_repaint(); }
            }
            if !ui.input(|i| i.pointer.primary_down()) { edit = Some(Edit::Move(d.from, to)); drag = None; }
        }
        ui.ctx().data_mut(|m| match drag { Some(d) => { m.insert_temp(drag_id, d); } None => { m.remove::<Drag>(drag_id); } });
        if let Some(n) = chosen {
            let songs: Vec<Track> = view.iter().map(|&i| list[i].clone()).collect();
            super::jukebox::load(app, &col);
            app.play_list(&songs, n);
        }
        y + view.len() as f32 * ROW
    });
    ui.ctx().data_mut(|d| d.insert_temp(sort_id, sort));
    // Put the list back, unless something else was opened meanwhile.
    let song = |i: usize| list.get(i).cloned();
    let (removed, moved) = match &edit { Some(Edit::Remove(i)) => (song(*i), None), Some(Edit::Move(i, _)) => (None, song(*i)), _ => (None, None) };
    if app.open.is_none() { app.open = Some((col.clone(), list)); }
    match edit {
        Some(Edit::Remove(i)) => if let Some(t) = removed { app.remove_song(&col, i, &t) },
        Some(Edit::Move(from, to)) => if let Some(t) = moved { app.move_song(&col, from, to, &t) },
        Some(Edit::Undo) => app.undo_remove(),
        Some(Edit::Rename(name)) => app.rename_playlist(&col.id, &name),
        None => {}
    }
}

pub fn draw(app: &mut App, ui: &mut Ui, area: Rect) {
    let artist = app.detail && !app.artist_songs && app.open.as_ref().is_some_and(|o| o.0.kind == Kind::Artist);
    if artist { super::artist::draw(app, ui, area) } else if app.detail { detail(app, ui, area) } else { overview(app, ui, area) }
}

#[cfg(test)]
mod tests {
    use super::{ROW, landing};
    #[test]
    fn dropped_rows_land_on_the_nearest_place() {
        assert_eq!(landing(0.0, 5), 0);
        assert_eq!(landing(ROW * 1.4, 5), 1);
        assert_eq!(landing(ROW * 1.6, 5), 2);
        assert_eq!(landing(ROW * 50.0, 5), 4);
    }
}

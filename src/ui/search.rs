//! Search page.
use crate::app::App;
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, alpha, f, fb, TEXT};
use crate::ui::kit::{self, tone, tone_lit, tone_line, MUTED};
use crate::ui::library::collection_grid;
use eframe::egui::{self, pos2, vec2, Align2, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};

#[derive(Clone, Default)]
struct State {
    text: String,
    /// When the text last changed, while a search is still waiting to go out.
    changed: Option<f64>,
    /// Frame this page was last drawn, to notice when it is entered.
    frame: u64,
    tab: usize,
    /// Results for the current query have arrived at least once.
    got: bool,
}

const ROW: f32 = 52.0;
const TABS: [&str; 5] = ["All", "Songs", "Artists", "Albums", "Playlists"];

/// The big search field. Returns its height.
fn field(app: &mut App, ui: &mut Ui, s: &mut State, entering: bool, at: Pos2, width: f32) -> f32 {
    let w = width.min(640.0);
    let r = Rect::from_min_size(at + vec2((width - w) / 2.0, 6.0), vec2(w, 48.0));
    let id = Id::unique("search-field");
    let focused = ui.memory(|m| m.has_focus(id));
    if focused { theme::halo(ui, r, 24.0, tone(), 0.45); }
    ui.painter().rect(r, 24, alpha(tone(), 0.09), Stroke::new(1.2, if focused { tone() } else { tone_line() }), StrokeKind::Inside);
    ui.painter().text(pos2(r.min.x + 24.0, r.center().y), Align2::CENTER_CENTER, ic::MAGNIFYING_GLASS, fb(18.0), if focused { tone_lit() } else { MUTED });
    let edit = Rect::from_min_max(pos2(r.min.x + 46.0, r.center().y - 11.0), pos2(r.max.x - 44.0, r.center().y + 11.0));
    let hint = if width < 420.0 { "Songs, artists, albums…" } else { "Search artists, songs, or playlists…" };
    let resp = ui.put(edit, egui::TextEdit::singleline(&mut s.text).id(id).font(f(16.0)).frame(egui::Frame::NONE).hint_text(hint).desired_width(edit.width()));
    if entering && !app.palette.open { resp.request_focus(); ui.ctx().request_repaint(); }
    let now = ui.input(|i| i.time);
    if resp.changed() { s.changed = Some(now); }
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if !s.text.is_empty() && theme::round_button(ui, "search-clear", pos2(r.max.x - 24.0, r.center().y), 13.0, ic::X, false, None, "Clear").clicked() {
        s.text.clear();
        s.changed = Some(now);
        resp.request_focus();
    }
    if s.text.trim() == app.search_query {
        s.changed = None;
    } else if s.text.trim().is_empty() || enter || s.changed.is_none_or(|t| now - t >= 0.35) {
        s.changed = None;
        s.got = false;
        app.search(&s.text);
    } else {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    54.0
}

fn songs(app: &mut App, ui: &mut Ui, tag: &str, at: Pos2, width: f32, list: &[Track], max: usize) -> f32 {
    let clip = ui.clip_rect();
    for (i, t) in list.iter().take(max).enumerate() {
        let r = Rect::from_min_size(at + vec2(0.0, i as f32 * ROW), vec2(width, 48.0));
        if r.max.y < clip.min.y || r.min.y > clip.max.y { continue; }
        if kit::track_row(app, ui, (tag, i), r, t) { app.play_list(list, i); }
    }
    list.len().min(max) as f32 * ROW
}

/// The artist card at the head of the results.
fn top_artist(app: &mut App, ui: &mut Ui, at: Pos2, width: f32, c: &Collection) -> f32 {
    kit::section(ui, Rect::from_min_size(at, vec2(width, 28.0)), "Top result", false);
    let r = Rect::from_min_size(at + vec2(0.0, 36.0), vec2(width, 208.0));
    let resp = ui.interact(r, ui.scope_id().with("search-top"), Sense::click());
    kit::panel(ui, r, 16);
    kit::glow(ui, r.center(), r.width() * 0.45, r.height() * 0.48, alpha(tone(), if resp.hovered() { 0.28 } else { 0.16 }));
    let center = r.min + vec2(66.0, 66.0);
    theme::halo(ui, Rect::from_center_size(center, vec2(96.0, 96.0)), 48.0, tone(), 0.8);
    kit::circle_art(app, ui, center, 48.0, c.art_url.as_deref(), &c.name);
    let room = r.width() - 90.0;
    theme::clip_text(ui, r.min + vec2(18.0, 148.0), Align2::LEFT_CENTER, &c.name, fb(28.0), TEXT, room);
    ui.painter().text(r.min + vec2(18.0, 180.0), Align2::LEFT_CENTER, "Artist", f(13.0), MUTED);
    if kit::play_fab(ui, "search-top-play", r.max - vec2(40.0, 40.0), 22.0, false).clicked() { app.play_collection(c); }
    else if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { app.open_collection(c.clone()); }
    244.0
}

/// Nothing typed yet: your own artists and albums.
fn suggestions(app: &mut App, ui: &mut Ui, at: Pos2, width: f32) -> f32 {
    let mut y = 0.0;
    for (title, tag, kind, rows) in [("Your artists", "sug-ar", Kind::Artist, 1), ("Your albums", "sug-al", Kind::Album, 3)] {
        let items: Vec<Collection> = app.library.iter().filter(|c| c.kind == kind).cloned().collect();
        if items.is_empty() { continue; }
        kit::section(ui, Rect::from_min_size(at + vec2(0.0, y), vec2(width, 28.0)), title, false);
        y += 40.0;
        y += collection_grid(app, ui, tag, at + vec2(0.0, y), width, &items, rows) + 28.0;
    }
    if y == 0.0 {
        theme::clip_text(ui, at + vec2(width / 2.0, 60.0), Align2::CENTER_CENTER, "Find any song, artist, album or playlist", f(14.0), MUTED, width);
        y = 100.0;
    }
    y
}

fn results(app: &mut App, ui: &mut Ui, s: &mut State, at: Pos2, width: f32) -> f32 {
    kit::tabs(ui, "search-tabs", at, &TABS, &mut s.tab);
    let top = 46.0;
    let at = at + vec2(0.0, top);
    let waiting = app.results.0 != app.search_query;
    let (tracks, cols) = if waiting { (Vec::new(), Vec::new()) } else { (app.results.1.clone(), app.results.2.clone()) };
    let of = |k: Kind| -> Vec<Collection> { cols.iter().filter(|c| c.kind == k).cloned().collect() };
    let (artists, albums, lists) = (of(Kind::Artist), of(Kind::Album), of(Kind::Playlist));
    let empty = match s.tab { 0 => tracks.is_empty() && cols.is_empty(), 1 => tracks.is_empty(), 2 => artists.is_empty(), 3 => albums.is_empty(), _ => lists.is_empty() };
    if empty {
        let c = at + vec2(width / 2.0, 50.0);
        if waiting {
            egui::Spinner::new().color(tone_lit()).paint_at(ui, Rect::from_center_size(c, vec2(28.0, 28.0)));
        } else {
            let what = if s.tab == 0 { "results".to_string() } else { TABS[s.tab].to_lowercase() };
            theme::clip_text(ui, c, Align2::CENTER_CENTER, &format!("No {what} for “{}”", app.search_query), f(14.0), MUTED, width);
        }
        return top + 100.0;
    }
    match s.tab {
        1 => top + songs(app, ui, "search-song", at, width, &tracks, usize::MAX),
        2 => top + collection_grid(app, ui, "search-ar", at, width, &artists, usize::MAX),
        3 => top + collection_grid(app, ui, "search-al", at, width, &albums, usize::MAX),
        4 => top + collection_grid(app, ui, "search-pl", at, width, &lists, usize::MAX),
        _ => {
            let mut y = 0.0;
            // Put the artist that matches the words first.
            let q = app.search_query.to_lowercase();
            let lead = artists.iter().find(|c| c.name.to_lowercase().contains(&q)).or_else(|| artists.first());
            let beside = lead.is_some() && !tracks.is_empty() && width >= 760.0;
            let card = if beside { (width * 0.36).min(380.0) } else { width.min(460.0) };
            if let Some(c) = lead { y = top_artist(app, ui, at, card, c); }
            if !tracks.is_empty() {
                let (x, sy, w) = if beside { (card + 22.0, 0.0, width - card - 22.0) } else { (0.0, if y > 0.0 { y + 22.0 } else { 0.0 }, width) };
                if kit::section(ui, Rect::from_min_size(at + vec2(x, sy), vec2(w, 28.0)), "Songs", tracks.len() > 4) { s.tab = 1; }
                let h = songs(app, ui, "search-song", at + vec2(x, sy + 36.0), w, &tracks, if beside { 4 } else { 5 });
                y = y.max(sy + 36.0 + h);
            }
            for (title, tag, items, tab) in [("Artists", "search-ar", &artists, 2), ("Albums", "search-al", &albums, 3), ("Playlists", "search-pl", &lists, 4)] {
                // The lone artist is already the top result.
                if items.is_empty() || (tab == 2 && items.len() == 1) { continue; }
                y += 26.0;
                if kit::section(ui, Rect::from_min_size(at + vec2(0.0, y), vec2(width, 28.0)), title, items.len() > 2) { s.tab = tab; }
                y += 40.0;
                y += collection_grid(app, ui, tag, at + vec2(0.0, y), width, items, 1);
            }
            top + y
        }
    }
}

pub fn draw(app: &mut App, ui: &mut Ui, area: Rect) {
    let id = Id::unique("search-page");
    let mut s: State = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
    let frame = ui.ctx().cumulative_frame_nr();
    let entering = s.frame == 0 || frame > s.frame + 1;
    s.frame = frame.max(1);
    if entering { s.text = app.search_query.clone(); s.changed = None; }
    // The command palette shares the result list; ask again if it wrote over ours.
    if !app.search_query.is_empty() {
        if app.results.0 == app.search_query { s.got = true; }
        else if s.got && !app.palette.open { s.got = false; let q = app.search_query.clone(); app.search(&q); }
    }
    kit::page(ui, area, &format!("search-{}", s.tab), |ui, at, width| {
        let top = field(app, ui, &mut s, entering, at, width) + 18.0;
        let at = at + vec2(0.0, top);
        top + if app.search_query.is_empty() { suggestions(app, ui, at, width) } else { results(app, ui, &mut s, at, width) }
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, s));
}

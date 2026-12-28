//! The home screen: a modern jukebox. A wall of covers to flip through over a backdrop lit by the album.
use super::{kit, record, wall};
use crate::app::App;
use crate::audio::Analysis;
use crate::gfx;
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, TEXT, fb, f};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use crate::store::Play;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// The most records the machine holds at once.
const CAPACITY: usize = 500;

/// Which of the playlist's songs stand in the row, and in what order.
#[derive(Clone, Default, PartialEq, Debug)]
pub enum Filter { #[default] All, MostPlayed, Unheard, Artist(String), Clean }

/// A month without hearing a song makes it one to bring back.
const LONG_AGO: i64 = 30 * 86_400;

fn sift(all: &[Track], filter: &Filter, plays: &[Play], now: i64) -> Vec<Track> {
    let mut out: Vec<Track> = match filter {
        Filter::All => all.to_vec(),
        Filter::Clean => all.iter().filter(|t| !t.explicit).cloned().collect(),
        Filter::Artist(a) => all.iter().filter(|t| t.artists.contains(a)).cloned().collect(),
        Filter::Unheard => {
            let lately: HashSet<&str> = plays.iter().filter(|p| now - p.at < LONG_AGO).map(|p| p.id.as_str()).collect();
            all.iter().filter(|t| !lately.contains(t.id.as_str())).cloned().collect()
        }
        Filter::MostPlayed => {
            let mut count: HashMap<&str, usize> = HashMap::new();
            for p in plays { *count.entry(p.id.as_str()).or_default() += 1; }
            let of = |t: &Track| count.get(t.id.as_str()).copied().unwrap_or(0);
            let mut v: Vec<Track> = all.iter().filter(|t| of(t) > 0).cloned().collect();
            v.sort_by_key(|t| std::cmp::Reverse(of(t)));
            v
        }
    };
    out.truncate(CAPACITY);
    out
}

/// An album that has the jukebox to itself, and the row it stands in for.
struct Solo {
    album: Collection,
    since: Instant,
    /// One of its songs has been heard.
    begun: bool,
    row: (Vec<Track>, usize),
}

#[derive(Default)]
pub struct State {
    solo: Option<Solo>,
    /// Id of the collection whose songs are in the machine.
    pub source: String,
    /// Every song of it, and the ones in the row.
    pub all: Vec<Track>,
    pub songs: Vec<Track>,
    pub filter: Filter,
    /// A collection asked for whose songs haven't arrived.
    wanted: Option<String>,
    /// Songs punched in and not played yet, oldest first.
    pub picks: Vec<Track>,
    /// The record at the front, and where the row is while it glides there.
    pub front: usize,
    pos: f32,
    seen_track: String,
    pub touched: Option<Instant>,
    wheel: f32,
    /// Shuffle mode's order of the same records, and when it was dealt.
    pub mix: Vec<Track>,
    pub mixed_at: Option<Instant>,
    /// Songs of the current wall that have been played.
    pub mix_played: HashSet<String>,
    /// The order Spotify was given to play the wall in, and how far it is. Empty until then.
    pub course: Vec<String>,
    pub course_at: usize,
    /// Another list was put on by hand, so the wall doesn't decide what's next.
    pub elsewhere: bool,
    /// The card last clicked, lit until Spotify catches up.
    pub asked: Option<(String, Instant)>,
    /// The record whose whole album is being played, once it has moved past the song on it.
    album_at: Option<usize>,
    /// A record put in only because it is playing; it leaves when the next one comes.
    guest: Option<String>,
    /// The record turned around to show the back of its case.
    pub turned: Option<usize>,
    pub back: super::backcover::Scroll,
}

impl State {
    /// The album standing here on its own, if one is.
    pub fn solo(&self) -> Option<&Collection> { self.solo.as_ref().map(|s| &s.album) }
    /// Put one album in place of the row, turned to its track list.
    pub fn put_on(&mut self, album: &Collection) {
        let row = self.solo.take().map(|s| s.row).unwrap_or_else(|| (std::mem::take(&mut self.songs), self.front));
        let face = Track { name: album.name.clone(), album: album.name.clone(), album_id: album.id.clone(), artists: vec![album.subtitle.clone()], art_url: album.art_url.clone(), ..Default::default() };
        self.solo = Some(Solo { album: album.clone(), since: Instant::now(), begun: false, row });
        self.songs = vec![face];
        (self.pos, self.front, self.album_at, self.guest, self.turned, self.touched) = (0.0, 0, Some(0), None, Some(0), None);
    }
    /// Bring the row back.
    fn take_off(&mut self) {
        let Some(s) = self.solo.take() else { return };
        (self.songs, self.front) = s.row;
        self.pos = self.front as f32;
        (self.album_at, self.guest) = (None, None);
        self.find_playing();
    }
    /// Keep the album up while it plays, songs added in between included. True once it is over.
    fn attend(&mut self, playing: Option<&Track>, context: Option<&str>, next: Option<&Track>) -> bool {
        let (Some(s), Some(p)) = (&mut self.solo, playing) else { return false };
        let from = |t: &Track| t.album_id == s.album.id;
        if from(p) || context == Some(s.album.uri.as_str()) || (s.begun && next.is_some_and(from)) {
            s.begun = true;
            // Some songs carry another edition's album; the case shown is always the playing one's.
            if self.songs.first().is_none_or(|f| f.id.is_empty() || f.album_id != p.album_id) { self.songs = vec![p.clone()]; }
            return false;
        }
        // Spotify takes a moment to start.
        s.begun || s.since.elapsed().as_secs() > 15
    }
    pub fn fill(&mut self, songs: Vec<Track>) {
        self.songs = songs.iter().take(CAPACITY).cloned().collect();
        self.all = songs;
        self.filter = Filter::All;
        (self.pos, self.front) = (0.0, 0);
        self.seen_track.clear();
        self.mix.clear();
        self.off_course(false);
        (self.album_at, self.guest, self.turned) = (None, None, None);
    }
    /// Stand only some of the songs in the row. Leaves everything as it is if there would be none.
    fn choose(&mut self, filter: Filter, plays: &[Play], playing: Option<&Track>) -> bool {
        let songs = sift(&self.all, &filter, plays, chrono::Utc::now().timestamp());
        if songs.is_empty() { return false; }
        self.songs = songs;
        self.filter = filter;
        self.front = playing.and_then(|p| self.songs.iter().position(|s| s.id == p.id)).unwrap_or(0);
        self.pos = self.front as f32;
        // The playing song has its say when the next one starts, not right away.
        self.seen_track = playing.map(|p| p.id.clone()).unwrap_or_default();
        (self.album_at, self.guest, self.turned, self.touched) = (None, None, None, Some(Instant::now()));
        true
    }
    /// Bring the playing record to the front at the next chance.
    pub fn find_playing(&mut self) { self.seen_track.clear(); (self.touched, self.turned) = (None, None); }
    /// Songs came in for a collection. A list Spotify won't share leaves the records as they are.
    pub fn receive(&mut self, id: &str, songs: Vec<Track>) {
        if self.wanted.as_deref() != Some(id) { return; }
        self.wanted = None;
        if songs.is_empty() && !self.songs.is_empty() { return; }
        self.source = id.into();
        // An album that is on stays on; this goes behind it.
        if let Some(mut s) = self.solo.take() {
            let (up, turned) = (std::mem::take(&mut self.songs), self.turned);
            self.fill(songs);
            s.row = (std::mem::replace(&mut self.songs, up), 0);
            (self.solo, self.album_at, self.turned) = (Some(s), Some(0), turned);
            return;
        }
        self.fill(songs);
    }
    /// Flip the row by some number of records.
    pub fn flip(&mut self, by: isize) {
        self.front = self.front.saturating_add_signed(by).min(self.songs.len().saturating_sub(1));
        self.touched = Some(Instant::now());
    }
    /// Bring the record for a newly playing song to the front.
    fn follow(&mut self, t: &Track) {
        let same = |s: &Track| !t.album_id.is_empty() && s.album_id == t.album_id;
        let front = self.songs.get(self.front);
        let staying = front.is_some_and(|s| same(s) && (self.album_at == Some(self.front) || s.id == self.seen_track));
        let known = self.songs.iter().position(|s| s.id == t.id);
        self.seen_track = t.id.clone();
        // The next song of the album at the front keeps that record where it is.
        if staying || (known.is_none() && front.is_some_and(same)) { self.album_at = Some(self.front); return; }
        self.album_at = None;
        if self.guest.as_ref() != Some(&t.id) && let Some(i) = self.guest.take().and_then(|g| self.songs.iter().position(|s| s.id == g)) {
            self.songs.remove(i);
            if i < self.front { self.front -= 1; self.pos = (self.pos - 1.0).max(0.0); }
        }
        if let Some(i) = self.songs.iter().position(|s| s.id == t.id) { self.front = i; return; }
        self.front = (self.front + 1).min(self.songs.len());
        self.songs.insert(self.front, t.clone());
        self.guest = Some(t.id.clone());
    }
    /// The song about to play is on the album at the front, so that record stays.
    pub fn stay(&mut self) { (self.album_at, self.touched) = (Some(self.front), None); }
    /// Is the record at the front the one being played?
    pub fn up(&self, playing: Option<&Track>) -> bool {
        let (Some(s), Some(p)) = (self.songs.get(self.front), playing) else { return false };
        s.id == p.id || (self.album_at == Some(self.front) && s.album_id == p.album_id)
    }
    pub fn off_course(&mut self, elsewhere: bool) {
        self.course.clear();
        (self.course_at, self.elsewhere) = (0, elsewhere);
    }
    pub fn started(&mut self, id: &str) {
        if let Some(i) = self.picks.iter().position(|t| t.id == id) { self.picks.remove(i); }
    }
    /// Cover of the record at the front; the backdrop takes its colors from it.
    pub fn front_art(&self) -> Option<String> { self.songs.get(self.front).and_then(|t| t.art_url.clone()) }
}

/// Put a playlist in the machine. What's in it now stays until the new records arrive.
/// An album stands there alone instead, turned to its track list, until it has played.
pub fn load(app: &mut App, c: &Collection) {
    if c.kind == Kind::Album { return put_on(app, c); }
    if c.kind == Kind::Artist { return; }
    app.juke.take_off();
    app.juke.touched = None;
    if app.juke.source == c.id && !app.juke.songs.is_empty() { app.juke.wanted = None; return; }
    app.juke.wanted = Some(c.id.clone());
    let tracks = app.tracks_of(c);
    if !tracks.is_empty() || app.is_demo() || app.cache.contains_key(&c.id) { app.juke.receive(&c.id, tracks); }
}

/// Give the jukebox over to an album. It plays in order, so the shuffle wall goes.
pub fn put_on(app: &mut App, album: &Collection) {
    if app.wall || app.pb.shuffle {
        (app.wall, app.wall_set, app.peek, app.pb.shuffle) = (false, Instant::now(), false, false);
        app.send(Cmd::Shuffle(false));
    }
    app.juke.put_on(album);
}
/// Back to the row, or to the wall if shuffle was turned on meanwhile.
pub fn take_off(app: &mut App) {
    app.juke.take_off();
    if app.pb.shuffle { (app.wall, app.wall_set) = (true, Instant::now()); }
}
/// Called all the time: an album that has played leaves by itself.
pub fn attend(app: &mut App) {
    if app.juke.attend(app.pb.track.as_ref(), app.pb.context.as_deref(), app.queue.first()) { take_off(app); }
}

pub use super::wall::song_changed;

/// Punch in a song: it joins the queue, or starts right away if the machine is idle.
pub fn select(app: &mut App, slot: usize) {
    let Some(t) = app.juke.songs.get(slot).filter(|_| app.juke.solo.is_none()).cloned() else { return };
    app.queue_track(&t);
}

/// Where things stand: covers `z` across centered on `y`, and the title block of scale `u` under them.
/// Room over the covers for the filters.
const BAR: f32 = 45.0;

#[derive(Clone, Copy)]
struct Map { cx: f32, y: f32, z: f32, text: f32, u: f32 }
impl Map {
    /// Size the covers to the room, with some air around them and space for the title.
    fn new(body: Rect) -> Self {
        let room = (body.height() - 32.0).max(20.0);
        let block = (room * 0.29).clamp(20.0, 160.0);
        let z = ((room - block).min(body.width() / 1.75) * 0.88).max(20.0);
        let block = block.min(z * 0.62);
        let top = body.min.y + BAR + (room - block - z) * 0.25;
        let u = block / 160.0;
        // The title block, from the pill's top to the hint's foot, sits midway between cover and player.
        let (from, to) = (top + z * 1.01, body.max.y + 6.0);
        let text = ((from + to) / 2.0 - (9.0 + 148.0) / 2.0 * u).max(top + z);
        Self { cx: body.center().x, y: top + z / 2.0, z, text, u }
    }
    fn t(&self, y: f32) -> Pos2 { pos2(self.cx, self.text + y * self.u) }
}

use crate::ui::kit::tone_lit as neon_edge;

/// Small capsule over the title with a status light.
fn pill(app: &App, ui: &Ui, c: Pos2, s: f32, label: &str, lit: bool) {
    let g = ui.painter().layout_no_wrap(label.to_owned(), f((13.5 * s).max(1.0)), TEXT);
    let r = Rect::from_center_size(c, vec2(g.size().x + 46.0 * s, 30.0 * s));
    ui.painter().rect(r, (15.0 * s) as u8, Color32::from_rgba_unmultiplied(20, 12, 44, 225), Stroke::new(1.0, crate::ui::kit::tone_edge()), egui::StrokeKind::Inside);
    let dot = pos2(r.min.x + 18.0 * s, c.y);
    let beat = if lit && app.pb.playing { 0.25 + 0.15 * (ui.ctx().input(|i| i.time) as f32 * 3.0).sin() } else { 0.0 };
    ui.painter().circle_filled(dot, 9.0 * s, theme::alpha(app.colors[0], beat));
    ui.painter().circle_filled(dot, 5.0 * s, if lit { crate::ui::kit::tone() } else { crate::ui::kit::MUTED });
    ui.painter().galley(pos2(r.min.x + 32.0 * s, c.y - g.size().y / 2.0), g, TEXT);
}

/// The row of covers, with their reflections.
fn row(app: &mut App, ui: &mut Ui, m: Map) {
    let z = m.z;
    let c = pos2(m.cx, m.y);
    let screen = ui.max_rect();
    let area = Rect::from_min_max(pos2(screen.left(), c.y - z * 0.56), pos2(screen.right(), c.y + z * 0.56));
    let resp = ui.interact(area, ui.scope_id().with("juke-row"), Sense::click_and_drag());

    // A new song brings its cover to the front, unless someone is busy flipping.
    let current = app.pb.track.clone();
    let playing = current.as_ref().map(|t| t.id.clone()).unwrap_or_default();
    if app.juke.solo.is_none() && let Some(t) = &current && app.juke.seen_track != t.id && app.juke.touched.is_none_or(|t| t.elapsed().as_secs_f32() > 8.0) {
        app.juke.follow(t);
    }
    let last = app.juke.songs.len() - 1;
    if resp.hovered() && !app.palette.open {
        let d: f32 = ui.ctx().input(|i| i.events.iter().filter_map(|e| match e {
            // A wheel notch is one record; a trackpad scrolls by distance.
            egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => Some((delta.x + delta.y) / 40.0),
            egui::Event::MouseWheel { delta, .. } => Some((delta.x + delta.y).clamp(-1.0, 1.0)),
            _ => None,
        }).sum());
        app.juke.wheel -= d;
        let steps = app.juke.wheel.trunc();
        if steps != 0.0 { app.juke.wheel -= steps; app.juke.flip(steps as isize); }
    }
    if resp.dragged() {
        app.juke.pos = (app.juke.pos - resp.drag_delta().x / (z * 1.15)).clamp(0.0, last as f32);
        let by = app.juke.pos.round() as isize - app.juke.front as isize;
        app.juke.flip(by);
    } else {
        let dt = ui.ctx().input(|i| i.stable_dt).min(0.1);
        app.juke.pos += (app.juke.front as f32 - app.juke.pos) * (1.0 - (-dt * 10.0).exp());
    }

    let pos = app.juke.pos;
    let up = app.juke.up(current.as_ref());
    let s = z / 215.0;
    if app.juke.turned.is_some_and(|i| i != app.juke.front) { app.juke.turned = None; }
    let lo = (pos as usize).saturating_sub(4);
    let hi = (pos as usize + 5).min(last);
    let mut order: Vec<usize> = (lo..=hi).collect();
    order.sort_by(|&a, &b| (b as f32 - pos).abs().total_cmp(&(a as f32 - pos).abs()));
    let pointer = resp.interact_pointer_pos().or_else(|| resp.hover_pos());
    let mut hit = None;
    for i in order {
        let t = app.juke.songs[i].clone();
        let d = i as f32 - pos;
        let a = d.abs();
        let side = d.signum();
        // Spacing tightens and covers turn further the farther out they stand.
        let x = c.x + side * z * if a < 1.0 { a * 1.27 } else { 1.27 + (a - 1.0) * 1.0 };
        let here = up && i == app.juke.front;
        let w = z * (1.0 - a.min(1.0) * 0.09 - (a - 1.0).clamp(0.0, 1.0) * 0.18);
        if x - w / 2.0 > screen.right() || x + w / 2.0 < screen.left() - 20.0 { continue; }
        // All of that eases away as the covers are laid flat.
        let tilt = 1.0 - app.deck_flat;
        let inner = z * (1.0 - a.min(2.0) * (0.04 + 0.025 * tilt)) / 2.0;
        let outer = z * (1.0 - a.min(2.0) * (0.04 - 0.025 * tilt)) / 2.0;
        let (hl, hr) = if d < 0.0 { (outer, inner) } else { (inner, outer) };
        // The one at the front stands at a slight angle, near edge to the left.
        let k = (1.0 - a).max(0.0);
        let (hl, hr) = (hl * (1.0 + 0.025 * k * tilt), hr * (1.0 - 0.05 * k * tilt));
        // Turning around: past halfway it is the back that faces us.
        let turn = ui.ctx().animate_bool_with_time(egui::Id::unique(("case-turn", i)), app.juke.turned == Some(i), 0.55);
        let turn = turn * turn * (3.0 - 2.0 * turn);
        if turn >= 0.5 {
            let case = Rect::from_center_size(pos2(x, c.y), vec2(w * 1.12, z));
            super::backcover::draw(app, ui, case, i, turn, &t);
            continue;
        }
        let (lean, thin) = (turn * std::f32::consts::PI).sin_cos();
        let (hl, hr, wide) = (hl * (1.0 + 0.16 * lean), hr * (1.0 - 0.16 * lean), w * thin.max(0.004));
        let shade = (255.0 - a.min(3.0) * 26.0) as u8;
        let q = [pos2(x - wide / 2.0, c.y - hl), pos2(x + wide / 2.0, c.y - hr), pos2(x + wide / 2.0, c.y + hr), pos2(x - wide / 2.0, c.y + hl)];
        let tint = Color32::from_gray(shade);
        let gap = vec2(0.0, z * 0.02);
        let refl = [q[3] + gap, q[2] + gap, q[2] + gap + vec2(0.0, hr * 0.8), q[3] + gap + vec2(0.0, hl * 0.8)];
        let sleeve = k * (1.0 - turn * 5.0).max(0.0);
        let disc = if here { record::disc(app, ui) } else { record::Disc::STILL };
        if sleeve > 0.0 { record::vinyl(app, ui, pos2(x, c.y), w, sleeve, disc, here && app.pb.playing); }
        match app.cover(ui.ctx(), t.art_url.as_deref()) {
            Some(tex) => {
                gfx::quad(ui, tex, refl, Color32::from_rgba_premultiplied(shade / 4, shade / 4, shade / 4, 70), Color32::TRANSPARENT, true);
                let outline = gfx::quad(ui, tex, q, tint, tint, false);
                for (grow, glow) in [(9.0, 0.05), (4.5, 0.12)] { ui.painter().add(Shape::closed_line(outline.clone(), Stroke::new(grow, theme::alpha(neon_edge(), glow * (0.4 + k))))); }
                ui.painter().add(Shape::closed_line(outline, Stroke::new(1.0 + k * 0.6, theme::alpha(neon_edge(), 0.45 + 0.5 * k))));
            }
            None => { ui.painter().add(Shape::convex_polygon(q.to_vec(), theme::mix(app.colors[i % 3], Color32::BLACK, 0.55), Stroke::NONE)); }
        }
        // Songs waiting in the queue, or never to be played, are tagged on the cover itself.
        let tag = if here || t.id == playing { None }
            else if app.store.is_blocked(&t) { Some(ic::PROHIBIT.to_string()) }
            else { app.juke.picks.iter().position(|p| p.id == t.id).map(|n| format!("#{}", n + 1)) };
        if let Some(tag) = tag.filter(|_| turn < 0.05) {
            let at = pos2(x, c.y + hl.min(hr) - 18.0 * s);
            ui.painter().rect_filled(Rect::from_center_size(at, vec2(40.0, 22.0) * s), 11, Color32::from_black_alpha(180));
            ui.painter().text(at, Align2::CENTER_CENTER, tag, fb((12.0 * s).max(1.0)), Color32::WHITE);
        }
        if pointer.is_some_and(|p| p.x >= q[0].x && p.x <= q[1].x && (p.y - c.y).abs() <= hl.max(hr)) { hit = Some(i); }
    }

    let Some(i) = hit else { return };
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let front = app.juke.front;
    if resp.clicked() {
        if i == front { app.juke.turned = Some(i); return; }
        // Skip to it: the record comes to the front and starts.
        app.juke.flip(i as isize - front as isize);
        let songs = app.juke.songs.clone();
        if app.store.is_blocked(&songs[i]) { return app.toast(format!("{} is on your never-play list", songs[i].name)); }
        app.play_list(&songs, i);
    }
    // Only have a look at it.
    if resp.secondary_clicked() { app.juke.flip(i as isize - front as isize); }
}

/// Title and artist of the front record; the deck below carries the controls.
fn now(app: &mut App, ui: &mut Ui, m: Map) {
    let front = app.juke.songs.get(app.juke.front).cloned();
    let playing = app.pb.track.clone();
    let up = front.is_none() && playing.is_some() || app.juke.up(playing.as_ref());
    let shown = if up { playing.clone() } else { front.clone() };
    let wide = ui.max_rect().width() * 0.8;
    if let Some(t) = &shown {
        theme::shadow_text(ui, m.t(68.0), Align2::CENTER_CENTER, &t.name, fb((38.0 * m.u).max(1.0)), TEXT, wide);
        let by = theme::shadow_text(ui, m.t(105.0), Align2::CENTER_CENTER, &t.artist_line(), f((18.0 * m.u).max(11.0)), Color32::from_white_alpha(230), wide);
        let resp = ui.interact(by.expand2(egui::vec2(6.0, 2.0)), ui.scope_id().with("title-artist"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() { ui.painter().line_segment([by.left_bottom(), by.right_bottom()], Stroke::new(1.0, Color32::from_white_alpha(150))); }
        if resp.on_hover_text("Go to artist").clicked() { app.open_artist(t); }
    }
    pill(app, ui, m.t(24.0), m.u, if up { "Now Playing" } else { "In the jukebox" }, up);
    if front.is_none() { return; }
    if !up && let Some(album) = app.juke.solo().cloned() {
        let r = Rect::from_center_size(m.t(143.0), vec2(120.0, (30.0 * m.u).clamp(24.0, 34.0)));
        if app.juke.solo.as_ref().is_some_and(|s| s.since.elapsed().as_secs() < 6) {
            theme::shadow_text(ui, m.t(140.0), Align2::CENTER_CENTER, "Starting…", f((13.0 * m.u).max(10.5)), Color32::from_white_alpha(215), wide);
        } else if kit::button(ui, "solo-play", r, "Play", true).clicked() { app.play_collection(&album); }
    } else if !up {
        // Not playing yet: start it, or line it up.
        let h = (30.0 * m.u).clamp(24.0, 34.0);
        let w = h * 3.5;
        let y = m.t(143.0).y;
        let at = |side: f32| Rect::from_center_size(pos2(m.cx + side * (w / 2.0 + 6.0), y), vec2(w, h));
        if kit::button(ui, "front-play", at(-1.0), "Play", true).clicked() {
            app.juke.touched = None;
            let (songs, i) = (app.juke.songs.clone(), app.juke.front);
            app.play_list(&songs, i);
        }
        if kit::button(ui, "front-queue", at(1.0), "Queue", false).on_hover_text("Add to the queue (Enter)").clicked() { select(app, app.juke.front); }
    } else {
        let hint = if app.juke.turned.is_some() { "Pick a track, or click the case to turn it back" } else { "Click the cover to see its tracks" };
        theme::shadow_text(ui, m.t(140.0), Align2::CENTER_CENTER, hint, f((13.0 * m.u).max(10.5)), Color32::from_white_alpha(215), wide);
    }
}

/// While shuffling, an album opened from the wall stands here; this leads back.
fn back_to_wall(app: &mut App, ui: &mut Ui, body: Rect) {
    let label = format!("{}  Back to the wall", ic::ARROW_LEFT);
    let w = ui.painter().layout_no_wrap(label.clone(), f(13.0), TEXT).size().x + 26.0;
    if kit::chip(ui, "to-wall", pos2(body.center().x - w / 2.0, body.min.y + 10.0), &label, false).clicked() { app.peek = false; }
}

/// While an album has the jukebox to itself, this leads back to the playlist.
fn back_to_row(app: &mut App, ui: &mut Ui, body: Rect) {
    let name = app.library.iter().find(|c| c.id == app.juke.source).map_or("the jukebox".to_string(), |c| c.name.clone());
    let short: String = if name.chars().count() > 28 { name.chars().take(27).chain(['…']).collect() } else { name };
    let label = format!("{}  Back to {short}", ic::ARROW_LEFT);
    let w = ui.painter().layout_no_wrap(label.clone(), f(13.0), TEXT).size().x + 26.0;
    if kit::chip(ui, "to-row", pos2(body.center().x - w / 2.0, body.min.y + 10.0), &label, false).on_hover_text("The album keeps playing").clicked() { take_off(app); }
}

/// Which songs of the playlist to put in the row.
fn filters(app: &mut App, ui: &mut Ui, body: Rect) {
    if app.juke.all.is_empty() { return; }
    let artist = match &app.juke.filter {
        Filter::Artist(a) => Some(a.clone()),
        _ => app.juke.songs.get(app.juke.front).and_then(|t| t.artists.first().cloned()),
    };
    let mut choices = vec![
        (Filter::All, "All".to_string(), "Everything, in the playlist's order"),
        (Filter::MostPlayed, "Most played".into(), "What you've played most here comes first"),
        (Filter::Unheard, "Not heard lately".into(), "Nothing you've played in the last 30 days"),
    ];
    if let Some(a) = artist {
        let short: String = if a.chars().count() > 18 { a.chars().take(17).chain(['…']).collect() } else { a.clone() };
        choices.push((Filter::Artist(a), format!("Only {short}"), "Just this artist's songs"));
    }
    choices.push((Filter::Clean, "Clean".into(), "Leaves out songs marked explicit"));

    let widths: Vec<f32> = choices.iter().map(|c| ui.painter().layout_no_wrap(c.1.clone(), f(13.0), TEXT).size().x + 26.0).collect();
    let total = widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32;
    let y = body.min.y + 10.0;
    let mut chosen = None;
    if total < body.width() - 24.0 {
        let mut x = body.center().x - total / 2.0;
        for (i, (filter, label, tip)) in choices.into_iter().enumerate() {
            let on = app.juke.filter == filter;
            if kit::chip(ui, ("juke-filter", i), pos2(x, y), &label, on).on_hover_text(tip).clicked() { chosen = Some(if on { Filter::All } else { filter }); }
            x += widths[i] + 8.0;
        }
    } else {
        // No room for a row: one button that opens the list.
        let label = choices.iter().find(|c| c.0 == app.juke.filter).map_or("All".into(), |c| c.1.clone());
        let label = format!("{label}  {}", ic::CARET_DOWN);
        let w = ui.painter().layout_no_wrap(label.clone(), f(13.0), TEXT).size().x + 26.0;
        let button = kit::chip(ui, "juke-filter", pos2(body.center().x - w / 2.0, y), &label, app.juke.filter != Filter::All);
        egui::Popup::menu(&button).show(|ui| for (filter, label, _) in choices {
            if ui.selectable_label(app.juke.filter == filter, label).clicked() { chosen = Some(filter); ui.close(); }
        });
    }
    let Some(filter) = chosen else { return };
    let (plays, playing) = (app.plays().to_vec(), app.pb.track.clone());
    if !app.juke.choose(filter.clone(), &plays, playing.as_ref()) {
        app.toast(match filter {
            Filter::MostPlayed => "Nothing from this playlist has been played in Afterglow yet",
            Filter::Unheard => "You've heard all of these in the last 30 days",
            Filter::Clean => "Every song here is marked explicit",
            _ => "Nothing to show",
        });
    }
}

pub fn draw(app: &mut App, ui: &mut Ui, body: Rect, audio: &Analysis) {
    // Keep the machine stocked.
    if app.juke.source.is_empty() && app.juke.wanted.is_none() {
        if let Some(c) = app.library.iter().find(|c| !matches!(c.kind, Kind::Artist | Kind::Album)).cloned() { load(app, &c); }
    }
    if app.juke.songs.is_empty() && app.juke.wanted.is_none() && let Some(t) = app.pb.track.clone() { app.juke.follow(&t); }

    if app.on_wall() && !app.juke.songs.is_empty() {
        wall::draw(app, ui, body, audio.bass, audio.beat);
        return;
    }
    let m = Map::new(body);
    if app.juke.songs.is_empty() {
        let msg = if app.juke.wanted.is_some() { "Loading the records…" } else { "Play a playlist to fill the jukebox" };
        theme::shadow_text(ui, pos2(m.cx, m.y), Align2::CENTER_CENTER, msg, fb((24.0 * m.u).max(1.0)), TEXT, body.width() * 0.9);
    } else {
        row(app, ui, m);
    }
    now(app, ui, m);
    if app.wall { back_to_wall(app, ui, body); } else if app.juke.solo.is_some() { back_to_row(app, ui, body); } else { filters(app, ui, body); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_playing_album_stays_put_and_strangers_visit() {
        let t = |id: &str, album: &str| Track { id: id.into(), album_id: album.into(), ..Default::default() };
        let mut s = State::default();
        s.fill(vec![t("a1", "a"), t("b1", "b"), t("a3", "a")]);
        s.follow(&t("a1", "a"));
        // More songs of the same album, on the row or not, keep its record at the front.
        for id in ["a2", "a3"] {
            s.follow(&t(id, "a"));
            assert_eq!(s.front, 0);
            assert!(s.up(Some(&t(id, "a"))));
        }
        s.follow(&t("b1", "b"));
        assert_eq!(s.front, 1);
        assert!(!s.up(Some(&t("a1", "a"))));
        // Something not in the machine gets a record of its own, one at a time.
        for id in ["x", "y"] {
            s.follow(&t(id, id));
            assert_eq!(s.songs[s.front].id, id);
            assert_eq!(s.songs.len(), 4);
        }
        s.follow(&t("a3", "a"));
        assert_eq!(s.songs[s.front].id, "a3");
        // The visitor has gone home.
        assert_eq!(s.songs.len(), 3);
    }

    #[test]
    fn an_album_has_the_jukebox_to_itself_until_it_is_over() {
        let t = |id: &str, album: &str| Track { id: id.into(), album_id: album.into(), ..Default::default() };
        let c = |id: &str| Collection { kind: Kind::Album, id: id.into(), uri: format!("u:{id}"), name: id.into(), subtitle: String::new(), art_url: None, access: Access::View };
        let mut s = State::default();
        s.fill(vec![t("p1", "x"), t("p2", "y"), t("p3", "z")]);
        s.follow(&t("p2", "y"));
        s.put_on(&c("a"));
        assert_eq!((s.songs.len(), s.turned), (1, Some(0)));
        // The old song is still on until Spotify gets to it.
        assert!(!s.attend(Some(&t("p2", "y")), None, None) && !s.up(Some(&t("p2", "y"))));
        for id in ["a1", "a2"] { assert!(!s.attend(Some(&t(id, "a")), None, None) && s.up(Some(&t(id, "a")))); }
        // A song from the queue in between shows its own case, then the album is back.
        assert!(!s.attend(Some(&t("q", "other")), None, Some(&t("a3", "a"))) && s.up(Some(&t("q", "other"))));
        assert!(!s.attend(Some(&t("a3", "a")), None, None) && s.up(Some(&t("a3", "a"))));
        // A playlist arriving late goes behind it.
        s.wanted = Some("late".into());
        s.receive("late", vec![t("l1", "l"), t("l2", "m")]);
        assert_eq!((s.songs.len(), s.turned), (1, Some(0)));
        // Another album takes its place without losing the row.
        s.put_on(&c("b"));
        assert!(!s.attend(Some(&t("a3", "a")), None, None));
        assert!(!s.attend(Some(&t("b1", "elsewhere")), Some("u:b"), None) && s.up(Some(&t("b1", "elsewhere"))));
        assert!(s.attend(Some(&t("l2", "m")), None, None));
        s.take_off();
        s.follow(&t("l2", "m"));
        assert_eq!((s.songs.len(), s.front, s.turned), (2, 1, None));
    }

    #[test]
    fn a_new_playlist_replaces_the_records_only_if_it_has_some() {
        let t = |id: &str| Track { id: id.into(), ..Default::default() };
        let mut s = State { wanted: Some("one".into()), ..Default::default() };
        s.receive("other", vec![t("z")]);
        assert!(s.songs.is_empty());
        s.receive("one", vec![t("a")]);
        assert_eq!((s.source.as_str(), s.songs.len()), ("one", 1));
        s.wanted = Some("private".into());
        s.receive("private", vec![]);
        assert_eq!((s.source.as_str(), s.songs.len()), ("one", 1));
        assert!(s.wanted.is_none());
    }

    #[test]
    fn filters_pick_the_right_songs() {
        let t = |id: &str, by: &str, explicit: bool| Track { id: id.into(), artists: vec![by.into()], explicit, ..Default::default() };
        let all = [t("a", "X", false), t("b", "Y", true), t("c", "X", false), t("d", "Z", false)];
        let now = 100 * 86_400;
        let play = |id: &str, days: i64| Play { id: id.into(), at: now - days * 86_400, ..Default::default() };
        let plays = [play("c", 50), play("c", 45), play("b", 2), play("gone", 1)];
        let got = |f: Filter| sift(&all, &f, &plays, now).iter().map(|t| t.id.clone()).collect::<String>();
        assert_eq!(got(Filter::All), "abcd");
        assert_eq!(got(Filter::MostPlayed), "cb");
        assert_eq!(got(Filter::Unheard), "acd");
        assert_eq!(got(Filter::Artist("X".into())), "ac");
        assert_eq!(got(Filter::Clean), "acd");

        let mut s = State::default();
        s.fill(all.to_vec());
        assert!(s.choose(Filter::Artist("X".into()), &plays, Some(&t("c", "X", false))));
        assert_eq!((s.songs.len(), s.front), (2, 1));
        assert!(!s.choose(Filter::Artist("nobody".into()), &plays, None));
        assert_eq!(s.songs.len(), 2);
        assert!(s.choose(Filter::All, &plays, None));
        assert_eq!(s.songs.len(), 4);
    }

    #[test]
    fn flipping_stays_in_the_row() {
        let mut s = State::default();
        s.flip(3);
        assert_eq!(s.front, 0);
        s.fill(vec![Track::default(); 900]);
        assert_eq!(s.songs.len(), CAPACITY);
        s.flip(-1);
        assert_eq!(s.front, 0);
        s.flip(10_000);
        assert_eq!(s.front, CAPACITY - 1);
    }
}

//! Your listening: totals, favorites, when you listen and what you played.
use crate::app::App;
use crate::icons as ic;
use crate::model::*;
use crate::store::Play;
use crate::theme::{self, alpha, f, fb, mix, TEXT};
use crate::ui::kit::{self, tone, tone_lit, tone_line, MUTED};
use chrono::{Datelike, Days, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use eframe::egui::{self, pos2, vec2, Align2, Id, Pos2, Rect, Sense, Stroke, Ui};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

const ROW: f32 = 52.0;
const GAP: f32 = 14.0;
const FIRST_ROWS: usize = 40;
const MORE_ROWS: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Range { Week, Month, Year, All }
impl Range {
    const EACH: [(Range, &'static str); 4] = [(Range::Week, "7 days"), (Range::Month, "30 days"), (Range::Year, "This year"), (Range::All, "All time")];
    /// Days covered, for ranges that have an equally long one before them.
    fn days(self) -> Option<u64> { match self { Range::Week => Some(7), Range::Month => Some(30), _ => None } }
    /// First day covered; `None` means from the beginning.
    fn start(self, today: NaiveDate) -> Option<NaiveDate> {
        match self {
            Range::Year => NaiveDate::from_ymd_opt(today.year(), 1, 1),
            Range::All => None,
            _ => self.days().map(|n| today - Days::new(n - 1)),
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Total { plays: u32, ms: u64 }
impl Total { fn add(&mut self, p: &Play) { self.plays += 1; self.ms += p.ms as u64; } }

/// A song or artist with its total. `track` is a recent play that stands for it.
struct Rank { track: Track, total: Total }

struct Bar { short: String, long: String, total: Total }

enum Line { Day(String, Total), Song { play: usize, time: String } }

struct Report {
    total: Total,
    before: Option<Total>,
    songs: usize,
    artists: usize,
    streak: u32,
    top_songs: Vec<Rank>,
    top_artists: Vec<Rank>,
    over_time: (&'static str, Vec<Bar>),
    hours: Vec<Bar>,
    /// Newest first.
    log: Vec<Line>,
}

/// Days in a row with a play, ending today, or yesterday if today has none yet.
fn streak(days: &BTreeSet<NaiveDate>, today: NaiveDate) -> u32 {
    let mut day = if days.contains(&today) { today } else { today - Days::new(1) };
    let mut n = 0;
    while days.contains(&day) { n += 1; day = day - Days::new(1); }
    n
}

/// Empty bars covering `from..=to`: days, then weeks, then months as the span grows.
/// Each comes with the first day it covers.
fn buckets(from: NaiveDate, to: NaiveDate) -> (&'static str, Vec<(NaiveDate, Bar)>) {
    let span = (to - from).num_days();
    let bar = |short: String, long: String| Bar { short, long, total: Total::default() };
    let mut out = Vec::new();
    if span <= 31 {
        let mut d = from;
        while d <= to {
            let short = if span <= 7 { d.format("%a").to_string() } else { d.format("%b %-d").to_string() };
            out.push((d, bar(short, d.format("%A, %b %-d").to_string())));
            d = d + Days::new(1);
        }
        ("By day", out)
    } else if span <= 190 {
        let mut d = from - Days::new(from.weekday().num_days_from_monday() as u64);
        while d <= to {
            out.push((d, bar(d.format("%b %-d").to_string(), format!("Week of {}", d.format("%b %-d")))));
            d = d + Days::new(7);
        }
        ("By week", out)
    } else {
        let (mut y, mut m) = (from.year(), from.month());
        while let Some(d) = NaiveDate::from_ymd_opt(y, m, 1).filter(|d| *d <= to) {
            out.push((d, bar(d.format("%b").to_string(), d.format("%B %Y").to_string())));
            (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
        }
        ("By month", out)
    }
}

fn day_name(d: NaiveDate, today: NaiveDate) -> String {
    if d == today { "Today".into() }
    else if d == today - Days::new(1) { "Yesterday".into() }
    else if d.year() == today.year() { d.format("%A, %B %-d").to_string() }
    else { d.format("%A, %B %-d, %Y").to_string() }
}

fn hour_name(h: u32) -> String {
    format!("{} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" })
}

fn ranked(map: HashMap<&str, (usize, Total)>, plays: &[Play], most: usize) -> Vec<Rank> {
    let mut v: Vec<_> = map.into_iter().collect();
    v.sort_by(|a, b| b.1.1.plays.cmp(&a.1.1.plays).then(b.1.1.ms.cmp(&a.1.1.ms)).then(a.0.cmp(b.0)));
    v.into_iter().take(most).map(|(_, (i, total))| Rank { track: plays[i].track(), total }).collect()
}

/// Everything the page shows for `range`. `local` turns a play's time into the user's clock.
fn report(plays: &[Play], range: Range, today: NaiveDate, local: impl Fn(i64) -> NaiveDateTime) -> Report {
    let when: Vec<NaiveDateTime> = plays.iter().map(|p| local(p.at)).collect();
    let start = range.start(today);
    let inside: Vec<usize> = (0..plays.len()).filter(|&i| start.is_none_or(|s| when[i].date() >= s)).collect();

    let before = range.days().zip(start).map(|(n, s)| {
        let from = s - Days::new(n);
        let mut t = Total::default();
        for (p, w) in plays.iter().zip(&when) { if w.date() >= from && w.date() < s { t.add(p); } }
        t
    }).filter(|t| t.plays > 0);

    let mut total = Total::default();
    let mut songs: HashMap<&str, (usize, Total)> = HashMap::new();
    let mut artists: HashMap<&str, (usize, Total)> = HashMap::new();
    let mut hours: Vec<Bar> = (0..24).map(|h| Bar { short: hour_name(h), long: format!("{} – {}", hour_name(h), hour_name((h + 1) % 24)), total: Total::default() }).collect();
    let from = start.or_else(|| when.iter().map(|w| w.date()).min()).unwrap_or(today);
    let (title, mut bars) = buckets(from, today.max(from));
    for &i in &inside {
        let p = &plays[i];
        total.add(p);
        let s = songs.entry(&p.id).or_insert((i, Total::default()));
        s.0 = i;
        s.1.add(p);
        if !p.artist.is_empty() { artists.entry(&p.artist).or_insert((i, Total::default())).1.add(p); }
        hours[when[i].hour() as usize].total.add(p);
        let n = bars.partition_point(|b| b.0 <= when[i].date());
        if n > 0 { bars[n - 1].1.total.add(p); }
    }
    // An artist is shown with the cover of their most played song.
    let mut best: HashMap<&str, (u32, usize)> = HashMap::new();
    for (i, t) in songs.values() {
        let b = best.entry(&plays[*i].artist).or_insert((0, *i));
        if t.plays > b.0 { *b = (t.plays, *i); }
    }
    for (name, a) in &mut artists { if let Some(b) = best.get(name) { a.0 = b.1; } }

    let mut log = Vec::with_capacity(inside.len() + 32);
    let mut order = inside.clone();
    order.sort_by_key(|&i| std::cmp::Reverse(plays[i].at));
    for day in order.chunk_by(|&a, &b| when[a].date() == when[b].date()) {
        let mut t = Total::default();
        for &i in day { t.add(&plays[i]); }
        log.push(Line::Day(day_name(when[day[0]].date(), today), t));
        for &i in day { log.push(Line::Song { play: i, time: when[i].format("%-I:%M %p").to_string() }); }
    }
    let days = when.iter().map(|w| w.date()).collect();
    Report {
        total, before, songs: songs.len(), artists: artists.keys().collect::<HashSet<_>>().len(), streak: streak(&days, today),
        top_songs: ranked(songs, plays, 50), top_artists: ranked(artists, plays, 8),
        over_time: (title, bars.into_iter().map(|b| b.1).collect()), hours, log,
    }
}

fn listened(ms: u64) -> String {
    let m = ms / 60_000;
    if m >= 6000 { format!("{} h", m / 60) } else if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") }
}
fn count(n: u32) -> String { if n == 1 { "1 play".into() } else { format!("{n} plays") } }

/// "+12% vs the 7 days before"
fn change(now: u64, before: u64, days: u64) -> String {
    if before == 0 { return String::new(); }
    let pct = ((now as f64 / before as f64 - 1.0) * 100.0).round() as i64;
    if pct == 0 { format!("Same as {days} days before") } else { format!("{pct:+}% vs {days} days before") }
}

/// The report for this range, worked out again only when something changed.
fn current(app: &App, ui: &Ui, range: Range) -> Arc<Report> {
    let plays = app.plays();
    let today = Local::now().date_naive();
    let key = (plays.len(), plays.first().map_or(0, |p| p.at), plays.last().map_or(0, |p| p.at), range, today);
    type Saved = ((usize, i64, i64, Range, NaiveDate), Arc<Report>);
    let id = Id::unique("history-report");
    if let Some((k, r)) = ui.ctx().data(|d| d.get_temp::<Saved>(id)) && k == key { return r; }
    let local = |at: i64| Local.timestamp_opt(at, 0).earliest().map(|t| t.naive_local()).unwrap_or_default();
    let r = Arc::new(report(plays, range, today, local));
    ui.ctx().data_mut(|d| d.insert_temp::<Saved>(id, (key, r.clone())));
    r
}

fn tiles(ui: &mut Ui, at: Pos2, width: f32, range: Range, r: &Report) -> f32 {
    let vs = |now: u64, pick: fn(&Total) -> u64| r.before.as_ref().zip(range.days()).map(|(b, d)| change(now, pick(b), d)).unwrap_or_default();
    let average = if r.total.plays > 0 { format!("About {} a song", theme::mmss((r.total.ms / r.total.plays as u64) as u32)) } else { String::new() };
    let or = |a: String, b: String| if a.is_empty() { b } else { a };
    let list = [
        ("Time listened", listened(r.total.ms), or(vs(r.total.ms, |t| t.ms), average)),
        ("Plays", r.total.plays.to_string(), vs(r.total.plays as u64, |t| t.plays as u64)),
        ("Different songs", r.songs.to_string(), String::new()),
        ("Artists", r.artists.to_string(), String::new()),
        ("Day streak", r.streak.to_string(), if r.streak > 0 { "Days in a row".into() } else { "Play something to start one".into() }),
    ];
    let cols = if width >= 860.0 { 5 } else if width >= 500.0 { 3 } else { 2 };
    let h = 94.0;
    let rows = list.len().div_ceil(cols);
    for (i, (label, value, note)) in list.iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        // The last row spreads out to fill the width.
        let in_row = if row + 1 == rows { list.len() - row * cols } else { cols };
        let w = (width - GAP * (in_row as f32 - 1.0)) / in_row as f32;
        let r = Rect::from_min_size(at + vec2(col as f32 * (w + GAP), row as f32 * (h + GAP)), vec2(w, h));
        kit::neon(ui, r, 14.0);
        let (x, room) = (r.min.x + 14.0, w - 24.0);
        theme::clip_text(ui, pos2(x, r.min.y + 19.0), Align2::LEFT_CENTER, label, f(12.5), MUTED, room);
        theme::clip_text(ui, pos2(x, r.min.y + 47.0), Align2::LEFT_CENTER, value, fb(if w < 170.0 { 20.0 } else { 25.0 }), TEXT, room);
        theme::clip_text(ui, pos2(x, r.min.y + 74.0), Align2::LEFT_CENTER, note, f(11.0), tone_lit(), room);
    }
    rows as f32 * (h + GAP) - GAP
}

/// Bars of listening time in a card. Pointing at one tells you about it.
fn chart(ui: &mut Ui, id: &str, r: Rect, title: &str, bars: &[Bar]) {
    kit::neon(ui, r, 14.0);
    if bars.is_empty() { return; }
    let plot = Rect::from_min_max(pos2(r.min.x + 16.0, r.min.y + 66.0), pos2(r.max.x - 16.0, r.max.y - 30.0));
    let resp = ui.interact(plot.expand2(vec2(0.0, 10.0)), ui.scope_id().with(id), Sense::hover());
    let step = plot.width() / bars.len() as f32;
    let over = resp.hover_pos().map(|p| (((p.x - plot.min.x) / step).max(0.0) as usize).min(bars.len() - 1));
    let most = bars.iter().map(|b| b.total.ms).max().unwrap_or(0).max(1);
    let peak = bars.iter().position(|b| b.total.ms == most);
    theme::clip_text(ui, pos2(r.min.x + 16.0, r.min.y + 21.0), Align2::LEFT_CENTER, title, fb(15.0), TEXT, r.width() - 32.0);
    let told = over.or(peak);
    let line = told.map_or(String::new(), |i| {
        let b = &bars[i];
        format!("{}{}: {}, {}", if over.is_none() { "Most: " } else { "" }, b.long, listened(b.total.ms), count(b.total.plays))
    });
    theme::clip_text(ui, pos2(r.min.x + 16.0, r.min.y + 43.0), Align2::LEFT_CENTER, &line, f(12.5), if over.is_some() { TEXT } else { MUTED }, r.width() - 32.0);

    let p = ui.painter();
    p.line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0, tone_line()));
    let w = (step * 0.68).clamp(1.5, 46.0);
    // Name as many bars as fit.
    let widest = bars.iter().map(|b| p.layout_no_wrap(b.short.clone(), f(11.0), MUTED).size().x).fold(0.0, f32::max);
    let every = (((widest + 10.0) / step).ceil() as usize).max(1);
    for (i, b) in bars.iter().enumerate() {
        let x = plot.min.x + step * (i as f32 + 0.5);
        let on = over == Some(i);
        if b.total.ms > 0 {
            let h = (b.total.ms as f32 / most as f32 * plot.height()).max(2.0);
            let bar = Rect::from_min_max(pos2(x - w / 2.0, plot.max.y - h), pos2(x + w / 2.0, plot.max.y));
            let round = (w / 2.0).min(4.0).min(h) as u8;
            let corners = egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 };
            p.rect_filled(bar, corners, if on { tone_lit() } else { mix(tone(), tone_lit(), 0.12) });
        }
        if i % every == 0 {
            let half = widest / 2.0;
            let tx = x.clamp(plot.min.x - 8.0 + half, plot.max.x + 8.0 - half);
            p.text(pos2(tx, r.max.y - 16.0), Align2::CENTER_CENTER, &b.short, f(11.0), if on { TEXT } else { MUTED });
        }
    }
}

fn top_songs(app: &mut App, ui: &mut Ui, at: Pos2, width: f32, r: &Report) -> f32 {
    kit::section(ui, Rect::from_min_size(at, vec2(width, 28.0)), "Top songs", false);
    let mut chosen = None;
    let shown = r.top_songs.len().min(8);
    for (i, s) in r.top_songs.iter().take(shown).enumerate() {
        let y = at.y + 38.0 + i as f32 * ROW;
        ui.painter().text(pos2(at.x + 12.0, y + 24.0), Align2::CENTER_CENTER, (i + 1).to_string(), fb(13.0), if i < 3 { tone_lit() } else { MUTED });
        let row = Rect::from_min_max(pos2(at.x + 28.0, y), pos2(at.x + width - 66.0, y + 48.0));
        if kit::track_row(app, ui, ("hist-song", i), row, &s.track) { chosen = Some(i); }
        ui.painter().text(pos2(at.x + width - 2.0, y + 24.0), Align2::RIGHT_CENTER, count(s.total.plays), f(12.5), MUTED);
    }
    if let Some(i) = chosen {
        let songs: Vec<Track> = r.top_songs.iter().map(|s| s.track.clone()).collect();
        app.play_list(&songs, i);
    }
    38.0 + shown as f32 * ROW
}

fn top_artists(app: &mut App, ui: &mut Ui, at: Pos2, width: f32, r: &Report) -> f32 {
    kit::section(ui, Rect::from_min_size(at, vec2(width, 28.0)), "Top artists", false);
    let most = r.top_artists.first().map_or(1, |a| a.total.plays).max(1) as f32;
    for (i, a) in r.top_artists.iter().enumerate() {
        let row = Rect::from_min_size(at + vec2(0.0, 38.0 + i as f32 * ROW), vec2(width, 48.0));
        if !ui.is_rect_visible(row) { continue; }
        let resp = ui.interact(row, ui.scope_id().with(("hist-artist", i)), Sense::click());
        if resp.hovered() { ui.painter().rect_filled(row, 10, alpha(tone(), 0.10)); }
        let name = a.track.artists.first().cloned().unwrap_or_default();
        let id = a.track.artist_ids.first().cloned();
        let own = app.library.iter().find(|c| c.kind == Kind::Artist && (id.as_ref() == Some(&c.id) || c.name == name)).and_then(|c| c.art_url.clone());
        kit::circle_art(app, ui, pos2(row.min.x + 26.0, row.center().y), 20.0, own.or_else(|| a.track.art_url.clone()).as_deref(), &name);
        let x = row.min.x + 58.0;
        let end = row.max.x - 8.0;
        let said = format!("{} · {}", count(a.total.plays), listened(a.total.ms));
        let used = ui.painter().text(pos2(end, row.min.y + 16.0), Align2::RIGHT_CENTER, said, f(12.0), MUTED);
        theme::clip_text(ui, pos2(x, row.min.y + 16.0), Align2::LEFT_CENTER, &name, fb(13.5), TEXT, used.min.x - x - 10.0);
        let line = Rect::from_min_max(pos2(x, row.min.y + 32.0), pos2(end, row.min.y + 37.0));
        ui.painter().rect_filled(line, 2, alpha(tone(), 0.16));
        ui.painter().rect_filled(Rect::from_min_size(line.min, vec2(line.width() * a.total.plays as f32 / most, 5.0)), 2, mix(tone(), tone_lit(), if resp.hovered() { 0.6 } else { 0.12 }));
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { app.open_artist(&a.track); }
    }
    38.0 + r.top_artists.len() as f32 * ROW
}

/// What was played, by day. Only the rows on screen are built.
fn log(app: &mut App, ui: &mut Ui, at: Pos2, width: f32, r: &Report, limit: &mut usize) -> f32 {
    kit::section(ui, Rect::from_min_size(at, vec2(width, 28.0)), "What you played", false);
    let top = at.y + 36.0;
    let shown = r.log.len().min(*limit);
    let clip = ui.clip_rect();
    let first = (((clip.min.y - top) / ROW).floor().max(0.0) as usize).min(shown);
    let last = (((clip.max.y - top) / ROW).ceil().max(0.0) as usize).min(shown);
    let mut chosen = None;
    for (n, line) in r.log.iter().enumerate().take(last).skip(first) {
        let y = top + n as f32 * ROW;
        match line {
            Line::Day(name, t) => {
                let mid = y + 30.0;
                let said = ui.painter().text(pos2(at.x + width - 2.0, mid), Align2::RIGHT_CENTER, format!("{} · {}", count(t.plays), listened(t.ms)), f(12.0), MUTED);
                theme::clip_text(ui, pos2(at.x, mid), Align2::LEFT_CENTER, name, fb(14.5), tone_lit(), said.min.x - at.x - 10.0);
                ui.painter().line_segment([pos2(at.x, y + 46.0), pos2(at.x + width, y + 46.0)], Stroke::new(1.0, tone_line()));
            }
            Line::Song { play, time } => {
                let Some(t) = app.plays().get(*play).map(Play::track) else { continue };
                ui.painter().text(pos2(at.x + 58.0, y + 24.0), Align2::RIGHT_CENTER, time, f(12.0), MUTED);
                if kit::track_row(app, ui, ("hist-log", n), Rect::from_min_max(pos2(at.x + 68.0, y), pos2(at.x + width, y + 48.0)), &t) { chosen = Some(t); }
            }
        }
    }
    if let Some(t) = chosen { app.play_list(&[t], 0); }
    let mut used = 36.0 + shown as f32 * ROW;
    if shown < r.log.len() {
        let b = Rect::from_center_size(pos2(at.x + width / 2.0, at.y + used + 26.0), vec2(150.0, 34.0));
        if kit::button(ui, "hist-more", b, "Show more", false).clicked() { *limit += MORE_ROWS; }
        used += 52.0;
    }
    used
}

fn empty(ui: &Ui, at: Pos2, width: f32, title: &str, line: &str) -> f32 {
    let r = Rect::from_min_size(at, vec2(width, 200.0));
    kit::neon(ui, r, 16.0);
    ui.painter().text(r.center() - vec2(0.0, 42.0), Align2::CENTER_CENTER, ic::CHART_BAR, theme::icon(ic::CHART_BAR, 40.0, false), tone_lit());
    theme::clip_text(ui, r.center() + vec2(0.0, 6.0), Align2::CENTER_CENTER, title, fb(17.0), TEXT, width - 24.0);
    theme::clip_text(ui, r.center() + vec2(0.0, 34.0), Align2::CENTER_CENTER, line, f(13.0), MUTED, width - 24.0);
    200.0
}

pub fn draw(app: &mut App, ui: &mut Ui, area: Rect) {
    let id = Id::unique("history-state");
    let (mut range, mut limit) = ui.ctx().data(|d| d.get_temp::<(Range, usize)>(id)).unwrap_or((Range::Month, FIRST_ROWS));
    let report = current(app, ui, range);
    kit::page(ui, area, "history", |ui, at, width| {
        theme::clip_text(ui, at + vec2(0.0, 22.0), Align2::LEFT_CENTER, "History", fb(26.0), TEXT, width);
        theme::clip_text(ui, at + vec2(0.0, 48.0), Align2::LEFT_CENTER, "Counts what plays while Afterglow is open.", f(12.5), MUTED, width);
        let mut y = 70.0;
        if app.plays().is_empty() { return y + empty(ui, at + vec2(0.0, y), width, "Nothing here yet", "Play some music and it will show up."); }
        let mut x = at.x;
        for (i, (r, label)) in Range::EACH.into_iter().enumerate() {
            let chip = kit::chip(ui, ("hist-range", i), pos2(x, at.y + y), label, range == r);
            x = chip.rect.max.x + if width < 380.0 { 4.0 } else { 8.0 };
            if chip.clicked() { (range, limit) = (r, FIRST_ROWS); }
        }
        y += 46.0;
        if report.total.plays == 0 { return y + empty(ui, at + vec2(0.0, y), width, "Nothing played in this time", "Pick a longer range above."); }
        y += tiles(ui, at + vec2(0.0, y), width, range, &report) + 26.0;

        if width >= 820.0 {
            let w = (width - 30.0) / 2.0;
            let a = top_songs(app, ui, at + vec2(0.0, y), w, &report);
            let b = top_artists(app, ui, at + vec2(w + 30.0, y), w, &report);
            y += a.max(b) + 22.0;
        } else {
            y += top_songs(app, ui, at + vec2(0.0, y), width, &report) + 22.0;
            y += top_artists(app, ui, at + vec2(0.0, y), width, &report) + 22.0;
        }

        kit::section(ui, Rect::from_min_size(at + vec2(0.0, y), vec2(width, 28.0)), "When you listen", false);
        y += 40.0;
        let (title, bars) = &report.over_time;
        let both = width >= 760.0;
        let w = if both { (width - GAP) / 2.0 } else { width };
        chart(ui, "hist-days", Rect::from_min_size(at + vec2(0.0, y), vec2(w, 230.0)), title, bars);
        let second = if both { vec2(w + GAP, y) } else { vec2(0.0, y + 230.0 + GAP) };
        chart(ui, "hist-hours", Rect::from_min_size(at + second, vec2(w, 230.0)), "By time of day", &report.hours);
        y = second.y + 230.0 + 26.0;
        y + log(app, ui, at + vec2(0.0, y), width, &report, &mut limit)
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, (range, limit)));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn date(s: &str) -> NaiveDate { s.parse().unwrap() }
    /// Plays at whole hours counted from 2026-03-01 00:00.
    fn play(hours: i64, id: &str, artist: &str) -> Play { Play { at: hours * 3600, id: id.into(), artist: artist.into(), ms: 60_000, ..Default::default() } }
    fn clock(at: i64) -> NaiveDateTime { date("2026-03-01").and_hms_opt(0, 0, 0).unwrap() + chrono::TimeDelta::seconds(at) }

    #[test]
    fn streaks() {
        let days: BTreeSet<_> = ["2026-03-01", "2026-03-02", "2026-03-04", "2026-03-05"].map(date).into();
        assert_eq!(streak(&days, date("2026-03-05")), 2);
        assert_eq!(streak(&days, date("2026-03-06")), 2, "today can still be played");
        assert_eq!(streak(&days, date("2026-03-07")), 0);
        assert_eq!(streak(&BTreeSet::new(), date("2026-03-07")), 0);
    }

    #[test]
    fn bars_cover_the_whole_span() {
        let n = |a, b| { let (t, v) = buckets(date(a), date(b)); (t, v.len(), v[0].0) };
        assert_eq!(n("2026-03-01", "2026-03-07"), ("By day", 7, date("2026-03-01")));
        assert_eq!(n("2026-03-01", "2026-03-01").1, 1);
        assert_eq!(n("2026-01-01", "2026-03-01"), ("By week", 9, date("2025-12-29")));
        assert_eq!(n("2025-11-20", "2026-12-27"), ("By month", 14, date("2025-11-01")));
    }

    #[test]
    fn reports_a_week() {
        let plays = [
            play(1, "old", "x"),                                   // Mar 1, the week before
            play(24 * 9 + 8, "a", "one"), play(24 * 9 + 9, "a", "one"), // Mar 10
            play(24 * 11 + 8, "b", "two"),                         // Mar 12, today
        ];
        let r = report(&plays, Range::Week, date("2026-03-12"), clock);
        assert_eq!(r.total, Total { plays: 3, ms: 180_000 });
        assert_eq!(r.before, Some(Total { plays: 1, ms: 60_000 }));
        assert_eq!((r.songs, r.artists, r.streak), (2, 2, 1));
        assert_eq!((r.top_songs[0].track.id.as_str(), r.top_songs[0].total.plays), ("a", 2));
        assert_eq!(r.hours[8].total.plays, 2);
        let days: Vec<u32> = r.over_time.1.iter().map(|b| b.total.plays).collect();
        assert_eq!(days, [0, 0, 0, 0, 2, 0, 1]);
        assert!(matches!(&r.log[0], Line::Day(d, _) if d == "Today"));
        assert!(matches!(&r.log[1], Line::Song { play: 3, time } if time == "8:00 AM"));
        assert_eq!(r.log.len(), 5);
    }

    #[test]
    fn wide_ranges_and_nothing_at_all() {
        let plays = [play(1, "old", "x"), play(24 * 300, "a", "one")];
        let r = report(&plays, Range::All, date("2026-12-27"), clock);
        assert_eq!((r.total.plays, r.over_time.0, r.before), (2, "By month", None));
        assert_eq!(r.over_time.1.iter().map(|b| b.total.plays).sum::<u32>(), 2);
        let r = report(&[], Range::All, date("2026-12-27"), clock);
        assert_eq!((r.total.plays, r.streak, r.log.len()), (0, 0, 0));
    }

    #[test]
    fn comparisons() {
        assert_eq!(change(112, 100, 7), "+12% vs 7 days before");
        assert_eq!(change(50, 100, 30), "-50% vs 30 days before");
        assert_eq!(change(5, 0, 7), "");
        assert_eq!((listened(59_000), listened(3_700_000)), ("0 min".into(), "1 h 1 min".into()));
    }
}

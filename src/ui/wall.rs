//! Shuffle mode: a tilted wall of floating cards with light streaming behind it and a glossy floor.
use crate::app::App;
use crate::gfx;
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, alpha, fb, f};
use crate::ui::kit::{tone, tone_lit};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, TextureId, Ui, pos2, vec2};
use std::collections::HashSet;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq)]
enum Kind { Big, Tall, Tile, Reshuffle }

/// (x, y, width, height) on the flat wall, which is 1160 x 760 and stands on the floor.
const SLOTS: [(f32, f32, f32, f32, Kind); 13] = [
    (0.0, 390.0, 280.0, 370.0, Kind::Big),
    (150.0, 4.0, 130.0, 140.0, Kind::Tile),
    (60.0, 160.0, 220.0, 212.0, Kind::Tile),
    (300.0, 24.0, 220.0, 350.0, Kind::Tall),
    (300.0, 392.0, 220.0, 368.0, Kind::Tall),
    (540.0, 34.0, 172.0, 340.0, Kind::Tall),
    (540.0, 392.0, 172.0, 172.0, Kind::Tile),
    (730.0, 34.0, 184.0, 340.0, Kind::Tall),
    (540.0, 582.0, 172.0, 178.0, Kind::Reshuffle),
    (730.0, 392.0, 184.0, 368.0, Kind::Tall),
    (932.0, 44.0, 172.0, 330.0, Kind::Tall),
    (932.0, 394.0, 112.0, 150.0, Kind::Tile),
    (932.0, 590.0, 228.0, 170.0, Kind::Tile),
];

/// Turn the wall by `turn` so its left side stands nearer, keeping the floor line almost level.
fn project(x: f32, y: f32, turn: f32) -> (f32, f32) {
    let (sin, cos) = turn.sin_cos();
    let (x, y) = (x - 580.0, y - 790.0);
    let k = 1700.0 / (1700.0 + x * sin);
    (x * cos * k, y * k)
}

/// Where the wall lands on screen.
#[derive(Clone, Copy)]
struct View { mid: f32, floor: f32, s: f32, turn: f32 }
impl View {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        let (px, py) = project(x, y, self.turn);
        pos2(self.mid + px * self.s, self.floor + py * self.s)
    }
    fn quad(&self, x: f32, y: f32, w: f32, h: f32) -> [Pos2; 4] {
        [self.p(x, y), self.p(x + w, y), self.p(x + w, y + h), self.p(x, y + h)]
    }
}

fn inside(q: &[Pos2; 4], p: Pos2) -> bool {
    if p.x < q[0].x || p.x > q[1].x { return false; }
    let t = (p.x - q[0].x) / (q[1].x - q[0].x).max(1.0);
    p.y >= q[0].lerp(q[1], t).y && p.y <= q[3].lerp(q[2], t).y
}

/// The part of a square cover that fills a `w` x `h` window without stretching.
fn crop(w: f32, h: f32) -> Rect {
    let (u, v) = if w < h { (w / h, 1.0) } else { (1.0, h / w) };
    Rect::from_center_size(pos2(0.5, 0.5), vec2(u, v))
}

fn flat(ui: &Ui, q: [Pos2; 4], top: Color32, bottom: Color32, radius: (f32, f32)) -> Vec<Pos2> {
    gfx::card(ui, TextureId::default(), q, top, bottom, false, Rect::from_min_max(Pos2::ZERO, Pos2::ZERO), radius)
}

/// A line of text lying along a tilted edge.
fn label(ui: &Ui, at: Pos2, angle: f32, text: &str, font: egui::FontId, color: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(job);
    ui.painter().add(egui::epaint::TextShape::new(at, galley, color).with_angle(angle));
}

/// Ribbons of light rushing in from the left, behind the wall.
fn streaks(app: &App, ui: &Ui, v: View, bass: f32, beat: f32) {
    let screen = ui.max_rect();
    let t = ui.ctx().input(|i| i.time) as f32;
    let hash = |n: f32| (n * 12.9898).sin().mul_add(43758.547, 0.0).rem_euclid(1.0);
    for i in 0..22 {
        let n = i as f32;
        let h = 30.0 + hash(n + 0.3) * 720.0;
        let from = screen.left() - 40.0;
        let to = v.p(120.0 + hash(n + 7.1) * 900.0, h).x;
        let col = app.colors[i % 3];
        let run = (t * (0.12 + hash(n + 2.2) * 0.2) + hash(n + 5.5)).fract();
        let points: Vec<Pos2> = (0..=36).map(|k| {
            let u = k as f32 / 36.0;
            let x = from + (to - from) * u;
            let wave = (u * (5.0 + hash(n) * 5.0) - t * 1.4 + n).sin() * (5.0 + bass * 16.0) * (1.0 - u * 0.6);
            pos2(x, v.p(580.0, h).y + wave)
        }).collect();
        for (k, w) in points.windows(2).enumerate() {
            let u = k as f32 / 36.0;
            // Brightest where a pulse is passing.
            let pulse = (1.0 - (u - run).abs() * 3.5).max(0.0);
            let a = (0.05 + pulse * (0.55 + beat * 0.45)) * (0.35 + hash(n + 9.0) * 0.65);
            let width = 1.0 + hash(n + 4.0) * 3.0;
            ui.painter().line_segment([w[0], w[1]], Stroke::new(width * 6.0, alpha(col, a * 0.09)));
            ui.painter().line_segment([w[0], w[1]], Stroke::new(width, alpha(col, a)));
        }
    }
}

pub fn draw(app: &mut App, ui: &mut Ui, area: Rect, bass: f32, beat: f32) {
    if app.juke.mix.is_empty() { reshuffle(app); show_ahead(app); }
    // Fit the projected wall into the space above the buttons.
    let turn = 0.36 * (1.0 - app.deck_flat);
    let corners = [(0.0, 0.0), (1160.0, 0.0), (0.0, 760.0), (1160.0, 760.0)].map(|(x, y)| project(x, y, turn));
    let (x0, x1) = corners.iter().fold((f32::MAX, f32::MIN), |a, c| (a.0.min(c.0), a.1.max(c.0)));
    let y0 = corners.iter().fold(f32::MAX, |a, c| a.min(c.1));
    let tall = -y0;
    let s = ((area.width() - 60.0) / (x1 - x0)).min((area.height() - 70.0) / tall).max(0.05);
    let v = View { mid: area.center().x - (x0 + x1) / 2.0 * s, floor: area.center().y + (tall * s - 40.0) / 2.0, s, turn };

    streaks(app, ui, v, bass, beat);

    let playing = app.pb.track.clone();
    let mut rest = app.juke.mix.iter().cloned();
    // Every card keeps its place until the next wall is dealt.
    let songs: Vec<Option<Track>> = SLOTS.iter().map(|slot| if slot.4 == Kind::Reshuffle { None } else { rest.next() }).collect();

    let asked = app.juke.asked.as_ref().filter(|(_, at)| at.elapsed().as_secs() < 6).map(|(id, _)| id.clone());
    let lit = asked.or_else(|| playing.as_ref().map(|p| p.id.clone()));

    let pointer = ui.ctx().pointer_hover_pos().filter(|_| app.drawer.is_none() && !app.palette.open);
    let age = app.juke.mixed_at.map_or(10.0, |t| t.elapsed().as_secs_f32());
    let time = ui.ctx().input(|i| i.time) as f32;

    // The floor: a lit edge and a soft reflection of the lower cards.
    let edge: Vec<Pos2> = (0..=20).map(|i| v.p(-60.0 + 1280.0 * i as f32 / 20.0, 778.0)).collect();
    for (w, a) in [(18.0, 0.05), (7.0, 0.12), (1.5, 0.7)] { ui.painter().add(Shape::line(edge.clone(), Stroke::new(w, alpha(app.colors[0], a)))); }

    let mut clicked = None;
    // The lit card goes on last, so its glow falls over the ones beside it.
    let is_lit = |i: usize| songs[i].as_ref().is_some_and(|t| lit.as_ref() == Some(&t.id));
    let mut order: Vec<usize> = (0..SLOTS.len()).collect();
    order.sort_by_key(|&i| is_lit(i));
    let dim = ui.ctx().animate_bool_with_time(egui::Id::unique("wall-dim"), (0..SLOTS.len()).any(is_lit), 0.3);
    for i in order {
        let (x, y, w, h, kind) = SLOTS[i];
        let song = songs[i].as_ref();
        if song.is_none() && kind != Kind::Reshuffle { continue; }
        // Cards fly in one after another after a shuffle, then drift.
        let k = ((age - i as f32 * 0.045) / 0.45).clamp(0.0, 1.0);
        let k = 1.0 - (1.0 - k).powi(3);
        if k <= 0.0 { continue; }
        let drift = (time * 0.9 + i as f32 * 1.7).sin() * 3.0;
        let rest_q = v.quad(x, y, w, h);
        let hover = pointer.is_some_and(|p| inside(&rest_q, p));
        let lift = ui.ctx().animate_bool(egui::Id::unique(("wall", i)), hover);
        let grow = 7.0 * lift - (1.0 - k) * w * 0.3;
        let y = y + drift + (1.0 - k) * 60.0;
        let q = v.quad(x - grow, y - grow, w + grow * 2.0, h + grow * 2.0);
        let px = |d: f32| d * s;
        let radius = |ww: f32, hh: f32, r: f32| (r / ww, r / hh);
        let big_card = kind == Kind::Big;
        // The playing card is lit where it stands; a card just clicked, at once.
        let on = ui.ctx().animate_bool_with_time(egui::Id::unique(("wall-on", i)), is_lit(i), 0.3);
        let col = app.colors[i % 3];

        if y + h > 700.0 {
            let floor = v.p(x, 778.0).y;
            let mirror = |p: Pos2| pos2(p.x, floor + (floor - p.y) * 0.34);
            let m = [mirror(q[3]), mirror(q[2]), pos2(q[2].x, floor + (floor - q[2].y) * 0.34 + px(120.0)), pos2(q[3].x, floor + (floor - q[3].y) * 0.34 + px(120.0))];
            flat(ui, m, alpha(col, 0.20 * k), Color32::TRANSPARENT, radius(w, 120.0, 14.0));
        }
        // Light spilling around the edges.
        for (spread, a) in [(20.0, 0.045), (11.0, 0.08), (4.0, 0.22)] {
            let g = v.quad(x - grow - spread, y - grow - spread, w + (grow + spread) * 2.0, h + (grow + spread) * 2.0);
            let boost = 1.0 + lift.max(on * (2.0 + beat * 0.9));
            let spread = spread * (1.0 + on * 0.6);
            let col = theme::mix(col, tone_lit(), on);
            flat(ui, g, alpha(col, a * boost * k), alpha(col, a * boost * k), radius(w + spread * 2.0, h + spread * 2.0, 18.0 + spread));
        }
        // The slab's thickness shows along its left side.
        let side = v.quad(x - grow - 9.0, y - grow + 5.0, w + grow * 2.0, h + grow * 2.0);
        flat(ui, side, theme::mix(col, Color32::BLACK, 0.55), theme::mix(col, Color32::BLACK, 0.8), radius(w, h, 18.0));
        let outline = flat(ui, q, theme::mix(Color32::from_rgb(52, 50, 66), tone_lit(), on), theme::mix(Color32::from_rgb(17, 16, 24), theme::mix(tone_lit(), tone(), 0.35), on), radius(w, h, 18.0));
        ui.painter().add(Shape::closed_line(outline.clone(), Stroke::new(1.2, Color32::from_white_alpha(55 + (lift * 90.0) as u8))));
        if on > 0.0 { ui.painter().add(Shape::closed_line(outline, Stroke::new(px(3.0).max(1.6), alpha(theme::mix(tone_lit(), Color32::WHITE, 0.6), on)))); }

        let Some(t) = song else {
            let inner = v.quad(x + 12.0, y + 12.0, w - 24.0, h - 24.0);
            flat(ui, inner, theme::mix(app.colors[1], Color32::WHITE, lift * 0.2), app.colors[0], radius(w - 24.0, h - 24.0, 12.0));
            let c = v.p(x + w / 2.0, y + h / 2.0 - 10.0);
            ui.painter().text(c, Align2::CENTER_CENTER, ic::SHUFFLE, fb(px(58.0).max(1.0)), Color32::WHITE);
            ui.painter().text(v.p(x + w / 2.0, y + h / 2.0 + 44.0), Align2::CENTER_CENTER, "Shuffle again", fb(px(18.0).max(1.0)), Color32::WHITE);
            if hover && ui.ctx().input(|i| i.pointer.primary_clicked()) { clicked = Some(i); }
            continue;
        };

        let (ix, iy, iw, ih) = (x + 10.0, y + 10.0, w - 20.0, h - 20.0);
        let art = v.quad(ix, iy, iw, ih);
        if let Some(tex) = app.cover(ui.ctx(), t.art_url.as_deref()) {
            let tint = Color32::from_gray((225.0 - 50.0 * dim + lift.max(on) * (30.0 + 50.0 * dim)) as u8);
            gfx::card(ui, tex, art, tint, tint, false, crop(iw, ih), radius(iw, ih, 12.0));
        }
        if matches!(kind, Kind::Big | Kind::Tall) {
            let shade = v.quad(ix, iy + ih * 0.5, iw, ih * 0.5);
            flat(ui, shade, Color32::TRANSPARENT, Color32::from_black_alpha(245), radius(iw, ih * 0.5, 12.0));
            let angle = (art[2] - art[3]).angle();
            let room = (v.p(ix + iw - 14.0, iy).x - v.p(ix + 14.0, iy).x).max(10.0);
            let big = if big_card { 1.3 } else { 1.0 };
            label(ui, v.p(ix + 14.0, iy + ih - 60.0 * big), angle, &t.name, fb(px(20.0 * big).max(1.0)), Color32::WHITE, room);
            label(ui, v.p(ix + 14.0, iy + ih - 33.0 * big), angle, &t.artist_line(), f(px(14.0 * big).max(1.0)), Color32::from_white_alpha(160), room);
        }
        if hover {
            if ui.ctx().input(|i| i.pointer.primary_clicked()) { clicked = Some(i); }
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if kind == Kind::Tile {
                let at = v.p(x + w / 2.0, y + h);
                let g = ui.painter().layout_no_wrap(format!("{}  ·  {}", t.name, t.artist_line()), fb(12.5), Color32::WHITE);
                let r = Rect::from_center_size(at, g.size() + vec2(18.0, 10.0));
                ui.painter().rect_filled(r, 10, Color32::from_black_alpha(220));
                ui.painter().galley(r.min + vec2(9.0, 5.0), g, Color32::WHITE);
            }
        }
    }

    // Keep clicks on the wall from falling through.
    ui.interact(Rect::from_min_max(v.p(0.0, 0.0), v.p(1160.0, 760.0)), ui.scope_id().with("wallbg"), Sense::click());

    match clicked.map(|i| (SLOTS[i].4, songs[i].clone())) {
        Some((Kind::Reshuffle, _)) => { reshuffle(app); show_ahead(app); }
        // The one already playing opens on its own.
        Some((_, Some(t))) if playing.as_ref().is_some_and(|p| p.id == t.id) => { app.peek = true; app.juke.find_playing(); }
        Some((_, Some(t))) => play_from(app, &t),
        _ => {}
    }
}

/// Songs on one wall.
const PAGE: usize = SLOTS.len() - 1;

/// Deal a fresh order of the loaded playlist, using the chosen shuffle style.
pub fn reshuffle(app: &mut App) {
    let from = if app.juke.all.is_empty() { &app.juke.songs } else { &app.juke.all };
    app.juke.mix = app.store.shuffle_tracks(from);
    // The playing song leads its wall.
    if let Some(t) = app.pb.track.clone() {
        app.juke.mix.retain(|x| x.id != t.id);
        app.juke.mix.insert(0, t);
    }
    app.juke.mixed_at = Some(Instant::now());
    app.juke.off_course(false);
    app.juke.mix_played = app.pb.track.iter().map(|t| t.id.clone()).collect();
}

/// A new song is on. When every card of this wall has had its turn, deal the next one.
pub fn song_changed(app: &mut App) {
    let Some(p) = app.pb.track.as_ref().map(|t| t.id.clone()) else { return };
    // Songs skipped so fast that they were never seen playing have had their turn too.
    let j = &mut app.juke;
    pass(&j.course, &mut j.course_at, &mut j.mix_played, &p);
    match turn_page(&mut app.juke.mix, &mut app.juke.mix_played, &p) {
        Turn::Same => {}
        Turn::Next => app.juke.mixed_at = Some(Instant::now()),
        Turn::Over => reshuffle(app),
    }
    show_ahead(app);
}

/// Move along `course` to the song `now`, noting what was passed on the way as played.
fn pass(course: &[String], at: &mut usize, played: &mut HashSet<String>, now: &str) {
    if let Some(k) = course.iter().skip(*at).position(|x| x == now) {
        played.extend(course[*at..*at + k].iter().cloned());
        *at += k;
    } else if let Some(k) = course.iter().position(|x| x == now) { *at = k; }
}

/// Is the wall to choose the next song? Only while Spotify hasn't been given the wall's order, or
/// has come to the end of it. Songs added to the queue go first.
fn leads(app: &App) -> bool {
    let j = &app.juke;
    app.wall && !j.elsewhere && !j.mix.is_empty() && j.picks.is_empty()
        && (j.course.is_empty() || j.course_at + 1 >= j.course.len())
        && app.pb.track.as_ref().is_some_and(|p| j.mix.iter().any(|t| t.id == p.id))
}

/// The card after `now`: one of this wall that hasn't played, else the first of the next wall.
fn next_card<'a>(mix: &'a [Track], played: &HashSet<String>, now: &str) -> Option<&'a Track> {
    let page = PAGE.min(mix.len());
    mix[..page].iter().find(|t| t.id != now && !played.contains(&t.id)).or(mix.get(page))
}

/// Go on to the wall's next card. False if what's next isn't up to the wall.
pub fn next(app: &mut App) -> bool {
    if !leads(app) { return false; }
    let Some(now) = app.pb.track.as_ref().map(|t| t.id.clone()) else { return false };
    // Played out, with nothing behind it: deal again. The playing song leads that wall.
    if next_card(&app.juke.mix, &app.juke.mix_played, &now).is_none() { reshuffle(app); }
    let Some(t) = next_card(&app.juke.mix, &app.juke.mix_played, &now).cloned() else { return false };
    play_from(app, &t);
    true
}

/// While the wall leads, Next Up shows its cards and not the order Spotify had in mind.
pub fn ahead(app: &App) -> Option<Vec<Track>> {
    if !leads(app) { return None; }
    let now = app.pb.track.as_ref()?;
    let t = next_card(&app.juke.mix, &app.juke.mix_played, &now.id)?;
    let mut v = order_from(&app.juke.mix, &t.id, Some(&now.id), &app.juke.mix_played)?;
    v.retain(|x| x.id != now.id && !app.juke.mix_played.contains(&x.id));
    Some(v)
}
fn show_ahead(app: &mut App) { if let Some(q) = ahead(app) { app.queue = q; } }

/// Skip ahead to a song that is coming up. False if it isn't one of the wall's.
pub fn jump(app: &mut App, t: &Track) -> bool {
    if !app.wall || app.juke.elsewhere || !app.juke.picks.is_empty() || !app.juke.mix.iter().any(|x| x.id == t.id) { return false; }
    let ids: Vec<String> = app.queue.iter().take_while(|x| x.id != t.id).map(|x| x.id.clone()).collect();
    app.juke.mix_played.extend(ids);
    play_from(app, t);
    true
}

#[derive(PartialEq, Debug)]
enum Turn { Same, Next, Over }

/// Note that `now` is playing. Once the wall is played out, bring the songs that follow to the
/// front of `mix`, or report that there are none left.
fn turn_page(mix: &mut [Track], played: &mut HashSet<String>, now: &str) -> Turn {
    if mix.is_empty() { return Turn::Same; }
    let page = PAGE.min(mix.len());
    let done = mix[..page].iter().all(|t| played.contains(&t.id));
    let again = played.contains(now);
    played.insert(now.into());
    if !done || (again && mix.len() > page && mix[..page].iter().any(|t| t.id == now)) { return Turn::Same; }
    if mix.len() <= page { return Turn::Over; }
    let at = mix.iter().position(|t| t.id == now).filter(|i| *i >= page).unwrap_or(page);
    mix.rotate_left(at);
    *played = [now.to_string()].into();
    Turn::Next
}

/// Play a card, then the rest of the wall, then what comes after it. Nothing on the wall moves.
fn play_from(app: &mut App, t: &Track) {
    let heard = app.pb.track.as_ref().map(|p| p.id.as_str());
    let Some(order) = order_from(&app.juke.mix, &t.id, heard, &app.juke.mix_played) else { return };
    let order: Vec<Track> = order.into_iter().take(400).collect();
    let uris = order.iter().map(|t| t.uri.clone()).collect();
    app.juke.asked = Some((t.id.clone(), Instant::now()));
    // The order is already shuffled; Spotify mustn't shuffle it again.
    if app.pb.shuffle { app.send(Cmd::Shuffle(false)); }
    app.juke.off_course(false);
    app.juke.course = order.iter().map(|t| t.id.clone()).collect();
    app.set_lineup(order);
    app.send(Cmd::PlayUris { uris, start: 0 });
}

/// The order to play `mix` in from the card `id`: the wall's unplayed cards first, the played ones
/// and the one it takes over from (`old`) last.
fn order_from(mix: &[Track], id: &str, old: Option<&str>, played: &HashSet<String>) -> Option<Vec<Track>> {
    let i = mix.iter().position(|x| x.id == id)?;
    let page = PAGE.min(mix.len()).max(i + 1);
    let heard = |x: &&Track| played.contains(&x.id) || old == Some(x.id.as_str());
    let wall = || mix[i + 1..page].iter().chain(&mix[..i]);
    Some(std::iter::once(&mix[i]).chain(wall().filter(|x| !heard(x))).chain(&mix[page..]).chain(wall().filter(heard)).cloned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_clicked_card_leads_the_rest_of_the_wall() {
        let mix = ["a", "b", "c", "d", "e"].map(|id| Track { id: id.into(), ..Default::default() });
        let order = |id: &str, old: Option<&str>, played: &[&str]| {
            let played = played.iter().map(|s| s.to_string()).collect();
            order_from(&mix, id, old, &played).map(|v| v.iter().map(|t| t.id.clone()).collect::<String>())
        };
        assert_eq!(order("c", Some("a"), &["a"]).unwrap(), "cdeba");
        assert_eq!(order("b", Some("d"), &["a", "d"]).unwrap(), "bceda");
        assert_eq!(order("b", None, &[]).unwrap(), "bcdea");
        assert!(order("z", None, &[]).is_none());
    }

    #[test]
    fn skipping_past_the_wall_deals_the_next_one() {
        let t = |i: usize| Track { id: format!("s{i:02}"), ..Default::default() };
        let mut mix: Vec<Track> = (0..30).map(t).collect();
        let course: Vec<String> = mix.iter().map(|t| t.id.clone()).collect();
        // Only some of the songs are ever seen playing.
        let (mut at, mut played) = (0, HashSet::new());
        for i in [0, 4, PAGE - 1] {
            pass(&course, &mut at, &mut played, &t(i).id);
            assert_eq!(turn_page(&mut mix, &mut played, &t(i).id), Turn::Same, "{i}");
        }
        pass(&course, &mut at, &mut played, &t(PAGE + 2).id);
        assert_eq!(turn_page(&mut mix, &mut played, &t(PAGE + 2).id), Turn::Next);
        assert_eq!(mix[0].id, t(PAGE + 2).id);
        // Going back doesn't count as skipping.
        pass(&course, &mut at, &mut played, &t(3).id);
        assert_eq!((at, played.len()), (3, 1));
        // Nothing in Spotify's hands yet: the wall's own cards come first, then the next wall's.
        let mut played: HashSet<String> = [mix[0].id.clone()].into();
        for i in 1..=PAGE {
            let n = next_card(&mix, &played, &mix[i - 1].id).unwrap().id.clone();
            assert_eq!(n, mix[i].id);
            played.insert(n);
        }
        assert!(next_card(&mix[..3], &mix[..3].iter().map(|t| t.id.clone()).collect(), &mix[2].id).is_none());
    }

    #[test]
    fn a_wall_that_has_been_played_out_is_dealt_anew() {
        let t = |i: usize| Track { id: format!("s{i:02}"), ..Default::default() };
        let mut mix: Vec<Track> = (0..30).map(t).collect();
        let mut played = HashSet::new();
        for i in 0..PAGE { assert_eq!(turn_page(&mut mix, &mut played, &t(i).id), Turn::Same, "{i}"); }
        // The next song isn't on this wall: it leads the next one.
        assert_eq!(turn_page(&mut mix, &mut played, &t(PAGE).id), Turn::Next);
        assert_eq!(mix[0].id, t(PAGE).id);
        assert_eq!(mix.len(), 30);
        // A song from elsewhere doesn't disturb a wall with cards still to play.
        assert_eq!(turn_page(&mut mix, &mut played, "stranger"), Turn::Same);
        // A short playlist starts over with a new shuffle.
        let mut few: Vec<Track> = (0..3).map(t).collect();
        let mut played = HashSet::new();
        for i in 0..3 { assert_eq!(turn_page(&mut few, &mut played, &t(i).id), Turn::Same); }
        assert_eq!(turn_page(&mut few, &mut played, &t(0).id), Turn::Over);
    }
}

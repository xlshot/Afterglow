//! Home: the jukebox front and centre with its controls, lyrics and what's next beside it.
use crate::app::App;
use crate::audio::Analysis;
use crate::icons as ic;
use crate::theme::{self, f, fb, TEXT};
use crate::ui::kit::{self, tone, MUTED};
use crate::ui::shell::TOP;
use crate::ui::{deck, jukebox, lyrics};
use eframe::egui::{self, pos2, vec2, Align2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder};


/// The column of cards on the right of `area` (the whole height beside the sidebar), if they fit.
pub fn columns(area: Rect) -> Option<Rect> {
    if area.width() < 900.0 || area.height() < 600.0 { return None; }
    let side = (area.width() * 0.32).clamp(310.0, 400.0);
    Some(Rect::from_min_max(pos2(area.max.x - side - 10.0, area.min.y + TOP + 4.0), area.max - vec2(8.0, 6.0)))
}

/// The same column where it is right now, on its way out of view or back.
pub fn column(app: &App, area: Rect) -> Option<Rect> {
    columns(area).map(|c| c.translate(vec2((area.max.x + 14.0 - c.min.x) * app.side_slide, 0.0)))
}

/// A tab on the column's edge that slides one card away and brings it back. True when clicked.
fn side_tab(ui: &mut Ui, right: f32, y: f32, icon: &str, hidden: bool, name: &str, key: &str) -> bool {
    let r = Rect::from_min_size(pos2(right - TAB.x, y), TAB);
    let resp = ui.interact(r.expand2(vec2(3.0, 3.0)), ui.scope_id().with(("side-tab", name)), Sense::click());
    let hot = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    let shape = egui::CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 };
    ui.painter().rect(r, shape, theme::mix(kit::PANEL, tone(), 0.12 + 0.35 * hot), Stroke::new(1.2, theme::mix(kit::tone_edge(), kit::tone_lit(), hot)), StrokeKind::Inside);
    let arrow = if hidden { ic::CARET_LEFT } else { ic::CARET_RIGHT };
    for (dy, glyph) in [(-14.0, icon), (14.0, arrow)] {
        ui.painter().text(r.center() + vec2(0.0, dy), Align2::CENTER_CENTER, glyph, theme::icon(glyph, 14.0, false), theme::mix(MUTED, TEXT, 0.4 + 0.6 * hot));
    }
    let tip = format!("{} {name} ({key})", if hidden { "Show" } else { "Hide" });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}
const TAB: egui::Vec2 = vec2(22.0, 72.0);

pub fn draw(app: &mut App, ui: &mut Ui, area: Rect, audio: &Analysis) {
    let Some(column) = column(app, ui.max_rect()) else { return stacked(app, ui, area, audio) };
    let middle = Rect::from_min_max(area.min, pos2(column.min.x.min(area.max.x), area.max.y - deck::HEIGHT));
    if app.lyrics_big {
        lyrics_card(app, ui, middle.shrink2(vec2(16.0, 6.0)), audio, true);
    } else {
        // The records run on behind the cards, so nothing jumps when one slides; with a card away
        // they reach the window's edge.
        let covered = column.max.x - 10.0;
        let open = covered + (area.max.x - covered).max(0.0) * app.card_slide[0].max(app.card_slide[1]);
        machine(app, ui, middle, open, audio);
    }
    let from = super::lean::mark(ui);
    // Each card slides out of its own spot, tab and all; the other stays as it is.
    let [lyrics, next] = app.card_slide.map(|s| ((s - app.side_slide) / (1.0 - app.side_slide).max(0.001)).clamp(0.0, 1.0));
    let away = area.max.x + 14.0 - column.min.x;
    let split = column.min.y + (column.height() * 0.58).round();
    if app.card_slide[0] < 1.0 && !app.lyrics_big {
        lyrics_card(app, ui, Rect::from_min_max(column.min, pos2(column.max.x, split - 6.0)).translate(vec2(away * lyrics, 0.0)), audio, false);
    }
    if app.card_slide[1] < 1.0 {
        next_card(app, ui, Rect::from_min_max(pos2(column.min.x, split + 2.0), column.max).translate(vec2(away * next, 0.0)));
    }
    let right = |s: f32| (column.min.x + away * s).min(area.max.x) + 1.0;
    let gone = app.side_gone();
    // Clear of the player below.
    let low = (split + 10.0).min(area.max.y - deck::HEIGHT - TAB.y - 4.0);
    let high = (column.min.y + column.height() * 0.24).min(low - TAB.y - 10.0);
    if side_tab(ui, right(lyrics), high, ic::MICROPHONE_STAGE, gone[0], "lyrics", "H: both") { app.toggle_lyrics_card(); }
    if side_tab(ui, right(next), low, ic::QUEUE, gone[1], "Next Up", "Q") { app.toggle_next_card(); }
    let lean = super::lean::Lean::new(column, false, 1.0 - app.deck_flat);
    super::lean::apply(ui, from, &lean);
    if app.drawer.is_none() { app.leans.push((lean, 24.0)); }
}

/// Narrow or short windows: everything in one scrolling column.
fn stacked(app: &mut App, ui: &mut Ui, area: Rect, audio: &Analysis) {
    kit::page(ui, area, "home", |ui, at, width| {
        let h = area.height().clamp(260.0, 440.0);
        machine(app, ui, Rect::from_min_size(at, vec2(width, h)), 0.0, audio);
        let mut y = at.y + h;
        lyrics_card(app, ui, Rect::from_min_size(pos2(at.x, y), vec2(width, 340.0)), audio, false);
        y += 352.0;
        next_card(app, ui, Rect::from_min_size(pos2(at.x, y), vec2(width, 320.0)));
        y + 320.0 - at.y
    });
}

fn machine(app: &mut App, ui: &mut Ui, stage: Rect, reach: f32, audio: &Analysis) {
    // Covers at the ends slip under the cards beside them.
    let clip = Rect::from_x_y_ranges(ui.clip_rect().min.x..=(stage.max.x + 16.0).max(reach), stage.y_range()).intersect(ui.clip_rect());
    let mut inner = ui.new_child(UiBuilder::new().max_rect(stage));
    inner.set_clip_rect(clip);
    // The panel's Flow / Pulse / React choice plays out behind the records.
    let mut back = ui.new_child(UiBuilder::new().max_rect(stage));
    back.set_clip_rect(clip);
    back.set_opacity(0.4);
    deck::waves(app, &mut back, stage, audio, app.store.visual % deck::WAVES.len());
    jukebox::draw(app, &mut inner, stage, audio);
}

/// Lyrics, with the live waveform along the foot.
fn lyrics_card(app: &mut App, ui: &mut Ui, r: Rect, audio: &Analysis, big: bool) {
    kit::neon(ui, r, 18.0);
    ui.interact(r, ui.scope_id().with(("lyrcard", big)), Sense::hover());
    let top = r.min.y + 12.0;
    let id = if big { "big" } else { "side" };
    ui.painter().text(pos2(r.min.x + 20.0, top + 16.0), Align2::LEFT_CENTER, "Lyrics", fb(16.0), TEXT);
    if r.width() > 300.0 && (big || app.lyrics_big || ui.ctx().content_rect().width() > 1100.0) {
        let (icon, tip) = if big { (ic::ARROWS_IN, "Back to the jukebox (Esc)") } else { (ic::ARROWS_OUT, "Open the lyrics out") };
        if theme::round_button(ui, (id, "grow"), pos2(r.max.x - 26.0, top + 16.0), 14.0, icon, false, None, tip).clicked() {
            app.lyrics_big = !app.lyrics_big;
        }
    }
    let wave = Rect::from_min_max(pos2(r.min.x + 18.0, r.max.y - 52.0), pos2(r.max.x - 18.0, r.max.y - 10.0));
    let inner = Rect::from_min_max(pos2(r.min.x + 18.0, top + 46.0), pos2(r.max.x - 18.0, wave.min.y - 6.0));
    lyrics::draw(app, ui, inner, if big { 30.0 } else { 18.0 });
    kit::bars(ui, wave, audio, tone());
}

/// The queue as a scrolling list; a click plays from there.
fn queue_rows(app: &mut App, ui: &mut Ui, area: Rect, id: &str) {
    if app.queue.is_empty() {
        ui.painter().text(area.center(), Align2::CENTER_CENTER, "Nothing lined up yet", f(14.0), MUTED);
        return;
    }
    let songs = app.queue.clone();
    let mut inner = ui.new_child(UiBuilder::new().max_rect(area));
    inner.set_clip_rect(area.intersect(ui.clip_rect()));
    let mut chosen = None;
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(&mut inner, |ui| {
        let top = ui.cursor().min;
        for (i, t) in songs.iter().enumerate() {
            let r = Rect::from_min_size(pos2(area.min.x, top.y + i as f32 * 52.0), vec2(area.width(), 48.0));
            if kit::track_row(app, ui, (id, i), r, t) { chosen = Some(i); }
        }
        ui.allocate_rect(Rect::from_min_size(top, vec2(area.width(), songs.len() as f32 * 52.0)), Sense::hover());
    });
    if let Some(i) = chosen { app.play_next_up(i); }
}

fn next_card(app: &mut App, ui: &mut Ui, r: Rect) {
    kit::neon(ui, r, 18.0);
    ui.painter().text(pos2(r.min.x + 20.0, r.min.y + 24.0), Align2::LEFT_CENTER, "Next Up", fb(16.0), TEXT);
    ui.painter().text(pos2(r.max.x - 62.0, r.min.y + 24.0), Align2::RIGHT_CENTER, "Autoplay", f(12.5), MUTED);
    let flip = pos2(r.max.x - 34.0, r.min.y + 24.0);
    if kit::toggle(ui, "autoplay", flip, app.store.autoplay) { app.store.autoplay = !app.store.autoplay; app.store.dirty = true; }
    ui.interact(Rect::from_center_size(flip, vec2(38.0, 22.0)), ui.scope_id().with("autotip"), Sense::hover()).on_hover_text("Keep going with your liked songs when the queue runs out");
    queue_rows(app, ui, Rect::from_min_max(pos2(r.min.x + 6.0, r.min.y + 46.0), pos2(r.max.x - 6.0, r.max.y - 6.0)), "next-up");
}

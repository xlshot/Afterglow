//! The frame around the pages: sidebar (or bottom bar when narrow), top bar and mini player.
use crate::app::{App, Drawer, Scene};
use crate::ui::{deck, home};
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, alpha, f, fb, TEXT};
use crate::ui::kit::{self, tone, tone_lit, tone_line, MUTED, tone_edge, PANEL};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, ViewportCommand};

const SIDE: f32 = 212.0;
/// Sidebar with icons only, and the least and most it can be with names.
const SIDE_ICONS: f32 = 78.0;
const SIDE_RANGE: (f32, f32) = (168.0, 380.0);
pub const TOP: f32 = 76.0;
const NAV_H: f32 = 58.0;
/// Middle of the search field and the round buttons.
const BAR_Y: f32 = 46.0;

pub fn narrow(full: Rect) -> bool { full.width() < 760.0 }

/// The sidebar's chosen width, kept sensible for this window.
pub fn side_target(app: &App, full: Rect) -> f32 { side_width(app.store.sidebar, full.width()) }
fn side_width(chosen: f32, window: f32) -> f32 {
    if chosen <= 0.0 { SIDE }
    else if chosen < 125.0 { SIDE_ICONS }
    else { chosen.clamp(SIDE_RANGE.0, SIDE_RANGE.1.min(window * 0.36).max(SIDE_RANGE.0)) }
}

/// How big things in the sidebar are drawn: they grow as it's pulled wider than usual, as far as
/// the window's height leaves room for the playlists. Moves in small steps so letters stay crisp.
fn side_scale(width: f32, height: f32) -> f32 {
    let grown = 1.0 + 0.6 * (width - SIDE) / (SIDE_RANGE.1 - SIDE);
    (grown.min(height / 480.0).clamp(1.0, 1.6) * 20.0).round() / 20.0
}

/// The sidebar's edge: drag to resize, all the way in for icons only; double-click to switch.
fn side_edge(app: &mut App, ui: &mut Ui, full: Rect) {
    let x = full.min.x + app.side_width;
    let r = Rect::from_min_max(pos2(x - 3.0, full.min.y + 20.0), pos2(x + 6.0, full.max.y - 20.0));
    let resp = ui.interact(r, ui.scope_id().with("side-edge"), Sense::click_and_drag());
    let hot = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered() || resp.dragged());
    let grip = Rect::from_center_size(pos2(x, full.center().y), vec2(3.0 + hot, 44.0 + 26.0 * hot));
    ui.painter().rect_filled(grip, 2, theme::mix(tone_edge(), tone_lit(), hot));
    if resp.dragged() && let Some(p) = resp.interact_pointer_pos() {
        app.store.sidebar = (p.x - full.min.x).max(1.0);
        app.store.dirty = true;
    }
    if resp.drag_stopped() { app.store.sidebar = side_target(app, full); }
    if resp.double_clicked() {
        app.store.sidebar = if side_target(app, full) == SIDE_ICONS { SIDE } else { SIDE_ICONS };
        app.store.dirty = true;
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    if !resp.dragged() { resp.on_hover_text_at_pointer("Drag to resize. Double-click for icons only"); }
}

/// Everything right of the sidebar, down to the window's edge (or the tabs when narrow).
pub fn beside(app: &App, full: Rect) -> Rect {
    if narrow(full) { Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - NAV_H)) }
    else { Rect::from_min_max(pos2(full.min.x + app.side_width + 6.0, full.min.y), full.max) }
}

/// Where the tilted player lies: between the side panels on a wide Home, else across the page.
pub fn panel(app: &App, full: Rect) -> Rect {
    let area = beside(app, full);
    let right = if app.scene == Scene::Home { home::column(app, area).map_or(area.max.x, |c| c.min.x.min(area.max.x)) } else { area.max.x };
    Rect::from_min_max(pos2(area.min.x, area.max.y - deck::HEIGHT), pos2(right, area.max.y))
}

/// The space left for the page. A wide Home gets the full height, to run its side cards down past the player.
pub fn content(app: &App, full: Rect) -> Rect {
    let area = beside(app, full);
    if app.scene == Scene::Home && home::columns(area).is_some() { return area; }
    Rect::from_min_max(area.min, pos2(area.max.x, area.max.y - deck::HEIGHT))
}

pub fn drawer_width(app: &App, full: Rect) -> f32 {
    match home::columns(beside(app, full)) {
        Some(c) if app.scene == Scene::Home => c.width(),
        _ => 420.0f32.min(full.width() - 20.0),
    }
}

/// How far down the slide-in panel reaches without covering the player.
pub fn drawer_floor(app: &App, full: Rect) -> f32 {
    if app.scene == Scene::Home && app.side_gone() != [true, true] && home::columns(beside(app, full)).is_some() { full.max.y } else { panel(app, full).min.y }
}

/// The empty top strip moves the window; a double click fills the screen.
pub fn window_drag(ui: &mut Ui, full: Rect) {
    let strip = Rect::from_min_size(full.min, vec2(full.width(), TOP));
    let resp = ui.interact(strip, ui.scope_id().with("win-drag"), Sense::click_and_drag());
    if resp.drag_started() { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
    if resp.double_clicked() { toggle_max(ui); }
}

fn toggle_max(ui: &Ui) {
    let big = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!big));
}

/// Window edges: the app draws its own frame, so it also handles resizing.
pub fn window_edges(ui: &mut Ui, full: Rect) {
    use egui::{CursorIcon as C, viewport::ResizeDirection as D};
    if ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)) { return; }
    let (e, k) = (5.0, 14.0);
    let (a, b) = (full.min, full.max);
    let zones = [
        (Rect::from_min_max(pos2(a.x + k, a.y), pos2(b.x - k, a.y + e)), D::North, C::ResizeNorth),
        (Rect::from_min_max(pos2(a.x + k, b.y - e), pos2(b.x - k, b.y)), D::South, C::ResizeSouth),
        (Rect::from_min_max(pos2(a.x, a.y + k), pos2(a.x + e, b.y - k)), D::West, C::ResizeWest),
        (Rect::from_min_max(pos2(b.x - e, a.y + k), pos2(b.x, b.y - k)), D::East, C::ResizeEast),
        (Rect::from_min_size(a, vec2(e, k)), D::NorthWest, C::ResizeNorthWest),
        (Rect::from_min_size(pos2(b.x - e, a.y), vec2(e, k)), D::NorthEast, C::ResizeNorthEast),
        (Rect::from_min_size(pos2(a.x, b.y - k), vec2(k, k)), D::SouthWest, C::ResizeSouthWest),
        (Rect::from_min_size(b - vec2(k, k), vec2(k, k)), D::SouthEast, C::ResizeSouthEast),
    ];
    for (i, (r, dir, cursor)) in zones.into_iter().enumerate() {
        let resp = ui.interact(r, ui.scope_id().with(("edge", i)), Sense::drag()).on_hover_cursor(cursor);
        if resp.drag_started() { ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(dir)); }
    }
}

/// Minimise, maximise, close.
fn window_buttons(ui: &mut Ui, area: Rect) {
    for (i, (icon, tip)) in [(ic::X, "Close"), (ic::SQUARE, "Maximise"), (ic::MINUS, "Minimise")].into_iter().enumerate() {
        let r = Rect::from_center_size(pos2(area.max.x - 22.0 - i as f32 * 38.0, area.min.y + 14.0), vec2(34.0, 22.0));
        let resp = ui.interact(r, ui.scope_id().with(("win", i)), Sense::click());
        if resp.hovered() { ui.painter().rect_filled(r, 6, if i == 0 { Color32::from_rgb(196, 40, 70) } else { alpha(tone(), 0.3) }); }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, theme::icon(icon, 13.0, false), if resp.hovered() { TEXT } else { MUTED });
        if resp.on_hover_text(tip).clicked() {
            match i { 0 => ui.ctx().send_viewport_cmd(ViewportCommand::Close), 1 => toggle_max(ui), _ => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)) }
        }
    }
}

fn icon_of(s: Scene) -> &'static str {
    match s { Scene::Home => ic::HOUSE, Scene::Search => ic::MAGNIFYING_GLASS, Scene::Library => ic::BOOKS, Scene::History => ic::CHART_BAR }
}

pub fn draw(app: &mut App, ui: &mut Ui, full: Rect) {
    if narrow(full) { return bottom_bar(app, ui, full); }
    let from = super::lean::mark(ui);
    sidebar(app, ui, full);
    side_edge(app, ui, full);
    let lean = super::lean::Lean::new(Rect::from_min_max(full.min + vec2(6.0, 6.0), pos2(full.min.x + app.side_width, full.max.y - 6.0)), true, 1.0 - app.deck_flat);
    super::lean::apply(ui, from, &lean);
    app.leans.push((lean, 8.0));
}

/// Search field, messages and account across the top of a page.
pub fn top_bar(app: &mut App, ui: &mut Ui, area: Rect) {
    window_buttons(ui, area);
    let slim = area.width() < 600.0;
    let cy = area.min.y + BAR_Y + if slim { 6.0 } else { 4.0 };
    let mut x = area.max.x - 36.0;
    // Account
    let who = app.display_name();
    let c = pos2(x, cy);
    let resp = ui.interact(Rect::from_center_size(c, vec2(38.0, 38.0)), ui.scope_id().with("acct"), Sense::click());
    theme::halo(ui, Rect::from_center_size(c, vec2(34.0, 34.0)), 17.0, tone(), if resp.hovered() { 0.9 } else { 0.4 });
    ui.painter().circle(c, 18.0, theme::mix(tone(), Color32::BLACK, 0.62), Stroke::new(1.5, tone_lit()));
    ui.painter().text(c, Align2::CENTER_CENTER, who.chars().next().unwrap_or('E').to_uppercase().to_string(), fb(15.0), TEXT);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Account").clicked() { app.open_drawer(Drawer::Account); }
    x -= 50.0;
    // Messages
    let bell = theme::round_button(ui, "bell", pos2(x, cy), 17.0, ic::BELL, false, Some(TEXT), "Recent messages");
    if app.unread { ui.painter().circle_filled(pos2(x + 7.0, cy - 8.0), 4.0, tone()); }
    if bell.clicked() { app.unread = false; }
    egui::Popup::menu(&bell).show(|ui| {
        ui.set_min_width(240.0);
        if app.notices.is_empty() { ui.label("Nothing new"); }
        for n in app.notices.iter().rev() { ui.label(n); }
    });
    if !slim {
        x -= 40.0;
        if theme::round_button(ui, "bigscreen", pos2(x, cy), 17.0, ic::TELEVISION, false, Some(TEXT), "Big screen (G)").clicked() { (app.big, app.last_move) = (true, std::time::Instant::now()); }
    }
    x = update_button(app, ui, x, cy, slim);
    x -= 30.0;
    if app.is_demo() && area.width() > 700.0 {
        let r = Rect::from_min_size(pos2(x - 142.0, cy - 17.0), vec2(142.0, 34.0));
        if kit::button(ui, "connect", r, "Connect Spotify", true).clicked() { app.open_drawer(Drawer::Account); }
        x = r.min.x - 16.0;
    }
    // Search
    let left = area.min.x + if slim { 14.0 } else { 24.0 };
    let w = (x - left).min(430.0);
    if w < 60.0 || app.scene == Scene::Search { return; }
    // Centered over the page; at home that's the space beside the lyrics, right above the covers.
    let right = home::column(app, area).filter(|_| app.scene == Scene::Home).map_or(area.max.x, |c| c.min.x.min(area.max.x));
    let start = ((area.min.x + right - w) / 2.0).min(x - w).max(left);
    let r = Rect::from_min_size(pos2(start, cy - 21.0), vec2(w, 42.0));
    let resp = ui.interact(r, ui.scope_id().with("topsearch"), Sense::click());
    ui.painter().rect(r, 21, Color32::from_rgba_unmultiplied(16, 10, 36, if resp.hovered() { 255 } else { 215 }), Stroke::new(1.2, if resp.hovered() { tone() } else { tone_edge() }), StrokeKind::Inside);
    ui.painter().text(pos2(r.min.x + 25.0, cy), Align2::CENTER_CENTER, ic::MAGNIFYING_GLASS, theme::icon(ic::MAGNIFYING_GLASS, 19.0, false), TEXT);
    theme::clip_text(ui, pos2(r.min.x + 46.0, cy), Align2::LEFT_CENTER, "Search artists, songs, or playlists…", f(13.0), MUTED, w - 58.0);
    if resp.on_hover_cursor(egui::CursorIcon::Text).clicked() { app.go(Scene::Search); }
}

/// Offers a newer version, with what's in it. Returns where the next thing goes.
fn update_button(app: &mut App, ui: &mut Ui, x: f32, cy: f32, slim: bool) -> f32 {
    use crate::update::State;
    let state = app.updater.state();
    let (State::Offered(_) | State::Getting(_)) = state else { return x };
    let x = x - if slim { 34.0 } else { 40.0 };
    let button = theme::round_button(ui, "update", pos2(x, cy), 17.0, ic::DOWNLOAD, true, Some(Color32::WHITE), "A new version is ready");
    ui.painter().circle_stroke(pos2(x, cy), 17.0, Stroke::new(1.6, tone_lit()));
    if let State::Getting(k) = state {
        let arc: Vec<egui::Pos2> = (0..=40).map(|i| pos2(x, cy) + egui::Vec2::angled(-std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * k * i as f32 / 40.0) * 20.0).collect();
        ui.painter().add(egui::Shape::line(arc, Stroke::new(3.0, Color32::WHITE)));
    }
    egui::Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(270.0);
        crate::ui::drawer::updates(app, ui);
    });
    x
}

/// With only an icon on show, pointing at it gives the name.
fn named(resp: egui::Response, slim: bool, name: &str) -> egui::Response {
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if slim { resp.on_hover_text(name) } else { resp }
}

fn nav_row(app: &mut App, ui: &mut Ui, r: Rect, s: Scene, z: f32) {
    let resp = ui.interact(r, ui.scope_id().with(("nav", s.label())), Sense::click());
    let on = app.scene == s;
    if on {
        theme::halo(ui, r, 13.0, tone(), 0.45);
        theme::gradient(ui, r, 13.0, theme::mix(tone(), Color32::BLACK, 0.3), theme::mix(tone(), Color32::BLACK, 0.7));
        ui.painter().rect_stroke(r, 13, Stroke::new(1.2, theme::mix(tone(), tone_lit(), 0.25)), StrokeKind::Inside);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 13, alpha(tone(), 0.12));
    }
    let ink = if on || resp.hovered() { TEXT } else { MUTED };
    let slim = r.width() < 90.0;
    let x = if slim { r.center().x } else { r.min.x + 20.0 * z };
    ui.painter().text(pos2(x, r.center().y), Align2::CENTER_CENTER, icon_of(s), theme::icon(icon_of(s), 21.0 * z, false), ink);
    if !slim { theme::clip_text(ui, pos2(r.min.x + 46.0 * z, r.center().y), Align2::LEFT_CENTER, s.label(), if on { fb(14.0 * z) } else { f(14.0 * z) }, ink, r.width() - 54.0 * z); }
    if named(resp, slim, s.label()).clicked() { app.go(s); }
}

fn sidebar(app: &mut App, ui: &mut Ui, full: Rect) {
    let r = Rect::from_min_max(full.min + vec2(6.0, 6.0), pos2(full.min.x + app.side_width, full.max.y - 6.0));
    kit::neon(ui, r, 18.0);
    let slim = r.width() < 114.0;
    let z = side_scale(app.side_width, full.height());
    let mut y = r.min.y + 16.0;
    for s in Scene::NAV {
        nav_row(app, ui, Rect::from_min_size(pos2(r.min.x + 12.0, y), vec2(r.width() - 24.0, 38.0 * z)), s, z);
        y += 42.0 * z;
    }
    let player_top = r.max.y - 6.0 - 68.0 * z;
    y += 6.0;

    for (id, icon, label) in [("new", ic::PLUS, "Create Playlist"), ("liked", ic::HEART, "Liked Songs")] {
        let row = Rect::from_min_size(pos2(r.min.x + 12.0, y), vec2(r.width() - 24.0, 32.0 * z));
        let resp = ui.interact(row, ui.scope_id().with(id), Sense::click());
        if resp.hovered() { ui.painter().rect_filled(row, 8, alpha(tone(), 0.12)); }
        let x = if slim { row.center().x } else { row.min.x + 20.0 * z };
        ui.painter().text(pos2(x, row.center().y), Align2::CENTER_CENTER, icon, theme::icon(icon, 20.0 * z, id == "liked"), if id == "liked" { tone_lit() } else { TEXT });
        if !slim { theme::clip_text(ui, pos2(row.min.x + 46.0 * z, row.center().y), Align2::LEFT_CENTER, label, f(12.5 * z), if resp.hovered() { TEXT } else { MUTED }, row.width() - 52.0 * z); }
        if named(resp, slim, label).clicked() {
            if id == "new" { app.create_playlist(); }
            else if let Some(c) = app.library.iter().find(|c| c.kind == Kind::Liked).cloned() { app.open_collection(c); }
        }
        y += 34.0 * z;
    }
    y += 8.0;
    if player_top - y < 40.0 { return small_player(app, ui, r, z); }
    if slim { ui.painter().line_segment([pos2(r.min.x + 16.0, y), pos2(r.max.x - 16.0, y)], Stroke::new(1.0, tone_line())); }
    else { ui.painter().text(pos2(r.min.x + 22.0, y + 8.0 * z), Align2::LEFT_CENTER, "Playlists", fb(14.0 * z), TEXT); }
    let folded_id = egui::Id::unique("side-folded");
    let folded = ui.ctx().data(|d| d.get_temp::<bool>(folded_id)).unwrap_or(false);
    let arrow = if folded { ic::CARET_DOWN } else { ic::CARET_UP };
    if !slim && theme::round_button(ui, "side-fold", pos2(r.max.x - 24.0, y + 8.0 * z), 10.0 * z, arrow, false, None, "Show or hide playlists").clicked() { ui.ctx().data_mut(|d| d.insert_temp(folded_id, !folded)); }
    y += if slim { 10.0 } else { 24.0 * z };
    if folded && !slim { return small_player(app, ui, r, z); }
    let area = Rect::from_min_max(pos2(r.min.x + 12.0, y), pos2(r.max.x - if slim { 12.0 } else { 8.0 }, player_top - 4.0));
    let lists: Vec<Collection> = app.library.iter().filter(|c| c.kind == Kind::Playlist).cloned().collect();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    child.set_clip_rect(area);
    egui::ScrollArea::vertical().id_salt("side-lists").auto_shrink([false, false]).show(&mut child, |ui| {
        let top = ui.cursor().min;
        for (i, c) in lists.iter().enumerate() {
            let row = Rect::from_min_size(pos2(area.min.x, top.y + i as f32 * 38.0 * z), vec2(area.width(), 36.0 * z));
            if !ui.is_rect_visible(row) { continue; }
            let resp = ui.interact(row, ui.scope_id().with(("side", &c.id)), Sense::click());
            if resp.hovered() { ui.painter().rect_filled(row, 8, alpha(tone(), 0.12)); }
            let art = if slim { Rect::from_center_size(row.center(), vec2(32.0, 32.0)) } else { Rect::from_min_size(row.min + vec2(6.0, 4.0) * z, vec2(28.0, 28.0) * z) };
            kit::art(app, ui, art, c.art_url.as_deref(), 6.0, &c.name);
            if !slim { theme::clip_text(ui, pos2(art.max.x + 10.0 * z, row.center().y), Align2::LEFT_CENTER, &c.name, f(12.5 * z), if resp.hovered() { TEXT } else { MUTED }, row.width() - 50.0 * z); }
            if named(resp, slim, &c.name).clicked() { app.open_collection(c.clone()); }
        }
        ui.allocate_rect(Rect::from_min_size(top, vec2(area.width(), lists.len() as f32 * 38.0 * z)), Sense::hover());
    });
    small_player(app, ui, r, z);
}

/// What's playing, at the foot of the sidebar.
fn small_player(app: &mut App, ui: &mut Ui, side: Rect, z: f32) {
    let r = Rect::from_min_max(pos2(side.min.x + 1.0, side.max.y - 68.0 * z), side.max);
    ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, tone_line()));
    let slim = r.width() < 114.0;
    let Some(t) = app.pb.track.clone() else {
        ui.painter().text(r.center(), Align2::CENTER_CENTER, if slim { "—" } else { "Nothing playing" }, f(12.5 * z), MUTED);
        return;
    };
    let open = ui.interact(r, ui.scope_id().with("sp-open"), Sense::click());
    let art = if slim { Rect::from_center_size(r.center(), vec2(44.0, 44.0)) } else { Rect::from_min_size(pos2(r.min.x + 13.0, r.center().y - 23.0 * z), vec2(46.0, 46.0) * z) };
    kit::art(app, ui, art, t.art_url.as_deref(), 8.0, &t.album);
    ui.painter().rect_stroke(art, 8, Stroke::new(1.0, tone_edge()), StrokeKind::Inside);
    if slim {
        if named(open, true, &format!("{}, {}", t.name, t.artist_line())).clicked() { app.go(Scene::Home); }
        return;
    }
    let room = r.width() - 62.0 - 46.0 * z;
    theme::clip_text(ui, pos2(art.max.x + 11.0, r.center().y - 8.0 * z), Align2::LEFT_CENTER, &t.name, fb(12.5 * z), TEXT, room);
    theme::clip_text(ui, pos2(art.max.x + 11.0, r.center().y + 9.0 * z), Align2::LEFT_CENTER, &t.artist_line(), f(11.0 * z), MUTED, room);
    // Four little bars that move while it plays.
    let time = ui.ctx().input(|i| i.time) as f32;
    for i in 0..4 {
        let live = if app.pb.playing { (time * (4.0 + i as f32) + i as f32 * 1.7).sin().abs() } else { 0.25 };
        let (x, h) = (r.max.x - 30.0 + i as f32 * 5.0, (4.0 + live * 6.0) * z);
        ui.painter().line_segment([pos2(x, r.center().y - h), pos2(x, r.center().y + h)], Stroke::new(3.0, tone()));
    }
    if open.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { app.go(Scene::Home); }
}

fn bottom_bar(app: &mut App, ui: &mut Ui, full: Rect) {
    let r = Rect::from_min_max(pos2(full.min.x, full.max.y - NAV_H), full.max);
    ui.painter().rect_filled(r, 0, PANEL);
    ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, tone_line()));
    let each = r.width() / Scene::NAV.len() as f32;
    for (i, s) in Scene::NAV.into_iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.min.x + each * i as f32, r.min.y), vec2(each, NAV_H));
        let resp = ui.interact(cell, ui.scope_id().with(("bnav", i)), Sense::click());
        let on = app.scene == s;
        let ink = if on { tone_lit() } else if resp.hovered() { TEXT } else { MUTED };
        ui.painter().text(cell.center() - vec2(0.0, 8.0), Align2::CENTER_CENTER, icon_of(s), theme::icon(icon_of(s), 21.0, false), ink);
        let label = if s == Scene::Library { "Library" } else { s.label() };
        theme::clip_text(ui, cell.center() + vec2(0.0, 15.0), Align2::CENTER_CENTER, label, f(10.5), ink, each - 2.0);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        app.go(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_wider_sidebar_is_drawn_bigger() {
        assert_eq!(side_scale(SIDE_ICONS, 850.0), 1.0);
        assert_eq!(side_scale(SIDE, 850.0), 1.0);
        assert_eq!(side_scale(380.0, 850.0), 1.6);
        assert!(side_scale(300.0, 850.0) > 1.25);
        // A short window keeps room for the playlists.
        assert_eq!(side_scale(380.0, 480.0), 1.0);
    }

    #[test]
    fn sidebar_widths_make_sense() {
        assert_eq!(side_width(0.0, 1360.0), SIDE);
        assert_eq!(side_width(60.0, 1360.0), SIDE_ICONS);
        assert_eq!(side_width(140.0, 1360.0), SIDE_RANGE.0);
        assert_eq!(side_width(300.0, 1360.0), 300.0);
        assert_eq!(side_width(900.0, 1360.0), SIDE_RANGE.1);
        assert!(side_width(900.0, 800.0) < 300.0);
    }
}

//! Ctrl+K: search Spotify and run any command from one box.
use crate::app::{App, Drawer, Scene};
use crate::icons as ic;
use crate::model::*;
use crate::theme::{self, TEXT, DIM, FAINT, fb, f};
use eframe::egui::{self, Align2, Color32, Key, Rect, Sense, Ui, pos2, vec2};
use std::time::{Duration, Instant};

#[derive(Clone)]
enum Item { Song(Track), Col(Collection), Command(&'static str, String, usize) }

fn commands() -> Vec<(&'static str, String)> {
    let mut v: Vec<(&'static str, String)> = vec![
        (ic::PLAY, "Play / pause".into()), (ic::SKIP_FORWARD, "Next song".into()), (ic::HEART, "Like this song".into()),
        (ic::SHUFFLE, "Change shuffle style".into()), (ic::PICTURE_IN_PICTURE, "Mini player".into()), (ic::CAMERA, "Save a picture".into()),
        (ic::MOON, "Sleep timer".into()), (ic::SLIDERS_HORIZONTAL, "Sound lab".into()), (ic::DEVICES, "Devices".into()), (ic::USER, "Spotify account".into()), (ic::TELEVISION, "Big screen".into()), (ic::VINYL_RECORD, "Record drop on or off".into()),
    ];
    for s in Scene::NAV { v.push((ic::SPARKLE, format!("Go to {}", s.label()))); }
    for (n, _) in super::drawer::presets() { v.push((ic::LIGHTNING, format!("Effect: {n}"))); }
    v
}

fn run(app: &mut App, ctx: &egui::Context, i: usize) {
    let scenes = 12;
    let effects = scenes + Scene::NAV.len();
    match i {
        0 => app.toggle_play(),
        1 => app.send(Cmd::Next),
        2 => app.toggle_like(),
        3 => app.cycle_shuffle_mode(),
        4 => app.toggle_mini(ctx),
        5 => app.snapshot(),
        6 => app.drawer = Some(Drawer::Sleep),
        7 => app.drawer = Some(Drawer::Fx),
        8 => { app.drawer = None; app.open_drawer(Drawer::Devices); }
        9 => app.drawer = Some(Drawer::Account),
        10 => app.big = true,
        11 => {
            app.store.record_drop = !app.store.record_drop;
            app.store.dirty = true;
            app.toast(if app.store.record_drop { "Record drop is on" } else { "Record drop is off" });
        }
        i if i < effects => app.go(Scene::NAV[i - scenes]),
        i => {
            let fx = super::drawer::presets()[i - effects].1;
            app.store.fx = fx;
            app.store.dirty = true;
            app.audio.set_fx(fx);
            if !app.playing_on_engine() { app.drawer = Some(Drawer::Fx); }
        }
    }
}

pub fn draw(app: &mut App, ui: &mut Ui, full: Rect) {
    if !app.palette.open { return; }
    // Debounced search.
    let q = app.palette.query.trim().to_string();
    if q != app.palette.sent && q.chars().count() >= 2 {
        if app.palette.changed.is_some_and(|c| c.elapsed() > Duration::from_millis(300)) {
            app.palette.sent = q.clone();
            app.send(Cmd::Search(q.clone()));
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
    let low = q.to_lowercase();
    let mut items: Vec<Item> = Vec::new();
    let cmds = commands();
    if !low.is_empty() && app.results.0 == q {
        items.extend(app.results.1.iter().take(8).cloned().map(Item::Song));
        items.extend(app.results.2.iter().take(6).cloned().map(Item::Col));
    }
    if !low.is_empty() {
        for c in app.library.iter().filter(|c| c.name.to_lowercase().contains(&low)).take(5) {
            if !items.iter().any(|i| matches!(i, Item::Col(x) if x.uri == c.uri)) { items.push(Item::Col(c.clone())); }
        }
    }
    let matching = cmds.iter().enumerate().filter(|(_, c)| c.1.to_lowercase().contains(&low)).map(|(i, c)| Item::Command(c.0, c.1.clone(), i));
    // Commands come first when the box is empty or starts matching one outright.
    if low.is_empty() || cmds.iter().any(|c| c.1.to_lowercase().starts_with(&low)) {
        let mut m: Vec<Item> = matching.collect();
        m.append(&mut items);
        items = m;
    } else {
        items.extend(matching);
    }

    let scrim = ui.interact(full, ui.scope_id().with("scrim"), Sense::click_and_drag());
    ui.painter().rect_filled(full, 0, Color32::from_black_alpha(150));
    let w = 640.0f32.min(full.width() - 30.0);
    let h = 500.0f32.min(full.height() - 100.0);
    let r = Rect::from_min_size(pos2(full.center().x - w / 2.0, full.min.y + (full.height() - h) * 0.3), vec2(w, h));
    theme::glass(ui, r, 24, 0.97);
    ui.interact(r, ui.scope_id().with("palbg"), Sense::click_and_drag());
    if scrim.clicked() { app.palette.open = false; return; }

    let n = items.len();
    let (down, up, enter, queue) = ui.ctx().input_mut(|i| (
        i.consume_key(Default::default(), Key::ArrowDown), i.consume_key(Default::default(), Key::ArrowUp),
        i.consume_key(Default::default(), Key::Enter), i.consume_key(egui::Modifiers::COMMAND, Key::Enter)));
    if down && n > 0 { app.palette.selected = (app.palette.selected + 1) % n; }
    if up && n > 0 { app.palette.selected = (app.palette.selected + n - 1) % n; }
    app.palette.selected = app.palette.selected.min(n.saturating_sub(1));

    let input = Rect::from_min_size(r.min + vec2(18.0, 16.0), vec2(w - 36.0, 36.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(input));
    let resp = child.add(egui::TextEdit::singleline(&mut app.palette.query).font(fb(22.0)).frame(egui::Frame::NONE).hint_text("Songs, artists, playlists, commands…").desired_width(f32::INFINITY));
    if app.palette.focus { resp.request_focus(); app.palette.focus = false; }
    if resp.changed() { app.palette.changed = Some(Instant::now()); app.palette.selected = 0; }
    ui.painter().hline(r.x_range().shrink(18.0), r.min.y + 60.0, egui::Stroke::new(1.0, Color32::from_white_alpha(30)));

    let list = Rect::from_min_max(r.min + vec2(10.0, 66.0), r.max - vec2(10.0, 32.0));
    let mut chosen = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
    child.set_clip_rect(list);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, item) in items.iter().enumerate() {
            let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
            let sel = i == app.palette.selected;
            if sel || resp.hovered() { ui.painter().rect_filled(row, 12, Color32::from_white_alpha(if sel { 28 } else { 14 })); }
            if sel && (down || up) { resp.scroll_to_me(None); }
            let art = Rect::from_min_size(row.min + vec2(8.0, 6.0), vec2(34.0, 34.0));
            let (title, sub, url, icon) = match item {
                Item::Song(t) => (t.name.clone(), format!("Song · {}", t.artist_line()), t.art_url.clone(), ic::MUSIC_NOTES),
                Item::Col(c) => (c.name.clone(), format!("{:?} · {}", c.kind, c.subtitle), c.art_url.clone(), ic::STACK),
                Item::Command(icon, name, _) => (name.clone(), "Command".into(), None, *icon),
            };
            match app.cover(ui.ctx(), url.as_deref()) {
                Some(tex) => egui::Image::new((tex, art.size())).corner_radius(8).paint_at(ui, art),
                None => {
                    ui.painter().rect_filled(art, 8, Color32::from_white_alpha(16));
                    ui.painter().text(art.center(), Align2::CENTER_CENTER, icon, egui::FontId::new(16.0, theme::icon_family()), app.colors[0]);
                }
            }
            theme::clip_text(ui, pos2(art.max.x + 12.0, row.min.y + 15.0), Align2::LEFT_CENTER, &title, fb(14.0), TEXT, row.width() - 70.0);
            theme::clip_text(ui, pos2(art.max.x + 12.0, row.min.y + 32.0), Align2::LEFT_CENTER, &sub, f(11.0), DIM, row.width() - 70.0);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { chosen = Some(i); }
        }
        if items.is_empty() { ui.label(egui::RichText::new(if app.results.0 == q { "Nothing found" } else { "Searching…" }).color(DIM)); }
    });
    ui.painter().text(pos2(r.center().x, r.max.y - 16.0), Align2::CENTER_CENTER, "↑↓ choose · Enter play or run · Ctrl+Enter add song to queue · Esc close", f(11.0), FAINT);

    if queue {
        if let Some(Item::Song(t)) = items.get(app.palette.selected) {
            app.toast(format!("Queued “{}”", t.name));
            app.send(Cmd::Queue(t.uri.clone()));
        }
    }
    if enter && n > 0 { chosen = Some(app.palette.selected); }
    let Some(i) = chosen else { return };
    app.palette.open = false;
    let ctx = ui.ctx().clone();
    match items[i].clone() {
        Item::Song(t) => app.send(Cmd::PlayUris { uris: vec![t.uri], start: 0 }),
        Item::Col(c) => app.open_collection(c),
        Item::Command(_, _, idx) => run(app, &ctx, idx),
    }
}

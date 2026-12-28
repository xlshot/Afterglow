pub mod artist;
pub mod backcover;
pub mod big;
pub mod chrome;
pub mod deck;
pub mod drawer;
pub mod history;
pub mod home;
pub mod jukebox;
pub mod kit;
pub mod lean;
pub mod library;
pub mod lyrics;
pub mod palette;
pub mod record;
pub mod search;
pub mod shell;
pub mod wall;

use crate::app::{App, Scene};
use crate::audio::Analysis;
use eframe::egui::{Rect, Ui, UiBuilder, pos2};

pub fn draw(app: &mut App, ui: &mut Ui, full: Rect, audio: &Analysis) {
    app.leans.clear();
    if app.mini {
        chrome::mini(app, ui, full, audio);
        chrome::toasts(app, ui, full);
        return;
    }
    kit::tint(app.colors[0]);
    let shot = app.hiding_ui_for_shot();
    if app.big {
        let flat = ui.ctx().animate_bool_with_time(eframe::egui::Id::unique("deck-flat"), app.store.flat_deck, 0.35);
        app.deck_flat = flat * flat * (3.0 - 2.0 * flat);
        big::draw(app, ui, full, audio, shot);
        if !shot { chrome::toasts(app, ui, full); }
        return;
    }
    if !shot { shell::window_drag(ui, full); }
    let gone = app.side_gone();
    app.card_slide = [0, 1].map(|i| {
        let t = ui.ctx().animate_bool_with_time(eframe::egui::Id::unique(("side-slide", i)), gone[i], 0.35);
        t * t * (3.0 - 2.0 * t)
    });
    // The column itself makes room only once both are leaving.
    app.side_slide = app.card_slide[0].min(app.card_slide[1]);
    let flat = ui.ctx().animate_bool_with_time(eframe::egui::Id::unique("deck-flat"), app.store.flat_deck, 0.35);
    app.deck_flat = flat * flat * (3.0 - 2.0 * flat);
    app.side_width = ui.ctx().animate_value_with_time(eframe::egui::Id::unique("side-width"), shell::side_target(app, full), 0.1);
    app.side_fits = app.scene == Scene::Home && home::columns(shell::beside(app, full)).is_some();
    if app.side_fits && app.drawer == Some(crate::app::Drawer::Queue) { app.drawer = None; }
    let area = shell::content(app, full);
    let below_top = Rect::from_min_max(pos2(area.min.x, area.min.y + shell::TOP), area.max);
    // Each page is clipped to its own space, clear of the frame.
    let mut page = ui.new_child(UiBuilder::new().max_rect(area));
    // At home the covers pass under the sidebar, whose edge is a little way off.
    let under = if app.scene == Scene::Home && !shell::narrow(full) { 20.0 } else { 0.0 };
    page.set_clip_rect(Rect::from_min_max(pos2(area.min.x - under, area.min.y), area.max));
    match app.scene {
        Scene::Home => home::draw(app, &mut page, below_top, audio),
        Scene::Search => search::draw(app, &mut page, below_top),
        Scene::Library => library::draw(app, &mut page, below_top),
        Scene::History => history::draw(app, &mut page, below_top),
    }
    if shot { return; }
    let foot = shell::panel(app, full);
    deck::draw(app, ui, foot, audio);
    shell::top_bar(app, ui, area);
    shell::draw(app, ui, full);
    drawer::draw(app, ui, full);
    palette::draw(app, ui, full);
    chrome::toasts(app, ui, full);
    shell::window_edges(ui, full);
}

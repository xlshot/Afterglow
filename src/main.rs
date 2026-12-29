#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod api;
mod app;
mod audio;
mod demo;
mod gfx;
mod icons;
mod inside;
mod model;
mod paths;
mod screen;
mod secret;
mod store;
mod theme;
mod ui;
mod update;

use eframe::egui;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    if std::env::args().nth(1).as_deref() == Some(inside::FLAG) { inside::run_player(); return Ok(()); }
    update::tidy();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Afterglow")
            .with_icon(icon)
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size([1360.0, 850.0])
            .with_min_inner_size([360.0, 130.0]),
        ..Default::default()
    };
    eframe::run_native("Afterglow", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}

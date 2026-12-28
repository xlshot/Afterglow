//! Slide-in panel: queue, song lists, devices, sound lab, sleep timer, account.
use crate::app::{App, Drawer};
use crate::audio::{EngineStatus, Fx, Hearing, Listen};
use crate::icons as ic;
use crate::inside::Status;
use crate::model::*;
use crate::theme::{self, TEXT, DIM, FAINT, fb, f};
use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, Ui, pos2, vec2};

pub fn draw(app: &mut App, ui: &mut Ui, full: Rect) {
    let open = app.drawer.is_some();
    let t = ui.ctx().animate_bool_with_time(egui::Id::unique("drawer"), open, 0.22);
    let last_id = egui::Id::unique("drawer-last");
    if let Some(d) = app.drawer { ui.ctx().data_mut(|m| m.insert_temp(last_id, d)); }
    if t <= 0.0 { return; }
    let Some(kind) = app.drawer.or_else(|| ui.ctx().data(|m| m.get_temp::<Drawer>(last_id))) else { return };
    // On a wide Home it lies exactly over the side cards, clear of the player.
    let w = crate::ui::shell::drawer_width(app, full);
    let ease = 1.0 - (1.0 - t).powi(3);
    let r = Rect::from_min_size(pos2(full.max.x - (w + 12.0) * ease, full.min.y + 64.0), vec2(w, crate::ui::shell::drawer_floor(app, full) - full.min.y - 72.0));
    theme::halo(ui, r, 24.0, app.colors[0], 0.6);
    theme::glass(ui, r, 24, 0.985);
    ui.interact(r, ui.scope_id().with("drawerbg"), Sense::click_and_drag());
    let title = match kind {
        Drawer::Queue => "Next Up".to_string(),
        Drawer::Devices => "Play on".into(),
        Drawer::Fx => "Sound lab".into(),
        Drawer::Sleep => "Sleep timer".into(),
        Drawer::Account => "Spotify".into(),
    };
    theme::clip_text(ui, r.min + vec2(20.0, 30.0), Align2::LEFT_CENTER, &title, fb(22.0), TEXT, w - 80.0);
    if theme::icon_btn(ui, "drawer-x", pos2(r.max.x - 28.0, r.min.y + 30.0), 15.0, ic::X, None, "Close (Esc)").clicked() { app.drawer = None; }
    let inner = Rect::from_min_max(r.min + vec2(14.0, 58.0), r.max - vec2(10.0, 10.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    child.set_clip_rect(inner);
    let ui = &mut child;
    match kind {
        Drawer::Queue => queue(app, ui),
        Drawer::Devices => devices(app, ui),
        Drawer::Fx => fx(app, ui),
        Drawer::Sleep => sleep(app, ui),
        Drawer::Account => account(app, ui),
    }
}

enum Act { Play(usize), Queue(Track), Block(Track), BlockArtist(String), Add(String, String), Rate(String, u8) }

/// Virtualised song list with a right-click menu.
fn song_list(app: &mut App, ui: &mut Ui, list: &[Track]) -> Option<Act> {
    let mut act = None;
    let playlists: Vec<(String, String)> = app.library.iter().filter(|c| c.kind == Kind::Playlist).map(|c| (c.id.clone(), c.name.clone())).collect();
    let current = app.pb.track.as_ref().map(|t| t.id.clone());
    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 52.0, list.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for i in range {
            let t = &list[i];
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, 52.0), Sense::click());
            if resp.hovered() || resp.context_menu_opened() { ui.painter().rect_filled(r, 12, Color32::from_white_alpha(18)); }
            if current.as_deref() == Some(t.id.as_str()) {
                ui.painter().rect_filled(r, 12, theme::alpha(app.colors[0], 0.16));
                ui.painter().rect_stroke(r, 12, egui::Stroke::new(1.0, theme::alpha(app.colors[0], 0.7)), egui::StrokeKind::Inside);
            }
            let art = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(40.0, 40.0));
            match app.cover(ui.ctx(), t.art_url.as_deref()) {
                Some(tex) => egui::Image::new((tex, art.size())).corner_radius(9).paint_at(ui, art),
                None => { ui.painter().rect_filled(art, 9, Color32::from_white_alpha(20)); }
            }
            let playing = current.as_deref() == Some(t.id.as_str());
            let blocked = app.store.is_blocked(t);
            let color = if playing { app.colors[0] } else if blocked { FAINT } else { TEXT };
            let tw = r.width() - 112.0;
            theme::clip_text(ui, pos2(art.max.x + 10.0, r.min.y + 17.0), Align2::LEFT_CENTER, &t.name, fb(14.0), color, tw);
            let stars = app.store.ratings.get(&t.id).map_or(String::new(), |&n| format!("{}  ", "★".repeat(n as usize)));
            theme::clip_text(ui, pos2(art.max.x + 10.0, r.min.y + 36.0), Align2::LEFT_CENTER, &format!("{stars}{}", t.artist_line()), f(12.0), DIM, tw);
            ui.painter().text(pos2(r.max.x - 8.0, r.center().y), Align2::RIGHT_CENTER, if blocked { ic::PROHIBIT.to_string() } else { theme::mmss(t.duration_ms) }, f(12.0), FAINT);
            if resp.clicked() { act = Some(Act::Play(i)); }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).context_menu(|ui| {
                if ui.button(theme::icon_text(ic::PLAY, "Play from here")).clicked() { act = Some(Act::Play(i)); ui.close(); }
                if ui.button(theme::icon_text(ic::LIST_PLUS, "Add to queue")).clicked() { act = Some(Act::Queue(t.clone())); ui.close(); }
                if !playlists.is_empty() {
                    ui.menu_button(theme::icon_text(ic::PLUS, "Add to playlist"), |ui| {
                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                            for (id, name) in &playlists {
                                if ui.button(name).clicked() { act = Some(Act::Add(id.clone(), t.uri.clone())); ui.close(); }
                            }
                        });
                    });
                }
                ui.menu_button("★  Rate", |ui| {
                    for n in (0..=5u8).rev() {
                        if ui.button(if n == 0 { "Clear".to_string() } else { "★".repeat(n as usize) }).clicked() { act = Some(Act::Rate(t.id.clone(), n)); ui.close(); }
                    }
                });
                ui.separator();
                if blocked {
                    ui.label(RichText::new("Blocked (manage in Sound lab)").color(DIM));
                } else {
                    if ui.button(theme::icon_text(ic::PROHIBIT, "Never play this song")).clicked() { act = Some(Act::Block(t.clone())); ui.close(); }
                    if let Some(a) = t.artists.first() {
                        if ui.button(theme::icon_text(ic::PROHIBIT, &format!("Never play {a}"))).clicked() { act = Some(Act::BlockArtist(a.clone())); ui.close(); }
                    }
                }
            });
        }
    });
    act
}

fn apply(app: &mut App, act: Option<Act>, list: &[Track]) {
    match act {
        Some(Act::Play(i)) => app.play_list(list, i),
        Some(Act::Queue(t)) => { app.toast(format!("Queued “{}”", t.name)); app.send(Cmd::Queue(t.uri)); }
        Some(Act::Block(t)) => app.block_track(&t),
        Some(Act::BlockArtist(a)) => app.block_artist(&a),
        Some(Act::Add(playlist_id, uri)) => app.send(Cmd::AddToPlaylist { playlist_id, uri }),
        Some(Act::Rate(id, n)) => { if n == 0 { app.store.ratings.remove(&id); } else { app.store.ratings.insert(id, n); } app.store.dirty = true; }
        None => {}
    }
}

fn queue(app: &mut App, ui: &mut Ui) {
    let list = app.queue.clone();
    if list.is_empty() { ui.label(RichText::new("Nothing lined up yet.").color(DIM)); return; }
    if let Some(act) = song_list(app, ui, &list) {
        match act {
            // Jumping ahead in the queue: keep the rest of it behind the chosen song.
            Act::Play(i) => app.play_next_up(i),
            a => apply(app, Some(a), &list),
        }
    }
}


/// The version here, and a newer one if there is one.
pub fn updates(app: &mut App, ui: &mut Ui) {
    use crate::update::{State, VERSION};
    match app.updater.state() {
        State::Offered(o) => {
            ui.label(RichText::new(format!("Afterglow {} is ready", o.version)).font(fb(15.0)));
            egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| ui.label(RichText::new(o.notes).font(f(12.5)).color(DIM)));
            ui.add_space(4.0);
            if ui.add_sized([ui.available_width(), 34.0], egui::Button::new(theme::icon_text(ic::DOWNLOAD, "Update and restart"))).clicked() { app.store.save(); app.updater.install(); }
            ui.label(RichText::new(format!("You have {VERSION}. Your music keeps playing.")).font(f(11.5)).color(FAINT));
        }
        State::Getting(k) => { ui.label("Getting the new version…"); ui.add(egui::ProgressBar::new(k)); }
        State::Done => { ui.label("Starting the new version…"); }
        State::Looking => { ui.horizontal(|ui| { ui.spinner(); ui.label("Looking…"); }); }
        other => {
            ui.label(match other {
                State::Current => format!("Afterglow {VERSION} is the newest version."),
                State::Failed(e) => e,
                _ => format!("This is Afterglow {VERSION}."),
            });
            if ui.button("Check now").clicked() { app.updater.check(true); }
        }
    }
}

pub fn csv(list: &[Track]) -> String {
    let q = |s: &str| {
        // A leading =,+,-,@ would run as a formula in spreadsheet apps.
        let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_string() };
        format!("\"{}\"", s.replace('"', "\"\""))
    };
    let mut out = String::from("title,artists,album,seconds,uri\r\n");
    for t in list {
        out += &format!("{},{},{},{},{}\r\n", q(&t.name), q(&t.artist_line()), q(&t.album), t.duration_ms / 1000, q(&t.uri));
    }
    out
}

pub fn export(app: &mut App, col: &Collection, list: &[Track]) {
    let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
    let name: String = col.name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let path = dir.join(format!("{}.csv", name.trim()));
    match std::fs::write(&path, format!("\u{feff}{}", csv(list))) {
        Ok(()) => app.toast(format!("Saved {}", path.display())),
        Err(e) => app.toast(format!("Export failed: {e}")),
    }
}

fn devices(app: &mut App, ui: &mut Ui) {
    if app.is_demo() {
        ui.label(RichText::new("Connect your Spotify account to see your speakers, phones and computers here.").color(DIM));
        if ui.button("Connect Spotify").clicked() { app.drawer = Some(Drawer::Account); }
        return;
    }
    ui.label(RichText::new("Play inside Afterglow").font(fb(16.0)));
    let mut on = app.store.inside;
    if ui.checkbox(&mut on, "Play without the Spotify app").changed() { app.set_inside(on); }
    let bad = Color32::from_rgb(255, 150, 130);
    match app.inside.status() {
        _ if !app.store.inside => { ui.label(RichText::new("Uses Spotify's own web player, hidden inside Afterglow. Needs Spotify Premium.").font(f(12.0)).color(DIM)); }
        Status::Off => {}
        Status::Asking => { ui.horizontal(|ui| { ui.spinner(); ui.label("Say yes in your browser to let Afterglow play music"); }); }
        Status::Starting => { ui.horizontal(|ui| { ui.spinner(); ui.label("Starting Spotify's player…"); }); }
        Status::Ready(_) => { ui.label("Ready. Music plays right here."); }
        Status::Failed(why) => {
            ui.label(RichText::new(why).color(bad));
            if ui.button("Try again").clicked() { app.set_inside(true); }
        }
    }
    ui.add_space(10.0);
    ui.separator();
    let busy = app.here.as_ref().is_some_and(|h| !h.1);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::hover());
    if crate::ui::kit::button(ui, "play-here", r.shrink(2.0), "Play on this computer", !busy).clicked() && !busy { app.play_here(); }
    ui.add_space(4.0);
    match &app.here {
        Some((m, false)) => { ui.horizontal(|ui| { ui.spinner(); ui.label(m); }); }
        Some((m, true)) => { ui.label(m); }
        None => { ui.label(RichText::new(if app.store.inside { "Brings the music to this computer." } else { "Opens Spotify here if it isn't running, and plays through it." }).font(f(12.0)).color(DIM)); }
    }
    ui.add_space(10.0);
    ui.separator();
    if ui.button("Refresh").clicked() { app.send(Cmd::LoadDevices); }
    if app.devices.is_empty() { ui.label(RichText::new("No devices found. Open the Spotify app on this computer or your phone, then refresh.").color(DIM)); }
    for d in app.devices.clone() {
        let label = theme::icon_text(if d.kind == "Smartphone" { ic::HEADPHONES } else { ic::SPEAKER_HIGH }, &d.name);
        if ui.add_sized([ui.available_width(), 38.0], egui::Button::selectable(d.active, label)).clicked() {
            app.send(Cmd::Transfer { id: d.id.clone(), play: true });
        }
    }
    ui.add_space(14.0);
    ui.separator();
    ui.label(RichText::new("Built-in sound engine").font(fb(16.0)));
    ui.label(RichText::new("Plays music inside Afterglow, which unlocks EQ, slowed + reverb and nightcore. It is an unofficial player, and Spotify refuses it on many newer accounts.").font(f(12.0)).color(DIM));
    let mut on = app.store.use_engine;
    if ui.checkbox(&mut on, "Use the built-in engine").changed() {
        app.store.use_engine = on;
        app.store.dirty = true;
        app.want_engine = on;
        if on && app.store.inside { app.set_inside(false); }
        if on { app.audio.start_engine(); } else { app.audio.stop_engine(); }
    }
    match app.engine_status().clone() {
        EngineStatus::Off => {}
        EngineStatus::SigningIn => { ui.horizontal(|ui| { ui.spinner(); ui.label("Waiting for the browser sign-in…"); }); }
        EngineStatus::Ready { device_name } => { ui.label(format!("Ready. It is “{device_name}” in the list above.")); }
        EngineStatus::Failed(e) => {
            ui.label(RichText::new(e).color(Color32::from_rgb(255, 150, 130)));
            if ui.button("Try again").clicked() { app.audio.stop_engine(); app.audio.start_engine(); }
        }
    }
    ui.add_space(10.0);
    ui.separator();
    ui.label(RichText::new("Visuals listen to").font(fb(16.0)));
    let now = app.listening();
    ui.horizontal_wrapped(|ui| {
        for (what, name, tip) in [
            (Listen::Spotify, "Spotify only", "Games, videos and calls don't move the visuals"),
            (Listen::Everything, "Everything", "All the sound this computer plays"),
            (Listen::Off, "Nothing", "The visuals drift along without the music"),
        ] {
            if ui.selectable_label(now == what, name).on_hover_text(tip).clicked() && now != what {
                (app.store.capture, app.store.hear_all) = (what != Listen::Off, what == Listen::Everything);
                app.store.dirty = true;
                app.audio.listen_to(what);
            }
        }
    });
    let note = match (now, app.audio.hearing()) {
        (Listen::Spotify, Hearing::Unable) => "This version of Windows can't pick out Spotify's sound. Choose Everything to have the visuals move with the music.",
        (Listen::Spotify, Hearing::Idle) => if app.store.inside { "Waiting for the music to start." } else { "Waiting for Spotify to open on this computer." },
        (Listen::Spotify, Hearing::Silent) => "Can't pick out the music's sound yet. Still trying. Until then, Everything works too.",
        (Listen::Spotify, Hearing::Spotify) => "Hearing Spotify. Nothing is recorded or sent anywhere.",
        _ => "Nothing is recorded or sent anywhere.",
    };
    ui.label(RichText::new(note).font(f(12.0)).color(DIM));
}

fn fx(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        let live = app.playing_on_engine();
        if !live {
            ui.label(RichText::new("These effects apply when music plays through the built-in engine (see “Play on”).").font(f(12.0)).color(Color32::from_rgb(255, 196, 120)));
        }
        let before = app.store.fx;
        let mut x = before;
        ui.horizontal_wrapped(|ui| {
            for (name, p) in presets() {
                if ui.selectable_label(x == p, name).clicked() { x = p; }
            }
        });
        ui.add_space(8.0);
        ui.spacing_mut().slider_width = 220.0;
        ui.add(egui::Slider::new(&mut x.speed, 0.5..=1.5).text("Speed").fixed_decimals(2));
        ui.add(egui::Slider::new(&mut x.reverb, 0.0..=1.0).text("Reverb").fixed_decimals(2));
        ui.add(egui::Slider::new(&mut x.width, 0.0..=2.0).text("Stereo width").fixed_decimals(2));
        ui.add_space(8.0);
        ui.label(RichText::new("10-band equalizer").font(fb(14.0)));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.spacing_mut().slider_width = 120.0;
            for (i, hz) in ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"].iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(33.0);
                    ui.add(egui::Slider::new(&mut x.eq_db[i], -12.0..=12.0).vertical().show_value(false)).on_hover_text(format!("{hz} Hz: {:+.1} dB", x.eq_db[i]));
                    ui.label(RichText::new(*hz).font(f(10.0)).color(DIM));
                });
            }
        });
        if x != before { app.store.fx = x; app.store.dirty = true; app.audio.set_fx(x); }

        ui.separator();
        ui.label(RichText::new("This song").font(fb(16.0)));
        if let Some(t) = app.pb.track.clone() {
            ui.horizontal(|ui| {
                if ui.button("A–B loop (A)").clicked() { app.cycle_ab(); }
                if ui.button("Bookmark (B)").clicked() { app.add_bookmark(); }
            });
            let marks = app.store.bookmarks.get(&t.id).cloned().unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                for m in marks {
                    let r = ui.button(theme::mmss(m)).on_hover_text("Click to jump, right-click to delete");
                    if r.clicked() { app.seek(m); }
                    if r.secondary_clicked() {
                        if let Some(v) = app.store.bookmarks.get_mut(&t.id) { v.retain(|&q| q != m); app.store.dirty = true; }
                    }
                }
            });
            let (mut a, mut b) = app.store.trims.get(&t.id).map_or((0.0, 0.0), |&(a, b)| (a as f32 / 1000.0, b as f32 / 1000.0));
            let half = t.duration_ms as f32 / 2000.0;
            let c1 = ui.add(egui::Slider::new(&mut a, 0.0..=half.min(90.0)).text("Skip intro (s)").fixed_decimals(0)).changed();
            let c2 = ui.add(egui::Slider::new(&mut b, 0.0..=half.min(90.0)).text("Skip outro (s)").fixed_decimals(0)).changed();
            if c1 || c2 {
                if a == 0.0 && b == 0.0 { app.store.trims.remove(&t.id); } else { app.store.trims.insert(t.id.clone(), ((a * 1000.0) as u32, (b * 1000.0) as u32)); }
                app.store.dirty = true;
            }
        }
        ui.separator();
        ui.label(RichText::new("Never play").font(fb(16.0)));
        if app.store.blocked_tracks.is_empty() && app.store.blocked_artists.is_empty() {
            ui.label(RichText::new("Nothing blocked. Right-click any song to block it.").font(f(12.0)).color(DIM));
        }
        for (id, name) in app.store.blocked_tracks.clone() {
            ui.horizontal(|ui| { if ui.small_button(ic::X).clicked() { app.store.blocked_tracks.remove(&id); app.store.dirty = true; } ui.label(name); });
        }
        for name in app.store.blocked_artists.clone() {
            ui.horizontal(|ui| { if ui.small_button(ic::X).clicked() { app.store.blocked_artists.remove(&name); app.store.dirty = true; } ui.label(format!("Artist: {name}")); });
        }
    });
}

pub fn presets() -> [(&'static str, Fx); 5] {
    let d = Fx::default();
    [
        ("Flat", d),
        ("Slowed + reverb", Fx { speed: 0.85, reverb: 0.45, ..d }),
        ("Nightcore", Fx { speed: 1.22, ..d }),
        ("Bass cannon", Fx { eq_db: [8.0, 7.0, 4.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0], ..d }),
        ("Concert hall", Fx { reverb: 0.35, width: 1.5, ..d }),
    ]
}

fn sleep(app: &mut App, ui: &mut Ui) {
    ui.label(RichText::new("Fades the volume out over the last 30 seconds, then pauses.").color(DIM));
    if let Some(end) = app.sleep_at {
        let s = end.saturating_duration_since(std::time::Instant::now()).as_secs();
        ui.label(RichText::new(format!("{}:{:02}", s / 60, s % 60)).font(fb(54.0)).color(app.colors[0]));
        if ui.button("Turn off").clicked() { app.set_sleep(None); }
    }
    ui.horizontal_wrapped(|ui| {
        for m in [5, 15, 30, 45, 60, 90] {
            if ui.add_sized([110.0, 40.0], egui::Button::new(format!("{m} min"))).clicked() { app.set_sleep(Some(m)); }
        }
    });
}

fn account(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        if let Some(u) = app.user.clone() {
            ui.label(format!("Connected as {u}."));
            if ui.button(theme::icon_text(ic::SIGN_OUT, "Disconnect")).clicked() { app.send(Cmd::Logout); }
        } else {
            ui.label("You're in demo mode: made-up songs, real features. To use your own music (Spotify Premium needed):");
            ui.add_space(6.0);
            for s in [
                "1. Open the Spotify developer dashboard and choose Create app.",
                "2. Under Redirect URIs add the address below, exactly.",
                "3. Tick “Web API”, save, then copy the Client ID here.",
            ] { ui.label(RichText::new(s).color(DIM)); }
            if ui.button("Open developer dashboard").clicked() { let _ = open::that("https://developer.spotify.com/dashboard"); }
            ui.horizontal(|ui| {
                ui.code("http://127.0.0.1:8898/callback");
                if ui.small_button("Copy").clicked() { ui.ctx().copy_text("http://127.0.0.1:8898/callback".into()); }
            });
            ui.add(egui::TextEdit::singleline(&mut app.client_id_input).hint_text("Client ID").desired_width(f32::INFINITY));
            if ui.add_sized([ui.available_width(), 38.0], egui::Button::new(theme::icon_text(ic::SIGN_IN, "Connect Spotify"))).clicked() {
                let id = app.client_id_input.trim().to_string();
                if id.len() == 32 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
                    app.store.client_id = id.clone();
                    app.store.dirty = true;
                    app.send(Cmd::Login { client_id: id });
                    app.toast("Finish signing in in your browser");
                } else {
                    app.toast("A Client ID is 32 letters and numbers");
                }
            }
        }
        ui.add_space(14.0);
        ui.separator();
        ui.label(RichText::new("Extras").font(fb(16.0)));
        let was = (app.store.record_drop, app.store.big_after);
        ui.checkbox(&mut app.store.record_drop, "Record drop").on_hover_text("When the song changes, the next record drops in; on the big screen, a needle comes down on it");
        ui.add_space(6.0);
        if ui.button(theme::icon_text(ic::TELEVISION, "Open the big screen (G)")).clicked() { app.big = true; }
        ui.label(RichText::new("Bring it up by itself when music is playing and nothing has been touched for:").font(f(12.0)).color(DIM));
        ui.horizontal_wrapped(|ui| {
            for m in [0u32, 1, 5, 10, 30] {
                if ui.selectable_label(app.store.big_after == m, if m == 0 { "Off".to_string() } else { format!("{m} min") }).clicked() { app.store.big_after = m; }
            }
        });
        if was != (app.store.record_drop, app.store.big_after) { app.store.dirty = true; }
        ui.add_space(14.0);
        ui.separator();
        ui.label(RichText::new("Updates").font(fb(16.0)));
        updates(app, ui);
        if ui.checkbox(&mut app.store.updates, "Look for new versions by itself").changed() { app.store.dirty = true; }
        ui.add_space(14.0);
        ui.separator();
        ui.label(RichText::new("Keys").font(fb(16.0)));
        for (k, v) in [("Space", "play / pause"), ("Ctrl+K", "search and commands"), ("1–4", "switch page"), ("Jukebox", "←→ flip covers, Enter queues"), ("← →", "seek 5s (Shift: previous / next)"), ("↑ ↓", "volume"), ("L", "like"), ("Q", "Next Up"), ("S", "shuffle style"), ("R", "repeat"), ("A", "A–B loop"), ("B", "bookmark"), ("H", "hide or show the lyrics side"), ("T", "tilt or flatten everything"), ("G", "big screen"), ("M", "mini player"), ("F", "full screen"), ("P", "save a picture")] {
            ui.horizontal(|ui| { ui.add_sized([60.0, 16.0], egui::Label::new(RichText::new(k).font(fb(12.0)))); ui.label(RichText::new(v).font(f(12.0)).color(DIM)); });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_quotes_and_defuses_formulas() {
        let t = Track { name: "=SUM(\"a\")".into(), artists: vec!["x,y".into()], duration_ms: 61_000, ..Default::default() };
        let out = csv(&[t]);
        assert!(out.contains("\"'=SUM(\"\"a\"\")\",\"x,y\""));
    }
}

use crate::api::{self, Api};
use crate::audio::{Audio, Listen};
use crate::gfx::{self, Shader};
use crate::inside::{Inside, Status};
use crate::model::*;
use crate::store::Store;
use crate::{demo, theme, ui as views};
use eframe::egui::{self, Color32, Key, TextureHandle, ViewportCommand};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene { Home, Search, Library, History }
impl Scene {
    /// The pages listed in the sidebar, in order.
    pub const NAV: [Scene; 4] = [Scene::Home, Scene::Search, Scene::Library, Scene::History];
    pub fn label(self) -> &'static str {
        match self { Scene::Home => "Home", Scene::Search => "Search", Scene::Library => "Your Library", Scene::History => "History" }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Drawer { Queue, Devices, Song, Sleep, Account }

#[derive(Default)]
pub struct Palette { pub open: bool, pub query: String, pub selected: usize, pub sent: String, pub changed: Option<Instant>, pub focus: bool }

struct Cover { tex: TextureHandle, pal: [Color32; 3], seen: Instant }

pub struct App {
    pub store: Store,
    api: Api,
    events: Receiver<Event>,
    pub audio: Audio,
    pub shader: Option<Arc<Shader>>,

    pub user: Option<String>,
    pub pb: Playback,
    progress_at: Instant,
    pub library: Vec<Collection>,
    pub open: Option<(Collection, Vec<Track>)>,
    pub loading: Option<String>,
    play_when_loaded: Option<String>,
    refresh_devices_at: Option<Instant>,
    pub queue: Vec<Track>,
    pub devices: Vec<Device>,
    pub results: (String, Vec<Track>, Vec<Collection>),
    pub lyrics: Option<(String, Option<Lyrics>)>,
    pub liked: HashMap<String, bool>,
    art: HashMap<String, Cover>,
    art_requested: HashSet<String>,
    pub colors: [Color32; 3],

    pub scene: Scene,
    pub drawer: Option<Drawer>,
    pub palette: Palette,
    pub filter: String,
    pub toasts: Vec<(String, Instant)>,
    /// Recent messages, newest last, for the bell.
    pub notices: Vec<String>,
    pub unread: bool,
    /// Song that autoplay has already queued something after.
    autoplayed: String,
    pub mini: bool,
    pub sleep_at: Option<Instant>,
    sleep_volume: Option<u8>,
    volume_set: Option<Instant>,
    /// When to ask for the queue, and whether a song is liked; put off while things keep changing.
    queue_due: Option<Instant>,
    liked_due: Option<(Instant, String)>,
    /// The song at whose end the wall last chose the next one.
    wall_took: String,
    /// The part of a percent that a slow drag or scroll hasn't added up to yet.
    pub volume_rest: f32,
    pub ab: (Option<u32>, Option<u32>),
    listened_ms: f32,
    skip_guard: Instant,
    /// How often the screen shows a new picture, and when that was last looked up.
    refresh: (u32, Option<Instant>),
    pub client_id_input: String,
    shot_pending: u8,
    shot: Arc<std::sync::Mutex<Option<Arc<egui::ColorImage>>>>,

    pub juke: views::jukebox::State,
    pub lyric_scroll: f32,
    /// Home's side card shows the queue instead of the lyrics.
    /// Next Up is part of the page: a wide Home.
    pub side_fits: bool,
    /// How far the right-hand cards have slid away, 0 to 1.
    pub side_slide: f32,
    /// The same for the lyrics and Next Up on their own.
    pub card_slide: [f32; 2],
    /// Width the left sidebar has right now, on its way to the chosen one.
    pub side_width: f32,
    /// How flat the player lies, 0 (leaning) to 1.
    pub deck_flat: f32,
    /// Spotify's own player running inside this app.
    pub inside: Arc<Inside>,
    /// Panels leaning in this frame, and how far past their sides they still catch the pointer.
    pub leans: Vec<(views::lean::Lean, f32)>,
    /// The whole list last sent to play. Spotify itself only tells the next twenty.
    lineup: Vec<Track>,
    pub updater: crate::update::Updater,
    update_checked: Option<Instant>,
    /// Shuffle's wall is up in place of the jukebox, and when it was last switched by hand.
    pub wall: bool,
    pub wall_set: Instant,
    /// One album opened from the wall stands in front of it.
    pub peek: bool,
    /// When the song last changed.
    pub changed_at: Option<Instant>,
    /// Big screen mode: wanted, on screen since, and whether it came up by itself.
    pub big: bool,
    big_since: Option<Instant>,
    big_auto: bool,
    was_full: bool,
    /// The last use of keys or mouse, the last mouse movement, and how far the mouse has gone lately.
    last_input: Instant,
    pub last_move: Instant,
    nudge: f32,
    awake: bool,
    /// The lyrics are opened out over the middle of Home.
    pub lyrics_big: bool,
    /// Songs of collections the pages show, loaded on demand (by collection id).
    pub cache: HashMap<String, Vec<Track>>,
    wanted: HashSet<String>,
    /// The library page is showing the collection in `open`.
    pub detail: bool,
    /// ...as a plain list of an artist's songs rather than their page.
    pub artist_songs: bool,
    /// Where Back leads: scene, and the collection that was open there.
    trail: Vec<(Scene, Option<(Collection, bool)>)>,
    /// Artist pages by id; `None` for one that couldn't be loaded.
    pub artists: HashMap<String, Option<Box<Artist>>>,
    /// The song last taken out of a playlist, for Undo.
    pub removed: Option<(Collection, usize, Track, Instant)>,
    demo_plays: Vec<crate::store::Play>,
    pub search_query: String,

    // Demo mode state.
    demo_queue: Vec<Track>,
    demo_index: usize,
    demo_picks: usize,
    /// How the last try at playing on this computer went, and whether it is over.
    pub here: Option<(String, bool)>,
    last_save: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        theme::style(&cc.egui_ctx);
        let (shader, shader_error) = match cc.gl.as_ref().map(|gl| Shader::new(gl)) {
            Some(Ok(s)) => (Some(Arc::new(s)), None),
            Some(Err(e)) => (None, Some(e)),
            None => (None, Some("no OpenGL context".into())),
        };
        if let Some(e) = &shader_error { log::error!("shader: {e}"); }
        let (tx, events) = channel();
        let inside: Arc<Inside> = Default::default();
        let ctx = cc.egui_ctx.clone();
        let api = {
            let inside = inside.clone();
            api::spawn(tx, Arc::new(move || ctx.request_repaint()), inside)
        };
        let store = Store::load();
        let mut audio = Audio::new();
        audio.listen_to(Listen::Off);
        let mut app = Self {
            client_id_input: store.client_id.clone(),
            store, api, inside, events, audio, shader,
            user: None, pb: Playback::default(), progress_at: Instant::now(),
            library: demo::library(), open: None, loading: None, play_when_loaded: None, refresh_devices_at: None, queue: Vec::new(), devices: Vec::new(),
            results: Default::default(), lyrics: None, liked: HashMap::new(), art: HashMap::new(),
            art_requested: HashSet::new(),
            colors: [Color32::from_rgb(150, 90, 255), Color32::from_rgb(255, 70, 160), Color32::from_rgb(40, 210, 255)],
            scene: Scene::Home, drawer: None, palette: Palette::default(), filter: String::new(), toasts: Vec::new(), notices: Vec::new(), unread: false, autoplayed: String::new(),
            mini: false, sleep_at: None, sleep_volume: None, volume_set: None, queue_due: None, liked_due: None, wall_took: String::new(), volume_rest: 0.0, ab: (None, None),
            listened_ms: 0.0, skip_guard: Instant::now(), refresh: (0, None), shot_pending: 0, shot: Default::default(),
            juke: Default::default(), lyric_scroll: 0.0, side_fits: false, side_slide: 0.0, card_slide: [0.0; 2], side_width: 212.0, deck_flat: 0.0, leans: Vec::new(), lineup: Vec::new(), updater: Default::default(), update_checked: None, peek: false, wall: false, wall_set: Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now), changed_at: None, big: false, big_since: None, big_auto: false, was_full: false, last_input: Instant::now(), last_move: Instant::now(), nudge: 0.0, awake: false, lyrics_big: false, cache: HashMap::new(), wanted: HashSet::new(), detail: false, artist_songs: false, trail: Vec::new(), artists: HashMap::new(), removed: None, demo_plays: Vec::new(), search_query: String::new(),
            demo_queue: Vec::new(), demo_index: 0, demo_picks: 0, here: None, last_save: Instant::now(),
        };
        app.start_demo();
        if crate::paths::config().is_some_and(|d| d.join("session.json").exists()) {
            app.pb.playing = false;
            app.toast("Reconnecting to Spotify…");
        }
        app
    }

    pub fn is_demo(&self) -> bool { self.user.is_none() }

    fn start_demo(&mut self) {
        self.library = demo::library();
        self.demo_plays = demo::history();
        self.demo_queue = demo::tracks();
        self.lineup = demo::tracks();
        self.demo_index = 0;
        self.demo_picks = 0;
        self.juke = Default::default();
        self.pb = Playback { volume: 75, playing: true, device: Some(Device { id: "demo".into(), name: "Demo mode".into(), kind: "Computer".into(), active: true, volume: 75 }), ..Default::default() };
        self.demo_load(0);
    }

    fn demo_load(&mut self, i: usize) {
        if self.demo_queue.is_empty() { return; }
        self.demo_index = i % self.demo_queue.len();
        let t = self.demo_queue[self.demo_index].clone();
        self.queue = self.demo_queue.iter().cycle().skip(self.demo_index + 1).take(20).cloned().collect();
        let mut pb = self.pb.clone();
        pb.track = Some(t);
        pb.progress_ms = 0;
        self.apply_playback(pb);
    }

    pub fn progress(&self) -> u32 {
        let mut p = self.pb.progress_ms;
        if self.pb.playing {
            p = p.saturating_add((self.progress_at.elapsed().as_secs_f32() * 1000.0) as u32);
        }
        p.min(self.pb.track.as_ref().map_or(0, |t| t.duration_ms))
    }

    pub fn toast(&mut self, s: impl Into<String>) {
        let s = s.into();
        self.notices.push(s.clone());
        if self.notices.len() > 12 { self.notices.remove(0); }
        self.unread = true;
        self.toasts.push((s, Instant::now()));
        if self.toasts.len() > 4 { self.toasts.remove(0); }
    }

    /// Route a command to Spotify, or act it out locally in demo mode.
    pub fn send(&mut self, cmd: Cmd) {
        // On the wall, skipping goes from card to card.
        if matches!(cmd, Cmd::Next) && views::wall::next(self) { return; }
        let demo_cmd = self.is_demo() && !matches!(cmd, Cmd::Login { .. } | Cmd::Logout | Cmd::LoadArt(_));
        if !demo_cmd {
            if matches!(cmd, Cmd::Queue(_) | Cmd::Shuffle(_) | Cmd::PlayUris { .. } | Cmd::PlayIn { .. } | Cmd::PlayContext(_)) { self.queue_due = Some(Instant::now() + Duration::from_millis(1500)); }
            let _ = self.api.tx.send(cmd);
            return;
        }
        let now = self.progress();
        match cmd {
            Cmd::Play | Cmd::Pause => {
                self.pb.playing = matches!(cmd, Cmd::Play);
                self.pb.progress_ms = now;
                self.progress_at = Instant::now();
            }
            Cmd::Next => {
                self.demo_picks = self.demo_picks.saturating_sub(1);
                self.demo_load(self.demo_index + 1);
            }
            Cmd::Prev if now > 3000 => self.send(Cmd::Seek(0)),
            Cmd::Prev => self.demo_load(self.demo_index + self.demo_queue.len() - 1),
            Cmd::Seek(ms) => { self.pb.progress_ms = ms; self.progress_at = Instant::now(); }
            Cmd::Volume(v) => self.pb.volume = v,
            Cmd::Shuffle(s) => self.pb.shuffle = s,
            Cmd::Repeat(r) => self.pb.repeat = r,
            Cmd::PlayUris { uris, start } => {
                let all = demo::tracks();
                self.demo_queue = uris.iter().filter_map(|u| all.iter().find(|t| &t.uri == u).cloned()).collect();
                self.pb.playing = true;
                self.demo_picks = 0;
                self.juke.picks.clear();
                self.demo_load(start);
            }
            Cmd::PlayContext(uri) => {
                if let Some(c) = self.library.iter().find(|c| c.uri == uri) {
                    self.demo_queue = self.demo_tracks(c);
                    self.pb.playing = true;
                    self.demo_picks = 0;
                    self.juke.picks.clear();
                    self.demo_load(0);
                }
            }
            Cmd::Queue(uri) => {
                if let Some(t) = demo::tracks().into_iter().find(|t| t.uri == uri) {
                    self.demo_queue.insert((self.demo_index + 1 + self.demo_picks).min(self.demo_queue.len()), t.clone());
                    self.queue.insert(self.demo_picks.min(self.queue.len()), t);
                    self.demo_picks += 1;
                }
            }
            Cmd::LoadTracks(c) => { let tracks = self.demo_tracks(&c); self.loading = None; self.open = Some((c, tracks)); }
            Cmd::Search(q) => {
                let l = q.to_lowercase();
                let tracks = demo::tracks().into_iter().filter(|t| format!("{} {} {}", t.name, t.artist_line(), t.album).to_lowercase().contains(&l)).take(12).collect();
                let cols = self.library.clone().into_iter().filter(|c| c.name.to_lowercase().contains(&l)).take(6).collect();
                self.results = (q, tracks, cols);
            }
            Cmd::SetLiked { uri, liked } => { self.liked.insert(uri, liked); }
            Cmd::LoadLyrics(t) => self.lyrics = Some((t.id, Some(demo::lyrics()))),
            Cmd::LoadArtist(c) => { self.artists.insert(c.id.clone(), Some(Box::new(demo::artist(&c)))); }
            _ => {}
        }
    }

    fn apply_playback(&mut self, mut pb: Playback) {
        let new_id = pb.track.as_ref().map(|t| t.id.clone());
        let old = self.pb.track.clone();
        // A song on repeat counts again each time it starts over.
        let restarted = pb.progress_ms < 5000
            && old.as_ref().is_some_and(|t| Some(&t.id) == new_id.as_ref() && self.listened_ms > t.duration_ms as f32 * 0.8);
        if restarted {
            if let Some(t) = &old { if !self.is_demo() { self.store.record(t, self.listened_ms as u32); } }
            self.listened_ms = 0.0;
        }
        if old.as_ref().map(|t| &t.id) != new_id.as_ref() {
            if let Some(t) = &old {
                if !self.is_demo() && self.listened_ms >= 30_000.0_f32.min(t.duration_ms as f32 * 0.5) {
                    self.store.record(t, self.listened_ms as u32);
                }
            }
            self.listened_ms = 0.0;
            self.ab = (None, None);
            self.lyric_scroll = 0.0;
            self.changed_at = Some(Instant::now());
            if let Some(t) = pb.track.clone() {
                self.juke.started(&t.id);
                if let Some(url) = &t.art_url { self.want_art(url.clone()); }
                self.lyrics = None;
                self.send(Cmd::LoadLyrics(t.clone()));
                if !self.is_demo() {
                    // Only once a song stays on, and only if it isn't known already.
                    let known = self.liked.contains_key(&t.uri) || self.cache.get("liked").is_some_and(|l| l.iter().any(|x| x.id == t.id));
                    if known { self.liked.entry(t.uri.clone()).or_insert(true); }
                    self.liked_due = (!known).then(|| (Instant::now() + Duration::from_millis(1500), t.uri.clone()));
                }
                if let Some(&(intro, _)) = self.store.trims.get(&t.id) {
                    if pb.progress_ms < intro { pb.progress_ms = intro; self.send(Cmd::Seek(intro)); }
                }
            }
        }
        // Shuffle turned on in Spotify brings the wall up. Off doesn't take it down: Spotify also
        // reports that when a card is played, since the shuffled order comes from here.
        if pb.shuffle && !self.pb.shuffle && self.juke.solo().is_none() && self.wall_set.elapsed() > Duration::from_secs(6) { self.wall = true; }
        // An album started from the phone, or still on from last time.
        if let Some(t) = &pb.track && pb.context != self.pb.context && !pb.shuffle && !self.wall && pb.context.as_ref().is_some_and(|c| *c == format!("spotify:album:{}", t.album_id)) && self.juke.solo().is_none() {
            self.juke.put_on(&views::backcover::album_of(t));
        }
        // The built-in player doesn't say which songs are explicit; the lists do.
        if let Some(t) = &mut pb.track && !t.explicit { t.explicit = self.queue.iter().chain(&self.lineup).chain(&self.juke.all).chain(&self.pb.track).any(|x| x.id == t.id && x.explicit); }
        let changed = self.pb.track.as_ref().map(|t| &t.id) != pb.track.as_ref().map(|t| &t.id);
        let theirs = if self.plays_inside(&pb) { self.inside.volume() } else { pb.volume };
        pb.volume = settled_volume(self.pb.volume, theirs, self.volume_set.map(|t| t.elapsed()));
        self.pb = pb;
        self.progress_at = Instant::now();
        if changed {
            // What's next begins after the song that has just begun, before Spotify gets to say so.
            if !self.is_demo() {
                let at = self.pb.track.as_ref().and_then(|t| self.queue.iter().position(|q| q.id == t.id));
                if let Some(i) = at { self.queue.drain(..=i); }
                // Spotify need only be asked when that leaves us guessing.
                if at.is_none() || self.queue.len() < 5 { self.queue_due = Some(Instant::now() + Duration::from_millis(1200)); }
            }
            self.juke.asked = None;
            // A list we no longer know the place in says nothing about what's next.
            if !self.pb.track.as_ref().is_some_and(|t| self.lineup.iter().any(|x| x.id == t.id) || self.juke.picks.iter().any(|x| x.id == t.id)) && !self.is_demo() { self.lineup.clear(); }
            views::jukebox::song_changed(self);
        }
    }

    pub fn want_art(&mut self, url: String) {
        if self.art.contains_key(&url) || !self.art_requested.insert(url.clone()) { return; }
        if !url.starts_with("demo:") { let _ = self.api.tx.send(Cmd::LoadArt(url)); }
    }

    fn add_art(&mut self, ctx: &egui::Context, url: String, w: usize, h: usize, rgba: &[u8]) {
        if rgba.len() != w * h * 4 || w == 0 { return; }
        let pal = theme::palette(rgba);
        // Keep textures modest: a big library can put hundreds of covers on screen.
        let img = match image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w as u32, h as u32, rgba) {
            Some(full) if w.max(h) > 640 => {
                let small = image::imageops::thumbnail(&full, 640, 640);
                egui::ColorImage::from_rgba_unmultiplied([640, 640], small.as_raw())
            }
            _ => egui::ColorImage::from_rgba_unmultiplied([w, h], rgba),
        };
        let tex = ctx.load_texture(&url, img, egui::TextureOptions::LINEAR);
        self.art.insert(url, Cover { tex, pal, seen: Instant::now() });
    }
    /// Let go of covers nobody has looked at for a while; they are on disk if they're wanted again.
    fn forget_covers(&mut self) {
        const KEEP: usize = 160;
        if self.art.len() <= KEEP { return; }
        let mut old: Vec<(Instant, String)> = self.art.iter().filter(|(_, c)| c.seen.elapsed() > Duration::from_secs(20)).map(|(u, c)| (c.seen, u.clone())).collect();
        old.sort();
        for (_, url) in old.into_iter().take(self.art.len() - KEEP) {
            self.art.remove(&url);
            self.art_requested.remove(&url);
        }
    }

    /// Texture for a cover, requesting it if we don't have it yet.
    pub fn cover(&mut self, ctx: &egui::Context, url: Option<&str>) -> Option<egui::TextureId> {
        let url = url?;
        if let Some(c) = self.art.get_mut(url) { c.seen = Instant::now(); return Some(c.tex.id()); }
        if let Some(i) = url.strip_prefix("demo:").and_then(|s| s.parse::<usize>().ok()) {
            self.add_art(ctx, url.into(), 384, 384, &demo::cover(i));
            return self.art.get(url).map(|a| a.tex.id());
        }
        self.want_art(url.into());
        None
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                Event::LoggedIn { user } => {
                    self.toast(format!("Connected as {user}"));
                    self.user = Some(user);
                    self.here = None;
                    self.pb = Playback::default();
                    self.juke = Default::default();
                    self.cache.clear(); self.artists.clear(); self.trail.clear(); self.removed = None; self.wanted.clear(); self.detail = false; self.search_query.clear();
                    self.library.clear(); self.queue.clear(); self.open = None; self.liked.clear(); self.lyrics = None;
                    self.results = Default::default();
                    self.audio.set_demo(false, 0, 0.0);
                    self.audio.listen_to(self.listening());
                    self.send(Cmd::LoadLibrary);
                    self.send(Cmd::LoadDevices);
                    if self.store.inside {
                        // A sign-in from before this existed has to be renewed; the browser opens for that once.
                        let ask = !std::mem::replace(&mut self.store.asked_inside, true);
                        self.store.dirty = true;
                        self.send(Cmd::Inside { on: true, volume: self.start_volume(), ask });
                    }
                }
                Event::LoggedOut => {
                    self.play_when_loaded = None;
                    self.inside.stop();
                    if self.user.take().is_some() {
                        self.audio.listen_to(Listen::Off);
                        self.open = None;
                        self.cache.clear(); self.artists.clear(); self.trail.clear(); self.removed = None; self.wanted.clear(); self.detail = false; self.search_query.clear();
                        self.start_demo();
                        self.toast("Disconnected. Back in demo mode.");
                    }
                }
                _ if self.is_demo() && !matches!(ev, Event::Art { .. } | Event::Toast(_)) => {}
                Event::Playback(pb) => self.apply_playback(pb),
                Event::Library(l) => self.library = l,
                Event::Tracks { collection, tracks } => {
                    self.cache.insert(collection.id.clone(), tracks.clone());
                    if self.loading.as_deref() == Some(collection.id.as_str()) { self.loading = None; }
                    self.juke.receive(&collection.id, tracks.clone());
                    if self.play_when_loaded.as_deref() == Some(collection.id.as_str()) {
                        self.play_when_loaded = None;
                        if !tracks.is_empty() { self.play_list(&tracks, 0); }
                    }
                    if self.open.as_ref().is_some_and(|(c, _)| c.id == collection.id) { self.open = Some((collection, tracks)); }
                }
                Event::SearchResults { query, tracks, collections } => {
                    if query == self.palette.sent || query == self.search_query { self.results = (query, tracks, collections); }
                }
                Event::Artist { id, artist } => { self.artists.insert(id, artist); }
                Event::Queue(q) => self.queue = if let Some(cards) = views::wall::ahead(self) { cards } else if self.pb.shuffle || self.pb.repeat == Repeat::Track { q } else { whole_queue(q, self.pb.track.as_ref(), &self.lineup) },
                Event::Here { message, done } => { if done { self.toast(message.clone()); } self.here = Some((message, done)); }
                Event::Devices(d) => self.devices = d,
                Event::Liked { uri, liked } => { self.liked.insert(uri, liked); }
                Event::Lyrics { track_id, lyrics } => {
                    if self.pb.track.as_ref().is_some_and(|t| t.id == track_id) { self.lyrics = Some((track_id, lyrics)); }
                }
                Event::Art { url, width, height, rgba } => self.add_art(ctx, url, width, height, &rgba),
                Event::Toast(s) => self.toast(s),
            }
        }
    }

    // ----- user actions -----

    pub fn toggle_play(&mut self) { self.send(if self.pb.playing { Cmd::Pause } else { Cmd::Play }); self.flip_optimistic(); }
    fn flip_optimistic(&mut self) {
        if !self.is_demo() {
            self.pb.progress_ms = self.progress();
            self.progress_at = Instant::now();
            self.pb.playing = !self.pb.playing;
        }
    }
    pub fn seek(&mut self, ms: u32) {
        self.send(Cmd::Seek(ms));
        self.pb.progress_ms = ms;
        self.progress_at = Instant::now();
    }
    fn plays_inside(&self, pb: &Playback) -> bool { pb.device.as_ref().is_some_and(|d| self.inside.device().as_ref() == Some(&d.id)) }
    fn start_volume(&self) -> u8 { if self.store.loudness > 0 { self.store.loudness } else { 50 } }
    pub fn set_volume(&mut self, v: u8) {
        self.pb.volume = v;
        self.volume_set = Some(Instant::now());
        if self.plays_inside(&self.pb) {
            self.inside.set_volume(v);
            // Falling asleep isn't a choice of volume.
            if self.sleep_volume.is_none() && v > 0 { self.store.loudness = v; self.store.dirty = true; }
        } else { self.send(Cmd::Volume(v)); }
    }
    /// Up or down by this many percent, keeping the fraction for next time.
    pub fn nudge_volume(&mut self, by: f32) {
        let want = self.pb.volume as f32 + self.volume_rest + by;
        let v = want.clamp(0.0, 100.0).round();
        self.volume_rest = (want.clamp(0.0, 100.0) - v).clamp(-0.5, 0.5);
        if v as u8 != self.pb.volume { self.set_volume(v as u8); }
    }

    pub fn toggle_like(&mut self) {
        let Some(t) = self.pb.track.clone() else { return };
        let liked = !self.liked.get(&t.uri).copied().unwrap_or(false);
        self.liked.insert(t.uri.clone(), liked);
        self.send(Cmd::SetLiked { uri: t.uri, liked });
    }

    /// A new, empty private playlist.
    pub fn create_playlist(&mut self) {
        let name = format!("My Playlist #{}", self.library.iter().filter(|c| c.kind == Kind::Playlist).count() + 1);
        if !self.is_demo() { self.send(Cmd::CreatePlaylist(name)); return; }
        let id = format!("mine-{}", self.library.len());
        self.cache.insert(id.clone(), Vec::new());
        self.toast(format!("Created “{name}” (demo, not saved)"));
        self.library.push(Collection { kind: Kind::Playlist, uri: format!("demo:{id}"), id, name, subtitle: "Demo playlist".into(), art_url: None, access: Access::Full });
    }

    pub fn cycle_repeat(&mut self) {
        let r = match self.pb.repeat { Repeat::Off => Repeat::Context, Repeat::Context => Repeat::Track, Repeat::Track => Repeat::Off };
        self.pb.repeat = r;
        self.send(Cmd::Repeat(r));
    }

    pub fn set_lineup(&mut self, list: Vec<Track>) { self.lineup = list; }
    pub fn play_list(&mut self, tracks: &[Track], start: usize) {
        let skip: usize = tracks.iter().take(start).filter(|t| self.store.is_blocked(t)).count();
        let list: Vec<&Track> = tracks.iter().filter(|t| !self.store.is_blocked(t)).collect();
        if list.is_empty() { self.toast("Everything here is blocked"); return; }
        let start = (start - skip).min(list.len() - 1);
        // Send it whole so Previous works. Spotify rejects huge lists, so those begin at the chosen song.
        let (list, start) = if list.len() <= 400 { (&list[..], start) } else { (&list[start..], 0) };
        let uris: Vec<String> = list.iter().take(400).map(|t| t.uri.clone()).collect();
        self.lineup = list.iter().take(400).map(|t| (*t).clone()).collect();
        self.juke.off_course(true);
        // Playing something in order from another page puts the wall away; on Home it stays as it is.
        if self.scene != Scene::Home { (self.wall, self.wall_set) = (false, Instant::now()); }
        if !self.is_demo() && self.pb.shuffle { self.send(Cmd::Shuffle(false)); }
        self.send(Cmd::PlayUris { uris, start });
    }

    /// Skip ahead to a song in Next Up, keeping everything after it.
    pub fn play_next_up(&mut self, i: usize) {
        let Some(t) = self.queue.get(i).cloned() else { return };
        if views::wall::jump(self, &t) { return; }
        let added = self.juke.picks.iter().any(|p| p.id == t.id);
        if let Some(context) = self.pb.context.clone().filter(|_| !added) {
            self.juke.off_course(true);
            return self.send(Cmd::PlayIn { context, uri: t.uri });
        }
        // Look after the playing song first, as a song can be in a list twice.
        let now = self.pb.track.as_ref().and_then(|p| self.lineup.iter().position(|x| x.id == p.id)).unwrap_or(0);
        let place = self.lineup.iter().skip(now).position(|x| x.id == t.id).map(|k| now + k).or_else(|| self.lineup.iter().position(|x| x.id == t.id));
        match place.filter(|_| !added) {
            Some(at) => { let list = self.lineup.clone(); self.play_list(&list, at); }
            None => { let list = self.queue.clone(); self.play_list(&list, i); }
        }
    }

    /// Line a song up to play next, or start it right away if nothing is on.
    pub fn queue_track(&mut self, t: &Track) {
        if self.store.is_blocked(t) { return self.toast(format!("{} is on your never-play list", t.name)); }
        if self.pb.track.is_none() { return self.send(Cmd::PlayUris { uris: vec![t.uri.clone()], start: 0 }); }
        self.send(Cmd::Queue(t.uri.clone()));
        self.toast(format!("Added “{}” to the queue", t.name));
        self.juke.picks.push(t.clone());
    }

    pub fn shuffle_play(&mut self, tracks: &[Track]) {
        let v = self.store.shuffle_tracks(tracks);
        self.play_list(&v, 0);
        self.toast(format!("Shuffled: {}", self.store.shuffle.label()));
    }

    pub fn cycle_shuffle_mode(&mut self) {
        self.store.shuffle = self.store.shuffle.next();
        self.store.dirty = true;
        let l = self.store.shuffle.label();
        self.toast(format!("Shuffle style: {l}"));
    }

    fn demo_tracks(&self, c: &Collection) -> Vec<Track> { self.cache.get(&c.id).cloned().unwrap_or_else(|| demo::collection_tracks(c)) }

    /// Finished listens, oldest first.
    pub fn plays(&self) -> &[crate::store::Play] { if self.is_demo() { &self.demo_plays } else { &self.store.history } }

    pub fn open_album(&mut self, t: &Track) {
        let c = self.library.iter().find(|c| c.kind == Kind::Album && c.id == t.album_id).cloned();
        self.open_collection(c.unwrap_or_else(|| views::backcover::album_of(t)));
    }
    pub fn open_artist(&mut self, t: &Track) {
        let Some(id) = t.artist_ids.first().filter(|i| !i.is_empty()).cloned() else { self.toast("No page for this artist"); return };
        let c = self.library.iter().find(|c| c.kind == Kind::Artist && c.id == id).cloned();
        self.open_collection(c.unwrap_or_else(|| Collection {
            kind: Kind::Artist, uri: format!("spotify:artist:{id}"), id, name: t.artists.first().cloned().unwrap_or_default(),
            subtitle: "Artist".into(), art_url: None, access: Access::View,
        }));
    }
    /// From an artist's page to the plain list of their songs.
    pub fn open_artist_songs(&mut self) {
        let Some((c, _)) = self.open.clone() else { return };
        self.leave();
        self.artist_songs = true;
        self.load_open(c);
    }

    /// Remember this place for `back`.
    fn leave(&mut self) {
        let open = self.open.as_ref().filter(|_| self.detail && self.scene == Scene::Library).map(|o| (o.0.clone(), self.artist_songs));
        self.trail.push((self.scene, open));
        if self.trail.len() > 40 { self.trail.remove(0); }
    }
    pub fn back(&mut self) {
        let (scene, open) = self.trail.pop().unwrap_or((Scene::Library, None));
        self.scene = scene;
        self.filter.clear();
        self.detail = open.is_some();
        if let Some((c, songs)) = open { self.artist_songs = songs; self.load_open(c); }
    }

    // ----- playlist editing: shown at once, then sent to Spotify, which reloads the list if it disagrees -----

    fn with_playlist(&mut self, id: &str, change: impl Fn(&mut Vec<Track>)) {
        if self.is_demo() && !self.cache.contains_key(id) && let Some(c) = self.library.iter().find(|c| c.id == id) {
            self.cache.insert(id.into(), demo::collection_tracks(c));
        }
        if let Some(v) = self.cache.get_mut(id) { change(v); }
        if let Some((c, v)) = &mut self.open && c.id == id { change(v); }
    }
    pub fn add_to_playlist(&mut self, c: &Collection, t: &Track) {
        self.with_playlist(&c.id, |v| v.push(t.clone()));
        if self.is_demo() { self.toast(format!("Added to “{}” (demo, not saved)", c.name)); }
        self.send(Cmd::AddToPlaylist { playlist_id: c.id.clone(), uri: t.uri.clone() });
    }
    pub fn remove_song(&mut self, c: &Collection, index: usize, t: &Track) {
        self.with_playlist(&c.id, |v| if index < v.len() { v.remove(index); });
        self.removed = Some((c.clone(), index, t.clone(), Instant::now()));
        self.send(Cmd::RemoveFromPlaylist { list: c.clone(), index, uri: t.uri.clone() });
    }
    pub fn undo_remove(&mut self) {
        let Some((c, to, t, _)) = self.removed.take() else { return };
        self.with_playlist(&c.id, |v| v.insert(to.min(v.len()), t.clone()));
        self.send(Cmd::InsertInPlaylist { list: c, to, uri: t.uri });
    }
    /// Move a song so that it ends up at `to`.
    pub fn move_song(&mut self, c: &Collection, from: usize, to: usize, t: &Track) {
        if from == to { return; }
        self.with_playlist(&c.id, |v| if from < v.len() { let t = v.remove(from); v.insert(to.min(v.len()), t); });
        self.removed = None;
        self.send(Cmd::MoveInPlaylist { list: c.clone(), from, to, uri: t.uri.clone() });
    }
    pub fn rename_playlist(&mut self, id: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() { return; }
        for c in &mut self.library { if c.id == id { c.name = name.into(); } }
        if let Some((c, _)) = &mut self.open && c.id == id { c.name = name.into(); }
        self.send(Cmd::RenamePlaylist { id: id.into(), name: name.into() });
    }

    /// Show a collection on the library page: an artist's page, or the songs of anything else.
    pub fn open_collection(&mut self, c: Collection) {
        self.leave();
        self.artist_songs = false;
        self.filter.clear();
        self.scene = Scene::Library;
        self.detail = true;
        self.drawer = None;
        self.load_open(c);
    }

    fn load_open(&mut self, c: Collection) {
        if c.kind == Kind::Artist && !self.artist_songs {
            self.open = Some((c.clone(), Vec::new()));
            if !self.artists.get(&c.id).is_some_and(|a| a.is_some()) { self.artists.remove(&c.id); self.send(Cmd::LoadArtist(c)); }
            return;
        }
        // What we already have is shown while it is looked up again.
        let known = self.cache.get(&c.id).cloned().unwrap_or_default();
        self.loading = Some(c.id.clone());
        self.open = Some((c.clone(), known));
        self.send(Cmd::LoadTracks(c));
    }

    pub fn play_collection(&mut self, c: &Collection) {
        crate::ui::jukebox::load(self, c);
        match c.kind {
            Kind::Playlist | Kind::Album | Kind::Artist => {
                // The wall may be up while Spotify itself has shuffle off.
                if self.wall && !self.pb.shuffle { self.send(Cmd::Shuffle(true)); }
                if c.kind == Kind::Album && let Some(t) = self.cache.get(&c.id) { self.lineup = t.clone(); }
                self.send(Cmd::PlayContext(c.uri.clone()));
            }
            _ => {
                if self.is_demo() {
                    let tracks = self.demo_tracks(c);
                    self.play_list(&tracks, 0);
                } else if let Some(tracks) = self.cache.get(&c.id).cloned().filter(|t| !t.is_empty()) {
                    self.play_list(&tracks, 0);
                } else {
                    self.play_when_loaded = Some(c.id.clone());
                    self.send(Cmd::LoadTracks(c.clone()));
                }
            }
        }
    }

    /// A collection's songs for a page to show. Asks for them once; empty until they arrive.
    pub fn tracks_of(&mut self, c: &Collection) -> Vec<Track> {
        if self.is_demo() { return self.demo_tracks(c); }
        if let Some(t) = self.cache.get(&c.id) { return t.clone(); }
        if self.wanted.insert(c.id.clone()) { self.send(Cmd::LoadTracks(c.clone())); }
        Vec::new()
    }

    /// The first collection of a kind (Liked, Top, Recent) and its songs.
    pub fn songs_of_kind(&mut self, kind: Kind) -> (Option<Collection>, Vec<Track>) {
        let c = self.library.iter().find(|c| c.kind == kind).cloned();
        let t = c.as_ref().map(|c| self.tracks_of(c)).unwrap_or_default();
        (c, t)
    }

    pub fn search(&mut self, q: &str) {
        self.search_query = q.trim().to_string();
        self.results = Default::default();
        if !self.search_query.is_empty() { self.send(Cmd::Search(self.search_query.clone())); }
    }

    pub fn go(&mut self, scene: Scene) {
        self.detail = false;
        self.trail.clear();
        self.peek = false;
        self.scene = scene;
        self.drawer = None;
    }

    /// Slide Home's lyrics and queue cards away, or back.
    pub fn toggle_side(&mut self) {
        let hide = !(self.store.lyrics_hidden && self.store.next_hidden);
        (self.store.lyrics_hidden, self.store.next_hidden, self.store.dirty) = (hide, hide, true);
    }
    /// Slide one of the two cards away or back.
    pub fn toggle_lyrics_card(&mut self) {
        // Opened out in the middle, they come back to their place first.
        self.store.lyrics_hidden = !std::mem::take(&mut self.lyrics_big) && !self.store.lyrics_hidden;
        self.store.dirty = true;
    }
    pub fn toggle_next_card(&mut self) {
        self.store.next_hidden = !self.store.next_hidden;
        self.store.dirty = true;
        if !self.store.next_hidden { self.send(Cmd::LoadQueue); }
    }
    /// Are the lyrics, and Next Up, missing from the column on the right?
    pub fn side_gone(&self) -> [bool; 2] { [self.store.lyrics_hidden || self.lyrics_big, self.store.next_hidden] }

    /// Get sound out of this computer; if nothing was on, start with the record at the front.
    pub fn play_here(&mut self) {
        if self.here.as_ref().is_some_and(|h| !h.1) { return; }
        let front = self.juke.front.min(self.juke.songs.len());
        let mut fallback: Vec<String> = self.pb.track.iter().map(|t| t.uri.clone()).collect();
        fallback.extend(self.juke.songs[front..].iter().take(50).map(|t| t.uri.clone()).filter(|u| !u.is_empty()));
        self.here = Some(("Looking for Spotify on this computer…".into(), false));
        self.send(Cmd::PlayHere { fallback });
    }

    /// Where the sound is coming from, or why there isn't any. True if it needs attention.
    pub fn sound_status(&self) -> (String, bool) {
        if self.is_demo() { return ("Demo mode: no real songs".into(), true); }
        match &self.pb.device {
            Some(d) if self.pb.volume > 0 && self.inside.device().as_ref() == Some(&d.id) => ("Playing right here".into(), false),
            None if self.store.inside => match self.inside.status() {
                Status::Asking => ("Waiting for your okay in the browser".into(), true),
                Status::Starting => ("Getting ready to play…".into(), false),
                Status::Failed(_) => ("Can't play here yet: see why".into(), true),
                _ => ("Press play".into(), false),
            },
            None => ("Press play to open Spotify".into(), true),
            Some(d) if self.pb.volume == 0 => (format!("{} is muted", d.name), true),
            Some(d) => (format!("Playing on {}", d.name), false),
        }
    }

    pub fn listening(&self) -> Listen {
        if !self.store.capture { Listen::Off } else if self.store.hear_all { Listen::Everything } else { Listen::Spotify }
    }

    /// Play with or without the Spotify app.
    pub fn set_inside(&mut self, on: bool) {
        self.store.inside = on;
        self.store.dirty = true;
        self.send(Cmd::Inside { on: false, volume: 0, ask: false });
        if on { self.send(Cmd::Inside { on: true, volume: self.start_volume(), ask: true }); }
    }

    pub fn on_wall(&self) -> bool { self.wall && !self.peek }

    pub fn toggle_wall(&mut self) {
        // An album that is on is shuffled as it is: a wall of one cover would be no use.
        if self.juke.solo().is_some() {
            self.pb.shuffle = !self.pb.shuffle;
            self.toast(if self.pb.shuffle { "Shuffling this album" } else { "Playing this album in order" });
            return self.send(Cmd::Shuffle(self.pb.shuffle));
        }
        (self.wall, self.wall_set) = (!self.wall, Instant::now());
        self.pb.shuffle = self.wall;
        self.peek = false;
        self.juke.mix.clear();
        self.juke.find_playing();
        self.send(Cmd::Shuffle(self.wall));
    }

    pub fn toggle_deck(&mut self) { self.store.flat_deck = !self.store.flat_deck; self.store.dirty = true; }

    pub fn display_name(&self) -> String { self.user.clone().unwrap_or_else(|| "Guest".into()) }

    pub fn open_drawer(&mut self, d: Drawer) {
        // Home already has this list, so bring its side in or send it away instead of covering it with a copy.
        if d == Drawer::Queue && self.side_fits {
            self.drawer = None;
            self.toggle_next_card();
            return;
        }
        self.drawer = if self.drawer == Some(d) { None } else { Some(d) };
        match self.drawer {
            Some(Drawer::Queue) => self.send(Cmd::LoadQueue),
            Some(Drawer::Devices) => self.send(Cmd::LoadDevices),
            _ => {}
        }
    }

    pub fn block_track(&mut self, t: &Track) {
        self.store.blocked_tracks.insert(t.id.clone(), format!("{} — {}", t.name, t.artist_line()));
        self.store.dirty = true;
        self.toast(format!("Blocked “{}”", t.name));
        if self.pb.track.as_ref().is_some_and(|p| p.id == t.id) { self.send(Cmd::Next); }
    }
    pub fn block_artist(&mut self, name: &str) {
        self.store.blocked_artists.insert(name.to_string());
        self.store.dirty = true;
        self.toast(format!("Blocked {name}"));
        if self.pb.track.as_ref().is_some_and(|p| p.artists.iter().any(|a| a == name)) { self.send(Cmd::Next); }
    }

    pub fn add_bookmark(&mut self) {
        let Some(t) = &self.pb.track else { return };
        let at = self.progress();
        let v = self.store.bookmarks.entry(t.id.clone()).or_default();
        v.push(at); v.sort();
        self.store.dirty = true;
        self.toast(format!("Bookmarked {}", theme::mmss(at)));
    }

    pub fn cycle_ab(&mut self) {
        let p = self.progress();
        self.ab = match self.ab {
            (None, _) => (Some(p), None),
            (Some(a), None) if p > a + 1000 => (Some(a), Some(p)),
            _ => (None, None),
        };
        match self.ab {
            (Some(a), None) => self.toast(format!("Loop start {} — press again at the end", theme::mmss(a))),
            (Some(a), Some(b)) => self.toast(format!("Looping {} → {}", theme::mmss(a), theme::mmss(b))),
            _ => self.toast("Loop cleared"),
        }
    }

    pub fn set_sleep(&mut self, minutes: Option<u64>) {
        if let Some(v) = self.sleep_volume.take() { self.set_volume(v); }
        self.sleep_at = minutes.map(|m| Instant::now() + Duration::from_secs(m * 60));
        match minutes { Some(m) => self.toast(format!("Sleeping in {m} min")), None => self.toast("Sleep timer off") }
    }

    pub fn toggle_mini(&mut self, ctx: &egui::Context) {
        self.mini = !self.mini;
        let (size, level) = if self.mini { (egui::vec2(430.0, 140.0), egui::WindowLevel::AlwaysOnTop) } else { (egui::vec2(1360.0, 850.0), egui::WindowLevel::Normal) };
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
        self.drawer = None;
        self.palette.open = false;
    }

    /// Save a picture of the current scene (controls hidden) to the Pictures folder.
    pub fn snapshot(&mut self) { self.shot_pending = 3; self.drawer = None; self.palette.open = false; self.toasts.clear(); }
    pub fn hiding_ui_for_shot(&self) -> bool { self.shot_pending > 0 }

    pub fn open_palette(&mut self) {
        self.palette = Palette { open: true, focus: true, ..Default::default() };
        self.results = Default::default();
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        if self.shot_pending == 2 {
            let (slot, c) = (self.shot.clone(), ctx.clone());
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                *slot.lock().unwrap() = Some(img);
                c.request_repaint();
            })));
        }
        if self.shot_pending > 1 { self.shot_pending -= 1; }
        let img = self.shot.lock().unwrap().take();
        if let Some(img) = img {
            self.shot_pending = 0;
            let dir = dirs::picture_dir().or_else(dirs::home_dir).unwrap_or_default();
            let path = dir.join(format!("afterglow-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S")));
            let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b(), 255]).collect();
            match image::save_buffer(&path, &rgba, img.width() as u32, img.height() as u32, image::ExtendedColorType::Rgba8) {
                Ok(()) => self.toast(format!("Saved {}", path.display())),
                Err(e) => self.toast(format!("Couldn't save picture: {e}")),
            }
        }
    }

    /// Come in and out of big screen mode, by hand or because nobody has touched anything for a while.
    fn big_screen(&mut self, ctx: &egui::Context) {
        let (moved, pressed, focused) = ctx.input(|i| (
            i.pointer.delta().length(),
            i.events.iter().any(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. })),
            i.focused,
        ));
        if self.last_move.elapsed().as_secs_f32() > 1.0 { self.nudge = 0.0; }
        if moved > 0.0 { self.last_move = Instant::now(); self.nudge += moved; }
        if moved > 0.0 || pressed { self.last_input = Instant::now(); }
        let idle = self.store.big_after > 0 && self.last_input.elapsed() > Duration::from_secs(self.store.big_after as u64 * 60);
        if idle && !self.big && !self.mini && focused && self.pb.playing && self.drawer.is_none() && !self.palette.open {
            (self.big, self.big_auto) = (true, true);
        }
        // Came up by itself: a real nudge of the mouse puts everything back.
        if self.big && self.big_auto && self.big_since.is_some_and(|t| t.elapsed().as_secs_f32() > 1.5) && self.nudge > 14.0 { self.big = false; }
        if self.big != self.big_since.is_some() {
            if self.big {
                self.big_since = Some(Instant::now());
                self.was_full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.drawer = None;
                if !self.was_full { ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true)); }
            } else {
                (self.big_since, self.big_auto, self.nudge) = (None, false, 0.0);
                if !self.was_full { ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false)); }
            }
        }
        let awake = self.big && self.pb.playing;
        if awake != self.awake { self.awake = awake; keep_awake(awake); }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let (cmd_k, esc) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, Key::K), i.key_pressed(Key::Escape)));
        if cmd_k { self.big = false; if self.palette.open { self.palette.open = false } else { self.open_palette() } }
        if esc {
            if self.palette.open { self.palette.open = false; }
            else if self.big { self.big = false; }
            else if self.drawer.is_some() { self.drawer = None; }
            else if self.lyrics_big { self.lyrics_big = false; }
            else if self.juke.turned.is_some() { self.juke.turned = None; }
            else if self.wall && self.peek { self.peek = false; }
            else if ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)) { ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false)); }
        }
        if typing || self.palette.open { return; }
        let pressed: Vec<(Key, egui::Modifiers)> = ctx.input(|i| i.events.iter().filter_map(|e| match e {
            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)), _ => None }).collect());
        for (key, m) in pressed {
            if m.command || m.alt { continue; }
            // Keys that lead somewhere else leave the big screen first.
            if self.big && matches!(key, Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Q | Key::H | Key::M) { self.big = false; }
            if self.big && matches!(key, Key::F | Key::F11) { self.big = false; continue; }
            if self.scene == Scene::Home && !self.on_wall() && !self.big {
                if key == Key::ArrowRight && !m.shift { self.juke.flip(1); continue; }
                if key == Key::ArrowLeft && !m.shift { self.juke.flip(-1); continue; }
                if key == Key::Enter { views::jukebox::select(self, self.juke.front); continue; }
            }
            match key {
                Key::Space => self.toggle_play(),
                Key::ArrowRight if m.shift => self.send(Cmd::Next),
                Key::ArrowLeft if m.shift => self.send(Cmd::Prev),
                Key::ArrowRight => self.seek(self.progress() + 5000),
                Key::ArrowLeft => self.seek(self.progress().saturating_sub(5000)),
                Key::ArrowUp => self.set_volume(self.pb.volume.saturating_add(5).min(100)),
                Key::ArrowDown => self.set_volume(self.pb.volume.saturating_sub(5)),
                Key::Num1 => self.go(Scene::Home),
                Key::Num2 => self.go(Scene::Search),
                Key::Num3 => self.go(Scene::Library),
                Key::Num4 => self.go(Scene::History),
                Key::L => self.toggle_like(),
                Key::Q => self.open_drawer(Drawer::Queue),
                Key::S => self.cycle_shuffle_mode(),
                Key::R => self.cycle_repeat(),
                Key::B => self.add_bookmark(),
                Key::A => self.cycle_ab(),
                Key::H if self.scene == Scene::Home => self.toggle_side(),
                Key::T => self.toggle_deck(),
                Key::G => { self.big = !self.big; self.big_auto = false; }
                Key::M => self.toggle_mini(ctx),
                Key::P => self.snapshot(),
                Key::F | Key::F11 => {
                    let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
                }
                _ => {}
            }
        }
    }

    fn tick(&mut self, dt: f32) {
        let now = self.progress();
        if self.pb.playing { self.listened_ms += dt * 1000.0; }
        if let (Some(a), Some(b)) = self.ab {
            if now >= b { self.seek(a); }
        }
        if let Some(t) = self.pb.track.clone() {
            if self.pb.playing && self.skip_guard.elapsed() > Duration::from_secs(3) {
                let outro = self.store.trims.get(&t.id).map_or(0, |t| t.1);
                let trimmed = outro > 0 && now + outro >= t.duration_ms;
                if self.store.is_blocked(&t) || trimmed {
                    self.skip_guard = Instant::now();
                    self.send(Cmd::Next);
                }
            }
            // Autoplay: when nothing is left to follow, line up one of the liked songs.
            if self.store.autoplay && !self.is_demo() && self.pb.playing && self.queue.is_empty() && self.pb.repeat == Repeat::Off
                && t.duration_ms.saturating_sub(now) < 12_000 && self.autoplayed != t.id {
                let liked = self.songs_of_kind(Kind::Liked).1;
                let pick = self.store.shuffle_tracks(&liked).into_iter().find(|s| s.id != t.id);
                if let Some(s) = pick {
                    self.autoplayed = t.id.clone();
                    self.send(Cmd::Queue(s.uri));
                }
            }
            // Spotify would go on with a song of its own; the wall's next card takes over just before.
            if !self.is_demo() && self.pb.playing && self.pb.repeat != Repeat::Track && t.duration_ms > 5000 && t.duration_ms.saturating_sub(now) < 700 && self.wall_took != t.id {
                self.wall_took = t.id.clone();
                views::wall::next(self);
            }
            if self.is_demo() && self.pb.playing && now >= t.duration_ms {
                match self.pb.repeat { Repeat::Track => self.seek(0), _ => self.send(Cmd::Next) }
            }
        }
        views::jukebox::attend(self);
        if self.queue_due.is_some_and(|t| Instant::now() >= t) { self.queue_due = None; self.send(Cmd::LoadQueue); }
        if let Some((_, uri)) = self.liked_due.take_if(|(t, _)| Instant::now() >= *t) { self.send(Cmd::CheckLiked(uri)); }
        if let Some(end) = self.sleep_at {
            let left = end.saturating_duration_since(Instant::now()).as_secs_f32();
            if left <= 0.0 {
                if self.pb.playing { self.toggle_play(); }
                self.sleep_at = None;
                if let Some(v) = self.sleep_volume.take() { self.set_volume(v); }
                self.toast("Good night");
            } else if left < 30.0 {
                let base = *self.sleep_volume.get_or_insert(self.pb.volume);
                let want = (base as f32 * left / 30.0) as u8;
                if self.pb.volume.abs_diff(want) >= 6 { self.set_volume(want); }
            }
        }
        if self.refresh_devices_at.is_some_and(|t| Instant::now() >= t) {
            self.refresh_devices_at = None;
            self.send(Cmd::LoadDevices);
        }
        if self.is_demo() {
            let seed = self.pb.track.as_ref().map_or(0, |t| t.id.bytes().fold(7u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64)));
            self.audio.set_demo(self.pb.playing, seed, self.pb.volume as f32 / 100.0);
        }
        if self.store.dirty && self.last_save.elapsed() > Duration::from_secs(5) { self.store.save(); self.last_save = Instant::now(); }
    }
}

/// Ask Windows not to dim or lock the screen while the big screen is playing.
#[cfg(windows)]
fn keep_awake(on: bool) {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn SetThreadExecutionState(flags: u32) -> u32; }
    const CONTINUOUS: u32 = 0x8000_0000;
    const DISPLAY_AND_SYSTEM: u32 = 0x0000_0003;
    unsafe { SetThreadExecutionState(if on { CONTINUOUS | DISPLAY_AND_SYSTEM } else { CONTINUOUS }); }
}
#[cfg(not(windows))]
fn keep_awake(_on: bool) {}

/// Spotify's short queue with the rest of the list being played added, where it is sure to follow on.
fn whole_queue(mut q: Vec<Track>, now: Option<&Track>, lineup: &[Track]) -> Vec<Track> {
    const MOST: usize = 100;
    let at = |id: &str| lineup.iter().position(|t| t.id == id);
    // The last two songs must stand next to each other in the list, or it isn't the one playing.
    let last = q.last().or(now).and_then(|t| at(&t.id));
    let before = match q.len() { 0 => None, 1 => now, n => q.get(n - 2) }.and_then(|t| at(&t.id));
    if let Some(l) = last && (q.is_empty() || before.is_some_and(|b| b + 1 == l)) {
        let room = MOST.saturating_sub(q.len());
        q.extend(lineup[l + 1..].iter().take(room).cloned());
    }
    q
}

/// Spotify goes on reporting the old volume for a while after a change; don't jump back to it.
fn settled_volume(ours: u8, theirs: u8, since: Option<Duration>) -> u8 {
    if since.is_some_and(|t| t < Duration::from_secs(4)) { ours } else { theirs }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_volume_stays_where_it_was_put() {
        assert_eq!(settled_volume(80, 55, Some(Duration::from_secs(1))), 80);
        assert_eq!(settled_volume(80, 55, Some(Duration::from_secs(9))), 55);
        assert_eq!(settled_volume(80, 55, None), 55);
    }
    #[test]
    fn next_up_shows_the_rest_of_the_list() {
        let list: Vec<Track> = (0..60).map(|i| Track { id: format!("s{i}"), ..Default::default() }).collect();
        let ids = |v: Vec<Track>| v.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        // Twenty from Spotify become everything that's left.
        let q = whole_queue(list[11..31].to_vec(), Some(&list[10]), &list);
        assert_eq!(ids(q), ids(list[11..].to_vec()));
        // Only three, or one, or none so far: the same.
        for n in [3, 1, 0] { assert_eq!(whole_queue(list[11..11 + n].to_vec(), Some(&list[10]), &list).len(), 49, "{n}"); }
        // Something else is playing, or it's in another order: left alone.
        let other = vec![Track { id: "x".into(), ..Default::default() }, list[5].clone()];
        assert_eq!(whole_queue(other, None, &list).len(), 2);
        assert_eq!(whole_queue(vec![list[9].clone(), list[2].clone()], None, &list).len(), 2);
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        // Lead the pointer to the flat spot behind a leaning panel, unless something flat lies over it.
        if self.leans.is_empty() || self.palette.open || egui::Popup::is_any_open(ctx) { return; }
        for e in &mut input.events {
            if let egui::Event::PointerMoved(p) | egui::Event::PointerButton { pos: p, .. } = e {
                if let Some(q) = self.leans.iter().find_map(|(l, reach)| l.back(*p, *reach)) { *p = q; }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let began = Instant::now();
        let ctx = ui.ctx().clone();
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.drain_events(&ctx);
        self.tick(dt);
        self.keys(&ctx);
        self.big_screen(&ctx);
        self.handle_screenshot(&ctx);

        // Ease colors toward the current cover.
        // On the jukebox the light follows the record at the front.
        let lead = if self.scene == Scene::Home && !self.on_wall() && !self.big { self.juke.front_art() } else { None };
        if let Some(url) = lead.or_else(|| self.pb.track.as_ref().and_then(|t| t.art_url.clone())) {
            self.cover(&ctx, Some(&url));
            if let Some(Cover { pal, .. }) = self.art.get(&url) {
                let k = 1.0 - (-dt * 2.5f32).exp();
                for i in 0..3 {
                    let (a, b) = (self.colors[i], pal[i]);
                    let step = |x: u8, y: u8| { let d = (y as f32 - x as f32) * k; (x as f32 + if d.abs() < 1.0 && x != y { d.signum() } else { d }).round() as u8 };
                    self.colors[i] = Color32::from_rgb(step(a.r(), b.r()), step(a.g(), b.g()), step(a.b(), b.b()));
                }
            }
        }
        // Look for a new version at the start and every few hours; once one is in place, make way for it.
        if self.store.updates && self.update_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(6 * 3600)) {
            self.update_checked = Some(Instant::now());
            self.updater.check(false);
        }
        if self.updater.state() == crate::update::State::Done { ctx.send_viewport_cmd(ViewportCommand::Close); }
        let here = self.pb.device.as_ref().is_some_and(|d| self.inside.device().as_ref() == Some(&d.id));
        self.audio.hear_process(if here { self.inside.pid() } else { 0 }, self.pb.playing && self.pb.volume > 0, self.inside.undo_volume());
        let audio = self.audio.analysis();

        let full = ui.max_rect();
        // One night sky behind everything, brightest on Home.
        ui.painter().rect_filled(full, 0, views::kit::BG);
        if let Some(shader) = self.shader.clone().filter(|_| !self.mini) {
            let dim = if self.scene == Scene::Home || self.big { 0.0 } else { 0.55 };
            gfx::paint(ui, full, &shader, gfx::Frame::new((ctx.input(|i| i.time) % 3600.0) as f32, dim, self.colors, &audio));
        }

        views::draw(self, ui, full, &audio);

        // Keep step with the screen while music plays. Otherwise only the backdrop drifts along.
        self.forget_covers();
        let rest = if self.pb.playing || audio.live {
            if self.refresh.1.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) { self.refresh = (crate::screen::refresh(frame), Some(Instant::now())); }
            crate::screen::rest(self.refresh.0, began.elapsed())
        } else { Duration::from_millis(if ctx.input(|i| i.focused) { 33 } else { 100 }) };
        ctx.request_repaint_after(rest);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.store.save();
        self.inside.stop();
    }
}


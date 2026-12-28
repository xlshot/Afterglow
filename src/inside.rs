//! Playing music without the Spotify app: Spotify's own web player runs unseen in a second copy of
//! Afterglow (started with `--player`), which shows up as a Spotify device named "Afterglow".
//! The two copies talk in lines of JSON; the sign-in token only ever goes through that pipe.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};

pub const FLAG: &str = "--player";
pub const NAME: &str = "Afterglow";

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default] Off,
    /// The person has to allow it in the browser first.
    Asking,
    Starting,
    /// Ready to play, as the Spotify device with this id.
    Ready(String),
    Failed(String),
}

/// What the player wants from the rest of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask { Token, Ready(String), Changed, State(Value), Trouble(String) }

#[derive(Default)]
struct Running { child: Option<Child>, line: Option<ChildStdin> }

#[derive(Default)]
pub struct Inside {
    status: Mutex<Status>,
    running: Mutex<Running>,
    pid: AtomicU32,
    /// How loud the player is, in percent.
    volume: AtomicU32,
    /// Music is loaded in this player, so it knows better than Spotify's servers what is going on.
    here: AtomicBool,
    /// It is paused here, and since then the music went on somewhere else.
    paused: AtomicBool,
    away: AtomicBool,
    /// Counts starts, so that a player that has been replaced is no longer listened to.
    turn: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// Full volume. Spotify's app evens out loud songs, its web player doesn't: at 1.0 it is far louder.
const LOUDEST: f32 = 0.4;
/// Ears hear in ratios, so an even slider needs a curve: halfway sounds about half as loud.
fn level(percent: u8) -> f32 { (percent.min(100) as f32 / 100.0).powi(2) * LOUDEST }
fn percent(level: f32) -> u8 { ((level.max(0.0) / LOUDEST).sqrt() * 100.0).round().min(100.0) as u8 }

/// Plain words for what Spotify's player reports.
fn explain(kind: &str, message: &str) -> String {
    match kind {
        "account" => "Spotify Premium is needed to play inside Afterglow. Plans for phones only don't count.".into(),
        "authentication" => "Spotify didn't accept the sign-in for playing inside Afterglow. Turn it off and on again to sign in once more.".into(),
        "initialization" => format!("This PC can't play Spotify's protected music inside Afterglow. {message}").trim_end().into(),
        "offline" => "Couldn't reach Spotify's player. Check the internet connection.".into(),
        "connect" => "Spotify's player couldn't connect.".into(),
        "playback" => format!("Spotify couldn't play that song. {message}").trim_end().into(),
        "webview" => "Playing inside Afterglow needs Microsoft Edge WebView2, which comes with Windows 11. You can get it from Microsoft for free.".into(),
        "autoplay" => "Windows held the sound back. Press play again.".into(),
        _ => format!("The player inside Afterglow stopped. {message}").trim_end().into(),
    }
}
/// Trouble with one song or one press leaves the player usable.
fn passing(kind: &str) -> bool { matches!(kind, "playback" | "autoplay") }

impl Inside {
    pub fn status(&self) -> Status { lock(&self.status).clone() }
    pub fn set(&self, s: Status) { *lock(&self.status) = s; }
    pub fn device(&self) -> Option<String> { match self.status() { Status::Ready(id) => Some(id), _ => None } }
    /// The process to listen to for the visuals; 0 while there is none.
    pub fn pid(&self) -> u32 { self.pid.load(SeqCst) }

    pub fn stop(&self) {
        self.turn.fetch_add(1, SeqCst);
        self.set(Status::Off);
        self.end();
    }
    /// Close the second copy, leaving the last word on how it went.
    fn end(&self) {
        self.here.store(false, SeqCst);
        self.away.store(false, SeqCst);
        self.pid.store(0, SeqCst);
        let Running { child, line } = std::mem::take(&mut *lock(&self.running));
        drop(line);
        if let Some(mut c) = child { let _ = c.kill(); let _ = c.wait(); }
    }

    fn tell(&self, m: Value) {
        if let Some(l) = &mut lock(&self.running).line { let _ = l.write_all(format!("{m}\n").as_bytes()).and_then(|_| l.flush()); }
    }
    pub fn volume(&self) -> u8 { self.volume.load(SeqCst).min(100) as u8 }
    /// What undoes the volume, so that quiet music moves the visuals as much as loud.
    pub fn undo_volume(&self) -> f32 { (1.0 / level(self.volume()).max(1e-6)).min(3000.0) }
    /// Straight to the player, without the trip through Spotify's servers.
    pub fn set_volume(&self, percent: u8) {
        self.volume.store(percent.min(100) as u32, SeqCst);
        self.tell(json!({ "volume": level(percent) }));
    }
    pub fn paused(&self) -> bool { self.paused.load(SeqCst) }
    /// Spotify says another device has the music.
    pub fn left(&self) { self.away.store(true, SeqCst); self.here.store(false, SeqCst); }
    pub fn here(&self) -> bool { self.here.load(SeqCst) }
    /// Pause, resume, next or prev; false if the music isn't here.
    pub fn act(&self, what: &str) -> bool {
        if self.here() { self.tell(json!({ "do": what })); }
        self.here()
    }
    pub fn seek(&self, ms: u32) -> bool {
        if self.here() { self.tell(json!({ "do": "seek", "ms": ms })); }
        self.here()
    }
    pub fn give_token(&self, token: &str) { self.tell(json!({ "token": token })); }

    /// Start the player. `ask` is called from another thread whenever it needs something.
    pub fn start(self: &Arc<Self>, volume: u8, ask: impl Fn(Ask) + Send + 'static) {
        let Ok(exe) = std::env::current_exe() else { return self.set(Status::Failed("Afterglow can't find its own file".into())) };
        let mut cmd = Command::new(exe);
        cmd.arg(FLAG);
        self.launch(cmd, volume, ask);
    }

    fn launch(self: &Arc<Self>, mut cmd: Command, volume: u8, ask: impl Fn(Ask) + Send + 'static) {
        self.stop();
        self.set(Status::Starting);
        let turn = self.turn.load(SeqCst);
        let mut child = match cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            Ok(c) => c,
            Err(e) => return self.set(Status::Failed(explain("", &e.to_string()))),
        };
        let out = child.stdout.take();
        *lock(&self.running) = Running { line: child.stdin.take(), child: Some(child) };
        let me = self.clone();
        let _ = std::thread::Builder::new().name("afterglow-player".into()).spawn(move || {
            let Some(out) = out else { return };
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if me.turn.load(SeqCst) != turn { return; }
                let Ok(m) = serde_json::from_str::<Value>(&line) else { continue };
                match m["t"].as_str().unwrap_or("") {
                    // The part of Edge that makes the sound isn't always a child of ours, so it says who it is.
                    "browser" => me.pid.store(m["pid"].as_u64().unwrap_or(0) as u32, SeqCst),
                    "loaded" => me.set_volume(volume),
                    "volume" => if let Some(v) = m["level"].as_f64() { me.volume.store(percent(v as f32) as u32, SeqCst); },
                    "token" => ask(Ask::Token),
                    "ready" => {
                        let id = m["id"].as_str().unwrap_or("").to_string();
                        me.set(Status::Ready(id.clone()));
                        ask(Ask::Ready(id));
                    }
                    // Lost the connection; it comes back as ready by itself.
                    "gone" => { me.here.store(false, SeqCst); me.set(Status::Starting); }
                    "state" => {
                        let playing = m["v"]["is_playing"].as_bool() == Some(true);
                        me.paused.store(!playing, SeqCst);
                        if playing { me.away.store(false, SeqCst); }
                        let here = !m["v"].is_null() && !me.away.load(SeqCst);
                        let was = me.here.swap(here, SeqCst);
                        if here { ask(Ask::State(m["v"].clone())); } else if was { ask(Ask::Changed); }
                    }
                    "error" => {
                        let kind = m["kind"].as_str().unwrap_or("");
                        let words = explain(kind, m["message"].as_str().unwrap_or(""));
                        log::warn!("inside player: {line}");
                        if !passing(kind) { me.set(Status::Failed(words.clone())); }
                        ask(Ask::Trouble(words));
                        if !passing(kind) { return me.end(); }
                    }
                    _ => log::info!("inside player: {line}"),
                }
            }
            if me.turn.load(SeqCst) == turn {
                let words = explain("", "");
                me.end();
                me.set(Status::Failed(words.clone()));
                ask(Ask::Trouble(words));
            }
        });
    }
}

/// The second copy: hosts the web player until the first one goes away.
pub fn run_player() {
    #[cfg(windows)]
    host::run();
    #[cfg(not(windows))]
    println!("{}", json!({ "t": "error", "kind": "", "message": "It only works on Windows." }));
}

#[cfg(windows)]
mod host {
    use super::*;
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, EventLoop};
    use winit::platform::windows::WindowAttributesExtWindows;
    use winit::window::{Window, WindowId};
    use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows, http::Response};

    fn say(m: &str) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{m}").and_then(|_| out.flush());
    }

    enum Msg { Line(String), Bye }
    #[derive(Default)]
    struct Host { early: Vec<String>, view: Option<WebView>, window: Option<Window>, context: Option<WebContext> }

    impl Host {
        fn open(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
            let look = Window::default_attributes().with_title("Afterglow player").with_visible(false).with_skip_taskbar(true);
            let window = el.create_window(look).map_err(|e| e.to_string())?;
            let context = self.context.insert(WebContext::new(dirs::data_local_dir().map(|d| d.join("Afterglow").join("player"))));
            let view = WebViewBuilder::new_with_web_context(context)
                .with_custom_protocol("afterglow".into(), |_, _| Response::builder().header("Content-Type", "text/html; charset=utf-8").body(include_bytes!("player.html").as_slice().into()).unwrap())
                // Protected music only plays on a secure page.
                .with_https_scheme(true)
                // It is never seen, and must keep going all the same.
                .with_additional_browser_args("--autoplay-policy=no-user-gesture-required --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows --disable-features=IntensiveWakeUpThrottling,CalculateNativeWinOcclusion,HardwareMediaKeyHandling")
                .with_initialization_script(self.early.drain(..).map(|l| format!("window.early=(window.early||[]).concat([{l}]);")).collect::<String>())
                .with_ipc_handler(|r| say(r.body()))
                .with_url("afterglow://localhost/")
                .build(&window)
                .map_err(|e| e.to_string())?;
            let mut pid = 0u32;
            if unsafe { view.controller().CoreWebView2().and_then(|w| w.BrowserProcessId(&mut pid)) }.is_ok() { say(&json!({ "t": "browser", "pid": pid }).to_string()); }
            (self.view, self.window) = (Some(view), Some(window));
            Ok(())
        }
    }
    impl ApplicationHandler<Msg> for Host {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.view.is_some() { return; }
            if let Err(e) = self.open(el) {
                say(&json!({ "t": "error", "kind": "webview", "message": e }).to_string());
                el.exit();
            }
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn user_event(&mut self, el: &ActiveEventLoop, m: Msg) {
            match m {
                Msg::Bye => el.exit(),
                // Only whole JSON goes into the page.
                Msg::Line(l) => if let Ok(v) = serde_json::from_str::<Value>(&l) {
                    match &self.view {
                        Some(w) => { let _ = w.evaluate_script(&format!("window.fromApp&&window.fromApp({v})")); }
                        None => self.early.push(v.to_string()),
                    }
                },
            }
        }
    }

    pub fn run() {
        let Ok(el) = EventLoop::<Msg>::with_user_event().build() else { return };
        let to = el.create_proxy();
        std::thread::spawn(move || {
            for l in std::io::stdin().lock().lines().map_while(Result::ok) { if to.send_event(Msg::Line(l)).is_err() { return; } }
            // The app has closed.
            let _ = to.send_event(Msg::Bye);
        });
        let _ = el.run_app(&mut Host::default());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn stand_in(script: &str) -> Command { let mut c = Command::new("sh"); c.args(["-c", script]); c }

    #[test]
    fn the_player_gets_its_token_and_becomes_a_device() {
        let (inside, (tx, rx)) = (Arc::new(Inside::default()), mpsc::channel());
        let script = r#"echo '{"t":"browser","pid":7}'; echo '{"t":"loaded"}'; read v; echo '{"t":"token"}'; read l; case "$l" in *secret*) echo '{"t":"ready","id":"dev1"}';; esac; echo '{"t":"error","kind":"playback","message":"x"}'; echo '{"t":"volume","level":0.1}'; echo '{"t":"state","v":null}'; echo '{"t":"state","v":{"is_playing":true}}'; read x; case "$x" in *next*) echo '{"t":"state","v":null}';; esac; read x"#;
        inside.launch(stand_in(script), 50, move |a| { let _ = tx.send(a); });
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next(), Ask::Token);
        assert_eq!(inside.status(), Status::Starting);
        inside.give_token("secret");
        assert_eq!(next(), Ask::Ready("dev1".into()));
        assert!(matches!(next(), Ask::Trouble(_)));
        assert_eq!(next(), Ask::State(json!({ "is_playing": true })));
        // Skipping goes to the player; once the music has moved elsewhere it doesn't.
        assert!(inside.act("next"));
        assert_eq!(next(), Ask::Changed);
        assert!(!inside.act("next"));
        // One song that won't play doesn't put an end to it.
        assert_eq!(inside.device().as_deref(), Some("dev1"));
        assert_eq!(inside.pid(), 7);
        // Turned down elsewhere, then up here.
        assert_eq!(inside.volume(), 50);
        inside.set_volume(80);
        assert_eq!(inside.volume(), 80);
        inside.stop();
        assert_eq!((inside.status(), inside.pid()), (Status::Off, 0));
    }

    #[test]
    fn the_slider_is_even_and_never_blares() {
        assert_eq!((level(0), level(100)), (0.0, LOUDEST));
        for p in 0..=100 { assert_eq!(percent(level(p)), p); }
        assert_eq!(percent(1.0), 100);
    }

    #[test]
    fn a_player_that_fails_says_why() {
        for (script, word) in [(r#"echo '{"t":"error","kind":"account","message":""}'; read x"#, "Premium"), ("exit 3", "stopped")] {
            let (inside, (tx, rx)) = (Arc::new(Inside::default()), mpsc::channel());
            inside.launch(stand_in(script), 50, move |a| { let _ = tx.send(a); });
            let Ask::Trouble(t) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
            assert!(t.contains(word), "{t}");
            assert_eq!(inside.status(), Status::Failed(t));
        }
    }
}

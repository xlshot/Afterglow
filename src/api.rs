//! Spotify Web API + auth + lyrics + artwork worker.
//! Uses the post-February-2026 Web API shapes (`/playlists/{id}/items`, `/me/library`, search limit 10).
use crate::inside::{self, Ask, Inside, Status};
use crate::model::*;
use anyhow::{Result, anyhow};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::Rng;
use reqwest::{Method, StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, Notify, Semaphore, mpsc};

pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

pub struct Api { pub tx: tokio::sync::mpsc::UnboundedSender<Cmd> }

const API: &str = "https://api.spotify.com/v1";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const REDIRECT: &str = "http://127.0.0.1:8898/callback";
const SCOPES: &str = "user-read-playback-state user-modify-playback-state user-read-currently-playing \
user-library-read user-library-modify playlist-read-private playlist-read-collaborative \
playlist-modify-private playlist-modify-public user-top-read user-read-recently-played \
user-follow-read user-follow-modify streaming user-read-email user-read-private";
/// What playing inside Afterglow needs; sign-ins from before it existed don't have it.
const PLAYING: &str = "streaming";
const UA: &str = concat!("Afterglow/", env!("CARGO_PKG_VERSION"), " (desktop music player)");

/// Spawns its own thread + tokio runtime. Resumes a saved session if one exists.
/// Sends events on `events`, calling `wake` after each. Polls playback state while logged in.
pub fn spawn(events: Sender<Event>, wake: Wake, inside: Arc<Inside>) -> Api {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("spotify".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = events.send(Event::Toast(format!("Could not start networking: {e}")));
                    wake();
                    return;
                }
            };
            rt.block_on(run(events, wake, rx, inside));
            rt.shutdown_background();
        })
        .expect("spawn spotify thread");
    Api { tx }
}

#[derive(Serialize, Deserialize)]
struct Saved { client_id: String, refresh_token: String, #[serde(default)] scope: String }

struct Session {
    client_id: String,
    refresh: String,
    access: String,
    expires: Instant,
    /// What the person has allowed.
    scope: String,
    /// LoggedIn has been sent for this session.
    announced: bool,
}

/// The computer we are on, as far as finding its Spotify goes (tests put a stand-in here).
#[derive(Clone)]
struct Host {
    name: String,
    /// Starts the Spotify app; false if that isn't possible.
    open_spotify: fn() -> bool,
    running: fn() -> bool,
}
impl Host {
    fn this() -> Self {
        Host { name: std::env::var("COMPUTERNAME").unwrap_or_default(), open_spotify: || open::that_detached("spotify:").is_ok(), running: spotify_running }
    }
    /// Spotify names a computer's player after the computer. Windows cuts the name it tells us to 15 letters.
    fn is_me(&self, d: &Device) -> bool {
        let (me, them) = (self.name.to_lowercase(), d.name.to_lowercase());
        !me.is_empty() && (them == me || (me.chars().count() == 15 && them.starts_with(&me)))
    }
}

#[cfg(windows)]
fn spotify_running() -> bool {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("tasklist").args(["/FI", "IMAGENAME eq Spotify.exe", "/NH"]).creation_flags(NO_WINDOW).output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("spotify.exe"))
}
#[cfg(not(windows))]
fn spotify_running() -> bool { false }

const LIMIT: &str = "Spotify wants fewer requests.";

/// Requests that (as far as anyone outside Spotify can tell) share an allowance.
fn bucket(path: &str) -> String { path.split('/').take(if path.starts_with("/me/") { 3 } else { 2 }).collect::<Vec<_>>().join("/") }
fn blocks_path() -> Option<PathBuf> { if cfg!(test) { None } else { session_path().map(|p| p.with_file_name("limits.json")) } }
fn load_blocks() -> HashMap<String, i64> { blocks_path().and_then(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok()).unwrap_or_default() }
fn now_secs() -> i64 { chrono::Utc::now().timestamp() }

/// Id, name and Client ID of whoever was signed in last.
fn me_path() -> Option<PathBuf> { if cfg!(test) { None } else { session_path().map(|p| p.with_file_name("me.json")) } }
fn recall_me() -> Option<(String, String, String)> { serde_json::from_slice(&std::fs::read(me_path()?).ok()?).ok() }
fn keep_me(me: &(String, String, String)) { if let (Some(p), Ok(j)) = (me_path(), serde_json::to_vec(me)) { let _ = std::fs::write(p, j); } }

/// What to say while waiting `secs` for Spotify to answer again.
fn limit_words(secs: i64, quota: bool) -> String {
    let at = chrono::Local::now() + chrono::Duration::seconds(secs);
    let when = if secs < 90 { format!("in {} seconds", secs.max(1)) } else if secs > 20 * 3600 { at.format("%A at %-I:%M %p").to_string() } else { at.format("at %-I:%M %p").to_string() };
    if quota { format!("Your developer account's allowance is used up for this. It works again {when}.") } else { format!("It works again {when}.") }
}

struct Ctx {
    host: Host,
    /// Pause between looks for a player that is starting up.
    device_wait: Duration,
    /// Where the Web API lives (tests point this at a stand-in).
    base: String,
    http: reqwest::Client,
    events: Sender<Event>,
    wake: Wake,
    session: Mutex<Option<Session>>,
    /// Bumped on logout / new login so stale tasks stop publishing.
    epoch: AtomicU64,
    poll_now: Notify,
    /// Which requests Spotify has turned away, until when (seconds since 1970). `""` is all of them.
    blocks: StdMutex<HashMap<String, i64>>,
    told_limit: StdMutex<Option<Instant>>,
    /// Counts searches and commands, so that follow-ups only happen for the latest.
    search_seq: AtomicU64,
    control_seq: AtomicU64,
    preferred: StdMutex<Option<String>>,
    /// The player inside this app, if it is in use.
    inside: Arc<Inside>,
    /// The signed-in user's id.
    me: StdMutex<String>,
    /// Each loaded playlist as Spotify has it: every entry's URI, and whether the app shows it
    /// (local files, episodes and vanished songs are left out but still take up a position).
    entries: StdMutex<HashMap<String, Vec<Entry>>>,
    art_busy: StdMutex<HashSet<String>>,
    art_slots: Semaphore,
}

impl Ctx {
    fn emit(&self, e: Event) {
        let _ = self.events.send(e);
        (self.wake)();
    }
    fn toast(&self, s: impl Into<String>) {
        let s = s.into();
        if s.contains(LIMIT) {
            // Once is enough; everything that is asked for meanwhile meets the same wall.
            let mut told = self.told_limit.lock().unwrap();
            if told.is_some_and(|t| t.elapsed().as_secs() < 120) { return; }
            *told = Some(Instant::now());
        }
        self.emit(Event::Toast(s))
    }
    /// Seconds until Spotify takes requests like this again; 0 if it does now.
    fn blocked(&self, path: &str) -> i64 {
        let b = self.blocks.lock().unwrap();
        ["", bucket(path).as_str()].iter().filter_map(|k| b.get(*k)).max().map_or(0, |t| (t - now_secs()).max(0))
    }
    /// Remembered on disk, so that starting again doesn't mean asking again too soon.
    fn block(&self, path: &str, secs: i64, quota: bool) {
        let mut b = self.blocks.lock().unwrap();
        let now = now_secs();
        b.retain(|_, t| *t > now);
        b.insert(if quota { bucket(path) } else { String::new() }, now + secs);
        if let (Some(p), Ok(j)) = (blocks_path(), serde_json::to_vec(&*b)) { let _ = std::fs::write(p, j); }
    }
    fn epoch(&self) -> u64 { self.epoch.load(Ordering::SeqCst) }
}

#[derive(Debug)]
struct ApiError { status: u16, reason: String, message: String }
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.status {
            _ if self.reason == "PREMIUM_REQUIRED" => write!(f, "Spotify Premium is required for this"),
            _ if self.reason == "NO_ACTIVE_DEVICE" => write!(f, "No active Spotify device"),
            401 => write!(f, "Spotify session expired, please sign in again"),
            403 => write!(f, "Spotify refused: {}", self.message),
            429 => write!(f, "{LIMIT} {}", self.message),
            s => write!(f, "Spotify error {s}: {}", self.message),
        }
    }
}
impl std::error::Error for ApiError {}

fn status_of(e: &anyhow::Error) -> u16 { e.downcast_ref::<ApiError>().map_or(0, |e| e.status) }

fn session_path() -> Option<PathBuf> { crate::paths::config().map(|d| d.join("session.json")) }

fn save_session(client_id: &str, refresh: &str, scope: &str) -> Result<()> {
    let path = session_path().ok_or_else(|| anyhow!("no config directory"))?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let data = serde_json::to_vec(&Saved { client_id: client_id.into(), refresh_token: refresh.into(), scope: scope.into() })?;
    let data = crate::secret::lock(&data).ok_or_else(|| anyhow!("Windows couldn't protect the sign-in"))?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    use std::io::Write;
    opts.open(&path)?.write_all(&data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn delete_session() {
    for p in [session_path(), me_path()].into_iter().flatten() { let _ = std::fs::remove_file(p); }
}

fn load_session() -> Option<Saved> {
    read_session(&std::fs::read(session_path()?).ok()?)
}
/// Up to 1.1.4 it was kept as plain JSON; that still opens, and is locked the next time it is saved.
fn read_session(data: &[u8]) -> Option<Saved> {
    serde_json::from_slice(data).ok().or_else(|| serde_json::from_slice(&crate::secret::unlock(data)?).ok())
}

/// After disconnecting, nothing that came from the account stays behind: lists, covers and the web player's data.
/// Settings and the history of what was played here are the person's own and are kept.
fn forget_account() {
    if cfg!(test) { return; }
    std::thread::spawn(|| {
        let cache = crate::paths::cache();
        for d in [cache.as_ref().map(|c| c.join("lists")), cache.as_ref().map(|c| c.join("art")), crate::paths::player()].into_iter().flatten() {
            // The web player takes a moment to let go of its files.
            for _ in 0..10 {
                if !d.exists() || std::fs::remove_dir_all(&d).is_ok() { break; }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
}

// ---------------------------------------------------------------- main loop

async fn run(events: Sender<Event>, wake: Wake, mut rx: mpsc::UnboundedReceiver<Cmd>, inside: Arc<Inside>) {
    let http = reqwest::Client::builder()
        .user_agent(UA)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap_or_default();
    let session = load_session().map(|s| Session {
        client_id: s.client_id, refresh: s.refresh_token, access: String::new(), expires: Instant::now(), scope: s.scope, announced: false,
    });
    let ctx = Arc::new(Ctx {
        base: API.into(), host: Host::this(), device_wait: Duration::from_millis(1500), http, events, wake,
        session: Mutex::new(session),
        epoch: AtomicU64::new(0),
        poll_now: Notify::new(),
        blocks: StdMutex::new(load_blocks()), told_limit: Default::default(), search_seq: Default::default(), control_seq: Default::default(),
        preferred: StdMutex::new(None),
        inside,
        me: Default::default(),
        entries: Default::default(),
        art_busy: Default::default(),
        art_slots: Semaphore::new(6),
    });
    tokio::spawn(poll_loop(ctx.clone()));
    let (ctl_tx, ctl_rx) = mpsc::unbounded_channel();
    tokio::spawn(control_loop(ctx.clone(), ctl_rx));
    // Edits run one at a time, in order: each depends on the positions the last one left.
    let (edit_tx, mut edit_rx) = mpsc::unbounded_channel();
    let c = ctx.clone();
    tokio::spawn(async move { while let Some(cmd) = edit_rx.recv().await { edit_playlist(&c, cmd).await; } });
    let mut login: Option<tokio::task::JoinHandle<()>> = None;

    while let Some(cmd) = rx.recv().await {
        match cmd {
            Cmd::Login { client_id } => {
                if let Some(h) = login.take() {
                    h.abort();
                    let _ = h.await; // frees the callback port
                }
                let c = ctx.clone();
                login = Some(tokio::spawn(async move {
                    if let Err(e) = do_login(&c, client_id.trim().to_string()).await {
                        c.toast(format!("Sign-in failed: {e}"));
                        c.emit(Event::LoggedOut);
                    }
                }));
            }
            Cmd::Inside { on: false, .. } => {
                if ctx.inside.status() == Status::Asking && let Some(h) = login.take() { h.abort(); }
                ctx.inside.stop();
            }
            Cmd::Inside { on: true, volume, ask } => {
                if matches!(ctx.inside.status(), Status::Asking | Status::Starting | Status::Ready(_)) { continue; }
                // A fresh token tells what has been allowed so far.
                let _ = access_token(&ctx, None).await;
                let known = ctx.session.lock().await.as_ref().map(|s| (s.client_id.clone(), s.scope.split(' ').any(|x| x == PLAYING)));
                match known {
                    None => {}
                    Some((_, true)) => start_inside(&ctx, volume),
                    // Never open the browser out of the blue.
                    Some(_) if !ask => ctx.inside.set(Status::Failed("Spotify still needs your okay to play here.".into())),
                    Some((client_id, false)) => {
                        if let Some(h) = login.take() { h.abort(); let _ = h.await; }
                        ctx.inside.set(Status::Asking);
                        ctx.toast("Allow Afterglow to play music in your browser");
                        let c = ctx.clone();
                        login = Some(tokio::spawn(async move {
                            // The sign-in there was stays as it is if this one doesn't work out.
                            match do_login(&c, client_id).await {
                                // The app starts the player once it hears of the new sign-in.
                                Ok(()) => c.inside.set(Status::Off),
                                Err(e) => c.inside.set(Status::Failed(format!("Spotify still needs your okay to play here: {e}"))),
                            }
                            (c.wake)();
                        }));
                    }
                }
            }
            Cmd::Logout => {
                ctx.inside.stop();
                if let Some(h) = login.take() { h.abort(); }
                let mut s = ctx.session.lock().await;
                ctx.epoch.fetch_add(1, Ordering::SeqCst);
                *s = None;
                delete_session();
                ctx.me.lock().unwrap().clear();
                drop(s);
                forget_account();
                ctx.emit(Event::LoggedOut);
            }
            Cmd::Play | Cmd::Pause | Cmd::Next | Cmd::Prev | Cmd::Seek(_) | Cmd::Volume(_) | Cmd::Shuffle(_)
            | Cmd::Repeat(_) | Cmd::PlayUris { .. } | Cmd::PlayIn { .. } | Cmd::PlayContext(_) | Cmd::Queue(_) | Cmd::Transfer { .. } => {
                let _ = ctl_tx.send(cmd);
            }
            Cmd::AddToPlaylist { .. } | Cmd::RemoveFromPlaylist { .. } | Cmd::MoveInPlaylist { .. } | Cmd::InsertInPlaylist { .. } => {
                let _ = edit_tx.send(cmd);
            }
            Cmd::LoadArt(url) => { tokio::spawn(load_art(ctx.clone(), url)); }
            Cmd::LoadLyrics(track) => {
                let c = ctx.clone();
                tokio::spawn(async move {
                    let lyrics = fetch_lyrics(&c.http, &track).await;
                    c.emit(Event::Lyrics { track_id: track.id, lyrics });
                });
            }
            other => { tokio::spawn(data_cmd(ctx.clone(), other)); }
        }
    }
}

/// Start the player inside this app and see to what it needs.
fn start_inside(ctx: &Arc<Ctx>, volume: u8) {
    let (c, rt) = (ctx.clone(), tokio::runtime::Handle::current());
    ctx.inside.start(volume, move |ask| {
        let c = c.clone();
        rt.spawn(async move {
            match ask {
                Ask::Token => match access_token(&c, None).await {
                    Ok(t) => c.inside.give_token(&t),
                    Err(e) => c.toast(e.to_string()),
                },
                Ask::Changed => c.poll_now.notify_one(),
                Ask::State(mut v) => {
                    let Some(id) = c.inside.device() else { return };
                    v["device"] = json!({ "id": id, "name": inside::NAME, "type": "Computer", "is_active": true, "volume_percent": c.inside.volume() });
                    c.emit(Event::Playback(parse_playback(&v)));
                }
                Ask::Trouble(t) => c.toast(t),
                Ask::Ready(id) => settle_inside(&c, &id).await,
            }
        });
    });
}

/// The player inside is a device now: make it the one to use, unless music is on somewhere else.
async fn settle_inside(ctx: &Ctx, id: &str) {
    *ctx.preferred.lock().unwrap() = Some(id.to_string());
    for _ in 0..4 {
        let now = get(ctx, "/me/player", &[]).await.map(|v| parse_playback(&v)).unwrap_or_default();
        if now.device.as_ref().is_some_and(|d| d.id == id || (now.playing && d.name != inside::NAME)) { break; }
        // Spotify can take a moment to know it.
        if api(ctx, Method::PUT, "/me/player", &[], Some(&json!({ "device_ids": [id], "play": false }))).await.is_ok() { break; }
        tokio::time::sleep(ctx.device_wait).await;
    }
    ctx.poll_now.notify_one();
}

/// The player inside, waiting for it if it is just starting.
async fn inside_device(ctx: &Ctx) -> Option<Device> {
    for _ in 0..40 {
        match ctx.inside.status() {
            Status::Ready(id) => return Some(Device { id, name: inside::NAME.into(), kind: "Computer".into(), active: true, volume: 0 }),
            Status::Starting => tokio::time::sleep(ctx.device_wait / 6).await,
            _ => return None,
        }
    }
    None
}

// ---------------------------------------------------------------- auth

fn random_string(n: usize) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    (0..n).map(|_| CHARS[rng.random_range(0..CHARS.len())] as char).collect()
}

fn challenge(verifier: &str) -> String { URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) }

#[derive(Deserialize)]
struct TokenResponse { access_token: String, refresh_token: Option<String>, expires_in: u64, #[serde(default)] scope: String }

async fn do_login(ctx: &Arc<Ctx>, client_id: String) -> Result<()> {
    if client_id.is_empty() { return Err(anyhow!("enter your Spotify app's Client ID")); }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8898")
        .await
        .map_err(|e| anyhow!("port 8898 is busy ({e})"))?;
    let verifier = random_string(64);
    let state = random_string(24);
    let mut auth = url::Url::parse("https://accounts.spotify.com/authorize")?;
    auth.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client_id)
        .append_pair("scope", SCOPES)
        .append_pair("redirect_uri", REDIRECT)
        .append_pair("state", &state)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &challenge(&verifier));
    if open::that_detached(auth.as_str()).is_err() {
        ctx.toast(format!("Open this link to sign in: {auth}"));
    }
    let code = tokio::time::timeout(Duration::from_secs(300), wait_for_code(listener, &state))
        .await
        .map_err(|_| anyhow!("timed out waiting for the browser"))??;
    let res = ctx.http.post(TOKEN_URL)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("client_id", &client_id),
            ("code_verifier", &verifier),
        ])
        .send()
        .await?;
    if !res.status().is_success() {
        return Err(anyhow!("token exchange rejected: {}", res.text().await.unwrap_or_default()));
    }
    let t: TokenResponse = res.json().await?;
    // Left out when everything asked for was allowed.
    let scope = if t.scope.is_empty() { SCOPES.to_string() } else { t.scope };
    let refresh = t.refresh_token.ok_or_else(|| anyhow!("no refresh token returned"))?;
    if let Some(p) = me_path() { let _ = std::fs::remove_file(p); }
    if let Err(e) = save_session(&client_id, &refresh, &scope) {
        ctx.toast(format!("Signed in, but could not save the session: {e}"));
    }
    {
        let mut s = ctx.session.lock().await;
        ctx.epoch.fetch_add(1, Ordering::SeqCst);
        *s = Some(Session {
            client_id, refresh, scope, access: t.access_token,
            expires: Instant::now() + Duration::from_secs(t.expires_in),
            announced: false,
        });
    }
    ctx.poll_now.notify_one();
    Ok(())
}

fn parse_callback(request_line: &str, state: &str) -> Option<Result<String>> {
    let path = request_line.split_whitespace().nth(1)?;
    let u = url::Url::parse(&format!("http://127.0.0.1{path}")).ok()?;
    if u.path() != "/callback" { return None; }
    let get = |k: &str| u.query_pairs().find(|(a, _)| a == k).map(|(_, v)| v.into_owned());
    // Anything without our state is not from our sign-in: ignore it and keep waiting.
    if get("state").as_deref() != Some(state) { return None; }
    if let Some(e) = get("error") { return Some(Err(anyhow!("Spotify returned {e}"))); }
    get("code").map(Ok)
}

async fn wait_for_code(listener: tokio::net::TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut sock, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let mut n = 0;
        while n < buf.len() && !buf[..n].contains(&b'\n') {
            match tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf[n..])).await {
                Ok(Ok(k)) if k > 0 => n += k,
                _ => break,
            }
        }
        let line = String::from_utf8_lossy(&buf[..n]);
        let result = parse_callback(line.lines().next().unwrap_or(""), state);
        let (status, msg) = match &result {
            Some(Ok(_)) => ("200 OK", "You're signed in. Close this tab and return to Afterglow."),
            Some(Err(_)) => ("200 OK", "Sign-in was not completed. Return to Afterglow and try again."),
            None => ("404 Not Found", "Not found"),
        };
        let body = format!("<!doctype html><meta charset=utf-8><body style='background:#0b0b12;color:#eee;font:20px system-ui;display:grid;place-items:center;height:90vh'>{msg}");
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(reply.as_bytes()).await;
        let _ = sock.shutdown().await;
        if let Some(r) = result { return r; }
    }
}

/// Returns a valid access token, refreshing if needed. `stale` is a token that just got a 401.
async fn access_token(ctx: &Ctx, stale: Option<&str>) -> Result<String> {
    let mut guard = ctx.session.lock().await;
    let s = guard.as_mut().ok_or_else(|| anyhow!("Not signed in"))?;
    let fresh = !s.access.is_empty() && s.expires > Instant::now() + Duration::from_secs(60);
    if fresh && stale != Some(s.access.as_str()) { return Ok(s.access.clone()); }
    let res = ctx.http.post(TOKEN_URL)
        .form(&[("grant_type", "refresh_token"), ("refresh_token", &s.refresh), ("client_id", &s.client_id)])
        .send()
        .await?;
    let status = res.status();
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        if status == StatusCode::BAD_REQUEST && (body.contains("invalid_grant") || body.contains("invalid_client")) {
            *guard = None;
            ctx.epoch.fetch_add(1, Ordering::SeqCst);
            delete_session();
            drop(guard);
            ctx.toast("Your Spotify sign-in expired. Please sign in again.");
            ctx.emit(Event::LoggedOut);
        }
        return Err(anyhow!("could not refresh the Spotify session ({status})"));
    }
    let t: TokenResponse = res.json().await?;
    let more = !t.scope.is_empty() && t.scope != s.scope;
    if more { s.scope = t.scope; }
    if let Some(r) = t.refresh_token { s.refresh = r; }
    let _ = save_session(&s.client_id, &s.refresh, &s.scope);
    s.access = t.access_token;
    s.expires = Instant::now() + Duration::from_secs(t.expires_in);
    Ok(s.access.clone())
}

// ---------------------------------------------------------------- HTTP

/// One Web API call. `path` is relative to /v1. Returns Null for empty / non-JSON success bodies.
async fn api(ctx: &Ctx, method: Method, path: &str, query: &[(&str, String)], body: Option<&Value>) -> Result<Value> {
    let mut stale: Option<String> = None;
    let mut waited = 0;
    loop {
        let left = ctx.blocked(path);
        if left > 10 { return Err(ApiError { status: 429, reason: String::new(), message: limit_words(left, false) }.into()); }
        if left > 0 { tokio::time::sleep(Duration::from_secs(left as u64)).await; }
        let token = access_token(ctx, stale.as_deref()).await?;
        let mut req = ctx.http.request(method.clone(), format!("{}{path}", ctx.base)).bearer_auth(&token).query(query);
        match body {
            Some(b) => req = req.json(b),
            None if method != Method::GET => req = req.header(header::CONTENT_LENGTH, "0"),
            None => {}
        }
        let res = req.send().await.map_err(|e| anyhow!("Network problem: {}", e.without_url()))?;
        let status = res.status();
        if status == StatusCode::UNAUTHORIZED && stale.is_none() {
            stale = Some(token);
            continue;
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            let secs: i64 = res.headers().get(header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
            let body = res.text().await.unwrap_or_default();
            // The allowance of the developer account, as opposed to too many at once.
            let quota = body.contains("QUOTA_EXCEEDED");
            log::warn!("limited: {path} for {secs}s, quota: {quota}");
            ctx.block(path, secs, quota);
            waited += 1;
            if !quota && secs <= 10 && waited <= 3 { continue; }
            return Err(ApiError { status: 429, reason: String::new(), message: limit_words(secs, quota) }.into());
        }
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let message = v["error"]["message"].as_str().unwrap_or_else(|| status.canonical_reason().unwrap_or("error")).to_string();
            let reason = v["error"]["reason"].as_str().unwrap_or("").to_string();
            return Err(ApiError { status: status.as_u16(), reason, message }.into());
        }
        return Ok(serde_json::from_str(&text).unwrap_or(Value::Null));
    }
}

async fn get(ctx: &Ctx, path: &str, query: &[(&str, String)]) -> Result<Value> { api(ctx, Method::GET, path, query, None).await }

/// Offset pagination. A failure after the first page keeps what was already read.
async fn pages(ctx: &Ctx, path: &str, query: &[(&str, String)], limit: usize, max_pages: usize) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for page in 0..max_pages {
        let mut q = query.to_vec();
        q.push(("limit", limit.to_string()));
        q.push(("offset", (page * limit).to_string()));
        let v = match get(ctx, path, &q).await {
            Ok(v) => v,
            Err(e) if page == 0 => return Err(e),
            Err(e) => {
                ctx.toast(format!("List is incomplete: {e}"));
                break;
            }
        };
        if let Some(a) = v["items"].as_array() { out.extend(a.iter().cloned()); }
        if v["next"].as_str().is_none() { break; }
    }
    Ok(out)
}

// ---------------------------------------------------------------- JSON -> model

fn s(v: &Value) -> String { v.as_str().unwrap_or("").to_string() }

/// Spotify lists images largest first. Picks the smallest one at least `want` px wide, else the largest.
fn image_url(images: &Value, want: u64) -> Option<String> {
    let a = images.as_array()?;
    a.iter()
        .filter(|i| i["width"].as_u64().is_some_and(|w| w >= want))
        .min_by_key(|i| i["width"].as_u64())
        .or_else(|| a.first())
        .and_then(|i| i["url"].as_str())
        .map(str::to_string)
}

/// A track object. `album` supplies album fields for simplified tracks. Episodes and local files give None.
fn parse_track(v: &Value, album: Option<&Value>) -> Option<Track> {
    if v["type"].as_str().is_some_and(|t| t != "track") || v["is_local"].as_bool() == Some(true) { return None; }
    let id = v["id"].as_str()?.to_string();
    let uri = v["uri"].as_str()?.to_string();
    let al = if v["album"].is_object() { &v["album"] } else { album.unwrap_or(&Value::Null) };
    let artists = v["artists"].as_array().cloned().unwrap_or_default();
    Some(Track {
        id,
        uri,
        name: s(&v["name"]),
        artists: artists.iter().map(|a| s(&a["name"])).collect(),
        artist_ids: artists.iter().map(|a| s(&a["id"])).collect(),
        album: s(&al["name"]),
        album_id: s(&al["id"]),
        duration_ms: v["duration_ms"].as_u64().unwrap_or(0) as u32,
        art_url: image_url(&al["images"], 500),
        explicit: v["explicit"].as_bool().unwrap_or(false),
    })
}

/// Entry of a playlist (`item`, formerly `track`), saved-tracks or recently-played list.
fn parse_entry(v: &Value) -> Option<Track> {
    if v["is_local"].as_bool() == Some(true) { return None; }
    let inner = if v["item"].is_object() { &v["item"] } else if v["track"].is_object() { &v["track"] } else { v };
    parse_track(inner, None)
}

fn parse_playlist(v: &Value, me: &str) -> Option<Collection> {
    let id = v["id"].as_str()?.to_string();
    let count = v["items"]["total"].as_u64().or_else(|| v["tracks"]["total"].as_u64());
    let owner = v["owner"]["display_name"].as_str().unwrap_or("");
    let mut subtitle = String::from("Playlist");
    if !owner.is_empty() { subtitle.push_str(&format!(" • {owner}")); }
    if let Some(n) = count { subtitle.push_str(&format!(" • {n} tracks")); }
    let access = if !me.is_empty() && v["owner"]["id"].as_str() == Some(me) { Access::Full }
        else if v["collaborative"].as_bool() == Some(true) { Access::Songs } else { Access::View };
    Some(Collection {
        kind: Kind::Playlist,
        access,
        uri: v["uri"].as_str().map(str::to_string).unwrap_or_else(|| format!("spotify:playlist:{id}")),
        name: s(&v["name"]),
        subtitle,
        art_url: image_url(&v["images"], 300),
        id,
    })
}

fn parse_album(v: &Value) -> Option<Collection> {
    let id = v["id"].as_str()?.to_string();
    let artists: Vec<String> = v["artists"].as_array().into_iter().flatten().map(|a| s(&a["name"])).collect();
    let year: String = s(&v["release_date"]).chars().take(4).collect();
    let mut subtitle = artists.join(", ");
    if !year.is_empty() { subtitle.push_str(&format!(" • {year}")); }
    Some(Collection {
        kind: Kind::Album,
        access: Access::View,
        uri: s(&v["uri"]),
        name: s(&v["name"]),
        subtitle,
        art_url: image_url(&v["images"], 300),
        id,
    })
}

fn parse_artist(v: &Value) -> Option<Collection> {
    let id = v["id"].as_str()?.to_string();
    Some(Collection {
        kind: Kind::Artist,
        access: Access::View,
        uri: s(&v["uri"]),
        name: s(&v["name"]),
        subtitle: "Artist".into(),
        art_url: image_url(&v["images"], 300),
        id,
    })
}

fn parse_device(v: &Value) -> Option<Device> {
    Some(Device {
        id: v["id"].as_str()?.to_string(),
        name: s(&v["name"]),
        kind: s(&v["type"]),
        active: v["is_active"].as_bool().unwrap_or(false),
        volume: v["volume_percent"].as_u64().unwrap_or(100).min(100) as u8,
    })
}

fn parse_playback(v: &Value) -> Playback {
    let device = parse_device(&v["device"]);
    Playback {
        track: parse_track(&v["item"], None),
        playing: v["is_playing"].as_bool().unwrap_or(false),
        progress_ms: v["progress_ms"].as_u64().unwrap_or(0) as u32,
        volume: device.as_ref().map_or(0, |d| d.volume),
        shuffle: v["shuffle_state"].as_bool().unwrap_or(false),
        repeat: match v["repeat_state"].as_str() {
            Some("context") => Repeat::Context,
            Some("track") => Repeat::Track,
            _ => Repeat::Off,
        },
        context: v["context"]["uri"].as_str().filter(|u| u.contains(":playlist:") || u.contains(":album:")).map(Into::into),
        device,
    }
}

// ---------------------------------------------------------------- polling

/// When to look again: around the end of the song, and now and then for changes made elsewhere.
fn pace(p: &Playback) -> Duration {
    if !p.playing { return Duration::from_secs(if p.device.is_some() { 12 } else { 20 }); }
    let left = p.track.as_ref().map_or(5000, |t| t.duration_ms.saturating_sub(p.progress_ms) as u64);
    Duration::from_millis((left + 400).clamp(1000, 5000))
}

async fn poll_loop(ctx: Arc<Ctx>) {
    let mut had_error = false;
    loop {
        let mut delay = Duration::from_secs(5);
        let epoch = ctx.epoch();
        let state = ctx.session.lock().await.as_ref().map(|s| s.announced);
        if let Some(announced) = state {
            if !announced {
                // The name is only for show, so it is asked for once per sign-in, and never waited for.
                let client = ctx.session.lock().await.as_ref().map(|s| s.client_id.clone()).unwrap_or_default();
                let known = recall_me().filter(|m| m.2 == client);
                let me = match known { Some(m) => Ok(json!({ "id": m.0, "display_name": m.1 })), None => get(&ctx, "/me", &[]).await };
                match me {
                    Ok(me) => {
                        let mut g = ctx.session.lock().await;
                        if ctx.epoch() == epoch && let Some(sess) = g.as_mut() {
                            sess.announced = true;
                            *ctx.me.lock().unwrap() = s(&me["id"]);
                            let user = me["display_name"].as_str().or(me["id"].as_str()).unwrap_or("you").to_string();
                            keep_me(&(s(&me["id"]), user.clone(), sess.client_id.clone()));
                            ctx.emit(Event::LoggedIn { user });
                            delay = Duration::ZERO;
                        }
                    }
                    Err(e) if status_of(&e) == 429 => {
                        ctx.toast(e.to_string());
                        let mut g = ctx.session.lock().await;
                        if ctx.epoch() == epoch && let Some(sess) = g.as_mut() {
                            sess.announced = true;
                            ctx.emit(Event::LoggedIn { user: "you".into() });
                            delay = Duration::ZERO;
                        }
                    }
                    Err(e) => {
                        if !had_error { ctx.toast(format!("Can't reach Spotify: {e}")); }
                        had_error = true;
                        delay = Duration::from_secs(10);
                    }
                }
            } else {
                // The player in here says by itself what it is doing.
                let here = ctx.inside.here();
                if here && !ctx.inside.paused() { delay = Duration::from_secs(60); } else { match get(&ctx, "/me/player", &[]).await {
                    Ok(v) => {
                        had_error = false;
                        let p = if v.is_object() { parse_playback(&v) } else { Playback::default() };
                        delay = pace(&p);
                        // Paused here: only worth a look now and then, for a phone that has taken over.
                        if here {
                            delay = Duration::from_secs(30);
                            if p.playing && p.device.as_ref().map(|d| &d.id) != ctx.inside.device().as_ref() { ctx.inside.left(); delay = pace(&p); }
                        }
                        if ctx.epoch() == epoch && !ctx.inside.here() { ctx.emit(Event::Playback(p)); }
                    }
                    Err(e) => {
                        if !had_error && status_of(&e) != 429 && ctx.epoch() == epoch { ctx.toast(e.to_string()); }
                        had_error = true;
                        delay = Duration::from_secs(15);
                    }
                } }
            }
        }
        // Honour a long Retry-After instead of hammering.
        delay = delay.max(Duration::from_secs(ctx.blocked("/me/player") as u64));
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = ctx.poll_now.notified() => tokio::time::sleep(Duration::from_millis(350)).await,
        }
    }
}

// ---------------------------------------------------------------- playback control

/// Keeps only the newest of queued volume / seek commands (sliders send many).
fn coalesce(cmds: Vec<Cmd>) -> Vec<Cmd> {
    let mut out: Vec<Cmd> = Vec::new();
    for c in cmds {
        if matches!(c, Cmd::Volume(_) | Cmd::Seek(_))
            && out.last().is_some_and(|p| std::mem::discriminant(p) == std::mem::discriminant(&c))
        {
            out.pop();
        }
        out.push(c);
    }
    out
}

async fn control_loop(ctx: Arc<Ctx>, mut rx: mpsc::UnboundedReceiver<Cmd>) {
    while let Some(first) = rx.recv().await {
        let mut batch = vec![first];
        while let Ok(c) = rx.try_recv() { batch.push(c); }
        for cmd in coalesce(batch) {
            let toggle = matches!(cmd, Cmd::Play | Cmd::Pause);
            match control(&ctx, &cmd).await {
                Ok(()) => {}
                // Play while playing / pause while paused is not worth reporting.
                Err(e) if toggle && status_of(&e) == 403 && e.to_string().contains("Restriction") => {}
                Err(e) => ctx.toast(e.to_string()),
            }
        }
        if ctx.inside.here() { continue; }
        // Spotify's state lags a command by a moment, so look twice; once for a whole burst.
        let c = ctx.clone();
        let turn = ctx.control_seq.fetch_add(1, Ordering::SeqCst) + 1;
        tokio::spawn(async move {
            for wait in [250, 1300] {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                if c.control_seq.load(Ordering::SeqCst) != turn { return; }
                c.poll_now.notify_one();
            }
        });
    }
}

async fn list_devices(ctx: &Ctx) -> Result<Vec<Device>> {
    let v = get(ctx, "/me/player/devices", &[]).await?;
    Ok(v["devices"].as_array().into_iter().flatten().filter_map(parse_device).collect())
}

/// This computer's player, opening Spotify and waiting for it if it isn't listed yet.
async fn find_here(ctx: &Ctx, say: &(dyn Fn(&str) + Sync)) -> Result<Device> {
    if let Some(d) = inside_device(ctx).await { return Ok(d); }
    let before = list_devices(ctx).await?;
    if let Some(d) = before.iter().find(|d| ctx.host.is_me(d)) { return Ok(d.clone()); }
    say("Opening Spotify on this computer…");
    if !(ctx.host.open_spotify)() {
        return Err(anyhow!("Couldn't open Spotify on this computer. Install the Spotify app from spotify.com/download, sign in, then try again."));
    }
    let mut last = before.clone();
    for _ in 0..14 {
        tokio::time::sleep(ctx.device_wait).await;
        last = list_devices(ctx).await?;
        // Ours by name, or a computer that has only just appeared.
        let ours = last.iter().find(|d| ctx.host.is_me(d))
            .or_else(|| last.iter().find(|d| d.kind.eq_ignore_ascii_case("computer") && !before.iter().any(|b| b.id == d.id)));
        if let Some(d) = ours { return Ok(d.clone()); }
    }
    let running = (ctx.host.running)();
    // Listed all along under a name we don't recognize.
    let computers: Vec<_> = last.iter().filter(|d| d.kind.eq_ignore_ascii_case("computer")).collect();
    if running && let [only] = computers[..] { return Ok(only.clone()); }
    let others = if last.is_empty() { "Spotify lists no players at all.".to_string() }
        else { format!("Spotify only lists: {}.", last.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join(", ")) };
    Err(if running {
        anyhow!("Spotify is open on this computer, but it isn't showing up for the account connected here. Check that the Spotify app is signed in to the same account and online, play any song in it once, then try again. {others}")
    } else {
        anyhow!("Spotify didn't start on this computer. Open the Spotify app yourself, sign in, then try again. {others}")
    })
}

/// Get music playing on this computer and make sure it really is. Returns the player's name.
async fn play_here(ctx: &Ctx, fallback: &[String], say: &(dyn Fn(&str) + Sync)) -> Result<String> {
    let mut d = find_here(ctx, say).await?;
    say(&format!("Moving the music to {}…", d.name));
    let mut trouble = None;
    for attempt in 0..5 {
        if attempt > 0 {
            tokio::time::sleep(ctx.device_wait).await;
            // Its id can change while Spotify is starting up.
            if let Some(again) = list_devices(ctx).await?.into_iter().find(|x| x.name == d.name) { d = again; }
        }
        let moved = if attempt < 2 || fallback.is_empty() {
            api(ctx, Method::PUT, "/me/player", &[], Some(&json!({ "device_ids": [d.id], "play": true }))).await
        } else {
            // Nothing to carry over: start something there instead.
            let (uris, _) = window(fallback, 0);
            api(ctx, Method::PUT, "/me/player/play", &[("device_id", d.id.clone())], Some(&json!({ "uris": uris }))).await
        };
        if let Err(e) = moved {
            if status_of(&e) == 429 || e.to_string().contains("Premium") { return Err(e); }
            trouble = Some(e);
            continue;
        }
        trouble = None;
        for _ in 0..2 {
            tokio::time::sleep(ctx.device_wait).await;
            let p = parse_playback(&get(ctx, "/me/player", &[]).await?);
            if p.playing && p.device.is_some_and(|x| x.id == d.id || x.name == d.name) {
                *ctx.preferred.lock().unwrap() = Some(d.id.clone());
                return Ok(d.name);
            }
        }
    }
    Err(match trouble {
        Some(e) => anyhow!("Spotify wouldn't play on {}: {e}", d.name),
        None => anyhow!("Spotify accepted {} but nothing started. Play any song in the Spotify app once, then try again.", d.name),
    })
}

fn pick_device<'a>(host: &Host, devices: &'a [Device], preferred: Option<&str>) -> Option<&'a Device> {
    preferred.and_then(|p| devices.iter().find(|d| d.id == p))
        .or_else(|| devices.iter().find(|d| d.name == "Afterglow"))
        .or_else(|| devices.iter().find(|d| d.active))
        // Rather this computer than a phone or TV in another room.
        .or_else(|| devices.iter().find(|d| host.is_me(d)))
        .or_else(|| devices.iter().find(|d| d.kind.eq_ignore_ascii_case("computer")))
        .or_else(|| devices.first())
}

/// At most 100 URIs around `start`, and the start index within that window.
fn window(uris: &[String], start: usize) -> (&[String], usize) {
    let start = start.min(uris.len().saturating_sub(1));
    let from = if uris.len() <= 100 { 0 } else { start };
    let to = (from + 100).min(uris.len());
    (&uris[from..to], start - from)
}

fn control_request(cmd: &Cmd) -> Option<(Method, &'static str, Vec<(&'static str, String)>, Option<Value>)> {
    Some(match cmd {
        Cmd::Play => (Method::PUT, "/me/player/play", vec![], None),
        Cmd::Pause => (Method::PUT, "/me/player/pause", vec![], None),
        Cmd::Next => (Method::POST, "/me/player/next", vec![], None),
        Cmd::Prev => (Method::POST, "/me/player/previous", vec![], None),
        Cmd::Seek(ms) => (Method::PUT, "/me/player/seek", vec![("position_ms", ms.to_string())], None),
        Cmd::Volume(v) => (Method::PUT, "/me/player/volume", vec![("volume_percent", (*v).min(100).to_string())], None),
        Cmd::Shuffle(on) => (Method::PUT, "/me/player/shuffle", vec![("state", on.to_string())], None),
        Cmd::Repeat(r) => {
            let state = match r { Repeat::Off => "off", Repeat::Context => "context", Repeat::Track => "track" };
            (Method::PUT, "/me/player/repeat", vec![("state", state.into())], None)
        }
        Cmd::PlayUris { uris, start } => {
            if uris.is_empty() { return None; }
            let (w, pos) = window(uris, *start);
            (Method::PUT, "/me/player/play", vec![], Some(json!({ "uris": w, "offset": { "position": pos } })))
        }
        Cmd::PlayContext(uri) => (Method::PUT, "/me/player/play", vec![], Some(json!({ "context_uri": uri }))),
        Cmd::PlayIn { context, uri } => (Method::PUT, "/me/player/play", vec![], Some(json!({ "context_uri": context, "offset": { "uri": uri } }))),
        Cmd::Queue(uri) => (Method::POST, "/me/player/queue", vec![("uri", uri.clone())], None),
        _ => return None,
    })
}

async fn control(ctx: &Ctx, cmd: &Cmd) -> Result<()> {
    if let Cmd::Transfer { id, play } = cmd {
        *ctx.preferred.lock().unwrap() = Some(id.clone());
        api(ctx, Method::PUT, "/me/player", &[], Some(&json!({ "device_ids": [id], "play": play }))).await?;
        return Ok(());
    }
    // The player in here takes these directly.
    if match cmd {
        Cmd::Play => ctx.inside.act("resume"),
        Cmd::Pause => ctx.inside.act("pause"),
        Cmd::Next => ctx.inside.act("next"),
        Cmd::Prev => ctx.inside.act("prev"),
        Cmd::Seek(ms) => ctx.inside.seek(*ms),
        _ => false,
    } { return Ok(()); }
    let Some((method, path, query, body)) = control_request(cmd) else { return Ok(()) };
    let Err(e) = api(ctx, method.clone(), path, &query, body.as_ref()).await else { return Ok(()) };
    let no_device = e.downcast_ref::<ApiError>()
        .is_some_and(|a| a.reason == "NO_ACTIVE_DEVICE" || (a.status == 404 && a.message.contains("device")));
    // Pausing with nothing active needs no device to be woken.
    if !no_device || matches!(cmd, Cmd::Pause) { return Err(e); }
    let mut devices = list_devices(ctx).await?;
    // Our own player may not be in Spotify's list yet.
    if matches!(cmd, Cmd::Play | Cmd::PlayUris { .. } | Cmd::PlayIn { .. } | Cmd::PlayContext(_)) && let Some(d) = inside_device(ctx).await {
        *ctx.preferred.lock().unwrap() = Some(d.id.clone());
        if !devices.iter().any(|x| x.id == d.id) { devices.insert(0, d); }
    }
    let preferred = ctx.preferred.lock().unwrap().clone();
    let chosen = |l: &[Device]| l.iter().any(|d| ctx.host.is_me(d) || d.name == "Afterglow" || Some(&d.id) == preferred.as_ref());
    if !chosen(&devices) && matches!(cmd, Cmd::Play | Cmd::PlayUris { .. } | Cmd::PlayIn { .. } | Cmd::PlayContext(_)) {
        // Before settling for a phone or a TV, try to get this computer going.
        match find_here(ctx, &|m| ctx.toast(m)).await {
            Ok(d) => devices.insert(0, Device { active: true, ..d }),
            Err(e) if devices.is_empty() => return Err(e),
            Err(e) => ctx.toast(e.to_string()),
        }
    }
    let Some(d) = pick_device(&ctx.host, &devices, preferred.as_deref()) else {
        return Err(anyhow!("No Spotify player found. Open the devices list and choose Play on this computer."));
    };
    let mut q = query.clone();
    q.push(("device_id", d.id.clone()));
    api(ctx, method, path, &q, body.as_ref()).await?;
    Ok(())
}

// ---------------------------------------------------------------- library, search, queue

async fn data_cmd(ctx: Arc<Ctx>, cmd: Cmd) {
    let epoch = ctx.epoch();
    let result: Result<()> = async {
        match cmd {
            Cmd::LoadQueue => {
                let v = get(&ctx, "/me/player/queue", &[]).await?;
                let q = v["queue"].as_array().into_iter().flatten().filter_map(|t| parse_track(t, None)).collect();
                ctx.emit(Event::Queue(q));
            }
            Cmd::PlayHere { fallback } => {
                let say = |m: &str| ctx.emit(Event::Here { message: m.into(), done: false });
                say("Looking for Spotify on this computer…");
                let r = play_here(&ctx, &fallback, &say).await;
                if ctx.epoch() != epoch { return Ok(()); }
                ctx.emit(Event::Here { message: match r { Ok(name) => format!("Playing on this computer ({name})"), Err(e) => e.to_string() }, done: true });
                ctx.emit(Event::Devices(list_devices(&ctx).await?));
                ctx.poll_now.notify_one();
            }
            Cmd::LoadDevices => {
                let d = list_devices(&ctx).await?;
                ctx.emit(Event::Devices(d));
            }
            Cmd::LoadLibrary => {
                // Last time's is there at once, and good enough for a while.
                let old = recall(&ctx, "library");
                let age = old.as_ref().and_then(|k| k.mark.parse::<i64>().ok()).map_or(i64::MAX, |t| now_secs() - t);
                if let Some(k) = old { ctx.emit(Event::Library(k.items.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())); }
                if !(0..1800).contains(&age) { load_library(&ctx, epoch).await; }
            }
            Cmd::LoadTracks(collection) => {
                let tracks = match load_tracks(&ctx, &collection).await {
                    Ok(t) => t,
                    Err(e) => {
                        if collection.kind == Kind::Playlist && matches!(status_of(&e), 403 | 404) {
                            ctx.toast("Spotify only shares track lists for playlists you own or collaborate on. You can still play it.");
                        } else {
                            ctx.toast(e.to_string());
                        }
                        Vec::new()
                    }
                };
                if ctx.epoch() == epoch { ctx.emit(Event::Tracks { collection, tracks }); }
            }
            Cmd::Search(query) => search(&ctx, query).await?,
            Cmd::SetLiked { uri, liked } => {
                let method = if liked { Method::PUT } else { Method::DELETE };
                match api(&ctx, method, "/me/library", &[("uris", uri.clone())], None).await {
                    Ok(_) => ctx.emit(Event::Liked { uri, liked }),
                    Err(e) => {
                        ctx.emit(Event::Liked { uri, liked: !liked });
                        return Err(e);
                    }
                }
            }
            Cmd::CheckLiked(uri) => {
                let v = get(&ctx, "/me/library/contains", &[("uris", uri.clone())]).await?;
                if let Some(liked) = v[0].as_bool() { ctx.emit(Event::Liked { uri, liked }); }
            }
            Cmd::CreatePlaylist(name) => {
                api(&ctx, Method::POST, "/me/playlists", &[], Some(&json!({ "name": name, "public": false }))).await?;
                ctx.toast(format!("Created “{name}”"));
                load_library(&ctx, epoch).await;
            }
            Cmd::RenamePlaylist { id, name } => {
                let r = api(&ctx, Method::PUT, &format!("/playlists/{id}"), &[], Some(&json!({ "name": name }))).await;
                if r.is_err() { load_library(&ctx, epoch).await; }
                r.map_err(|e| if status_of(&e) == 403 { anyhow!("Only a playlist's owner can rename it") } else { e })?;
            }
            Cmd::LoadArtist(c) => {
                let r = load_artist(&ctx, &c).await;
                if ctx.epoch() != epoch { return Ok(()); }
                match r {
                    Ok(a) => ctx.emit(Event::Artist { id: c.id, artist: Some(Box::new(a)) }),
                    Err(e) => { ctx.emit(Event::Artist { id: c.id, artist: None }); return Err(e); }
                }
            }
            _ => {}
        }
        Ok(())
    }
    .await;
    if let Err(e) = result
        && ctx.epoch() == epoch
    {
        ctx.toast(e.to_string());
    }
}

/// Positions in `entries` for what the app shows at `index`.
fn position_of(entries: &[Entry], index: usize) -> Option<usize> {
    entries.iter().enumerate().filter(|(_, e)| e.shown).nth(index).map(|(i, _)| i)
}

/// Where to insert so that the app shows the new song at `index`.
fn slot_for(entries: &[Entry], index: usize) -> usize { position_of(entries, index).unwrap_or(entries.len()) }

#[derive(Clone, Debug, PartialEq)]
struct Entry { uri: String, shown: bool }
impl Entry {
    fn parse(v: &Value) -> Self {
        let inner = if v["item"].is_object() { &v["item"] } else { &v["track"] };
        Entry { uri: s(&inner["uri"]), shown: parse_entry(v).is_some() }
    }
}

/// Carry out one change to a playlist's songs. If anything is off, tell the user and show what Spotify has.
async fn edit_playlist(ctx: &Ctx, cmd: Cmd) {
    let epoch = ctx.epoch();
    let (id, list) = match &cmd {
        Cmd::AddToPlaylist { playlist_id, .. } => (playlist_id.clone(), None),
        Cmd::RemoveFromPlaylist { list, .. } | Cmd::MoveInPlaylist { list, .. } | Cmd::InsertInPlaylist { list, .. } => (list.id.clone(), Some(list.clone())),
        _ => return,
    };
    let Err(e) = try_edit(ctx, &id, cmd).await else { return };
    if ctx.epoch() != epoch { return; }
    ctx.toast(if status_of(&e) == 403 { "You can only change playlists you own or collaborate on".into() } else { format!("Playlist not changed: {e}") });
    if let Some(list) = list && let Ok(tracks) = load_tracks(ctx, &list).await && ctx.epoch() == epoch {
        ctx.emit(Event::Tracks { collection: list, tracks });
    }
}

async fn try_edit(ctx: &Ctx, id: &str, cmd: Cmd) -> Result<()> {
    let path = format!("/playlists/{id}/items");
    let insert = async |uri: &str, at: usize| api(ctx, Method::POST, &path, &[], Some(&json!({ "uris": [uri], "position": at }))).await;
    if let Cmd::AddToPlaylist { uri, .. } = cmd {
        api(ctx, Method::POST, &path, &[], Some(&json!({ "uris": [uri] }))).await?;
        if let Some(e) = ctx.entries.lock().unwrap().get_mut(id) { e.push(Entry { uri, shown: true }); }
        ctx.toast("Added to playlist");
        return Ok(());
    }
    let mut entries = ctx.entries.lock().unwrap().get(id).cloned().ok_or_else(|| anyhow!("its songs aren't loaded yet"))?;
    // The playlist may have been changed on another device: make sure the song is still where we think.
    let find = async |entries: &[Entry], index: usize, uri: &str| -> Result<usize> {
        let at = position_of(entries, index).filter(|&i| entries[i].uri == uri).ok_or_else(|| anyhow!("the song has moved"))?;
        let v = get(ctx, &path, &[("limit", "1".into()), ("offset", at.to_string())]).await?;
        if v["items"][0].is_object() && Entry::parse(&v["items"][0]).uri == uri { Ok(at) } else { Err(anyhow!("it was changed somewhere else, so it has been reloaded")) }
    };
    match cmd {
        Cmd::InsertInPlaylist { to, uri, .. } => {
            let at = slot_for(&entries, to);
            insert(&uri, at).await?;
            entries.insert(at, Entry { uri, shown: true });
        }
        Cmd::MoveInPlaylist { from, to, uri, .. } => {
            let at = find(&entries, from, &uri).await?;
            let e = entries.remove(at);
            let new = slot_for(&entries, to);
            entries.insert(new, e);
            // Spotify counts the target before the song is lifted out.
            let before = if new >= at { new + 1 } else { new };
            api(ctx, Method::PUT, &path, &[], Some(&json!({ "range_start": at, "insert_before": before, "range_length": 1 }))).await?;
        }
        Cmd::RemoveFromPlaylist { index, uri, .. } => {
            let at = find(&entries, index, &uri).await?;
            api(ctx, Method::DELETE, &path, &[], Some(&json!({ "items": [{ "uri": uri }] }))).await?;
            entries.remove(at);
            // Removing goes by song, which takes every copy with it. Put the other copies back.
            let copies: Vec<usize> = entries.iter().enumerate().filter(|(_, e)| e.uri == uri).map(|(i, _)| i).collect();
            if !copies.is_empty() {
                let left = get(ctx, &path, &[("limit", "1".into())]).await?["total"].as_u64().unwrap_or(0) as usize;
                if left + copies.len() <= entries.len() { for i in copies { insert(&uri, i).await?; } }
            }
        }
        _ => {}
    }
    ctx.entries.lock().unwrap().insert(id.into(), entries);
    Ok(())
}

/// "2024 • 12 songs"
fn release(v: &Value) -> Option<Collection> {
    let mut c = parse_album(v)?;
    let year: String = s(&v["release_date"]).chars().take(4).collect();
    c.subtitle = match v["total_tracks"].as_u64() { Some(1) => format!("{year} • 1 song"), Some(n) => format!("{year} • {n} songs"), None => year };
    Some(c)
}

async fn load_artist(ctx: &Ctx, c: &Collection) -> Result<Artist> {
    let path = format!("/artists/{}/albums", c.id);
    let group = |g: &str, most: usize| { let (path, q) = (path.clone(), [("include_groups", g.to_string())]); async move { pages(ctx, &path, &q, 10, most).await } };
    let find = |offset: usize| {
        let q = [("q", format!("artist:\"{}\"", c.name.replace('"', ""))), ("type", "track".into()), ("limit", "10".into()), ("offset", offset.to_string())];
        async move { get(ctx, "/search", &q).await }
    };
    let about = format!("/artists/{}", c.id);
    let (me, albums, singles, comps, on, s1, s2) = tokio::join!(
        get(ctx, &about, &[]), group("album", 5), group("single", 5), group("compilation", 1), group("appears_on", 2), find(0), find(10),
    );
    // One failed part leaves a gap; only everything failing is an error.
    let mut trouble = None;
    let mut some = false;
    let mut ok = |r: Result<Vec<Value>>| match r { Ok(v) => { some = true; v } Err(e) => { trouble.get_or_insert(e); Vec::new() } };
    let (albums, singles, comps, on) = (ok(albums), ok(singles), ok(comps), ok(on));
    let tracks = |r: Result<Value>| r.map(|v| v["tracks"]["items"].as_array().cloned().unwrap_or_default());
    let songs = [ok(tracks(s1)), ok(tracks(s2))].concat();
    if let Some(e) = trouble { if !some { return Err(e); } ctx.toast(format!("Part of this page didn't load: {e}")); }
    // The same record often exists in several editions.
    let list = |v: Vec<Value>, own: bool| {
        let mut seen = HashSet::new();
        v.iter().filter_map(|a| if own { release(a) } else { parse_album(a) }).filter(|a| seen.insert(a.name.to_lowercase())).collect::<Vec<_>>()
    };
    let mut col = c.clone();
    if let Ok(v) = me { if let Some(a) = parse_artist(&v) { col.name = a.name; } col.art_url = image_url(&v["images"], 600).or(col.art_url); }
    let mut names = HashSet::new();
    let songs = songs.iter().filter_map(|t| parse_track(t, None))
        .filter(|t| t.artist_ids.contains(&c.id) && names.insert(t.name.to_lowercase())).collect();
    Ok(Artist { col, songs, albums: list(albums, true), singles: list(singles, true), compilations: list(comps, true), appears_on: list(on, false) })
}

fn pseudo(kind: Kind, id: &str, name: &str, subtitle: &str) -> Collection {
    Collection { kind, id: id.into(), uri: String::new(), name: name.into(), subtitle: subtitle.into(), art_url: None, access: Access::View }
}

async fn followed_artists(ctx: &Ctx) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..6 {
        let mut q = vec![("type", "artist".to_string()), ("limit", "50".to_string())];
        if let Some(a) = &after { q.push(("after", a.clone())); }
        let v = get(ctx, "/me/following", &q).await?;
        if let Some(a) = v["artists"]["items"].as_array() { out.extend(a.iter().cloned()); }
        after = v["artists"]["cursors"]["after"].as_str().map(str::to_string);
        if after.is_none() { break; }
    }
    Ok(out)
}

async fn load_library(ctx: &Ctx, epoch: u64) {
    let mut lib = vec![
        pseudo(Kind::Liked, "liked", "Liked Songs", "Everything you've saved"),
        pseudo(Kind::Top, "top", "Top Tracks", "Your most played"),
        pseudo(Kind::Recent, "recent", "Recently Played", "Where you left off"),
    ];
    let mut error = None;
    match pages(ctx, "/me/playlists", &[], 50, 10).await {
        Ok(v) => { let me = ctx.me.lock().unwrap().clone(); lib.extend(v.iter().filter_map(|p| parse_playlist(p, &me))) },
        Err(e) => error = Some(e),
    }
    if ctx.epoch() != epoch { return; }
    // Show playlists right away; albums and artists follow.
    if recall(ctx, "library").is_none() { ctx.emit(Event::Library(lib.clone())); }
    let top_q = [("limit", "30".to_string())];
    let (albums, followed, top) = tokio::join!(
        pages(ctx, "/me/albums", &[], 50, 6),
        followed_artists(ctx),
        get(ctx, "/me/top/artists", &top_q),
    );
    match albums {
        Ok(v) => lib.extend(v.iter().filter_map(|a| parse_album(&a["album"]))),
        Err(e) => error = Some(e),
    }
    let mut seen = HashSet::new();
    match followed {
        Ok(v) => lib.extend(v.iter().filter_map(parse_artist).filter(|a| seen.insert(a.id.clone()))),
        Err(e) => error = Some(e),
    }
    match top {
        Ok(v) => lib.extend(v["items"].as_array().into_iter().flatten().filter_map(parse_artist).filter(|a| seen.insert(a.id.clone()))),
        Err(e) => error = Some(e),
    }
    if ctx.epoch() != epoch { return; }
    let limited = error.as_ref().is_some_and(|e| status_of(e) == 429);
    if limited && let Some(old) = recall(ctx, "library").map(|k| k.items.into_iter().filter_map(|v| serde_json::from_value::<Collection>(v).ok()).collect::<Vec<_>>()).filter(|o| o.len() > lib.len()) { lib = old; }
    if error.is_none() { keep(ctx, "library", &now_secs().to_string(), &lib.iter().filter_map(|c| serde_json::to_value(c).ok()).collect::<Vec<_>>()); }
    ctx.emit(Event::Library(lib));
    if let Some(e) = error { ctx.toast(format!("Part of your library didn't load: {e}")); }
}

fn unique(tracks: impl IntoIterator<Item = Track>) -> Vec<Track> {
    let mut seen = HashSet::new();
    tracks.into_iter().filter(|t| seen.insert(t.id.clone())).collect()
}

async fn album_tracks(ctx: &Ctx, album: &Value) -> Result<Vec<Track>> {
    let id = album["id"].as_str().ok_or_else(|| anyhow!("album has no id"))?;
    let v = pages(ctx, &format!("/albums/{id}/tracks"), &[], 50, 6).await?;
    Ok(v.iter().filter_map(|t| parse_track(t, Some(album))).collect())
}

/// A list as it was last time, with a mark that tells whether it has changed since.
#[derive(Serialize, Deserialize)]
struct Kept { mark: String, items: Vec<Value> }
fn kept_path(ctx: &Ctx, id: &str) -> Option<PathBuf> {
    if cfg!(test) { return None; }
    let safe = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>();
    Some(crate::paths::cache()?.join("lists").join(format!("{}-{}.json", safe(&ctx.me.lock().unwrap()), safe(id))))
}
fn recall(ctx: &Ctx, id: &str) -> Option<Kept> { serde_json::from_slice(&std::fs::read(kept_path(ctx, id)?).ok()?).ok() }
fn keep(ctx: &Ctx, id: &str, mark: &str, items: &[Value]) {
    let Some(p) = kept_path(ctx, id) else { return };
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    if let Ok(j) = serde_json::to_vec(&Kept { mark: mark.into(), items: items.iter().map(slim).collect() }) { let _ = std::fs::write(p, j); }
}
/// Only what the app reads of a list's entry.
fn slim(v: &Value) -> Value {
    let t = if v["item"].is_object() { &v["item"] } else if v["track"].is_object() { &v["track"] } else { return v.clone() };
    let al = &t["album"];
    let artists: Vec<Value> = t["artists"].as_array().into_iter().flatten().map(|a| json!({ "id": a["id"], "name": a["name"] })).collect();
    json!({ "is_local": v["is_local"], "item": { "type": t["type"], "is_local": t["is_local"], "id": t["id"], "uri": t["uri"], "name": t["name"], "duration_ms": t["duration_ms"], "explicit": t["explicit"],
        "artists": artists, "album": { "id": al["id"], "name": al["name"], "images": al["images"] } } })
}

/// Liked songs: the first page and the count give away any change.
async fn liked(ctx: &Ctx) -> Result<Vec<Value>> {
    let first = match get(ctx, "/me/tracks", &[("limit", "50".into()), ("offset", "0".into())]).await {
        Ok(v) => v,
        Err(e) => return recall(ctx, "liked").filter(|_| status_of(&e) == 429).map(|k| k.items).ok_or(e),
    };
    let mut items = first["items"].as_array().cloned().unwrap_or_default();
    let ids = items.iter().map(|v| s(&slim(v)["item"]["id"])).collect::<Vec<_>>().join(",");
    let mark = format!("{} {ids}", first["total"]);
    if let Some(k) = recall(ctx, "liked").filter(|k| k.mark == mark) { return Ok(k.items); }
    let mut whole = true;
    let mut more = first["next"].as_str().is_some();
    while more && items.len() < 2000 {
        match get(ctx, "/me/tracks", &[("limit", "50".into()), ("offset", items.len().to_string())]).await {
            Ok(v) => {
                let a = v["items"].as_array().cloned().unwrap_or_default();
                more = v["next"].as_str().is_some() && !a.is_empty();
                items.extend(a);
            }
            Err(e) => { ctx.toast(format!("List is incomplete: {e}")); whole = false; break; }
        }
    }
    if whole { keep(ctx, "liked", &mark, &items); }
    Ok(items)
}

/// A playlist's entries. Its snapshot changes with every edit.
async fn playlist_items(ctx: &Ctx, id: &str) -> Result<Vec<Value>> {
    let mark = async || get(ctx, &format!("/playlists/{id}"), &[("fields", "snapshot_id".into())]).await.map(|v| s(&v["snapshot_id"]));
    let old = recall(ctx, id);
    let mut now = None;
    if let Some(k) = old {
        match mark().await {
            Ok(m) if m == k.mark => return Ok(k.items),
            Ok(m) => now = Some(m),
            // Better last time's songs than none.
            Err(e) if status_of(&e) == 429 => return Ok(k.items),
            Err(_) => {}
        }
    }
    let v = pages(ctx, &format!("/playlists/{id}/items"), &[], 50, 40).await?;
    // One page isn't worth keeping, and a list cut short by a limit mustn't pass for the whole.
    if v.len() > 50 && kept_path(ctx, id).is_some() && ctx.blocked("/playlists") == 0 {
        if now.is_none() { now = mark().await.ok(); }
        if let Some(m) = now.filter(|m| !m.is_empty()) { keep(ctx, id, &m, &v); }
    }
    Ok(v)
}

async fn load_tracks(ctx: &Ctx, c: &Collection) -> Result<Vec<Track>> {
    Ok(match c.kind {
        Kind::Liked => liked(ctx).await?.iter().filter_map(parse_entry).collect(),
        Kind::Playlist => {
            let v = playlist_items(ctx, &c.id).await?;
            ctx.entries.lock().unwrap().insert(c.id.clone(), v.iter().map(Entry::parse).collect());
            v.iter().filter_map(parse_entry).collect()
        }
        Kind::Top => pages(ctx, "/me/top/tracks", &[], 50, 2).await?.iter().filter_map(|t| parse_track(t, None)).collect(),
        Kind::Recent => {
            let v = get(ctx, "/me/player/recently-played", &[("limit", "50".into())]).await?;
            unique(v["items"].as_array().into_iter().flatten().filter_map(parse_entry))
        }
        Kind::Album => {
            // Albums don't change.
            let album = match recall(ctx, &c.id).and_then(|k| k.items.into_iter().next()) {
                Some(a) => a,
                None => {
                    let a = get(ctx, &format!("/albums/{}", c.id), &[]).await?;
                    keep(ctx, &c.id, "", std::slice::from_ref(&a));
                    a
                }
            };
            // Its first fifty songs come with it.
            match album["tracks"]["items"].as_array().filter(|_| album["tracks"]["next"].is_null()) {
                Some(a) if !a.is_empty() => a.iter().filter_map(|t| parse_track(t, Some(&album))).collect(),
                _ => album_tracks(ctx, &album).await?,
            }
        }
        Kind::Artist => {
            let albums = pages(ctx, &format!("/artists/{}/albums", c.id), &[("include_groups", "album,single".into())], 10, 3).await?;
            let mut out = Vec::new();
            let mut first_error = None;
            for a in albums.iter().take(12) {
                match album_tracks(ctx, a).await {
                    // Keep only tracks this artist is on.
                    Ok(t) => out.extend(t.into_iter().filter(|t| t.artist_ids.contains(&c.id))),
                    Err(e) => {
                        let limited = status_of(&e) == 429;
                        first_error = Some(e);
                        if limited { break; }
                    }
                }
            }
            if let Some(e) = first_error {
                if out.is_empty() { return Err(e); }
                ctx.toast(format!("List is incomplete: {e}"));
            }
            unique(out)
        }
    })
}

async fn search(ctx: &Ctx, query: String) -> Result<()> {
    if query.trim().is_empty() {
        ctx.emit(Event::SearchResults { query, tracks: vec![], collections: vec![] });
        return Ok(());
    }
    let turn = ctx.search_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let q = [("q", query.clone()), ("type", "track,artist,album,playlist".into()), ("limit", "10".into())];
    let first = get(ctx, "/search", &q).await?;
    let list = |v: &Value, k: &str| v[k]["items"].as_array().cloned().unwrap_or_default();
    let mut tracks: Vec<Track> = list(&first, "tracks").iter().filter_map(|t| parse_track(t, None)).collect();
    let mut collections: Vec<Collection> = list(&first, "artists").iter().take(5).filter_map(parse_artist).collect();
    collections.extend(list(&first, "albums").iter().filter_map(parse_album));
    let me = ctx.me.lock().unwrap().clone();
    collections.extend(list(&first, "playlists").iter().filter_map(|p| parse_playlist(p, &me)));
    ctx.emit(Event::SearchResults { query: query.clone(), tracks: tracks.clone(), collections: collections.clone() });
    if first["tracks"]["next"].as_str().is_none() { return Ok(()); }
    // More songs only if this is what they were typing toward.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    for offset in [10, 20] {
        if ctx.search_seq.load(Ordering::SeqCst) != turn { return Ok(()); }
        let q = [("q", query.clone()), ("type", "track".into()), ("limit", "10".into()), ("offset", offset.to_string())];
        let Ok(v) = get(ctx, "/search", &q).await else { break };
        tracks.extend(list(&v, "tracks").iter().filter_map(|t| parse_track(t, None)));
    }
    ctx.emit(Event::SearchResults { query, tracks: unique(tracks), collections });
    Ok(())
}

// ---------------------------------------------------------------- lyrics

/// "mm:ss", "mm:ss.xx" or "mm:ss.xxx" -> ms.
fn parse_stamp(tag: &str) -> Option<u32> {
    let (m, rest) = tag.split_once(':')?;
    let m: u32 = m.trim().parse().ok()?;
    let secs: f32 = rest.trim().replace(':', ".").parse().ok()?;
    if !(0.0..60.0).contains(&secs) || m > 10_000 { return None; }
    Some(m * 60_000 + (secs * 1000.0).round() as u32)
}

fn parse_lrc(text: &str) -> Vec<(u32, String)> {
    let mut lines = Vec::new();
    let mut offset = 0i64;
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(ms) = parse_stamp(tag) {
                stamps.push(ms);
            } else if let Some(o) = tag.strip_prefix("offset:") {
                offset = o.trim().parse().unwrap_or(0);
            } else if !tag.contains(':') {
                break; // e.g. "[Chorus]" is part of the text
            }
            rest = tail.trim_start();
        }
        for t in stamps { lines.push((t, rest.to_string())); }
    }
    // A positive offset means the lyrics should appear sooner.
    for l in &mut lines { l.0 = (l.0 as i64 - offset).max(0) as u32; }
    lines.sort_by_key(|l| l.0);
    lines
}

fn lyrics_from(v: &Value) -> Option<Lyrics> {
    if let Some(synced) = v["syncedLyrics"].as_str() {
        let lines = parse_lrc(synced);
        if !lines.is_empty() { return Some(Lyrics { lines, synced: true }); }
    }
    if let Some(plain) = v["plainLyrics"].as_str().filter(|p| !p.trim().is_empty()) {
        return Some(Lyrics { lines: plain.lines().map(|l| (0, l.trim().to_string())).collect(), synced: false });
    }
    (v["instrumental"].as_bool() == Some(true)).then(|| Lyrics { lines: vec![(0, "♪ Instrumental ♪".into())], synced: false })
}

/// Best search hit: close in length, synced preferred.
fn best_hit(hits: &[Value], secs: f64) -> Option<Lyrics> {
    let close = |h: &&Value| secs <= 0.0 || h["duration"].as_f64().is_some_and(|d| (d - secs).abs() <= 4.0);
    hits.iter().filter(close).find(|h| h["syncedLyrics"].is_string())
        .or_else(|| hits.iter().find(close))
        .and_then(lyrics_from)
}

async fn fetch_json(http: &reqwest::Client, url: &str, query: &[(&str, String)]) -> Option<Value> {
    let res = http.get(url).query(query).send().await.ok()?;
    if !res.status().is_success() { return None; }
    res.json().await.ok()
}

async fn fetch_lyrics(http: &reqwest::Client, t: &Track) -> Option<Lyrics> {
    let artist = t.artists.first().cloned().unwrap_or_default();
    let secs = (t.duration_ms as f64 / 1000.0).round();
    let mut q = vec![("track_name", t.name.clone()), ("artist_name", artist.clone())];
    let mut exact = q.clone();
    exact.push(("album_name", t.album.clone()));
    exact.push(("duration", format!("{secs:.0}")));
    let got = fetch_json(http, "https://lrclib.net/api/get", &exact).await.and_then(|v| lyrics_from(&v));
    if got.as_ref().is_some_and(|l| l.synced) { return got; }
    // Drop "- Remastered 2011" style suffixes for the fuzzy search.
    if let Some((base, _)) = t.name.split_once(" - ") { q[0].1 = base.to_string(); }
    let hit = fetch_json(http, "https://lrclib.net/api/search", &q).await
        .and_then(|v| v.as_array().and_then(|a| best_hit(a, secs)));
    match hit {
        Some(h) if h.synced || got.is_none() => Some(h),
        _ => got,
    }
}

// ---------------------------------------------------------------- artwork

fn art_cache_path(url: &str) -> Option<PathBuf> {
    let name = URL_SAFE_NO_PAD.encode(Sha256::digest(url.as_bytes()));
    crate::paths::cache().map(|d| d.join("art").join(name))
}

fn decode_art(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>)> {
    let mut img = image::load_from_memory(bytes)?;
    if img.width() > 512 || img.height() > 512 {
        img = img.resize(512, 512, image::imageops::FilterType::Triangle);
    }
    let rgba = img.into_rgba8();
    Ok((rgba.width() as usize, rgba.height() as usize, rgba.into_raw()))
}

async fn fetch_art(ctx: &Ctx, url: &str) -> Result<(usize, usize, Vec<u8>)> {
    let path = art_cache_path(url);
    if let Some(bytes) = path.as_ref().and_then(|p| std::fs::read(p).ok()) {
        match tokio::task::spawn_blocking(move || decode_art(&bytes)).await? {
            Ok(a) => return Ok(a),
            Err(_) => { let _ = std::fs::remove_file(path.as_ref().unwrap()); }
        }
    }
    let res = ctx.http.get(url).send().await?.error_for_status()?;
    if res.content_length().is_some_and(|n| n > 12_000_000) { return Err(anyhow!("image too large")); }
    let bytes = res.bytes().await?;
    tokio::task::spawn_blocking(move || {
        let art = decode_art(&bytes)?;
        if let Some(p) = path {
            let _ = std::fs::create_dir_all(p.parent().unwrap());
            let _ = std::fs::write(p, &bytes);
        }
        Ok(art)
    })
    .await?
}

async fn load_art(ctx: Arc<Ctx>, url: String) {
    if !url.starts_with("https://") && !url.starts_with("http://") { return; }
    if !ctx.art_busy.lock().unwrap().insert(url.clone()) { return; }
    if let Ok(_slot) = ctx.art_slots.acquire().await
        && let Ok((width, height, rgba)) = fetch_art(&ctx, &url).await
    {
        ctx.emit(Event::Art { url: url.clone(), width, height, rgba });
    }
    ctx.art_busy.lock().unwrap().remove(&url);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_kept_apart_and_said_plainly() {
        let c = ctx_for(String::new(), host(|| false));
        assert_eq!(c.blocked("/me/player/next"), 0);
        // The allowance for one kind of request leaves the others alone.
        c.block("/playlists/abc/items", 4000, true);
        assert!(c.blocked("/playlists/xyz") > 3900 && c.blocked("/me/player") == 0);
        // Too many at once goes for everything.
        c.block("/me/player/queue", 30, false);
        assert!((25..=30).contains(&c.blocked("/search")));
        assert!(limit_words(5, false).contains("5 seconds") && limit_words(4000, true).contains("allowance") && limit_words(4000, true).contains('M'));
        assert_eq!((bucket("/me/player/queue"), bucket("/albums/1/tracks")), ("/me/player".into(), "/albums".into()));
    }

    #[tokio::test]
    async fn a_used_up_allowance_does_not_keep_anyone_out() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let asked = Arc::new(StdMutex::new(Vec::<String>::new()));
        let log = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = server.accept().await {
                let mut buf = vec![0u8; 8192];
                let n = c.read(&mut buf).await.unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap_or("").to_string();
                log.lock().unwrap().push(path.clone());
                let (head, body) = if path == "/me" { ("429 Too Many Requests\r\nRetry-After: 64800", r#"{"error":{"status":429,"reason":"QUOTA_EXCEEDED"}}"#) }
                    else { ("200 OK", r#"{"is_playing":true,"progress_ms":0,"item":{"type":"track","id":"1","uri":"u","name":"n","duration_ms":200000}}"#) };
                let _ = c.write_all(format!("HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let mut c = ctx_for(base, host(|| false));
        c.events = tx;
        c.session.get_mut().as_mut().unwrap().announced = false;
        let c = Arc::new(c);
        let polling = tokio::spawn(poll_loop(c.clone()));
        tokio::time::sleep(Duration::from_millis(700)).await;
        polling.abort();
        let got: Vec<Event> = rx.try_iter().collect();
        assert!(got.iter().any(|e| matches!(e, Event::Toast(t) if t.contains("allowance"))));
        assert!(got.iter().any(|e| matches!(e, Event::LoggedIn { .. })));
        // What still works goes on working, and the rest isn't asked for again.
        assert!(got.iter().any(|e| matches!(e, Event::Playback(p) if p.playing)));
        assert_eq!(*asked.lock().unwrap(), ["/me", "/me/player"]);
        assert!(get(&c, "/me", &[]).await.is_err() && asked.lock().unwrap().len() == 2);
    }

    #[test]
    fn spotify_is_asked_seldom() {
        let t = |ms| Some(Track { duration_ms: ms, ..Default::default() });
        let p = |playing, at| pace(&Playback { playing, progress_ms: at, track: t(200_000), device: Some(Device { id: "d".into(), name: "d".into(), kind: "Computer".into(), active: true, volume: 1 }), ..Default::default() }).as_millis();
        assert_eq!((p(true, 0), p(true, 198_000), p(true, 200_000), p(false, 0)), (5000, 2400, 1000, 12_000));
    }

    #[test]
    fn a_kept_entry_reads_like_the_one_from_spotify() {
        let v = json!({ "added_at": "x", "item": { "type": "track", "id": "1", "uri": "spotify:track:1", "name": "N", "duration_ms": 5, "explicit": true, "popularity": 3,
            "artists": [{ "id": "a", "name": "A", "href": "h" }], "album": { "id": "b", "name": "B", "images": [{ "url": "u", "width": 640 }], "x": 1 } } });
        assert_eq!(format!("{:?}", parse_entry(&slim(&v))), format!("{:?}", parse_entry(&v)));
        assert!(parse_entry(&v).is_some() && slim(&v)["item"]["popularity"].is_null());
    }

    #[test]
    fn a_sign_in_from_an_older_version_still_opens() {
        let plain = br#"{"client_id":"c","refresh_token":"r"}"#;
        assert_eq!(read_session(plain).unwrap().refresh_token, "r");
        assert_eq!(read_session(&crate::secret::lock(plain).unwrap()).unwrap().refresh_token, "r");
        assert!(read_session(b"neither").is_none());
    }

    #[test]
    fn lrc() {
        let l = parse_lrc("[ar:X]\n[00:12.50] Hello\n[00:05.00][01:00.123]Twice\n[00:20.00]\n[00:30] [Chorus] go\njunk");
        assert_eq!(l, vec![
            (5000, "Twice".into()), (12500, "Hello".into()), (20000, "".into()),
            (30000, "[Chorus] go".into()), (60123, "Twice".into()),
        ]);
        assert_eq!(parse_lrc("[offset:+500]\n[00:01.00]a"), vec![(500, "a".into())]);
        assert!(parse_lrc("no stamps").is_empty());
    }

    #[test]
    fn lyrics_choice() {
        let hits = [
            json!({"duration": 500.0, "syncedLyrics": "[00:01.00]wrong"}),
            json!({"duration": 201.0, "plainLyrics": "plain"}),
            json!({"duration": 199.0, "syncedLyrics": "[00:01.00]right"}),
        ];
        assert_eq!(best_hit(&hits, 200.0).unwrap().lines[0].1, "right");
        assert!(!lyrics_from(&json!({"instrumental": true})).unwrap().synced);
        assert!(lyrics_from(&json!({"syncedLyrics": null, "plainLyrics": null})).is_none());
    }

    fn track_json(id: &str) -> Value {
        json!({"type": "track", "id": id, "uri": format!("spotify:track:{id}"), "name": "Song", "duration_ms": 1234,
            "artists": [{"id": "a1", "name": "A"}, {"id": "a2", "name": "B"}],
            "album": {"id": "al", "name": "Alb", "images": [{"url": "big", "width": 640}, {"url": "mid", "width": 300}]}})
    }

    #[test]
    fn playlist_positions_count_hidden_entries() {
        let e = |u: &str, shown| Entry { uri: u.into(), shown };
        let list = [e("a", true), e("local", false), e("b", true), e("c", true)];
        assert_eq!(position_of(&list, 1), Some(2));
        assert_eq!(position_of(&list, 3), None);
        assert_eq!((slot_for(&list, 0), slot_for(&list, 2), slot_for(&list, 9)), (0, 3, 4));
        assert_eq!(Entry::parse(&json!({"is_local": true, "item": {"uri": "spotify:local:x"}})), e("spotify:local:x", false));
        assert_eq!(Entry::parse(&json!({"item": track_json("1")})), e("spotify:track:1", true));
    }

    #[test]
    fn who_may_edit() {
        let p = |owner: &str, collab: bool| parse_playlist(&json!({"id": "p", "name": "P", "owner": {"id": owner}, "collaborative": collab}), "me").unwrap().access;
        assert_eq!([p("me", false), p("x", true), p("x", false)], [Access::Full, Access::Songs, Access::View]);
    }

    #[test]
    fn playlist_entries() {
        let new = parse_entry(&json!({"item": track_json("1")})).unwrap();
        let old = parse_entry(&json!({"track": track_json("2")})).unwrap();
        assert_eq!((new.id.as_str(), old.id.as_str()), ("1", "2"));
        assert_eq!(new.artist_line(), "A, B");
        assert_eq!((new.album.as_str(), new.duration_ms), ("Alb", 1234));
        assert_eq!(new.art_url.as_deref(), Some("big"));
        assert!(parse_entry(&json!({"item": null})).is_none());
        assert!(parse_entry(&json!({"is_local": true, "item": track_json("3")})).is_none());
        assert!(parse_entry(&json!({"item": {"type": "episode", "id": "e", "uri": "spotify:episode:e"}})).is_none());
    }

    #[test]
    fn playlist_object() {
        let v = json!({"id": "p", "uri": "spotify:playlist:p", "name": "Mix", "owner": {"display_name": "Me"},
            "items": {"total": 7}, "images": null});
        let c = parse_playlist(&v, "").unwrap();
        assert_eq!(c.subtitle, "Playlist • Me • 7 tracks");
        assert!(c.art_url.is_none());
        assert!(parse_playlist(&Value::Null, "").is_none());
    }

    #[test]
    fn playback_state() {
        let p = parse_playback(&json!({"is_playing": true, "progress_ms": 9, "repeat_state": "track", "shuffle_state": true,
            "device": {"id": "d", "name": "PC", "type": "Computer", "is_active": true, "volume_percent": 55},
            "item": track_json("1")}));
        assert!(p.playing && p.shuffle && p.volume == 55 && p.repeat == Repeat::Track && p.track.is_some());
    }

    #[test]
    fn helpers() {
        // RFC 7636 appendix B
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(parse_callback("GET /callback?code=c&state=s HTTP/1.1", "s").unwrap().unwrap(), "c");
        assert!(parse_callback("GET /callback?code=c&state=x HTTP/1.1", "s").is_none());
        assert!(parse_callback("GET /favicon.ico HTTP/1.1", "s").is_none());
        assert!(parse_callback("GET /callback?error=access_denied&state=s HTTP/1.1", "s").unwrap().is_err());
        let uris: Vec<String> = (0..250).map(|i| i.to_string()).collect();
        let (w, p) = window(&uris, 180);
        assert_eq!((w.len(), p, w[0].as_str()), (70, 0, "180"));
        assert_eq!(window(&uris[..5], 3).1, 3);
        let c = coalesce(vec![Cmd::Volume(1), Cmd::Volume(2), Cmd::Play, Cmd::Volume(3)]);
        assert_eq!(c.len(), 3);
        assert!(matches!(c[0], Cmd::Volume(2)));
        let d = |id: &str, name: &str| Device { id: id.into(), name: name.into(), ..Default::default() };
        let ds = [d("1", "Phone"), d("2", "Afterglow")];
        assert_eq!(pick_device(&host(|| false), &ds, None).unwrap().id, "2");
        assert_eq!(pick_device(&host(|| false), &ds, Some("1")).unwrap().id, "1");
    }

    /// A stand-in for Spotify holding one playlist, following the documented rules:
    /// removal takes every copy of a song, and a move counts its target before lifting the song out.
    async fn fake_spotify(list: Arc<StdMutex<Vec<String>>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut c, _)) = server.accept().await {
                let list = list.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    loop {
                        let (head, body) = loop {
                            let text = String::from_utf8_lossy(&buf).to_string();
                            if let Some((h, b)) = text.split_once("\r\n\r\n") {
                                let n = h.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
                                if b.len() >= n { let out = (h.to_string(), b[..n].to_string()); buf.drain(..h.len() + 4 + n); break out; }
                            }
                            let mut part = [0u8; 4096];
                            match c.read(&mut part).await { Ok(n) if n > 0 => buf.extend_from_slice(&part[..n]), _ => return }
                        };
                        let mut words = head.split_whitespace();
                        let (method, target) = (words.next().unwrap(), words.next().unwrap());
                        let url = url::Url::parse(&format!("http://x{target}")).unwrap();
                        let q = |k: &str| url.query_pairs().find(|p| p.0 == k).map(|p| p.1.parse::<usize>().unwrap());
                        let b: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                        let n = |k: &str| b[k].as_u64().map(|n| n as usize);
                        let answer = {
                            let mut l = list.lock().unwrap();
                            assert_eq!(url.path(), "/playlists/p/items");
                            match method {
                                "GET" => {
                                    let (from, count) = (q("offset").unwrap_or(0), q("limit").unwrap());
                                    let items: Vec<Value> = l.iter().skip(from).take(count).map(|u| match u.strip_prefix("spotify:track:") {
                                        Some(id) => json!({"is_local": false, "item": track_json(id)}),
                                        None => json!({"is_local": true, "item": {"uri": u}}),
                                    }).collect();
                                    json!({"total": l.len(), "items": items, "next": (from + count < l.len()).then_some("more")})
                                }
                                "POST" => {
                                    let at = n("position").unwrap_or(l.len());
                                    assert!(at <= l.len());
                                    l.insert(at, b["uris"][0].as_str().unwrap().into());
                                    json!({"snapshot_id": "s"})
                                }
                                "DELETE" => { l.retain(|u| u != b["items"][0]["uri"].as_str().unwrap()); json!({"snapshot_id": "s"}) }
                                "PUT" => {
                                    let (from, before) = (n("range_start").unwrap(), n("insert_before").unwrap());
                                    let u = l.remove(from);
                                    l.insert(if before > from { before - 1 } else { before }, u);
                                    json!({"snapshot_id": "s"})
                                }
                                m => panic!("{m}"),
                            }
                        }.to_string();
                        c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).as_bytes()).await.unwrap();
                    }
                });
            }
        });
        base
    }

    #[tokio::test]
    async fn playlist_edits_match_what_the_app_shows() {
        let track = |i: usize| format!("spotify:track:{i}");
        let mut start: Vec<String> = (0..60).map(track).collect();
        // Two local files, which the app doesn't show, and a song that is in there three times.
        start.insert(3, "spotify:local:a".into());
        start.insert(40, "spotify:local:b".into());
        start.insert(10, track(5));
        start.push(track(5));
        let there = Arc::new(StdMutex::new(start));
        let (tx, events) = std::sync::mpsc::channel();
        let ctx = Ctx {
            host: host(|| false), device_wait: Duration::ZERO, base: fake_spotify(there.clone()).await, http: reqwest::Client::builder().no_proxy().build().unwrap(), events: tx, wake: Arc::new(|| {}),
            session: Mutex::new(Some(Session { client_id: String::new(), refresh: String::new(), scope: String::new(), access: "t".into(), expires: Instant::now() + Duration::from_secs(3600), announced: true })),
            epoch: AtomicU64::new(0), poll_now: Notify::new(), blocks: Default::default(), told_limit: Default::default(), search_seq: Default::default(), control_seq: Default::default(), preferred: StdMutex::new(None), inside: Default::default(),
            me: Default::default(), entries: Default::default(), art_busy: Default::default(), art_slots: Semaphore::new(1),
        };
        let list = Collection { access: Access::Full, ..pseudo(Kind::Playlist, "p", "P", "") };
        let mut shown: Vec<String> = load_tracks(&ctx, &list).await.unwrap().into_iter().map(|t| t.uri).collect();
        assert_eq!(shown.len(), 62);
        let visible = || there.lock().unwrap().iter().filter(|u| u.starts_with("spotify:track:")).cloned().collect::<Vec<_>>();
        let mut rng = <rand::rngs::StdRng as rand::SeedableRng>::seed_from_u64(4);
        for step in 0..160 {
            let len = shown.len();
            let i = rng.random_range(0..len);
            match step % 4 {
                0 | 1 => {
                    let to = if step % 8 == 0 { len - 1 } else { rng.random_range(0..len) };
                    let uri = shown.remove(i);
                    shown.insert(to, uri.clone());
                    edit_playlist(&ctx, Cmd::MoveInPlaylist { list: list.clone(), from: i, to, uri }).await;
                }
                2 => {
                    // Aim at the repeated song now and then.
                    let i = if step % 3 == 0 { shown.iter().position(|u| *u == track(5)).unwrap_or(i) } else { i };
                    let uri = shown.remove(i);
                    edit_playlist(&ctx, Cmd::RemoveFromPlaylist { list: list.clone(), index: i, uri }).await;
                }
                _ => {
                    let uri = track(if step % 5 == 0 { 5 } else { 1000 + step });
                    let to = rng.random_range(0..=len);
                    shown.insert(to, uri.clone());
                    edit_playlist(&ctx, Cmd::InsertInPlaylist { list: list.clone(), to, uri }).await;
                }
            }
            assert_eq!(visible(), shown, "after step {step}");
        }
        assert_eq!(there.lock().unwrap().iter().filter(|u| u.starts_with("spotify:local")).count(), 2);
        assert!(events.try_iter().next().is_none(), "no complaints");

        // Someone else changes the playlist: nothing is removed, and the app gets the real list.
        there.lock().unwrap().insert(0, track(999));
        let before = there.lock().unwrap().clone();
        edit_playlist(&ctx, Cmd::RemoveFromPlaylist { list: list.clone(), index: 1, uri: shown[1].clone() }).await;
        assert_eq!(*there.lock().unwrap(), before);
        assert!(events.try_iter().any(|e| matches!(e, Event::Tracks { tracks, .. } if tracks[0].uri == track(999))));
    }

    fn host(open_spotify: fn() -> bool) -> Host { Host { name: "GAMING-DESKTOP-".into(), open_spotify, running: || true } }

    #[test]
    fn long_computer_names_are_recognized() {
        let d = |n: &str| Device { id: "x".into(), name: n.into(), kind: "Computer".into(), active: false, volume: 50 };
        let long = host(|| false);
        assert!(long.is_me(&d("Gaming-Desktop-Upstairs")) && !long.is_me(&d("Gaming-Laptop")));
        let short = Host { name: "PC".into(), ..host(|| false) };
        assert!(short.is_me(&d("pc")) && !short.is_me(&d("PC-2")));
        assert!(!Host { name: String::new(), ..host(|| false) }.is_me(&d("PC")));
    }

    /// A stand-in Spotify with players: a phone that is always there, and this computer, which shows up
    /// after `appears` looks and refuses the first `refuses` attempts to use it.
    async fn fake_players(appears: usize, refuses: usize, empty: bool) -> (String, Arc<StdMutex<(usize, usize, Option<String>, bool)>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        // looks, attempts, active player, playing
        let state = Arc::new(StdMutex::new((0, 0, Some("phone".to_string()), false)));
        let st = state.clone();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = server.accept().await {
                let mut buf = vec![0u8; 16384];
                let mut n = c.read(&mut buf).await.unwrap_or(0);
                let text = loop {
                    let t = String::from_utf8_lossy(&buf[..n]).to_string();
                    let want = t.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    if t.split_once("\r\n\r\n").is_some_and(|(_, b)| b.len() >= want) { break t; }
                    let m = c.read(&mut buf[n..]).await.unwrap_or(0);
                    if m == 0 { break t; }
                    n += m;
                };
                let line = text.lines().next().unwrap_or("").to_string();
                let player = |id: &str, kind: &str, on: bool| json!({"id": id, "name": if id == "pc" { "Gaming-Desktop-Upstairs" } else { id }, "type": kind, "is_active": on, "volume_percent": 40});
                let (code, body) = {
                    let mut s = st.lock().unwrap();
                    if line.starts_with("GET /me/player/devices") {
                        s.0 += 1;
                        let mut l = vec![player("phone", "Smartphone", s.2.as_deref() == Some("phone"))];
                        if s.0 > appears { l.push(player("pc", "Computer", s.2.as_deref() == Some("pc"))); }
                        ("200 OK", json!({ "devices": l }))
                    } else if line.starts_with("GET /me/player") {
                        let id = s.2.clone().unwrap();
                        ("200 OK", json!({"device": player(&id, "Computer", true), "is_playing": s.3, "item": null}))
                    } else {
                        s.1 += 1;
                        let start = line.contains("/play?");
                        if s.1 <= refuses { ("404 Not Found", json!({"error": {"status": 404, "message": "Device not found"}})) }
                        else {
                            s.2 = Some("pc".into());
                            // With nothing on, moving leaves it silent; only starting something helps.
                            s.3 = if start { text.contains("\"uris\"") } else { text.contains("\"play\":true") && !empty };
                            ("200 OK", json!({}))
                        }
                    }
                };
                let body = body.to_string();
                let _ = c.write_all(format!("HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        (base, state)
    }

    fn ctx_for(base: String, host: Host) -> Ctx {
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(rx);
        Ctx {
            host, device_wait: Duration::from_millis(2), base,
            http: reqwest::Client::builder().no_proxy().build().unwrap(), events: tx, wake: Arc::new(|| {}),
            session: Mutex::new(Some(Session { client_id: String::new(), refresh: String::new(), scope: String::new(), access: "t".into(), expires: Instant::now() + Duration::from_secs(3600), announced: true })),
            epoch: AtomicU64::new(0), poll_now: Notify::new(), blocks: Default::default(), told_limit: Default::default(), search_seq: Default::default(), control_seq: Default::default(), preferred: StdMutex::new(None), inside: Default::default(),
            me: Default::default(), entries: Default::default(), art_busy: Default::default(), art_slots: Semaphore::new(1),
        }
    }

    #[tokio::test]
    async fn playing_on_this_computer() {
        let song = vec!["spotify:track:1".to_string()];
        // Already listed; slow to open; flaky at first; nothing was playing.
        for (appears, refuses, empty) in [(0, 0, false), (4, 0, false), (0, 2, false), (2, 1, true)] {
            let (base, state) = fake_players(appears, refuses, empty).await;
            let c = ctx_for(base, host(|| true));
            let name = play_here(&c, &song, &|_| {}).await.unwrap_or_else(|e| panic!("{appears} {refuses} {empty}: {e}"));
            assert_eq!(name, "Gaming-Desktop-Upstairs");
            let s = state.lock().unwrap();
            assert!(s.3 && s.2.as_deref() == Some("pc"));
        }
        // Never shows up: say why, and what is listed.
        let (base, _s) = fake_players(999, 0, false).await;
        let e = play_here(&ctx_for(base.clone(), host(|| true)), &song, &|_| {}).await.unwrap_err().to_string();
        assert!(e.contains("same account") && e.contains("phone"), "{e}");
        // The player inside Afterglow comes before any app, and is used even before Spotify lists it.
        let (base2, state) = fake_players(999, 0, true).await;
        let c = ctx_for(base2, host(|| panic!("no need to open Spotify")));
        c.inside.set(Status::Ready("pc".into()));
        let name = play_here(&c, &song, &|_| {}).await;
        assert!(state.lock().unwrap().3, "{name:?}");
        let off = Host { running: || false, ..host(|| true) };
        assert!(play_here(&ctx_for(base.clone(), off), &song, &|_| {}).await.unwrap_err().to_string().contains("didn't start"));
        assert!(play_here(&ctx_for(base, host(|| false)), &song, &|_| {}).await.unwrap_err().to_string().contains("Install"));
    }

    #[test]
    fn devices_prefer_a_computer_over_a_phone() {
        let d = |id: &str, kind: &str| Device { id: id.into(), name: id.into(), kind: kind.into(), active: false, volume: 50 };
        assert_eq!(pick_device(&host(|| false), &[d("phone", "Smartphone"), d("pc", "Computer")], None).unwrap().id, "pc");
    }

    #[tokio::test]
    async fn play_opens_spotify_when_nothing_is_listening() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // No player until the third look; then play must be aimed at it.
        let seen = Arc::new(StdMutex::new(Vec::<String>::new()));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = server.accept().await {
                let mut buf = vec![0u8; 8192];
                let n = c.read(&mut buf).await.unwrap_or(0);
                let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string();
                let looks = { let mut l = log.lock().unwrap(); l.push(line.clone()); l.iter().filter(|l| l.contains("/devices")).count() };
                let (code, body) = if line.contains("/devices") {
                    let list = if looks < 3 { json!([]) } else { json!([{"id": "pc", "name": "PC", "type": "Computer", "is_active": false, "volume_percent": 50}]) };
                    ("200 OK", json!({ "devices": list }))
                } else if line.contains("device_id=pc") { ("200 OK", json!({})) }
                else { ("404 Not Found", json!({"error": {"status": 404, "message": "Player command failed: No active device found", "reason": "NO_ACTIVE_DEVICE"}})) };
                let body = body.to_string();
                let _ = c.write_all(format!("HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        let ctx = |opens: fn() -> bool| {
            let (tx, rx) = std::sync::mpsc::channel();
            (Ctx {
                host: host(opens), device_wait: Duration::from_millis(5), base: base.clone(),
                http: reqwest::Client::builder().no_proxy().build().unwrap(), events: tx, wake: Arc::new(|| {}),
                session: Mutex::new(Some(Session { client_id: String::new(), refresh: String::new(), scope: String::new(), access: "t".into(), expires: Instant::now() + Duration::from_secs(3600), announced: true })),
                epoch: AtomicU64::new(0), poll_now: Notify::new(), blocks: Default::default(), told_limit: Default::default(), search_seq: Default::default(), control_seq: Default::default(), preferred: StdMutex::new(None), inside: Default::default(),
                me: Default::default(), entries: Default::default(), art_busy: Default::default(), art_slots: Semaphore::new(1),
            }, rx)
        };
        let (missing, _rx) = ctx(|| false);
        assert!(control(&missing, &Cmd::Play).await.unwrap_err().to_string().contains("Install"));
        seen.lock().unwrap().clear();
        let (c, _rx) = ctx(|| true);
        control(&c, &Cmd::PlayContext("spotify:album:x".into())).await.unwrap();
        assert!(seen.lock().unwrap().last().unwrap().contains("device_id=pc"));
    }
}

//! Keeps the app current: looks for a newer release on GitHub, and on request downloads it,
//! checks it against the fingerprint GitHub publishes, puts it in place and starts it.
use anyhow::{Context, anyhow, bail};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/xlshot/Afterglow/releases/latest";
/// Downloads may only come from here.
const FROM: &str = "https://github.com/xlshot/Afterglow/releases/download/";
const FILE: &str = "Afterglow.exe";
const MOST: u64 = 200_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Offer { pub version: String, pub notes: String, url: String, size: u64, sha256: String }

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default] Unknown,
    Looking,
    Current,
    Offered(Offer),
    /// How much of it is here, 0 to 1.
    Getting(f32),
    /// In place and started; this copy should close.
    Done,
    Failed(String),
}

#[derive(Clone, Default)]
pub struct Updater { state: Arc<Mutex<State>> }

/// A test version (1.2.0-test1) comes before the real one (1.2.0).
fn here_number(v: &str) -> Option<([u32; 3], bool)> {
    let (n, test) = v.split_once('-').map_or((v, false), |(n, _)| (n, true));
    Some((number(n)?, !test))
}
fn number(v: &str) -> Option<[u32; 3]> {
    let mut parts = v.trim().trim_start_matches('v').split('.');
    let out = [parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next().unwrap_or("0").parse().ok()?];
    parts.next().is_none().then_some(out)
}
fn newer(there: &str, here: &str) -> bool { matches!((number(there), here_number(here)), (Some(a), Some(b)) if (a, true) > b) }

/// What a GitHub release has to offer over `here`. Nothing without a fingerprint to check it by.
fn offer(v: &Value, here: &str, from: &str) -> Option<Offer> {
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    if !newer(&version, here) || v["draft"] == true || v["prerelease"] == true { return None; }
    let file = v["assets"].as_array()?.iter().find(|a| a["name"] == FILE)?;
    let url = file["browser_download_url"].as_str().filter(|u| u.starts_with(from))?.to_string();
    let sha256 = file["digest"].as_str()?.strip_prefix("sha256:").filter(|h| h.len() == 64)?.to_lowercase();
    let size = file["size"].as_u64().filter(|s| (1..MOST).contains(s))?;
    Some(Offer { version, notes: v["body"].as_str().unwrap_or("").trim().to_string(), url, size, sha256 })
}

fn client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(format!("Afterglow/{VERSION}")).connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30)).build()?)
}

async fn look(url: &str, from: &str) -> anyhow::Result<Option<Offer>> {
    let r = client()?.get(url).header("Accept", "application/vnd.github+json").send().await?;
    // No release yet, or a private repository: nothing to offer.
    if r.status() == reqwest::StatusCode::NOT_FOUND { return Ok(None); }
    Ok(offer(&r.error_for_status()?.json().await?, VERSION, from))
}

/// Download beside `exe` and check it. Returns the new file.
async fn fetch(o: &Offer, exe: &Path, progress: impl Fn(f32)) -> anyhow::Result<PathBuf> {
    let to = exe.with_extension("new");
    let result = async {
        let mut r = client()?.get(&o.url).send().await?.error_for_status()?;
        let mut file = std::fs::File::create(&to).context("Afterglow can't write to its own folder")?;
        let (mut hash, mut got) = (Sha256::new(), 0u64);
        while let Some(part) = r.chunk().await? {
            got += part.len() as u64;
            if got > o.size { bail!("The download is bigger than it should be"); }
            hash.update(&part);
            std::io::Write::write_all(&mut file, &part)?;
            progress(got as f32 / o.size as f32);
        }
        file.sync_all()?;
        let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != o.size || found != o.sha256 { bail!("The download didn't match its fingerprint, so it wasn't used"); }
        Ok(())
    }.await;
    if let Err(e) = result { let _ = std::fs::remove_file(&to); return Err(e); }
    Ok(to)
}

/// Put `new` where `exe` is. Windows lets a running program be renamed, though not replaced.
fn swap(exe: &Path, new: &Path) -> anyhow::Result<()> {
    let old = exe.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).context("Afterglow can't change its own file here")?;
    if let Err(e) = std::fs::rename(new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(anyhow!("Couldn't put the new version in place: {e}"));
    }
    Ok(())
}

/// Clear away what the last update left behind, once the old copy has closed.
pub fn tidy() {
    let Ok(exe) = std::env::current_exe() else { return };
    let _ = std::thread::Builder::new().name("afterglow-tidy".into()).spawn(move || {
        for _ in 0..20 {
            let left: Vec<PathBuf> = ["old", "new"].iter().map(|e| exe.with_extension(e)).filter(|p| p.exists()).collect();
            if left.is_empty() { return; }
            for p in left { let _ = std::fs::remove_file(p); }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

impl Updater {
    pub fn state(&self) -> State { self.state.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    fn set(&self, s: State) { *self.state.lock().unwrap_or_else(|e| e.into_inner()) = s; }

    fn work(&self, f: impl Future<Output = ()> + Send + 'static) {
        let _ = std::thread::Builder::new().name("afterglow-update".into()).spawn(move || {
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() { rt.block_on(f); }
        });
    }

    /// Look for a newer version. Quiet about trouble unless the person `asked`.
    pub fn check(&self, asked: bool) {
        if matches!(self.state(), State::Looking | State::Getting(_) | State::Done) { return; }
        let before = self.state();
        self.set(State::Looking);
        let me = self.clone();
        self.work(async move {
            me.set(match look(LATEST, FROM).await {
                Ok(Some(o)) => State::Offered(o),
                Ok(None) => State::Current,
                Err(e) => {
                    log::info!("update check: {e}");
                    if asked { State::Failed("Couldn't reach GitHub to look for updates".into()) } else { before }
                }
            });
        });
    }

    /// Get the offered version, put it in place and start it.
    pub fn install(&self) {
        let State::Offered(o) = self.state() else { return };
        self.set(State::Getting(0.0));
        let me = self.clone();
        self.work(async move {
            let run = async {
                let exe = std::env::current_exe()?;
                let new = fetch(&o, &exe, |k| me.set(State::Getting(k))).await?;
                swap(&exe, &new)?;
                std::process::Command::new(&exe).spawn().context("The new version is in place. Close Afterglow and open it again.")?;
                anyhow::Ok(())
            };
            me.set(match run.await { Ok(()) => State::Done, Err(e) => State::Failed(e.to_string()) });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("1.10.0", "1.9.3") && newer("v2.0", "1.9.9") && newer("1.0.1", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0") && !newer("0.9", "1.0.0") && !newer("banana", "1.0.0") && !newer("1.2.3.4", "1.0.0"));
        assert!(newer("1.1.0", "1.1.0-test1") && newer("1.1.1", "1.1.0-test1") && !newer("1.0.9", "1.1.0-test1") && !newer("1.2.0-test1", "1.0.0"));
        assert!(here_number(VERSION).is_some());
    }

    fn release(tag: &str, url: &str, digest: &str, size: usize) -> Value {
        json!({ "tag_name": tag, "draft": false, "prerelease": false, "body": "- Better\n",
            "assets": [{ "name": "Afterglow-Setup.exe" }, { "name": FILE, "browser_download_url": url, "digest": digest, "size": size }] })
    }

    #[test]
    fn only_trustworthy_offers_count() {
        let (ok, hash) = (format!("{FROM}v9.0.0/{FILE}"), format!("sha256:{}", "a".repeat(64)));
        let o = offer(&release("v9.0.0", &ok, &hash, 10), "1.0.0", FROM).unwrap();
        assert_eq!((o.version.as_str(), o.notes.as_str()), ("9.0.0", "- Better"));
        assert!(offer(&release("v1.0.0", &ok, &hash, 10), "1.0.0", FROM).is_none());
        assert!(offer(&release("v9.0.0", "https://evil.example/Afterglow.exe", &hash, 10), "1.0.0", FROM).is_none());
        assert!(offer(&release("v9.0.0", &ok, "", 10), "1.0.0", FROM).is_none());
        assert!(offer(&release("v9.0.0", &ok, &hash, 0), "1.0.0", FROM).is_none());
    }

    /// A stand-in for GitHub with one release holding `body`, described as `digest`.
    fn github(body: Vec<u8>, digest: String) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", l.local_addr().unwrap());
        let b = base.clone();
        std::thread::spawn(move || for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            let api = String::from_utf8_lossy(&buf[..n]).starts_with("GET /latest");
            let out = if api { release("v99.0.0", &format!("{b}{FILE}"), &digest, body.len()).to_string().into_bytes() } else { body.clone() };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len()).as_bytes());
            let _ = s.write_all(&out);
        });
        base
    }

    #[test]
    fn a_good_update_goes_in_and_a_tampered_one_does_not() {
        unsafe { std::env::set_var("NO_PROXY", "127.0.0.1") };
        let dir = std::env::temp_dir().join(format!("afterglow-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(FILE);
        std::fs::write(&exe, b"old version").unwrap();
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let hash = |b: &[u8]| format!("sha256:{}", Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>());
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let bad = github(body.clone(), hash(b"something else"));
            let o = look(&format!("{bad}latest"), &bad).await.unwrap().unwrap();
            assert!(fetch(&o, &exe, |_| {}).await.unwrap_err().to_string().contains("fingerprint"));
            assert_eq!(std::fs::read(&exe).unwrap(), b"old version");
            assert!(!exe.with_extension("new").exists());

            let good = github(body.clone(), hash(&body));
            let o = look(&format!("{good}latest"), &good).await.unwrap().unwrap();
            let seen = Mutex::new(0.0f32);
            let new = fetch(&o, &exe, |k| *seen.lock().unwrap() = k).await.unwrap();
            assert_eq!(*seen.lock().unwrap(), 1.0);
            swap(&exe, &new).unwrap();
            assert_eq!(std::fs::read(&exe).unwrap(), body);
            assert_eq!(std::fs::read(exe.with_extension("old")).unwrap(), b"old version");
        });
        for f in [exe.clone(), exe.with_extension("old")] { let _ = std::fs::remove_file(f); }
        let _ = std::fs::remove_dir(&dir);
    }
}

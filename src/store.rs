//! Everything Afterglow remembers locally: history, blocks, bookmarks, trims, ratings, preferences.
use crate::model::Track;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// One finished listen. `at` is when it ended (unix seconds), `ms` how long was heard.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Play {
    pub at: i64, pub id: String, pub name: String, pub artist: String, pub ms: u32,
    // Older entries have none of these.
    pub artist_id: String, pub album: String, pub album_id: String, pub art: Option<String>, pub length: u32, pub uri: String,
}
impl Play {
    pub fn new(t: &Track, at: i64, ms: u32) -> Self {
        Play {
            at, id: t.id.clone(), name: t.name.clone(), artist: t.artists.first().cloned().unwrap_or_default(), ms,
            artist_id: t.artist_ids.first().cloned().unwrap_or_default(), album: t.album.clone(), album_id: t.album_id.clone(),
            art: t.art_url.clone(), length: t.duration_ms, uri: t.uri.clone(),
        }
    }
    /// The song again, for showing and playing.
    pub fn track(&self) -> Track {
        Track {
            id: self.id.clone(), name: self.name.clone(), artists: vec![self.artist.clone()],
            uri: if self.uri.is_empty() { format!("spotify:track:{}", self.id) } else { self.uri.clone() },
            artist_ids: if self.artist_id.is_empty() { vec![] } else { vec![self.artist_id.clone()] },
            album: self.album.clone(), album_id: self.album_id.clone(), art_url: self.art.clone(),
            duration_ms: if self.length > 0 { self.length } else { self.ms }, explicit: false,
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq, Debug)]
pub enum Shuffle { #[default] Smart, Pure, Fresh }
impl Shuffle {
    pub fn label(self) -> &'static str {
        match self { Shuffle::Smart => "Spaced artists", Shuffle::Pure => "True random", Shuffle::Fresh => "Unheard first" }
    }
    pub fn next(self) -> Self {
        match self { Shuffle::Smart => Shuffle::Pure, Shuffle::Pure => Shuffle::Fresh, Shuffle::Fresh => Shuffle::Smart }
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Store {
    pub client_id: String,
    pub history: Vec<Play>,
    pub blocked_tracks: BTreeMap<String, String>,
    pub blocked_artists: BTreeSet<String>,
    pub bookmarks: BTreeMap<String, Vec<u32>>,
    /// track id -> (skip first ms, skip last ms)
    pub trims: BTreeMap<String, (u32, u32)>,
    pub ratings: BTreeMap<String, u8>,
    pub lyric_offsets: BTreeMap<String, i32>,
    pub visual: usize,
    pub shuffle: Shuffle,
    pub capture: bool,
    /// Visuals hear everything the computer plays, not just Spotify.
    pub hear_all: bool,
    /// Keep going with liked songs when the queue runs out.
    #[serde(default = "yes")]
    pub autoplay: bool,
    /// Home's right-hand cards are slid out of view; `side_hidden` is from when they moved together.
    pub side_hidden: bool,
    pub lyrics_hidden: bool,
    pub next_hidden: bool,
    /// Width of the left sidebar; 0 until it has been changed.
    pub sidebar: f32,
    /// The player lies flat instead of leaning back.
    pub flat_deck: bool,
    /// A new song drops its record in; the big screen adds a needle.
    #[serde(default = "yes")]
    pub record_drop: bool,
    /// Minutes left alone before the big screen comes up by itself; 0 is never.
    pub big_after: u32,
    /// Play with Spotify's web player inside this app, without the Spotify app.
    #[serde(default = "yes")]
    pub inside: bool,
    /// The browser has been opened once to allow that.
    pub asked_inside: bool,
    /// Where the volume was last time, in percent; 0 for never set.
    pub loudness: u8,
    /// Look for new versions now and then.
    #[serde(default = "yes")]
    pub updates: bool,
    #[serde(skip)]
    path: Option<PathBuf>,
    #[serde(skip)]
    pub dirty: bool,
}

fn yes() -> bool { true }

impl Store {
    pub fn load() -> Self {
        let path = dirs::config_dir().map(|d| d.join("afterglow").join("store.json"));
        let mut s: Store = match path.as_ref().and_then(|p| std::fs::read(p).ok()) {
            Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                // Keep an unreadable file instead of overwriting it with defaults.
                if let Some(p) = &path { let _ = std::fs::rename(p, p.with_extension("json.bad")); }
                Store { capture: true, autoplay: true, record_drop: true, inside: true, updates: true, ..Default::default() }
            }),
            None => Store { capture: true, autoplay: true, record_drop: true, inside: true, updates: true, ..Default::default() },
        };
        if std::mem::take(&mut s.side_hidden) { (s.lyrics_hidden, s.next_hidden) = (true, true); }
        s.path = path;
        s
    }
    pub fn save(&mut self) {
        let Some(p) = &self.path else { return };
        if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
        if let Ok(j) = serde_json::to_vec(self) {
            let tmp = p.with_extension("tmp");
            if std::fs::write(&tmp, j).is_ok() && std::fs::rename(&tmp, p).is_ok() { self.dirty = false; }
        }
    }
    pub fn record(&mut self, t: &Track, ms: u32) {
        self.history.push(Play::new(t, chrono::Utc::now().timestamp(), ms));
        if self.history.len() > 20_000 { self.history.drain(..1000); }
        self.dirty = true;
    }
    pub fn is_blocked(&self, t: &Track) -> bool {
        self.blocked_tracks.contains_key(&t.id) || t.artists.iter().any(|a| self.blocked_artists.contains(a))
    }

    /// Reorder `tracks` (blocked ones removed) according to the chosen shuffle mode.
    pub fn shuffle_tracks(&self, tracks: &[Track]) -> Vec<Track> {
        use rand::seq::SliceRandom;
        let mut rng = rand::rng();
        let mut v: Vec<Track> = tracks.iter().filter(|t| !self.is_blocked(t)).cloned().collect();
        v.shuffle(&mut rng);
        match self.shuffle {
            Shuffle::Pure => v,
            Shuffle::Fresh => {
                let mut last = std::collections::HashMap::new();
                for p in &self.history { last.insert(p.id.as_str(), p.at); }
                v.sort_by_key(|t| last.get(t.id.as_str()).copied().unwrap_or(0));
                v
            }
            Shuffle::Smart => spread_artists(v),
        }
    }
}

/// Spread each artist's songs evenly across the list so they don't clump.
pub fn spread_artists(v: Vec<Track>) -> Vec<Track> {
    use rand::Rng;
    let mut rng = rand::rng();
    let mut by: BTreeMap<String, Vec<Track>> = BTreeMap::new();
    for t in v { by.entry(t.artists.first().cloned().unwrap_or_default()).or_default().push(t); }
    let mut keyed: Vec<(f32, Track)> = Vec::new();
    for (_, list) in by {
        let n = list.len() as f32;
        let off: f32 = rng.random_range(0.0..1.0);
        for (i, t) in list.into_iter().enumerate() {
            keyed.push(((i as f32 + off + rng.random_range(-0.15..0.15)) / n, t));
        }
    }
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    keyed.into_iter().map(|k| k.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(i: usize, a: &str) -> Track { Track { id: i.to_string(), artists: vec![a.into()], ..Default::default() } }
    #[test]
    fn shuffle_keeps_every_unblocked_track_and_spreads() {
        let mut v: Vec<Track> = (0..10).map(|i| t(i, "a")).collect();
        v.extend((10..20).map(|i| t(i, "b")));
        v.push(t(20, "blocked"));
        let mut s = Store::default();
        s.blocked_artists.insert("blocked".into());
        for mode in [Shuffle::Smart, Shuffle::Pure, Shuffle::Fresh] {
            s.shuffle = mode;
            let out = s.shuffle_tracks(&v);
            let mut ids: Vec<usize> = out.iter().map(|t| t.id.parse().unwrap()).collect();
            ids.sort();
            assert_eq!(ids, (0..20).collect::<Vec<_>>());
        }
        s.shuffle = Shuffle::Smart;
        for _ in 0..50 {
            let out = s.shuffle_tracks(&v);
            let longest = out.chunk_by(|a, b| a.artists == b.artists).map(|c| c.len()).max().unwrap();
            assert!(longest <= 4, "clumped: {longest}");
        }
    }
}

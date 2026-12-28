//! Shared types. This file is the contract between the UI, the Spotify layer (api.rs) and audio (audio.rs).
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub artists: Vec<String>,
    pub artist_ids: Vec<String>,
    pub album: String,
    pub album_id: String,
    pub duration_ms: u32,
    pub art_url: Option<String>,
    #[serde(default)]
    pub explicit: bool,
}
impl Track {
    pub fn artist_line(&self) -> String { self.artists.join(", ") }
}

/// A browsable collection: playlist, album or artist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind { Playlist, Album, Artist, Liked, Top, Recent }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Collection {
    pub kind: Kind,
    pub id: String,
    pub uri: String,
    pub name: String,
    pub subtitle: String,
    pub art_url: Option<String>,
    #[serde(default)]
    pub access: Access,
}

/// What you may change about a playlist.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Access { #[default] View, /** add, remove and move songs */ Songs, /** also rename: it's yours */ Full }

/// Everything an artist's page shows.
#[derive(Clone, Debug)]
pub struct Artist {
    /// The artist, with their largest picture.
    pub col: Collection,
    /// Songs Spotify's search puts first for this artist.
    pub songs: Vec<Track>,
    /// Newest first. `subtitle` is the year and song count.
    pub albums: Vec<Collection>,
    pub singles: Vec<Collection>,
    pub compilations: Vec<Collection>,
    /// Other people's records they are on. `subtitle` names whose.
    pub appears_on: Vec<Collection>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device { pub id: String, pub name: String, pub kind: String, pub active: bool, pub volume: u8 }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat { #[default] Off, Context, Track }

#[derive(Clone, Debug, Default)]
pub struct Playback {
    pub track: Option<Track>,
    pub playing: bool,
    pub progress_ms: u32,
    pub volume: u8,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub device: Option<Device>,
    /// The playlist or album being played from, if Spotify knows it as one.
    pub context: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Lyrics {
    /// (start time ms, text). If `synced` is false all times are 0.
    pub lines: Vec<(u32, String)>,
    pub synced: bool,
}

/// UI -> Spotify worker.
#[derive(Clone, Debug)]
pub enum Cmd {
    /// Start the browser PKCE login with the user's own developer-app client id.
    Login { client_id: String },
    Logout,
    Play, Pause, Next, Prev,
    Seek(u32),
    Volume(u8),
    Shuffle(bool),
    Repeat(Repeat),
    /// Play these track URIs, starting at index `start` (on `active` device, or the preferred one).
    PlayUris { uris: Vec<String>, start: usize },
    /// Play a playlist/album/artist context URI.
    /// Turn playing without the Spotify app on or off. `ask` may open the browser for permission.
    Inside { on: bool, volume: u8, ask: bool },
    PlayContext(String),
    /// Go to a song of a playlist or album and carry on from there.
    PlayIn { context: String, uri: String },
    Queue(String),
    LoadQueue,
    LoadDevices,
    /// Move playback to a device; `play` starts it there even if it was paused.
    Transfer { id: String, play: bool },
    /// Get music playing on this computer, opening Spotify if need be -> Event::Here.
    /// `fallback` is what to play if nothing was on.
    PlayHere { fallback: Vec<String> },
    /// Load the library: playlists, saved albums, top artists -> Event::Library
    LoadLibrary,
    /// Load tracks of a collection -> Event::Tracks
    LoadTracks(Collection),
    Search(String),
    SetLiked { uri: String, liked: bool },
    CheckLiked(String),
    AddToPlaylist { playlist_id: String, uri: String },
    /// Make a private playlist with this name, then reload the library.
    CreatePlaylist(String),
    RenamePlaylist { id: String, name: String },
    /// Take out the song shown at `index` of the playlist.
    RemoveFromPlaylist { list: Collection, index: usize, uri: String },
    /// Move the song shown at `from` so that it ends up at `to`.
    MoveInPlaylist { list: Collection, from: usize, to: usize, uri: String },
    /// Put a song in so that it is shown at `to`.
    InsertInPlaylist { list: Collection, to: usize, uri: String },
    /// Everything for an artist's page -> Event::Artist
    LoadArtist(Collection),
    /// Synced lyrics from lrclib.net -> Event::Lyrics
    LoadLyrics(Track),
    /// Download artwork -> Event::Art
    LoadArt(String),
}

/// Spotify worker -> UI.
#[derive(Clone, Debug)]
pub enum Event {
    LoggedIn { user: String },
    LoggedOut,
    Playback(Playback),
    Library(Vec<Collection>),
    Tracks { collection: Collection, tracks: Vec<Track> },
    SearchResults { query: String, tracks: Vec<Track>, collections: Vec<Collection> },
    /// `None` if it couldn't be loaded.
    Artist { id: String, artist: Option<Box<Artist>> },
    Queue(Vec<Track>),
    /// How getting sound on this computer is going, and whether that is the final word.
    Here { message: String, done: bool },
    Devices(Vec<Device>),
    Liked { uri: String, liked: bool },
    Lyrics { track_id: String, lyrics: Option<Lyrics> },
    /// Decoded, downscaled (<= 512px) RGBA artwork.
    Art { url: String, width: usize, height: usize, rgba: Vec<u8> },
    Toast(String),
}

# Afterglow

A Spotify player that doesn't look like Spotify. Written in Rust (egui + OpenGL shaders).

## Install it
Run `Afterglow-Setup.exe`. It installs for you alone, needs no administrator rights, and adds Start menu and desktop icons.
The other `.exe` on the page is only there for the built-in updater. It opens in **demo mode** with made-up songs and a quiet synth
loop, so you can try everything before signing in.

Windows may show "Windows protected your PC", because the app isn't signed yet: choose **More info**, then **Run anyway**.

## Updates
Afterglow looks for new versions on its own. When there is one, a download button appears at the top: click it, then
**Update and restart**. Every download is checked against the fingerprint GitHub publishes before it is used.
You can turn this off, or check yourself, under the round account button.

To release a new version: raise `version` in `Cargo.toml`, describe it in `CHANGELOG.md` and push to `main`.
GitHub builds it, tests it and publishes it, and everyone's app offers it within a few hours.

## Connect your Spotify (Premium required)
1. Go to https://developer.spotify.com/dashboard and choose **Create app**.
2. Add the redirect URI `http://127.0.0.1:8898/callback`, tick **Web API**, save.
3. In Afterglow click **Connect Spotify**, paste the Client ID, and sign in.
4. Music plays inside Afterglow, through Spotify's own web player, so the Spotify app doesn't have to be open. To use the app instead, untick **Play without the Spotify app** under *Speakers and devices*.
   The player shows where the music is playing; click that line to pick another device or **Play on this computer**.

The visuals listen to Spotify's sound only (Windows 10 version 2004 or newer). To have them hear everything, or nothing,
open the devices panel and look under **Visuals listen to**.

## What's inside
- Point at any song for a + that adds it to the queue, or right-click it for more, on the back of a case too.
- Clicking a cover beside the front one skips to it; a right-click only brings it forward.
- Playing a playlist, or any song in it, loads that playlist into the jukebox.
- **Home** is the jukebox: flip through the covers (drag, scroll or ← →). Click the front one to turn its
  case around, and pick any track on the back. Turn shuffle on for a tilted wall of cards.
  The background and the player take their colors from the album in front.
- Over the covers: All, Most played, Not heard lately, Only this artist, and Clean choose what stands in the jukebox
- The shuffle wall stays up while shuffle is on, and a new one is dealt when every album on it has played.
  Click the playing album to open it on its own
- **Record drop** (optional): when the song changes, the next record drops in. On the big screen a needle lands on it.
  Turn it off under the round account button, Extras
- **Big screen** (G, or the TV button): cover, lyrics and light, full screen. Move the mouse for controls, Esc to leave.
  Under Extras it can come up by itself after a while; it only does so while Afterglow is the window in use
- **The tilted player** sits between the side cards on Home and along the bottom elsewhere: one play/pause key, seek, volume, waveform choice
  (Flow, Pulse, React), queue, devices, loops and bookmarks for this song, sleep timer, and a … menu for playlists, bookmarks and loops
- Drag the sidebar's edge to resize it, and everything in it grows as it widens (all the way in, or a double-click, leaves only icons).
  **T**, or the button on the player, switches everything between tilted and flat: player, covers, shuffle wall and side panels
- Lyrics (synced, click a line to jump, open them out with the arrows; slide them away with their tab), and Next Up with autoplay and a tab of its own (Q; H hides or shows both),
  which adds one of your liked songs when the queue runs out
- Search and Your Library, with sorting, filtering and CSV export inside any playlist
- Playlists you own can be renamed (pencil), reordered (drag the dots) and trimmed (✕, with Undo)
- Artist pages: songs, your favorites, albums, singles, compilations and appearances
- History: time listened, top songs and artists, when you listen, and a log of what you played.
  It counts what plays while Afterglow is open
- Ctrl+K search and commands, queue, device switching, mini player, save-a-picture
- 3 shuffle styles, never-play list, bookmarks, A-B loop, 
  sleep timer with fade

## Limits set by Spotify
Spotify counts requests per developer account, for everyone who uses its Client ID together. If you run into its limits, let each
person make their own Client ID.

New developer apps (since Feb 2026) get no recommendations, audio analysis or artist top tracks,
only show the songs of playlists you own or collaborate on, and allow at most 5 users.

## Build from source
`cargo run --release` (on Linux, install `libasound2-dev` first).

Your settings, history and sign-in are stored in `%APPDATA%\afterglow`. The sign-in is encrypted by Windows.
Set the environment variable `AFTERGLOW_DATA` to an empty folder to try demo mode or a clean start without touching them.
Fonts: Plus Jakarta Sans (OFL) and Phosphor icons (MIT), licences in `assets/`.

//! A made-up library so the whole app can be explored before connecting Spotify.
use crate::model::*;

const ALBUMS: [(&str, &str, [&str; 4]); 8] = [
    ("Neon Tide", "Violet Harbor", ["Undertow Lights", "Salt & Static", "Midnight Marina", "Glasswater"]),
    ("Paper Planets", "Juniper Kade", ["Orbit Me", "Cardboard Moon", "Slow Gravity", "Comet Tail"]),
    ("Afterhours Atlas", "The Low Meridian", ["Last Train North", "Sodium Glow", "Empty Arcade", "4AM Diner"]),
    ("Big Sky Frequencies", "Ember Range", ["Flathead", "Chinook Wind", "Copper Hill", "Gallatin"]),
    ("Chrome Bloom", "SYNTHIA", ["Petal Voltage", "Mirrorball Heart", "Liquid Metal", "Bloom Again"]),
    ("Soft Machines", "Oslo Parade", ["Dial Tone Lullaby", "Warm Circuit", "Analog Rain", "Servo"]),
    ("Redshift", "Kilo Vance", ["Doppler", "Event Horizon", "Faster Than Home", "Red Giant"]),
    ("Sunday Static", "Marlow June", ["Porch Radio", "Honey Haze", "Window Seat", "Long Way Down"]),
];

pub fn art_url(i: usize) -> String { format!("demo:{i}") }

pub fn tracks() -> Vec<Track> {
    let mut v = Vec::new();
    for (a, (album, artist, names)) in ALBUMS.iter().enumerate() {
        for (n, name) in names.iter().enumerate() {
            v.push(Track {
                id: format!("demo-{a}-{n}"), uri: format!("demo:track:{a}:{n}"), name: (*name).into(),
                artists: vec![(*artist).into()], artist_ids: vec![format!("artist-{a}")],
                album: (*album).into(), album_id: format!("album-{a}"),
                duration_ms: 150_000 + ((a * 37 + n * 53) % 97) as u32 * 1000, art_url: Some(art_url(a)), explicit: false,
            });
        }
    }
    v
}

pub fn library() -> Vec<Collection> {
    let c = |kind, id: String, name: &str, sub: &str, art: usize| Collection {
        kind, uri: format!("demo:{id}"), id, name: name.into(), subtitle: sub.into(), art_url: Some(art_url(art)),
        access: if kind == Kind::Playlist { Access::Full } else { Access::View },
    };
    let mut v = vec![
        c(Kind::Liked, "liked".into(), "Liked Songs", "Everything you love", 4),
        c(Kind::Top, "top".into(), "On Repeat", "Your top tracks", 6),
        c(Kind::Recent, "recent".into(), "Recently Played", "Jump back in", 2),
    ];
    for (i, n) in ["Night Drive", "Deep Focus", "Gym Voltage", "Sunday Slow", "Road to Whitefish", "Friday Energy"].iter().enumerate() {
        v.push(c(Kind::Playlist, format!("mix-{i}"), n, "Demo playlist", (i + 1) % 8));
    }
    for (i, (album, artist, _)) in ALBUMS.iter().enumerate() {
        v.push(c(Kind::Album, format!("album-{i}"), album, artist, i));
        v.push(c(Kind::Artist, format!("artist-{i}"), artist, "Artist", i));
    }
    v
}

pub fn collection_tracks(c: &Collection) -> Vec<Track> {
    let all = tracks();
    match c.kind {
        Kind::Album => all.into_iter().filter(|t| t.album_id == c.id).collect(),
        Kind::Artist => all.into_iter().filter(|t| t.artist_ids.contains(&c.id)).collect(),
        // Mix the albums so neighbouring demo records look different.
        Kind::Liked => (0..all.len()).map(|i| all[(i * 5) % all.len()].clone()).collect(),
        _ => {
            let k = c.id.bytes().map(|b| b as usize).sum::<usize>();
            (0..14).map(|i| all[(k + i * 7) % all.len()].clone()).collect()
        }
    }
}

pub fn artist(col: &Collection) -> Artist {
    let lib = library();
    let songs = tracks().into_iter().filter(|t| t.artist_ids.contains(&col.id)).collect();
    let album = |c: &Collection, sub: &str| Collection { subtitle: sub.into(), ..c.clone() };
    let of = |mine: bool| lib.iter().filter(move |c| c.kind == Kind::Album && (c.subtitle == col.name) == mine);
    Artist {
        col: col.clone(), songs, compilations: vec![],
        albums: of(true).map(|c| album(c, "2026 • 4 songs")).collect(),
        singles: of(true).map(|c| Collection { name: format!("{} (Remixes)", c.name), ..album(c, "2025 • 4 songs") }).collect(),
        appears_on: of(false).take(3).cloned().collect(),
    }
}

/// Made-up listening over the past four months, so the history page has something to show.
pub fn history() -> Vec<crate::store::Play> {
    let (all, now) = (tracks(), chrono::Utc::now().timestamp());
    let mut out = Vec::new();
    let mut seed = 9u32;
    let mut rnd = |n: u32| { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; seed % n };
    for day in (0..120i64).rev() {
        if day > 6 && rnd(6) == 0 { continue; }
        let mut at = now - day * 86_400 - [0, 10_800, 43_200, 54_000][rnd(4) as usize] - rnd(3600) as i64;
        for _ in 0..3 + rnd(11) {
            // Low numbers come up more often, so there are clear favorites.
            let t = &all[(rnd(all.len() as u32).min(rnd(all.len() as u32)) as usize * 7) % all.len()];
            at -= t.duration_ms as i64 / 1000 + rnd(200) as i64;
            out.push(crate::store::Play::new(t, at, t.duration_ms));
        }
    }
    out.sort_by_key(|p| p.at);
    out
}

pub fn lyrics() -> Lyrics {
    let text = [
        "City lights are breathing slow", "I keep the windows down", "Static on the radio",
        "Singing us around the town", "", "Hold the night a little longer", "Let the colors run",
        "Every heartbeat getting stronger", "Chasing down the sun", "", "We were made of afterglow",
        "Burning soft and blue", "Anywhere the river goes", "I will follow through", "",
        "Hold the night a little longer", "Let the colors run", "Every heartbeat getting stronger",
        "Chasing down the sun",
    ];
    Lyrics { synced: true, lines: text.iter().enumerate().map(|(i, t)| (4000 + i as u32 * 4200, t.to_string())).collect() }
}

/// Procedural cover art, 384x384 RGBA.
pub fn cover(i: usize) -> Vec<u8> {
    const S: usize = 384;
    let hues = [0.55, 0.78, 0.08, 0.42, 0.90, 0.64, 0.99, 0.13];
    let h = hues[i % 8];
    let col = |h: f32, s: f32, v: f32| -> [f32; 3] {
        let c = eframe::egui::Color32::from(eframe::egui::ecolor::Hsva::new(h.rem_euclid(1.0), s, v, 1.0));
        [c.r() as f32, c.g() as f32, c.b() as f32]
    };
    let (a, b, c) = (col(h, 0.85, 0.95), col(h + 0.17, 0.8, 0.55), col(h - 0.12, 0.7, 1.0));
    let dark = col(h + 0.1, 0.8, 0.12);
    let mut out = vec![255u8; S * S * 4];
    for y in 0..S {
        for x in 0..S {
            let (u, v) = (x as f32 / S as f32 - 0.5, y as f32 / S as f32 - 0.5);
            let r = (u * u + v * v).sqrt();
            let lerp = |p: [f32; 3], q: [f32; 3], t: f32| std::array::from_fn::<f32, 3, _>(|k| p[k] + (q[k] - p[k]) * t.clamp(0.0, 1.0));
            let mut px = lerp(dark, b, v + 0.5);
            match i % 4 {
                0 => { // sun over stripes
                    let d = (u * u + (v + 0.05) * (v + 0.05)).sqrt();
                    if d < 0.3 && !(v > 0.0 && ((v * 34.0) as i32) % 2 == 0) { px = lerp(c, a, v * 2.5 + 0.5); }
                }
                1 => { // concentric orbits
                    let w = ((r * 22.0 - (v.atan2(u) * 2.0).sin()).sin() * 0.5 + 0.5).powi(3);
                    px = lerp(px, a, w);
                    if r < 0.12 { px = c; }
                }
                2 => { // waves
                    for k in 0..5 {
                        let base = -0.2 + k as f32 * 0.14 + (u * (7.0 + k as f32) + k as f32 * 1.7).sin() * 0.06;
                        if v > base { px = lerp(a, dark, k as f32 / 4.5); }
                    }
                    if ((u - 0.18).powi(2) + (v + 0.3).powi(2)).sqrt() < 0.09 { px = c; }
                }
                _ => { // glass blobs
                    for (bx, by, br, bc) in [(-0.15, -0.1, 0.28, a), (0.18, 0.12, 0.25, c), (-0.05, 0.25, 0.16, b)] {
                        let d = ((u - bx) * (u - bx) + (v - by) * (v - by)).sqrt();
                        px = lerp(px, bc, (br - d) * 14.0);
                    }
                }
            }
            let grain = (((x * 7919 + y * 104_729) % 97) as f32 / 97.0 - 0.5) * 12.0;
            let o = (y * S + x) * 4;
            for k in 0..3 { out[o + k] = (px[k] + grain).clamp(0.0, 255.0) as u8; }
        }
    }
    out
}

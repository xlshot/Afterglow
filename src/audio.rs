//! Audio: analysis for visuals, optional built-in Spotify Connect engine (librespot) with DSP, capture, demo synth.
//!
//! Threads: one analyser (~60 Hz), one per cpal stream (streams are not `Send`), one synth for demo
//! mode, one for the engine. Everything that makes sound writes into a shared `Tap`, which the
//! analyser reads.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rustfft::{Fft, FftPlanner, num_complex::Complex};

pub const BANDS: usize = 64;
pub const WAVE: usize = 256;
const FFT: usize = 2048;
const SR: f32 = 44_100.0;
pub const DEVICE_NAME: &str = "Afterglow";

#[derive(Clone)]
pub struct Analysis {
    pub spectrum: [f32; BANDS], // 0..1, log-spaced, smoothed
    pub wave: [f32; WAVE],      // -1..1
    pub bass: f32, pub mid: f32, pub treble: f32, // 0..1
    pub beat: f32,              // 1 on onset, decays toward 0
    pub live: bool,             // real audio is arriving
}
impl Default for Analysis {
    fn default() -> Self { Self { spectrum: [0.0; BANDS], wave: [0.0; WAVE], bass: 0.0, mid: 0.0, treble: 0.0, beat: 0.0, live: false } }
}

/// Effects applied by the built-in engine only.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
pub struct Fx {
    pub eq_db: [f32; 10], // 31,62,125,250,500,1k,2k,4k,8k,16k Hz, -12..12
    pub speed: f32,       // 0.5..1.5 (resampling: pitch follows; "slowed"/"nightcore")
    pub reverb: f32,      // 0..1 wet
    pub width: f32,       // stereo width 0..2, 1 = unchanged
}
impl Default for Fx { fn default() -> Self { Self { eq_db: [0.0; 10], speed: 1.0, reverb: 0.0, width: 1.0 } } }

#[derive(Clone, Debug, PartialEq)]
pub enum EngineStatus { Off, SigningIn, Ready { device_name: String }, Failed(String) }

/// Lock that survives a panicked holder.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

// ---------------------------------------------------------------------------------------- tap

/// Which producer owns the analyser. Higher wins while it is actively pushing.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
enum Source { Capture, Demo, Engine }

struct TapInner { buf: VecDeque<f32>, rate: f32, owner: Source, last: Option<Instant> }
struct Tap(Mutex<TapInner>);

impl Tap {
    fn new() -> Arc<Self> {
        Arc::new(Tap(Mutex::new(TapInner { buf: VecDeque::with_capacity(FFT * 2), rate: SR, owner: Source::Capture, last: None })))
    }
    /// `mono` is a stream of mono samples at `rate`. Never blocks (safe in audio callbacks).
    fn push(&self, src: Source, rate: f32, mono: impl Iterator<Item = f32>) {
        let Ok(mut t) = self.0.try_lock() else { return };
        let stale = t.last.is_none_or(|l| l.elapsed() > Duration::from_millis(250));
        if src < t.owner && !stale { return; }
        if src != t.owner || stale || rate != t.rate { t.buf.clear(); }
        t.owner = src;
        t.rate = rate;
        t.last = Some(Instant::now());
        for s in mono {
            if t.buf.len() >= FFT { t.buf.pop_front(); }
            t.buf.push_back(if s.is_finite() { s } else { 0.0 });
        }
    }
}

// ----------------------------------------------------------------------------------- analyser

struct Analyzer {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buf: Vec<Complex<f32>>,
    mags: Vec<f32>,
    peak_db: f32,
    wave_peak: f32,
    bass_hist: VecDeque<f32>,
    last_bass: f32,
    since_beat: f32,
    quiet: f32,
    out: Analysis,
}

/// Band edges in Hz: log-spaced 30 Hz .. 16 kHz.
fn band_edge(i: usize) -> f32 { 30.0 * (16_000.0f32 / 30.0).powf(i as f32 / BANDS as f32) }

impl Analyzer {
    fn new() -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(FFT),
            window: (0..FFT).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT as f32).cos()).collect(),
            buf: vec![Complex::default(); FFT],
            mags: vec![0.0; FFT / 2],
            peak_db: -20.0,
            wave_peak: 0.2,
            bass_hist: VecDeque::new(),
            last_bass: 0.0,
            since_beat: 1.0,
            quiet: 1.0,
            out: Analysis::default(),
        }
    }

    /// One frame of `dt` seconds. `samples` is None when no producer is active.
    fn step(&mut self, samples: Option<&[f32]>, rate: f32, dt: f32) -> &Analysis {
        let loud = samples.is_some_and(|s| s.iter().any(|v| v.abs() > 3e-4));
        self.quiet = if loud { 0.0 } else { self.quiet + dt };
        self.since_beat += dt;
        // Per-frame smoothing factors, independent of frame rate.
        let k = |tau: f32| 1.0 - (-dt / tau).exp();
        let (attack, release) = (k(0.018), k(0.14));
        self.out.beat *= (-dt / 0.14).exp();

        let samples = match samples {
            Some(s) if loud || self.quiet < 0.4 => s,
            _ => {
                self.out.live = false;
                for v in self.out.spectrum.iter_mut() { *v -= *v * release; if *v < 1e-3 { *v = 0.0; } }
                for v in self.out.wave.iter_mut() { *v *= 1.0 - release; if v.abs() < 1e-3 { *v = 0.0; } }
                for v in [&mut self.out.bass, &mut self.out.mid, &mut self.out.treble] { *v -= *v * release; if *v < 1e-3 { *v = 0.0; } }
                if self.out.beat < 1e-3 { self.out.beat = 0.0; }
                return &self.out;
            }
        };
        self.out.live = true;

        // Newest FFT samples, zero-padded at the front.
        let n = samples.len().min(FFT);
        let pad = FFT - n;
        for i in 0..FFT {
            let s = if i < pad { 0.0 } else { samples[samples.len() - n + i - pad] };
            self.buf[i] = Complex::new(s * self.window[i], 0.0);
        }
        self.fft.process(&mut self.buf);
        // Scaled so a full-scale sine peaks near 1.0.
        for (m, c) in self.mags.iter_mut().zip(&self.buf) { *m = c.norm() * 4.0 / FFT as f32; }

        let hz_per_bin = rate / FFT as f32;
        let mut db = [-120.0f32; BANDS];
        for (b, d) in db.iter_mut().enumerate() {
            let (lo, hi) = (band_edge(b), band_edge(b + 1));
            let (a, z) = ((lo / hz_per_bin).ceil() as usize, (hi / hz_per_bin).floor() as usize);
            let mag = if a <= z && z < FFT / 2 {
                self.mags[a..=z].iter().copied().fold(0.0, f32::max)
            } else {
                // Band narrower than a bin: interpolate at its centre.
                let p = ((lo * hi).sqrt() / hz_per_bin).min((FFT / 2 - 2) as f32);
                let i = p as usize;
                self.mags[i] + (self.mags[i + 1] - self.mags[i]) * p.fract()
            };
            // +2.5 dB/octave tilt around 500 Hz so highs stay visible.
            *d = 20.0 * (mag + 1e-7).log10() + 2.5 * ((lo * hi).sqrt() / 500.0).log2();
        }
        // Auto gain: follow the loudest band, fall slowly, never amplify near-silence.
        let top = db.iter().copied().fold(-120.0, f32::max);
        self.peak_db = top.max(self.peak_db - 6.0 * dt).max(-45.0);
        const RANGE: f32 = 48.0;
        for (v, d) in self.out.spectrum.iter_mut().zip(db) {
            let target = ((d - self.peak_db + RANGE) / RANGE).clamp(0.0, 1.0).powf(1.4);
            *v += (target - *v) * if target > *v { attack } else { release };
        }
        let avg = |lo: f32, hi: f32, s: &[f32; BANDS]| {
            let (mut sum, mut c) = (0.0, 0);
            for (b, v) in s.iter().enumerate() {
                if band_edge(b) >= lo && band_edge(b) < hi { sum += v; c += 1; }
            }
            if c == 0 { 0.0 } else { (sum / c as f32 * 1.25).min(1.0) }
        };
        self.out.bass = avg(30.0, 250.0, &self.out.spectrum);
        self.out.mid = avg(250.0, 2_500.0, &self.out.spectrum);
        self.out.treble = avg(2_500.0, 16_001.0, &self.out.spectrum);

        // Onset: low-frequency energy jumping above its recent average.
        let top_bin = ((160.0 / hz_per_bin) as usize).clamp(2, FFT / 2);
        let bass: f32 = self.mags[1..top_bin].iter().map(|m| m * m).sum::<f32>().sqrt();
        let mean = if self.bass_hist.is_empty() { 0.0 } else { self.bass_hist.iter().sum::<f32>() / self.bass_hist.len() as f32 };
        if self.bass_hist.len() > 15 && bass > mean * 1.3 && bass > self.last_bass * 1.05 && bass > 0.02 && self.since_beat > 0.24 {
            self.out.beat = 1.0;
            self.since_beat = 0.0;
        }
        self.last_bass = bass;
        self.bass_hist.push_back(bass);
        if self.bass_hist.len() > 60 { self.bass_hist.pop_front(); }

        // Waveform, starting at a rising zero crossing so it doesn't jitter.
        let len = samples.len();
        let span = WAVE * 2;
        let mut start = len.saturating_sub(span);
        for i in (1..start).rev().take(1024) {
            if samples[i - 1] <= 0.0 && samples[i] > 0.0 { start = i; break; }
        }
        let peak = samples.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        self.wave_peak = peak.max(self.wave_peak * (-dt / 2.0).exp()).max(0.08);
        for (i, w) in self.out.wave.iter_mut().enumerate() {
            *w = samples.get(start + i * 2).map_or(0.0, |s| (s / self.wave_peak).clamp(-1.0, 1.0));
        }
        &self.out
    }
}

fn spawn_analyzer(tap: Arc<Tap>, out: Arc<Mutex<Analysis>>, quit: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new().name("afterglow-fft".into()).spawn(move || {
        let mut an = Analyzer::new();
        let mut scratch = Vec::with_capacity(FFT);
        let mut last = Instant::now();
        while !quit.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(15));
            let dt = last.elapsed().as_secs_f32().min(0.1);
            last = Instant::now();
            scratch.clear();
            let (rate, fresh) = {
                let t = lock(&tap.0);
                let fresh = t.last.is_some_and(|l| l.elapsed() < Duration::from_millis(200));
                if fresh { scratch.extend(t.buf.iter().copied()); }
                (t.rate, fresh)
            };
            let a = an.step(fresh.then_some(&scratch[..]), rate, dt).clone();
            *lock(&out) = a;
        }
    });
}

// ------------------------------------------------------------------------------------ streams

/// Owns a cpal stream on the current thread until `quit`, rebuilding it when it errors or the
/// default device changes. `build` returns the stream; `ready` is told whether the first try worked.
fn keep_stream(
    quit: &AtomicBool,
    device: impl Fn() -> Option<cpal::Device>,
    build: impl Fn(&cpal::Device, Arc<AtomicBool>) -> anyhow::Result<cpal::Stream>,
    ready: impl Fn(bool),
) {
    let mut first = true;
    while !quit.load(SeqCst) {
        let dead = Arc::new(AtomicBool::new(false));
        let dev = device();
        let name = dev.as_ref().and_then(|d| d.name().ok());
        let stream = dev.and_then(|d| match build(&d, dead.clone()).and_then(|s| { s.play()?; Ok(s) }) {
            Ok(s) => Some(s),
            Err(e) => { log::debug!("audio stream: {e}"); None }
        });
        if first { ready(stream.is_some()); first = false; if stream.is_none() { return; } }
        let mut ticks = 0u32;
        while !quit.load(SeqCst) && !dead.load(SeqCst) {
            std::thread::park_timeout(Duration::from_millis(100));
            ticks += 1;
            // Follow default-device changes (and retry if there is currently no stream).
            if ticks % 20 == 0 && (stream.is_none() || device().and_then(|d| d.name().ok()) != name) { break; }
        }
        drop(stream);
        if !quit.load(SeqCst) { std::thread::sleep(Duration::from_millis(300)); }
    }
}

struct OutShared {
    queue: Mutex<VecDeque<f32>>, // interleaved stereo at `rate`
    drained: Condvar,
    rate: AtomicU32,
    gain: AtomicU32, // f32 bits, applied after the analyser tap
    quit: AtomicBool,
}

/// Stereo sink over the default output device. Without a device it paces in real time instead,
/// so playback still advances and visuals still move.
struct Output {
    shared: Arc<OutShared>,
    tap: Arc<Tap>,
    source: Source,
    thread: Option<JoinHandle<()>>,
    has_device: bool,
    clock: Option<Instant>, // silent mode: when the last pushed audio "finishes"
}

fn build_out<T>(dev: &cpal::Device, cfg: &cpal::StreamConfig, sh: Arc<OutShared>, tap: Arc<Tap>, source: Source, dead: Arc<AtomicBool>) -> anyhow::Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let ch = cfg.channels.max(1) as usize;
    let rate = cfg.sample_rate.0 as f32;
    sh.rate.store(cfg.sample_rate.0, SeqCst);
    let mut mono = Vec::with_capacity(8192);
    Ok(dev.build_output_stream(
        cfg,
        move |data: &mut [T], _| {
            let gain = f32::from_bits(sh.gain.load(SeqCst));
            mono.clear();
            {
                let mut q = lock(&sh.queue);
                for frame in data.chunks_mut(ch) {
                    let (l, r) = if q.len() >= 2 {
                        let l = q.pop_front().unwrap_or(0.0);
                        let r = q.pop_front().unwrap_or(0.0);
                        mono.push((l + r) * 0.5);
                        (l * gain, r * gain)
                    } else {
                        (0.0, 0.0)
                    };
                    if ch == 1 {
                        frame[0] = T::from_sample((l + r) * 0.5);
                    } else {
                        for (i, s) in frame.iter_mut().enumerate() {
                            *s = T::from_sample(match i { 0 => l, 1 => r, _ => 0.0 });
                        }
                    }
                }
            }
            sh.drained.notify_all();
            if !mono.is_empty() { tap.push(source, rate, mono.iter().copied()); }
        },
        move |e| { log::warn!("audio output: {e}"); dead.store(true, SeqCst); },
        None,
    )?)
}

impl Output {
    fn new(tap: Arc<Tap>, source: Source) -> Self {
        let shared = Arc::new(OutShared {
            queue: Mutex::new(VecDeque::new()),
            drained: Condvar::new(),
            rate: AtomicU32::new(SR as u32),
            gain: AtomicU32::new(1.0f32.to_bits()),
            quit: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let (sh, t) = (shared.clone(), tap.clone());
        let thread = std::thread::Builder::new()
            .name("afterglow-out".into())
            .spawn(move || {
                keep_stream(
                    &sh.quit,
                    || cpal::default_host().default_output_device(),
                    |dev, dead| {
                        let sup = dev.default_output_config()?;
                        let cfg = sup.config();
                        let (sh, t) = (sh.clone(), t.clone());
                        match sup.sample_format() {
                            cpal::SampleFormat::F32 => build_out::<f32>(dev, &cfg, sh, t, source, dead),
                            cpal::SampleFormat::I16 => build_out::<i16>(dev, &cfg, sh, t, source, dead),
                            cpal::SampleFormat::U16 => build_out::<u16>(dev, &cfg, sh, t, source, dead),
                            cpal::SampleFormat::I32 => build_out::<i32>(dev, &cfg, sh, t, source, dead),
                            f => anyhow::bail!("unsupported output format {f:?}"),
                        }
                    },
                    |ok| { let _ = tx.send(ok); },
                );
            })
            .ok();
        let has_device = rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false);
        Self { shared, tap, source, thread, has_device, clock: None }
    }

    fn rate(&self) -> u32 { if self.has_device { self.shared.rate.load(SeqCst) } else { SR as u32 } }

    fn set_gain(&self, g: f32) { self.shared.gain.store(g.clamp(0.0, 1.0).to_bits(), SeqCst); }

    /// Blocks while more than ~150 ms is already queued. Never fails.
    fn push(&mut self, stereo: &[f32]) {
        let rate = self.rate().max(8000);
        if self.has_device {
            let cap = (rate as usize * 2) * 15 / 100;
            let mut q = lock(&self.shared.queue);
            while q.len() > cap {
                let before = q.len();
                let (g, to) = self.shared.drained.wait_timeout(q, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner());
                q = g;
                // Device stopped consuming (unplugged): drop old audio rather than hang.
                if to.timed_out() && q.len() >= before { q.clear(); }
            }
            q.extend(stereo.iter().copied());
        } else {
            self.tap.push(self.source, rate as f32, stereo.chunks_exact(2).map(|c| (c[0] + c[1]) * 0.5));
            let now = Instant::now();
            let start = self.clock.filter(|c| *c + Duration::from_millis(100) > now).unwrap_or(now);
            let end = start + Duration::from_secs_f64((stereo.len() / 2) as f64 / rate as f64);
            self.clock = Some(end);
            std::thread::sleep(end.saturating_duration_since(now));
        }
    }

    /// Let queued audio finish (bounded).
    fn drain(&mut self) {
        let end = Instant::now() + Duration::from_millis(400);
        let mut q = lock(&self.shared.queue);
        while self.has_device && !q.is_empty() && Instant::now() < end {
            q = self.shared.drained.wait_timeout(q, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        }
        q.clear();
    }

    fn clear(&self) { lock(&self.shared.queue).clear(); }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.shared.quit.store(true, SeqCst);
        if let Some(t) = self.thread.take() { t.thread().unpark(); let _ = t.join(); }
    }
}

// ------------------------------------------------------------------------------------ capture

fn capture_device() -> Option<cpal::Device> {
    let host = cpal::default_host();
    #[cfg(windows)]
    {
        // WASAPI: an input stream on an output device is a loopback capture.
        host.default_output_device()
    }
    #[cfg(not(windows))]
    {
        host.input_devices().ok()?.find(|d| {
            d.name().is_ok_and(|n| { let n = n.to_lowercase(); n.contains("monitor") || n.contains("loopback") || n.contains("blackhole") })
        })
    }
}

fn build_in<T>(dev: &cpal::Device, cfg: &cpal::StreamConfig, tap: Arc<Tap>, dead: Arc<AtomicBool>) -> anyhow::Result<cpal::Stream>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    use cpal::Sample;
    let ch = cfg.channels.max(1) as usize;
    let rate = cfg.sample_rate.0 as f32;
    Ok(dev.build_input_stream(
        cfg,
        move |data: &[T], _| {
            tap.push(Source::Capture, rate, data.chunks(ch).map(|f| {
                let n = f.len().min(2);
                f[..n].iter().map(|s| f32::from_sample(*s)).sum::<f32>() / n as f32
            }));
        },
        move |e| { log::warn!("audio capture: {e}"); dead.store(true, SeqCst); },
        None,
    )?)
}

fn run_capture(tap: Arc<Tap>, quit: Arc<AtomicBool>) {
    keep_stream(
        &quit,
        capture_device,
        |dev, dead| {
            let sup = if cfg!(windows) { dev.default_output_config()? } else { dev.default_input_config()? };
            let cfg = sup.config();
            match sup.sample_format() {
                cpal::SampleFormat::F32 => build_in::<f32>(dev, &cfg, tap.clone(), dead),
                cpal::SampleFormat::I16 => build_in::<i16>(dev, &cfg, tap.clone(), dead),
                cpal::SampleFormat::U16 => build_in::<u16>(dev, &cfg, tap.clone(), dead),
                cpal::SampleFormat::I32 => build_in::<i32>(dev, &cfg, tap.clone(), dead),
                f => anyhow::bail!("unsupported capture format {f:?}"),
            }
        },
        |ok| if !ok { log::info!("system audio capture is not available") },
    );
}

/// What the visuals listen to while Spotify itself is the player.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Listen { Off, Spotify, Everything }

/// How listening to Spotify alone is going.
#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Hearing { Idle, Spotify, Silent, Unable }

/// The process that started all the others called `Spotify.exe`: (id, parent, name).
#[cfg_attr(not(windows), allow(dead_code))]
fn main_process(all: &[(u32, u32, String)]) -> Option<u32> {
    let ours: Vec<_> = all.iter().filter(|p| p.2.eq_ignore_ascii_case("spotify.exe")).collect();
    ours.iter().find(|p| !ours.iter().any(|q| q.0 == p.1 && q.0 != p.0)).map(|p| p.0)
}

/// A process and everything it started, directly or not.
#[cfg_attr(not(windows), allow(dead_code))]
fn family(all: &[(u32, u32, String)], root: u32) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        for p in all { if p.1 == out[i] && !out.contains(&p.0) { out.push(p.0); } }
        i += 1;
    }
    out
}

/// Listening to one program's sound and nothing else (Windows 10 version 2004 or newer).
#[cfg(windows)]
mod only_spotify {
    use super::*;
    use std::ffi::c_void;

    #[repr(C)]
    struct Entry { size: u32, usage: u32, pid: u32, heap: usize, module: u32, threads: u32, parent: u32, priority: i32, flags: u32, name: [u16; 260] }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
        fn Process32FirstW(snap: *mut c_void, e: *mut Entry) -> i32;
        fn Process32NextW(snap: *mut c_void, e: *mut Entry) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, kind: u32) -> i32;
        fn CoUninitialize();
    }

    pub fn processes() -> Vec<(u32, u32, String)> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(2, 0);
            if snap as isize == -1 || snap.is_null() { return out; }
            let mut e: Entry = std::mem::zeroed();
            e.size = std::mem::size_of::<Entry>() as u32;
            let mut more = Process32FirstW(snap, &mut e);
            while more != 0 {
                let end = e.name.iter().position(|&c| c == 0).unwrap_or(e.name.len());
                out.push((e.pid, e.parent, String::from_utf16_lossy(&e.name[..end])));
                more = Process32NextW(snap, &mut e);
            }
            CloseHandle(snap);
        }
        out
    }

    pub fn run(tap: Arc<Tap>, quit: Arc<AtomicBool>, state: Arc<Mutex<Hearing>>, process: Arc<AtomicU32>, sounding: Arc<AtomicBool>) {
        let com = unsafe { CoInitializeEx(std::ptr::null_mut(), 0) } >= 0;
        let mut failed = 0;
        // Which of our player's processes to try; moves on when one stays silent.
        let mut turn = 0;
        while !quit.load(SeqCst) {
            let own = process.load(SeqCst);
            let Some(pid) = (own != 0).then(|| { let all = voices(own); all[turn % all.len()] }).or_else(|| main_process(&processes())) else {
                *lock(&state) = Hearing::Idle;
                for _ in 0..8 { if process.load(SeqCst) == 0 && !quit.load(SeqCst) { std::thread::park_timeout(Duration::from_millis(250)); } }
                continue;
            };
            let began = Instant::now();
            match listen(pid, own, &process, &sounding, &tap, &quit, &state) {
                Ok(heard) => { failed = 0; if !heard { turn += 1; } }
                Err(e) => {
                    log::warn!("listening to Spotify: {e}");
                    // Trouble in the middle of things starts the count again; trouble at once doesn't.
                    failed = if began.elapsed() > Duration::from_secs(20) { 1 } else { failed + 1 };
                    turn += 1;
                    if failed >= 4 { *lock(&state) = Hearing::Unable; break; }
                    std::thread::park_timeout(Duration::from_secs(1));
                }
            }
        }
        if com { unsafe { CoUninitialize() } }
    }

    /// Our player's main process, then each of its processes that has a sound channel open.
    fn voices(own: u32) -> Vec<u32> {
        let mut out = vec![own];
        let family = family(&processes(), own);
        let mut look = || -> anyhow::Result<()> {
            for device in &wasapi::DeviceEnumerator::new()?.get_device_collection(wasapi::Direction::Render)? {
                for session in &device?.get_iaudiosessionmanager()?.get_audiosessionenumerator()? {
                    if let Ok(pid) = session?.get_process_id() && family.contains(&pid) && !out.contains(&pid) { out.push(pid); }
                }
            }
            Ok(())
        };
        if let Err(e) = look() { log::warn!("sound channels: {e}"); }
        out
    }

    /// Feed the tap until told to quit or Spotify closes. False if it stayed silent while music was on.
    fn listen(pid: u32, own: u32, process: &AtomicU32, sounding: &AtomicBool, tap: &Tap, quit: &AtomicBool, state: &Mutex<Hearing>) -> anyhow::Result<bool> {
        use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};
        const RATE: usize = 48_000;
        let format = WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None);
        let mut client = AudioClient::new_application_loopback_client(pid, true).join()?;
        client.initialize_client(&format, Direction::Capture, StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 }, None)?;
        let ready = client.set_get_eventhandle()?;
        let capture = client.get_audiocaptureclient()?;
        client.start_stream()?;
        if own == 0 { *lock(state) = Hearing::Spotify; }
        let mut heard = Instant::now();
        let mut bytes: VecDeque<u8> = VecDeque::new();
        let mut looked = Instant::now();
        while !quit.load(SeqCst) {
            // Nothing arrives while Spotify is silent, so running out of time here is fine.
            let _ = ready.wait_for_event(250);
            while capture.get_next_packet_size()?.unwrap_or(0) > 0 { capture.read_from_device_to_deque(&mut bytes)?; }
            let frames = bytes.len() / 8;
            if frames > 0 {
                let mut next = || f32::from_le_bytes(std::array::from_fn(|_| bytes.pop_front().unwrap_or(0)));
                tap.push(Source::Capture, RATE as f32, {
                    let mono: Vec<f32> = (0..frames).map(|_| (next() + next()) * 0.5).collect();
                    if mono.iter().any(|s| s.abs() > 1e-6) { heard = Instant::now(); *lock(state) = Hearing::Spotify; }
                    mono.into_iter()
                });
            }
            if own != 0 && !sounding.load(SeqCst) { heard = Instant::now(); }
            if own != 0 && heard.elapsed() > Duration::from_secs(4) {
                *lock(state) = Hearing::Silent;
                let _ = client.stop_stream();
                return Ok(false);
            }
            if process.load(SeqCst) != own { break; }
            if own == 0 && looked.elapsed() > Duration::from_secs(3) {
                looked = Instant::now();
                if main_process(&processes()) != Some(pid) { break; }
            }
        }
        let _ = client.stop_stream();
        Ok(true)
    }
}

// ---------------------------------------------------------------------------------------- DSP

const EQ_HZ: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

#[derive(Clone, Copy, Default)]
struct Biquad { b0: f32, b1: f32, b2: f32, a1: f32, a2: f32, z: [[f32; 2]; 2] }

impl Biquad {
    /// RBJ peaking filter; keeps state so it can be retuned while playing.
    fn set_peaking(&mut self, hz: f32, db: f32, rate: f32) {
        let a = 10f32.powf(db / 40.0);
        let w = std::f32::consts::TAU * hz.min(rate * 0.45) / rate;
        let alpha = w.sin() / (2.0 * 1.41);
        let a0 = 1.0 + alpha / a;
        self.b0 = (1.0 + alpha * a) / a0;
        self.b1 = -2.0 * w.cos() / a0;
        self.b2 = (1.0 - alpha * a) / a0;
        self.a1 = self.b1;
        self.a2 = (1.0 - alpha / a) / a0;
    }
    #[inline]
    fn run(&mut self, ch: usize, x: f32) -> f32 {
        let z = &mut self.z[ch];
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * x - self.a1 * y + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        if z[0].abs() < 1e-15 { z[0] = 0.0; }
        y
    }
}

struct Comb { buf: Vec<f32>, i: usize, store: f32 }
impl Comb {
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.buf[self.i];
        self.store = y * 0.7 + self.store * 0.3; // damping
        if self.store.abs() < 1e-15 { self.store = 0.0; }
        self.buf[self.i] = x + self.store * 0.84;
        self.i = (self.i + 1) % self.buf.len();
        y
    }
}
struct Allpass { buf: Vec<f32>, i: usize }
impl Allpass {
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let d = self.buf[self.i];
        self.buf[self.i] = x + d * 0.5;
        self.i = (self.i + 1) % self.buf.len();
        d - x
    }
}
/// Freeverb-style: 8 damped combs into 4 allpasses per channel.
struct Reverb { combs: [Vec<Comb>; 2], alls: [Vec<Allpass>; 2] }
impl Reverb {
    fn new(rate: f32) -> Self {
        let len = |n: usize| ((n as f32 * rate / SR) as usize).max(1);
        let combs = |spread: usize| [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617].iter()
            .map(|&n| Comb { buf: vec![0.0; len(n + spread)], i: 0, store: 0.0 }).collect();
        let alls = |spread: usize| [556, 441, 341, 225].iter()
            .map(|&n| Allpass { buf: vec![0.0; len(n + spread)], i: 0 }).collect();
        Self { combs: [combs(0), combs(23)], alls: [alls(0), alls(23)] }
    }
    #[inline]
    fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let x = (l + r) * 0.015;
        let mut out = [0.0f32; 2];
        for (c, o) in out.iter_mut().enumerate() {
            for comb in &mut self.combs[c] { *o += comb.run(x); }
            for all in &mut self.alls[c] { *o = all.run(*o); }
        }
        (out[0], out[1])
    }
}

/// Transparent below 0.9, asymptotic to 1.0 above.
#[inline]
fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.9 { x } else { (0.9 + 0.1 * ((a - 0.9) / 0.1).tanh()).copysign(x) }
}

/// 44.1 kHz stereo in, `out_rate` stereo out: EQ, width, speed/resample, reverb, limiter.
struct Chain {
    fx: Fx,
    eq: [Biquad; 10],
    preamp: f32,
    out_rate: u32,
    reverb: Option<Reverb>,
    wet: f32,
    hist: VecDeque<[f32; 2]>,
    pos: f64, // read position between hist[1] and hist[2]
}

impl Chain {
    fn new(out_rate: u32) -> Self {
        let mut c = Self {
            fx: Fx::default(), eq: Default::default(), preamp: 1.0, out_rate,
            reverb: None, wet: 0.0, hist: VecDeque::from([[0.0; 2]; 3]), pos: 0.0,
        };
        c.set(Fx::default());
        c
    }

    fn set(&mut self, fx: Fx) {
        let finite = |v: f32, d: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        let fx = Fx {
            eq_db: fx.eq_db.map(|d| finite(d, 0.0, -12.0, 12.0)),
            speed: finite(fx.speed, 1.0, 0.5, 1.5),
            reverb: finite(fx.reverb, 0.0, 0.0, 1.0),
            width: finite(fx.width, 1.0, 0.0, 2.0),
        };
        for (i, f) in self.eq.iter_mut().enumerate() { f.set_peaking(EQ_HZ[i], fx.eq_db[i], SR); }
        // Some headroom for boosts; the limiter catches the rest.
        let boost = fx.eq_db.iter().copied().fold(0.0, f32::max);
        self.preamp = 10f32.powf(-boost * 0.4 / 20.0);
        self.fx = fx;
    }

    fn process(&mut self, input: &[f64], out_rate: u32, out: &mut Vec<f32>) {
        out.clear();
        if out_rate != self.out_rate { self.out_rate = out_rate; self.reverb = None; }
        if self.fx.reverb > 0.001 && self.reverb.is_none() { self.reverb = Some(Reverb::new(out_rate as f32)); }
        let step = self.fx.speed as f64 * SR as f64 / out_rate.max(1) as f64;
        let flat = self.fx.eq_db.iter().all(|d| d.abs() < 0.05);
        for frame in input.chunks_exact(2) {
            let mut s = [frame[0] as f32, frame[1] as f32];
            if !flat {
                for (c, v) in s.iter_mut().enumerate() {
                    *v *= self.preamp;
                    for f in &mut self.eq { *v = f.run(c, *v); }
                }
            }
            if self.fx.width != 1.0 {
                let (mid, side) = ((s[0] + s[1]) * 0.5, (s[0] - s[1]) * 0.5 * self.fx.width);
                s = [mid + side, mid - side];
            }
            self.hist.push_back(s);
            while self.hist.len() > 4 { self.hist.pop_front(); }
            // 4-point Hermite interpolation.
            while self.pos < 1.0 {
                let t = self.pos as f32;
                let mut y = [0.0f32; 2];
                for (c, v) in y.iter_mut().enumerate() {
                    let (a, b, d, e) = (self.hist[0][c], self.hist[1][c], self.hist[2][c], self.hist[3][c]);
                    let c1 = 0.5 * (d - a);
                    let c2 = a - 2.5 * b + 2.0 * d - 0.5 * e;
                    let c3 = 0.5 * (e - a) + 1.5 * (b - d);
                    *v = ((c3 * t + c2) * t + c1) * t + b;
                }
                if let Some(rv) = &mut self.reverb {
                    self.wet += (self.fx.reverb - self.wet) * 0.0005;
                    let (wl, wr) = rv.run(y[0], y[1]);
                    let dry = 1.0 - self.wet * 0.3;
                    y = [y[0] * dry + wl * self.wet * 3.0, y[1] * dry + wr * self.wet * 3.0];
                }
                out.push(soft_limit(y[0]));
                out.push(soft_limit(y[1]));
                self.pos += step;
            }
            self.pos -= 1.0;
        }
        if self.fx.reverb <= 0.001 && self.wet < 0.01 { self.reverb = None; self.wet = 0.0; }
    }
}

// --------------------------------------------------------------------------------- demo synth

/// Small generative loop: kick, clap, hats, bass, pad, arpeggio over a four-chord progression.
struct Synth { n: u64, bpm: f32, root: f32, prog: [(i32, bool); 4], pattern: u64, noise: u32, lp: f32, delay: Vec<f32>, di: usize }

impl Synth {
    fn new(seed: u64) -> Self {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
        x ^= x >> 29;
        const PROGS: [[(i32, bool); 4]; 4] = [
            [(0, true), (-4, false), (3, false), (-2, false)],
            [(0, true), (5, true), (-4, false), (-5, false)],
            [(0, true), (-2, false), (-4, false), (-2, false)],
            [(0, true), (3, false), (-2, false), (5, true)],
        ];
        let bpm = 92.0 + (x % 34) as f32;
        let beat = (SR * 60.0 / bpm) as usize;
        Self {
            n: 0,
            bpm,
            root: 110.0 * 2f32.powf(((x >> 8) % 7) as f32 / 12.0),
            prog: PROGS[((x >> 16) % 4) as usize],
            pattern: x >> 20,
            noise: (x as u32) | 1,
            lp: 0.0,
            delay: vec![0.0; beat * 3 / 4],
            di: 0,
        }
    }

    fn render(&mut self, out: &mut Vec<f32>, frames: usize) {
        out.clear();
        use std::f32::consts::TAU;
        let beat = 60.0 / self.bpm;
        for _ in 0..frames {
            let t = self.n as f64 / SR as f64;
            self.n += 1;
            let b = t / beat as f64;
            let in_beat = (b.fract() as f32) * beat;
            let (chord, minor) = self.prog[(b as usize / 4) % 4];
            let third = if minor { 3 } else { 4 };
            // Phase from absolute time, computed in f64 so long runs stay in tune.
            let osc = |semi: i32, mul: f64| -> f32 {
                let hz = self.root as f64 * 2f64.powf(semi as f64 / 12.0) * mul;
                (t * hz).fract() as f32
            };
            self.noise ^= self.noise << 13;
            self.noise ^= self.noise >> 17;
            self.noise ^= self.noise << 5;
            let white = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;

            // Kick: pitch-swept sine on every beat, ducking everything else.
            let kp = 48.0 * in_beat + 110.0 * 0.03 * (1.0 - (-in_beat / 0.03).exp());
            let kick = (TAU * kp).sin() * (-in_beat / 0.16).exp() * 0.75;
            let duck = 1.0 - 0.6 * (-in_beat / 0.12).exp();
            let clap = if (b as u64) % 2 == 1 { white * (-in_beat / 0.07).exp() * 0.22 } else { 0.0 };
            let sixteenth = (b * 4.0) as u64;
            let in16 = ((b * 4.0).fract() as f32) * beat / 4.0;
            self.lp += 0.45 * (white - self.lp);
            let hat_amp = match sixteenth % 4 { 2 => 0.2, 0 => 0.0, _ => 0.06 };
            let hat = (white - self.lp) * (-in16 / 0.03).exp() * hat_amp;

            let in8 = ((b * 2.0).fract() as f32) * beat / 2.0;
            let bass_phase = osc(chord, 0.5);
            let bass = ((TAU * bass_phase).sin() + 0.35 * (2.0 * bass_phase - 1.0)) * (-in8 / 0.22).exp() * (in8 * 200.0).min(1.0) * 0.28;

            let in_bar = ((b / 4.0).fract() as f32) * beat * 4.0;
            let pad_env = (in_bar * 3.0).min(1.0) * ((beat * 4.0 - in_bar) * 6.0).min(1.0);
            let mut pad = [0.0f32; 2];
            for iv in [0, third, 7] {
                pad[0] += (TAU * osc(chord + iv, 1.997)).sin();
                pad[1] += (TAU * osc(chord + iv, 2.003)).sin();
            }

            let step = (sixteenth % 16) as usize;
            let notes = [0, third, 7, 12, 12 + third, 19];
            let note = notes[((self.pattern >> (step * 2)) as usize + step) % notes.len()];
            let tri = |p: f32| 4.0 * (p - 0.5).abs() - 1.0;
            let pluck = tri(osc(chord + note, 4.0)) * (-in16 / 0.08).exp() * (in16 * 400.0).min(1.0) * 0.13;
            let echo = self.delay[self.di];
            self.delay[self.di] = pluck + echo * 0.4;
            self.di = (self.di + 1) % self.delay.len();

            let centre = kick + clap + bass * duck;
            let l = centre + hat * 0.7 + pad[0] * pad_env * 0.045 * duck + pluck + echo * 0.2;
            let r = centre + hat + pad[1] * pad_env * 0.045 * duck + pluck * 0.6 + echo * 0.6;
            out.push(soft_limit(l * 0.8));
            out.push(soft_limit(r * 0.8));
        }
    }
}

#[derive(Default, Clone, Copy)]
struct DemoState { playing: bool, seed: u64, volume: f32 }

struct DemoShared { state: Mutex<DemoState>, changed: Condvar, quit: AtomicBool }

fn run_demo(sh: Arc<DemoShared>, tap: Arc<Tap>) {
    let mut out: Option<Output> = None;
    let mut synth: Option<(u64, Synth)> = None;
    let mut buf = Vec::new();
    loop {
        let st = {
            let mut st = lock(&sh.state);
            while !st.playing && !sh.quit.load(SeqCst) {
                if let Some(o) = &out { o.clear(); }
                st = sh.changed.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            *st
        };
        if sh.quit.load(SeqCst) { return; }
        let o = out.get_or_insert_with(|| Output::new(tap.clone(), Source::Demo));
        if synth.as_ref().is_none_or(|(s, _)| *s != st.seed) {
            synth = Some((st.seed, Synth::new(st.seed)));
            o.clear();
        }
        let Some((_, s)) = &mut synth else { continue };
        o.set_gain(st.volume * st.volume);
        let rate = o.rate();
        s.render(&mut buf, 1024);
        if rate == SR as u32 {
            o.push(&buf);
        } else {
            // Linear resample of the block to the device rate.
            let frames = buf.len() / 2;
            let n = (frames as u64 * rate as u64 / SR as u64) as usize;
            let mut res = Vec::with_capacity(n * 2);
            for i in 0..n {
                let p = i as f32 * frames as f32 / n as f32;
                let (a, f) = (p as usize, p.fract());
                let z = (a + 1).min(frames - 1);
                for c in 0..2 { res.push(buf[a * 2 + c] * (1.0 - f) + buf[z * 2 + c] * f); }
            }
            o.push(&res);
        }
    }
}

// ------------------------------------------------------------------------------------- engine

mod engine {
    use super::*;
    use librespot_connect::{ConnectConfig, Spirc};
    use librespot_core::{Session, SessionConfig, authentication::Credentials, cache::Cache, config::DeviceType};
    use librespot_oauth::OAuthClientBuilder;
    use librespot_playback::audio_backend::{Sink, SinkResult};
    use librespot_playback::config::{Bitrate, PlayerConfig};
    use librespot_playback::convert::Converter;
    use librespot_playback::decoder::AudioPacket;
    use librespot_playback::mixer::{Mixer, MixerConfig, softmixer::SoftMixer};
    use librespot_playback::player::{Player, PlayerEvent};

    const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
    const REDIRECT: &str = "http://127.0.0.1:8899/login";
    const BLOCKED: &str = "This account can't use the built-in engine: Spotify blocks the audio keys on many newer accounts. Use remote control of your Spotify app instead.";

    pub(super) struct Handle {
        pub stop: tokio::sync::mpsc::UnboundedSender<()>,
        pub cancelled: Arc<AtomicBool>,
        pub thread: JoinHandle<()>,
    }

    pub(super) type Status = Arc<Mutex<(u64, EngineStatus)>>;

    struct FxSink { fx: Arc<Mutex<Fx>>, tap: Arc<Tap>, chain: Chain, out: Option<Output>, buf: Vec<f32> }

    // Never return an error: librespot exits the whole process on sink errors.
    impl Sink for FxSink {
        fn start(&mut self) -> SinkResult<()> {
            // A device that appeared after a silent start gets picked up here.
            if self.out.as_ref().is_none_or(|o| !o.has_device) {
                self.out = Some(Output::new(self.tap.clone(), Source::Engine));
            }
            Ok(())
        }
        fn stop(&mut self) -> SinkResult<()> {
            if let Some(o) = &mut self.out { o.drain(); }
            Ok(())
        }
        fn write(&mut self, packet: AudioPacket, _: &mut Converter) -> SinkResult<()> {
            let AudioPacket::Samples(samples) = packet else { return Ok(()) };
            let fx = *lock(&self.fx);
            if fx != self.chain.fx { self.chain.set(fx); }
            let out = self.out.get_or_insert_with(|| Output::new(self.tap.clone(), Source::Engine));
            self.chain.process(&samples, out.rate(), &mut self.buf);
            out.push(&self.buf);
            Ok(())
        }
    }

    pub(super) fn start(status: Status, generation: u64, fx: Arc<Mutex<Fx>>, tap: Arc<Tap>) -> std::io::Result<Handle> {
        let (stop, stop_rx) = tokio::sync::mpsc::unbounded_channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let c = cancelled.clone();
        let thread = std::thread::Builder::new().name("afterglow-engine".into()).spawn(move || {
            let set = |s: EngineStatus| {
                let mut g = lock(&status);
                if g.0 == generation { g.1 = s; }
            };
            let result = run(&set, stop_rx, &c, fx, tap);
            if c.load(SeqCst) { return; }
            match result {
                Ok(()) => set(EngineStatus::Off),
                Err(e) => set(EngineStatus::Failed(e.to_string())),
            }
        })?;
        Ok(Handle { stop, cancelled, thread })
    }

    /// Unblocks librespot-oauth's redirect listener so a cancelled sign-in frees its port.
    pub(super) fn cancel_login() {
        use std::io::Write;
        if let Ok(mut s) = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], 8899).into(), Duration::from_millis(200)) {
            let _ = s.write_all(b"GET /login?cancel=1 HTTP/1.1\r\n\r\n");
        }
    }

    fn browser_login() -> anyhow::Result<Credentials> {
        let client = OAuthClientBuilder::new(CLIENT_ID, REDIRECT, vec![
            "streaming", "user-read-playback-state", "user-modify-playback-state", "user-read-currently-playing",
            "user-read-private", "playlist-read-private", "playlist-read-collaborative", "user-library-read",
        ])
        .open_in_browser()
        .with_custom_message("Afterglow is signed in. You can close this tab.")
        .build()?;
        let token = client.get_access_token().map_err(|e| anyhow::anyhow!("Spotify sign-in did not finish: {e}"))?;
        Ok(Credentials::with_access_token(token.access_token))
    }

    fn run(
        set: &dyn Fn(EngineStatus),
        mut stop: tokio::sync::mpsc::UnboundedReceiver<()>,
        cancelled: &AtomicBool,
        fx: Arc<Mutex<Fx>>,
        tap: Arc<Tap>,
    ) -> anyhow::Result<()> {
        let dir = dirs::config_dir().ok_or_else(|| anyhow::anyhow!("no config folder on this system"))?.join("afterglow").join("librespot");
        std::fs::create_dir_all(&dir)?;
        let cache = Cache::new(Some(&dir), Some(&dir), None, None)?;
        let cached = cache.credentials();
        let was_cached = cached.is_some();
        // The OAuth client blocks, so it runs before the async runtime exists.
        let credentials = match cached { Some(c) => c, None => browser_login()? };
        if cancelled.load(SeqCst) { return Ok(()); }

        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        let result = rt.block_on(async {
            let session = Session::new(SessionConfig::default(), Some(cache.clone()));
            let mixer: Arc<dyn Mixer> = Arc::new(SoftMixer::open(MixerConfig::default())?);
            let sink_tap = tap.clone();
            let player = Player::new(
                PlayerConfig { bitrate: Bitrate::Bitrate320, normalisation: true, ..Default::default() },
                session.clone(),
                mixer.get_soft_volume(),
                move || Box::new(FxSink { fx, tap: sink_tap, chain: Chain::new(SR as u32), out: None, buf: Vec::new() }),
            );
            let mut events = player.get_player_event_channel();
            let config = ConnectConfig {
                name: DEVICE_NAME.into(),
                device_type: DeviceType::Computer,
                initial_volume: (u16::MAX as u32 * 7 / 10) as u16,
                ..Default::default()
            };
            let connect = Spirc::new(config, session.clone(), credentials, player.clone(), mixer);
            let (spirc, task) = tokio::select! {
                _ = stop.recv() => return Ok(()),
                r = tokio::time::timeout(Duration::from_secs(30), connect) => match r {
                    Err(_) => anyhow::bail!("Timed out connecting to Spotify."),
                    Ok(Err(e)) => {
                        // A stale saved login is dropped so the next start asks again.
                        if was_cached && e.kind == librespot_core::error::ErrorKind::PermissionDenied
                            || e.kind == librespot_core::error::ErrorKind::Unauthenticated {
                            let _ = std::fs::remove_file(dir.join("credentials.json"));
                        }
                        anyhow::bail!("Could not start the built-in engine (it needs Spotify Premium): {e}")
                    }
                    Ok(Ok(v)) => v,
                },
            };
            set(EngineStatus::Ready { device_name: DEVICE_NAME.into() });
            let task = tokio::spawn(task);

            let mut played = false;
            let mut unavailable = 0u32;
            let mut deadline: Option<tokio::time::Instant> = None;
            let mut outcome = Ok(());
            loop {
                let timer = async move {
                    match deadline { Some(d) => tokio::time::sleep_until(d).await, None => std::future::pending().await }
                };
                tokio::select! {
                    _ = stop.recv() => break,
                    _ = timer => { outcome = Err(anyhow::anyhow!(BLOCKED)); break; }
                    ev = events.recv() => match ev {
                        Some(PlayerEvent::Playing { .. }) => { played = true; unavailable = 0; deadline = None; }
                        Some(PlayerEvent::Unavailable { .. }) => {
                            unavailable += 1;
                            // Nothing ever played: an account-wide key refusal. After a success,
                            // only a long run of failures counts (single tracks can be unavailable).
                            if unavailable >= if played { 5 } else { 2 } { outcome = Err(anyhow::anyhow!(BLOCKED)); break; }
                            if !played { deadline = Some(tokio::time::Instant::now() + Duration::from_secs(8)); }
                        }
                        Some(_) => {}
                        None => { outcome = Err(anyhow::anyhow!("The audio player stopped unexpectedly.")); break; }
                    },
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {
                        if session.is_invalid() || task.is_finished() {
                            outcome = Err(anyhow::anyhow!("Lost the connection to Spotify. Start the engine again."));
                            break;
                        }
                    }
                }
            }
            player.stop();
            let _ = spirc.shutdown();
            let _ = tokio::time::timeout(Duration::from_secs(3), task).await;
            session.shutdown();
            outcome
        });
        rt.shutdown_timeout(Duration::from_secs(1));
        result
    }
}

// --------------------------------------------------------------------------------- public API

pub struct Audio {
    analysis: Arc<Mutex<Analysis>>,
    fx: Arc<Mutex<Fx>>,
    tap: Arc<Tap>,
    quit: Arc<AtomicBool>,
    capture: Option<(Arc<AtomicBool>, JoinHandle<()>, Listen)>,
    hearing: Arc<Mutex<Hearing>>,
    /// The player inside this app, when that is what's playing; else 0.
    process: Arc<AtomicU32>,
    /// Music should be coming out right now.
    sounding: Arc<AtomicBool>,
    demo: Option<(Arc<DemoShared>, JoinHandle<()>)>,
    engine: Option<engine::Handle>,
    status: engine::Status,
    generation: u64,
}

impl Audio {
    pub fn new() -> Self {
        let analysis: Arc<Mutex<Analysis>> = Default::default();
        let tap = Tap::new();
        let quit = Arc::new(AtomicBool::new(false));
        spawn_analyzer(tap.clone(), analysis.clone(), quit.clone());
        Self {
            analysis, fx: Default::default(), tap, quit,
            capture: None, hearing: Arc::new(Mutex::new(Hearing::Idle)), process: Default::default(), sounding: Default::default(), demo: None, engine: None,
            status: Arc::new(Mutex::new((0, EngineStatus::Off))), generation: 0,
        }
    }
    pub fn analysis(&self) -> Analysis { lock(&self.analysis).clone() }
    pub fn set_fx(&self, fx: Fx) { *lock(&self.fx) = fx; }

    /// Start the librespot Connect device named "Afterglow" (opens a browser login the first time).
    pub fn start_engine(&mut self) {
        if matches!(self.engine_status(), EngineStatus::SigningIn | EngineStatus::Ready { .. }) { return; }
        self.stop_engine();
        self.generation += 1;
        *lock(&self.status) = (self.generation, EngineStatus::SigningIn);
        match engine::start(self.status.clone(), self.generation, self.fx.clone(), self.tap.clone()) {
            Ok(h) => self.engine = Some(h),
            Err(e) => lock(&self.status).1 = EngineStatus::Failed(e.to_string()),
        }
    }

    /// Asks the engine to disconnect; returns immediately.
    pub fn stop_engine(&mut self) {
        if let Some(h) = self.engine.take() {
            let signing_in = self.engine_status() == EngineStatus::SigningIn;
            h.cancelled.store(true, SeqCst);
            let _ = h.stop.send(());
            if signing_in { engine::cancel_login(); }
        }
        self.generation += 1;
        *lock(&self.status) = (self.generation, EngineStatus::Off);
    }

    pub fn engine_status(&self) -> EngineStatus { lock(&self.status).1.clone() }

    /// Choose what the visuals hear: Spotify alone, or everything this computer plays.
    pub fn listen_to(&mut self, what: Listen) {
        if self.capture.as_ref().is_some_and(|(_, t, w)| *w == what && !t.is_finished()) { return; }
        if let Some((quit, t, _)) = self.capture.take() {
            quit.store(true, SeqCst);
            t.thread().unpark();
        }
        self.hearing = Arc::new(Mutex::new(Hearing::Idle));
        if what == Listen::Off { return; }
        let quit = Arc::new(AtomicBool::new(false));
        let (tap, q) = (self.tap.clone(), quit.clone());
        #[cfg(windows)]
        let (state, process, sounding) = (self.hearing.clone(), self.process.clone(), self.sounding.clone());
        let work = move || {
            #[cfg(windows)]
            if what == Listen::Spotify { return only_spotify::run(tap, q, state, process, sounding); }
            run_capture(tap, q)
        };
        if let Ok(t) = std::thread::Builder::new().name("afterglow-capture".into()).spawn(work) { self.capture = Some((quit, t, what)); }
    }
    /// Listen to this process instead of the Spotify app; 0 for the app.
    pub fn hear_process(&self, pid: u32, sounding: bool) { self.process.store(pid, SeqCst); self.sounding.store(sounding, SeqCst); }
    pub fn hearing(&self) -> Hearing { *lock(&self.hearing) }

    /// Demo mode: play a generated synth loop (silently if no output device) and analyse it.
    /// Cheap to call every frame.
    pub fn set_demo(&mut self, playing: bool, seed: u64, volume: f32) {
        if self.demo.is_none() {
            if !playing { return; }
            let sh = Arc::new(DemoShared { state: Mutex::new(DemoState::default()), changed: Condvar::new(), quit: AtomicBool::new(false) });
            let (s, tap) = (sh.clone(), self.tap.clone());
            let Ok(t) = std::thread::Builder::new().name("afterglow-demo".into()).spawn(move || run_demo(s, tap)) else { return };
            self.demo = Some((sh, t));
        }
        if let Some((sh, _)) = &self.demo {
            let mut st = lock(&sh.state);
            let wake = st.playing != playing;
            *st = DemoState { playing, seed, volume: if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 0.0 } };
            if wake { sh.changed.notify_all(); }
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.listen_to(Listen::Off);
        if let Some((sh, t)) = self.demo.take() {
            { let _st = lock(&sh.state); sh.quit.store(true, SeqCst); sh.changed.notify_all(); }
            let _ = t.join();
        }
        // Give the engine a moment to deregister the Connect device before the process exits.
        let thread = self.engine.as_ref().map(|h| h.thread.thread().id());
        if thread.is_some() {
            let signing_in = self.engine_status() == EngineStatus::SigningIn;
            if let Some(h) = self.engine.take() {
                h.cancelled.store(true, SeqCst);
                let _ = h.stop.send(());
                if signing_in { engine::cancel_login(); }
                let end = Instant::now() + Duration::from_secs(2);
                while !h.thread.is_finished() && Instant::now() < end { std::thread::sleep(Duration::from_millis(20)); }
            }
        }
        self.quit.store(true, SeqCst);
    }
}

// -------------------------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_and_its_children() {
        let p = |a, b| (a, b, String::new());
        assert_eq!(family(&[p(3, 2), p(2, 1), p(9, 8), p(1, 1), p(4, 1)], 1), [1, 2, 4, 3]);
    }

    fn sine(hz: f32, rate: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (std::f32::consts::TAU * hz * i as f32 / rate).sin() * amp).collect()
    }
    fn band_of(hz: f32) -> usize { (0..BANDS).find(|&b| hz >= band_edge(b) && hz < band_edge(b + 1)).unwrap() }
    fn rms(v: &[f32]) -> f32 { (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt() }
    fn stereo(mono: &[f32]) -> Vec<f64> { mono.iter().flat_map(|&s| [s as f64, s as f64]).collect() }

    #[test]
    fn sine_lands_in_its_band_and_decays() {
        for hz in [60.0, 440.0, 1000.0, 8000.0] {
            let mut a = Analyzer::new();
            let s = sine(hz, SR, 0.5, FFT);
            for _ in 0..30 { a.step(Some(&s), SR, 0.016); }
            let sp = a.out.spectrum;
            let best = (0..BANDS).max_by(|&i, &j| sp[i].total_cmp(&sp[j])).unwrap();
            assert!(best.abs_diff(band_of(hz)) <= 2, "{hz} Hz -> band {best}, want {}", band_of(hz));
            assert!(a.out.live && sp[best] > 0.7);
            for _ in 0..120 { a.step(None, SR, 0.016); }
            assert!(!a.out.live && a.out.spectrum.iter().all(|&v| v == 0.0));
        }
    }

    #[test]
    fn the_first_spotify_process_is_the_one_to_listen_to() {
        let p = |id, parent, name: &str| (id, parent, name.to_string());
        let all = [p(4, 0, "System"), p(70, 50, "Spotify.exe"), p(50, 9, "spotify.exe"), p(9, 4, "explorer.exe"), p(71, 50, "Spotify.exe"), p(80, 9, "SpotifyMigrator.exe")];
        assert_eq!(main_process(&all), Some(50));
        assert_eq!(main_process(&all[3..4]), None);
        #[cfg(windows)]
        assert!(only_spotify::processes().iter().any(|p| p.0 == std::process::id()));
    }

    #[test]
    fn silence_is_not_live() {
        let mut a = Analyzer::new();
        for _ in 0..60 { a.step(Some(&[0.0; FFT]), SR, 0.016); }
        assert!(!a.out.live && a.out.beat == 0.0);
    }

    #[test]
    fn beats_on_bass_onsets() {
        let mut a = Analyzer::new();
        let (loud, soft) = (sine(70.0, SR, 0.8, FFT), sine(70.0, SR, 0.05, FFT));
        let mut beats = 0;
        for i in 0..300 {
            a.step(Some(if i % 30 < 5 { &loud } else { &soft }), SR, 0.016);
            if a.out.beat == 1.0 { beats += 1; }
        }
        assert!((7..=10).contains(&beats), "{beats}");
    }

    #[test]
    fn eq_boosts_and_cuts_the_chosen_band() {
        let level = |fx: Fx, hz: f32| {
            let mut c = Chain::new(SR as u32);
            c.set(fx);
            let mut out = Vec::new();
            c.process(&stereo(&sine(hz, SR, 0.1, 44_100)), SR as u32, &mut out);
            rms(&out[out.len() / 2..])
        };
        let mut up = Fx::default();
        up.eq_db[5] = 12.0;
        let db = |a: f32, b: f32| 20.0 * (a / b).log10();
        // 12 dB boost minus 4.8 dB preamp.
        let gain = db(level(up, 1000.0), level(Fx::default(), 1000.0));
        assert!((6.0..8.0).contains(&gain), "{gain}");
        assert!(db(level(up, 60.0), level(Fx::default(), 60.0)) < -3.5);
        let mut down = Fx::default();
        down.eq_db[5] = -12.0;
        let cut = db(level(down, 1000.0), level(Fx::default(), 1000.0));
        assert!((-13.0..-11.0).contains(&cut), "{cut}");
    }

    #[test]
    fn speed_and_output_rate_change_length() {
        let input = stereo(&sine(440.0, SR, 0.3, 44_100));
        for (speed, rate) in [(1.0, 44_100), (0.8, 44_100), (1.25, 48_000), (1.0, 96_000)] {
            let mut c = Chain::new(rate);
            c.set(Fx { speed, ..Default::default() });
            let mut total = 0;
            let mut out = Vec::new();
            for block in input.chunks(1024) { c.process(block, rate, &mut out); total += out.len() / 2; }
            let want = rate as f32 / speed;
            assert!((total as f32 - want).abs() < 8.0, "{speed} {rate}: {total} vs {want}");
        }
    }

    #[test]
    fn extreme_settings_stay_bounded_and_reverb_rings() {
        let mut c = Chain::new(48_000);
        c.set(Fx { eq_db: [12.0; 10], speed: 0.5, reverb: 1.0, width: 2.0 });
        let mut out = Vec::new();
        for _ in 0..20 {
            c.process(&stereo(&sine(200.0, SR, 1.0, 4096)), 48_000, &mut out);
            assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        }
        c.process(&vec![0.0; 8192], 48_000, &mut out);
        assert!(rms(&out) > 0.001, "no reverb tail");
        c.set(Fx { eq_db: [f32::NAN; 10], speed: f32::NAN, reverb: f32::INFINITY, width: -5.0 });
        c.process(&vec![0.0; 1024], 48_000, &mut out);
        assert!(out.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn synth_seed_changes_tempo_or_key() {
        let all: std::collections::HashSet<(u32, u32)> =
            (0..20).map(|s| { let s = Synth::new(s); (s.bpm as u32, s.root as u32) }).collect();
        assert!(all.len() > 8);
    }

    #[test]
    fn demo_mode_produces_live_analysis_and_stops() {
        let mut a = Audio::new();
        a.set_demo(true, 7, 0.0);
        let end = Instant::now() + Duration::from_secs(8);
        let (mut live, mut beat, mut bass) = (false, false, 0.0f32);
        while Instant::now() < end && !(live && beat && bass > 0.3) {
            std::thread::sleep(Duration::from_millis(20));
            let s = a.analysis();
            live |= s.live;
            beat |= s.beat > 0.5;
            bass = bass.max(s.bass);
        }
        assert!(live && beat && bass > 0.3, "live {live} beat {beat} bass {bass}");
        a.set_demo(false, 7, 0.5);
        std::thread::sleep(Duration::from_millis(1500));
        let s = a.analysis();
        assert!(!s.live && s.bass < 0.05, "live {} bass {}", s.live, s.bass);
    }

    #[test]
    fn engine_status_starts_off_and_stop_is_safe() {
        let mut a = Audio::new();
        assert_eq!(a.engine_status(), EngineStatus::Off);
        a.stop_engine();
        a.listen_to(Listen::Spotify);
        a.listen_to(Listen::Everything);
        a.listen_to(Listen::Off);
        assert_eq!(a.engine_status(), EngineStatus::Off);
    }
}

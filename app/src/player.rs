//! The video player: opens an item with mpv, keeps the controls in step, recognises gestures
//! (tap, double tap ±10 s, swipe to seek, swipe for volume/brightness, hold for 2×, pinch to zoom),
//! picks audio/subtitle tracks, saves where you are and moves on to the next episode.

#[path = "playmenu.rs"]
pub mod menu;
#[path = "subs.rs"]
pub mod subs;

use crate::model;
use crate::mpv::{Event, Mpv};
use crate::{AppWindow, PlayerState, Track};
use slint::{ComponentHandle, Model, ModelRc};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::Relaxed};
use parking_lot::Mutex;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

static MPV: OnceLock<Arc<Mpv>> = OnceLock::new();

/// What is playing (shared with the mpv event thread).
#[derive(Default, Clone)]
struct Now {
    id: i64,
    start: f64,
    /// Subtitles from outside the video; the one you had on last time, and how much later you had put them.
    subs: Vec<subs::Outside>,
    sub_on: String,
    late: f64,
    /// A song or a podcast.
    sound: bool,
    /// YouTube's own subtitles (key, language, "" or the language it's translated from, made by listening).
    caps: Vec<(String, String, String, bool)>,
    /// The one of those that's on.
    cap: String,
    next: Option<(i64, String)>,
    loaded: bool,
    /// SponsorBlock: (start, end, category) to skip, and which were skipped already.
    skip: Vec<(f64, f64, String)>,
    /// Intro, recap, ending: a button to skip them, or by itself.
    parts: Vec<(f64, f64, String)>,
    /// Chapters: where they start and what they're called.
    chapters: Vec<(f64, String)>,
    /// Small pictures for while you drag: YouTube's sheets, or made from the file.
    sheets: serde_json::Value,
    on_phone: bool,
    /// Settings → Playback → Skip intros and endings.
    how: String,
    skipped: Vec<usize>,
    youtube: bool,
    video: Option<String>,
    /// YouTube's sizes: (lines, pictures per second, bits per second), biggest first, and the one playing.
    sizes: Vec<(u64, u64, u64)>,
    size: u64,
    /// A movie that's coming in while you watch: its torrent.
    torrent: Option<String>,
    /// "hash/file" of that.
    part: String,
}
/// The size picked in the player, for this and the next videos (0 = by itself).
static PICKED: AtomicU64 = AtomicU64::new(0);

/// Does the video keep up? Looked at while it plays, to go to a smaller size when it doesn't.
struct Health { stalled: Duration, at: Instant, pos: f64, window: Instant, dropped: f64, draws: u64, bad: u32 }
static HEALTH: Mutex<Option<Health>> = Mutex::new(None);
/// When you last jumped: loading right after that isn't a slow connection.
static JUMPED: Mutex<Option<Instant>> = Mutex::new(None);
static NOW: Mutex<Option<Now>> = Mutex::new(None);
thread_local! { static LAST_SIZE: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) }; }

/// Touch tracking (UI thread only).
#[derive(Default)]
struct Touch {
    down: Option<(Instant, f32, f32)>,
    mode: Mode,
    start_value: f64,
    last_tap: Option<(Instant, f32)>,
    single_tap: Option<slint::Timer>,
    long_press: Option<slint::Timer>,
    skip_total: f64,
    ripple_timer: Option<slint::Timer>,
    last_activity: Option<Instant>,
}
#[derive(Default, PartialEq, Clone, Copy)]
enum Mode { #[default] None, Seek, Volume, Brightness, Page, Fast }

/// The picture check (see `check_picture`).
#[derive(Default)]
struct Check { verified: bool, dark_ticks: u32, shot: Option<std::path::PathBuf> }
static CHECK: Mutex<Check> = Mutex::new(Check { verified: false, dark_ticks: 0, shot: None });

thread_local! {
    static TOUCH: RefCell<Touch> = RefCell::new(Touch::default());
    static POLL: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    static BRIGHTNESS: RefCell<f64> = const { RefCell::new(-1.0) };
}

const SPEEDS: [f64; 8] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0];

pub fn mpv() -> Option<Arc<Mpv>> { MPV.get().cloned() }
/// A film from a torrent: which stretches of it are here (you can jump there without waiting). Looked at while the bar shows.
fn parts_here(ps: &PlayerState) {
    static AT: Mutex<Option<(Instant, String)>> = Mutex::new(None);
    let part = NOW.lock().as_ref().map(|n| n.part.clone()).unwrap_or_default();
    let mut at = AT.lock();
    let same = at.as_ref().is_some_and(|a| a.1 == part);
    if same && (part.is_empty() || !ps.get_controls() || at.as_ref().is_some_and(|a| a.0.elapsed() < Duration::from_secs(2))) { return; }
    *at = Some((Instant::now(), part.clone()));
    let l: Vec<crate::Piece> = if part.is_empty() { vec![] } else { crate::ENGINE.get().map(|e| lumen::torrent::parts(&e.app, &part)).unwrap_or_default().into_iter().map(|(a, b)| crate::Piece { a, b }).collect() };
    let old = ps.get_parts();
    if old.row_count() != l.len() || old.iter().zip(&l).any(|(a, b)| a != *b) { ps.set_parts(slint::ModelRc::new(slint::VecModel::from(l))); }
}
/// Something is about to play, and its first picture isn't there yet.
pub fn blank() -> bool { NOW.lock().as_ref().is_none_or(|n| !n.loaded) }
pub fn playing_id() -> Option<i64> { NOW.lock().as_ref().map(|n| n.id) }
fn jumped() { *JUMPED.lock() = Some(Instant::now()); }
/// The last item that was opened (for "Try again").
static LAST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// The YouTube video that was already looked up again by itself after its links didn't work.
static AGAIN: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// Not bigger than this for the next 10 minutes: a bigger one just stalled.
static LIMIT: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
fn limit() -> u64 { LIMIT.lock().filter(|l| l.1.elapsed() < Duration::from_secs(600)).map(|l| l.0).unwrap_or(0) }
/// Another connection: what the last one could handle says nothing about it.
pub fn new_network() { *LIMIT.lock() = None; lumen::yt::new_network(); }

/// How videos are decoded (Settings → Playback): mpv's name, ours.
pub const DECODING: [(&str, &str); 3] = [("mediacodec-copy", "Standard"), ("mediacodec,mediacodec-copy", "Direct"), ("no", "Processor")];
pub fn set_decoding(how: &str) {
    if !cfg!(target_os = "android") { return; }
    if let Some(m) = mpv() { let _ = m.set("hwdec", DECODING.iter().find(|d| d.1 == how).unwrap_or(&DECODING[0]).0); }
    let mut c = CHECK.lock();
    c.verified = false; c.dark_ticks = 0; c.shot = None;
}

/// The ways to the phone's speaker, best one first. Not AAudio: on Samsung phones its clock is wrong after a jump or a
/// pause. mpv times the pictures by the sound's clock, so the picture then waited for a moment that never came: it stood
/// still while the sound went on (Galaxy S24+; also mpv-android's issue 1283).
#[cfg(target_os = "android")]
pub const SOUND: [&str; 2] = ["audiotrack,opensles,aaudio", "opensles,audiotrack"];
#[cfg(not(target_os = "android"))]
pub const SOUND: [&str; 2] = ["pulse,alsa,null", "alsa,pulse,null"];

/// How far ahead a movie or show is fetched (Settings → Playback): ours, seconds.
pub const AHEAD: [(&str, u32); 4] = [("30 seconds", 30), ("1 minute", 60), ("3 minutes", 180), ("10 minutes", 600)];
fn ahead() -> u32 { let l = crate::settings::local(); AHEAD.iter().find(|a| Some(a.0) == l["ahead"].as_str()).unwrap_or(&AHEAD[1]).1 }

/// Gives a player its own sound number, so the phone's effects (Sound.java) work on it and on nothing else.
pub fn own_sound(m: &Mpv, who: i32) { if cfg!(target_os = "android") { let s = crate::jvm::sound_session(who); if s > 0 { let _ = m.set("audiotrack-session-id", &s.to_string()); } } }

/// Creates mpv and hooks the player into the window. Call once at start.
pub fn setup(ui: &AppWindow) {
    let android = cfg!(target_os = "android");
    let (ahead, back) = memory();
    let opts: Vec<(&str, &str)> = vec![
        ("vo", "libmpv"),
        ("hwdec", if android { DECODING[0].0 } else { "auto-copy-safe" }),
        ("ao", SOUND[0]),
        // The last picture stays at the end. (Without mpv pausing there by itself: that pause was sometimes still there in the next episode.)
        ("keep-open", "yes"), ("keep-open-pause", "no"),
        ("idle", "yes"),
        ("ytdl", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("cache", "yes"),
        ("demuxer-max-bytes", ahead),
        ("demuxer-max-back-bytes", back),
        ("demuxer-readahead-secs", "30"),
        // After running dry: a bit more in store before going on, so it doesn't stop every second.
        ("cache-pause-wait", "2.5"),
        // (files next to the video: Lumen finds them, also in a folder, and rewrites old letters. See subs.rs)
        ("sub-auto", "no"),
        ("slang", "en,eng"),
        ("alang", "en,eng,ja,jpn"),
        ("sub-font-size", "44"),
        ("sub-border-size", "2.5"),
        ("sub-margin-y", "40"),
        ("msg-level", "all=warn"),
    ];
    let log = std::env::var("LUMEN_MPV_LOG").ok().or_else(|| crate::jvm::test_switch("debug.lumen.mpvlog")).unwrap_or_default();
    let mut opts = opts;
    // Simpler scaling: hard to see on a phone's screen, much less work for its graphics chip (mpv's own "fast" set).
    // It also avoids mpv's scaling tables: their unused places hold whatever was in memory, and if that happens to be
    // "not a number" the whole picture is black (mpv 0.37, seen in about one of three starts).
    opts.insert(0, ("profile", "fast"));
    if !log.is_empty() { opts.push(("log-file", log.as_str())); }
    // Extra mpv options for testing, e.g. LUMEN_MPV_OPTS="gpu-dumb-mode=yes,opengl-pbo=no"
    let extra = std::env::var("LUMEN_MPV_OPTS").unwrap_or_default();
    for kv in extra.split(',').filter(|x| x.contains('=')) { let (k, v) = kv.split_once('=').unwrap(); opts.push((k, v)); }
    let m = match Mpv::new(&opts) {
        Ok(m) => Arc::new(m),
        Err(e) => { eprintln!("player: {e:#}"); return; }
    };
    own_sound(&m, 1);
    if let Some(size) = crate::settings::local()["sub_scale"].as_f64() { let _ = m.set("sub-scale", &size.to_string()); }
    let _ = MPV.set(m.clone());
    crate::video::install(ui, m.clone());
    events_thread(ui.as_weak(), m);
    wire(ui);
}

// ---------------------------------------------------------------- the sound, and the screen

/// 0 = nothing plays, 1 = plays, 2 = paused: what Android was told last.
static TOLD: AtomicU8 = AtomicU8::new(0);
/// Paused for a call or another app: goes on when that's over.
static WAITING: AtomicBool = AtomicBool::new(false);
/// The screen is kept on (not while it's paused: a forgotten video would empty the battery).
static AWAKE: AtomicBool = AtomicBool::new(true);

/// Tells Android whether a video plays (other apps' sound stops, the screen stays on), and does what it says back: wait
/// for a call, pause when the headphones go.
fn keep_manners(ui: &AppWindow, m: &Mpv, paused: bool, loading: bool) {
    let now = if paused { 2 } else { 1 };
    if TOLD.swap(now, Relaxed) != now {
        crate::jvm::watching(!paused);
        if !paused { WAITING.store(false, Relaxed); }
    }
    let awake = !paused || loading;
    if AWAKE.swap(awake, Relaxed) != awake { crate::jvm::keep_screen_on(awake); }
    while let Some(e) = crate::jvm::watching_event() {
        eprintln!("player: the phone says: {e}");
        match e.as_str() {
            "pause" => {
                WAITING.store(false, Relaxed);
                WAS_PLAYING.store(false, Relaxed);
                let _ = m.set("pause", "yes");
                ui.global::<PlayerState>().set_controls(true);
            }
            "wait" => if !paused { WAITING.store(true, Relaxed); let _ = m.set("pause", "yes"); TOLD.store(2, Relaxed); crate::jvm::watching(false); },
            // (in another app now: it goes on when you're back)
            "go on" => if WAITING.swap(false, Relaxed) { if AWAY.load(Relaxed) { WAS_PLAYING.store(true, Relaxed); } else { let _ = m.set("pause", "no"); } },
            // The buttons on headphones, a car or a keyboard, and those in the small window.
            "play" => { let _ = m.set("pause", "no"); }
            "toggle" => toggle(ui, m),
            "next" => ui.global::<PlayerState>().invoke_next(),
            "previous" => if m.get_f64("time-pos").unwrap_or(0.0) > 5.0 || !menu::go(ui, -1) { jump_to(0.0) },
            _ => if let Some(d) = e.strip_prefix("skip:").and_then(|d| d.parse().ok()) { jumped(); jump_by(m, d) } else if let Some(t) = e.strip_prefix("seek:").and_then(|t| t.parse::<f64>().ok()) { jumped(); jump_to(t / 1000.0) },
        }
    }
    // What plays and where, for the buttons elsewhere: when it changes, or after a jump.
    {
        static SAID: Mutex<Option<(i64, bool, f64, Instant)>> = Mutex::new(None);
        let (id, pos) = (LAST.load(Relaxed), m.get_f64("time-pos").unwrap_or(0.0));
        let mut s = SAID.lock();
        if !loading && s.as_ref().is_none_or(|s| s.0 != id || s.1 != paused || (s.2 + if paused { 0.0 } else { s.3.elapsed().as_secs_f64() } - pos).abs() > 3.0) {
            *s = Some((id, paused, pos, Instant::now()));
            let ps = ui.global::<PlayerState>();
            let (title, sub) = if crate::space::inside() { ("Lumen".to_string(), String::new()) } else { (ps.get_title().to_string(), ps.get_subtitle().to_string()) };
            crate::jvm::watching_now(&title, &sub, !paused, pos, m.get_f64("duration").unwrap_or(0.0));
        }
    }
    // Leaving a video that plays: it goes on in a small window (Settings → Playback).
    static SMALL: AtomicU8 = AtomicU8::new(2);
    let small = !paused && !loading && crate::settings::local()["small_window"] != false && ui.global::<PlayerState>().get_cast_name().is_empty() && !crate::space::inside();
    if SMALL.swap(small as u8, Relaxed) != small as u8 { crate::jvm::small_window(small, shape(m)); }
}
/// How wide and high the picture is, for the small window.
fn shape(m: &Mpv) -> (i32, i32) { (m.get_f64("dwidth").unwrap_or(16.0) as i32, m.get_f64("dheight").unwrap_or(9.0) as i32) }

/// Play, pause, or from the start again when it's over.
pub fn toggle(ui: &AppWindow, m: &Mpv) {
    if crate::cast::video_on() { crate::cast::toggle(); return; }
    if ui.global::<PlayerState>().get_ended() { jumped(); jump_to(0.0); let _ = m.set("pause", "no"); return; }
    let _ = m.command(&["cycle", "pause"]);
}

/// The time, the battery, and when it's over.
pub fn around_the_edges(ui: &AppWindow, speed: f64, pos: f64, dur: f64) {
    thread_local! { static POWER: RefCell<Option<(Instant, String)>> = const { RefCell::new(None) }; }
    let ps = ui.global::<PlayerState>();
    let now = lumen::db::now();
    let clock = lumen::clock::hm(now);
    if ps.get_clock() != clock.as_str() { ps.set_clock(clock.into()); }
    let power = POWER.with_borrow_mut(|p| { if p.as_ref().is_none_or(|p| p.0.elapsed() > Duration::from_secs(20)) { *p = Some((Instant::now(), crate::jvm::battery().map(|b| format!("{b} %")).unwrap_or_default())); } p.as_ref().map(|p| p.1.clone()).unwrap_or_default() });
    if ps.get_battery() != power.as_str() { ps.set_battery(power.into()); }
    let left = if dur > 0.0 { (dur - pos).max(0.0) / speed.max(0.1) } else { 0.0 };
    let ends = if left > 0.0 && left < 86_400.0 { format!("Ends at {}", lumen::clock::hm(now + left as i64)) } else { String::new() };
    if ps.get_ends() != ends.as_str() { ps.set_ends(ends.into()); }
}

/// The phone's own small window. 1: it was full screen before, 2: a watch page, 3: the bar at the bottom.
static SMALL: AtomicU8 = AtomicU8::new(0);
/// In the small window: only the picture (a watch page comes back when it's big again).
fn in_small_window(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    let small = crate::jvm::in_small_window();
    match (small, SMALL.load(Relaxed)) {
        // (from the bar at the bottom: the picture fills the phone's own small window, and it's back in the bar afterwards)
        (true, 0) if ps.get_small() => { SMALL.store(3, Relaxed); ps.set_as_small(false); ps.set_open(true); ps.set_controls(false); layout(ui); }
        (false, 3) if ps.get_yt() => { SMALL.store(0, Relaxed); ps.set_as_page(true); make_small(ui); }
        (true, 0) => { SMALL.store(if ps.get_page() { 2 } else { 1 }, Relaxed); menu::shut(ui); ps.set_controls(false); if ps.get_page() { ps.set_as_page(false); } layout(ui); }
        (false, n) if n > 0 => { SMALL.store(0, Relaxed); if n == 2 { ps.set_as_page(true); } layout(ui); activity(ui); }
        _ => {}
    }
}

// ---------------------------------------------------------------- jumping

/// Where the last jump went, and when: taps in a row add up from there, not from where the picture still is.
static TARGET: Mutex<Option<(f64, Instant)>> = Mutex::new(None);
/// A jump made while the same video is coming in again (in another size, or after the connection broke): it goes there then.
static LATER: Mutex<Option<f64>> = Mutex::new(None);
/// Where the video goes on when it's opened again now: where it is, or where you just jumped to.
fn going_to(at: f64) -> f64 {
    if let Some(t) = *LATER.lock() { return t; }
    let seeking = mpv().is_some_and(|m| m.get_flag("seeking").unwrap_or(false));
    TARGET.lock().filter(|t| t.1.elapsed() < Duration::from_millis(900) || seeking && t.1.elapsed() < Duration::from_secs(20)).map_or(at, |t| t.0)
}

pub fn jump_by(m: &Mpv, d: f64) {
    if crate::cast::video_on() { crate::cast::jump_by(d); return; }
    let last = TARGET.lock().filter(|t| t.1.elapsed() < Duration::from_millis(600) || m.get_flag("seeking").unwrap_or(false) && t.1.elapsed() < Duration::from_secs(20)).map(|t| t.0);
    jump_to(last.or_else(|| m.get_f64("time-pos")).unwrap_or(0.0) + d);
}

pub fn jump_to(t: f64) {
    if crate::cast::video_on() { crate::cast::jump_to(t); return; }
    jumped();
    let t = t.max(0.0);
    *TARGET.lock() = Some((t, Instant::now()));
    if NOW.lock().as_ref().is_none_or(|n| !n.loaded) { *LATER.lock() = Some(t); return; }
    // On a thread of its own, one after the other: mpv may take a moment, and the screen shouldn't wait for it.
    static GO: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<f64>>> = std::sync::OnceLock::new();
    let go = GO.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<f64>();
        let _ = std::thread::Builder::new().name("player-jump".into()).spawn(move || while let Ok(mut t) = rx.recv() {
            while let Ok(later) = rx.try_recv() { t = later; }
            if let Some(m) = mpv() { go_to(&m, t); }
        });
        Mutex::new(tx)
    });
    let _ = go.lock().send(t);
}

fn go_to(m: &Mpv, t: f64) {
    let _ = m.commands(&format!("seek {t:.3} absolute+exact"));
    eprintln!("player: jumped to {t:.1} s ({})", m.get_string("hwdec-current").unwrap_or_default());
}

/// A jump that also gives the video chip a fresh start, the same as when a file is opened: for when nothing comes out of
/// it anymore. mpv does that when the "hwdec" option changes, so it's written in another way that means the same.
fn go_to_fresh(m: &Mpv, t: f64) {
    let other = same_but_different(&m.get_string("hwdec").unwrap_or_default());
    let seek = format!("seek {t:.3} absolute+exact");
    if m.commands(&format!("set hwdec {other}; {seek}")).is_err() { let _ = m.commands(&seek); }
}

/// "a,b" ↔ "a,b,b": the same to mpv, but a change.
fn same_but_different(list: &str) -> String {
    let mut l: Vec<&str> = list.split(',').collect();
    match l.len() { n if n > 1 && l[n - 1] == l[n - 2] => { l.pop(); } n => l.push(l[n - 1]) }
    l.join(",")
}

struct Still { frames: u64, at: Option<Instant>, still: Duration, tries: u32, moving_since: Option<Instant> }
static STILL: Mutex<Still> = Mutex::new(Still { frames: 0, at: None, still: Duration::ZERO, tries: 0, moving_since: None });
/// How often the picture was set going again (for "Video info").
static HELPED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// It should be playing but no new pictures come: gets them going again, a bit more thoroughly each time. By the time
/// that really passed, not by the player's own clocks: a wrong clock is one of the reasons a picture stands still.
/// `playing`: not paused, loading or jumping.
fn keep_moving(ui: &AppWindow, m: &Mpv, playing: bool, pos: f64, dur: f64) {
    let mut s = STILL.lock();
    let passed = s.at.replace(Instant::now()).map(|t| t.elapsed()).unwrap_or_default().min(Duration::from_millis(500));
    let frames = crate::video::NEW.load(Relaxed);
    let new = frames != s.frames;
    s.frames = frames;
    if new || !playing {
        s.still = Duration::ZERO;
        if !playing { s.moving_since = None; return; }
        let since = *s.moving_since.get_or_insert_with(Instant::now);
        if since.elapsed() > Duration::from_secs(5) { s.tries = 0; }
        // It has been going fine: YouTube may be asked for new links again when these stop working too (they last a few hours).
        if since.elapsed() > Duration::from_secs(60) { AGAIN.store(0, Relaxed); }
        return;
    }
    s.still += passed;
    let fps = m.get_f64("container-fps").unwrap_or(0.0);
    let wait = if fps > 0.0 { (3.0 / fps).max(1.5) } else { 4.0 };
    // (a picture that ends a little before the sound does is normal)
    if s.still.as_secs_f64() < wait || dur > 0.0 && dur - pos < 6.0 || s.tries >= 3 || m.get_string("vid").is_none_or(|v| v == "no") { return; }
    s.tries += 1;
    let (tries, now) = (s.tries, pos + s.still.as_secs_f64() * m.get_f64("speed").unwrap_or(1.0));
    s.still = Duration::ZERO;
    s.moving_since = None;
    drop(s);
    HELPED.fetch_add(1, Relaxed);
    eprintln!("player: no new picture for {wait:.1} s at {pos:.1} s ({}): setting it going again (time {tries}); {}", m.get_string("hwdec-current").unwrap_or_default(), clocks(m));
    match tries {
        // The sound's clock starts again too.
        1 => { let _ = m.command_async(&["ao-reload"]); go_to_fresh(m, now); }
        // Another way to the speaker (for as long as the app runs), and the picture off and on.
        2 => {
            let vid = m.get_string("vid").unwrap_or_default();
            let _ = m.set("ao", SOUND[1]);
            m.command_async(&["ao-reload"]);
            m.command_async(&["set", "vid", "no"]);
            m.command_async(&["set", "vid", &vid]);
            jump_to(now);
        }
        _ => { let id = NOW.lock().as_ref().map(|n| n.id); if let Some(id) = id { open_as(ui.as_weak(), id, Some(now), ""); } }
    }
}

/// Where the picture and the sound are, by mpv's clocks.
fn clocks(m: &Mpv) -> String {
    let n = |k: &str| m.get_f64(k);
    let at = |x: Option<f64>| x.map(|x| format!("{x:.1} s")).unwrap_or_else(|| "–".into());
    format!("picture at {}, sound at {}, {:.2} s apart", at(n("time-pos")), at(n("audio-pts")), n("avsync").unwrap_or(0.0))
}

// ---------------------------------------------------------------- the window goes away and comes back
//
// Android takes the app's window away whenever you go to another app or switch the screen off. mpv's renderer goes
// with it, and mpv then switches the picture off for the file that's playing (the sound would go on).

static AWAY: AtomicBool = AtomicBool::new(false);
/// It was playing when you left, so it goes on when you're back.
static WAS_PLAYING: AtomicBool = AtomicBool::new(false);
/// When the picture was last switched on again, and how often for this file.
static REVIVED: Mutex<Option<(Instant, u32)>> = Mutex::new(None);

pub fn window_gone() {
    if AWAY.swap(true, Relaxed) { return; }
    let Some(m) = mpv().filter(|_| NOW.lock().is_some()) else { return };
    // (async: mpv may be waiting for the very thread that's taking the window down)
    WAS_PLAYING.store(!m.get_flag("pause").unwrap_or(false), Relaxed);
    m.command_async(&["set", "pause", "yes"]);
    let (pos, dur) = (m.get_f64("time-pos").unwrap_or(0.0), m.get_f64("duration").unwrap_or(0.0));
    if NOW.lock().as_ref().is_some_and(|n| n.loaded) { save_progress(pos, dur); }
}

pub fn window_back(ui: &AppWindow) {
    if !AWAY.swap(false, Relaxed) { return; }
    crate::own::refresh(ui.as_weak(), false);
    crate::backup::auto(); // (Lumen can stay open for days)
    if NOW.lock().is_none() { return; }
    *REVIVED.lock() = None;
    *HEALTH.lock() = None;
    let w = ui.as_weak();
    // Once the new window has been drawn: the picture first, then the movie goes on.
    slint::Timer::single_shot(Duration::from_millis(200), move || {
        let (Some(ui), Some(m)) = (w.upgrade(), mpv()) else { return };
        revive_picture(&ui, &m);
        if WAS_PLAYING.swap(false, Relaxed) { m.command_async(&["set", "pause", "no"]); }
        activity(&ui);
    });
}

/// Switches the picture on (again) if this file has one and it's off. Doing that a few times didn't help: opens the
/// file again where it was, which always does.
fn revive_picture(ui: &AppWindow, m: &Mpv) {
    if AWAY.load(Relaxed) || !NOW.lock().as_ref().is_some_and(|n| n.loaded) || m.get_string("vid").is_none_or(|v| v != "no") { return; }
    let list: serde_json::Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let Some(id) = list.as_array().into_iter().flatten().find(|t| t["type"] == "video" && t["albumart"] != true).and_then(|t| t["id"].as_i64()) else { return };
    let times = {
        let mut r = REVIVED.lock();
        let times = match &*r { Some((at, _)) if at.elapsed() < Duration::from_secs(3) => return, Some((_, n)) => n + 1, None => 1 };
        *r = Some((Instant::now(), times));
        times
    };
    eprintln!("player: the picture was off, switching it on (time {times})");
    if times <= 2 { m.command_async(&["set", "vid", &id.to_string()]); return; }
    if times > 4 { return; }
    let (id, pos) = (NOW.lock().as_ref().map(|n| n.id), m.get_f64("time-pos"));
    if let Some(id) = id { open_as(ui.as_weak(), id, pos, ""); }
}

/// Counts what was asked to play. Anything that got ready for an older one (you tapped something else meanwhile, or
/// closed the player) is dropped, so it's always the last tap that plays.
static TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn next_turn() -> u64 { TURN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 }
pub fn is_turn(t: u64) -> bool { TURN.load(std::sync::atomic::Ordering::SeqCst) == t }
/// `open`, if nothing else was asked for since `show_loading` gave this number.
pub fn open_turn(ui: slint::Weak<AppWindow>, id: i64, turn: u64, at: Option<f64>) { if is_turn(turn) { AGAIN.store(0, Relaxed); open_as(ui, id, at, ""); } }
/// Another text while it loads.
pub fn say_turn(ui: slint::Weak<AppWindow>, text: String, turn: u64) {
    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { let ps = ui.global::<PlayerState>(); if is_turn(turn) && ps.get_loading() { ps.set_loading_text(text.into()); } } });
}
/// The movie's details still aren't in after this long: offers to pick another source.
pub fn slow_turn(ui: slint::Weak<AppWindow>, after: Duration, turn: u64) {
    crate::rt().spawn(async move {
        tokio::time::sleep(after).await;
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { let ps = ui.global::<PlayerState>(); if is_turn(turn) && ps.get_loading() { ps.set_loading_slow(true); } } });
    });
}
pub fn fail_turn(ui: slint::Weak<AppWindow>, msg: String, turn: u64) { if is_turn(turn) { fail(ui, msg); } }

/// Another video than the last one: nothing of that one stays on the screen (its chapters, its episodes, its end).
fn another(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    ps.set_only_sound(false);
    ps.set_has_chapters(false);
    forget_peeks(ui);
    whole_bar(&ps);
    ps.set_chapter("".into());
    ps.set_skip_label("".into());
    (ps.set_has_prev(false), ps.set_has_next(false), ps.set_has_episodes(false), ps.set_has_next_picture(false));
    ps.set_quality_label("".into());
    ps.set_ends("".into());
    menu::forget();
}

/// Opens the player straight away with a message (e.g. while a stream is being picked). Stops what was playing.
/// `yt`: for a YouTube video on its page; anything else is a movie, an episode or a file.
pub fn show_loading(ui: &AppWindow, yt: bool, title: &str, text: &str) -> u64 {
    let turn = next_turn();
    if NOW.lock().is_some() {
        if let Some(m) = mpv() {
            if NOW.lock().as_ref().is_some_and(|n| n.loaded) { save_progress(m.get_f64("time-pos").unwrap_or(0.0), m.get_f64("duration").unwrap_or(0.0)); }
            let _ = m.command(&["stop"]);
        }
        *NOW.lock() = None;
    }
    let ps = ui.global::<PlayerState>();
    wall(ui, yt);
    appear(&ps);
    ps.set_loading(true);
    ps.set_loading_text(text.into());
    ps.set_loading_slow(false);
    ps.set_error("".into());
    ps.set_elsewhere("".into());
    ps.set_can_sign_in(false);
    ps.set_can_retry(false);
    ps.set_quality_label("".into());
    ps.set_title(title.into());
    ps.set_subtitle("".into());
    ps.set_position(0.0);
    ps.set_duration(0.0);
    ps.set_bar_held(false);
    ps.set_seek_preview(-1.0);
    ps.set_controls(true);
    ps.set_locked(false);
    ps.set_sheet("".into());
    ps.set_show_next_card(false);
    another(ui);
    ps.set_sync(false);
    crate::clip::shut(ui, false);
    activity(ui);
    crate::fit::fresh();
    hide_bars(!ps.get_page());
    AWAKE.store(true, Relaxed);
    crate::jvm::keep_screen_on(true);
    turn
}

/// The next video of a small one starts small too.
static STAYS: AtomicBool = AtomicBool::new(false);
pub fn stays_small(on: bool) { STAYS.store(on, Relaxed); }
fn appear(ps: &PlayerState) { if STAYS.load(Relaxed) { if !ps.get_open() { ps.set_as_small(true); } } else { ps.set_as_small(false); ps.set_open(true); } }

/// The wall between YouTube and movies, shows and files. Everything that opens a video comes through here first and says which of
/// the two it is. On the other side nothing is left of what was there: no page, no small video, no comments, nothing that comes
/// next, and the player itself is back to how it starts (speed, delays, loops, tracks, crop).
fn wall(ui: &AppWindow, yt: bool) {
    let ps = ui.global::<PlayerState>();
    static SIDE: AtomicU8 = AtomicU8::new(2); // 0 film, 1 YouTube
    let crossed = SIDE.swap(yt as u8, Relaxed) != yt as u8;
    if !yt {
        STAYS.store(false, Relaxed);
        // (in the phone's small window already: it fills the screen when that's over)
        if SMALL.load(Relaxed) > 1 { SMALL.store(1, Relaxed); }
        ps.set_as_page(false);
        ps.set_as_small(false);
        ps.set_as_can_shrink(false);
        crate::youtube::gone(ui);
    }
    ps.set_yt(yt);
    if !crossed { return; }
    eprintln!("player: {} now", if yt { "YouTube" } else { "a movie, show or file" });
    another(ui);
    ps.set_title("".into());
    ps.set_subtitle("".into());
    *SHOW.lock() = String::new();
    *CHOSEN.lock() = Chosen::default();
    PICKED.store(0, Relaxed);
    ps.set_speed_label("1×".into());
    menu::other_side(yt);
    crate::fit::other_side(yt);
    if let Some(m) = mpv() {
        let _ = m.command(&["stop"]);
        for (k, v) in [("speed", "1"), ("sub-delay", "0"), ("audio-delay", "0"), ("loop-file", "no"), ("ab-loop-a", "no"), ("ab-loop-b", "no"), ("start", "none"), ("vid", "auto"), ("aid", "auto"), ("sid", if crate::settings::local()["subs_off"] == true { "no" } else { "auto" })] { let _ = m.set(k, v); }
        for l in ["audio-files", "sub-files", "http-header-fields"] { let _ = m.command(&["change-list", l, "clr", ""]); }
    }
}
/// What's in the player, for tests/ui/wall.py.
pub fn state(ui: &AppWindow) -> serde_json::Value {
    let (ps, yw) = (ui.global::<PlayerState>(), ui.global::<crate::YtWatch>());
    let on = NOW.lock().as_ref().map(|n| (n.id, n.youtube));
    serde_json::json!({ "open": ps.get_open(), "yt": ps.get_yt(), "page": ps.get_page(), "small": ps.get_small(), "shrink": ps.get_can_shrink(), "title": ps.get_title().as_str(), "sub": ps.get_subtitle().as_str(),
        "watch": yw.get_title().as_str(), "comments": yw.get_comments_open(), "active": crate::youtube::active(), "item": on.map(|o| o.0), "youtube": on.map(|o| o.1), "pos": position(), "error": ps.get_error().as_str(),
        "loading": ps.get_loading(), "speed": mpv().and_then(|m| m.get_f64("speed")), "next": ps.get_next_title().as_str(), "fit": crate::fit::mode() })
}
/// The show whose episode played last: what you put right for it stays for its next one.
static SHOW: Mutex<String> = Mutex::new(String::new());

/// A watch page that plays on in the bar at the bottom, so you can look for the next one meanwhile.
pub fn make_small(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    let playing = NOW.lock().is_some() || ps.get_loading();
    if !ps.get_open() || !ps.get_page() || !playing || !ps.get_error().is_empty() || ps.get_only_sound() || crate::cast::video_on() || crate::settings::local()["yt_small"] == false { return close(ui); }
    menu::shut(ui);
    crate::clip::shut(ui, false);
    ps.set_sync(false);
    ps.set_controls(false);
    ps.set_hud("".into());
    if BRIGHTNESS.with(|b| *b.borrow()) >= 0.0 { crate::jvm::set_brightness(-1.0); BRIGHTNESS.with(|b| *b.borrow_mut() = -1.0); }
    STAYS.store(true, Relaxed);
    ps.set_as_page(false);
    ps.set_as_can_shrink(false);
    ps.set_open(false);
    ps.set_as_small(true);
    ui.invoke_focus_keys();
    layout(ui);
    hide_bars(false);
    crate::watch::refresh(ui.as_weak());
}
/// The small video as its whole page again.
pub fn make_big(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    if !ps.get_small() { return; }
    STAYS.store(false, Relaxed);
    ps.set_as_small(false);
    // (the phone on its side: it fills the screen)
    let size = ui.window().size();
    let wide = size.width > size.height;
    ps.set_as_page(!wide);
    ps.set_as_can_shrink(wide);
    ps.set_open(true);
    ps.set_controls(!ps.get_error().is_empty() || ps.get_paused());
    ui.invoke_focus_keys();
    layout(ui);
    activity(ui);
}

/// The bar in one piece: no chapters (yet).
fn whole_bar(ps: &PlayerState) { ps.set_pieces(model(vec![crate::Piece { a: 0.0, b: 1.0 }])); }

/// Shows an error in the open player.
pub fn fail(ui: slint::Weak<AppWindow>, msg: String) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui.upgrade() { let ps = ui.global::<PlayerState>(); ps.set_loading(false); ps.set_error(msg.into()); }
    });
}

/// Opens an item in the player.
/// Pauses the video player if it's open (music started).
pub fn pause_if_open(ui: &AppWindow) {
    // (a small one makes room: the bar is for the song now)
    if ui.global::<PlayerState>().get_small() { return close(ui); }
    if ui.global::<PlayerState>().get_open() { if let Some(m) = mpv() { let _ = m.set("pause", "yes"); } }
}

pub fn open(ui: slint::Weak<AppWindow>, id: i64) {
    if crate::net::off() && !crate::ENGINE.get().and_then(|e| e.app.db.item(id)).is_some_and(|i| i.status == "done") { crate::toast(ui, "No internet, and this one isn't on your phone".into()); return; }
    AGAIN.store(0, Relaxed);
    STAYS.store(false, Relaxed);
    open_as(ui, id, None, "");
}

/// The YouTube id of an item, if it's a YouTube video.
fn youtube_id(id: i64) -> Option<String> { crate::ENGINE.get()?.app.db.item(id).and_then(|i| lumen::yt::video_id(&i.url)) }

/// A movie or episode from a link that stopped working (many do after a few hours): finds another one and goes on there,
/// without bothering you. false: that's been tried enough.
fn new_source(ui: &AppWindow, id: i64) -> bool {
    static TRIED: Mutex<Option<(String, Instant, u8)>> = Mutex::new(None);
    let Some(engine) = crate::ENGINE.get() else { return false };
    let Some(it) = engine.app.db.item(id).filter(|i| !crate::net::off() && (lumen::addons::direct(&engine.app, id).is_some() || i.url.starts_with("http") && lumen::yt::video_id(&i.url).is_none())) else { return false };
    let (Some(typ), Some(vid)) = (it.meta_type.clone(), it.meta_id.clone()) else { return false };
    let mut t = TRIED.lock();
    let n = t.as_ref().filter(|t| t.0 == vid && t.1.elapsed() < Duration::from_secs(180)).map_or(0, |t| t.2);
    if n >= 3 { return false; }
    *t = Some((vid.clone(), Instant::now(), n + 1));
    drop(t);
    crate::discover::skip_link(&it.url);
    lumen::addons::forget_streams(&engine.app, &vid);
    let title = match (it.season, it.episode) { (Some(s), Some(e)) => format!("{} · S{s} E{e}", it.source_title), _ => it.title.clone() };
    crate::discover::play_best(ui, typ, vid, title);
    ui.global::<PlayerState>().set_loading_text("That link stopped working. Finding another one…".into());
    true
}

/// It couldn't be played: says why, and what else you can do.
fn show_error(ui: &AppWindow, why: &str) {
    let ps = ui.global::<PlayerState>();
    ps.set_loading(false);
    let sign_in = lumen::yt::wants_sign_in(why);
    ps.set_can_sign_in(sign_in);
    ps.set_error(if sign_in { why.to_string() } else { format!("Can't play this: {why}") }.into());
    ps.set_elsewhere(youtube_id(LAST.load(Relaxed)).map(|v| format!("https://youtu.be/{v}")).unwrap_or_default().into());
}

/// After signing in: plays what was refused before.
pub fn try_again(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    if ps.get_open() && ps.get_can_sign_in() && !ps.get_error().is_empty() { ps.invoke_retry(); }
}

/// The languages chosen for what plays now (subtitles, sound), to go along to a TV.
pub fn languages() -> (Vec<String>, String) {
    let Some(m) = mpv() else { return (vec![], String::new()) };
    let list: serde_json::Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let on = |kind: &str| list.as_array().into_iter().flatten().find(|t| t["type"] == kind && t["selected"] == true).cloned();
    let cap = NOW.lock().as_ref().and_then(|n| n.caps.iter().find(|c| c.0 == n.cap).map(|c| c.1.clone()));
    let subs = match (cap, on("sub")) {
        (Some(l), _) => vec![l],
        (None, Some(t)) => t["lang"].as_str().map(String::from).filter(|l| !l.is_empty()).into_iter().chain(crate::ENGINE.get().map(|e| e.app.settings().sub_langs).unwrap_or_default().split(',').map(|l| l.trim().trim_end_matches(".*").to_string())).collect(),
        _ => vec![],
    };
    (subs, on("audio").and_then(|t| t["lang"].as_str().map(String::from)).unwrap_or_default())
}

/// The video plays on a TV: what played here stops, and the player is its remote control.
pub fn remote(ui: &AppWindow, id: i64) {
    let turn = next_turn();
    if NOW.lock().take().is_some() { if let Some(m) = mpv() { let _ = m.command(&["stop"]); } }
    POLL.with(|p| *p.borrow_mut() = None);
    LAST.store(id, Relaxed);
    let ps = ui.global::<PlayerState>();
    wall(ui, crate::youtube::is(id));
    menu::shut(ui);
    menu::forget();
    let same = ps.get_open();
    ps.set_as_small(false);
    ps.set_open(true);
    ps.set_error("".into());
    ps.set_loading_slow(false);
    ps.set_locked(false);
    ps.set_controls(true);
    ps.set_show_next_card(false);
    ps.set_skip_label("".into());
    ps.set_has_chapters(false);
    ps.set_chapter("".into());
    ps.set_marks(Default::default());
    ps.set_quality_label("".into());
    if !same { ps.set_position(0.0); ps.set_duration(0.0); }
    whole_bar(&ps);
    forget_peeks(ui);
    menu::around(ui.as_weak(), id, turn);
    hide_bars(!ps.get_page());
    AWAKE.store(false, Relaxed);
    crate::jvm::keep_screen_on(false);
    crate::jvm::watching_done();
    crate::jvm::small_window(false, (0, 0));
    TOLD.store(0, Relaxed);
}
/// Back from the TV: goes on here at `at`, or waits there.
pub fn back_from_tv(ui: &AppWindow, id: i64, at: f64, plays: bool) { WAITS.store(!plays, Relaxed); open_as(ui.as_weak(), id, Some(at), ""); }
static WAITS: AtomicBool = AtomicBool::new(false);

/// `from`: go on at this second, for the same video in another size; `why` is shown while it loads.
fn open_as(ui: slint::Weak<AppWindow>, id: i64, from: Option<f64>, why: &str) {
    if crate::cast::on() && !crate::cast::makes_way() { let _ = ui.upgrade_in_event_loop(move |ui| crate::cast::send(&ui, id, from)); return; }
    let waits = WAITS.swap(false, Relaxed);
    crate::music::pause();
    let other = LAST.swap(id, Relaxed) != id;
    let from = match from { Some(at) if !other => Some(going_to(at)), _ => { *LATER.lock() = None; *TARGET.lock() = None; from } };
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let it = engine.app.db.item(id);
    let shared = it.as_ref().is_some_and(|i| i.status != "done" && i.url.starts_with("torrent:"));
    let name = it.map(|i| i.title).unwrap_or_default();
    let why = if !why.is_empty() { why.to_string() } else if shared { "Looking for people who share this…".into() } else { "Loading…".to_string() };
    let turn = next_turn();
    let draws_before = crate::video::DRAWS.load(Relaxed);
    let (ready, wait) = tokio::sync::oneshot::channel::<()>();
    {
        let ui2 = ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let _ready = ready; // (dropped at the end: that's the sign)
            if let Some(ui) = ui2.upgrade() {
                let ps = ui.global::<PlayerState>();
                wall(&ui, crate::youtube::is(id));
                if other {
                    another(&ui);
                    if !ps.get_page() && !(ps.get_open() && ps.get_loading()) { ps.set_title(name.into()); ps.set_subtitle("".into()); }
                }
                appear(&ps);
                ps.set_loading(true);
                ps.set_loading_text(why.into());
                ps.set_error("".into());
                ps.set_loading_slow(false);
                ps.set_elsewhere("".into());
                ps.set_can_sign_in(false);
                ps.set_can_retry(true);
                if from.is_none() { ps.set_position(0.0); ps.set_duration(0.0); }
                ps.set_controls(true);
                if from.is_none() { ps.set_locked(false); ps.set_sheet("".into()); } // (another size of the same video leaves a panel open)
                ps.set_show_next_card(false);
                activity(&ui);
                crate::fit::fresh();
                hide_bars(!ps.get_page());
                AWAKE.store(true, Relaxed);
                crate::jvm::keep_screen_on(true);
            }
        });
    }
    crate::rt().spawn(async move {
        // (first the screen, and the wall: that empties the player, so nothing may be in it yet)
        let _ = tokio::time::timeout(Duration::from_secs(4), wait).await;
        let src = match engine.call("POST", &format!("/api/items/{id}/source"), Some(match PICKED.load(Relaxed) { 0 => serde_json::json!({ "limit": limit() }), q => serde_json::json!({ "quality": q }) })).await {
            Ok(v) => v,
            Err(_) if !is_turn(turn) => return,
            Err(e) => {
                let msg = e.to_string();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { if !(msg.contains("run out") && new_source(&ui, id)) { show_error(&ui, &msg); } } });
                return;
            }
        };
        if !is_turn(turn) { return; }
        let s = |k: &str| src[k].as_str().unwrap_or("").to_string();
        // (which episode it is, is on the line below)
        let title = crate::watch::bare_title(&s("title"), src["season"].as_i64(), src["episode"].as_i64());
        let sub = match (src["season"].as_i64(), src["episode"].as_i64()) {
            (Some(se), Some(ep)) => format!("{} · S{se} E{ep}", s("show")),
            _ => s("show"),
        };
        let sub = if sub == title { String::new() } else { sub }; // (a movie: its name once)
        let next = src["next"]["id"].as_i64().map(|n| {
            let t = src["next"]["title"].as_str().unwrap_or("").to_string();
            (n, t)
        });
        let now = Now {
            id,
            start: from.or(src["start"].as_f64()).unwrap_or(0.0),
            subs: subs::list(&src["subs"]),
            sub_on: s("sub_on"),
            late: src["sub_late"].as_f64().unwrap_or(0.0),
            sound: src["audio"] == true,
            caps: src["captions"].as_array().into_iter().flatten().map(|c| { let g = |k: &str| c[k].as_str().unwrap_or("").to_string(); (g("key"), g("lang"), g("from"), c["auto"] == true) }).collect(),
            cap: String::new(),
            next: next.clone(),
            loaded: false,
            skip: src["skip"].as_array().into_iter().flatten().filter_map(|x| Some((x["start"].as_f64()?, x["end"].as_f64()?, x["category"].as_str().unwrap_or("").to_string()))).collect(),
            skipped: vec![],
            parts: vec![],
            chapters: vec![],
            sheets: src["sheets"].clone(),
            on_phone: engine.app.db.item(id).is_some_and(|i| i.status == "done" && !i.is_audio),
            how: crate::settings::local()["skip_parts"].as_str().unwrap_or(SKIP[0].0).to_string(),
            youtube: src["youtube"].is_string(),
            video: src["youtube"].as_str().map(String::from),
            sizes: src["sizes"].as_array().into_iter().flatten().map(|s| { let n = |k: &str| s[k].as_u64().unwrap_or(0); (n("h"), n("fps"), n("rate")) }).collect(),
            size: src["height"].as_u64().unwrap_or(0),
            part: s("url").split_once("/torrent/").map(|x| x.1.split('?').next().unwrap_or("").to_string()).unwrap_or_default(),
            torrent: s("url").split_once("/torrent/").and_then(|(_, r)| r.split('/').next()).map(String::from),
        };
        // Only the small file (360p) could be had: said once, so you know why it isn't sharp.
        let small = src["whole"] == true;
        static SAID: AtomicBool = AtomicBool::new(false);
        if small && !SAID.swap(true, Relaxed) { crate::toast(ui.clone(), format!("YouTube only gives {}p on this internet connection right now", now.size)); }
        *HEALTH.lock() = None;
        *NOW.lock() = Some(now.clone());
        { let mut c = CHECK.lock(); c.dark_ticks = 0; c.shot = None; } // keeps `verified` once a picture has shown
        // (a film from a direct link: through Lumen, which takes more lines when one is too slow)
        let url = Some(s("fast")).filter(|u| !u.is_empty()).unwrap_or_else(|| s("url"));
        // Let the picture surface draw once first (see video::DRAWS).
        for _ in 0..40 {
            if crate::video::DRAWS.load(Relaxed) > draws_before { break; }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if !is_turn(turn) { return; }
        if let Some(m) = mpv() {
            let start = LATER.lock().take().unwrap_or(now.start);
            let _ = m.set("start", &if start > 0.0 { format!("{start}") } else { "none".into() });
            // You left while it was being looked up: it waits for you.
            let away = AWAY.load(Relaxed);
            if away { WAS_PLAYING.store(true, Relaxed); }
            let _ = m.set("pause", if away || waits { "yes" } else { "no" });
            // What you put right or chose for one show stays for its next episode, not for something else.
            // (`from`: the same video again, in another size: everything stays)
            if from.is_none() {
                let show = if now.youtube { String::new() } else { s("show") };
                if std::mem::replace(&mut *SHOW.lock(), show.clone()) != show || show.is_empty() {
                    for (k, v) in [("sub-delay", "0"), ("audio-delay", "0"), ("speed", "1")] { let _ = m.set(k, v); }
                    *CHOSEN.lock() = Chosen::default();
                    let ui = ui.clone();
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { ui.global::<PlayerState>().set_speed_label("1×".into()); } });
                }
                // By language, not by number: track 3 of one movie is something else in the next, or isn't there.
                let c = CHOSEN.lock().clone();
                let _ = m.set("alang", &lang_list(&c.audio, "en,ja"));
                let _ = m.set("slang", &lang_list(&c.sub, &engine.app.settings().sub_langs));
                let _ = m.set("aid", "auto");
                // (switched off stays off, until you choose some again)
                let _ = m.set("sid", if crate::settings::local()["subs_off"] == true { "no" } else { "auto" });
            }
            set_night(&m, night_sound());
            // the phone's volume is the volume (swipes change it too); the player itself stays at full, or louder if you want
            menu::settle(&m);
            // YouTube sends picture and sound as two streams
            let _ = m.command(&["change-list", "audio-files", "clr", ""]);
            if let Some(a) = src["audio_url"].as_str().filter(|a| !a.is_empty()) { let _ = m.command(&["change-list", "audio-files", "append", a]); }
            // Nothing for a minute is normal while people who share a movie are being found; the screen says how
            // it's going. (more than 2147 s is an error for ffmpeg)
            // A movie or show: only the next stretch, not the whole film while you watch.
            let _ = m.set("cache-secs", &if src["film"] == true || now.torrent.is_some() { ahead() } else { 3600 }.to_string());
            let _ = m.set("network-timeout", if now.torrent.is_some() { "1800" } else { "60" });
            // (an add-on's link can come with things its site wants to be told)
            let _ = m.command(&["change-list", "http-header-fields", "clr", ""]);
            for (k, v) in src["headers"].as_object().into_iter().flatten() { if let Some(v) = v.as_str().filter(|_| !k.eq_ignore_ascii_case("user-agent")) { let _ = m.command(&["change-list", "http-header-fields", "append", &format!("{k}: {v}")]); } }
            let agent = src["headers"].as_object().into_iter().flatten().find(|h| h.0.eq_ignore_ascii_case("user-agent")).and_then(|h| h.1.as_str());
            let _ = m.set("user-agent", agent.or(src["user_agent"].as_str()).filter(|u| !u.is_empty()).unwrap_or("Mozilla/5.0 (Linux; Android 14) Lumen"));
            m.command_async(&["loadfile", &url, "replace"]);
        }
        // The parts to skip come on their own: the video doesn't wait for them.
        if let Some(vid) = src["youtube"].as_str().map(String::from) {
            let (engine, ui, dur) = (engine.clone(), ui.clone(), src["duration"].as_f64().unwrap_or(0.0));
            crate::rt().spawn(async move {
                let Ok(v) = engine.call("GET", &format!("/api/yt/sponsor/{vid}"), None).await else { return };
                let skip: Vec<(f64, f64, String)> = v.as_array().into_iter().flatten().filter_map(|x| Some((x["start"].as_f64()?, x["end"].as_f64()?, x["category"].as_str().unwrap_or("").to_string()))).collect();
                if skip.is_empty() || !is_turn(turn) { return; }
                if let Some(n) = NOW.lock().as_mut().filter(|n| n.id == id) { n.skip = skip.clone(); }
                let marks: Vec<f32> = if dur > 0.0 { skip.iter().flat_map(|s| [(s.0 / dur) as f32, (s.1 / dur) as f32]).collect() } else { vec![] };
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { ui.global::<PlayerState>().set_marks(slint::ModelRc::from(std::rc::Rc::new(slint::VecModel::from(marks)))); } });
            });
        }
        let marks: Vec<f32> = {
            let d = src["duration"].as_f64().unwrap_or(0.0);
            if d > 0.0 { now.skip.iter().flat_map(|s| [(s.0 / d) as f32, (s.1 / d) as f32]).collect() } else { vec![] }
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                let ps = ui.global::<PlayerState>();
                if !title.is_empty() { ps.set_title(title.into()); } // (a video opened from a link: its page knows the title)
                ps.set_subtitle(sub.into());
                ps.set_quality_label(if now.sizes.len() > 1 || small { format!("{}p", now.size).into() } else { "".into() });
                ps.set_marks(slint::ModelRc::from(std::rc::Rc::new(slint::VecModel::from(marks))));
                if !ps.get_page() || next.is_some() {
                    ps.set_has_next(next.is_some());
                    ps.set_next_title(next.map(|n| n.1).unwrap_or_default().into());
                }
                menu::around(ui.as_weak(), id, turn);
                start_polling(&ui);
                activity(&ui);
            }
        });
    });
}

/// The sound and subtitles you chose for what's playing, by language.
#[derive(Clone, Default)]
struct Chosen { audio: String, sub: String }
static CHOSEN: Mutex<Chosen> = Mutex::new(Chosen { audio: String::new(), sub: String::new() });
fn track_lang(m: &Mpv, kind: &str, id: i32) -> String {
    let list: serde_json::Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    list.as_array().into_iter().flatten().find(|t| t["type"] == kind && t["id"].as_i64() == Some(id as i64)).and_then(|t| t["lang"].as_str()).unwrap_or("").to_string()
}
/// The file a subtitle comes from, "" for one inside the video.
fn track_file(m: &Mpv, id: i32) -> String {
    let list: serde_json::Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    list.as_array().into_iter().flatten().find(|t| t["type"] == "sub" && t["id"].as_i64() == Some(id as i64)).and_then(|t| t["external-filename"].as_str()).unwrap_or("").to_string()
}
/// Languages in order, each in all the ways files write it: "en" → "en,eng".
fn lang_list(first: &str, then: &str) -> String {
    let mut out: Vec<String> = vec![];
    for l in first.split(',').chain(then.split(',')).map(|l| l.trim().trim_end_matches(".*").to_lowercase()).filter(|l| !l.is_empty()) {
        let all = lumen::subs::LANGS.iter().find(|x| x.0 == l || x.1.split(' ').any(|y| y == l)).map(|x| format!("{},{}", x.0, x.1.replace(' ', ","))).unwrap_or(l);
        for x in all.split(',') { if !out.iter().any(|o| o == x) { out.push(x.to_string()); } }
    }
    out.join(",")
}

/// Reads mpv's events (file loaded, ended, errors) on a thread of its own.
/// The file is open: its own chapters, and where the intro and the ending are (asked for by the title's number).
/// Many movies have chapters that are called "00:12:30.000", or nothing at all: that's no name.
pub fn chapter_name(title: &str, i: usize) -> String {
    let t = title.trim();
    if t.chars().any(|c| !c.is_ascii_digit() && !matches!(c, ':' | '.' | ',' | ' ' | '-')) { t.to_string() } else { format!("Chapter {}", i + 1) }
}

fn look_for_parts(ui: slint::Weak<AppWindow>, m: Arc<Mpv>) {
    let Some((id, video)) = NOW.lock().as_ref().map(|n| (n.id, n.video.clone())) else { return };
    if let Some(v) = video { let ch = { let p = PAGE.lock(); if p.0 == v { p.1.clone() } else { vec![] } }; chapters(&ui, id, ch); return; }
    let list: serde_json::Value = m.get_string("chapter-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let dur = m.get_f64("duration").unwrap_or(0.0);
    let ch: Vec<(f64, String)> = list.as_array().into_iter().flatten().enumerate().filter_map(|(i, c)| Some((c["time"].as_f64()?, chapter_name(c["title"].as_str().unwrap_or(""), i)))).collect();
    let named = parts_in(&ch, dur);
    if let Some(n) = NOW.lock().as_mut().filter(|n| n.id == id) { n.parts = named.clone(); }
    chapters(&ui, id, ch);
    if crate::settings::local()["skip_parts"] == SKIP[2].0 { return; }
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    crate::rt().spawn(async move {
        let Ok(v) = engine.call("GET", &format!("/api/items/{id}/parts?dur={dur:.3}"), None).await else { return };
        let mut l: Vec<(f64, f64, String)> = v.as_array().into_iter().flatten().filter_map(|p| Some((p["start"].as_f64()?, p["end"].as_f64()?, p["kind"].as_str()?.to_string()))).collect();
        // (the file's own chapters know it best)
        l.retain(|p| !named.iter().any(|x| x.2 == p.2));
        if let Some(n) = NOW.lock().as_mut().filter(|n| n.id == id) { n.parts.extend(l); }
    });
}
/// "Opening", "Intro", "ED"… among the names of the chapters.
fn parts_in(ch: &[(f64, String)], dur: f64) -> Vec<(f64, f64, String)> {
    ch.iter().enumerate().filter_map(|(i, (at, name))| {
        let n = name.trim().to_lowercase();
        let word = |w: &str| n.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
        let kind = if ["opening", "intro", "op", "introduction"].iter().any(|w| word(w)) { "intro" } else if ["ending", "credits", "outro", "ed"].iter().any(|w| word(w)) { "ending" } else if word("recap") { "recap" } else if word("preview") { "preview" } else { return None };
        let end = ch.get(i + 1).map(|c| c.0).unwrap_or(dur);
        (end - at >= 10.0 && end - at <= 400.0).then(|| (*at, end, kind.to_string()))
    }).collect()
}
/// Shows the chapters on the bar. One alone, or hundreds, say nothing.
fn chapters(ui: &slint::Weak<AppWindow>, id: i64, ch: Vec<(f64, String)>) {
    let ch = if (2..=100).contains(&ch.len()) { ch } else { vec![] };
    let Some(()) = NOW.lock().as_mut().filter(|n| n.id == id).map(|n| n.chapters = ch.clone()) else { return };
    let _ = ui.upgrade_in_event_loop(move |ui| { let ps = ui.global::<PlayerState>(); ps.set_has_chapters(!ch.is_empty()); whole_bar(&ps); });
}
/// The chapters of a YouTube video come with its page.
pub fn youtube_chapters(ui: &AppWindow, video: &str, v: &serde_json::Value) {
    let mut ch: Vec<(f64, String)> = v.as_array().into_iter().flatten().filter_map(|c| Some((c["start"].as_f64()?, c["title"].as_str().unwrap_or("").to_string()))).collect();
    ch.dedup_by(|b, a| b.0 <= a.0);
    *PAGE.lock() = (video.to_string(), ch.clone());
    // (the page can be there before the video, or after it)
    let id = NOW.lock().as_ref().filter(|n| n.video.as_deref() == Some(video)).map(|n| n.id);
    if let Some(id) = id { chapters(&ui.as_weak(), id, ch); }
}
static PAGE: Mutex<(String, Vec<(f64, String)>)> = Mutex::new((String::new(), Vec::new()));
pub const SKIP: [(&str, &str); 3] = [("button", "With a button"), ("auto", "By itself"), ("off", "Never")];
fn skip_words(kind: &str) -> &'static str { match kind { "intro" => "Skip intro", "recap" => "Skip recap", "preview" => "Skip preview", _ => "Skip ending" } }

fn events_thread(ui: slint::Weak<AppWindow>, m: Arc<Mpv>) {
    std::thread::Builder::new().name("mpv-events".into()).spawn(move || loop {
        let Some(ev) = m.next_event(1.0) else { continue };
        match ev {
            Event::Shutdown => break,
            Event::FileLoaded => {
                let list: serde_json::Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
                let sound = !list.as_array().into_iter().flatten().any(|t| t["type"] == "video");
                let _ = ui.upgrade_in_event_loop(move |ui| ui.global::<PlayerState>().set_only_sound(sound));
                let _ = m.set("start", "none");
                crate::ears::loaded(ui.clone());
                look_for_parts(ui.clone(), m.clone());
                subs::loaded(ui.clone(), m.clone());
                let caps = NOW.lock().as_mut().map(|n| { n.loaded = true; n.cap.clear(); n.caps.clone() }).unwrap_or_default();
                let later = LATER.lock().take();
                if let Some(t) = later { jump_to(t); }
                // The language you last chose for YouTube stays on.
                let want = crate::settings::local()["yt_subs"].as_str().unwrap_or("").to_string();
                if !want.is_empty() { if let Some(c) = caps.iter().find(|c| lang_name(&c.1) == lang_name(&want)) { caption(ui.clone(), c.0.clone(), true); } }
            }
            Event::PlaybackRestart => {
                { let mut c = CHECK.lock(); c.dark_ticks = 0; c.shot = None; }
                let s = |k: &str| m.get_string(k).unwrap_or_default();
                eprintln!("player: playing at {:.1} s, picture by {}, sound through {}", m.get_f64("time-pos").unwrap_or(0.0), s("hwdec-current"), s("current-ao"));
                let ui = ui.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { ui.global::<PlayerState>().set_loading(false); } });
            }
            Event::EndFile { reason, error } => {
                let ui = ui.clone();
                if reason == 4 {
                    let msg = error.unwrap_or_else(|| "this video couldn't be played".into());
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = ui.upgrade() else { return };
                        let Some((id, youtube, loaded)) = NOW.lock().as_ref().map(|n| (n.id, n.youtube, n.loaded)) else { return show_error(&ui, &plainly(&msg)) };
                        // A file on the phone: the internet has nothing to do with it.
                        if let Some(it) = crate::ENGINE.get().and_then(|e| e.app.db.item(id)).filter(|i| i.status == "done" && !youtube) {
                            let own = it.url.starts_with("file:") || it.preset == "file";
                            return show_error(&ui, if own { "this file is damaged, or it isn't a video or a song." } else { "the download is damaged. Delete it and download it again." });
                        }
                        // YouTube's links sometimes stop working: get new ones and go on, once, without bothering you.
                        if let Some(v) = youtube_id(id).filter(|_| youtube && AGAIN.swap(id, Relaxed) != id) {
                            lumen::yt::forget(&v);
                            let at = ui.global::<PlayerState>().get_position() as f64;
                            return open_as(ui.as_weak(), id, (loaded && at > 1.0).then_some(at), "Asking YouTube again…");
                        }
                        if !youtube && new_source(&ui, id) { return; }
                        show_error(&ui, &if youtube { "YouTube didn't hand it over.".to_string() } else { plainly(&msg) });
                    });
                }
            }
            Event::Other | Event::StartFile | Event::Changed { .. } => {}
        }
    }).ok();
}

/// Every 250 ms while the player is open: position, length, buffering, paused, end of file.
fn start_polling(ui: &AppWindow) {
    let t = slint::Timer::default();
    let w = ui.as_weak();
    let mut last_save = Instant::now();
    let mut reached = 0.0; // (at the very end mpv doesn't always say where it is)
    t.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
        let (Some(ui), Some(m)) = (w.upgrade(), mpv()) else { return };
        let ps = ui.global::<PlayerState>();
        let small = ps.get_small();
        if !ps.get_open() && !small { return; }
        let pos = m.get_f64("time-pos").unwrap_or(0.0);
        let dur = m.get_f64("duration").unwrap_or(0.0);
        let paused = m.get_flag("pause").unwrap_or(false);
        let caching = m.get_flag("paused-for-cache").unwrap_or(false) || m.get_flag("seeking").unwrap_or(false);
        let loaded = NOW.lock().as_ref().is_some_and(|n| n.loaded);
        if std::env::var("LUMEN_VIDEO_DEBUG").is_ok() {
            eprintln!("mpv: pos {pos:.1} drops {:?}/{:?} delayed {:?} vo-configured {:?} vf-fps {:?} draws {}",
                m.get_f64("frame-drop-count"), m.get_f64("decoder-frame-drop-count"), m.get_f64("vo-delayed-frame-count"),
                m.get_flag("vo-configured"), m.get_f64("estimated-vf-fps"), crate::video::DRAWS.load(Relaxed));
        }
        // (no finger that's sliding: then there's no small picture either, whatever became of the touch)
        let sliding = ps.get_bar_held() || TOUCH.with(|t| t.borrow().mode) == Mode::Seek;
        if ps.get_seek_preview() >= 0.0 && !sliding { ps.set_seek_preview(-1.0); }
        if ps.get_seek_preview() < 0.0 && !sliding { ps.set_position(pos as f32); }
        ps.set_duration(dur as f32);
        ps.set_paused(paused);
        if small { let c = ui.global::<crate::YtWatch>().get_channel(); if !c.is_empty() && ps.get_subtitle() != c { ps.set_subtitle(c); } }
        ps.set_buffered(m.get_f64("demuxer-cache-duration").unwrap_or(0.0) as f32);
        ps.set_loading(!loaded || caching);
        if ps.get_loading() { say_progress(&ps); }
        parts_here(&ps);
        if loaded && dur > 300.0 && dur - pos < 240.0 && menu::card() { menu::prepare_next(); }
        ps.set_show_next_card(dur > 60.0 && dur - pos < 30.0 && menu::card());
        ps.set_next_in((dur - pos).max(0.0).ceil() as i32);
        menu::nap(&ui, &m);
        in_small_window(&ui);
        { static BEAT: AtomicU8 = AtomicU8::new(0); if BEAT.fetch_add(1, Relaxed) % 4 == 0 { menu::tick(&ui); } }
        if ps.get_controls() || !ps.get_sheet().is_empty() { around_the_edges(&ui, m.get_f64("speed").unwrap_or(1.0), pos, dur); }
        if loaded { keep_manners(&ui, &m, paused, caching); }
        if loaded { revive_picture(&ui, &m); }
        if loaded && !paused && !caching && pos > 1.0 && !small { check_picture(&m); }
        keep_moving(&ui, &m, loaded && !paused && !caching && !AWAY.load(Relaxed), pos, dur);
        if paused { *HEALTH.lock() = None; } else { keep_up(&ui, &m, loaded, pos); }
        // Hide the controls 3 s after the last touch while playing (never while loading).
        if ps.get_controls() && !paused && !ps.get_loading() && ps.get_sheet().is_empty() && ps.get_seek_preview() < 0.0 {
            let idle = TOUCH.with(|t| t.borrow().last_activity.map(|a| a.elapsed()).unwrap_or_default());
            if idle > Duration::from_secs(3) { ps.set_controls(false); }
        }
        if last_save.elapsed() > Duration::from_secs(10) && loaded {
            last_save = Instant::now();
            save_progress(pos, dur);
        }
        // Turning the phone: sideways on a watch page → full screen; upright again → back to the page.
        {
            let size = ui.window().size();
            let landscape = size.width > size.height;
            let last = LAST_SIZE.with(|l| l.replace((size.width, size.height)));
            if last != (size.width, size.height) && !small {
                if ps.get_page() && landscape { ps.set_as_page(false); ps.set_as_can_shrink(true); }
                else if !ps.get_page() && ps.get_can_shrink() && !landscape && last.0 > last.1 { ps.set_as_page(true); ps.set_as_can_shrink(false); }
            }
        }
        layout(&ui); // (its size is only known once it plays)
        // SponsorBlock: jump over sponsors, self-promotion, reminders to subscribe…
        let clipping = ui.global::<crate::ClipState>().get_open();
        if loaded && !paused && !clipping {
            let hit = NOW.lock().as_mut().and_then(|n| {
                let i = n.skip.iter().position(|s| pos >= s.0 && pos < s.1 - 0.5 && s.1 - s.0 > 1.0)?;
                if n.skipped.contains(&i) && pos > n.skip[i].0 + 1.5 { return None; }
                if !n.skipped.contains(&i) { n.skipped.push(i); }
                Some(n.skip[i].clone())
            });
            if let Some((_, end, cat)) = hit {
                jumped();
                jump_to(end);
                let what = match cat.as_str() { "sponsor" => "sponsor", "selfpromo" => "self-promotion", "interaction" => "subscribe reminder", "intro" => "intro", "outro" => "end cards", "preview" => "preview", "music_offtopic" => "non-music part", "filler" => "filler", _ => "segment" };
                flash(&ui, &format!("Skipped {what}"), "skip");
                let n = NOW.lock().as_ref().map(|n| n.skipped.len()).unwrap_or(0);
                ui.global::<crate::YtWatch>().set_skipped(n as i32);
            }
        }
        // Subtitles go up for as long as the bar with the time lies over them.
        {
            static UP: AtomicU8 = AtomicU8::new(100);
            let size = ui.window().size();
            let wide = size.width > size.height;
            let bar = ps.get_controls() && !ps.get_locked() && ps.get_sheet().is_empty();
            let to = if ps.get_sync() { 100 } else if bar && ps.get_page() { 80 } else if bar && wide { 72 } else { 100 - menu::raised() } - if ps.get_page() { 0 } else { crate::fit::lift(&m) };
            if UP.swap(to, Relaxed) != to { let _ = m.set("sub-pos", &to.to_string()); }
            // While sliding, the little picture is where they are.
            static AWAY_NOW: AtomicBool = AtomicBool::new(false);
            let sliding = small || ps.get_seek_preview() >= 0.0 && ps.get_has_peek(); // (small: too small to read)
            if AWAY_NOW.swap(sliding, Relaxed) != sliding { let _ = m.set("sub-visibility", if sliding { "no" } else { "yes" }); }
        }
        // Where the chapters begin on the bar (the length has to be known for that).
        if dur > 0.0 && ps.get_has_chapters() && ps.get_pieces().row_count() == 1 {
            let mut at: Vec<f32> = NOW.lock().as_ref().map(|n| n.chapters.iter().map(|c| (c.0 / dur) as f32).filter(|f| *f > 0.004 && *f < 0.996).collect()).unwrap_or_default();
            at.dedup_by(|b, a| *b - *a < 0.004);
            if at.is_empty() { ps.set_has_chapters(false); }
            let ends = at.iter().copied().chain([1.0]);
            ps.set_pieces(model([0.0].into_iter().chain(at.iter().copied()).zip(ends).map(|(a, b)| crate::Piece { a, b }).collect::<Vec<_>>()));
        }
        // The intro, a recap, the ending.
        if loaded {
            let (part, next, name) = NOW.lock().as_ref().map(|n| {
                let i = n.parts.iter().position(|p| pos >= p.0 && pos < p.1 - 1.5);
                let at = if ps.get_seek_preview() >= 0.0 { ps.get_seek_preview() as f64 } else { pos };
                (i.map(|i| (i, n.parts[i].clone())), n.next.is_some(), n.chapters.iter().rev().find(|c| c.0 <= at + 0.05).map(|c| c.1.clone()).unwrap_or_default())
            }).unwrap_or_default();
            if ps.get_chapter() != name.as_str() { ps.set_chapter(name.into()); }
            let how = NOW.lock().as_ref().map(|n| n.how.clone()).unwrap_or_default();
            // The ending with a next episode: its own card says so (the last 30 s), and "By itself" goes on to it.
            let last = |p: &(f64, f64, String)| p.2 == "ending" && next && dur - p.1 < 20.0;
            let label = match &part { Some((_, p)) if how != "off" => if last(p) { "Next episode" } else { skip_words(&p.2) }, _ => "" };
            if ps.get_skip_label() != label { ps.set_skip_label(label.into()); ps.set_skip_fresh(true); }
            if let Some((_, p)) = &part { if pos > p.0 + 10.0 { ps.set_skip_fresh(false); } }
            if let Some((i, p)) = part.filter(|_| how == "auto" && !paused && !clipping) {
                let new = NOW.lock().as_mut().is_some_and(|n| { let k = 10_000 + i; let new = !n.skipped.contains(&k); if new { n.skipped.push(k); } new });
                if new && pos < p.0 + 3.0 { skip_part(&ui, &p, last(&p)); }
            }
        }
        if let Some(p) = m.get_f64("time-pos") { reached = p; }
        let mut end = loaded && m.get_flag("eof-reached").unwrap_or(false);
        if !end && ps.get_ended() { ps.set_ended(false); }
        if end && !ps.get_ended() && broke_off(&ui, &m, reached, dur) { end = false; }
        if end && !ps.get_ended() {
            let (next, youtube) = NOW.lock().as_ref().map(|n| (n.next.clone(), n.youtube)).unwrap_or_default();
            save_progress(dur, dur);
            let last = menu::last_one();
            let on = menu::goes_on(youtube);
            // Not the next one by itself: it waits here, with a button to see it again.
            let wait = || { let _ = m.set("pause", "yes"); ps.set_ended(true); ps.set_controls(true); true };
            let waits = match next {
                _ if last => wait(),
                Some((n, _)) if on => { open(ui.as_weak(), n); false }
                None if on && youtube && crate::youtube::play_next(&ui, false) => false,
                None if on && !youtube && menu::go(&ui, 1) => false,
                None if !youtube && !ps.get_has_next() => { close(&ui); false }
                _ => wait(),
            };
            // (asked for once: finding the next one can take seconds, and this comes by four times a second)
            if !waits { if let Some(n) = NOW.lock().as_mut() { n.loaded = false; } }
        }
    });
    POLL.with(|p| *p.borrow_mut() = Some(t));
}

/// It stops long before its end: the connection broke off, or a part of the file is missing. That's not "watched", and no
/// reason to go to the next one. A stream is asked for again from there; a file says what's wrong. True: taken care of.
fn broke_off(ui: &AppWindow, m: &Mpv, at: f64, dur: f64) -> bool {
    static BROKE: Mutex<(i64, f64)> = Mutex::new((0, 0.0));
    if !too_early(at, dur) { return false; }
    let Some(id) = NOW.lock().as_ref().map(|n| n.id) else { return false };
    let on_phone = crate::ENGINE.get().and_then(|e| e.app.db.item(id)).is_some_and(|i| i.status == "done");
    let again = { let mut b = BROKE.lock(); let again = b.0 == id && (at - b.1).abs() < 5.0; *b = (id, at); again };
    save_progress(at, dur);
    eprintln!("player: broke off at {at:.1} of {dur:.1} s{}", if again { ", again" } else { "" });
    if !on_phone && !again { open_as(ui.as_weak(), id, Some(at), "The connection broke off. Going on…"); return true; }
    // (a length that was only guessed: then this is just its end)
    if at > dur * 0.9 { return false; }
    if let Some(n) = NOW.lock().as_mut() { n.loaded = false; }
    let _ = m.set("pause", "yes");
    show_error(ui, &format!("it stops at {}, and it should last {}. {}", fmt(at), fmt(dur), if on_phone { "The rest of the file is missing." } else { "The rest doesn't come in." }));
    true
}
pub fn too_early(at: f64, dur: f64) -> bool { dur > 30.0 && at < dur - 15.0 && at < dur * 0.97 }

fn skip_part(ui: &AppWindow, p: &(f64, f64, String), to_next: bool) {
    let next = NOW.lock().as_ref().and_then(|n| n.next.clone());
    if let (true, Some((n, _)), Some(m)) = (to_next, next, mpv()) {
        let dur = m.get_f64("duration").unwrap_or(0.0);
        save_progress(dur, dur);
        open(ui.as_weak(), n);
        return;
    }
    jumped();
    jump_to(p.1);
    flash(ui, match p.2.as_str() { "intro" => "Intro skipped", "recap" => "Recap skipped", "preview" => "Preview skipped", _ => "Ending skipped" }, "skip");
}

/// While a movie is loading: from how many people, and how fast.
fn say_progress(ps: &PlayerState) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    { let mut l = LAST.lock(); if l.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) { return; } *l = Some(Instant::now()); }
    let Some(hash) = NOW.lock().as_ref().and_then(|n| n.torrent.clone()) else { return };
    let Some(e) = crate::ENGINE.get() else { return };
    let Some((text, speed)) = lumen::torrent::waiting_for(&e.app, &hash) else { return };
    ps.set_loading_text(text.into());
    // Half a minute with (almost) nothing coming in: hardly anyone shares this one. Say so, with a way out.
    static WAIT: Mutex<Option<(String, Instant, Instant)>> = Mutex::new(None); // (which one, since when, last looked)
    let now = Instant::now();
    let mut w = WAIT.lock();
    let since = w.as_ref().filter(|w| w.0 == hash && speed <= 0.15 && w.2.elapsed() < Duration::from_secs(5)).map_or(now, |w| w.1);
    *w = Some((hash, since, now));
    ps.set_loading_slow(since.elapsed() > Duration::from_secs(30));
}

/// mpv's words for what went wrong, in ours.
pub fn plainly(msg: &str) -> String {
    let m = msg.trim_start_matches("mpv: ");
    match m {
        "loading failed" => "it couldn't be opened. The connection may have been lost.".into(),
        "unrecognized file format" => "what came in isn't a video or a song.".into(),
        "no audio or video data played" => "there's no picture or sound in it.".into(),
        _ => m.to_string(),
    }
}

/// How much video to keep in memory: a phone with little memory would close other apps (or Lumen) for it.
fn memory() -> (&'static str, &'static str) {
    let kb = crate::memory_kb();
    if kb < 3_600_000 { ("48MiB", "16MiB") } else if kb < 6_200_000 { ("80MiB", "32MiB") } else { ("150MiB", "50MiB") }
}

/// YouTube, unless you picked a size: goes to a smaller one when the connection or the phone can't keep up.
fn keep_up(ui: &AppWindow, m: &Mpv, loaded: bool, pos: f64) {
    if PICKED.load(Relaxed) != 0 { return; }
    let Some((id, size, sizes)) = NOW.lock().as_ref().filter(|n| n.sizes.len() > 1).map(|n| (n.id, n.size, n.sizes.clone())) else { return };
    let dropped = || m.get_f64("frame-drop-count").unwrap_or(0.0) + m.get_f64("decoder-frame-drop-count").unwrap_or(0.0);
    let draws = crate::video::DRAWS.load(Relaxed);
    let mut lock = HEALTH.lock();
    let h = lock.get_or_insert_with(|| Health { stalled: Duration::ZERO, at: Instant::now(), pos: -1.0, window: Instant::now(), dropped: 0.0, draws, bad: 0 });
    let passed = h.at.elapsed().min(Duration::from_secs(1));
    h.at = Instant::now();
    // The connection: the video stood still for 9 s at the start, or 4 s in between.
    let jumped = JUMPED.lock().is_some_and(|t| t.elapsed() < Duration::from_secs(8));
    if (pos - h.pos).abs() < 0.001 && !jumped { h.stalled += passed; }
    h.pos = pos;
    let speed = lumen::yt::device::speed() as f64;
    // Measured already, and it can't be enough for this size: no need to wait and see.
    let too_big = speed > 0.0 && sizes.iter().any(|s| s.0 == size && s.2 as f64 * 1.05 > speed);
    let slow = h.stalled > match (loaded && pos > 0.5, too_big) { (true, false) => Duration::from_secs(4), (false, false) => Duration::from_secs(9), _ => Duration::from_millis(1500) };
    // The phone: a quarter of the pictures skipped, twice in a row (while the app is on screen, at normal speed).
    if h.window.elapsed() > Duration::from_secs(6) {
        let fps = m.get_f64("container-fps").filter(|f| *f > 1.0).unwrap_or(30.0);
        let (now, secs) = (dropped(), h.window.elapsed().as_secs_f64());
        let watching = loaded && !jumped && draws > h.draws + 5 && m.get_f64("speed").is_some_and(|s| s <= 1.01);
        h.bad = if watching && now - h.dropped > fps * secs * 0.25 { h.bad + 1 } else { 0 };
        (h.dropped, h.draws, h.window) = (now, draws, Instant::now());
    }
    let weak = h.bad >= 2;
    // (a smaller size doesn't help when nothing comes in at all; it goes on when the connection is back)
    if lumen::yt::device::gone() { h.stalled = Duration::ZERO; return; }
    if !slow && !weak { return; }
    // Far more comes through than this size needs: it's waiting for an answer, and a smaller size would have to wait as long.
    if !weak && sizes.iter().any(|s| s.0 == size && s.2 as f64 * 2.5 < speed) { h.stalled = Duration::ZERO; return; }
    let smaller: Vec<_> = sizes.iter().filter(|s| s.0 < size && s.0 >= if weak { 480 } else { 240 }).collect();
    let next = if slow { smaller.iter().find(|s| s.2 as f64 * 1.35 < speed).or(if speed > 0.0 { smaller.last() } else { smaller.first() }) } else { smaller.first() };
    h.stalled = Duration::ZERO;
    h.bad = 0;
    let Some(next) = next.map(|s| s.0) else { return };
    drop(lock);
    eprintln!("player: {size}p → {next}p ({}, {:.1} Mbit/s)", if slow { "slow connection" } else { "the phone skips pictures" }, speed / 1e6);
    if weak { lumen::yt::device::set_smooth(next); } else { *LIMIT.lock() = Some((next, Instant::now())); }
    let from = if loaded { Some(pos) } else { NOW.lock().as_ref().map(|n| n.start) };
    open_as(ui.as_weak(), id, from, &if slow { format!("Slow connection: {next}p") } else { format!("Smoother in {next}p") });
}

/// Makes sure the picture really shows. Some graphics drivers draw mpv's full-quality pipeline as
/// black; when the screen stays black while the decoded video is not, mpv is switched to its
/// simpler drawing mode (no HDR tone mapping or fancy scaling, but a picture).
fn check_picture(m: &Mpv) {
    let mut c = CHECK.lock();
    if c.verified { return; }
    if m.get_string("vid").is_none_or(|v| v == "no") { return; } // sound only
    if crate::video::BRIGHTEST.load(Relaxed) > 12 { c.verified = true; return; }
    c.dark_ticks += 1;
    // Directly decoded pictures can't be looked at here. Nothing to see for 8 seconds: back to the usual way.
    if c.dark_ticks > 32 && m.get_string("hwdec-current").as_deref() == Some("mediacodec") {
        eprintln!("player: no picture with direct decoding — back to the standard way");
        let _ = m.set("hwdec", DECODING[0].0);
        c.dark_ticks = 0; c.shot = None;
        return;
    }
    if let Some(shot) = c.shot.clone() {
        // The decoded frame we saved a moment ago: is it dark too (a dark scene), or not (drawing failed)?
        if let Ok(img) = image::open(&shot) {
            let _ = std::fs::remove_file(&shot);
            c.shot = None;
            let bright = img.to_rgb8().pixels().step_by(97).any(|p| p.0.iter().any(|v| *v > 40));
            if bright {
                eprintln!("player: picture didn't show — switching mpv to its simple drawing mode");
                let _ = m.set("gpu-dumb-mode", "yes");
                c.verified = true;
            } else {
                c.dark_ticks = 0; // a dark scene: look again later
            }
        }
        return;
    }
    if c.dark_ticks >= 8 {
        let path = std::env::temp_dir().join(format!("lumen-check-{}.png", std::process::id()));
        m.command_async(&["screenshot-to-file", &path.to_string_lossy(), "video"]);
        c.shot = Some(path);
    }
}

fn save_progress(pos: f64, dur: f64) {
    let (Some(engine), Some(id)) = (crate::ENGINE.get().cloned(), NOW.lock().as_ref().map(|n| n.id)) else { return };
    if dur <= 0.0 { return; }
    // (From which point it counts as watched: Settings → Playback, src/api.rs.)
    crate::rt().spawn(async move {
        let _ = engine.call("POST", &format!("/api/items/{id}/progress"), Some(serde_json::json!({ "position": pos, "duration": dur }))).await;
    });
}

/// Back from the player: full screen → the watch page; otherwise close it.
pub fn back(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    if menu::back(ui) { return; }
    if ps.get_page() && ui.global::<crate::YtWatch>().get_comments_open() { ui.global::<crate::YtWatch>().set_comments_open(false); return; }
    if ps.get_sync() { ps.set_sync(false); return; }
    if ui.global::<crate::ClipState>().get_open() { crate::clip::shut(ui, true); return; }
    if ps.get_can_shrink() && !ps.get_page() { shrink(ui); return; }
    if ps.get_page() { return make_small(ui); }
    close(ui);
}

/// From full screen back to the watch page (portrait, bars shown).
fn shrink(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    ps.set_as_page(true);
    ps.set_as_can_shrink(false);
    crate::jvm::orientation("portrait");
    layout(ui);
    // let the phone turn freely again once it's upright
    slint::Timer::single_shot(Duration::from_secs(2), || crate::jvm::orientation("unspecified"));
}

/// The picture in its place (`fit.rs`), and the phone's bar at the top: never over a video that fills the screen. A swipe
/// from the edge still shows it for a moment, that's the phone's own.
pub fn layout(ui: &AppWindow) {
    if let Some(m) = mpv() { crate::fit::apply(ui, &m); }
    let ps = ui.global::<PlayerState>();
    if ps.get_open() { hide_bars(!ps.get_page()); }
}
/// 0 = shown, 1 = hidden, 2 = nobody told Android anything yet.
static BARS_HIDDEN: AtomicU8 = AtomicU8::new(2);
fn hide_bars(on: bool) { if BARS_HIDDEN.swap(on as u8, Relaxed) != on as u8 { crate::jvm::immersive(on); } }

/// The library item playing now.
pub fn current_item() -> Option<i64> { NOW.lock().as_ref().map(|n| n.id) }
/// Where the video is now (seconds).
pub fn position() -> f64 { mpv().and_then(|m| m.get_f64("time-pos")).unwrap_or(0.0) }

pub fn close(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    if !ps.get_open() && !ps.get_small() { return; }
    STAYS.store(false, Relaxed);
    ps.set_as_small(false);
    next_turn();
    if let Some(m) = mpv().filter(|_| NOW.lock().is_some()) {
        let (pos, dur) = (m.get_f64("time-pos").unwrap_or(0.0), m.get_f64("duration").unwrap_or(0.0));
        if NOW.lock().as_ref().is_some_and(|n| n.loaded) { save_progress(pos, dur); }
        let _ = m.command(&["stop"]);
    }
    *NOW.lock() = None;
    POLL.with(|p| *p.borrow_mut() = None);
    // the phone's own brightness again
    if BRIGHTNESS.with(|b| *b.borrow()) >= 0.0 { crate::jvm::set_brightness(-1.0); BRIGHTNESS.with(|b| *b.borrow_mut() = -1.0); }
    ps.set_open(false);
    ps.set_sheet("".into());
    ps.set_as_page(false);
    ps.set_as_can_shrink(false);
    ps.set_marks(Default::default());
    whole_bar(&ps);
    menu::forget();
    ps.set_has_chapters(false);
    forget_peeks(ui);
    ps.set_chapter("".into());
    ps.set_skip_label("".into());
    ps.set_sync(false);
    crate::clip::shut(ui, false);
    layout(ui);
    // (on the TV it goes on, and so does what comes after it)
    if !crate::cast::video_on() { crate::youtube::closed(); }
    hide_bars(false);
    crate::jvm::keep_screen_on(false);
    TOLD.store(0, Relaxed);
    WAITING.store(false, Relaxed);
    crate::jvm::watching_done();
    crate::jvm::small_window(false, (0, 0));
    crate::jvm::orientation("unspecified");
    crate::watch::refresh(ui.as_weak());
}

fn activity(ui: &AppWindow) {
    TOUCH.with(|t| t.borrow_mut().last_activity = Some(Instant::now()));
    let _ = ui;
}

fn fmt(t: f64) -> String { crate::fmt_duration(t.max(0.0)) }

/// Everything needed to tell what's wrong when something is, on one screenshot.
fn info(m: &Mpv) -> Vec<Track> {
    let s = |k: &str| m.get_string(k).unwrap_or_default();
    let n = |k: &str| m.get_f64(k).unwrap_or(0.0);
    let now = NOW.lock().clone();
    let mut rows: Vec<(&str, String)> = vec![];
    let hdr = match s("video-params/gamma").as_str() { "pq" => " · HDR", "hlg" => " · HDR (HLG)", _ => "" };
    let bits = if ["pixelformat", "hw-pixelformat"].iter().any(|k| s(&format!("video-params/{k}")).contains("10")) { " · 10-bit" } else { "" };
    rows.push(("Picture", if matches!(s("vid").as_str(), "no" | "") { "off".into() } else { format!("{} · {:.0}×{:.0} · {:.0} fps{hdr}{bits}", s("video-format"), n("width"), n("height"), n("container-fps")) }));
    rows.push(("Decoded by", match s("hwdec-current").as_str() { "" | "no" => "the processor".into(), h => format!("the video chip ({h})") }));
    rows.push(("Drawing", format!("{} of {} drawn, {:.0} skipped, brightest {}{}", crate::video::DRAWS.load(Relaxed), crate::video::NEW.load(Relaxed), n("frame-drop-count") + n("decoder-frame-drop-count"), crate::video::BRIGHTEST.load(Relaxed), if s("gpu-dumb-mode") == "yes" { ", simple mode" } else { "" }) + &match HELPED.load(Relaxed) { 0 => String::new(), n => format!(", set going again {n}×") }));
    rows.push(("Sound", if matches!(s("aid").as_str(), "no" | "") { "off".into() } else { format!("{} · {} · {}", s("audio-codec-name"), match n("audio-params/channel-count") as i64 { 1 => "mono".into(), 2 => "stereo".into(), 6 => "5.1".into(), 8 => "7.1".into(), c => format!("{c} channels") }, s("current-ao")) }));
    rows.push(("Clocks", clocks(m)));
    rows.push(("Ready ahead", format!("{:.0} s", n("demuxer-cache-duration"))));
    rows.push(("Comes from", match &now {
        Some(x) if x.torrent.is_some() => crate::ENGINE.get().and_then(|e| lumen::torrent::waiting_for(&e.app, x.torrent.as_deref().unwrap_or(""))).map(|t| t.0).unwrap_or_else(|| "people who share it".into()),
        Some(x) if x.youtube => format!("YouTube, {}p", x.size),
        _ => match lumen::lines::used(&s("path")) { 0 => "this phone or a direct link".into(), 1 => "a direct link, over 1 line".into(), n => format!("a direct link, over {n} lines") },
    }));
    rows.into_iter().map(|(t, d)| Track { kind: "info".into(), title: t.into(), detail: d.into(), ..Default::default() }).collect()
}

/// Puts one of YouTube's subtitles on. `quiet`: by itself, so nothing is said when it doesn't work.
fn caption(ui: slint::Weak<AppWindow>, key: String, quiet: bool) {
    let (Some(engine), Some((id, vid))) = (crate::ENGINE.get().cloned(), NOW.lock().as_mut().and_then(|n| { n.cap = key.clone(); Some((n.id, n.video.clone()?)) })) else { return };
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/yt/caption/{vid}/{key}"), None).await;
        // (another video or another choice in the meantime)
        let Some(c) = NOW.lock().as_ref().filter(|n| n.id == id && n.cap == key).and_then(|n| n.caps.iter().find(|c| c.0 == key).cloned()) else { return };
        match (r, mpv()) {
            (Ok(v), Some(m)) => { let _ = m.command(&["sub-add", v["path"].as_str().unwrap_or(""), "select", &cap_title(&c), &c.1]); }
            (Err(e), _) => {
                if let Some(n) = NOW.lock().as_mut() { n.cap.clear(); }
                if !quiet { crate::toast(ui, format!("No subtitles: {e}")); }
            }
            _ => {}
        }
    });
}
fn remember_caption(lang: &str) { crate::settings::keep("yt_subs", lang.into()); }
fn cap_title(c: &(String, String, String, bool)) -> String { let l = lang_name(&c.1); if l.is_empty() { "Subtitles".into() } else { l } }
fn cap_detail(c: &(String, String, String, bool)) -> String {
    if !c.2.is_empty() { format!("Translated by YouTube from {}", lang_name(&c.2)) } else if c.3 { "Made by YouTube from the sound".into() } else { "From the maker of the video".into() }
}

pub fn lang_name(code: &str) -> String {
    let low = code.to_lowercase();
    if matches!(low.as_str(), "" | "und" | "mis" | "zxx") { return String::new(); }
    if let Some((l, place)) = low.split_once(['-', '_']).filter(|x| matches!(x.0.len(), 2 | 3)) { let n = lang_name(l); return if n == l { code.to_string() } else if ["orig", "us"].contains(&place) { n } else { format!("{n} ({})", place.to_uppercase()) }; }
    if low == "la" { return "Latin".into(); }
    match lumen::subs::LANGS.iter().find(|x| x.0 == low || x.1.split(' ').any(|y| y == low)) { Some(l) => l.2.into(), None => match low.as_str() { "ta" | "tam" => "Tamil", "te" | "tel" => "Telugu", "ur" | "urd" => "Urdu", _ => return code.to_string() }.into() }
}

thread_local! {
    /// The sheets and pictures of this video (dropped with it), and where you're dragging now.
    static PEEKS: RefCell<std::collections::HashMap<String, Option<slint::Image>>> = RefCell::new(Default::default());
    static PEEK_AT: std::cell::Cell<f32> = const { std::cell::Cell::new(-1.0) };
}
fn forget_peeks(ui: &AppWindow) { PEEKS.with(|p| p.borrow_mut().clear()); let ps = ui.global::<PlayerState>(); ps.set_has_peek(false); ps.set_peek(Default::default()); }
/// Shows the picture at `t`, or gets it and shows it if you're still about there.
fn peek(ui: &AppWindow, t: f32) {
    PEEK_AT.with(|p| p.set(t));
    let Some((id, sh, on_phone)) = NOW.lock().as_ref().map(|n| (n.id, n.sheets.clone(), n.on_phone)) else { return };
    let ps = ui.global::<PlayerState>();
    let n = |k: &str| sh[k].as_f64().unwrap_or(0.0);
    let (key, clip) = if let Some(url) = sh["url"].as_str().filter(|_| n("every") > 0.0) {
        let i = ((t as f64 / n("every")) as i64).clamp(0, n("count") as i64 - 1);
        let (cols, rows) = (n("cols") as i64, n("rows") as i64);
        let on = i % (cols * rows).max(1);
        (url.replace("$M", &(i / (cols * rows).max(1)).to_string()), Some(((on % cols) as i32 * n("w") as i32, (on / cols) as i32 * n("h") as i32, n("w") as i32, n("h") as i32)))
    } else if on_phone { (format!("/api/items/{id}/frame?t={}", (t / 5.0) as i64 * 5), None) } else { return };
    match PEEKS.with(|p| p.borrow().get(&key).cloned()) {
        Some(Some(img)) => {
            let s = img.size();
            let (x, y, w, h) = clip.unwrap_or((0, 0, s.width as i32, s.height as i32));
            ps.set_peek(img); ps.set_peek_x(x); ps.set_peek_y(y); ps.set_peek_w(w); ps.set_peek_h(h);
            ps.set_has_peek(true);
        }
        Some(None) => {}   // on its way, or there is none
        None => {
            // One at a time from a file: each takes a moment, and only the last place you were counts.
            if clip.is_none() && PEEKS.with(|p| p.borrow().values().filter(|v| v.is_none()).count()) >= 2 { return; }
            PEEKS.with(|p| p.borrow_mut().insert(key.clone(), None));
            let Some(engine) = crate::ENGINE.get().cloned() else { return };
            let w = ui.as_weak();
            crate::rt().spawn(async move {
                let got = match engine.bytes(&key).await { Ok(b) => tokio::task::spawn_blocking(move || crate::images::decode(&b).map(|(i, _one)| i.to_rgba8())).await.ok().flatten(), Err(_) => None };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if NOW.lock().as_ref().is_none_or(|n| n.id != id) { return; }
                    PEEKS.with(|p| {
                        let mut p = p.borrow_mut();
                        match got {
                            Some(i) => { p.insert(key, Some(slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(i.as_raw(), i.width(), i.height())))); }
                            None if clip.is_none() => { p.remove(&key); }
                            None => {}
                        }
                    });
                    if ui.global::<PlayerState>().get_seek_preview() >= 0.0 { peek(&ui, PEEK_AT.with(|p| p.get())); }
                });
            });
        }
    }
}

fn wire(ui: &AppWindow) {
    { let w = ui.as_weak(); ui.global::<PlayerState>().on_peek_at(move |t| { if let Some(ui) = w.upgrade() { peek(&ui, t); } }); }
    wire_sync(ui);
    let ps = ui.global::<PlayerState>();
    let w = ui.as_weak();
    ps.on_close(move || { if let Some(ui) = w.upgrade() { back(&ui); } });
    let w = ui.as_weak();
    ps.on_make_small(move || { if let Some(ui) = w.upgrade() { make_small(&ui); } });
    let w = ui.as_weak();
    ps.on_make_big(move || { if let Some(ui) = w.upgrade() { make_big(&ui); } });
    let w = ui.as_weak();
    ps.on_close_small(move || { if let Some(ui) = w.upgrade() { close(&ui); } });
    let w = ui.as_weak();
    ps.on_fullscreen(move || {
        let Some(ui) = w.upgrade() else { return };
        let ps = ui.global::<PlayerState>();
        if ps.get_page() {
            ps.set_as_page(false);
            ps.set_as_can_shrink(true);
            crate::jvm::orientation("landscape");
        } else if ps.get_can_shrink() {
            shrink(&ui);
        }
        layout(&ui);
        activity(&ui);
    });
    let w = ui.as_weak();
    ps.on_skip_part(move || {
        let (Some(ui), Some(m)) = (w.upgrade(), mpv()) else { return };
        let pos = m.get_f64("time-pos").unwrap_or(0.0);
        let Some(p) = NOW.lock().as_ref().and_then(|n| n.parts.iter().find(|p| pos >= p.0 && pos < p.1).cloned()) else { return };
        let to_next = ui.global::<PlayerState>().get_skip_label() == "Next episode";
        skip_part(&ui, &p, to_next);
    });
    let w = ui.as_weak();
    ps.on_toggle_play(move || {
        let (Some(ui), Some(m)) = (w.upgrade(), mpv()) else { return };
        toggle(&ui, &m);
        activity(&ui);
    });
    let w = ui.as_weak();
    ps.on_skip(move |d| {
        jumped();
        if let Some(m) = mpv() { jump_by(&m, d as f64); }
        if let Some(ui) = w.upgrade() { activity(&ui); }
    });
    let w = ui.as_weak();
    ps.on_seek(move |t| {
        jumped();
        jump_to(t as f64);
        if let Some(ui) = w.upgrade() { ui.global::<PlayerState>().set_position(t); activity(&ui); }
    });
    let w = ui.as_weak();
    ps.on_open_sheet(move |k| if let Some(ui) = w.upgrade() { menu::open_panel(&ui, &k); activity(&ui); });
    menu::wire(ui);
    let w = ui.as_weak();
    ps.on_toggle_lock(move || {
        let Some(ui) = w.upgrade() else { return };
        let ps = ui.global::<PlayerState>();
        ps.set_locked(!ps.get_locked());
        ps.set_controls(true);
        activity(&ui);
    });
    let w = ui.as_weak();
    ps.on_cycle_aspect(move || {
        let (Some(ui), Some(m)) = (w.upgrade(), mpv()) else { return };
        set_aspect(&ui, &m, (crate::fit::mode() + 1) % 3);
        activity(&ui);
    });
    let w = ui.as_weak();
    ps.on_pip(move || { crate::jvm::picture_in_picture(mpv().map(|m| shape(&m)).unwrap_or((16, 9))); if let Some(ui) = w.upgrade() { ui.global::<PlayerState>().set_controls(false); } });
    let w = ui.as_weak();
    ps.on_rotate(move || { crate::jvm::orientation("toggle"); if let Some(ui) = w.upgrade() { activity(&ui); } });
    let w = ui.as_weak();
    ps.on_next(move || {
        let Some(ui) = w.upgrade() else { return };
        let next = NOW.lock().as_ref().and_then(|n| n.next.clone());
        if crate::cast::video_on() { if !crate::youtube::active() || !crate::youtube::play_next(&ui, true) { menu::go(&ui, 1); } return; }
        if next.is_none() && crate::youtube::active() { crate::youtube::play_next(&ui, true); return; }
        if let Some(m) = mpv() { let (p, d) = (m.get_f64("time-pos").unwrap_or(0.0), m.get_f64("duration").unwrap_or(0.0)); if d > 0.0 && d - p < d * 0.2 { save_progress(p.max(d * 0.95), d); } }
        if let Some((n, _)) = next { open(ui.as_weak(), n); } else { menu::go(&ui, 1); }
    });
    let w = ui.as_weak();
    ps.on_pinch(move |scale| {
        let (Some(ui), Some(m)) = (w.upgrade(), mpv()) else { return };
        if scale < 0.0 { return; }
        let target = if scale > 1.15 { 1 } else if scale < 0.87 { 0 } else { return };
        if crate::fit::mode() != target { set_aspect(&ui, &m, target); }
    });
    let w = ui.as_weak();
    ps.on_touch(move |kind, x, y| { if let Some(ui) = w.upgrade() { touch(&ui, kind.as_str(), x, y); } });
}

fn set_aspect(ui: &AppWindow, m: &Mpv, n: usize) {
    crate::fit::set_mode(n);
    crate::fit::apply(ui, m);
    flash(ui, crate::fit::LABELS[n], "");
}

thread_local! { /// When you tapped "I hear it" (the video's time).
    static HEARD: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) }; }
fn show_sync(ps: &PlayerState, m: &Mpv) {
    let v = m.get_f64("sub-delay").unwrap_or(0.0);
    ps.set_sync_text(if v.abs() < 0.05 { "As they came".into() } else { format!("{:.1} s {}", v.abs(), if v > 0.0 { "later" } else { "earlier" }) }.into());
}
fn wire_sync(ui: &AppWindow) {
    let ps = ui.global::<PlayerState>();
    let w = ui.as_weak();
    ps.on_sync_add(move |d| {
        let (Some(ui), Some(m)) = (w.upgrade(), mpv()) else { return };
        let v = if d == 0.0 { 0.0 } else { (m.get_f64("sub-delay").unwrap_or(0.0) + d as f64).clamp(-120.0, 120.0) };
        let _ = m.set("sub-delay", &format!("{v:.2}"));
        subs::remember(None);
        show_sync(&ui.global::<PlayerState>(), &m);
    });
    // Two taps: when you hear a line, and when you read that same line. The time between them is how far they're off.
    let w = ui.as_weak();
    ps.on_sync_tap(move |read| {
        let (Some(ui), Some(m)) = (w.upgrade(), mpv()) else { return };
        let ps = ui.global::<PlayerState>();
        let now = m.get_f64("time-pos").unwrap_or(0.0);
        let first = HEARD.with(|h| h.get());
        match first {
            None => { HEARD.with(|h| h.set(Some(if read { -now - 1.0 } else { now }))); ps.set_sync_heard(true); ps.set_sync_read_first(read); }
            Some(t) => {
                HEARD.with(|h| h.set(None));
                ps.set_sync_heard(false);
                let (heard, seen) = if t < 0.0 { (now, -t - 1.0) } else { (t, now) };
                if (heard - seen).abs() < 60.0 { let v = m.get_f64("sub-delay").unwrap_or(0.0) + heard - seen; let _ = m.set("sub-delay", &format!("{v:.2}")); subs::remember(None); }
                show_sync(&ps, &m);
            }
        }
    });
}
/// Settled by you in the player's menu, for every video.
fn night_sound() -> bool { crate::settings::local()["night_sound"] == true }
fn set_night(m: &Mpv, on: bool) -> bool {
    // (The phone does it: the player library that Lumen uses there has no filters.)
    if cfg!(target_os = "android") { let ok = crate::jvm::sound_night(1, on); if on { eprintln!("player: night sound {}", if ok { "on" } else { "isn't possible here" }); } return ok; }
    // Evens out the loudness over about ten seconds, and never makes silence roar.
    m.set("af", if on { "lavfi=[dynaudnorm=f=300:g=21:p=0.6:m=6:s=12]" } else { "" }).is_ok()
}

/// Shows a short message in the middle (e.g. "Fill").
fn flash(ui: &AppWindow, text: &str, icon: &str) {
    let ps = ui.global::<PlayerState>();
    ps.set_hud(text.into());
    ps.set_hud_icon(icon.into());
    ps.set_hud_level(-1.0);
    let w = ui.as_weak();
    let t = text.to_string();
    slint::Timer::single_shot(Duration::from_millis(900), move || {
        if let Some(ui) = w.upgrade() { let ps = ui.global::<PlayerState>(); if ps.get_hud() == t.as_str() { ps.set_hud("".into()); } }
    });
}

/// "Screenshot": saves the picture in Downloads/Lumen/Screenshots.
pub fn keep_shot(ui: slint::Weak<AppWindow>, mut px: Vec<u8>, w: u32, h: u32, upside_down: bool) {
    let Some(u) = ui.upgrade() else { return };
    let ps = u.global::<PlayerState>();
    let at = crate::fmt_duration(position()).replace(':', ".");
    let name = format!("{} {at}.jpg", lumen::tools::safe_name(&if crate::space::inside() { "Lumen".to_string() } else { ps.get_title().to_string() }));
    std::thread::spawn(move || {
        let line = w as usize * 4;
        if upside_down { let (h, half) = (h as usize, h as usize / 2); for y in 0..half { let (a, b) = px.split_at_mut((h - 1 - y) * line); a[y * line..(y + 1) * line].swap_with_slice(&mut b[..line]); } }
        let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let r = (|| -> anyhow::Result<()> {
            let f = std::env::temp_dir().join("lumen-shot.jpg");
            let mut out = std::io::BufWriter::new(std::fs::File::create(&f)?);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 94).encode(&rgb, w, h, image::ExtendedColorType::Rgb8)?;
            std::io::Write::flush(&mut out)?;
            crate::jvm::save_to_downloads(&f, "Screenshots", &name)?;
            let _ = std::fs::remove_file(f);
            Ok(())
        })();
        let _ = ui.upgrade_in_event_loop(move |ui| match r {
            Ok(()) => { flash(&ui, "Saved in Downloads/Lumen/Screenshots", "photo"); }
            Err(e) => crate::toast(ui.as_weak(), format!("No screenshot: {e}")),
        });
    });
}

/// Holding the picture plays at double speed; sliding while you hold takes another one, a step for every 36 dp.
fn held_speed(normal: f64, dx: f32) -> f64 {
    const STEPS: [f64; 9] = [0.25, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0];
    let from = normal * 2.0;
    let n = if dx.abs() < 18.0 { 0 } else { ((dx.abs() - 18.0) / 36.0) as i32 + 1 };
    if n == 0 { return from; }
    let mut l: Vec<f64> = STEPS.iter().copied().filter(|s| if dx > 0.0 { *s > from + 0.01 } else { *s < from - 0.01 }).collect();
    if dx < 0.0 { l.reverse(); }
    l.get(n as usize - 1).or(l.last()).copied().unwrap_or(from)
}
/// The gesture recogniser. x, y in logical pixels within the player.
fn touch(ui: &AppWindow, kind: &str, x: f32, y: f32) {
    let ps = ui.global::<PlayerState>();
    let scale = ui.window().scale_factor();
    let size = ui.window().size();
    let (w, h) = (size.width as f32 / scale, size.height as f32 / scale);
    let Some(m) = mpv() else { return };
    TOUCH.with(|tc| {
        let mut t = tc.borrow_mut();
        t.last_activity = Some(Instant::now());
        match kind {
            "down" => {
                t.down = Some((Instant::now(), x, y));
                t.mode = Mode::None;
                // Hold: 2× speed while the finger stays down.
                let wk = ui.as_weak();
                let timer = slint::Timer::default();
                timer.start(slint::TimerMode::SingleShot, Duration::from_millis(500), move || {
                    let Some(ui) = wk.upgrade() else { return };
                    let started = TOUCH.with(|tc| {
                        let mut t = tc.borrow_mut();
                        if t.down.is_some() && t.mode == Mode::None && !ui.global::<PlayerState>().get_locked() && !crate::cast::video_on() { t.mode = Mode::Fast; true } else { false }
                    });
                    if started {
                        if let Some(m) = mpv() {
                            let s = m.get_f64("speed").unwrap_or(1.0);
                            TOUCH.with(|tc| tc.borrow_mut().start_value = s);
                            let _ = m.set("speed", &(s * 2.0).to_string());
                            let ps = ui.global::<PlayerState>();
                            ps.set_hud(format!("{}× speed", s * 2.0).into());
                            ps.set_hud_icon("speed".into());
                            ps.set_hud_level(-1.0);
                        }
                    }
                });
                t.long_press = Some(timer);
            }
            "move" => {
                let Some((_, x0, y0)) = t.down else { return };
                if ps.get_locked() { return; }
                let (dx, dy) = (x - x0, y - y0);
                // A swipe that starts at the very edge belongs to the phone (pulling down the
                // control center, the home bar, the back gesture), never to the player.
                let edge = !ps.get_page() && (y0 < 56.0 || y0 > h - 48.0 || x0 < 28.0 || x0 > w - 28.0);
                if t.mode == Mode::None && edge && (dx.abs() > 16.0 || dy.abs() > 16.0) {
                    t.long_press = None;
                    t.down = None;
                    return;
                }
                if t.mode == Mode::None && (dx.abs() > 16.0 || dy.abs() > 16.0) {
                    t.long_press = None;
                    if dx.abs() > dy.abs() {
                        t.mode = Mode::Seek;
                        t.start_value = if crate::cast::video_on() { ps.get_position() as f64 } else { m.get_f64("time-pos").unwrap_or(0.0) };
                    } else if ps.get_page() {
                        t.mode = Mode::Page;
                    } else if x0 > w / 2.0 {
                        t.mode = Mode::Volume;
                        t.start_value = if let Some(v) = crate::cast::volume() { v } else { crate::jvm::volume().unwrap_or_else(|| m.get_f64("volume").unwrap_or(100.0) / 100.0) };
                    } else {
                        t.mode = Mode::Brightness;
                        let b = BRIGHTNESS.with(|b| *b.borrow());
                        t.start_value = crate::jvm::brightness().unwrap_or(if b >= 0.0 { b } else { 0.5 });
                    }
                }
                match t.mode {
                    // Still holding: sideways chooses the speed.
                    Mode::Fast => {
                        let v = held_speed(t.start_value, dx);
                        if m.get_f64("speed").is_none_or(|s| (s - v).abs() > 0.01) {
                            let _ = m.set("speed", &v.to_string());
                            crate::jvm::felt();
                            ps.set_hud(format!("{v}× speed").into());
                        }
                    }
                    Mode::Seek => {
                        let dur = if crate::cast::video_on() { ps.get_duration() as f64 } else { m.get_f64("duration").unwrap_or(0.0) };
                        let span = dur.clamp(60.0, 180.0); // a full-width swipe moves up to 3 minutes
                        let target = (t.start_value + (dx / w) as f64 * span).clamp(0.0, dur.max(0.0));
                        let delta = target - t.start_value;
                        ps.set_seek_preview(target as f32);
                        ps.set_position(target as f32);
                        ps.set_hud(format!("{}{} · {}", if delta < 0.0 { "−" } else { "+" }, fmt(delta.abs()), fmt(target)).into());
                        ps.set_hud_icon("".into());
                        ps.set_hud_level(-1.0);
                        ps.set_controls(true);
                    }
                    Mode::Volume | Mode::Brightness => {
                        let v = (t.start_value - (dy / (h * 0.6)) as f64).clamp(0.0, 1.0);
                        if t.mode == Mode::Volume {
                            if crate::cast::video_on() { crate::cast::set_volume(v); } else if !crate::jvm::set_volume(v) { let _ = m.set("volume", &(v * 100.0).round().to_string()); }
                            ps.set_hud(format!("Volume {:.0} %", v * 100.0).into());
                            ps.set_hud_icon("volume".into());
                        } else {
                            crate::jvm::set_brightness(v);
                            BRIGHTNESS.with(|b| *b.borrow_mut() = v);
                            ps.set_hud(format!("Brightness {:.0} %", v * 100.0).into());
                            ps.set_hud_icon("brightness".into());
                        }
                        ps.set_hud_level(v as f32);
                    }
                    _ => {}
                }
            }
            "up" | "cancel" => {
                t.long_press = None;
                let mode = t.mode;
                let down = t.down.take();
                t.mode = Mode::None;
                match mode {
                    Mode::Fast => {
                        let _ = m.set("speed", &t.start_value.to_string());
                        ps.set_hud("".into());
                    }
                    Mode::Seek => {
                        let target = ps.get_seek_preview();
                        ps.set_seek_preview(-1.0);
                        ps.set_hud("".into());
                        if kind == "up" && target >= 0.0 { jump_to(target as f64); }
                    }
                    Mode::Page if kind == "up" => {
                        let dy = y - down.map(|d| d.2).unwrap_or(y);
                        let wk = ui.as_weak();
                        // (after this touch: it's still being looked at here)
                        if dy.abs() > 40.0 { slint::Timer::single_shot(Duration::ZERO, move || { if let Some(ui) = wk.upgrade() { if dy > 0.0 { make_small(&ui); } else { ui.global::<PlayerState>().invoke_fullscreen(); } } }); }
                    }
                    Mode::Volume | Mode::Brightness => {
                        let wk = ui.as_weak();
                        slint::Timer::single_shot(Duration::from_millis(600), move || { if let Some(ui) = wk.upgrade() { ui.global::<PlayerState>().set_hud("".into()); } });
                    }
                    Mode::None if kind == "up" => {
                        let Some((at, x0, _)) = down else { return };
                        if at.elapsed() > Duration::from_millis(400) { return; }
                        let side = if x0 < w / 3.0 { -1 } else if x0 > w * 2.0 / 3.0 { 1 } else { 0 };
                        let double = t.last_tap.is_some_and(|(when, lx)| when.elapsed() < Duration::from_millis(320) && ((lx < w / 3.0) as i32 - (lx > w * 2.0 / 3.0) as i32) == -side);
                        if (double || ps.get_ripple_side() != 0 && ps.get_ripple_side() == side) && !ps.get_locked() {
                            // Double tap: skip 10 s back/forward (taps in a row add up), middle = play/pause.
                            t.single_tap = None;
                            t.last_tap = Some((Instant::now(), x0));
                            if side == 0 { toggle(ui, &m); return; }
                            if ps.get_ripple_side() != side { t.skip_total = 0.0; }
                            t.skip_total += 10.0;
                            jump_by(&m, side as f64 * 10.0);
                            ps.set_ripple_side(side);
                            ps.set_ripple_text(format!("{} s", t.skip_total as i64).into());
                            let wk = ui.as_weak();
                            let rt = slint::Timer::default();
                            rt.start(slint::TimerMode::SingleShot, Duration::from_millis(700), move || {
                                if let Some(ui) = wk.upgrade() { ui.global::<PlayerState>().set_ripple_side(0); }
                                TOUCH.with(|tc| tc.borrow_mut().skip_total = 0.0);
                            });
                            t.ripple_timer = Some(rt);
                        } else {
                            // Single tap (once it's clear no second tap follows): show/hide the controls.
                            t.last_tap = Some((Instant::now(), x0));
                            let wk = ui.as_weak();
                            let st = slint::Timer::default();
                            st.start(slint::TimerMode::SingleShot, Duration::from_millis(260), move || {
                                if let Some(ui) = wk.upgrade() {
                                    let ps = ui.global::<PlayerState>();
                                    if ps.get_sheet() != "" { ps.set_sheet("".into()); return; }
                                    if ps.get_seek_preview() >= 0.0 { return; } // (a finger is on the slider by now)
                                    ps.set_controls(ps.get_locked() || crate::cast::video_on() || !ps.get_controls()); // (locked: a tap always shows how to unlock)
                                }
                            });
                            t.single_tap = Some(st);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    });
    let w = ui.as_weak();
    let w2 = ui.as_weak();
    ps.on_sign_in(move || { if let Some(ui) = w2.upgrade() { ui.global::<crate::AccountState>().invoke_sign_in("youtube".into()); } });
    ps.on_open_elsewhere(|url| crate::jvm::open_url(&url));
    ps.on_retry(move || { let id = LAST.load(Relaxed); if id != 0 { open(w.clone(), id); } });
}

#[cfg(test)]
mod tests {
    #[test]
    fn hold_and_slide() {
        assert_eq!([0.0, 10.0, 20.0, 60.0, 95.0, 900.0].map(|d| super::held_speed(1.0, d)), [2.0, 2.0, 2.5, 3.0, 3.5, 4.0]);
        assert_eq!([-20.0, -60.0, -900.0].map(|d| super::held_speed(1.0, d)), [1.5, 1.0, 0.25]);
        assert_eq!((super::held_speed(1.5, 0.0), super::held_speed(1.5, 20.0), super::held_speed(3.0, 50.0)), (3.0, 3.5, 6.0));
    }
    #[test]
    fn chapter_names() {
        assert_eq!(super::chapter_name("00:00:00.000", 0), "Chapter 1");
        assert_eq!(super::chapter_name("", 4), "Chapter 5");
        assert_eq!(super::chapter_name("12", 11), "Chapter 12");
        assert_eq!(super::chapter_name(" The storm ", 2), "The storm");
        assert_eq!(super::chapter_name("第1章", 0), "第1章");
    }
    #[test]
    fn broken_off() {
        assert!(super::too_early(2.0, 200.0) && super::too_early(3000.0, 5400.0));
        // (the end, or as good as; a length that isn't known)
        for (at, dur) in [(199.0, 200.0), (0.0, 0.0), (12.0, 20.0), (5380.0, 5400.0), (7050.0, 7200.0)] { assert!(!super::too_early(at, dur), "{at} of {dur}"); }
    }
    #[test]
    fn hwdec_spelling() {
        use super::same_but_different as f;
        for start in ["mediacodec-copy", "mediacodec,mediacodec-copy"] {
            let other = f(start);
            assert_ne!(other, start);
            assert_eq!(f(&other), start);
        }
    }
}

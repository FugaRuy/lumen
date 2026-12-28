//! Music: library, album / playlist pages, YouTube Music search, and the audio player
//! (its own mpv, no video) with queue, shuffle, repeat, lyrics, sleep timer, and the
//! notification / lock-screen / headphone controls (Playback.java).

pub use crate::model;
use crate::engine;
use lumen::words::enc;
use crate::images::{self, Slot};
use crate::mpv::{Event, Mpv};
use crate::tunes;
pub use crate::tunes::refresh;
use crate::{AppWindow, ListState, MusicSearchState, MusicState, NowState, Song, SongMenu};
use lumen::db::{Item, ItemQuery};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::cell::RefCell;
use parking_lot::Mutex;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Q {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub thumb: String,
    pub offline: bool,
    /// A podcast episode or audiobook chapter: keeps its place, has a speed, no lyrics.
    talk: bool,
    /// A YouTube Music song not opened yet (made into a library item when it plays).
    yt: Option<Value>,
    /// Its number on YouTube, if it's from there: for songs like it.
    vid: String,
    /// The sound of a YouTube video: it can go back to its picture.
    video: bool,
}
/// "" for a song, or what else is playing: it has its own screen, in the colours of its own tab.
fn kind_of(q: &Q) -> &'static str {
    if q.video { return "video"; }
    if !q.talk { return ""; }
    match engine().and_then(|e| e.app.db.item(q.id)) { Some(i) if i.section == "audiobook" => "book", _ => "podcast" }
}

#[derive(Default)]
struct Player {
    queue: Vec<Q>,
    /// Play order (indices into `queue`); shuffled when shuffle is on.
    order: Vec<usize>,
    /// Position in `order`.
    at: usize,
    shuffle: bool,
    repeat: i32,
    loaded: Option<i64>,
    /// Counts what was asked to play: a song that got ready after you tapped another one is dropped.
    turn: u64,
    /// Came here by itself (the song before it ended): one that can't play is passed over.
    by_itself: bool,
    /// The song playing now came by itself, and how many in a row wouldn't play (five: something else is wrong).
    came: bool,
    fails: u32,
    /// Songs like these keep coming after the last one; the song whose like are being looked up now.
    radio: bool,
    more_like: String,
    lyrics: Vec<(f64, String)>,
    synced: bool,
    sleep_until: Option<Instant>,
    sleep_end_of_song: bool,
    /// The same with chapters: where the next one starts.
    sleep_at: Option<f64>,
    /// It's getting softer before the timer stops it.
    soft: bool,
    focus_paused: bool,
    art_file: String,
    last_media: (bool, i64),
    /// Start the next song here (seconds), e.g. "Listen" from a video.
    start_at: f64,
    /// The song that waits in the bar, for which `start_at` is.
    waits: Option<i64>,
    /// The turn in which a song was already looked up again after its link did not work.
    again: u64,
    /// The song that broke off last, and where.
    broke: (i64, f64),
    /// Chapters inside the file (an audiobook in one piece): where they begin and what they're called.
    chapters: Vec<(f64, String)>,
    /// How many you put after the one that's on now (its number, how many).
    lined: (i64, usize),
    /// The current song waits for a YouTube sign-in.
    after_sign_in: bool,
    /// The place last saved for a podcast or audiobook (item, 5-second step).
    saved: (i64, i64),
    /// It was on a TV or speaker until here, and waits.
    back_at: Option<f64>,
    /// The one that follows, handed to the player already.
    ahead: Option<Ahead>,
    /// Since when it's paused.
    paused_at: Option<Instant>,
}
/// Near the end of a song the next one is handed to the player, which goes on with it by itself: no gap between two songs of
/// an album. `ready`: the player has it.
struct Ahead { at: usize, key: String, id: i64, ready: bool }
/// The row that comes after this one by itself.
fn next_of(p: &Player) -> Option<usize> {
    let n = p.order.len();
    if n == 0 { None } else if p.repeat == 2 { Some(p.at) } else if p.at + 1 < n { Some(p.at + 1) } else if p.repeat == 1 { Some(0) } else { None }
}
fn key_of(q: &Q) -> String { if q.vid.is_empty() { q.id.to_string() } else { q.vid.clone() } }
fn hand_over(m: &Arc<Mpv>, near: bool) {
    let want = with(|p| {
        if !near && p.ahead.is_none() { return None; }
        // (stops at the end of this one, or it's no song: the usual way)
        let songs = |q: &Q| !q.talk && !q.video && (q.offline || !crate::net::off());
        let next = next_of(p).filter(|_| !p.sleep_end_of_song && current(p).is_some_and(|q| !q.talk && !q.video)).and_then(|at| Some((at, p.queue.get(*p.order.get(at)?).filter(|q| songs(q))?.clone())));
        // Something else follows now (shuffle, another order, taken out): the player lets go of it.
        if p.ahead.as_ref().is_some_and(|a| next.as_ref().is_none_or(|(at, q)| a.at != *at || a.key != key_of(q))) {
            if p.ahead.take().is_some_and(|a| a.ready) { let _ = m.command(&["playlist-clear"]); }
        }
        let (at, q) = next.filter(|_| near && p.ahead.is_none())?;
        p.ahead = Some(Ahead { at, key: key_of(&q), id: q.id, ready: false });
        Some((at, q, p.turn))
    });
    let (Some((at, q, turn)), Some(engine)) = (want, engine()) else { return };
    let m = m.clone();
    crate::rt().spawn(async move {
        let mut id = q.id;
        if let (0, Some(v)) = (id, &q.yt) {
            let body = json!({ "id": v["id"], "title": v["title"], "artist": v["artist"], "album": v["album"], "thumb": v["thumb"], "duration": q.duration, "audio": true, "channel": v["channel"] });
            id = engine.call("POST", "/api/yt/open", Some(body)).await.ok().and_then(|o| o["item"].as_i64()).unwrap_or(0);
        }
        // (from another site: that would need yt-dlp, which only runs when you ask for it)
        let Some(it) = engine.app.db.item(id) else { return };
        let Ok(it) = (if it.status == "done" { Ok(it) } else { lumen::lists::real(&engine.app, it).await }) else { return };
        if it.status != "done" && lumen::yt::video_id(&it.url).is_none() { return; }
        let Ok(src) = engine.call("POST", &format!("/api/items/{id}/source"), Some(json!({ "ahead": true }))).await else { return };
        let Some(url) = src["url"].as_str().filter(|u| !u.is_empty()) else { return };
        with(|p| {
            if p.turn != turn || p.order.get(at).and_then(|i| p.queue.get(*i)).is_none_or(|x| key_of(x) != key_of(&q)) { return; }
            let Some(a) = p.ahead.as_mut().filter(|a| a.at == at && a.key == key_of(&q)) else { return };
            if let Some(ua) = src["user_agent"].as_str().filter(|u| !u.is_empty()) { let _ = m.set("user-agent", ua); }
            if m.command(&["loadfile", url, "append"]).is_err() { return; }
            (a.id, a.ready) = (id, true);
            let i = p.order[at];
            p.queue[i].id = id;
        });
    });
}

static AUDIO: OnceLock<Arc<Mpv>> = OnceLock::new();
static P: Mutex<Option<Player>> = Mutex::new(None);

thread_local! {
    static RESULTS: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    static SEARCH_N: RefCell<u64> = const { RefCell::new(0) };
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    static LIST_IDS: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
    /// All the songs of the open page. (LIST_IDS: those on the screen, which are fewer while you're looking for one.)
    static LIST_ALL: RefCell<Vec<Q>> = const { RefCell::new(Vec::new()) };
}

fn with<R>(f: impl FnOnce(&mut Player) -> R) -> R { let mut g = P.lock(); f(g.get_or_insert_with(Player::default)) }
fn audio() -> Option<Arc<Mpv>> {
    if let Some(m) = AUDIO.get() { return Some(m.clone()); }
    let opts = [
        ("vo", "null"), ("vid", "no"), ("video", "no"),
        ("ao", crate::player::SOUND[0]),
        ("idle", "yes"), ("keep-open", "no"), ("ytdl", "no"), ("gapless-audio", "weak"), ("prefetch-playlist", "yes"),
        ("cache", "yes"), ("demuxer-max-bytes", "50MiB"), ("audio-display", "no"),
        ("input-default-bindings", "no"), ("msg-level", "all=warn"),
    ];
    match Mpv::new(&opts) {
        Ok(m) => { crate::player::own_sound(&m, 0); let m = Arc::new(m); let _ = AUDIO.set(m.clone()); Some(m) }
        Err(e) => { eprintln!("music: {e:#}"); None }
    }
}

/// The room around the songs now (0 = none), so the phone is only told when it changes.
static ROOM: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// The equalizer as it's on now.
static TONES: Mutex<[i32; 5]> = Mutex::new([0; 5]);
/// The equalizer you set (Sound → Equalizer): kept, and only for songs.
fn your_tones() -> [i32; 5] { let v = &crate::settings::local()["tones"]; std::array::from_fn(|i| v[i].as_i64().unwrap_or(0).clamp(-12, 12) as i32) }
/// The room and the equalizer around what plays now.
fn colour(ui: &AppWindow, m: &Mpv, room: i32, tones: [i32; 5]) {
    let (was_room, was_tones) = (ROOM.swap(room, std::sync::atomic::Ordering::Relaxed), std::mem::replace(&mut *TONES.lock(), tones));
    if (was_room, was_tones) == (room, tones) { return; }
    if cfg!(target_os = "android") {
        if was_room != room && !crate::jvm::sound_room(0, room) && room > 0 { ui.global::<NowState>().set_room(0); ROOM.store(0, std::sync::atomic::Ordering::Relaxed); crate::toast(ui.as_weak(), "This phone has no reverb".into()); }
        if was_tones != tones && !crate::jvm::sound_tones(0, tones) { crate::toast(ui.as_weak(), "This phone has no equalizer that Lumen can use".into()); }
        return;
    }
    // (On a computer: its own filters, for trying it out.)
    let mut l = vec![];
    if tones != [0; 5] { l.extend([60, 230, 910, 3600, 14000].iter().zip(tones).map(|(f, g)| format!("equalizer=f={f}:t=o:w=1.8:g={g}"))); }
    if room > 0 { let w = room as f64 / 100.0; l.push(format!("aecho=1:0.8:23|41|59|83|109|139|173|211:{}", [0.5, 0.45, 0.4, 0.35, 0.3, 0.25, 0.2, 0.15].map(|d| format!("{:.2}", d * w)).join("|"))); }
    if let Err(e) = m.set("af", &if l.is_empty() { String::new() } else { format!("lavfi=[{}]", l.join(",")) }) { eprintln!("music: sound: {e:#}"); }
}
/// Slowed, sped up, reverb: as chosen under Sound, for every song until it's back on Normal.
fn song_sound(ui: &AppWindow, m: &Mpv) {
    let ns = ui.global::<NowState>();
    let (pace, room) = ((ns.get_pace() as f64).clamp(0.5, 1.6), ns.get_room().clamp(0, 100));
    let _ = m.set("audio-pitch-correction", if ns.get_pitch() { "no" } else { "yes" });
    let _ = m.set("speed", &format!("{pace:.2}"));
    colour(ui, m, room, your_tones());
}

/// The ready-made ones, in the order of the buttons.
const PRESETS: [(&str, [i32; 5]); 6] = [("Off", [0; 5]), ("Bass", [5, 3, 0, 0, 0]), ("Extra bass", [9, 5, 0, -1, 0]), ("Voices", [-3, 0, 4, 4, 1]), ("Bright", [-1, 0, 0, 3, 6]), ("Warm", [3, 2, 0, -2, -4])];
fn show_tones(ui: &AppWindow, t: [i32; 5]) {
    let ns = ui.global::<NowState>();
    ns.set_tones(model(t.to_vec()));
    ns.set_tones_name(PRESETS.iter().find(|p| p.1 == t).map_or("Your own", |p| p.0).into());
}

/// A song got another name or cover: everywhere it's shown.
pub fn renamed(ui: &AppWindow, id: i64) {
    let Some(it) = engine().and_then(|e| e.app.db.item(id)) else { return };
    let new = q_of(&it);
    let now = with(|p| { let at = p.order.get(p.at).copied(); let mut now = false; for (i, q) in p.queue.iter_mut().enumerate() { if q.id == id { q.title = new.title.clone(); q.artist = new.artist.clone(); q.album = new.album.clone(); q.thumb = new.thumb.clone(); now |= Some(i) == at; } } now });
    if now {
        let ns = ui.global::<NowState>();
        ns.set_title(new.title.as_str().into()); ns.set_artist(new.artist.as_str().into()); ns.set_album(new.album.as_str().into());
        if let Some(e) = engine() { let (w, scale, turn) = (ui.as_weak(), ui.window().scale_factor(), with(|p| p.turn)); crate::rt().spawn(show_cover(e, w, new.clone(), scale, turn)); }
    }
    crate::rows::forget(id);
    show_queue(ui);
    tunes::refresh(ui);
    let ls = ui.global::<ListState>();
    if ls.get_open() { let k = ls.get_key().to_string(); if let Some(n) = k.strip_prefix("playlist").and_then(|n| n.parse().ok()) { open_list(ui, true, n); } else if let Some(n) = k.strip_prefix("album").and_then(|n| n.parse().ok()) { open_list(ui, false, n); } }
}

/// Podcast episodes and audiobook chapters (sound you come back to), as opposed to songs.
pub fn is_talk(it: &Item) -> bool {
    it.is_audio && (it.section == "audiobook" || it.section.is_empty() && it.source_id.and_then(|s| engine()?.app.db.source(s)).is_some_and(|s| s.kind == "feed" || s.kind == "podcast"))
}

/// Plays an episode or chapter where you left off, and then what comes after it.
pub fn play_talk(ui: &AppWindow, id: i64) {
    let Some(engine) = engine() else { return };
    let Some(it) = engine.app.db.item(id) else { return };
    let mut all = it.source_id.map(|s| engine.app.db.items(&lumen::db::ItemQuery { source: Some(s), section: Some("*".into()), sort: Some("idx".into()), ..Default::default() }).unwrap_or_default()).unwrap_or_default();
    all.retain(|i| i.is_audio);
    // Feeds list the newest first; what comes next is the episode that came out after this one.
    if it.section != "audiobook" { all.reverse(); }
    let mut ids: Vec<i64> = all.iter().skip_while(|i| i.id != id).filter(|i| i.id == id || !i.watched).map(|i| i.id).collect();
    if ids.is_empty() { ids.push(id); }
    // (a book goes on: its chapters aren't things of their own)
    if it.section != "audiobook" && !crate::settings::engine_flag("autoplay_next") { ids.truncate(1); }
    play_ids(ui, ids, 0, false);
}

/// Is something on after which another one can come? (Not when it's this one.)
pub fn something_on(id: i64) -> bool { with(|p| !p.order.is_empty() && current(p).is_some_and(|q| q.id != id)) }
/// "Play next": after what's on now, and after what you put there before it.
pub fn line_up(ui: &AppWindow, id: i64) {
    let Some(q) = engine().and_then(|e| e.app.db.item(id)).map(|i| q_of(&i)) else { return };
    if !something_on(id) { return play_talk(ui, id); }
    let title = q.title.clone();
    with(|p| {
        // (already in it, further on: it comes forward)
        if let Some(row) = p.order.iter().position(|i| p.queue.get(*i).is_some_and(|x| x.id == id)).filter(|r| *r > p.at) { let i = p.order.remove(row); p.queue.remove(i); for o in p.order.iter_mut().filter(|o| **o > i) { *o -= 1; } }
        let now = current(p).map(|q| q.id).unwrap_or(0);
        let after = if p.lined.0 == now { p.lined.1 } else { 0 };
        p.lined = (now, after + 1);
        let at = (p.at + 1 + after).min(p.order.len());
        // (in the list itself after the one it follows: with shuffle off that's the order)
        let i = p.order.get(at.saturating_sub(1)).map_or(p.queue.len(), |o| o + 1);
        for o in p.order.iter_mut().filter(|o| **o >= i) { *o += 1; }
        p.queue.insert(i, q);
        p.order.insert(at, i);
    });
    show_queue(ui);
    crate::toast(ui.as_weak(), format!("Plays next: {title}"));
}

/// After a break a podcast or audiobook goes on a few seconds earlier, so you're in the sentence again: the longer it was, the more.
fn back_a_bit(break_: f64) -> f64 { match break_ { b if b < 60.0 => 0.0, b if b < 600.0 => 3.0, b if b < 3600.0 => 10.0, _ => 20.0 } }
fn talk_speed() -> f64 { crate::settings::local()["talk_speed"].as_f64().unwrap_or(1.0).clamp(0.5, 3.0) }

/// Remembers the place in an episode or chapter. `finished`: it was heard to the end.
fn save_place(id: i64, pos: f64, dur: f64, finished: bool) {
    let Some(engine) = engine() else { return };
    let mut b = json!({ "position": pos });
    if dur > 0.0 { b["duration"] = json!(dur); }
    // The last minute is usually goodbyes: that counts as heard.
    if finished || (dur > 180.0 && dur - pos < 60.0) { b["watched"] = json!(true); }
    crate::rt().spawn(async move { let _ = engine.call("POST", &format!("/api/items/{id}/progress"), Some(b)).await; });
}

pub fn q_of(it: &Item) -> Q {
    let talk = is_talk(it);
    Q {
        id: it.id,
        talk,
        title: it.title.clone(),
        // (a file that stands alone: who wrote it, not the shelf it's on)
        artist: if talk && it.artist.is_empty() && it.section == "audiobook" && it.source_title == "Audiobooks" { it.uploader.clone() } else if talk && it.artist.is_empty() { it.source_title.clone() } else if it.artist.is_empty() { it.uploader.clone() } else { it.artist.clone() },
        album: it.album.clone(),
        duration: it.duration.unwrap_or(0.0),
        thumb: it.thumb.clone(),
        offline: it.status == "done" && !it.file.is_empty(),
        yt: None,
        vid: if talk { String::new() } else { lumen::yt::video_id(&it.url).unwrap_or_default() },
        video: false,
    }
}

/// A YouTube Music song from search, home, an album or radio.
fn q_of_yt(v: &Value) -> Q {
    let dur = v["duration"].as_f64().or_else(|| {
        let p: Vec<f64> = v["duration"].as_str().unwrap_or("").split(':').filter_map(|x| x.trim().parse().ok()).collect();
        (!p.is_empty()).then(|| p.iter().fold(0.0, |a, x| a * 60.0 + x))
    }).unwrap_or(0.0);
    Q {
        id: 0, talk: false, title: v["title"].as_str().unwrap_or("").to_string(), artist: ["artist", "channel"].iter().filter_map(|k| v[*k].as_str()).find(|a| !a.is_empty()).unwrap_or("").to_string(),
        album: v["album"].as_str().unwrap_or("").to_string(), duration: dur, thumb: v["thumb"].as_str().unwrap_or("").to_string(), offline: false, yt: Some(v.clone()), vid: v["id"].as_str().unwrap_or("").to_string(), video: false,
    }
}

thread_local! {
    /// The music that was on when you started listening to a video: (songs, order, place in it, shuffle, repeat, second).
    static WAITING: RefCell<Option<(Vec<Q>, Vec<usize>, usize, bool, i32, f64)>> = const { RefCell::new(None) };
}
/// Your music is back where it was, paused.
fn music_back(ui: &AppWindow) {
    let Some((queue, order, at, shuffle, repeat, pos)) = WAITING.with(|w| w.borrow_mut().take()) else { return };
    with(|p| { p.queue = queue; p.order = order; p.at = at; p.shuffle = shuffle; p.repeat = repeat; p.start_at = pos; p.waits = current(p).map(|q| q.id); p.loaded = None; p.lyrics.clear(); p.synced = false; });
    let Some(q) = with(|p| current(p)) else { return };
    if let Some(m) = AUDIO.get() { let _ = m.set("pause", "yes"); } // (the next tap on Play loads it, from its place)
    let (ns, turn) = (ui.global::<NowState>(), with(|p| p.turn));
    ns.set_kind(kind_of(&q).into());
    ns.set_talk(q.talk);
    ns.set_title(q.title.as_str().into());
    ns.set_artist(q.artist.as_str().into());
    ns.set_album(q.album.as_str().into());
    ns.set_has_cover(false);
    ns.set_speed(1.0);
    ns.set_position(pos as f32);
    ns.set_duration(q.duration as f32);
    ns.set_playing(false);
    ns.set_loading(false);
    ns.set_view("".into());
    ns.set_lyrics(ModelRc::default());
    ns.set_liked(q.id > 0 && engine().is_some_and(|e| e.app.db.is_liked(q.id)));
    ns.set_has(true);
    crate::look::small(ui);
    show_queue(ui);
    if let Some(e) = engine() { crate::rt().spawn(show_cover(e, ui.as_weak(), q, ui.window().scale_factor(), turn)); }
}

// ---- the queue, for the next time Lumen is opened

fn kept_file(name: &str) -> Option<std::path::PathBuf> { engine().map(|e| e.app.data.join(name)) }
fn q_json(q: &Q) -> Value { json!({ "id": q.id, "title": q.title, "artist": q.artist, "album": q.album, "duration": q.duration, "thumb": q.thumb, "offline": q.offline, "talk": q.talk, "yt": q.yt, "video": q.video }) }
fn q_from(e: &lumen::Embedded, v: &Value) -> Option<Q> {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let (id, yt) = (v["id"].as_i64().unwrap_or(0), Some(v["yt"].clone()).filter(|y| y.is_object()));
    // (as it is in the library now: downloaded since, or another name; gone from it: gone here)
    let now = if id > 0 { e.app.db.item(id) } else { None };
    if id > 0 && now.is_none() || id == 0 && yt.is_none() { return None; }
    let old = Q { vid: yt.as_ref().and_then(|y| y["id"].as_str()).unwrap_or("").to_string(), id, title: s("title"), artist: s("artist"), album: s("album"), duration: v["duration"].as_f64().unwrap_or(0.0), thumb: s("thumb"), offline: v["offline"] == true, talk: v["talk"] == true, yt, video: v["video"] == true };
    Some(match now { Some(i) if !old.video => Q { yt: old.yt.clone(), ..q_of(&i) }, _ => old })
}
/// Writes down what's playing and where (every five seconds, and when you pause).
fn keep_queue(pos: f64, dur: f64) {
    static LAST: Mutex<u64> = Mutex::new(0);
    let (Some(f), Some(at)) = (kept_file("queue.json"), kept_file("queue-at")) else { return };
    let all = with(|p| {
        if p.queue.is_empty() { return None; }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        use std::hash::{Hash, Hasher};
        (&p.order, p.at, p.shuffle, p.repeat, p.radio, p.queue.iter().map(|q| (q.id, q.title.as_str())).collect::<Vec<_>>()).hash(&mut h);
        let h = h.finish();
        if std::mem::replace(&mut *LAST.lock(), h) == h { return Some(None); }
        // (of thousands: the ones around this one)
        if p.order.len() > 2000 {
            let from = p.at.saturating_sub(200);
            let songs: Vec<Value> = p.order.iter().skip(from).take(2000).filter_map(|i| p.queue.get(*i)).map(q_json).collect();
            return Some(Some(json!({ "order": (0..songs.len()).collect::<Vec<_>>(), "songs": songs, "at": p.at - from, "shuffle": p.shuffle, "repeat": p.repeat, "radio": p.radio })));
        }
        Some(Some(json!({ "songs": p.queue.iter().map(q_json).collect::<Vec<_>>(), "order": p.order, "at": p.at, "shuffle": p.shuffle, "repeat": p.repeat, "radio": p.radio })))
    });
    let Some(all) = all else { return };
    crate::rt().spawn_blocking(move || {
        if let Some(v) = all { let new = f.with_extension("new"); if std::fs::write(&new, v.to_string()).is_ok() { let _ = std::fs::rename(new, f); } }
        let _ = std::fs::write(at, format!("{pos:.1} {dur:.1}"));
    });
}
/// When Lumen opens: the music you had on waits at the bottom, paused.
pub fn restore(ui: &AppWindow) {
    show_tones(ui, your_tones());
    let (Some(e), Some(f)) = (engine(), kept_file("queue.json")) else { return };
    if ui.global::<NowState>().get_has() || !f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|x| x < Duration::from_secs(30 * 86_400))) { return; }
    let Some(v) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
    let songs: Vec<Option<Q>> = v["songs"].as_array().into_iter().flatten().map(|q| q_from(&e, q)).collect();
    // The place of each one now that some may be gone.
    let mut new = vec![usize::MAX; songs.len()];
    let mut n = 0;
    for (i, s) in songs.iter().enumerate() { if s.is_some() { new[i] = n; n += 1; } }
    let was: Vec<usize> = v["order"].as_array().into_iter().flatten().filter_map(|x| x.as_u64().map(|x| x as usize)).filter(|i| *i < songs.len()).collect();
    let at = v["at"].as_u64().unwrap_or(0) as usize;
    let Some(cur) = was.get(at).filter(|i| new[**i] != usize::MAX) else { return };
    let order: Vec<usize> = was.iter().map(|i| new[*i]).filter(|i| *i != usize::MAX).collect();
    let Some(place) = order.iter().position(|i| *i == new[*cur]) else { return };
    let said: Vec<f64> = kept_file("queue-at").and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().split(' ').filter_map(|t| t.trim().parse().ok()).collect();
    let pos = said.first().copied().unwrap_or(0.0);
    WAITING.with(|w| *w.borrow_mut() = Some((songs.into_iter().flatten().collect(), order, place, v["shuffle"] == true, v["repeat"].as_i64().unwrap_or(0) as i32, pos)));
    music_back(ui);
    with(|p| p.radio = v["radio"] == true);
    let ns = ui.global::<NowState>();
    if let Some(d) = said.get(1).filter(|d| **d > 0.0) { ns.set_duration(*d as f32); }
    ns.set_shuffle(v["shuffle"] == true);
    ns.set_repeat(v["repeat"].as_i64().unwrap_or(0) as i32);
}
fn forget_queue() { for n in ["queue.json", "queue-at"] { if let Some(f) = kept_file(n) { let _ = std::fs::remove_file(f); } } }

/// Goes on with a video's sound only, from second `at`.
pub fn play_video_sound(ui: &AppWindow, v: Value, at: f64) {
    // Music that was on waits, and is there again once you close this.
    let old = with(|p| if p.queue.is_empty() || p.queue.iter().any(|q| q.video) { None } else { Some((p.queue.clone(), p.order.clone(), p.at, p.shuffle, p.repeat, 0.0)) });
    if let Some(mut o) = old { o.5 = AUDIO.get().and_then(|m| m.get_f64("time-pos")).unwrap_or(0.0); WAITING.with(|w| *w.borrow_mut() = Some(o)); }
    ui.global::<NowState>().set_from("".into());
    with(|p| { p.queue = vec![Q { talk: true, video: true, ..q_of_yt(&v) }]; p.shuffle = false; p.radio = false; p.repeat = 0; p.start_at = at; p.waits = None; reorder(p, 0); });
    crate::player::pause_if_open(ui);
    load_current(ui);
    let ns = ui.global::<NowState>();
    ns.set_view("".into());
    ns.set_full(true);
}

/// Back to where the sound belongs: the video's picture (where the sound is now), the podcast or the audiobook.
fn open_origin(ui: &AppWindow) {
    let Some(q) = with(|p| current(p)) else { return };
    let ns = ui.global::<NowState>();
    if let (true, Some(v)) = (q.video, q.yt.clone()) {
        let at = AUDIO.get().and_then(|m| m.get_f64("time-pos")).filter(|t| *t > 0.0).unwrap_or(ns.get_position() as f64);
        stop(ui);
        crate::youtube::play_from(ui, v, Some(at));
        return;
    }
    ns.set_full(false);
    let Some((section, sid)) = engine().and_then(|e| e.app.db.item(q.id)).and_then(|i| Some((i.section.clone(), i.source_id?))) else { return };
    if section == "audiobook" { crate::read::open_page(ui, false, sid); } else { crate::detail::open(ui, sid); }
}

/// Plays YouTube Music songs straight away. `radio`: keep going with YouTube Music's mix after them.
pub fn play_yt(ui: &AppWindow, songs: Vec<Value>, start: usize, at: f64, radio: bool) {
    if songs.is_empty() { return; }
    ui.global::<NowState>().set_from("".into());
    let first = songs.get(start).or(songs.first()).and_then(|v| v["id"].as_str()).unwrap_or("").to_string();
    with(|p| {
        p.queue = songs.iter().map(q_of_yt).collect();
        p.shuffle = false;
        p.radio = radio;
        p.start_at = at; p.waits = None;
        reorder(p, start.min(p.queue.len() - 1));
    });
    crate::player::pause_if_open(ui);
    load_current(ui);
    if radio && !first.is_empty() { add_radio(ui, first); }
}

/// Fills the queue with YouTube Music's radio for a song.
fn add_radio(ui: &AppWindow, video_id: String) {
    let Some(engine) = engine() else { return };
    // (not twice the same; another song goes first: you tapped it after that)
    if with(|p| std::mem::replace(&mut p.more_like, video_id.clone()) == video_id) { return; }
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/ytm/radio/{video_id}"), None).await;
        with(|p| if p.more_like == video_id { p.more_like.clear(); });
        let Ok(r) = r else { return };
        let list: Vec<Value> = r.as_array().cloned().unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            with(|p| {
                let have: std::collections::HashSet<String> = p.queue.iter().filter(|q| !q.vid.is_empty()).map(|q| q.vid.clone()).collect();
                if !(p.radio || goes_on(p)) || !have.contains(&video_id) { return; } // (something else plays by now)
                let before = p.queue.len();
                for v in list.iter().filter(|v| !have.contains(v["id"].as_str().unwrap_or(""))) {
                    p.queue.push(q_of_yt(v));
                    let i = p.queue.len() - 1;
                    p.order.push(i);
                }
                if p.queue.len() == before { p.radio = false; } // nothing it didn't have yet
            });
            show_queue(&ui);
        });
    });
}

/// The download button of a song that isn't in the library.
pub fn remote_state(v: &Value) -> (&'static str, f32) { if let Some(i) = v["item"].as_i64() { crate::get::of_item(i) } else if v["kind"] == "song" || v["kind"] == "video" { crate::get::of_video(v["id"].as_str().unwrap_or("")) } else { ("remote", 0.0) } }

/// A song from YouTube Music in a list (found, picked for you, on an album): its row, with a number of its own as id.
pub fn remote_song(i: usize, v: &Value, current: &str) -> Song {
    let (status, pct) = remote_state(v);
    let mut s = song_of(&q_of_yt(v), None);
    s.id = -1 - i as i32;
    s.status = status.into();
    s.pct = pct;
    s.offline = status == "done";
    s.current = !current.is_empty() && v["id"] == current;
    s
}

/// Updates the download button of a YouTube Music song wherever it's listed.
pub fn show_remote(ui: &AppWindow, video: &str, status: &str, pct: f32) {
    let lists = [(tunes::picks(), ui.global::<MusicState>().get_picks()), (RESULTS.with(|p| p.borrow().clone()), ui.global::<MusicSearchState>().get_results()), (if ui.global::<ListState>().get_remote() { REMOTE.with(|p| p.borrow().clone()) } else { vec![] }, ui.global::<ListState>().get_songs())];
    for (vals, m) in lists {
        for (i, _) in vals.iter().enumerate().filter(|(_, v)| v["id"] == video) {
            if let Some(mut s) = m.row_data(i) { if s.status != status || (s.pct - pct).abs() > 0.005 { s.status = status.into(); s.pct = pct; s.offline = status == "done"; m.set_row_data(i, s); } }
        }
    }
}

pub fn now_loaded() -> Option<i64> { with(|p| p.loaded) }
/// The song in the player: playing, or waiting for Play since Lumen was opened or a video took its place. (Its buttons did nothing
/// then: only the loaded one counted.)
pub fn in_player() -> Option<i64> { with(|p| p.loaded.or(p.waits)) }
/// Some number below `n`.
pub fn random(n: usize) -> usize { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as usize / 1000).unwrap_or(0) % n.max(1) }

/// What's playing (0 = a YouTube Music song that's still being looked up).
pub fn current_item() -> Option<i64> { in_player().filter(|i| *i > 0) }

pub fn song_of(q: &Q, current: Option<i64>) -> Song {
    let mut sub = vec![];
    if !q.artist.is_empty() { sub.push(q.artist.clone()); }
    if !q.album.is_empty() { sub.push(q.album.clone()); }
    Song {
        id: q.id as i32, title: q.title.as_str().into(), sub: sub.join(" · ").into(),
        duration: crate::fmt_duration(q.duration).into(), offline: q.offline, current: current == Some(q.id),
        status: "remote".into(), pct: 0.0,
        image: Default::default(), has_image: false,
    }
}


/// Where a song's picture comes from: the file's own cover if downloaded, else its thumbnail.
pub fn art_path(q: &Q) -> String { if q.video || q.thumb.starts_with("/api/own-cover/") { q.thumb.clone() } else if q.talk { format!("/api/cover/i/{}", q.id) } else if q.offline { format!("/api/music/cover/{}", q.id) } else { q.thumb.clone() } }

// ---------------------------------------------------------------- library

pub fn songs_n(n: i64) -> String { if n == 1 { "1 song".into() } else { format!("{n} songs") } }

fn album_items(engine: &lumen::Embedded, source: i64) -> Vec<Item> {
    let mut v = engine.app.db.items(&ItemQuery { source: Some(source), ..Default::default() }).unwrap_or_default();
    v.sort_by_key(|i| (i.track.unwrap_or(i64::MAX), i.idx));
    v
}

pub fn open_list(ui: &AppWindow, playlist: bool, id: i64) {
    let Some(engine) = engine() else { return };
    let ls = ui.global::<ListState>();
    arrive(ui, Spot::Own(playlist, id));
    let again = ls.get_open() && !ls.get_remote() && ls.get_id() == id as i32 && ls.get_is_playlist() == playlist;
    let liked = playlist && engine.app.db.liked_playlist() == Some(id);
    ls.set_kind(if liked { "liked" } else if playlist { "playlist" } else { "album" }.into());
    ls.set_key(format!("{}{id}", if playlist { "playlist" } else { "album" }).into());
    ls.set_remote(false);
    ls.set_is_playlist(playlist);
    ls.set_id(id as i32);
    if !again {
        tunes::show_shelves(ui, "list", vec![]);
        ls.set_finding(false); ls.set_find_text("".into());
        ls.set_title("".into());
        ls.set_sub("".into());
        ls.set_songs(ModelRc::default());
        ls.set_loading(true);
        no_cover(ui);
        ls.set_open(true);
    }
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let (title, items) = if playlist {
            let r = engine.call("GET", &format!("/api/playlists/{id}"), None).await.unwrap_or(Value::Null);
            let items: Vec<Item> = serde_json::from_value(r["songs"].clone()).unwrap_or_default();
            (r["playlist"]["name"].as_str().unwrap_or("Playlist").to_string(), items)
        } else {
            let t = engine.app.db.source(id).map(|s| s.title).unwrap_or_default();
            (t, album_items(&engine, id))
        };
        let qs: Vec<Q> = items.iter().map(q_of).collect();
        let total: f64 = qs.iter().map(|q| q.duration).sum();
        let artist = {
            let mut c: std::collections::HashMap<&str, usize> = Default::default();
            for q in &qs { if !q.artist.is_empty() { *c.entry(q.artist.as_str()).or_default() += 1; } }
            c.into_iter().max_by_key(|x| x.1).map(|x| x.0.to_string()).unwrap_or_default()
        };
        let mut sub = vec![];
        if !playlist && !artist.is_empty() { sub.push(artist); }
        sub.push(songs_n(qs.len() as i64));
        if total > 0.0 { sub.push(tunes::long(total)); }
        let all_offline = !qs.is_empty() && qs.iter().all(|q| q.offline);
        let current = with(|p| p.loaded);
        let q2 = qs.clone();
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            let ls = ui.global::<ListState>();
            if ls.get_id() != id as i32 || ls.get_is_playlist() != playlist { return; } // (a playlist and an album can have the same number)
            ls.set_loading(false);
            ls.set_title(title.as_str().into());
            ls.set_sub(sub.join(" · ").into());
            ls.set_all_offline(all_offline);
            LIST_ALL.with(|l| *l.borrow_mut() = q2);
            sift(&ui, current);
        });
        // the big cover: of the first song that has one
        let px = ((250.0 * scale) as u32).min(960);
        for q in qs.iter().take(if playlist { 6 } else { 1 }) {
            let mut img = images::load(&engine, &art_path(q), px, px, Slot::Square).await;
            if img.is_none() && !q.thumb.is_empty() { img = images::load(&engine, &q.thumb, px, px, Slot::Square).await; }
            let Some(img) = img else { continue };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if ui.global::<ListState>().get_id() == id as i32 { set_cover(&ui, &img); }
            });
            break;
        }
    });
}

/// Another order for a playlist, for good. (With Undo: the order you made yourself can be worth a lot.)
fn sort_list(ui: &AppWindow) {
    let (i, ls) = (ui.global::<crate::Icons>(), ui.global::<ListState>());
    let id = ls.get_id();
    let rows = vec![crate::menu::row("title", i.get_sort_by_alpha(), "By title"), crate::menu::row("artist", i.get_person(), "By artist"), crate::menu::row("album", i.get_album(), "By album"), crate::menu::row("turn", i.get_swap_horiz(), "Turn it round")];
    crate::menu::open(ui, "Sort them", &ls.get_title(), rows, move |ui, k| {
        let (w, by) = (ui.as_weak(), k.to_string());
        let said = match k { "title" => "Sorted by title", "artist" => "Sorted by artist", "album" => "Sorted by album", _ => "Turned round" };
        crate::rt().spawn(async move { crate::undo::call(w, "POST", &format!("/api/playlists/{id}"), Some(json!({ "order": by })), move |_| said.into(), move |ui| { if ui.global::<ListState>().get_open() && ui.global::<ListState>().get_id() == id { open_list(ui, true, id as i64); } }).await; });
    });
}
/// The songs on the page: all of them, or those with the words you're looking for.
fn sift(ui: &AppWindow, current: Option<i64>) {
    let ls = ui.global::<ListState>();
    let look = lumen::words::Look::new(if ls.get_finding() { ls.get_find_text() } else { Default::default() }.as_str());
    let l: Vec<Q> = LIST_ALL.with(|l| l.borrow().iter().filter(|q| look.none() || look.fits(&format!("{} {} {}", q.title, q.artist, q.album))).cloned().collect());
    LIST_IDS.with(|x| *x.borrow_mut() = l.iter().map(|q| q.id).collect());
    // (an album's songs have numbers instead of pictures)
    crate::rows::set(ui, "list", l.iter().map(|q| song_of(q, current)).collect(), if ls.get_is_playlist() { l.iter().map(crate::rows::Art::of).collect() } else { vec![] });
}
fn find_in_list(ui: &AppWindow, on: bool) {
    let ls = ui.global::<ListState>();
    if ls.get_finding() == on { return; }
    ls.set_find_text("".into());
    ls.set_finding(on);
    sift(ui, now_loaded());
    if !on { ui.invoke_focus_keys(); }
}
fn all_ids() -> Vec<i64> { LIST_ALL.with(|l| l.borrow().iter().map(|q| q.id).collect()) }

fn no_cover(ui: &AppWindow) { ui.global::<ListState>().set_has_cover(false); crate::look::page(ui, "list", None); }
/// The page's cover: big, as the record's label, and as the colours of the page.
fn set_cover(ui: &AppWindow, p: &images::Pixels) {
    let ls = ui.global::<ListState>();
    ls.set_label(p.round().to_image());
    ls.set_cover(p.to_image());
    ls.set_has_cover(true);
    crate::look::page(ui, "list", Some(p));
}

/// A page with songs of the library that isn't an album or playlist ("On this phone").
pub fn open_songs(ui: &AppWindow, kind: &str, title: &str, qs: Vec<Q>) {
    let ls = ui.global::<ListState>();
    arrive(ui, Spot::Songs(kind.into()));
    ls.set_kind(kind.into());
    ls.set_key(kind.into());
    ls.set_remote(false);
    ls.set_is_playlist(false);
    ls.set_loading(false);
    ls.set_id(-2);
    tunes::show_shelves(ui, "list", vec![]);
    ls.set_title(title.into());
    let total: f64 = qs.iter().map(|q| q.duration).sum();
    ls.set_sub(if qs.is_empty() { "".into() } else { format!("{} · {}", songs_n(qs.len() as i64), tunes::long(total)) }.into());
    ls.set_all_offline(!qs.is_empty() && qs.iter().all(|q| q.offline));
    ls.set_finding(false);
    LIST_ALL.with(|l| *l.borrow_mut() = qs.clone());
    LIST_IDS.with(|l| *l.borrow_mut() = qs.iter().map(|q| q.id).collect());
    let cur = now_loaded();
    crate::rows::set(ui, "list", qs.iter().map(|q| song_of(q, cur)).collect(), qs.iter().map(crate::rows::Art::of).collect());
    no_cover(ui);
    let hue = match kind { "phone" => Some((168.0, 0.95)), "lately" => Some((262.0, 1.0)), "liked" => Some((352.0, 1.0)), _ => None };
    crate::look::page_hue(ui, "list", hue);
    ls.set_open(true);
}

// ---------------------------------------------------------------- playing

/// Plays a list of songs from `start` (shuffled if asked).
pub fn play_ids(ui: &AppWindow, ids: Vec<i64>, start: usize, shuffle: bool) {
    let Some(engine) = engine() else { return };
    let mut queue: Vec<Q> = ids.iter().filter_map(|id| engine.app.db.item(*id)).map(|i| q_of(&i)).collect();
    if queue.is_empty() { return; }
    // Without internet only what's on the phone can play.
    let mut start = start;
    if crate::net::off() {
        start = queue.iter().take(start.min(queue.len())).filter(|q| q.offline).count();
        queue.retain(|q| q.offline);
        if queue.is_empty() { crate::toast(ui.as_weak(), "No internet, and none of these are on your phone".into()); return; }
        start = start.min(queue.len() - 1);
    }
    ui.global::<NowState>().set_from("".into());
    with(|p| {
        p.queue = queue;
        p.shuffle = shuffle;
        p.radio = false;
        p.start_at = 0.0; // (what waited in the bar had its own place)
        p.waits = None;
        reorder(p, start.min(p.queue.len() - 1));
    });
    crate::player::pause_if_open(ui);
    load_current(ui);
}

/// What plays came from the open page (its record turns, its button says Pause).
fn from_list(ui: &AppWindow) { let k = ui.global::<ListState>().get_key(); ui.global::<NowState>().set_from(k); }

fn named(e: &lumen::Embedded, list: i32) -> String { e.app.db.playlists().iter().find(|p| p["id"].as_i64() == Some(list as i64)).and_then(|p| p["name"].as_str()).unwrap_or("the playlist").to_string() }
/// What's in the list, to see whether it's still the same one.
fn ids_of(p: &Player) -> Vec<(i64, String)> { p.queue.iter().map(|q| (q.id, q.title.clone())).collect() }
/// Moves a song in what's up next from one row to another; the one that plays stays the one that plays. Without shuffle the
/// list itself goes along, or it would be in its old place again once you turn shuffle on and off.
fn shift(p: &mut Player, a: usize, b: usize) -> bool {
    if a >= p.order.len() || b >= p.order.len() || a == b { return false; }
    let x = p.order.remove(a);
    p.order.insert(b, x);
    p.at = if p.at == a { b } else if a < p.at && p.at <= b { p.at - 1 } else if b <= p.at && p.at < a { p.at + 1 } else { p.at };
    in_step(p);
    true
}
/// Songs like the last one come after it when a list is over. Not on mobile data after songs from your phone: that would cost
/// data where the list itself didn't.
fn goes_on(p: &Player) -> bool {
    p.repeat == 0 && crate::settings::music_goes_on()
        && p.order.last().and_then(|i| p.queue.get(*i)).is_some_and(|q| !q.talk && !q.video && !q.vid.is_empty() && !(q.offline && lumen::jobs::METERED.load(std::sync::atomic::Ordering::Relaxed)))
}
/// The list in the order it plays in (only without shuffle).
fn in_step(p: &mut Player) {
    if p.shuffle || p.order.len() != p.queue.len() { return; }
    p.queue = p.order.iter().filter_map(|i| p.queue.get(*i).cloned()).collect();
    p.order = (0..p.queue.len()).collect();
}

/// Builds the play order: in order, or the current song first then the rest shuffled.
fn reorder(p: &mut Player, first: usize) {
    let n = p.queue.len();
    p.order = (0..n).collect();
    if p.shuffle {
        p.order.retain(|i| *i != first);
        // Fisher–Yates with a time seed (no extra crates)
        let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
        for i in (1..p.order.len()).rev() {
            seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
            p.order.swap(i, (seed % (i as u64 + 1)) as usize);
        }
        p.order.insert(0, first);
        p.at = 0;
    } else {
        p.at = first;
    }
}

fn current(p: &Player) -> Option<Q> { p.order.get(p.at).and_then(|i| p.queue.get(*i)).cloned() }

fn load_current(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let Some(m) = audio() else { crate::toast(ui.as_weak(), "Music can't play on this phone (no audio player)".into()); return };
    let Some(q) = with(|p| current(p)) else { return };
    let turn = with(|p| { p.turn += 1; p.back_at = None; p.loaded = Some(q.id); p.lyrics.clear(); p.synced = false; p.art_file.clear(); p.turn });
    let is_turn = move || with(|p| p.turn) == turn;
    let by_itself = with(|p| { p.came = std::mem::take(&mut p.by_itself); if !p.came { p.fails = 0; } p.came });
    // Nearly at the end of the mix: more of it. At the last song of a list: songs like it, if you want that.
    let last = with(|p| {
        let left = p.order.len().saturating_sub(p.at);
        (p.radio && left <= 3 && !q.vid.is_empty() || left <= 1 && goes_on(p)).then(|| p.order.last().and_then(|i| p.queue.get(*i)).map(|q| q.vid.clone())).flatten()
    });
    if let Some(v) = last.filter(|v| !v.is_empty()) { add_radio(ui, v); }
    // The player went on to this one by itself: it plays already. Otherwise the song before it stops now, not when the new one is ready.
    let on = with(|p| p.ahead.take().is_some_and(|a| a.ready && p.came && a.at == p.at && a.id == q.id)) && !crate::cast::on() && m.get_flag("idle-active") == Some(false);
    let _ = m.command(&[if on { "playlist-clear" } else { "stop" }]);
    let mut start_at = with(|p| std::mem::take(&mut p.start_at));
    // The next one instead of the one that waited in the bar: that place wasn't in this song. (It began past its end once.)
    if with(|p| p.waits.take()).is_some_and(|w| w != q.id) { start_at = 0.0; }
    if q.talk && start_at == 0.0 {
        if let Some(i) = engine.app.db.item(q.id).filter(|i| !i.watched && i.position > 10.0) { start_at = (i.position - back_a_bit((lumen::db::now() - i.last_played).max(0) as f64)).max(0.0); }
    }
    let speed = if q.talk && !q.video { talk_speed() } else { 1.0 };
    let _ = m.set("speed", &format!("{speed}"));
    if q.talk { let _ = m.set("audio-pitch-correction", "yes"); colour(ui, &m, 0, [0; 5]); } else { song_sound(ui, &m); }
    let ns = ui.global::<NowState>();
    ns.set_has(true);
    ns.set_title(q.title.as_str().into());
    ns.set_artist(q.artist.as_str().into());
    ns.set_album(q.album.as_str().into());
    ns.set_talk(q.talk);
    ns.set_chapters(0);
    ns.set_chapter("".into());
    with(|p| p.chapters.clear());
    ns.set_about(q.talk && engine.app.db.about(q.id).len() > 1);
    let kind = kind_of(&q);
    if ns.get_kind() != kind { ns.set_has_cover(false); }
    ns.set_kind(kind.into());
    crate::look::small(ui);
    if ns.get_full() { crate::look::refresh(ui, true); }
    ns.set_speed(speed as f32);
    if q.talk && ns.get_view() == "lyrics" { ns.set_view("".into()); }
    ns.set_loading(!on);
    ns.set_playing(true);
    ns.set_position(start_at as f32);
    ns.set_duration(q.duration as f32);
    ns.set_lyrics(ModelRc::default());
    ns.set_lyric_line(-1);
    ns.set_lyrics_note("Looking for lyrics…".into());
    ns.set_liked(q.id > 0 && engine.app.db.is_liked(q.id));
    show_queue(ui);
    mark_current(ui);
    // An audiobook in parts: how long the parts are that you didn't play yet, for "left in the book".
    if kind == "book" {
        let ids: Vec<i64> = with(|p| p.queue.iter().filter(|q| q.offline && q.duration <= 0.0).map(|q| q.id).collect());
        if !ids.is_empty() {
            let e = engine.clone();
            crate::rt().spawn(async move { for id in ids { if let Some(d) = lumen::music::length_of(&e.app, id).await { with(|p| for q in p.queue.iter_mut().filter(|q| q.id == id) { q.duration = d; }); } } });
        }
    }
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    let yt_song = q.yt.clone();
    crate::rt().spawn(show_cover(engine.clone(), w.clone(), q.clone(), scale, turn));
    crate::rt().spawn(async move {
        let mut q = q;
        // A YouTube Music song: its library item first (one local step), so history, lyrics and downloads work.
        if let (0, Some(v)) = (q.id, yt_song) {
            let body = json!({ "id": v["id"], "title": v["title"], "artist": v["artist"], "album": v["album"], "thumb": v["thumb"], "duration": q.duration, "audio": !q.video, "channel": v["channel"] });
            match engine.call("POST", "/api/yt/open", Some(body)).await.ok().and_then(|o| o["item"].as_i64()) {
                Some(item) => {
                    let old = q.title.clone();
                    let vid = v["id"].clone();
                    with(|p| {
                        if p.turn == turn { p.loaded = Some(item); }
                        for x in p.queue.iter_mut().filter(|x| x.id == 0 && x.title == old && x.yt.as_ref().is_some_and(|y| y["id"] == vid)) { x.id = item; }
                    });
                    if !is_turn() { return; }
                    q.id = item;
                    let w = w.clone();
                    let _ = slint::invoke_from_event_loop(move || { if let (Some(ui), Some(e)) = (w.upgrade(), self::engine()) { show_queue(&ui); mark_current(&ui); if is_turn() { ui.global::<NowState>().set_liked(e.app.db.is_liked(item)); } } });
                }
                None => { if is_turn() { crate::toast(w.clone(), format!("Couldn't play “{}”", q.title)); } return; }
            }
        }
        let there = crate::cast::on();
        if there { let (id, w) = (q.id, w.clone()); let _ = w.upgrade_in_event_loop(move |_| if is_turn() { crate::cast::song(id, start_at) }); }
        if on { engine.app.db.touch_played(q.id); }
        let mut src = if there || on { Ok(Value::Null) } else { engine.call("POST", &format!("/api/items/{}/source", q.id), q.video.then(|| json!({ "sound": true }))).await };
        if src.is_err() && is_turn() { // once more: the internet or YouTube may just have hiccuped
            tokio::time::sleep(Duration::from_millis(1200)).await;
            if is_turn() { src = engine.call("POST", &format!("/api/items/{}/source", q.id), q.video.then(|| json!({ "sound": true }))).await; }
        }
        match src {
            Ok(_) if there || on => if !is_turn() { return; },
            Ok(src) => {
                if !is_turn() { return; }
                // A song from another list was found on YouTube Music just now: its cover and its number.
                if q.vid.is_empty() && !q.talk && !q.offline { if let Some(n) = engine.app.db.item(q.id).map(|i| q_of(&i)).filter(|n| !n.vid.is_empty()) {
                    with(|p| for x in p.queue.iter_mut().filter(|x| x.id == n.id) { *x = n.clone(); });
                    let (w2, w3, n2) = (w.clone(), w.clone(), n.clone());
                    let e = engine.clone();
                    crate::rt().spawn(show_cover(e, w3, n2, scale, turn));
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w2.upgrade() { if is_turn() { ui.global::<NowState>().set_album(n.album.as_str().into()); show_queue(&ui); mark_current(&ui); } } });
                } }
                let url = src["url"].as_str().unwrap_or("").to_string();
                let _ = m.set("start", &if start_at > 1.0 { format!("{start_at}") } else { "none".to_string() });
                let _ = m.set("user-agent", src["user_agent"].as_str().filter(|u| !u.is_empty()).unwrap_or("Mozilla/5.0 (Linux; Android 14) Lumen"));
                let _ = m.command(&["loadfile", &url, "replace"]);
                let _ = m.set("pause", "no");
                if src["duration"].as_f64().is_some_and(|d| d > 0.0) {
                    let d = src["duration"].as_f64().unwrap() as f32;
                    let w = w.clone();
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ui.global::<NowState>().set_duration(d); } });
                }
            }
            Err(_) if !is_turn() => return,
            Err(e) => {
                let why = e.to_string();
                // An account would help: asks for it, and goes on with this song afterwards.
                let sign_in = lumen::yt::wants_sign_in(&why);
                let why = why.split('\n').next().unwrap_or("").to_string();
                crate::toast(w.clone(), format!("Couldn't play “{}”: {why}", q.title));
                if sign_in {
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = w.upgrade() else { return };
                        if !is_turn() { return; }
                        ui.global::<NowState>().set_loading(false);
                        ui.global::<NowState>().set_playing(false);
                        with(|p| p.after_sign_in = true);
                        crate::account::ask_now(&ui, "music");
                    });
                    return;
                }
                if by_itself && passes_over() {
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { if is_turn() { step(&ui, true, false); } } });
                    return;
                }
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ui.global::<NowState>().set_loading(false); ui.global::<NowState>().set_playing(false); } });
                return;
            }
        }
        // The next song's link ahead, so it follows without a pause.
        if let Some(n) = with(|p| p.order.get(p.at + 1).and_then(|i| p.queue.get(*i)).cloned()).filter(|n| !n.offline && !n.talk) {
            let vid = n.yt.as_ref().and_then(|y| y["id"].as_str().map(String::from));
            let e = engine.clone();
            crate::rt().spawn(async move {
                tokio::time::sleep(Duration::from_secs(8)).await;
                if !is_turn() { return; }
                // (one from another list is looked up on YouTube Music first)
                let vid = match (vid, e.app.db.item(n.id)) { (Some(v), _) => Some(v), (None, Some(i)) => lumen::lists::real(&e.app, i).await.ok().and_then(|i| lumen::yt::video_id(&i.url)), _ => None };
                if let Some(vid) = vid { let _ = lumen::yt::stream(&e.app, &vid, true).await; }
            });
        }
        if q.talk { return; }
        words_of(engine, w, q.id).await;
    });
}

/// Fetches a song's words, and shows them if it's still the one in the player.
async fn words_of(engine: Arc<lumen::Embedded>, w: slint::Weak<AppWindow>, id: i64) {
    let lyr = engine.call("GET", &format!("/api/music/lyrics/{}", id), None).await.unwrap_or(Value::Null);
    let (lines, synced) = parse_lyrics(&lyr);
    let shown: Vec<SharedString> = lines.iter().map(|l| SharedString::from(l.1.as_str())).collect();
    with(|p| if p.loaded.or(p.waits) == Some(id) { p.lyrics = lines; p.synced = synced; });
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = w.upgrade() else { return };
        if in_player() != Some(id) { return; }
        let ns = ui.global::<NowState>();
        ns.set_lyrics_note(if !shown.is_empty() { "" } else if lyr["instrumental"] == true { "This song has no words" } else if lyr["unreachable"] == true { "The lyrics come from the internet (lrclib.net), and that can't be reached now" } else { "No lyrics found for this song" }.into());
        ns.set_lyrics(model(shown));
    });
}

/// One that won't play is passed over, but not a whole list of them: then it isn't the song.
fn passes_over() -> bool { with(|p| { p.fails += 1; p.fails < 5 && p.repeat != 2 && p.order.len() > 1 }) }

/// The times in front of a line of an .lrc file ("[01:12.30][02:40.10]the same words twice"), and its words.
fn lrc_line(line: &str) -> (Vec<f64>, String) {
    let (mut times, mut rest) = (vec![], line.trim());
    while let Some((ts, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
        let Some(t) = ts.split_once(':').and_then(|(m, s)| Some(m.trim().parse::<f64>().ok()? * 60.0 + s.trim().replace(':', ".").parse::<f64>().ok()?)) else { break };
        times.push(t);
        rest = after.trim_start();
    }
    // (some have a time for each word: "<00:12.30>")
    let mut words = String::new();
    let mut l = rest;
    while let Some(a) = l.find('<') {
        words.push_str(&l[..a]);
        match l[a..].find('>') { Some(b) if l[a + 1..a + b].bytes().all(|c| c.is_ascii_digit() || c == b':' || c == b'.') => l = &l[a + b + 1..], _ => { words.push('<'); l = &l[a + 1..]; } }
    }
    words.push_str(l);
    (times, words.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn parse_lyrics(v: &Value) -> (Vec<(f64, String)>, bool) {
    if let Some(s) = v["synced"].as_str().filter(|s| !s.trim().is_empty()) {
        // "[offset:+500]": everything half a second earlier
        let early = s.lines().find_map(|l| l.trim().strip_prefix("[offset:")?.strip_suffix(']')?.trim().trim_start_matches('+').parse::<f64>().ok()).unwrap_or(0.0) / 1000.0;
        let mut out: Vec<(f64, String)> = s.lines().map(lrc_line).flat_map(|(times, words)| times.into_iter().map(move |t| ((t - early).max(0.0), if words.is_empty() { "♪".to_string() } else { words.clone() }))).collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.dedup_by(|b, a| b.1 == "♪" && a.1 == "♪");
        if out.iter().any(|l| l.1 != "♪") { return (out, true); }
    }
    let plain = v["plain"].as_str().unwrap_or("");
    (plain.lines().map(|l| (0.0, l.to_string())).collect(), false)
}

fn show_queue(ui: &AppWindow) {
    let (qs, at, shuffle, repeat, cur) = with(|p| {
        let qs: Vec<Q> = p.order.iter().filter_map(|i| p.queue.get(*i).cloned()).collect();
        (qs, p.at, p.shuffle, p.repeat, p.loaded)
    });
    let ns = ui.global::<NowState>();
    crate::rows::set(ui, "queue", qs.iter().map(|q| song_of(q, cur)).collect(), qs.iter().map(crate::rows::Art::of).collect());
    ns.set_index(at as i32);
    ns.set_can_go_on(with(|p| !p.radio && p.repeat == 0 && p.order.last().and_then(|i| p.queue.get(*i)).is_some_and(|q| !q.talk && !q.video && !q.vid.is_empty())));
    ns.set_goes_on(crate::settings::music_goes_on());
    ns.set_shuffle(shuffle);
    ns.set_repeat(repeat);
}

/// The playing song's cover: big, as a record's label, blurred for the player's ground, in the page's colours, and as a file
/// for the lock screen. Doesn't wait for the song itself.
async fn show_cover(engine: Arc<lumen::Embedded>, w: slint::Weak<AppWindow>, q: Q, scale: f32, turn: u64) {
    let is_turn = move || with(|p| p.turn) == turn;
    let px = ((380.0 * scale) as u32).min(1300);
    let path = art_path(&q);
    let mut bytes = images::bytes(&engine, &path, px).await.ok();
    if bytes.is_none() && !q.thumb.is_empty() { bytes = images::bytes(&engine, &q.thumb, px).await.ok(); }
    if !is_turn() { return; }
    if let Some(b) = bytes {
        // (each song a file of its own name: Android's side only looks at a name it hasn't seen)
        let dir = engine.app.data.join("tmp");
        let file = dir.join(format!("now-playing-{turn}.jpg"));
        let _ = std::fs::create_dir_all(&dir);
        for old in std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("now-playing")) { let _ = std::fs::remove_file(old.path()); }
        if let Some((img, _one)) = images::decode(&b) {
            let _ = img.thumbnail(512, 512).to_rgb8().save(&file);
            if is_turn() { with(|p| { p.art_file = file.to_string_lossy().into(); p.last_media = (false, -1); }); }
        }
        // Everything in its own shape: a wide video, a tall book, a square song or podcast.
        let (pw, ph, slot) = match kind_of(&q) { "video" => (px, px * 9 / 16, Slot::Shaped), "book" => (px / 3, px / 2, Slot::Shaped), _ => (px, px, Slot::Square) };
        let mut img = images::load(&engine, &path, pw, ph, slot).await;
        if img.is_none() && !q.thumb.is_empty() { img = images::load(&engine, &q.thumb, pw, ph, slot).await; }
        if let Some(img) = img {
            let w = w.clone();
            let i2 = img.clone();
            let (round, back) = tokio::task::spawn_blocking(move || (i2.round(), i2.blurred())).await.unwrap_or_else(|_| (img.clone(), img.clone()));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if is_turn() {
                    let ns = ui.global::<NowState>();
                    ns.set_cover(img.to_image());
                    ns.set_label(round.to_image());
                    ns.set_backdrop(back.to_image());
                    ns.set_has_cover(true);
                    crate::look::page(&ui, "song", Some(&img));
                }
            });
        }
    } else {
        let w = w.clone();
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade().filter(|_| is_turn()) { ui.global::<NowState>().set_has_cover(false); crate::look::page(&ui, "song", None); } });
    }
}

/// Highlights the playing song in every list.
pub fn mark_current(ui: &AppWindow) {
    let cur = with(|p| p.loaded).map(|x| x as i32);
    for m in [ui.global::<MusicState>().get_songs(), ui.global::<ListState>().get_songs(), ui.global::<NowState>().get_queue()] {
        for i in 0..m.row_count() {
            if let Some(mut s) = m.row_data(i) {
                let c = Some(s.id) == cur;
                if s.current != c { s.current = c; m.set_row_data(i, s); }
            }
        }
    }
    // Rows that aren't library songs: by the YouTube id.
    let vid = with(|p| current(p).and_then(|q| q.yt).and_then(|y| y["id"].as_str().map(String::from))).unwrap_or_default();
    let mark = |vals: Vec<Value>, m: ModelRc<Song>| for (i, v) in vals.iter().enumerate() {
        if let Some(mut s) = m.row_data(i) { let c = !vid.is_empty() && v["id"] == vid.as_str(); if s.current != c { s.current = c; m.set_row_data(i, s); } }
    };
    mark(tunes::picks(), ui.global::<MusicState>().get_picks());
    mark(RESULTS.with(|p| p.borrow().clone()), ui.global::<MusicSearchState>().get_results());
    if ui.global::<ListState>().get_remote() { mark(REMOTE.with(|p| p.borrow().clone()), ui.global::<ListState>().get_songs()); }
}

fn step(ui: &AppWindow, forward: bool, by_user: bool) {
    let go = with(|p| {
        if p.order.is_empty() { return false; }
        if !by_user && p.repeat == 2 { return true; }
        if forward {
            if p.at + 1 < p.order.len() { p.at += 1; true }
            else if p.repeat == 1 || by_user { p.at = 0; p.repeat == 1 || by_user && p.order.len() > 1 }
            else { false }
        } else if p.at > 0 { p.at -= 1; true } else { true }
    });
    if go { with(|p| p.by_itself = !by_user); load_current(ui); } else {
        // end of the queue
        if let Some(m) = AUDIO.get() { let _ = m.set("pause", "yes"); }
        ui.global::<NowState>().set_playing(false);
    }
}

pub fn pause() {
    if let Some(m) = AUDIO.get() { let _ = m.set("pause", "yes"); }
}

/// Stops when what's playing is about to leave the library.
pub fn stop_if(ui: &AppWindow, ids: &[i64]) { if in_player().is_some_and(|l| ids.contains(&l)) { stop(ui); } }

fn stop(ui: &AppWindow) {
    let video = with(|p| current(p).is_some_and(|q| q.video));
    forget_queue();
    if crate::cast::sound_on() { crate::cast::stop(); }
    if let Some(m) = AUDIO.get() { let _ = m.command(&["stop"]); }
    with(|p| { *p = Player { turn: p.turn + 1, ..Default::default() }; });
    let ns = ui.global::<NowState>();
    ns.set_has(false);
    ns.set_full(false);
    ns.set_playing(false);
    ns.set_sleep_min(0);
    ns.set_sleep_end(false);
    if let Some(m) = AUDIO.get() { let _ = m.set("volume", "100"); }
    crate::jvm::media_stop();
    mark_current(ui);
    if video { music_back(ui); }
}

/// It goes on on a TV or speaker: quiet here.
pub fn to_tv() { if let Some(m) = AUDIO.get() { let _ = m.command(&["stop"]); } with(|p| p.last_media = (false, -1)); }
/// Back from there: goes on here, or waits at the same place.
pub fn from_tv(ui: &AppWindow, at: f64, plays: bool) {
    let ns = ui.global::<NowState>();
    if !ns.get_has() { return; }
    if plays { with(|p| { p.start_at = at; p.waits = None; }); load_current(ui); return; }
    with(|p| { p.back_at = Some(at); p.last_media = (true, -1); });
    ns.set_loading(false);
    ns.set_playing(false);
}
/// A song there is over: the next one of the queue.
pub fn song_ended(ui: &AppWindow) {
    let ns = ui.global::<NowState>();
    if with(|p| std::mem::take(&mut p.sleep_end_of_song)) { ns.set_playing(false); ns.set_sleep_min(0); ns.set_sleep_end(false); return; }
    step(ui, true, false);
}

/// The next chapter inside this file, or the start of this one (just begun: the one before). False: there are none.
fn to_chapter(ui: &AppWindow, on: bool) -> bool {
    let pos = ui.global::<NowState>().get_position() as f64;
    let Some(to) = with(|p| {
        let l = &p.chapters;
        if on { l.iter().find(|c| c.0 > pos + 0.3).map(|c| c.0) } else { l.iter().rev().find(|c| c.0 < pos - 3.0).or(l.first().filter(|_| pos > 0.5)).map(|c| c.0) }
    }) else { return false };
    seek_to(to);
    true
}
/// Pressing play after a while: a few seconds earlier, for something that's told.
fn after_a_break(ui: &AppWindow, m: &Mpv) {
    if !ui.global::<NowState>().get_talk() { return; }
    let back = with(|p| p.paused_at.take()).map_or(0.0, |t| back_a_bit(t.elapsed().as_secs_f64()));
    if back > 0.0 { let _ = m.command(&["seek", &format!("-{back}"), "relative"]); }
}
/// An audiobook in parts: "3 h 10 min left in the book" (when it's known how long the parts are).
fn book_left(p: &Player, left: f64) -> String {
    let rest: Option<f64> = p.order.iter().skip(p.at + 1).map(|i| p.queue.get(*i).map(|q| q.duration).filter(|d| *d > 0.0)).sum();
    match rest { Some(r) if p.order.len() > 1 => { let min = ((left.max(0.0) + r) / 60.0).round() as i64; if min >= 60 { format!("{} h {} min left in the book", min / 60, min % 60) } else { format!("{} min left in the book", min.max(1)) } } _ => String::new() }
}
fn seek_to(to: f64) { if crate::cast::sound_on() { crate::cast::jump_to(to); } else if let Some(m) = AUDIO.get() { let _ = m.command(&["seek", &format!("{to:.2}"), "absolute"]); } }
/// The chapters of an audiobook in one file.
fn show_chapters(ui: &AppWindow) {
    let l = with(|p| p.chapters.clone());
    let (ns, ic) = (ui.global::<NowState>(), ui.global::<crate::Icons>());
    let now = l.iter().rposition(|c| c.0 <= ns.get_position() as f64 + 0.3);
    let rows = l.iter().enumerate().map(|(i, c)| crate::menu::row2(&i.to_string(), if Some(i) == now { ic.get_graphic_eq() } else { ic.get_play_arrow() }, &c.1, &if c.0 < 1.0 { "0:00".to_string() } else { crate::fmt_duration(c.0) })).collect();
    crate::menu::open(ui, "Chapters", &ns.get_title(), rows, move |_, k| if let Some(c) = k.parse::<usize>().ok().and_then(|i| l.get(i)) { seek_to(c.0); });
}

/// Events from the audio mpv (end of song → next) — runs on its own thread.
fn events(w: slint::Weak<AppWindow>, m: Arc<Mpv>) {
    let mut over: Option<Instant> = None;
    std::thread::Builder::new().name("music-events".into()).spawn(move || loop {
        match m.next_event(1.0) {
            Some(Event::Shutdown) => break,
            Some(Event::EndFile { reason: 0, .. }) => {
                over = Some(Instant::now());
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    let ns = ui.global::<NowState>();
                    // It stops long before its end: the connection broke off. Asked for again from there, once at the same place.
                    let (at, dur) = (ns.get_position() as f64, ns.get_duration() as f64);
                    let of = engine().zip(with(|p| current(p))).filter(|_| crate::player::too_early(at, dur)).map(|(e, q)| { let there = e.app.db.item(q.id).is_some_and(|i| i.status == "done"); (q, there) });
                    if let Some((q, on_phone)) = of {
                        let again = with(|p| { let a = p.broke.0 == q.id && (at - p.broke.1).abs() < 5.0; p.broke = (q.id, at); a });
                        eprintln!("music: broke off at {at:.1} of {dur:.1} s{}", if again { ", again" } else { "" });
                        if !on_phone && !again { with(|p| { p.start_at = at; p.waits = None; }); return load_current(&ui); }
                        if ns.get_talk() && at < dur * 0.9 {
                            save_place(q.id, at, dur, false);
                            crate::toast(ui.as_weak(), format!("“{}” stops here: {}", q.title, if on_phone { "the rest of the file is missing" } else { "the rest doesn't come in" }));
                            ns.set_playing(false);
                            return;
                        }
                    }
                    if ns.get_talk() { if let Some(id) = with(|p| p.loaded) { save_place(id, at, dur, true); } }
                    if with(|p| { let s = p.sleep_end_of_song; p.sleep_end_of_song = false; s }) {
                        pause(); ui.global::<NowState>().set_playing(false); ui.global::<NowState>().set_sleep_min(0); ui.global::<NowState>().set_sleep_end(false); return;
                    }
                    step(&ui, true, false);
                });
            }
            Some(Event::EndFile { reason: 4, error }) => {
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let (Some(ui), Some(engine)) = (w.upgrade(), engine()) else { return };
                    let Some((q, again)) = with(|p| { let q = current(p)?; let again = p.again == p.turn; Some((q, again)) }) else { return };
                    let vid = q.yt.as_ref().and_then(|y| y["id"].as_str().map(String::from)).or_else(|| engine.app.db.item(q.id).and_then(|i| lumen::yt::video_id(&i.url)));
                    // YouTube's links sometimes stop working: get new ones and go on, once, without bothering you.
                    if let (Some(v), false) = (&vid, again) {
                        lumen::yt::forget(v);
                        let at = ui.global::<NowState>().get_position() as f64;
                        with(|p| { p.start_at = if at > 1.0 { at } else { 0.0 }; p.waits = None; p.again = p.turn + 1; });
                        return load_current(&ui);
                    }
                    let why = if vid.is_some() { "YouTube didn't hand it over".to_string() } else { error.map(|e| crate::player::plainly(&e)).unwrap_or_default() };
                    crate::toast(ui.as_weak(), format!("Couldn't play “{}”{}{why}", q.title, if why.is_empty() { "" } else { ": " }));
                    if with(|p| p.came) && passes_over() { return step(&ui, true, false); }
                    ui.global::<NowState>().set_loading(false);
                    ui.global::<NowState>().set_playing(false);
                });
            }
            Some(Event::FileLoaded) => {
                let _ = m.set("start", "none");
                with(|p| p.fails = 0);
                let w = w.clone();
                let l: Value = m.get_string("chapter-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
                let l: Vec<(f64, String)> = l.as_array().into_iter().flatten().enumerate().map(|(i, c)| (c["time"].as_f64().unwrap_or(0.0), crate::player::chapter_name(c["title"].as_str().unwrap_or(""), i))).collect();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    let ns = ui.global::<NowState>();
                    ns.set_loading(false);
                    let l = if !ns.get_talk() { vec![] } else if l.len() > 1 { l } else {
                        // No chapters in the file: the times in what's written with the episode.
                        with(|p| current(p)).filter(|q| !q.video).and_then(|q| Some(lumen::news::times(&engine()?.app.db.about(q.id), q.duration))).unwrap_or_default()
                    };
                    ns.set_chapters(l.len() as i32);
                    with(|p| p.chapters = l);
                });
            }
            Some(Event::PlaybackRestart) => {
                if let Some(t) = over.take() { eprintln!("music: the next song {} ms after the last one", t.elapsed().as_millis()); }
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ui.global::<NowState>().set_loading(false); } });
            }
            _ => {}
        }
    }).ok();
}

/// The sleep timer: this many seconds before the end it starts to get softer.
const SOFTER: f64 = 15.0;

/// Every 250 ms: position, lyrics line, notification, button presses, sleep timer.
/// Songs of an imported list that were found on YouTube Music in the meantime: their covers and albums.
fn found(ui: &AppWindow) {
    let ids = std::mem::take(&mut *lumen::lists::FOUND.lock());
    if ids.is_empty() { return; }
    let (Some(e), ls) = (engine(), ui.global::<ListState>()) else { return };
    let current = with(|p| p.loaded);
    for id in ids {
        let Some(q) = e.app.db.item(id).map(|i| q_of(&i)) else { continue };
        let at = with(|p| { for x in p.queue.iter_mut().filter(|x| x.id == id) { *x = q.clone(); } p.order.iter().position(|i| p.queue.get(*i).is_some_and(|x| x.id == id)) });
        if let Some(row) = at { crate::rows::changed(ui, "queue", row, song_of(&q, current), crate::rows::Art::of(&q)); }
        if !ls.get_open() || ls.get_remote() { continue; }
        if let Some(row) = LIST_IDS.with(|l| l.borrow().iter().position(|x| *x == id)) { crate::rows::changed(ui, "list", row, song_of(&q, current), crate::rows::Art::of(&q)); }
    }
    crate::rows::ask(ui);
    // (nothing had a cover yet: now there may be one for the page)
    if ls.get_open() && !ls.get_remote() && ls.get_is_playlist() && !ls.get_has_cover() && !ls.get_sorting() { open_list(ui, true, ls.get_id() as i64); }
}

fn tick(ui: &AppWindow) {
    found(ui);
    let Some(m) = AUDIO.get().cloned() else { return };
    let ns = ui.global::<NowState>();
    // presses from the notification, lock screen or headphones
    let there = crate::cast::on();
    while let Some(press) = crate::jvm::media_poll() {
        if there { crate::cast::press(ui, &press); continue; }
        match press.as_str() {
            // (nothing loaded: it's waiting in the bar, since a video closed or the queue ended)
            "play" => { with(|p| p.focus_paused = false); if m.get_f64("time-pos").is_none() && !ns.get_loading() { if !ns.get_playing() { ns.invoke_toggle(); } } else { after_a_break(ui, &m); let _ = m.set("pause", "no"); } }
            "pause" => { let _ = m.set("pause", "yes"); with(|p| p.focus_paused = false); }
            // a call or another app's sound: pause, and carry on when it's over (if we were playing)
            "focus-pause" => { if m.get_flag("pause") == Some(false) { let _ = m.set("pause", "yes"); with(|p| p.focus_paused = true); } }
            "resume-after-focus" => { if with(|p| std::mem::take(&mut p.focus_paused)) { let _ = m.set("pause", "no"); } }
            "next" => step(ui, true, true),
            "previous" => ns.invoke_previous(),
            "stop" => { stop(ui); return; }
            "like" => { ns.invoke_like(); with(|p| p.last_media = (false, -1)); }
            // The card was swiped away: it waits in Lumen, where it was.
            "away" => { let _ = m.set("pause", "yes"); crate::jvm::media_stop(); with(|p| p.last_media = (false, (m.get_f64("time-pos").unwrap_or(0.0) as i64) / 5)); }
            s if s.starts_with("skip:") => { let _ = m.command(&["seek", &s[5..], "relative"]); with(|p| p.last_media = (false, -1)); }
            s if s.starts_with("seek:") => { if let Ok(ms) = s[5..].parse::<f64>() { let _ = m.command(&["seek", &format!("{}", ms / 1000.0), "absolute"]); } }
            _ => {}
        }
    }
    if !ns.get_has() || there && !crate::cast::sound_on() { return; }
    // (on a TV or speaker, crate::cast fills these in)
    let (pos, dur, paused) = if there { (ns.get_position() as f64, ns.get_duration() as f64, !ns.get_playing()) }
        else { (m.get_f64("time-pos").or(with(|p| p.back_at)).unwrap_or(if m.get_flag("idle-active").unwrap_or(false) { ns.get_position() as f64 } else { 0.0 }), // (over: it stays where it ended)
             m.get_f64("duration").unwrap_or(ns.get_duration() as f64), with(|p| p.back_at).is_some() || m.get_flag("pause").unwrap_or(true)) };
    if !there {
        // (it has just gone on to the next song: `events` tells in a moment, and this is already that song's place)
        if with(|p| p.ahead.as_ref().is_some_and(|a| a.ready)) && m.get_f64("playlist-pos").unwrap_or(0.0) > 0.0 { return; }
        hand_over(&m, !paused && !ns.get_loading() && pos > 0.5 && dur > 1.0 && dur - pos < 20.0);
    }
    ns.set_position(pos as f32);
    if dur > 0.0 { ns.set_duration(dur as f32); }
    if ns.get_chapters() > 0 {
        let c = with(|p| p.chapters.iter().rev().find(|c| c.0 <= pos + 0.3).map(|c| c.1.clone())).unwrap_or_default();
        if ns.get_chapter() != c.as_str() { ns.set_chapter(c.into()); }
    }
    with(|p| if !paused { p.paused_at = None } else if p.paused_at.is_none() { p.paused_at = Some(Instant::now()) });
    // (nothing loaded: the one that couldn't be played doesn't play, whatever its button says)
    let idle = !there && m.get_flag("idle-active").unwrap_or(false);
    ns.set_playing((!paused && !idle) || ns.get_loading());
    if ns.get_talk() && !ns.get_loading() && pos > 1.0 {
        let step = (pos / 5.0) as i64;
        if let Some(id) = with(|p| { let id = p.loaded?; if p.saved == (id, step) { return None; } p.saved = (id, step); Some(id) }) { save_place(id, pos, dur, false); }
    }
    let whole = if ns.get_kind() == "book" && dur > 0.0 { with(|p| book_left(p, dur - pos)) } else { String::new() };
    if ns.get_book_left() != whole.as_str() { ns.set_book_left(whole.into()); }
    // synced lyrics
    let line = with(|p| if p.synced { p.lyrics.iter().rposition(|l| l.0 <= pos + 0.3).map(|i| i as i32).unwrap_or(-1) } else { -1 });
    if line != ns.get_lyric_line() { ns.set_lyric_line(line); }
    // sleep timer
    let fire = with(|p| {
        // (with chapters: at the end of this one; the last one ends with the file. Jumping past it counts for the chapter you're in then)
        if p.sleep_end_of_song && p.chapters.len() > 1 {
            let next = p.chapters.iter().map(|c| c.0).find(|c| *c > pos + 0.3);
            match p.sleep_at { Some(at) if !paused && pos >= at - 0.3 && pos < at + 1.5 => return true, _ => p.sleep_at = next }
        }
        p.sleep_until.is_some_and(|t| Instant::now() >= t)
    });
    let left = with(|p| p.sleep_until).map(|t| t.saturating_duration_since(Instant::now()).as_secs_f64()).filter(|l| *l < SOFTER && !fire);
    if let Some(l) = left.filter(|_| !there) { let _ = m.set("volume", &format!("{:.1}", 100.0 * (l / SOFTER).max(0.05).cbrt())); with(|p| p.soft = true); }
    if fire {
        if there { lumen::cast::tell(lumen::cast::Do::Pause); }
        let _ = m.set("pause", "yes");
        with(|p| { p.sleep_until = None; p.sleep_end_of_song = false; p.sleep_at = None; });
        ns.set_sleep_min(0);
        ns.set_sleep_end(false);
    }
    if left.is_none() && with(|p| std::mem::take(&mut p.soft)) { let _ = m.set("volume", "100"); }
    if let Some(t) = with(|p| p.sleep_until) { ns.set_sleep_min(t.saturating_duration_since(Instant::now()).as_secs().div_ceil(60) as i32); }
    // notification: on play/pause changes, and every 5 s so the lock screen's bar stays right
    let send = with(|p| {
        let sec = (pos as i64) / 5;
        if p.last_media != (!paused, sec) { p.last_media = (!paused, sec); Some(p.art_file.clone()) } else { None }
    });
    if let Some(art) = send {
        if !idle { keep_queue(pos, dur); }
        crate::jvm::media_update(&ns.get_title(), &ns.get_artist(), &ns.get_album(), &art, !paused, (pos * 1000.0) as i64, (dur * 1000.0) as i64, ns.get_talk(), ns.get_speed(), if ns.get_talk() || current_item().is_none() { -1 } else { ns.get_liked() as i32 });
    }
}

// ---------------------------------------------------------------- search

/// `typing`: by itself after a pause. The keyboard stays then (it went away in the middle of a word).
fn search(ui: &AppWindow, q: String, kind: i32, typing: bool) {
    let Some(engine) = engine() else { return };
    let q = q.trim().to_string();
    if q.is_empty() { return; }
    if !typing { ui.invoke_focus_keys(); }
    let ss = ui.global::<MusicSearchState>();
    ss.set_busy(true);
    ss.set_note("".into());
    let n = SEARCH_N.with(|s| { let mut s = s.borrow_mut(); *s += 1; *s });
    let w = ui.as_weak();
    // A link: add all of it (album, playlist, Spotify) and open it.
    if q.starts_with("http") || q.starts_with("spotify:") {
        ss.set_results(ModelRc::default());
        crate::rt().spawn(async move {
            let r = engine.call("POST", "/api/music/add", Some(json!({ "url": q, "download": false }))).await;
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                let ss = ui.global::<MusicSearchState>();
                ss.set_busy(false);
                match r {
                    Ok(v) => crate::lists::got(&ui, Ok(v)),
                    Err(e) => ss.set_note(lumen::words::once(&format!("Couldn't add that link: {e}")).into()),
                }
            });
        });
        return;
    }
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/ytm/search?q={}&filter={}", enc(&q), ["songs", "albums", "artists", "playlists"][kind.clamp(0, 3) as usize]), None).await;
        let found: Vec<Value> = r.as_ref().ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        // What you have comes first, also without internet.
        let mut list = yours(&engine, &q, kind);
        let have: std::collections::HashSet<(String, String)> = list.iter().map(|v| (low(v, "title"), low(v, "artist"))).collect();
        list.extend(found.into_iter().filter(|v| kind != 0 || !have.contains(&(low(v, "title"), low(v, "artist")))));
        let note = match &r { Err(_) if crate::net::off() => "No internet".into(), Err(e) => lumen::words::once(&format!("Couldn't search: {e}")), Ok(_) if list.is_empty() => format!("Nothing found for “{q}”"), _ => String::new() };
        let l2 = list.clone();
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            if SEARCH_N.with(|s| *s.borrow()) != n { return; }
            let ss = ui.global::<MusicSearchState>();
            ss.set_busy(false);
            ss.set_note(note.into());
            RESULTS.with(|r| *r.borrow_mut() = l2.clone());
            ss.set_results(model(l2.iter().enumerate().map(|(i, v)| {
                let mut sub = vec![];
                if let Some(a) = v["artist"].as_str().filter(|a| !a.is_empty()) { sub.push(a.to_string()); }
                if v["mine"] == true { sub.push("In your library".into()); }
                else if let Some(a) = v["album"].as_str().filter(|a| !a.is_empty() && kind == 0) { sub.push(a.to_string()); }
                let (state, pct) = remote_state(v);
                Song { id: v["item"].as_i64().map_or(-1 - i as i32, |i| i as i32), title: v["title"].as_str().unwrap_or("").into(), sub: sub.join(" · ").into(), duration: v["duration"].as_str().map(String::from).unwrap_or_else(|| crate::fmt_duration(v["duration"].as_f64().unwrap_or(0.0))).into(), offline: state == "done", current: false, status: state.into(), pct, image: Default::default(), has_image: false }
            }).collect()));
        });
        let px = (48.0 * scale) as u32;
        let l = list.iter().enumerate().map(|(row, v)| (row, v["thumb"].as_str().unwrap_or("").to_string(), (px, px), Slot::Square)).collect();
        images::several(&engine, &w, l, move |ui, row, img| {
            if SEARCH_N.with(|s| *s.borrow()) != n { return false; }
            let m = ui.global::<MusicSearchState>().get_results();
            if let Some(mut s) = m.row_data(row) { s.image = img; s.has_image = true; m.set_row_data(row, s); }
            true
        }).await;
    });
}

fn low(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").trim().to_lowercase() }
/// What of your own fits a search: songs, or playlists and albums.
fn yours(engine: &lumen::Embedded, q: &str, kind: i32) -> Vec<Value> {
    let ql = q.to_lowercase();
    match kind {
        0 => {
            // (the ones called that first, and the same song once: the one on the phone)
            let mut l = engine.app.db.music_items(q, 60);
            let t = |i: &lumen::db::Item| i.title.to_lowercase();
            l.sort_by_key(|i| (!t(i).starts_with(&ql), !t(i).contains(&ql), i.status != "done"));
            let mut seen = std::collections::HashSet::new();
            l.retain(|i| seen.insert((t(i), if i.artist.is_empty() { i.uploader.to_lowercase() } else { i.artist.to_lowercase() })));
            l.into_iter().take(5).map(|i| json!({ "kind": "song", "id": "", "item": i.id, "title": i.title, "artist": if i.artist.is_empty() { i.uploader.clone() } else { i.artist.clone() }, "album": i.album, "thumb": if i.thumb.is_empty() { format!("/api/cover/i/{}", i.id) } else { i.thumb.clone() }, "duration": i.duration.map(crate::fmt_duration), "mine": true })).collect()
        }
        1 => engine.app.db.music_sources().into_iter().filter(|a| low(a, "title").contains(&ql) || low(a, "author").contains(&ql)).take(5).map(|a| json!({ "kind": "own-album", "id": a["id"], "title": a["title"], "artist": a["author"], "thumb": format!("/api/cover/s/{}", a["id"]), "mine": true })).collect(),
        3 => engine.app.db.playlists().into_iter().filter(|p| low(p, "name").contains(&ql)).take(5).map(|p| json!({ "kind": "own-playlist", "id": p["id"], "title": p["name"], "artist": songs_n(p["tracks"].as_i64().unwrap_or(0)), "thumb": p["thumb"], "mine": true })).collect(),
        _ => vec![],
    }
}


// ---------------------------------------------------------------- YouTube Music

thread_local! {
    /// The suggestion the open menu is about.
    static REFUSE: RefCell<String> = const { RefCell::new(String::new()) };
    static REMOTE: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    static REMOTE_ID: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A song plays at once (with its radio after it); an album, playlist or artist opens.
pub fn open_yt(ui: &AppWindow, v: Value) {
    match v["kind"].as_str().unwrap_or("song") {
        // (a song of your own)
        "song" if v["id"] == "" && v["item"].is_i64() => {
            let id = v["item"].as_i64().unwrap_or(0);
            let all: Vec<i64> = engine().map(|e| e.app.db.music_items("", lumen::db::ALL)).unwrap_or_default().iter().map(|i| i.id).collect();
            match all.iter().position(|i| *i == id) { Some(at) => play_ids(ui, all, at, false), None => play_ids(ui, vec![id], 0, false) }
        }
        "own-album" => open_list(ui, false, v["id"].as_i64().unwrap_or(0)),
        "own-playlist" => open_list(ui, true, v["id"].as_i64().unwrap_or(0)),
        "song" | "video" => play_yt(ui, vec![v], 0, 0.0, true),
        _ => open_remote(ui, v["id"].as_str().unwrap_or("").to_string(), v["title"].as_str().unwrap_or("").to_string(), v["thumb"].as_str().unwrap_or("").to_string()),
    }
}

/// What you can do with a song from YouTube Music. It gets a place in the library's history (not in Songs), so the menu can
/// work with it.
fn more_of(ui: &AppWindow, v: &Value) -> bool {
    let Some(engine) = engine() else { return false };
    if let Some(i) = v["item"].as_i64().filter(|_| v["id"] == "") { ui.global::<MusicState>().invoke_more(i as i32, "".into()); return true; }
    if v["mine"] == true { return false; }
    let by = ["artist", "channel"].iter().filter_map(|k| v[*k].as_str()).find(|a| !a.is_empty()).unwrap_or("");
    let body = json!({ "id": v["id"], "title": v["title"], "artist": by, "album": v["album"], "channel": by, "thumb": v["thumb"], "duration": q_of_yt(v).duration, "audio": true });
    let Ok(item) = lumen::yt::item_for(&engine.app, &body) else { return false };
    ui.global::<MusicState>().invoke_more(item as i32, "".into());
    true
}

/// Another YouTube account, or none: its songs and shelves, and the song that waited for it.
pub fn new_account(ui: &AppWindow) {
    tunes::theirs(ui, true);
    tunes::load_home(ui, true);
    if with(|p| std::mem::take(&mut p.after_sign_in)) && lumen::yt::has_account(&match engine() { Some(e) => e.app.clone(), None => return }, true) { load_current(ui); }
}

/// Downloads a YouTube Music song (yt-dlp runs only now); an album or artist opens instead.
fn download_yt(ui: &AppWindow, v: Value) { if let Some(i) = v["item"].as_i64() { crate::get::song(ui, i); } else if v["kind"] == "song" { crate::get::video(ui, &v, true); } else { open_yt(ui, v); } }

/// Loads the pictures of a list's rows, a few at a time.
pub fn thumbs<T: Clone + 'static>(w: slint::Weak<AppWindow>, engine: Arc<lumen::Embedded>, vals: Vec<Value>, px: u32, get: fn(&AppWindow) -> ModelRc<T>, set: fn(&mut T, images::Pixels)) {
    crate::rt().spawn(async move {
        use futures::StreamExt;
        let mut s = futures::stream::iter(vals.into_iter().enumerate().map(|(i, v)| { let engine = engine.clone(); async move {
            let t = v["thumb"].as_str().unwrap_or("").to_string();
            (i, if t.is_empty() { None } else { images::load(&engine, &t, px, px, Slot::Square).await })
        } })).buffer_unordered(4);
        while let Some((i, img)) = s.next().await {
            let (Some(img), w) = (img, w.clone()) else { continue };
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { let m = get(&ui); if let Some(mut r) = m.row_data(i) { set(&mut r, img); m.set_row_data(i, r); } } });
        }
    });
}

fn change_taste(ui: &AppWindow, what: &'static str, value: String, then: impl FnOnce(&AppWindow) + Send + 'static) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let _ = engine.call("POST", "/api/ytm/taste", Some(json!({ "what": what, "value": value }))).await;
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { then(&ui); } });
    });
}

thread_local! {
    static ENTER: RefCell<String> = const { RefCell::new(String::new()) };
    /// The names that were found. (The list with their pictures is on the screen a moment later.)
    static FOUND: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
/// Enter behind an artist's name: the artist it is, not whatever was typed ("beyonce" is Beyoncé, and "zz" is nobody).
fn like_typed(ui: &AppWindow, t: &str) {
    let ms = ui.global::<MusicState>();
    let t = t.trim();
    if t.is_empty() { return; }
    if ms.get_ask_busy() { ENTER.with(|e| *e.borrow_mut() = t.to_string()); return; }
    let b = lumen::words::bare(t);
    let found = FOUND.with(|f| f.borrow().clone());
    match found.iter().find(|f| lumen::words::bare(f) == b).or(found.first().filter(|f| lumen::words::bare(f).starts_with(&b))) {
        Some(f) => ms.invoke_like(f.as_str().into(), true),
        None if found.is_empty() && crate::net::off() => ms.invoke_like(t.into(), true),
        None if found.is_empty() => crate::toast(ui.as_weak(), format!("No artist found for “{t}”")),
        // (the keyboard goes: it lies over the list)
        None => { ui.invoke_focus_keys(); crate::toast(ui.as_weak(), "Tap the artist you mean".into()); }
    }
}
fn find_artist(ui: &AppWindow, q: String) {
    let ms = ui.global::<MusicState>();
    ENTER.with(|e| e.borrow_mut().clear());
    FOUND.with(|f| f.borrow_mut().clear());
    if q.trim().len() < 2 { ms.set_found_artists(ModelRc::default()); ms.set_ask_busy(false); return; }
    ms.set_ask_busy(true);
    let n = SEARCH_N.with(|s| { let mut s = s.borrow_mut(); *s += 1; *s });
    let w = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(350), move || {
        let Some(engine) = engine() else { return };
        if SEARCH_N.with(|s| *s.borrow()) != n { return; } // still typing
        crate::rt().spawn(async move {
            let r = engine.call("GET", &format!("/api/ytm/search?q={}&filter=artists", enc(q.trim())), None).await.unwrap_or(json!([]));
            let list: Vec<Value> = r.as_array().into_iter().flatten().filter(|v| v["kind"] == "artist").take(12).cloned().collect();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if SEARCH_N.with(|s| *s.borrow()) != n { return; }
                let ms = ui.global::<MusicState>();
                ms.set_ask_busy(false);
                let mine: Vec<String> = ms.get_likes().iter().map(|l| l.to_lowercase()).collect();
                tunes::show(&ui, "found", list.iter().map(|v| {
                    let kind = if mine.contains(&v["title"].as_str().unwrap_or("").to_lowercase()) { "mine" } else { "artist" };
                    let sub = v["artist"].as_str().unwrap_or("").split(['·', '•']).map(str::trim).filter(|p| *p != "Artist").collect::<Vec<_>>().join(" · ");
                    json!({ "kind": kind, "id": v["id"], "title": v["title"], "artist": sub, "thumb": v["thumb"] })
                }).collect(), 56.0);
                // (Enter was pressed before this came in)
                let typed = ENTER.with(|e| std::mem::take(&mut *e.borrow_mut()));
                FOUND.with(|f| *f.borrow_mut() = list.iter().filter_map(|v| v["title"].as_str().map(String::from)).collect());
                if !typed.is_empty() { like_typed(&ui, &typed); }
            });
        });
    });
}

/// An artist's page, by name.
fn open_artist(ui: &AppWindow, name: String) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/ytm/search?q={}&filter=artists", enc(&name)), None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            match r.ok().and_then(|v| v.as_array().into_iter().flatten().find(|x| x["kind"] == "artist").cloned()) {
                Some(v) => { ui.global::<NowState>().set_full(false); open_yt(&ui, v) }
                None => crate::toast(ui.as_weak(), format!("Couldn't open {name}")),
            }
        });
    });
}

/// A page of songs, to go back to.
#[derive(Clone, PartialEq)]
enum Spot { Own(bool, i64), Songs(String), Remote(String, String, String) }
thread_local! {
    static HERE: RefCell<Option<Spot>> = const { RefCell::new(None) };
    static CAME_BY: RefCell<Vec<Spot>> = const { RefCell::new(Vec::new()) };
}
fn arrive(ui: &AppWindow, s: Spot) {
    ui.global::<ListState>().set_sorting(false);
    let was = HERE.with(|h| h.replace(Some(s.clone())));
    CAME_BY.with(|c| {
        let mut c = c.borrow_mut();
        if !ui.global::<ListState>().get_open() { c.clear(); } else if let Some(w) = was.filter(|w| *w != s) { c.push(w); }
        if c.len() > 20 { c.remove(0); }
    });
}
/// Back from a page of songs: to the one before it, or closed.
pub fn leave(ui: &AppWindow) {
    let ls = ui.global::<ListState>();
    if ls.get_sorting() { return ls.set_sorting(false); }
    if ls.get_finding() { return find_in_list(ui, false); }
    let to = CAME_BY.with(|c| c.borrow_mut().pop());
    HERE.with(|h| h.replace(None));
    match to {
        None => ls.set_open(false),
        Some(Spot::Own(p, id)) => open_list(ui, p, id),
        Some(Spot::Songs(kind)) => tunes::open_own(ui, &kind),
        Some(Spot::Remote(id, title, thumb)) => open_remote(ui, id, title, thumb),
    }
}

/// A YouTube Music album / playlist / artist page (nothing saved until you download it).
fn open_remote(ui: &AppWindow, id: String, title: String, thumb: String) {
    let Some(engine) = engine() else { return };
    let ls = ui.global::<ListState>();
    arrive(ui, Spot::Remote(id.clone(), title.clone(), thumb.clone()));
    let kind = if id == "VLLM" || id == "LM" { "liked" } else if id.starts_with("MPRE") { "album" } else if id.starts_with("UC") { "artist" } else { "playlist" };
    ls.set_kind(kind.into());
    ls.set_key(id.as_str().into());
    ls.set_remote(true);
    ls.set_is_playlist(false);
    ls.set_loading(true);
    tunes::show_shelves(ui, "list", vec![]);
    ls.set_id(-1);
    ls.set_title(title.as_str().into());
    ls.set_sub("".into());
    ls.set_songs(ModelRc::default());
    no_cover(ui);
    ls.set_all_offline(false);
    ls.set_open(true);
    REMOTE.with(|r| r.borrow_mut().clear());
    REMOTE_ID.with(|r| *r.borrow_mut() = id.clone());
    // (a mix never ends, and is another one tomorrow)
    let bare = id.trim_start_matches("VL");
    ls.set_can_keep(kind == "playlist" && (!bare.starts_with("RD") || bare.starts_with("RDCLAK")));
    let w = ui.as_weak();
    let px = ((250.0 * ui.window().scale_factor()) as u32).min(960);
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/ytm/browse/{}?part=1", enc(&id)), None).await;
        let mut next = r.as_ref().ok().and_then(|v| v["next"].as_str().map(String::from));
        let cover = r.as_ref().ok().and_then(|v| v["thumb"].as_str().filter(|t| !t.is_empty()).map(String::from)).unwrap_or(thumb);
        let w2 = w.clone();
        let (id2, id3, w3) = (id.clone(), id.clone(), w.clone());
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            if REMOTE_ID.with(|r| *r.borrow() != id2) { return; }
            let ls = ui.global::<ListState>();
            ls.set_loading(false);
            match r {
                Ok(v) => {
                    if let Some(t) = v["title"].as_str().filter(|t| !t.is_empty()) { ls.set_title(t.into()); }
                    let songs: Vec<Value> = v["songs"].as_array().cloned().unwrap_or_default();
                    let mut sub = vec![];
                    if let Some(s) = v["subtitle"].as_str().filter(|s| !s.is_empty()) { sub.push(s.replace(" • ", " · ")); }
                    // An artist's page has only the best-known ones.
                    if kind != "artist" { sub.push(if v["next"].is_string() { format!("{}+ songs", songs.len()) } else { songs_n(songs.len() as i64) }); }
                    tunes::show_shelves(&ui, "list", if kind != "artist" { vec![] } else { v["shelves"].as_array().into_iter().flatten().map(|s| (s["title"].as_str().unwrap_or("").to_string(), s["items"].as_array().into_iter().flatten().map(tunes::tidied).collect())).collect() });
                    ls.set_sub(sub.join(" · ").into());
                    // An album's songs have numbers instead of pictures.
                    let of = if kind == "album" { vec![] } else { songs.iter().enumerate().map(|(i, v)| crate::rows::Art::remote(i, v)).collect() };
                    crate::rows::set(&ui, "list", songs.iter().enumerate().map(|(i, v)| remote_song(i, v, "")).collect(), of);
                    REMOTE.with(|r| *r.borrow_mut() = songs);
                }
                Err(e) => ls.set_sub(lumen::words::once(&format!("Couldn't load it: {e}")).into()),
            }
        });
        if let Ok(b) = images::bytes(&engine, &cover, px).await {
            if let Some(img) = tokio::task::spawn_blocking(move || images::prepare(&b, px, px, Slot::Square)).await.ok().flatten() {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if REMOTE_ID.with(|r| *r.borrow() != id3) { return; }
                    set_cover(&ui, &img);
                });
            }
        }
        // A long playlist comes a hundred songs at a time; you can play the first ones meanwhile.
        for _ in 0..50 {
            let Some(token) = next.take() else { break };
            let Ok(v) = engine.call("GET", &format!("/api/ytm/browse/{}?next={}", enc(&id), enc(&token)), None).await else { break };
            next = v["next"].as_str().map(String::from);
            let (id, w3, last) = (id.clone(), w3.clone(), next.is_none());
            let (tx, rx) = tokio::sync::oneshot::channel();
            let _ = w3.upgrade_in_event_loop(move |ui| { let _ = tx.send(REMOTE_ID.with(|r| *r.borrow() == id) && more_remote(&ui, &v, last)); });
            if !rx.await.unwrap_or(false) { break; }
        }
    });
}

/// The next hundred songs of the list on the screen: under it, and in what's playing when that's this list.
fn more_remote(ui: &AppWindow, v: &Value, last: bool) -> bool {
    let ls = ui.global::<ListState>();
    let have: std::collections::HashSet<String> = REMOTE.with(|r| r.borrow().iter().filter_map(|s| s["id"].as_str().map(String::from)).collect());
    let new: Vec<Value> = v["songs"].as_array().into_iter().flatten().filter(|s| s["id"].as_str().is_some_and(|i| !have.contains(i))).cloned().collect();
    if new.is_empty() { return false; }
    let at = ls.get_songs().row_count();
    let row = |(i, v): (usize, &Value)| (remote_song(at + i, v, ""), crate::rows::Art::remote(at + i, v));
    let (rows, of): (Vec<Song>, Vec<crate::rows::Art>) = new.iter().enumerate().map(row).unzip();
    crate::rows::add(ui, "list", rows, if ls.get_kind() == "album" { vec![] } else { of });
    let n = at + new.len();
    let was = ls.get_sub().to_string();
    let head = was.rsplit_once(" · ").map(|x| format!("{} · ", x.0)).unwrap_or_default();
    ls.set_sub(format!("{head}{}", if last { songs_n(n as i64) } else { format!("{n}+ songs") }).into());
    if ui.global::<NowState>().get_from() == ls.get_key() {
        with(|p| for v in &new {
            p.queue.push(q_of_yt(v));
            let i = p.queue.len() - 1;
            // (shuffled: anywhere after the song that plays)
            if p.shuffle { let from = (p.at + 1).min(p.order.len()); let to = from + random(p.order.len() - from + 1); p.order.insert(to, i); } else { p.order.push(i); }
        });
        show_queue(ui);
    }
    REMOTE.with(|r| r.borrow_mut().extend(new));
    true
}

// ---------------------------------------------------------------- wiring

pub fn wire(ui: &AppWindow) {
    if let Some(m) = audio() { events(ui.as_weak(), m); }
    crate::cast::wire(ui);
    let t = slint::Timer::default();
    let w = ui.as_weak();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || { if let Some(ui) = w.upgrade() { tick(&ui); } });
    TIMER.with(|x| *x.borrow_mut() = Some(t));

    let ms = ui.global::<MusicState>();
    let w = ui.as_weak();
    ms.on_search(move || {
        let Some(ui) = w.upgrade() else { return };
        // (an empty field each time; what you looked for before is in the list under it)
        let ss = ui.global::<MusicSearchState>();
        ss.set_query("".into());
        ss.invoke_typed("".into());
        ss.set_open(true);
    });
    let w = ui.as_weak();
    ms.on_new_playlist(move |name| {
        let Some(engine) = engine() else { return };
        let name = name.trim().to_string();
        if name.is_empty() { return; }
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/playlists", Some(json!({ "name": name }))).await {
                Ok(_) => { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } }); }
                Err(e) => crate::toast(w, format!("Couldn't create it: {e}")),
            }
        });
    });
    let w = ui.as_weak();
    ms.on_more(move |id, ctx| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let sm = ui.global::<SongMenu>();
        sm.set_id(id);
        let it = engine.app.db.item(id as i64);
        sm.set_liked(engine.app.db.is_liked(id as i64));
        sm.set_offline(it.as_ref().is_some_and(|i| i.status == "done" && !i.file.is_empty()));
        sm.set_has_album(it.as_ref().is_some_and(|i| i.section != "yt" && i.source_id.and_then(|s| engine.app.db.source(s)).is_some_and(|s| s.url != "lumen:songs")));
        sm.set_can_forget(it.as_ref().is_some_and(|i| lumen::yt::can_forget(&engine.app, i)));
        sm.set_link(it.as_ref().and_then(|i| lumen::yt::video_id(&i.url)).map(|v| format!("https://music.youtube.com/watch?v={v}")).unwrap_or_default().into());
        sm.set_artist(it.as_ref().map(|i| if i.artist.is_empty() { i.uploader.clone() } else { i.artist.clone() }).unwrap_or_default().into());
        sm.set_title(it.map(|i| i.title).unwrap_or_default().into());
        sm.set_context(ctx);
        sm.set_can_refuse(false);
        sm.set_picking(false);
        sm.set_open(true);
    });

    // album / playlist page
    let ls = ui.global::<ListState>();
    let w = ui.as_weak();
    ls.on_back(move || { if let Some(ui) = w.upgrade() { leave(&ui); } });
    let w = ui.as_weak();
    ls.on_play(move |i| {
        let Some(ui) = w.upgrade() else { return };
        if ui.global::<ListState>().get_remote() { let songs = REMOTE.with(|r| r.borrow().clone()); play_yt(&ui, songs, i as usize, 0.0, false); from_list(&ui); return; }
        // (found with a word: the rest of the list still follows)
        let Some(id) = LIST_IDS.with(|l| l.borrow().get(i as usize).copied()) else { return };
        let ids = all_ids();
        let at = if ids.get(i as usize) == Some(&id) { i as usize } else { ids.iter().position(|x| *x == id).unwrap_or(0) };
        play_ids(&ui, ids, at, false);
        from_list(&ui);
    });
    let w = ui.as_weak();
    ls.on_get(move |i| {
        let Some(ui) = w.upgrade() else { return };
        if ui.global::<ListState>().get_remote() { if let Some(v) = REMOTE.with(|r| r.borrow().get(i as usize).cloned()) { crate::get::video(&ui, &v, true); } return; }
        if let Some(id) = LIST_IDS.with(|l| l.borrow().get(i as usize).copied()) { crate::get::song(&ui, id); }
    });
    let w = ui.as_weak();
    ls.on_options(move || {
        let Some(ui) = w.upgrade() else { return };
        let ls = ui.global::<ListState>();
        if ls.get_remote() {
            let rows = vec![crate::menu::row2("keep", ui.global::<crate::Icons>().get_playlist_add(), "Keep as your own playlist", "You can change the order, add songs and rename it")];
            return crate::menu::open(&ui, &ls.get_title(), &ls.get_sub(), rows, |ui, _| { let id = REMOTE_ID.with(|r| r.borrow().clone()); crate::lists::keep(ui, &id); });
        }
        let (i, n, own) = (ui.global::<crate::Icons>(), ls.get_songs().row_count(), ls.get_kind() == "playlist");
        let mut rows = vec![];
        if n > 1 { rows.push(crate::menu::row("find", i.get_search(), "Find a song")); }
        if n > 1 { rows.push(crate::menu::row2("order", i.get_drag_handle(), "Change the order", "Pull the songs up or down")); }
        if n > 2 { rows.push(crate::menu::row2("sort", i.get_sort_by_alpha(), "Sort them", "By title, artist or album, or turn it round")); }
        if own { rows.push(crate::menu::row("rename", i.get_edit(), "Rename")); }
        if n > 0 { rows.push(crate::menu::row2("export", i.get_folder_open(), "Export the songs", "As files on your phone")); }
        if n > 0 { rows.push(crate::menu::row2("file", i.get_format_list_bulleted(), "Save the list as a file", "For another app or music service")); }
        if own { rows.push(crate::menu::danger("delete", i.get_delete(), "Delete playlist", "The songs stay in your library")); }
        crate::menu::open(&ui, &ls.get_title(), &ls.get_sub(), rows, |ui, k| match k {
            "order" => { find_in_list(ui, false); ui.global::<ListState>().set_sorting(true) }
            "find" => find_in_list(ui, true),
            "sort" => sort_list(ui),
            "export" => ui.global::<ListState>().invoke_export(),
            "file" => { let ls = ui.global::<ListState>(); crate::lists::save(ui, ls.get_id() as i64, &ls.get_title()); }
            k => ui.global::<crate::Boxes>().set_open(if k == "rename" { "rename-list" } else { "delete-list" }.into()),
        });
    });
    let w = ui.as_weak();
    ls.on_move(move |a, b| {
        let (Some(ui), Some(engine)) = (w.upgrade(), engine()) else { return };
        let (a, b, list) = (a as usize, b as usize, ui.global::<ListState>().get_id());
        let Some(item) = LIST_IDS.with(|l| { let mut l = l.borrow_mut(); if a >= l.len() || b >= l.len() { return None; } let x = l.remove(a); l.insert(b, x); Some(x) }) else { return };
        crate::rows::moved(&ui, "list", a, b);
        LIST_ALL.with(|l| { let mut l = l.borrow_mut(); if a < l.len() && b < l.len() { let q = l.remove(a); l.insert(b, q); } });
        crate::rt().spawn(async move { let _ = engine.call("POST", &format!("/api/playlists/{list}"), Some(json!({ "move": item, "to": b }))).await; });
    });
    let w = ui.as_weak();
    ls.on_find(move |on| { if let Some(ui) = w.upgrade() { find_in_list(&ui, on); } });
    let w = ui.as_weak();
    ls.on_sift(move || { if let Some(ui) = w.upgrade() { sift(&ui, now_loaded()); } });
    let w = ui.as_weak();
    ls.on_export(move || {
        let Some(ui) = w.upgrade() else { return };
        let ids = all_ids();
        let name = ui.global::<ListState>().get_title();
        crate::export::open_ids(&ui, &ids, &format!("Export “{name}”"));
    });
    let w = ui.as_weak();
    ls.on_shuffle(move || {
        let Some(ui) = w.upgrade() else { return };
        if ui.global::<ListState>().get_remote() {
            let songs = REMOTE.with(|r| r.borrow().clone());
            if songs.is_empty() { return; }
            let start = random(songs.len());
            play_yt(&ui, songs, start, 0.0, false);
            from_list(&ui);
            with(|p| { let cur = p.order.get(p.at).copied().unwrap_or(0); p.shuffle = true; reorder(p, cur); });
            show_queue(&ui);
            return;
        }
        let ids = all_ids();
        if ids.is_empty() { return; }
        let start = random(ids.len());
        play_ids(&ui, ids, start, true);
        from_list(&ui);
    });
    let w = ui.as_weak();
    ls.on_download(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let ls = ui.global::<ListState>();
        if ls.get_remote() {
            // download a YouTube Music album / playlist: saved to your library, then yt-dlp downloads it
            let id = REMOTE_ID.with(|r| r.borrow().clone());
            let url = if id.starts_with("MPRE") { format!("https://music.youtube.com/browse/{id}") } else { format!("https://music.youtube.com/playlist?list={}", id.trim_start_matches("VL")) };
            let w = w.clone();
            crate::toast(ui.as_weak(), "Adding to your library…".into());
            crate::rt().spawn(async move {
                match engine.call("POST", "/api/music/add", Some(json!({ "url": url, "download": true }))).await {
                    Ok(r) => crate::toast(w.clone(), format!("Downloading {}. See Downloads", songs_n(r["queued"].as_i64().unwrap_or(0)))),
                    Err(e) => crate::toast(w.clone(), format!("Couldn't download: {e}")),
                }
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } });
            });
            return;
        }
        let body = if ls.get_is_playlist() { json!({ "playlist": ls.get_id() }) } else { json!({ "source": ls.get_id() }) };
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/music/download", Some(body)).await {
                Ok(r) => crate::toast(w, if r["queued"].as_i64().unwrap_or(0) == 0 { "Already downloaded".into() } else { format!("Downloading {}. See Downloads", songs_n(r["queued"].as_i64().unwrap_or(0))) }),
                Err(e) => crate::toast(w, format!("Couldn't download: {e}")),
            }
        });
    });
    let w = ui.as_weak();
    ls.on_rename(move |name| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let id = ui.global::<ListState>().get_id();
        if name.trim().is_empty() { return; }
        ui.global::<ListState>().set_title(name.trim().into());
        let w = w.clone();
        crate::rt().spawn(async move {
            let _ = engine.call("POST", &format!("/api/playlists/{id}"), Some(json!({ "name": name.as_str() }))).await;
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } });
        });
    });
    let w = ui.as_weak();
    ls.on_delete(move || {
        let Some(ui) = w.upgrade() else { return };
        let (id, name) = (ui.global::<ListState>().get_id(), ui.global::<ListState>().get_title());
        ui.global::<ListState>().set_open(false);
        let w = w.clone();
        crate::rt().spawn(async move { crate::undo::call(w, "DELETE", &format!("/api/playlists/{id}"), None, move |_| format!("“{name}” deleted"), refresh).await; });
    });

    // now playing
    let ns = ui.global::<NowState>();
    let w = ui.as_weak();
    ns.on_toggle(move || {
        let Some(ui) = w.upgrade() else { return };
        if crate::cast::sound_on() { crate::cast::toggle(); return; }
        let Some(m) = AUDIO.get() else { load_current(&ui); return }; // (still from the last time Lumen was open)
        let paused = m.get_flag("pause").unwrap_or(true);
        if let Some(at) = with(|p| p.back_at.take()) { with(|p| { p.start_at = at; p.waits = None; }); load_current(&ui); return; }
        // a finished queue: start again
        if paused && m.get_f64("time-pos").is_none() { load_current(&ui); return; }
        if paused { after_a_break(&ui, m); }
        let _ = m.set("pause", if paused { "no" } else { "yes" });
        ui.global::<NowState>().set_playing(paused);
        if paused { crate::player::pause_if_open(&ui); }
    });
    let w = ui.as_weak();
    ns.on_next(move || { if let Some(ui) = w.upgrade() { if !to_chapter(&ui, true) { step(&ui, true, true); } } });
    let w = ui.as_weak();
    ns.on_previous(move || {
        let Some(ui) = w.upgrade() else { return };
        if to_chapter(&ui, false) { return; }
        // more than 3 s in: back to the start of this song
        if crate::cast::sound_on() { if ui.global::<NowState>().get_position() > 3.0 { crate::cast::jump_to(0.0); } else { step(&ui, false, true); } }
        else if AUDIO.get().and_then(|m| m.get_f64("time-pos")).unwrap_or(0.0) > 3.0 {
            if let Some(m) = AUDIO.get() { let _ = m.command(&["seek", "0", "absolute"]); }
        } else { step(&ui, false, true); }
    });
    ns.on_skip(move |s| { if crate::cast::sound_on() { crate::cast::jump_by(s as f64); } else if let Some(m) = AUDIO.get() { let _ = m.command(&["seek", &format!("{s}"), "relative"]); } });
    let w = ui.as_weak();
    ns.on_set_speed(move |s| {
        let Some(ui) = w.upgrade() else { return };
        if let Some(m) = AUDIO.get() { let _ = m.set("speed", &format!("{s:.2}")); }
        ui.global::<NowState>().set_speed(s);
        if ui.global::<NowState>().get_kind() == "video" { return; }
        crate::settings::keep("talk_speed", json!((s as f64 * 100.0).round() / 100.0));
    });
    ns.on_to_line(|i| if let Some(t) = with(|p| p.lyrics.get(i as usize).filter(|_| p.synced).map(|l| l.0)) { seek_to(t) });
    let w = ui.as_weak();
    ns.on_set_tones({ let w = w.clone(); move |i, v| {
        let Some(ui) = w.upgrade() else { return };
        let t = if i < 0 { PRESETS[(-1 - i) as usize % PRESETS.len()].1 } else { let mut t = your_tones(); t[i as usize % 5] = v.clamp(-12, 12); t };
        if t == your_tones() { return; }
        crate::settings::keep("tones", json!(t));
        show_tones(&ui, t);
        if let Some(m) = AUDIO.get() { if !ui.global::<NowState>().get_talk() { song_sound(&ui, m); } }
    } });
    ns.on_set_sound(move || { let (Some(ui), Some(m)) = (w.upgrade(), AUDIO.get()) else { return }; song_sound(&ui, m); });
    let w = ui.as_weak();
    ns.on_seek(move |s| { if crate::cast::sound_on() { crate::cast::jump_to(s as f64); } else if AUDIO.get().is_none_or(|m| m.get_f64("time-pos").is_none()) { if let Some(ui) = w.upgrade() { ui.global::<NowState>().set_position(s); with(|p| if p.back_at.is_some() { p.back_at = Some(s as f64); } else { p.start_at = s as f64; p.waits = None; }); } } else if let Some(m) = AUDIO.get() { let _ = m.command(&["seek", &format!("{s}"), "absolute"]); } });
    let w = ui.as_weak();
    ns.on_toggle_shuffle(move || {
        let Some(ui) = w.upgrade() else { return };
        with(|p| {
            let cur = p.order.get(p.at).copied().unwrap_or(0);
            p.shuffle = !p.shuffle;
            reorder(p, cur);
            if !p.shuffle { p.at = cur; }
        });
        show_queue(&ui);
    });
    let w = ui.as_weak();
    ns.on_cycle_repeat(move || {
        let Some(ui) = w.upgrade() else { return };
        let r = with(|p| { p.repeat = (p.repeat + 1) % 3; p.repeat });
        show_queue(&ui);
        crate::toast(ui.as_weak(), ["Repeat off", "Repeating the queue", "Repeating this song"][r as usize].into());
    });
    let w = ui.as_weak();
    ns.on_show(move |v| {
        let Some(ui) = w.upgrade() else { return };
        ui.global::<NowState>().set_view(v.clone());
        if v == "queue" { show_queue(&ui); }
        // (a song that waits for Play has its words too)
        if let (true, Some(id), Some(e)) = (v == "lyrics" && with(|p| p.loaded.is_none() && p.lyrics.is_empty()), current_item(), engine()) {
            ui.global::<NowState>().set_lyrics_note("Looking for lyrics…".into());
            crate::rt().spawn(words_of(e, ui.as_weak(), id));
        }
    });
    let w = ui.as_weak();
    ns.on_play_at(move |row| {
        let Some(ui) = w.upgrade() else { return };
        with(|p| p.at = (row as usize).min(p.order.len().saturating_sub(1)));
        load_current(&ui);
    });
    let w = ui.as_weak();
    ns.on_go_on(move |on| {
        let Some(ui) = w.upgrade() else { return };
        crate::settings::keep("music_goes_on", json!(on));
        ui.global::<NowState>().set_goes_on(on);
        if let Some(v) = with(|p| (p.order.len() == p.at + 1 && goes_on(p)).then(|| p.order.last().and_then(|i| p.queue.get(*i)).map(|q| q.vid.clone())).flatten()) { add_radio(&ui, v); }
    });
    let w = ui.as_weak();
    ns.on_move(move |a, b| {
        let Some(ui) = w.upgrade() else { return };
        if with(|p| shift(p, a as usize, b as usize)) { show_queue(&ui); }
    });
    let w = ui.as_weak();
    ns.on_remove_at(move |row| {
        let Some(ui) = w.upgrade() else { return };
        let row = row as usize;
        let Some((reload, i, q, left)) = with(|p| {
            if row >= p.order.len() || p.order.len() == 1 { return None; }
            // (out of the list itself too: turning shuffle on or off makes the order again, and it would be back)
            let i = p.order.remove(row);
            let q = p.queue.remove(i);
            for o in p.order.iter_mut().filter(|o| **o > i) { *o -= 1; }
            let reload = row == p.at;
            if row < p.at { p.at -= 1; } else if reload { p.at = p.at.min(p.order.len() - 1); }
            Some((reload, i, q, ids_of(p)))
        }) else { return };
        if reload { load_current(&ui); } else { show_queue(&ui); }
        let name = q.title.clone();
        crate::toast_with(ui.as_weak(), format!("“{name}” is out of the queue"), "Undo", move |ui| {
            // (only when it's still the same list; songs may have come under it)
            let back = with(|p| {
                if !ids_of(p).starts_with(&left) { return false; }
                for o in p.order.iter_mut().filter(|o| **o >= i) { *o += 1; }
                p.queue.insert(i, q);
                let row = row.min(p.order.len());
                p.order.insert(row, i);
                if row <= p.at { p.at += 1; }
                true
            });
            if back { show_queue(ui); } else { crate::toast(ui.as_weak(), "Something else is playing now".into()); }
        });
    });
    let w = ui.as_weak();
    ns.on_get(move || { if let (Some(ui), Some(id)) = (w.upgrade(), current_item()) { crate::get::song(&ui, id); crate::get::poll(&ui); } });
    let w = ui.as_weak();
    ns.on_more(move || {
        let Some(ui) = w.upgrade() else { return };
        if let Some(id) = current_item() { ui.global::<MusicState>().invoke_more(id as i32, "".into()); }
    });
    let w = ui.as_weak();
    ns.on_sleep(move |min| {
        let Some(ui) = w.upgrade() else { return };
        with(|p| {
            p.sleep_end_of_song = min < 0;
            p.sleep_at = None;
            p.sleep_until = if min > 0 { Some(Instant::now() + Duration::from_secs(min as u64 * 60)) } else { None };
        });
        let ns = ui.global::<NowState>();
        ns.set_sleep_min(min.max(0));
        ns.set_sleep_end(min < 0);
        crate::toast(ui.as_weak(), match min { 0 => "Sleep timer off".into(), m if m < 0 => format!("Stops at the end of this {}", ns.get_unit()), m => format!("Stops in {m} min") });
    });
    let w = ui.as_weak();
    ns.on_show_chapters(move || { if let Some(ui) = w.upgrade() { show_chapters(&ui); } });
    let w = ui.as_weak();
    ns.on_show_about(move || {
        let (Some(ui), Some(q), Some(e)) = (w.upgrade(), with(|p| current(p)), engine()) else { return };
        crate::menu::read(&ui, &q.title, &q.artist, &e.app.db.about(q.id), vec![], |_, _| {});
    });
    let w = ui.as_weak();
    ns.on_open_origin(move || { if let Some(ui) = w.upgrade() { open_origin(&ui); } });
    let w = ui.as_weak();
    ns.on_stop(move || { if let Some(ui) = w.upgrade() { stop(&ui); } });

    // search
    let ss = ui.global::<MusicSearchState>();
    let w = ui.as_weak();
    ss.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<MusicSearchState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    // While typing: looks by itself once you stop for a moment (not for links, those are added with Enter).
    ss.on_typed(move |q| {
        let q = q.trim().to_string();
        let n = SEARCH_N.with(|s| { let mut s = s.borrow_mut(); *s += 1; *s });
        if q.is_empty() { if let Some(ui) = w.upgrade() { let ss = ui.global::<MusicSearchState>(); ss.set_results(ModelRc::default()); ss.set_note("".into()); ss.set_busy(false); } }
        if q.chars().count() < 3 || q.contains("://") { return; }
        let w = w.clone();
        slint::Timer::single_shot(Duration::from_millis(500), move || {
            if SEARCH_N.with(|s| *s.borrow()) != n { return; }
            if let Some(ui) = w.upgrade() { let k = ui.global::<MusicSearchState>().get_kind(); search(&ui, q, k, true); }
        });
    });
    let w = ui.as_weak();
    ss.on_search(move |q, k| { if let Some(ui) = w.upgrade() { crate::past::add(&ui, "music", &q); search(&ui, q.to_string(), k, false); } });
    let w = ui.as_weak();
    ss.on_play(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let Some(v) = RESULTS.with(|r| r.borrow().get(i as usize).cloned()) else { return };
        // (found while typing, without Enter: that was a search too)
        crate::past::add(&ui, "music", &ui.global::<MusicSearchState>().get_query());
        open_yt(&ui, v);
    });
    let w = ui.as_weak();
    ss.on_more(move |i| { if let (Some(ui), Some(v)) = (w.upgrade(), RESULTS.with(|r| r.borrow().get(i as usize).cloned())) { more_of(&ui, &v); } });
    let w = ui.as_weak();
    ui.global::<ListState>().on_more(move |i| { if let (Some(ui), Some(v)) = (w.upgrade(), REMOTE.with(|r| r.borrow().get(i as usize).cloned())) { more_of(&ui, &v); } });
    let w = ui.as_weak();
    ss.on_add(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let Some(v) = RESULTS.with(|r| r.borrow().get(i as usize).cloned()) else { return };
        open_yt(&ui, v);
    });
    let w = ui.as_weak();
    ss.on_download(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let Some(v) = RESULTS.with(|r| r.borrow().get(i as usize).cloned()) else { return };
        download_yt(&ui, v);
    });
    let w = ui.as_weak();
    ms.on_get_song(move |id| { if let Some(ui) = w.upgrade() { crate::get::song(&ui, id as i64); } });
    let w = ui.as_weak();
    ms.on_more_pick(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let Some(v) = tunes::picks().get(i as usize).cloned() else { return };
        if !more_of(&ui, &v) { return; }
        let sm = ui.global::<SongMenu>();
        sm.set_can_refuse(true);
        sm.set_refuse(v["artist"].as_str().unwrap_or("").split(['&', ',']).next().unwrap_or("").trim().into());
        REFUSE.with(|r| *r.borrow_mut() = v["id"].as_str().unwrap_or("").to_string());
    });
    let w = ui.as_weak();
    ms.on_find_artist(move |q| { if let Some(ui) = w.upgrade() { find_artist(&ui, q.to_string()); } });
    let w = ui.as_weak();
    ns.on_like(move || { if let (Some(ui), Some(id)) = (w.upgrade(), current_item()) { tunes::like(&ui, id); with(|p| p.last_media = (false, -1)); } });
    let w = ui.as_weak();
    ns.on_open_artist(move || {
        let Some(ui) = w.upgrade() else { return };
        let a = ui.global::<NowState>().get_artist().split([',', '&']).next().unwrap_or("").trim().to_string();
        if !a.is_empty() { open_artist(&ui, a); }
    });
    let w = ui.as_weak();
    ms.on_like_typed(move |t| { if let Some(ui) = w.upgrade() { like_typed(&ui, &t); } });
    let w = ui.as_weak();
    ms.on_like(move |a, on| {
        let Some(ui) = w.upgrade() else { return };
        let a = a.trim().to_string();
        if a.is_empty() { return; }
        let ms = ui.global::<MusicState>();
        let mut l: Vec<SharedString> = ms.get_likes().iter().filter(|x| x.to_lowercase() != a.to_lowercase()).collect();
        if on { l.push(a.as_str().into()); ms.set_ask_text("".into()); ms.set_found_artists(ModelRc::default()); }
        ms.set_likes(model(l));
        change_taste(&ui, if on { "like" } else { "unlike" }, a, |_| {});
    });
    tunes::wire(ui);

    // song menu
    let sm = ui.global::<SongMenu>();
    let w = ui.as_weak();
    sm.on_act(move |what| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let sm = ui.global::<SongMenu>();
        let id = sm.get_id() as i64;
        let ctx = sm.get_context().to_string();
        match what.as_str() {
            "like" => { sm.set_open(false); tunes::like(&ui, id); }
            "play-next" | "queue" => {
                let Some(it) = engine.app.db.item(id) else { return };
                let empty = with(|p| p.queue.is_empty());
                if empty { play_ids(&ui, vec![id], 0, false); } else {
                    with(|p| {
                        p.queue.push(q_of(&it));
                        let qi = p.queue.len() - 1;
                        if what == "play-next" { p.order.insert((p.at + 1).min(p.order.len()), qi); } else { p.order.push(qi); }
                        in_step(p);
                    });
                    show_queue(&ui);
                    crate::toast(ui.as_weak(), if what == "play-next" { "Plays next".into() } else { "Added to the queue".into() });
                }
                sm.set_open(false);
            }
            "playlist" => {
                // (as they are now: the Playlists tab may not have been open yet)
                sm.set_playlists(model(engine.app.db.playlists().iter().map(|p| {
                    let n = p["tracks"].as_i64().unwrap_or(0);
                    crate::Tile { id: p["id"].as_i64().unwrap_or(0) as i32, title: p["name"].as_str().unwrap_or("").into(), sub: format!("{n} song{}", if n == 1 { "" } else { "s" }).into(), ..Default::default() }
                }).collect()));
                sm.set_picking(true);
            }
            "download" => {
                sm.set_open(false);
                let w = w.clone();
                crate::rt().spawn(async move {
                    match engine.call("POST", "/api/music/download", Some(json!({ "ids": [id] }))).await {
                        Ok(r) => crate::toast(w, if r["queued"].as_i64().unwrap_or(0) == 0 { "Already downloaded".into() } else { "Downloading. See Downloads".into() }),
                        Err(e) => crate::toast(w, format!("Couldn't download: {e}")),
                    }
                });
            }
            "export" => {
                sm.set_open(false);
                let name = sm.get_title();
                crate::export::open_ids(&ui, &[id], &format!("Export “{name}”"));
            }
            "edit" => { sm.set_open(false); crate::songedit::open(&ui, id); }
            "mix" => {
                sm.set_open(false);
                let Some(it) = engine.app.db.item(id) else { return };
                let v = json!({ "id": lumen::yt::video_id(&it.url), "title": it.title, "artist": sm.get_artist().as_str(), "album": it.album, "thumb": it.thumb, "duration": it.duration });
                play_yt(&ui, vec![v], 0, 0.0, true);
                crate::toast(ui.as_weak(), format!("A mix that starts with “{}”", it.title));
            }
            "artist" => {
                sm.set_open(false);
                let a = sm.get_artist().split([',', '&']).next().unwrap_or("").trim().to_string();
                if !a.is_empty() { ui.global::<NowState>().set_full(false); open_artist(&ui, a); }
            }
            "share" => {
                sm.set_open(false);
                let t = format!("{} · {}\n{}", sm.get_title(), sm.get_artist(), sm.get_link());
                if !crate::jvm::share_text(&t) { crate::jvm::set_clipboard(&t); crate::toast(ui.as_weak(), "Copied the link".into()); }
            }
            "album" => {
                sm.set_open(false);
                if let Some(src) = engine.app.db.item(id).and_then(|i| i.source_id) {
                    ui.global::<NowState>().set_full(false);
                    open_list(&ui, false, src);
                }
            }
            "remove" => {
                sm.set_open(false);
                if let Some(pid) = ctx.strip_prefix("playlist:").and_then(|p| p.parse::<i64>().ok()) {
                    let w = w.clone();
                    crate::rt().spawn(async move {
                        crate::undo::call(w, "POST", &format!("/api/playlists/{pid}"), Some(json!({ "remove": id })), |_| "Taken out of the playlist".into(), move |ui| { if ui.global::<ListState>().get_open() { open_list(ui, true, pid); } refresh(ui); }).await;
                    });
                }
            }
            "no-song" => {
                sm.set_open(false);
                change_taste(&ui, "no_song", REFUSE.with(|r| r.borrow().clone()), |ui| { tunes::load_home(ui, false); crate::toast(ui.as_weak(), "You won't get that one again".into()); });
            }
            "no-artist" => {
                sm.set_open(false);
                let a = sm.get_refuse().to_string();
                change_taste(&ui, "no_artist", a.clone(), move |ui| { tunes::load_home(ui, false); crate::toast(ui.as_weak(), format!("No more {a}")); });
            }
            "forget" => {
                sm.set_open(false);
                let w = w.clone();
                crate::rt().spawn(async move {
                    crate::undo::call(w, "POST", &format!("/api/music/forget/{id}"), None, |_| "Removed from Songs".into(), |ui| { refresh(ui); tunes::load_home(ui, false); }).await;
                });
            }
            "remove-file" => {
                sm.set_open(false);
                let w = w.clone();
                crate::rt().spawn(async move {
                    crate::undo::call(w, "POST", "/api/items/bulk", Some(json!({ "ids": [id], "action": "remove-file" })), |r| if r["count"].as_i64().unwrap_or(0) > 0 { "Download deleted. The song stays in your library".into() } else { "Nothing downloaded to delete".into() }, refresh).await;
                });
            }
            _ => {}
        }
    });
    let w = ui.as_weak();
    sm.on_add_to(move |pid| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let sm = ui.global::<SongMenu>();
        let id = sm.get_id();
        sm.set_open(false);
        sm.set_picking(false);
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", &format!("/api/playlists/{pid}"), Some(json!({ "add": [id] }))).await {
                Ok(r) => crate::toast(w.clone(), if r["added"].as_i64().unwrap_or(0) == 0 { format!("It's already in “{}”", named(&engine, pid)) } else { format!("Added to “{}”", named(&engine, pid)) }),
                Err(e) => crate::toast(w.clone(), format!("Couldn't add it: {e}")),
            }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } });
        });
    });
    let w = ui.as_weak();
    sm.on_new_and_add(move |name| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let sm = ui.global::<SongMenu>();
        let id = sm.get_id();
        sm.set_open(false);
        sm.set_picking(false);
        let name = name.trim().to_string();
        if name.is_empty() { return; }
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/playlists", Some(json!({ "name": name, "add": [id] }))).await {
                Ok(_) => crate::toast(w.clone(), format!("Added to {name}")),
                Err(e) => crate::toast(w.clone(), format!("Couldn't create it: {e}")),
            }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } });
        });
    });
}

/// Back: what you can do with a song.
pub fn sheet_back(ui: &AppWindow) -> bool {
    let sm = ui.global::<SongMenu>();
    if !sm.get_open() { return false; }
    if sm.get_picking() { sm.set_picking(false); } else { sm.set_open(false); }
    true
}
/// What plays now, over the whole screen: first what's open in it.
pub fn now_back(ui: &AppWindow) -> bool {
    let ns = ui.global::<NowState>();
    if !ns.get_full() { return false; }
    if ns.get_asking() == "tones" { ns.set_asking("sound".into()); } else if !ns.get_asking().is_empty() { ns.set_asking("".into()); } else if !ns.get_view().is_empty() { ns.set_view("".into()); } else { ns.set_full(false); }
    true
}
/// Back from Songs, Playlists or Albums: to Home first.
pub fn tab_back(ui: &AppWindow) -> bool {
    let ms = ui.global::<MusicState>();
    if ui.get_tab() != crate::TAB_MUSIC { return false; }
    if ms.get_filter() == 0 && ms.get_asking() { ms.set_asking(false); tunes::load_home(ui, false); return true; }
    if ms.get_filter() != 0 { ms.invoke_pick_filter(0); return true; }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    fn five(shuffle: bool, order: [usize; 5], at: usize) -> Player {
        let q = |i: usize| q_of_yt(&json!({ "id": format!("song{i}"), "title": format!("{i}") }));
        Player { queue: (0..5).map(q).collect(), order: order.to_vec(), at, shuffle, ..Default::default() }
    }
    #[test]
    fn how_long_a_book_still_is() {
        let mut p = five(false, [0, 1, 2, 3, 4], 2);
        assert_eq!(book_left(&p, 100.0), "", "nobody knows how long the parts are");
        for q in p.queue.iter_mut() { q.duration = 3600.0; }
        assert_eq!(book_left(&p, 630.0), "2 h 11 min left in the book");
        p.at = 4;
        assert_eq!(book_left(&p, 20.0), "1 min left in the book");
        assert_eq!([5.0, 90.0, 900.0, 9000.0].map(back_a_bit), [0.0, 3.0, 10.0, 20.0]);
    }
    #[test]
    fn six_equalizers() { for (n, t) in PRESETS { assert!(!n.is_empty() && t.iter().all(|d| (-12..=12).contains(d))); } }
    #[test]
    fn lyrics_with_times() {
        let p = |s: &str| parse_lyrics(&json!({ "synced": s, "plain": "one\ntwo" }));
        assert_eq!(p("[ar:Someone]\n[00:12.50]One\n[00:20.00][01:02.00]Twice\n[00:30]\n[00:31.00]♪\n[01:00.00]<01:00.00>Word <01:00.50>by <3"),
            (vec![(12.5, "One".into()), (20.0, "Twice".into()), (30.0, "♪".into()), (60.0, "Word by <3".into()), (62.0, "Twice".into())], true));
        assert_eq!(p("[offset:+500]\n[00:12.50]One").0, vec![(12.0, "One".to_string())]);
        assert_eq!(p("[ti:Nothing]").1, false);
        assert_eq!(p("").0.len(), 2);
    }
    fn now(p: &Player) -> (String, String) { (p.order.iter().map(|i| p.queue[*i].title.clone()).collect(), current(p).unwrap().title) }
    #[test]
    fn moving_a_song_keeps_the_one_that_plays() {
        for at in 0..5 {
            for a in 0..5 { for b in 0..5 { for sh in [false, true] {
                let mut p = five(sh, if sh { [3, 1, 4, 0, 2] } else { [0, 1, 2, 3, 4] }, at);
                let (was, plays) = now(&p);
                assert_eq!(shift(&mut p, a, b), a != b);
                let mut want: Vec<char> = was.chars().collect();
                let c = want.remove(a);
                want.insert(b, c);
                assert_eq!(now(&p), (want.into_iter().collect(), plays), "{a} to {b}, playing {at}");
                if !sh { assert_eq!(p.order, [0, 1, 2, 3, 4]); }
            } } }
        }
        assert!(!shift(&mut five(false, [0, 1, 2, 3, 4], 0), 2, 7));
    }
}

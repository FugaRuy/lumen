//! Music: library, album / playlist pages, YouTube Music search, and the audio player
//! (its own mpv, no video) with queue, shuffle, repeat, lyrics, sleep timer, and the
//! notification / lock-screen / headphone controls (Playback.java).

use crate::images::{self, Slot};
use crate::mpv::{Event, Mpv};
use crate::{AppWindow, Card, ListState, MusicSearchState, MusicState, NowState, Song, SongMenu};
use lumen::db::{Item, ItemQuery};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
struct Q {
    id: i64,
    title: String,
    artist: String,
    album: String,
    duration: f64,
    thumb: String,
    offline: bool,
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
    lyrics: Vec<(f64, String)>,
    synced: bool,
    sleep_until: Option<Instant>,
    sleep_end_of_song: bool,
    focus_paused: bool,
    art_file: String,
    last_media: (bool, i64),
}

static AUDIO: OnceLock<Arc<Mpv>> = OnceLock::new();
static P: Mutex<Option<Player>> = Mutex::new(None);

thread_local! {
    static RESULTS: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    static SEARCH_N: RefCell<u64> = const { RefCell::new(0) };
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// The songs shown in the Songs list (for play-song by row).
    static SONG_IDS: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
    static LIST_IDS: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
}

fn engine() -> Option<Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn with<R>(f: impl FnOnce(&mut Player) -> R) -> R { let mut g = P.lock().unwrap(); f(g.get_or_insert_with(Player::default)) }
fn audio() -> Option<Arc<Mpv>> {
    if let Some(m) = AUDIO.get() { return Some(m.clone()); }
    let android = cfg!(target_os = "android");
    let opts = [
        ("vo", "null"), ("vid", "no"), ("video", "no"),
        ("ao", if android { "aaudio,audiotrack,opensles" } else { "pulse,alsa,null" }),
        ("idle", "yes"), ("keep-open", "no"), ("ytdl", "no"), ("gapless-audio", "weak"),
        ("cache", "yes"), ("demuxer-max-bytes", "50MiB"), ("audio-display", "no"),
        ("input-default-bindings", "no"), ("msg-level", "all=warn"),
    ];
    match Mpv::new(&opts) {
        Ok(m) => { let m = Arc::new(m); let _ = AUDIO.set(m.clone()); Some(m) }
        Err(e) => { eprintln!("music: {e:#}"); None }
    }
}

fn q_of(it: &Item) -> Q {
    Q {
        id: it.id,
        title: it.title.clone(),
        artist: if it.artist.is_empty() { it.uploader.clone() } else { it.artist.clone() },
        album: it.album.clone(),
        duration: it.duration.unwrap_or(0.0),
        thumb: it.thumb.clone(),
        offline: it.status == "done" && !it.file.is_empty(),
    }
}

fn song_of(q: &Q, current: Option<i64>) -> Song {
    let mut sub = vec![];
    if !q.artist.is_empty() { sub.push(q.artist.clone()); }
    if !q.album.is_empty() { sub.push(q.album.clone()); }
    Song {
        id: q.id as i32, title: q.title.as_str().into(), sub: sub.join(" · ").into(),
        duration: crate::fmt_duration(q.duration).into(), offline: q.offline, current: current == Some(q.id),
        image: Default::default(), has_image: false,
    }
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> { ModelRc::from(Rc::new(VecModel::from(v))) }

/// Where a song's picture comes from: the file's own cover if downloaded, else its thumbnail.
fn art_path(q: &Q) -> String { if q.offline { format!("/api/music/cover/{}", q.id) } else { q.thumb.clone() } }

/// Loads pictures for the songs in a model (48 dp squares).
fn load_song_art(ui: &AppWindow, which: &'static str, qs: Vec<Q>) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    let px = (48.0 * ui.window().scale_factor()) as u32;
    crate::rt().spawn(async move {
        for (row, q) in qs.into_iter().enumerate() {
            let mut img = images::load(&engine, &art_path(&q), px, px, Slot::Square).await;
            if img.is_none() && q.offline && !q.thumb.is_empty() { img = images::load(&engine, &q.thumb, px, px, Slot::Square).await; }
            let Some(img) = img else { continue };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                let m = match which {
                    "songs" => ui.global::<MusicState>().get_songs(),
                    "list" => ui.global::<ListState>().get_songs(),
                    "queue" => ui.global::<NowState>().get_queue(),
                    _ => ui.global::<MusicSearchState>().get_results(),
                };
                if let Some(mut s) = m.row_data(row) { if s.id == q.id as i32 || which == "search" { s.image = img.to_image(); s.has_image = true; m.set_row_data(row, s); } }
            });
        }
    });
}

// ---------------------------------------------------------------- library

pub fn refresh(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let ms = ui.global::<MusicState>();
    ms.set_loading(ms.get_albums().row_count() == 0 && ms.get_songs().row_count() == 0);
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let home = engine.call("GET", "/api/music", None).await.unwrap_or(Value::Null);
        let albums: Vec<Value> = home["albums"].as_array().cloned().unwrap_or_default();
        let playlists: Vec<Value> = home["playlists"].as_array().cloned().unwrap_or_default();
        let songs: Vec<Item> = serde_json::from_value(home["songs"].clone()).unwrap_or_default();
        let qs: Vec<Q> = songs.iter().map(q_of).collect();
        let current = with(|p| p.loaded);
        let (a2, p2, q2) = (albums.clone(), playlists.clone(), qs.clone());
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            let ms = ui.global::<MusicState>();
            ms.set_loading(false);
            let card = |id: i64, title: &str, sub: String| Card { id: id as i32, is_source: true, title: title.into(), sub: sub.into(), badge: "".into(), duration: "".into(), progress: 0.0, offline: false, image: Default::default(), has_image: false };
            ms.set_albums(model(a2.iter().map(|a| {
                let n = a["tracks"].as_i64().unwrap_or(0);
                let artist = a["artist"].as_str().unwrap_or("");
                card(a["id"].as_i64().unwrap_or(0), a["title"].as_str().unwrap_or(""), if artist.is_empty() { songs_n(n) } else { artist.to_string() })
            }).collect()));
            ms.set_playlists(model(p2.iter().map(|p| card(p["id"].as_i64().unwrap_or(0), p["name"].as_str().unwrap_or(""), songs_n(p["tracks"].as_i64().unwrap_or(0)))).collect()));
            SONG_IDS.with(|s| *s.borrow_mut() = q2.iter().map(|q| q.id).collect());
            ms.set_songs(model(q2.iter().map(|q| song_of(q, current)).collect()));
            load_song_art(&ui, "songs", q2);
        });
        // album & playlist covers
        let px = (160.0 * scale) as u32;
        for (row, a) in albums.iter().enumerate() {
            let path = match (a["thumb"].as_str().filter(|t| !t.is_empty()), a["first_id"].as_i64()) {
                (_, Some(first)) if a["downloaded"].as_i64().unwrap_or(0) > 0 => format!("/api/music/cover/{first}"),
                (Some(t), _) => t.to_string(),
                _ => continue,
            };
            let mut img = images::load(&engine, &path, px, px, Slot::Square).await;
            if img.is_none() { if let Some(t) = a["thumb"].as_str().filter(|t| !t.is_empty()) { img = images::load(&engine, t, px, px, Slot::Square).await; } }
            let Some(img) = img else { continue };
            set_card_image(&w, true, row, img);
        }
        for (row, p) in playlists.iter().enumerate() {
            let Some(t) = p["thumb"].as_str().filter(|t| !t.is_empty()) else { continue };
            let Some(img) = images::load(&engine, t, px / 2, px / 2, Slot::Square).await else { continue };
            set_card_image(&w, false, row, img);
        }
    });
}

fn set_card_image(w: &slint::Weak<AppWindow>, album: bool, row: usize, img: images::Pixels) {
    let w = w.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = w.upgrade() else { return };
        let ms = ui.global::<MusicState>();
        let m = if album { ms.get_albums() } else { ms.get_playlists() };
        if let Some(mut c) = m.row_data(row) { c.image = img.to_image(); c.has_image = true; m.set_row_data(row, c); }
    });
}

fn songs_n(n: i64) -> String { if n == 1 { "1 song".into() } else { format!("{n} songs") } }

fn album_items(engine: &lumen::Embedded, source: i64) -> Vec<Item> {
    let mut v = engine.app.db.items(&ItemQuery { source: Some(source), limit: Some(5000), ..Default::default() }).unwrap_or_default();
    v.sort_by_key(|i| (i.track.unwrap_or(i64::MAX), i.idx));
    v
}

fn open_list(ui: &AppWindow, playlist: bool, id: i64) {
    let Some(engine) = engine() else { return };
    let ls = ui.global::<ListState>();
    ls.set_open(true);
    ls.set_is_playlist(playlist);
    ls.set_id(id as i32);
    ls.set_songs(ModelRc::default());
    ls.set_has_cover(false);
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
        if total > 0.0 { sub.push(if total >= 3600.0 { format!("{} h {} min", (total / 3600.0) as u64, ((total % 3600.0) / 60.0) as u64) } else { format!("{} min", (total / 60.0).round() as u64) }); }
        let all_offline = !qs.is_empty() && qs.iter().all(|q| q.offline);
        let current = with(|p| p.loaded);
        let q2 = qs.clone();
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            let ls = ui.global::<ListState>();
            if ls.get_id() != id as i32 { return; }
            ls.set_title(title.as_str().into());
            ls.set_sub(sub.join(" · ").into());
            ls.set_all_offline(all_offline);
            LIST_IDS.with(|l| *l.borrow_mut() = q2.iter().map(|q| q.id).collect());
            ls.set_songs(model(q2.iter().map(|q| song_of(q, current)).collect()));
            if playlist { load_song_art(&ui, "list", q2); }
        });
        // the big cover: first song's
        if let Some(q) = qs.first() {
            let px = (240.0 * scale) as u32;
            let mut img = images::load(&engine, &art_path(q), px, px, Slot::Square).await;
            if img.is_none() && !q.thumb.is_empty() { img = images::load(&engine, &q.thumb, px, px, Slot::Square).await; }
            if let Some(img) = img {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    let ls = ui.global::<ListState>();
                    if ls.get_id() == id as i32 { ls.set_cover(img.to_image()); ls.set_has_cover(true); }
                });
            }
        }
    });
}

// ---------------------------------------------------------------- playing

/// Plays a list of songs from `start` (shuffled if asked).
pub fn play_ids(ui: &AppWindow, ids: Vec<i64>, start: usize, shuffle: bool) {
    let Some(engine) = engine() else { return };
    let queue: Vec<Q> = ids.iter().filter_map(|id| engine.app.db.item(*id)).map(|i| q_of(&i)).collect();
    if queue.is_empty() { return; }
    with(|p| {
        p.queue = queue;
        p.shuffle = shuffle || (p.shuffle && start == 0 && shuffle);
        p.shuffle = shuffle;
        reorder(p, start.min(p.queue.len() - 1));
    });
    crate::player::pause_if_open(ui);
    load_current(ui);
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
    with(|p| { p.loaded = Some(q.id); p.lyrics.clear(); p.synced = false; });
    let ns = ui.global::<NowState>();
    ns.set_has(true);
    ns.set_title(q.title.as_str().into());
    ns.set_artist(q.artist.as_str().into());
    ns.set_album(q.album.as_str().into());
    ns.set_loading(true);
    ns.set_playing(true);
    ns.set_position(0.0);
    ns.set_duration(q.duration as f32);
    ns.set_lyrics(ModelRc::default());
    ns.set_lyric_line(-1);
    ns.set_lyrics_note("Looking for lyrics…".into());
    show_queue(ui);
    mark_current(ui);
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        match engine.call("POST", &format!("/api/items/{}/source", q.id), None).await {
            Ok(src) => {
                if with(|p| p.loaded) != Some(q.id) { return; }
                let url = src["url"].as_str().unwrap_or("").to_string();
                let _ = m.command(&["loadfile", &url, "replace"]);
                let _ = m.set("pause", "no");
                if src["duration"].as_f64().is_some_and(|d| d > 0.0) {
                    let d = src["duration"].as_f64().unwrap() as f32;
                    let w = w.clone();
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ui.global::<NowState>().set_duration(d); } });
                }
            }
            Err(e) => {
                crate::toast(w.clone(), format!("Couldn't play “{}”: {e}", q.title));
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ui.global::<NowState>().set_loading(false); ui.global::<NowState>().set_playing(false); } });
                return;
            }
        }
        // cover (big) + a file for the lock screen
        let px = (420.0 * scale) as u32;
        let path = art_path(&q);
        let mut bytes = engine.bytes(&path).await.ok();
        if bytes.is_none() && !q.thumb.is_empty() { bytes = engine.bytes(&q.thumb).await.ok(); }
        if let Some(b) = bytes {
            let file = engine.app.data.join("tmp").join("now-playing.jpg");
            let _ = std::fs::create_dir_all(file.parent().unwrap());
            if let Ok(img) = image::load_from_memory(&b) {
                let _ = img.thumbnail(512, 512).to_rgb8().save(&file);
                with(|p| { p.art_file = file.to_string_lossy().into(); p.last_media = (false, -1); });
            }
            if let Some(img) = images::load(&engine, &path, px, px, Slot::Square).await.or(images::load(&engine, &q.thumb, px, px, Slot::Square).await) {
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if with(|p| p.loaded) == Some(q.id) { let ns = ui.global::<NowState>(); ns.set_cover(img.to_image()); ns.set_has_cover(true); }
                });
            }
        } else {
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ui.global::<NowState>().set_has_cover(false); } });
        }
        // lyrics
        let lyr = engine.call("GET", &format!("/api/music/lyrics/{}", q.id), None).await.unwrap_or(Value::Null);
        let (lines, synced) = parse_lyrics(&lyr);
        let shown: Vec<SharedString> = lines.iter().map(|l| SharedString::from(l.1.as_str())).collect();
        with(|p| if p.loaded == Some(q.id) { p.lyrics = lines; p.synced = synced; });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if with(|p| p.loaded) != Some(q.id) { return; }
            let ns = ui.global::<NowState>();
            ns.set_lyrics_note(if shown.is_empty() { "No lyrics found for this song".into() } else { "".into() });
            ns.set_lyrics(model(shown));
        });
    });
}

fn parse_lyrics(v: &Value) -> (Vec<(f64, String)>, bool) {
    if let Some(s) = v["synced"].as_str().filter(|s| !s.trim().is_empty()) {
        let mut out = vec![];
        for line in s.lines() {
            let Some(rest) = line.strip_prefix('[') else { continue };
            let Some((ts, text)) = rest.split_once(']') else { continue };
            let Some((m, sec)) = ts.split_once(':') else { continue };
            let (Ok(m), Ok(sec)) = (m.parse::<f64>(), sec.parse::<f64>()) else { continue };
            let t = text.trim();
            out.push((m * 60.0 + sec, if t.is_empty() { "♪".into() } else { t.to_string() }));
        }
        if !out.is_empty() { return (out, true); }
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
    ns.set_queue(model(qs.iter().map(|q| song_of(q, cur)).collect()));
    ns.set_index(at as i32);
    ns.set_shuffle(shuffle);
    ns.set_repeat(repeat);
    if ns.get_view() == "queue" { load_song_art(ui, "queue", qs); }
}

/// Highlights the playing song in every list.
fn mark_current(ui: &AppWindow) {
    let cur = with(|p| p.loaded).map(|x| x as i32);
    for m in [ui.global::<MusicState>().get_songs(), ui.global::<ListState>().get_songs(), ui.global::<NowState>().get_queue()] {
        for i in 0..m.row_count() {
            if let Some(mut s) = m.row_data(i) {
                let c = Some(s.id) == cur;
                if s.current != c { s.current = c; m.set_row_data(i, s); }
            }
        }
    }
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
    if go { load_current(ui); } else {
        // end of the queue
        if let Some(m) = AUDIO.get() { let _ = m.set("pause", "yes"); }
        ui.global::<NowState>().set_playing(false);
    }
}

pub fn pause() {
    if let Some(m) = AUDIO.get() { let _ = m.set("pause", "yes"); }
}

fn stop(ui: &AppWindow) {
    if let Some(m) = AUDIO.get() { let _ = m.command(&["stop"]); }
    with(|p| { *p = Player::default(); });
    let ns = ui.global::<NowState>();
    ns.set_has(false);
    ns.set_full(false);
    ns.set_playing(false);
    crate::jvm::media_stop();
    mark_current(ui);
}

/// Events from the audio mpv (end of song → next) — runs on its own thread.
fn events(w: slint::Weak<AppWindow>, m: Arc<Mpv>) {
    std::thread::Builder::new().name("music-events".into()).spawn(move || loop {
        match m.next_event(1.0) {
            Some(Event::Shutdown) => break,
            Some(Event::EndFile { reason: 0, .. }) => {
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if with(|p| { let s = p.sleep_end_of_song; p.sleep_end_of_song = false; s }) {
                        pause(); ui.global::<NowState>().set_playing(false); ui.global::<NowState>().set_sleep_min(0); return;
                    }
                    step(&ui, true, false);
                });
            }
            Some(Event::EndFile { reason: 4, error }) => {
                let w = w.clone();
                crate::toast(w, format!("Couldn't play this song{}", error.map(|e| format!(": {e}")).unwrap_or_default()));
            }
            Some(Event::PlaybackRestart) | Some(Event::FileLoaded) => {
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ui.global::<NowState>().set_loading(false); } });
            }
            _ => {}
        }
    }).ok();
}

/// Every 250 ms: position, lyrics line, notification, button presses, sleep timer.
fn tick(ui: &AppWindow) {
    let Some(m) = AUDIO.get().cloned() else { return };
    let ns = ui.global::<NowState>();
    // presses from the notification, lock screen or headphones
    while let Some(press) = crate::jvm::media_poll() {
        match press.as_str() {
            "play" => { let _ = m.set("pause", "no"); with(|p| p.focus_paused = false); }
            "pause" => { let _ = m.set("pause", "yes"); }
            // a call or another app's sound: pause, and carry on when it's over (if we were playing)
            "focus-pause" => { if m.get_flag("pause") == Some(false) { let _ = m.set("pause", "yes"); with(|p| p.focus_paused = true); } }
            "resume-after-focus" => { if with(|p| std::mem::take(&mut p.focus_paused)) { let _ = m.set("pause", "no"); } }
            "next" => step(ui, true, true),
            "previous" => ns.invoke_previous(),
            "stop" => { stop(ui); return; }
            s if s.starts_with("seek:") => { if let Ok(ms) = s[5..].parse::<f64>() { let _ = m.command(&["seek", &format!("{}", ms / 1000.0), "absolute"]); } }
            _ => {}
        }
    }
    if !ns.get_has() { return; }
    let pos = m.get_f64("time-pos").unwrap_or(0.0);
    let dur = m.get_f64("duration").unwrap_or(ns.get_duration() as f64);
    let paused = m.get_flag("pause").unwrap_or(true);
    ns.set_position(pos as f32);
    if dur > 0.0 { ns.set_duration(dur as f32); }
    ns.set_playing(!paused || ns.get_loading());
    // synced lyrics
    let line = with(|p| if p.synced { p.lyrics.iter().rposition(|l| l.0 <= pos + 0.3).map(|i| i as i32).unwrap_or(-1) } else { -1 });
    if line != ns.get_lyric_line() { ns.set_lyric_line(line); }
    // sleep timer
    let fire = with(|p| p.sleep_until.is_some_and(|t| Instant::now() >= t));
    if fire { let _ = m.set("pause", "yes"); with(|p| p.sleep_until = None); ns.set_sleep_min(0); }
    if let Some(t) = with(|p| p.sleep_until) { ns.set_sleep_min(t.saturating_duration_since(Instant::now()).as_secs().div_ceil(60) as i32); }
    // notification: on play/pause changes, and every 5 s so the lock screen's bar stays right
    let send = with(|p| {
        let sec = (pos as i64) / 5;
        if p.last_media != (!paused, sec) { p.last_media = (!paused, sec); Some(p.art_file.clone()) } else { None }
    });
    if let Some(art) = send {
        crate::jvm::media_update(&ns.get_title(), &ns.get_artist(), &ns.get_album(), &art, !paused, (pos * 1000.0) as i64, (dur * 1000.0) as i64);
    }
}

// ---------------------------------------------------------------- search

fn search(ui: &AppWindow, q: String, kind: i32) {
    let Some(engine) = engine() else { return };
    let q = q.trim().to_string();
    if q.is_empty() { return; }
    ui.invoke_focus_keys();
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
                    Ok(v) => {
                        crate::toast(ui.as_weak(), format!("Added {} ({})", v["title"].as_str().unwrap_or("it"), songs_n(v["tracks"].as_i64().unwrap_or(0))));
                        refresh(&ui);
                        if let Some(sid) = v["source_id"].as_i64() { open_list(&ui, false, sid); }
                    }
                    Err(e) => ss.set_note(format!("Couldn't add that link: {e}").into()),
                }
            });
        });
        return;
    }
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/music/search?q={}&kind={}", enc(&q), if kind == 1 { "albums" } else { "songs" }), None).await;
        let list: Vec<Value> = r.as_ref().ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let note = match &r { Err(e) => format!("Couldn't search: {e}"), Ok(_) if list.is_empty() => format!("Nothing found for “{q}”"), _ => String::new() };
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
                if let Some(a) = v["album"].as_str().filter(|a| !a.is_empty() && kind == 0) { sub.push(a.to_string()); }
                Song { id: i as i32, title: v["title"].as_str().unwrap_or("").into(), sub: sub.join(" · ").into(), duration: crate::fmt_duration(v["duration"].as_f64().unwrap_or(0.0)).into(), offline: false, current: false, image: Default::default(), has_image: false }
            }).collect()));
        });
        let px = (48.0 * scale) as u32;
        for (row, v) in list.iter().enumerate() {
            let Some(t) = v["thumb"].as_str().filter(|t| !t.is_empty()) else { continue };
            let Some(img) = images::load(&engine, t, px, px, Slot::Square).await else { continue };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if SEARCH_N.with(|s| *s.borrow()) != n { return; }
                let m = ui.global::<MusicSearchState>().get_results();
                if let Some(mut s) = m.row_data(row) { s.image = img.to_image(); s.has_image = true; m.set_row_data(row, s); }
            });
        }
    });
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Adds a search result to the library (and optionally downloads it); returns its ids / source.
fn add_result(ui: &AppWindow, i: usize, download: bool, then: impl FnOnce(&AppWindow, Value) + Send + 'static) {
    let Some(engine) = engine() else { return };
    let Some(v) = RESULTS.with(|r| r.borrow().get(i).cloned()) else { return };
    let w = ui.as_weak();
    let then: Box<dyn FnOnce(&AppWindow, Value) + Send> = Box::new(then);
    let then = Arc::new(Mutex::new(Some(then)));
    crate::toast(ui.as_weak(), if v["kind"] == "album" { "Adding the album…".into() } else if download { "Downloading…".into() } else { "Loading…".into() });
    let hint = json!({ "title": v["title"], "artist": v["artist"], "album": v["album"], "duration": v["duration"], "thumb": v["thumb"] });
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/music/add", Some(json!({ "url": v["url"], "download": download, "hint": hint }))).await;
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            match r {
                Ok(v) => { refresh(&ui); if let Some(f) = then.lock().unwrap().take() { f(&ui, v); } }
                Err(e) => crate::toast(ui.as_weak(), format!("Couldn't add it: {e}")),
            }
        });
    });
}

// ---------------------------------------------------------------- wiring

pub fn wire(ui: &AppWindow) {
    if let Some(m) = audio() { events(ui.as_weak(), m); }
    let t = slint::Timer::default();
    let w = ui.as_weak();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || { if let Some(ui) = w.upgrade() { tick(&ui); } });
    TIMER.with(|x| *x.borrow_mut() = Some(t));

    let ms = ui.global::<MusicState>();
    let w = ui.as_weak();
    ms.on_search(move || { if let Some(ui) = w.upgrade() { ui.global::<MusicSearchState>().set_open(true); } });
    let w = ui.as_weak();
    ms.on_open_album(move |id| { if let Some(ui) = w.upgrade() { open_list(&ui, false, id as i64); } });
    let w = ui.as_weak();
    ms.on_open_playlist(move |id| { if let Some(ui) = w.upgrade() { open_list(&ui, true, id as i64); } });
    let w = ui.as_weak();
    ms.on_play_song(move |row| {
        let Some(ui) = w.upgrade() else { return };
        let ids = SONG_IDS.with(|s| s.borrow().clone());
        play_ids(&ui, ids, row as usize, false);
    });
    let w = ui.as_weak();
    ms.on_shuffle_all(move || {
        let Some(ui) = w.upgrade() else { return };
        let ids = SONG_IDS.with(|s| s.borrow().clone());
        if ids.is_empty() { return; }
        let start = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0) as usize) % ids.len();
        play_ids(&ui, ids, start, true);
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
        sm.set_title(engine.app.db.item(id as i64).map(|i| i.title).unwrap_or_default().into());
        sm.set_context(ctx);
        sm.set_picking(false);
        sm.set_open(true);
    });

    // album / playlist page
    let ls = ui.global::<ListState>();
    let w = ui.as_weak();
    ls.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<ListState>().set_open(false); } });
    let w = ui.as_weak();
    ls.on_play(move |i| { if let Some(ui) = w.upgrade() { let ids = LIST_IDS.with(|l| l.borrow().clone()); play_ids(&ui, ids, i as usize, false); } });
    let w = ui.as_weak();
    ls.on_shuffle(move || {
        let Some(ui) = w.upgrade() else { return };
        let ids = LIST_IDS.with(|l| l.borrow().clone());
        if ids.is_empty() { return; }
        let start = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0) as usize) % ids.len();
        play_ids(&ui, ids, start, true);
    });
    let w = ui.as_weak();
    ls.on_download(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let ls = ui.global::<ListState>();
        let body = if ls.get_is_playlist() { json!({ "playlist": ls.get_id() }) } else { json!({ "source": ls.get_id() }) };
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/music/download", Some(body)).await {
                Ok(r) => crate::toast(w, if r["queued"].as_i64().unwrap_or(0) == 0 { "Already downloaded".into() } else { format!("Downloading {} — see Downloads", songs_n(r["queued"].as_i64().unwrap_or(0))) }),
                Err(e) => crate::toast(w, format!("Couldn't download: {e}")),
            }
        });
    });
    let w = ui.as_weak();
    ls.on_rename(move |name| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let id = ui.global::<ListState>().get_id();
        ui.global::<ListState>().set_title(name.clone());
        let w = w.clone();
        crate::rt().spawn(async move {
            let _ = engine.call("POST", &format!("/api/playlists/{id}"), Some(json!({ "name": name.as_str() }))).await;
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } });
        });
    });
    let w = ui.as_weak();
    ls.on_delete(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let id = ui.global::<ListState>().get_id();
        ui.global::<ListState>().set_open(false);
        let w = w.clone();
        crate::rt().spawn(async move {
            let _ = engine.call("DELETE", &format!("/api/playlists/{id}"), None).await;
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } });
        });
    });

    // now playing
    let ns = ui.global::<NowState>();
    let w = ui.as_weak();
    ns.on_toggle(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(m) = AUDIO.get() else { return };
        let paused = m.get_flag("pause").unwrap_or(true);
        // a finished queue: start again
        if paused && m.get_f64("time-pos").is_none() { load_current(&ui); return; }
        let _ = m.set("pause", if paused { "no" } else { "yes" });
        ui.global::<NowState>().set_playing(paused);
        if paused { crate::player::pause_if_open(&ui); }
    });
    let w = ui.as_weak();
    ns.on_next(move || { if let Some(ui) = w.upgrade() { step(&ui, true, true); } });
    let w = ui.as_weak();
    ns.on_previous(move || {
        let Some(ui) = w.upgrade() else { return };
        // more than 3 s in: back to the start of this song
        if AUDIO.get().and_then(|m| m.get_f64("time-pos")).unwrap_or(0.0) > 3.0 {
            if let Some(m) = AUDIO.get() { let _ = m.command(&["seek", "0", "absolute"]); }
        } else { step(&ui, false, true); }
    });
    ns.on_seek(move |s| { if let Some(m) = AUDIO.get() { let _ = m.command(&["seek", &format!("{s}"), "absolute"]); } });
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
        ui.global::<NowState>().set_repeat(r);
        crate::toast(ui.as_weak(), ["Repeat off", "Repeating the queue", "Repeating this song"][r as usize].into());
    });
    let w = ui.as_weak();
    ns.on_show(move |v| {
        let Some(ui) = w.upgrade() else { return };
        ui.global::<NowState>().set_view(v.clone());
        if v == "queue" { show_queue(&ui); }
    });
    let w = ui.as_weak();
    ns.on_play_at(move |row| {
        let Some(ui) = w.upgrade() else { return };
        with(|p| p.at = (row as usize).min(p.order.len().saturating_sub(1)));
        load_current(&ui);
    });
    let w = ui.as_weak();
    ns.on_remove_at(move |row| {
        let Some(ui) = w.upgrade() else { return };
        let row = row as usize;
        let reload = with(|p| {
            if row >= p.order.len() || p.order.len() == 1 { return false; }
            p.order.remove(row);
            if row < p.at { p.at -= 1; false } else if row == p.at { p.at = p.at.min(p.order.len() - 1); true } else { false }
        });
        if reload { load_current(&ui); } else { show_queue(&ui); }
    });
    let w = ui.as_weak();
    ns.on_more(move || {
        let Some(ui) = w.upgrade() else { return };
        if let Some(id) = with(|p| p.loaded) { ui.global::<MusicState>().invoke_more(id as i32, "".into()); }
    });
    let w = ui.as_weak();
    ns.on_sleep(move |min| {
        let Some(ui) = w.upgrade() else { return };
        with(|p| {
            p.sleep_end_of_song = min < 0;
            p.sleep_until = if min > 0 { Some(Instant::now() + Duration::from_secs(min as u64 * 60)) } else { None };
        });
        ui.global::<NowState>().set_sleep_min(min.max(0));
        crate::toast(ui.as_weak(), match min { 0 => "Sleep timer off".into(), m if m < 0 => "Music stops after this song".into(), m => format!("Music stops in {m} min") });
    });
    let w = ui.as_weak();
    ns.on_stop(move || { if let Some(ui) = w.upgrade() { stop(&ui); } });

    // search
    let ss = ui.global::<MusicSearchState>();
    let w = ui.as_weak();
    ss.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<MusicSearchState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    ss.on_search(move |q, k| { if let Some(ui) = w.upgrade() { search(&ui, q.to_string(), k); } });
    let w = ui.as_weak();
    ss.on_play(move |i| {
        let Some(ui) = w.upgrade() else { return };
        add_result(&ui, i as usize, false, |ui, v| {
            let ids: Vec<i64> = v["ids"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
            if !ids.is_empty() { play_ids(ui, ids, 0, false); }
        });
    });
    let w = ui.as_weak();
    ss.on_add(move |i| {
        let Some(ui) = w.upgrade() else { return };
        add_result(&ui, i as usize, false, |ui, v| {
            crate::toast(ui.as_weak(), format!("Added {} to your library", v["title"].as_str().unwrap_or("it")));
            if let Some(sid) = v["source_id"].as_i64() { if v["tracks"].as_i64().unwrap_or(0) > 1 { open_list(ui, false, sid); } }
        });
    });
    let w = ui.as_weak();
    ss.on_download(move |i| {
        let Some(ui) = w.upgrade() else { return };
        add_result(&ui, i as usize, true, |ui, _| { crate::toast(ui.as_weak(), "Downloading — see Downloads".into()); });
    });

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
            "play-next" | "queue" => {
                let Some(it) = engine.app.db.item(id) else { return };
                let empty = with(|p| p.queue.is_empty());
                if empty { play_ids(&ui, vec![id], 0, false); } else {
                    with(|p| {
                        p.queue.push(q_of(&it));
                        let qi = p.queue.len() - 1;
                        if what == "play-next" { p.order.insert((p.at + 1).min(p.order.len()), qi); } else { p.order.push(qi); }
                    });
                    show_queue(&ui);
                    crate::toast(ui.as_weak(), if what == "play-next" { "Plays next".into() } else { "Added to the queue".into() });
                }
                sm.set_open(false);
            }
            "playlist" => {
                let ms = ui.global::<MusicState>();
                sm.set_playlists(ms.get_playlists());
                sm.set_picking(true);
            }
            "download" => {
                sm.set_open(false);
                let w = w.clone();
                crate::rt().spawn(async move {
                    match engine.call("POST", "/api/music/download", Some(json!({ "ids": [id] }))).await {
                        Ok(r) => crate::toast(w, if r["queued"].as_i64().unwrap_or(0) == 0 { "Already downloaded".into() } else { "Downloading — see Downloads".into() }),
                        Err(e) => crate::toast(w, format!("Couldn't download: {e}")),
                    }
                });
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
                        let _ = engine.call("POST", &format!("/api/playlists/{pid}"), Some(json!({ "remove": id }))).await;
                        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { open_list(&ui, true, pid); refresh(&ui); } });
                    });
                }
            }
            "remove-file" => {
                sm.set_open(false);
                let w = w.clone();
                crate::rt().spawn(async move {
                    match engine.call("POST", "/api/items/bulk", Some(json!({ "ids": [id], "action": "remove-file" }))).await {
                        Ok(r) if r["count"].as_i64().unwrap_or(0) > 0 => crate::toast(w.clone(), "Download deleted — the song stays in your library".into()),
                        Ok(_) => crate::toast(w.clone(), "Nothing downloaded to delete".into()),
                        Err(e) => crate::toast(w.clone(), format!("Couldn't delete it: {e}")),
                    }
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } });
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
                Ok(r) => crate::toast(w.clone(), if r["added"].as_i64().unwrap_or(0) == 0 { "Already in that playlist".into() } else { "Added to the playlist".into() }),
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

/// Back gesture inside Music; true if it did something.
pub fn back(ui: &AppWindow) -> bool {
    let sm = ui.global::<SongMenu>();
    if sm.get_open() { if sm.get_picking() { sm.set_picking(false); } else { sm.set_open(false); } return true; }
    let ns = ui.global::<NowState>();
    if ns.get_full() { if !ns.get_view().is_empty() { ns.set_view("".into()); } else { ns.set_full(false); } return true; }
    if ui.global::<ListState>().get_open() { ui.global::<ListState>().set_open(false); return true; }
    if ui.global::<MusicSearchState>().get_open() { ui.global::<MusicSearchState>().invoke_back(); return true; }
    false
}

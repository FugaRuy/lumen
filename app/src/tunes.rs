//! The Music tab: what's on Home, Songs, Playlists and Albums, a mood's page and the new releases, and the colours and
//! pictures of its tiles. (music.rs plays; src/taste.rs and src/collection.rs choose.)

use crate::images::{self, Pixels, Slot};
use crate::look;
use crate::music::*;
use crate::{AppWindow, ListState, MShelf, MusicPage, MusicSearchState, MusicState, NowState, Song, Tile};
use lumen::db::Item;
use serde_json::{json, Value};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

thread_local! {
    /// What's behind the tiles of each list ("recent", "albums", "shelf0"…).
    static TILES: RefCell<HashMap<String, Vec<Value>>> = RefCell::default();
    static PICKS: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    /// All songs of the library, and the rows shown (after filter and order).
    static SONGS: RefCell<Vec<(Q, i64)>> = const { RefCell::new(Vec::new()) };
    static SONG_IDS: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
    /// Small pictures of songs by item, so ordering or filtering doesn't make them blink.
    static ART: RefCell<HashMap<i64, Image>> = RefCell::default();
    static ASKED: Cell<bool> = const { Cell::new(false) };
    /// When the account's playlists, albums and shelves were read.
    static THEIRS: Cell<Option<Instant>> = const { Cell::new(None) };
    static LIKED: Cell<Option<i64>> = const { Cell::new(None) };
    /// Counts pages opened: a slow answer for one you left is dropped.
    static PAGE: Cell<u64> = const { Cell::new(0) };
}

pub fn picks() -> Vec<Value> { PICKS.with(|p| p.borrow().clone()) }

// ---------------------------------------------------------------- tiles

/// The hue of a mood. Which colours people link with which feelings is much the same around the world (Jonauskaite et al.
/// 2020): yellow and orange with joy, red with love, blue with calm and, greyer, with sadness.
fn mood_hue(title: &str) -> Option<(f32, f32)> {
    Some(match title.to_lowercase().as_str() {
        "chill" | "relax" => (205.0, 1.0),
        "commute" => (58.0, 0.8),
        "energize" | "energise" | "energy boosters" => (48.0, 1.2),
        "feel good" => (84.0, 1.1),
        "focus" => (250.0, 0.9),
        "gaming" => (145.0, 1.0),
        "party" => (345.0, 1.2),
        "romance" => (12.0, 1.1),
        "sad" => (262.0, 0.35),
        "sleep" => (284.0, 0.8),
        "workout" | "work out" => (30.0, 1.2),
        "christmas" => (22.0, 1.1),
        _ => return None,
    })
}

fn tile(i: usize, v: &Value) -> Tile {
    let title = v["title"].as_str().unwrap_or("");
    let kind = v["kind"].as_str().unwrap_or("song");
    let (tint, tint2, ink) = match kind {
        "mood" => { let (h, c) = mood_hue(title).unwrap_or((i as f32 * 47.0 + 20.0, 0.9)); look::tile(h, c) }
        "liked" => look::tile(352.0, 1.2),
        "phone" => look::tile(168.0, 0.95),
        "lately" => look::tile(262.0, 1.05),
        _ => look::tile(look::hue_of(title), 0.6),
    };
    Tile { id: i as i32, title: title.into(), sub: v["artist"].as_str().unwrap_or("").into(), kind: kind.into(), image: Default::default(), has_image: false, tint, tint2, ink }
}

fn list_of(ui: &AppWindow, place: &str) -> Option<ModelRc<Tile>> {
    let ms = ui.global::<MusicState>();
    let nth = |m: ModelRc<MShelf>, p: &str| Some(m.row_data(p.parse().ok()?)?.items);
    Some(match place {
        "recent" => ms.get_recent(), "artists" => ms.get_artists(), "moods" => ms.get_moods(), "found" => ms.get_found_artists(),
        "lists" => ms.get_lists(), "playlists" => ms.get_playlists(), "mixes" => ms.get_mixes(), "their-playlists" => ms.get_their_playlists(),
        "albums" => ms.get_albums(), "their-albums" => ms.get_their_albums(), "more-albums" => ms.get_more_albums(),
        "browse" => ui.global::<MusicSearchState>().get_browse(),
        p => if let Some(n) = p.strip_prefix("shelf") { nth(ms.get_shelves(), n)? } else if let Some(n) = p.strip_prefix("page") { nth(ui.global::<MusicPage>().get_shelves(), n)? } else { nth(ui.global::<ListState>().get_shelves(), p.strip_prefix("list")?)? },
    })
}

/// Shows tiles in one of Music's lists; nothing happens when they're there already.
pub fn show(ui: &AppWindow, place: &str, vals: Vec<Value>, dp: f32) {
    if TILES.with(|t| t.borrow().get(place) == Some(&vals)) { return; }
    let m = model(vals.iter().enumerate().map(|(i, v)| tile(i, v)).collect::<Vec<_>>());
    // The pictures that stay the same don't blink.
    if let Some(old) = list_of(ui, place) {
        TILES.with(|t| if let Some(was) = t.borrow().get(place) {
            for (i, v) in vals.iter().enumerate() {
                let Some(o) = was.iter().position(|w| w["id"] == v["id"] && w["thumb"] == v["thumb"] && w["covers"] == v["covers"] && w["title"] == v["title"]).and_then(|j| old.row_data(j)).filter(|o| o.has_image) else { continue };
                let mut n = m.row_data(i).expect("made above");
                (n.image, n.has_image, n.tint, n.tint2, n.ink) = (o.image, true, o.tint, o.tint2, o.ink);
                m.set_row_data(i, n);
            }
        });
    }
    let ms = ui.global::<MusicState>();
    match place {
        "recent" => ms.set_recent(m), "artists" => ms.set_artists(m), "moods" => ms.set_moods(m), "found" => ms.set_found_artists(m),
        "lists" => ms.set_lists(m), "playlists" => ms.set_playlists(m), "mixes" => ms.set_mixes(m), "their-playlists" => ms.set_their_playlists(m),
        "albums" => ms.set_albums(m), "their-albums" => ms.set_their_albums(m), "more-albums" => ms.set_more_albums(m),
        "browse" => ui.global::<MusicSearchState>().set_browse(m),
        _ => return,
    }
    TILES.with(|t| t.borrow_mut().insert(place.into(), vals.clone()));
    // The long ones get their pictures when they come into view (tile_seen).
    if dp > 0.0 { pictures(ui, place.into(), vals, dp); }
}

/// The same for shelves with a title ("shelf", "page" or "list").
pub fn show_shelves(ui: &AppWindow, group: &'static str, shelves: Vec<(String, Vec<Value>)>) {
    let same = TILES.with(|t| { let t = t.borrow(); shelves.iter().enumerate().all(|(i, s)| t.get(&format!("{group}{i}")) == Some(&s.1)) && !t.contains_key(&format!("{group}{}", shelves.len())) });
    if same { return; }
    let m = model(shelves.iter().map(|(title, l)| MShelf { title: title.as_str().into(), items: model(l.iter().enumerate().map(|(i, v)| tile(i, v)).collect()) }).collect::<Vec<_>>());
    match group { "shelf" => ui.global::<MusicState>().set_shelves(m), "page" => ui.global::<MusicPage>().set_shelves(m), _ => ui.global::<ListState>().set_shelves(m) }
    TILES.with(|t| { let mut t = t.borrow_mut(); t.retain(|k, _| !(k.starts_with(group) && k[group.len()..].bytes().all(|b| b.is_ascii_digit()) && k.len() > group.len())); for (i, s) in shelves.into_iter().enumerate() { t.insert(format!("{group}{i}"), s.1); } });
}

/// Four covers as one picture.
fn mosaic(l: &[Pixels]) -> Option<Pixels> {
    let (s, first) = (l.first()?.w, l.first()?);
    if l.len() < 4 { return Some(first.clone()); }
    let mut out = vec![0u8; (s * s * 4) as usize];
    let h = s / 2;
    for (n, p) in l.iter().take(4).enumerate() {
        let (ox, oy) = ((n as u32 % 2) * h, (n as u32 / 2) * h);
        for y in 0..h { for x in 0..h {
            let (a, b) = ((((y * p.h / h) * p.w + x * p.w / h) * 4) as usize, (((y + oy) * s + x + ox) * 4) as usize);
            out[b..b + 4].copy_from_slice(&p.rgba[a..a + 4]);
        } }
    }
    Some(Pixels::new(s, s, &out))
}

/// A tile's picture and the colours in it.
async fn picture(engine: &lumen::Embedded, v: &Value, px: u32) -> Option<(Pixels, (Color, Color, Color))> {
    let mut paths: Vec<String> = v["covers"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(String::from)).collect();
    if paths.len() < 4 { paths.truncate(1); }
    if paths.is_empty() { paths = ["cover", "thumb"].iter().filter_map(|k| v[*k].as_str()).filter(|t| !t.is_empty()).map(String::from).collect(); }
    let mut l = vec![];
    for p in &paths {
        if let Some(p) = images::load(engine, p, px, px, Slot::Square).await { l.push(p); if v["covers"].is_null() { break; } }
    }
    tokio::task::spawn_blocking(move || { let p = mosaic(&l)?; let c = look::tints(&p.rgba); Some((p, c)) }).await.ok().flatten()
}

fn put_picture(ui: &AppWindow, place: &str, i: usize, v: &Value, (p, c): (Pixels, (Color, Color, Color))) {
    // The list may have changed meanwhile.
    if !TILES.with(|t| t.borrow().get(place).and_then(|l| l.get(i)) == Some(v)) { return; }
    let Some(m) = list_of(ui, place) else { return };
    if let Some(mut t) = m.row_data(i) {
        t.image = p.to_image();
        t.has_image = true;
        // Lumen's own lists keep their colours.
        if !matches!(v["kind"].as_str(), Some("liked" | "phone" | "lately")) { (t.tint, t.tint2, t.ink) = c; }
        m.set_row_data(i, t);
    }
}

/// Loads all pictures of a short list, a few at a time.
fn pictures(ui: &AppWindow, place: String, vals: Vec<Value>, dp: f32) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    let px = ((dp * ui.window().scale_factor()) as u32).clamp(32, 640);
    let have: HashSet<usize> = list_of(ui, &place).map(|m| m.iter().enumerate().filter(|(_, t)| t.has_image).map(|x| x.0).collect()).unwrap_or_default();
    crate::rt().spawn(async move {
        use futures::StreamExt;
        let jobs = vals.into_iter().enumerate().filter(|(i, _)| !have.contains(i)).map(|(i, v)| { let engine = engine.clone(); async move { let p = picture(&engine, &v, px).await; (i, v, p) } });
        let mut s = futures::stream::iter(jobs).buffer_unordered(4);
        while let Some((i, v, made)) = s.next().await {
            let (Some(made), w, place) = (made, w.clone(), place.clone()) else { continue };
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { put_picture(&ui, &place, i, &v, made); } });
        }
    });
}

/// A tile came into view: its picture, the ones asked for last first. Those seen longest ago lose theirs again: on a sharp
/// screen each takes 1.6 MB.
fn tile_seen(ui: &AppWindow, place: &str, i: usize) {
    type Want = (String, usize, Value);
    static WANTED: parking_lot::Mutex<(Vec<Want>, usize)> = parking_lot::Mutex::new((Vec::new(), 0));
    thread_local! { static SHOWN: RefCell<Vec<(String, usize)>> = const { RefCell::new(Vec::new()) }; }
    let Some(engine) = engine() else { return };
    let Some(v) = TILES.with(|t| t.borrow().get(place).and_then(|l| l.get(i)).cloned()) else { return };
    let old = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|x| !(x.0 == place && x.1 == i));
        s.push((place.to_string(), i));
        let n = s.len().saturating_sub(60);
        s.drain(..n).collect::<Vec<_>>()
    });
    for (p, i) in old { if let Some(m) = list_of(ui, &p) { if let Some(mut t) = m.row_data(i).filter(|t| t.has_image) { t.image = Default::default(); t.has_image = false; m.set_row_data(i, t); } } }
    if list_of(ui, place).and_then(|m| m.row_data(i)).is_none_or(|t| t.has_image) { return; }
    {
        let mut l = WANTED.lock();
        l.0.retain(|x| !(x.0 == place && x.1 == i));
        l.0.push((place.to_string(), i, v));
        if l.0.len() > 40 { l.0.remove(0); }
        if l.1 >= 4 { return; }
        l.1 += 1;
    }
    let w = ui.as_weak();
    let px = ((170.0 * ui.window().scale_factor()) as u32).clamp(32, 640);
    crate::rt().spawn(async move {
        loop {
            let (place, i, v) = { let mut l = WANTED.lock(); match l.0.pop() { Some(x) => x, None => { l.1 -= 1; return; } } };
            let (Some(made), w) = (picture(&engine, &v, px).await, w.clone()) else { continue };
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { put_picture(&ui, &place, i, &v, made); } });
        }
    });
}

/// A tile was tapped.
fn open(ui: &AppWindow, place: &str, i: usize) {
    let Some(v) = TILES.with(|t| t.borrow().get(place).and_then(|l| l.get(i)).cloned()) else { return };
    let kind = v["kind"].as_str().unwrap_or("song");
    if let Some(own) = v["own"].as_i64() { return open_list(ui, kind == "playlist", own); }
    match kind {
        "mood" => open_mood(ui, &v),
        "mix" => artist_mix(ui, &v),
        "liked" | "phone" | "lately" => open_own(ui, kind),
        _ => open_yt(ui, v),
    }
}

// ---------------------------------------------------------------- Home

/// "Thursday evening": what the mix is called.
fn moment() -> String {
    // SAFETY: both only write into the values given to them.
    let t = unsafe { let now = libc::time(std::ptr::null_mut()); let mut t: libc::tm = std::mem::zeroed(); libc::localtime_r(&now, &mut t); t };
    let hour = t.tm_hour;
    // After midnight it's still the evening before.
    let day = if hour < 5 { (t.tm_wday + 6) % 7 } else { t.tm_wday };
    let part = match hour { 5..=11 => "morning", 12..=16 => "afternoon", 17..=21 => "evening", _ => "night" };
    format!("{} {part}", ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][day.clamp(0, 6) as usize])
}

/// "Songs like A, B and C": the artists that come first in the mix.
fn like_who(songs: &[Value]) -> String {
    let mut names: Vec<String> = vec![];
    for s in songs {
        let n = s["artist"].as_str().unwrap_or("").split([',', '&', '•']).next().unwrap_or("").trim().to_string();
        if !n.is_empty() && !names.contains(&n) { names.push(n); }
        if names.len() == 3 { break; }
    }
    match names.as_slice() { [] => String::new(), [a] => format!("With {a}"), [a, b] => format!("With {a} and {b}"), [a, b, c, ..] => format!("With {a}, {b}, {c} and more like them") }
}

/// Music → Home: songs that fit you (src/taste.rs), what you played last, your artists and moods. `fresh`: other songs.
pub fn load_home(ui: &AppWindow, fresh: bool) { home(ui, fresh, false) }
/// `by_itself`: nobody asked for other songs, yesterday's are just old.
fn home(ui: &AppWindow, fresh: bool, by_itself: bool) {
    let Some(engine) = engine() else { return };
    let ms = ui.global::<MusicState>();
    ms.set_mix_name(moment().into());
    if fresh || ms.get_picks().row_count() == 0 { ms.set_home_loading(true); }
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let r = engine.call("GET", if fresh { "/api/ytm/foryou?fresh=1" } else { "/api/ytm/foryou" }, None).await;
        let e2 = engine.clone();
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            let ms = ui.global::<MusicState>();
            ms.set_home_loading(false);
            let v = match r { Ok(v) => v, Err(e) => { ms.set_home_note(lumen::words::once(&format!("Couldn't reach YouTube Music: {e}")).into()); return; } };
            let arr = |k: &str| v[k].as_array().cloned().unwrap_or_default();
            let (songs, recent, likes) = (arr("songs"), arr("recent"), arr("likes"));
            ms.set_home_note(if songs.is_empty() && v["empty"] != true { "Couldn't find songs for you right now. Is there internet?".into() } else { "".into() });
            // Nothing to go by: ask, once.
            if v["empty"] == true && !ASKED.replace(true) { ms.set_asking(true); }
            show(&ui, "recent", recent, 64.0);
            // From yesterday: others are on their way, and take their place when you aren't busy with these.
            if v["old"] == true && !crate::net::off() { home(&ui, true, true); }
            let likes: Vec<SharedString> = likes.iter().filter_map(|l| l.as_str().map(SharedString::from)).collect();
            if !ms.get_likes().iter().eq(likes.iter().cloned()) { ms.set_likes(model(likes)); }
            let same = PICKS.with(|p| p.borrow().iter().map(|s| &s["id"]).eq(songs.iter().map(|s| &s["id"])));
            let busy = by_itself && !PICKS.with(|p| p.borrow().is_empty()) && ui.get_tab() == crate::TAB_MUSIC && (!ui.global::<crate::Tops>().get_at() || crate::smooth::touched(700));
            if busy || same && !songs.is_empty() {
                // The same songs; one may have been downloaded or deleted since.
                for v in &songs { let (st, pct) = remote_state(v); show_remote(&ui, v["id"].as_str().unwrap_or(""), st, pct); }
                mark_current(&ui);
                return;
            }
            ms.set_mix_sub(like_who(&songs).into());
            ms.set_has_mix_label(false);
            crate::mark("Music filled");
            ms.set_picks(model(songs.iter().enumerate().map(|(i, s)| remote_song(i, s, "")).collect()));
            PICKS.with(|p| *p.borrow_mut() = songs.clone());
            mark_current(&ui);
            if let Some(t) = songs.first().and_then(|s| s["thumb"].as_str()).map(String::from) { label(&ui, t, |ui, l| { let ms = ui.global::<MusicState>(); ms.set_mix_label(l); ms.set_has_mix_label(true); }); }
            thumbs(ui.as_weak(), e2, songs, (50.0 * scale) as u32, |ui| ui.global::<MusicState>().get_picks(), |s: &mut Song, img| { s.image = img.to_image(); s.has_image = true; });
        });
        // The rest comes after the songs, so they aren't slowed down.
        let artists = engine.call("GET", "/api/ytm/artists", None).await.unwrap_or(Value::Null);
        let moods = engine.call("GET", "/api/ytm/moods", None).await.unwrap_or(Value::Null);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let l: Vec<Value> = artists.as_array().into_iter().flatten().map(|a| json!({ "kind": "artist", "id": a["id"], "title": a["name"], "thumb": a["thumb"] })).collect();
            show(&ui, "mixes", l.iter().take(10).map(|a| { let mut a = a.clone(); a["kind"] = json!("mix"); a }).collect(), 0.0);
            show(&ui, "artists", l, 104.0);
            let all: Vec<Value> = moods.as_array().into_iter().flatten().map(|m| json!({ "kind": "mood", "id": m["params"], "title": m["title"], "group": m["group"] })).collect();
            show(&ui, "moods", all.iter().filter(|m| m["group"] == 0 || mood_hue(m["title"].as_str().unwrap_or("")).is_some()).cloned().collect(), 0.0);
            show(&ui, "browse", all, 0.0);
        });
    });
    theirs(ui, false);
}

/// Pulled down: all of it again, with other songs in the mix.
pub fn again(ui: &AppWindow) {
    if crate::net::off() { return refresh(ui); }
    let f = ui.global::<MusicState>().get_filter();
    theirs(ui, true);
    if f == 0 { load_home(ui, true); } else { refresh(ui); }
}

/// The signed-in account's playlists, albums and shelves (not more often than every ten minutes).
pub fn theirs(ui: &AppWindow, now: bool) {
    let Some(engine) = engine() else { return };
    if !now && THEIRS.get().is_some_and(|t| t.elapsed() < Duration::from_secs(600)) { return; }
    THEIRS.set(Some(Instant::now()));
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", "/api/ytm/account", None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let Ok(v) = r else { THEIRS.set(None); return };
            let arr = |k: &str| v[k].as_array().cloned().unwrap_or_default();
            let kind = |l: Vec<Value>| l.iter().map(tidied).collect::<Vec<_>>();
            show(&ui, "their-playlists", kind(arr("playlists")), 0.0);
            show(&ui, "their-albums", kind(arr("albums")), 0.0);
            show_shelves(&ui, "shelf", arr("shelves").into_iter().map(|s| (s["title"].as_str().unwrap_or("").to_string(), kind(s["items"].as_array().cloned().unwrap_or_default()))).filter(|s| s.1.len() >= 2).take(6).collect());
        });
    });
}

/// "Album • The Low Tide" says twice what it is: "The Low Tide".
fn tidy(sub: &str) -> String {
    let p: Vec<&str> = sub.split(" • ").filter(|p| !matches!(*p, "Album" | "Single" | "EP" | "Playlist" | "Song" | "Video" | "Artist")).collect();
    if p.is_empty() { sub.to_string() } else { p.join(" · ") }
}

pub fn tidied(x: &Value) -> Value { let mut x = x.clone(); x["artist"] = json!(tidy(x["artist"].as_str().unwrap_or(""))); x }

/// A cover as the round label of a record.
pub fn label(ui: &AppWindow, thumb: String, then: impl FnOnce(&AppWindow, Image) + Send + 'static) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    let px = (110.0 * ui.window().scale_factor()) as u32;
    crate::rt().spawn(async move {
        let Some(p) = images::load(&engine, &thumb, px, px, Slot::Square).await else { return };
        let p = p.round();
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { then(&ui, p.to_image()); } });
    });
}

/// An artist's songs and what's like them, without end.
fn artist_mix(ui: &AppWindow, v: &Value) {
    let Some(engine) = engine() else { return };
    let (name, id) = (v["title"].as_str().unwrap_or("").to_string(), v["id"].as_str().unwrap_or("").to_string());
    crate::toast(ui.as_weak(), format!("A mix with {name}…"));
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let mut songs: Vec<Value> = if id.is_empty() { vec![] } else { engine.call("GET", &format!("/api/ytm/browse/{}", enc(&id)), None).await.ok().and_then(|v| v["songs"].as_array().cloned()).unwrap_or_default() };
        if songs.is_empty() { songs = engine.call("GET", &format!("/api/ytm/search?q={}&filter=songs", enc(&name)), None).await.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default(); }
        songs.truncate(6);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if songs.is_empty() { crate::toast(ui.as_weak(), format!("Couldn't find songs of {name}")); return; }
            // Not the same song every time.
            let i = random(songs.len());
            play_yt(&ui, vec![songs.swap_remove(i)], 0, 0.0, true);
            ui.global::<NowState>().set_from(format!("mix:{name}").into());
        });
    });
}

// ---------------------------------------------------------------- pages with shelves

fn open_page(ui: &AppWindow, title: &str, path: String, hue: Option<(f32, f32)>) {
    let Some(engine) = engine() else { return };
    let mp = ui.global::<MusicPage>();
    show_shelves(ui, "page", vec![]);
    mp.set_shelves(ModelRc::default());
    mp.set_title(title.into());
    mp.set_note("".into());
    mp.set_loading(true);
    look::page_hue(ui, "page", hue);
    mp.set_open(true);
    let n = PAGE.with(|p| { p.set(p.get() + 1); p.get() });
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", &path, None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if PAGE.get() != n { return; }
            let mp = ui.global::<MusicPage>();
            mp.set_loading(false);
            match r {
                Ok(v) => {
                    let l: Vec<(String, Vec<Value>)> = v["shelves"].as_array().into_iter().flatten().map(|s| (s["title"].as_str().unwrap_or("").to_string(), s["items"].as_array().into_iter().flatten().map(tidied).collect::<Vec<_>>())).filter(|s| !s.1.is_empty()).collect();
                    if l.is_empty() { mp.set_note("Nothing here right now".into()); }
                    show_shelves(&ui, "page", l);
                }
                Err(e) => mp.set_note(lumen::words::once(&format!("Couldn't reach YouTube Music: {e}")).into()),
            }
        });
    });
}
fn open_mood(ui: &AppWindow, v: &Value) {
    let title = v["title"].as_str().unwrap_or("");
    open_page(ui, title, format!("/api/ytm/mood?params={}", enc(v["id"].as_str().unwrap_or(""))), mood_hue(title).map(|m| (m.0, m.1.min(1.0))));
}

// ---------------------------------------------------------------- Songs, Playlists, Albums

/// Reads the library again.
pub fn refresh(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let ms = ui.global::<MusicState>();
    if !crate::net::off() {
        if ms.get_filter() == 0 { load_home(ui, false); } else { theirs(ui, false); }
        if ms.get_filter() == 1 { more_albums(ui); }
    }
    ms.set_loading(ms.get_albums().row_count() == 0 && SONGS.with(|s| s.borrow().is_empty()));
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let home = engine.call("GET", "/api/music", None).await.unwrap_or(Value::Null);
        let songs: Vec<Item> = serde_json::from_value(home["songs"].clone()).unwrap_or_default();
        let songs: Vec<(Q, i64)> = songs.iter().map(|i| (q_of(i), i.last_played)).collect();
        let liked = engine.app.db.liked_playlist();
        let covers = |id: i64| engine.app.db.playlist_covers(id);
        let albums: Vec<Value> = home["albums"].as_array().into_iter().flatten().map(|a| {
            let own_cover = a["first_id"].as_i64().filter(|_| a["downloaded"].as_i64().unwrap_or(0) > 0).map(|f| format!("/api/music/cover/{f}"));
            let artist = a["artist"].as_str().unwrap_or("");
            json!({ "kind": "album", "own": a["id"], "id": a["id"], "title": a["title"], "artist": if artist.is_empty() { songs_n(a["tracks"].as_i64().unwrap_or(0)) } else { artist.to_string() }, "cover": own_cover, "thumb": a["thumb"] })
        }).collect();
        let mut n_liked = 0;
        let playlists: Vec<Value> = home["playlists"].as_array().into_iter().flatten().filter_map(|p| {
            let id = p["id"].as_i64()?;
            if Some(id) == liked { n_liked = p["tracks"].as_i64().unwrap_or(0); return None; }
            Some(json!({ "kind": "playlist", "own": id, "id": id, "title": p["name"], "artist": songs_n(p["tracks"].as_i64().unwrap_or(0)), "covers": covers(id) }))
        }).collect();
        // Lumen's own lists
        let four = |l: Vec<&Q>| { let mut c: Vec<String> = vec![]; for q in l { if !q.thumb.is_empty() && !c.contains(&q.thumb) { c.push(q.thumb.clone()); } if c.len() == 4 { break; } } c };
        let phone: Vec<&Q> = songs.iter().map(|s| &s.0).filter(|q| q.offline).collect();
        let lately = lately(&songs);
        let lists = vec![
            json!({ "kind": "liked", "id": "liked", "title": "Liked songs", "artist": if n_liked == 0 { "Tap the heart on a song to add it".to_string() } else { songs_n(n_liked) }, "covers": liked.map(covers).unwrap_or_default() }),
            json!({ "kind": "phone", "id": "phone", "title": "On this phone", "artist": if phone.is_empty() { "Downloaded songs play without internet".to_string() } else { songs_n(phone.len() as i64) }, "covers": four(phone) }),
            json!({ "kind": "lately", "id": "lately", "title": "Played lately", "artist": if lately.is_empty() { "Nothing yet".to_string() } else { songs_n(lately.len() as i64) }, "covers": four(lately) }),
        ];
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            LIKED.set(liked);
            ui.global::<MusicState>().set_loading(false);
            show(&ui, "albums", albums, 0.0);
            show(&ui, "playlists", playlists, 0.0);
            show(&ui, "lists", lists, 180.0);
            SONGS.with(|s| *s.borrow_mut() = songs);
            arrange(&ui);
        });
    });
}

fn lately(songs: &[(Q, i64)]) -> Vec<&Q> {
    let mut l: Vec<&(Q, i64)> = songs.iter().filter(|s| s.1 > 0).collect();
    l.sort_by_key(|s| std::cmp::Reverse(s.1));
    l.into_iter().take(100).map(|s| &s.0).collect()
}

/// Albums by artists you like, under your own.
fn more_albums(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let ms = ui.global::<MusicState>();
    if ms.get_more_albums().row_count() == 0 { ms.set_albums_loading(true); }
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", "/api/ytm/albums", None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            ui.global::<MusicState>().set_albums_loading(false);
            let Ok(v) = r else { return };
            show(&ui, "more-albums", v.as_array().into_iter().flatten().map(|a| { let mut a = a.clone(); if let Some(y) = a["year"].as_str().filter(|y| !y.is_empty()) { a["artist"] = json!(format!("{} · {y}", a["artist"].as_str().unwrap_or(""))); } a }).collect(), 0.0);
        });
    });
}

/// Puts the songs in the order asked for, with only those asked for.
pub fn arrange(ui: &AppWindow) {
    let ms = ui.global::<MusicState>();
    let (only, sort, q) = (ms.get_songs_offline() || crate::net::off(), ms.get_songs_sort(), ms.get_songs_query().trim().to_lowercase());
    let has = |s: &str| s.to_lowercase().contains(&q);
    let mut l: Vec<Q> = SONGS.with(|s| s.borrow().iter().map(|s| &s.0).filter(|s| (!only || s.offline) && (q.is_empty() || has(&s.title) || has(&s.artist) || has(&s.album))).cloned().collect());
    // "The Low Tide" is under L.
    let key = |s: &str| { let s = s.trim().to_lowercase(); s.strip_prefix("the ").map(String::from).unwrap_or(s) };
    match sort { 1 => l.sort_by_cached_key(|s| key(&s.title)), 2 => l.sort_by_cached_key(|s| (s.artist.is_empty(), key(&s.artist), key(&s.album), key(&s.title))), _ => {} }
    let secs: f64 = l.iter().map(|s| s.duration).sum();
    ms.set_songs_sub(if secs >= 60.0 { format!("{}, {}", songs_n(l.len() as i64), long(secs)) } else { songs_n(l.len() as i64) }.into());
    let ids: Vec<i64> = l.iter().map(|q| q.id).collect();
    if SONG_IDS.with(|s| *s.borrow() == ids) && ms.get_songs().row_count() == ids.len() && !ids.is_empty() {
        // The same rows: only what changed on them.
        let m = ms.get_songs();
        for (i, q) in l.iter().enumerate() { if let Some(mut s) = m.row_data(i) { if s.offline != q.offline || s.title != q.title.as_str() { s.offline = q.offline; s.title = q.title.as_str().into(); m.set_row_data(i, s); } } }
        return mark_current(ui);
    }
    SONG_IDS.with(|s| *s.borrow_mut() = ids);
    let cur = now_loaded();
    ms.set_songs(model(ART.with(|a| { let a = a.borrow(); l.iter().map(|q| { let mut s = song_of(q, cur); if let Some(p) = a.get(&q.id) { s.image = p.clone(); s.has_image = true; } s }).collect() })));
}

pub fn long(secs: f64) -> String { if secs >= 3600.0 { format!("{} h {} min", (secs / 3600.0) as u64, ((secs % 3600.0) / 60.0) as u64) } else { format!("{} min", (secs / 60.0).round() as u64) } }

/// A song got another cover.
pub fn forget_art(id: i64) { ART.with(|a| a.borrow_mut().remove(&id)); }
/// A row of Songs came into view: its picture (the ones asked for last come first; you may be scrolling past the others).
fn seen(ui: &AppWindow, row: usize) {
    static WANTED: parking_lot::Mutex<(Vec<Q>, usize)> = parking_lot::Mutex::new((Vec::new(), 0));
    let Some(engine) = engine() else { return };
    let Some(id) = SONG_IDS.with(|s| s.borrow().get(row).copied()) else { return };
    if ART.with(|a| a.borrow().contains_key(&id)) { return; }
    let Some(q) = SONGS.with(|s| s.borrow().iter().find(|s| s.0.id == id).map(|s| s.0.clone())) else { return };
    {
        let mut l = WANTED.lock();
        if l.0.iter().any(|x| x.id == id) { return; }
        l.0.push(q);
        if l.0.len() > 40 { l.0.remove(0); }
        if l.1 >= 3 { return; }
        l.1 += 1;
    }
    let w = ui.as_weak();
    let px = (50.0 * ui.window().scale_factor()) as u32;
    crate::rt().spawn(async move {
        loop {
            let q = { let mut l = WANTED.lock(); match l.0.pop() { Some(q) => q, None => { l.1 -= 1; return; } } };
            let mut img = images::load(&engine, &art_path(&q), px, px, Slot::Square).await;
            if img.is_none() && q.offline && !q.thumb.is_empty() { img = images::load(&engine, &q.thumb, px, px, Slot::Square).await; }
            let (Some(img), w) = (img, w.clone()) else { continue };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                let img = img.to_image();
                ART.with(|a| { let mut a = a.borrow_mut(); if a.len() > 600 { a.clear(); } a.insert(q.id, img.clone()); });
                let m = ui.global::<MusicState>().get_songs();
                if let Some(row) = SONG_IDS.with(|s| s.borrow().iter().position(|i| *i == q.id)) { if let Some(mut s) = m.row_data(row) { s.image = img; s.has_image = true; m.set_row_data(row, s); } }
            });
        }
    });
}

/// Liked songs, what's on the phone or what you played lately, as a page.
pub fn open_own(ui: &AppWindow, kind: &str) {
    if let ("liked", Some(id)) = (kind, LIKED.get()) { return open_list(ui, true, id); }
    let l: Vec<Q> = SONGS.with(|s| { let s = s.borrow(); match kind { "phone" => s.iter().map(|s| &s.0).filter(|q| q.offline).cloned().collect(), "lately" => lately(&s).into_iter().cloned().collect(), _ => vec![] } });
    open_songs(ui, kind, match kind { "phone" => "On this phone", "lately" => "Played lately", _ => "Liked songs" }, l);
}

/// The heart: puts a song in Liked songs or takes it out.
pub fn like(ui: &AppWindow, item: i64) {
    let Some(engine) = engine() else { return };
    let on = !engine.app.db.is_liked(item);
    if let Err(e) = engine.app.db.like(item, on) { crate::toast(ui.as_weak(), format!("Couldn't save it: {e}")); return; }
    if now_loaded() == Some(item) { ui.global::<NowState>().set_liked(on); }
    crate::toast(ui.as_weak(), if on { "In Liked songs".into() } else { "Taken out of Liked songs".into() });
    let ls = ui.global::<ListState>();
    if ls.get_open() && ls.get_kind() == "liked" { if let Some(p) = engine.app.db.liked_playlist() { open_list(ui, true, p); } }
    refresh(ui);
}

pub fn wire(ui: &AppWindow) {
    let ms = ui.global::<MusicState>();
    macro_rules! on { ($g:expr, $f:ident, |$ui:ident $(, $a:ident)*| $b:expr) => { { let w = ui.as_weak(); $g.$f(move |$($a),*| { let Some($ui) = w.upgrade() else { return }; $b }); } } }
    on!(ms, on_open, |ui, place, i| open(&ui, &place, i as usize));
    on!(ms, on_explore, |ui| open_page(&ui, "New releases and charts", "/api/ytm/home".into(), None));
    on!(ui.global::<MusicPage>(), on_back, |ui| { ui.global::<MusicPage>().set_open(false); PAGE.set(PAGE.get() + 1); });
    on!(ms, on_arrange, |ui| arrange(&ui));
    // (after the lists are drawn: this can change them)
    on!(ms, on_tile_seen, |ui, place, i| { let w = ui.as_weak(); slint::Timer::single_shot(Duration::ZERO, move || { if let Some(ui) = w.upgrade() { tile_seen(&ui, &place, i as usize); } }); });
    on!(ms, on_seen, |ui, i| seen(&ui, i as usize));
    on!(ms, on_play_song, |ui, i| { play_ids(&ui, SONG_IDS.with(|s| s.borrow().clone()), i as usize, false); });
    on!(ms, on_play_songs, |ui, shuffled| {
        let ids = SONG_IDS.with(|s| s.borrow().clone());
        if !ids.is_empty() { let start = if shuffled { random(ids.len()) } else { 0 }; play_ids(&ui, ids, start, shuffled); }
    });
    on!(ms, on_pick_filter, |ui, f| {
        let ms = ui.global::<MusicState>();
        ms.set_filter(f);
        if f == 0 && !crate::net::off() { load_home(&ui, false); } else { refresh(&ui); }
    });
    on!(ms, on_play_mix, |ui| { play_yt(&ui, picks(), 0, 0.0, true); ui.global::<NowState>().set_from("mix".into()); });
    on!(ms, on_play_pick, |ui, i| { play_yt(&ui, picks(), i.max(0) as usize, 0.0, true); ui.global::<NowState>().set_from("mix".into()); });
    on!(ms, on_new_picks, |ui| { load_home(&ui, true); });
    on!(ms, on_get_pick, |ui, i| if let Some(v) = picks().get(i as usize) { crate::get::video(&ui, v, true) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_things() {
        assert_eq!(tidy("Album • The Low Tide"), "The Low Tide");
        assert_eq!(tidy("Playlist • YouTube Music • 2026"), "YouTube Music · 2026");
        assert_eq!(tidy("Playlist"), "Playlist");
        let s = |a: &str| json!({ "artist": a });
        assert_eq!(like_who(&[s("Mila, Guest"), s("Mila"), s("Juno & Kite")]), "With Mila and Juno");
        assert_eq!(long(4320.0), "1 h 12 min");
        assert!(moment().contains("day "), "{}", moment());
    }

    #[test]
    fn four_covers_make_one() {
        let p = |c: u8| Pixels::new(8, 8, &[c, 0, 0, 255].repeat(64));
        let m = mosaic(&[p(10), p(20), p(30), p(40)]).unwrap();
        let at = |x: usize, y: usize| m.rgba[(y * 8 + x) * 4];
        assert_eq!((m.w, at(0, 0), at(7, 0), at(0, 7), at(7, 7)), (8, 10, 20, 30, 40));
        assert_eq!(mosaic(&[p(5), p(6)]).unwrap().rgba[0], 5, "with fewer, the first one");
        assert!(mosaic(&[]).is_none());
    }
}

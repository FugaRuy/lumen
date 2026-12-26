//! Watch tab: Continue watching, shows, movies, recently added, channels & podcasts.

use crate::images::{self, Slot};
use crate::{AppWindow, Card, HeroCard, Shelf};
use lumen::db::{Item, ItemQuery, Source};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// Plain data for one card (thread-safe; becomes a Slint `Card` on the UI thread).
#[derive(Clone, Default)]
pub struct CardData {
    pub id: i64,
    pub is_source: bool,
    pub title: String,
    pub sub: String,
    pub badge: String,
    pub duration: String,
    pub progress: f32,
    pub offline: bool,
    /// Above the title of the big card: what tapping it does.
    pub label: &'static str,
    /// Engine path of the picture ("/api/cover/i/12"); empty = none.
    pub cover: String,
}

#[derive(Clone)]
pub struct ShelfData {
    pub title: String,
    pub kind: &'static str,
    pub key: String,
    pub cards: Vec<CardData>,
}

fn item_card(it: &Item) -> CardData {
    let dur = it.duration.unwrap_or(0.0);
    let sub = match (it.season, it.episode) {
        (Some(s), Some(e)) => format!("S{s} · E{e}{}", if it.source_title.is_empty() { String::new() } else { format!(" · {}", it.source_title) }),
        // (a podcast is known by its own name, not by who makes it)
        _ if !it.uploader.is_empty() && !(it.is_audio && !it.source_title.is_empty()) => it.uploader.clone(),
        _ => it.source_title.clone(),
    };
    CardData {
        id: it.id,
        is_source: false,
        title: episode_title(it),
        sub,
        badge: String::new(),
        duration: crate::fmt_duration(dur),
        progress: if it.watched { 0.0 } else if dur > 0.0 { (it.position / dur) as f32 } else { 0.0 },
        offline: it.status == "done",
        cover: format!("/api/cover/i/{}?v={}", it.id, it.status),
        label: "",
    }
}

/// What you're in the middle of, and the next episode of what you finished one of. One card for each show.
fn going_on(engine: &lumen::Embedded, limit: usize) -> Vec<CardData> {
    let (list, ask) = lumen::watching::going(&engine.app, limit);
    *ASK.lock() = ask;
    let cards = list.iter().map(|g| {
        let Some(it) = &g.item else { return ahead_card(g.ahead.as_ref().unwrap_or(&serde_json::Value::Null)) };
        let mut c = item_card(it);
        let left = it.duration.map(|d| d - it.position).filter(|l| *l > 30.0 && it.position > 5.0);
        let left = left.map(|l| format!("{} left", crate::detail::how_long(l)));
        if it.episode.is_some() && !it.source_title.is_empty() {
            // The show is what you know it by; its episode is on the line below.
            let e = match (it.season, it.episode) { (Some(s), Some(e)) => format!("S{s} E{e}"), (_, Some(e)) => format!("Episode {e}"), _ => String::new() };
            let name = if c.title.starts_with("Episode ") { String::new() } else { format!(" · {}", c.title) };
            (c.title, c.sub) = (it.source_title.clone(), format!("{}{e}{name}", if g.next { "Next: " } else { "" }));
        } else if g.next {
            c.sub = format!("Next in {}", it.source_title);
        } else if it.uploader == it.title { c.sub.clear();
        } else if c.sub == c.title { c.sub.clear(); }
        if let (Some(l), false) = (left, g.next) { c.duration = l; }
        c.label = if g.next { if it.is_audio { "Next episode" } else { "Next up" } } else if it.is_audio { "Continue listening" } else { "Continue watching" };
        c
    }).collect();
    KEYS.lock().extend(list.into_iter().map(|g| (g.item.as_ref().map(|i| i.id).unwrap_or_else(|| ahead_id(g.ahead.as_ref().unwrap_or(&serde_json::Value::Null))), (g.key, g.ahead))));
    cards
}
/// Shows of which the next episode has to be looked up.
static ASK: parking_lot::Mutex<Vec<(String, String)>> = parking_lot::const_mutex(vec![]);
/// What each card of "Continue watching" is about (for taking it out), and the episode to stream when it isn't in the library.
static KEYS: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<i64, (String, Option<serde_json::Value>)>>> = std::sync::LazyLock::new(Default::default);
/// Not in the library yet, so its number is made from its name. Below zero: nothing in the library has that.
fn ahead_id(v: &serde_json::Value) -> i64 {
    let h = v["vid"].as_str().unwrap_or("").bytes().fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x01000193));
    -((h & 0x3fff_ffff) as i64) - 2
}
fn ahead_card(v: &serde_json::Value) -> CardData {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let name = s("name");
    CardData {
        id: ahead_id(v),
        title: s("show"),
        sub: format!("Next: S{} E{}{}", v["season"].as_i64().unwrap_or(1), v["episode"].as_i64().unwrap_or(1), if name.is_empty() || name.starts_with("Episode ") { String::new() } else { format!(" · {name}") }),
        cover: if s("thumb").is_empty() { s("poster") } else { s("thumb") },
        label: "Next up",
        ..Default::default()
    }
}
/// "Your list": what the number on each card stands for.
static LIST: parking_lot::Mutex<Vec<(i64, crate::discover::Meta)>> = parking_lot::const_mutex(vec![]);
fn listed(engine: &lumen::Embedded, limit: usize) -> Vec<CardData> {
    let l = crate::discover::saved(engine);
    let mut list = vec![];
    let cards = l.into_iter().take(limit).map(|(m, cover)| {
        let id = ahead_id(&serde_json::json!({ "vid": crate::discover::id_of(&m) }));
        let (title, sub) = crate::discover::card_of(&m);
        list.push((id, m));
        CardData { id, is_source: true, title, sub, cover, ..Default::default() }
    }).collect();
    *LIST.lock() = list;
    cards
}
fn listed_at(id: i64) -> Option<crate::discover::Meta> { LIST.lock().iter().find(|l| l.0 == id).map(|l| l.1.clone()) }
pub fn open_listed(ui: &AppWindow, id: i64) { if let Some(m) = listed_at(id) { crate::discover::open_saved(ui, m) } }
/// Its "See all" page is open and something went out of it.
pub fn list_changed(ui: &AppWindow) { if ui.global::<crate::GridState>().get_open() && GRID.with(|g| *g.borrow() == "list") { see_all(ui, "list".into()); } }

/// Tapped: the next episode of a show you stream plays, from the best source there is.
pub fn open_ahead(ui: &AppWindow, id: i64) {
    let Some(v) = KEYS.lock().get(&id).and_then(|k| k.1.clone()) else { return };
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    crate::discover::play_best(ui, s("typ"), s("vid"), format!("{} · S{} E{}", s("show"), v["season"].as_i64().unwrap_or(1), v["episode"].as_i64().unwrap_or(1)));
}

/// A finger held on a card.
pub fn held(ui: &AppWindow, c: Card, going: bool) {
    use crate::menu::{danger, row, row2};
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let ic = ui.global::<crate::Icons>();
    let id = c.id as i64;
    let mut rows = vec![];
    if c.is_source && id < 0 { if let Some(m) = listed_at(id) { crate::discover::held_title(ui, m); } return; }
    if c.is_source {
        let Some(s) = engine.app.db.source(id) else { return };
        let items = engine.app.db.items(&ItemQuery { source: Some(id), sort: Some("order".into()), limit: Some(100_000), ..Default::default() }).unwrap_or_default();
        let heard = items.first().is_some_and(|i| i.is_audio);
        let seen = if heard { "heard" } else { "watched" };
        rows.push(row("open", ic.get_info(), "Open its page"));
        // (of a show from an add-on this is only what you have of it: its page has all of them)
        let whole = !s.url.starts_with("show:");
        if whole && items.iter().any(|i| !i.watched) { rows.push(row("yes", ic.get_done_all(), &if s.kind == "movie" { format!("Mark as {seen}") } else { format!("Mark everything as {seen}") })); }
        if whole && items.iter().any(|i| i.watched) { rows.push(row("no", ic.get_visibility_off(), &if s.kind == "movie" { format!("Mark as not {seen}") } else { format!("Mark everything as not {seen}") })); }
        let own = s.url.starts_with("local:");
        if !own { rows.push(danger("gone", ic.get_delete(), "Remove from Lumen", if items.iter().any(|i| i.status == "done") { "What you downloaded of it goes too" } else { "" })); }
        let ids: Vec<i64> = items.iter().map(|i| i.id).collect();
        crate::menu::open(ui, &c.title.clone(), &c.sub.clone(), rows, move |ui, k| match k {
            "open" => crate::detail::open(ui, id),
            "gone" => { let (w, n) = (ui.as_weak(), c.title.clone()); crate::rt().spawn(async move { crate::undo::call(w, "DELETE", &format!("/api/sources/{id}?files=true"), None, move |_| format!("Removed “{n}”"), again).await; }); }
            k => mark(ui, ids, k == "yes"),
        });
        return;
    }
    let (key, ahead) = KEYS.lock().get(&id).cloned().unwrap_or_default();
    let it = engine.app.db.item(id);
    let page = it.as_ref().and_then(|i| i.source_id).filter(|s| engine.app.db.source(*s).is_some());
    let started = it.as_ref().is_some_and(|i| i.position > 10.0);
    let heard = it.as_ref().is_some_and(|i| i.is_audio);
    rows.push(row("play", ic.get_play_arrow_fill(), if started { "Continue" } else { "Play" }));
    if started { rows.push(row("start", ic.get_replay(), "Play from the start")); }
    if page.is_some() || ahead.is_some() { rows.push(row2("page", ic.get_info(), "Open its page", it.as_ref().map(|i| i.source_title.as_str()).unwrap_or(""))); }
    if let Some(i) = &it { rows.push(if i.watched { row("no", ic.get_visibility_off(), if heard { "Mark as not heard" } else { "Mark as not watched" }) } else { row("yes", ic.get_check_circle(), if heard { "Mark as heard" } else { "Mark as watched" }) }); }
    if going { rows.push(row("out", ic.get_remove(), "Take it out of this row")); }
    crate::menu::open(ui, &c.title.clone(), &c.sub.clone(), rows, move |ui, k| match k {
        "play" => crate::open_item(ui, id),
        "start" => { engine.app.db.from_start(&[id]); crate::open_item(ui, id); }
        "page" => if let Some(v) = &ahead { let s = |k: &str| v[k].as_str().unwrap_or("").to_string(); crate::discover::open_show(ui, s("typ"), s("base"), s("show"), s("poster")) } else if let Some(p) = page { crate::detail::open(ui, p) },
        "out" => {
            lumen::watching::hide(&engine.app, &key, false);
            again(ui);
            crate::toast_with(ui.as_weak(), "Taken out. It's back once you watch it again".into(), "Undo", move |ui| { lumen::watching::hide(&engine.app, &key, true); again(ui); });
        }
        k => mark(ui, vec![id], k == "yes"),
    });
}
/// The lists again after something changed.
fn again(ui: &AppWindow) {
    refresh(ui.as_weak());
    crate::discover::found_again(ui);
    if ui.global::<crate::GridState>().get_open() { see_all(ui, GRID.with(|g| g.borrow().clone())); }
}
fn mark(ui: &AppWindow, ids: Vec<i64>, on: bool) {
    let (w, n) = (ui.as_weak(), ids.len());
    let words = match (n, on) { (1, true) => "Marked as watched".to_string(), (1, false) => "Marked as not watched".into(), (n, true) => format!("{n} marked as watched"), (n, false) => format!("{n} marked as not watched") };
    crate::rt().spawn(async move { crate::undo::call(w, "POST", "/api/items/bulk", Some(serde_json::json!({ "ids": ids, "action": if on { "watched" } else { "unwatched" } })), move |_| words, again).await; });
}
pub fn held_hero(ui: &AppWindow) {
    let Some(id) = HERO.get() else { return crate::discover::open_hero(ui) };
    let h = ui.get_watch_hero();
    held(ui, Card { id: id as i32, title: h.title, sub: h.sub, ..Default::default() }, true);
}

/// "S01E03 · The Lake" → "The Lake"; a bare "S01E03" → "Episode 3" (season and episode are on the line below).
fn episode_title(it: &Item) -> String { bare_title(&it.title, it.season, it.episode) }
pub fn bare_title(title: &str, season: Option<i64>, episode: Option<i64>) -> String {
    let (Some(_), Some(e)) = (season, episode) else { return title.to_string() };
    let t = title.trim();
    let b = t.as_bytes();
    let mut i = 0;
    if b.first().is_some_and(|c| *c == b'S' || *c == b's') {
        i = 1;
        while i < b.len() && b[i].is_ascii_digit() { i += 1; }
        if i > 1 && i < b.len() && (b[i] == b'E' || b[i] == b'e') {
            i += 1;
            let d = i;
            while i < b.len() && b[i].is_ascii_digit() { i += 1; }
            if i == d { i = 0; }
        } else { i = 0; }
    }
    if i == 0 { return t.to_string(); }
    let rest = t[i..].trim_start_matches([' ', '·', '-', '–', ':', '.']).trim();
    if rest.is_empty() { format!("Episode {e}") } else { rest.to_string() }
}

fn source_card(s: &Source) -> CardData {
    let unit = match s.kind.as_str() { "show" => "episodes", "podcast" | "feed" => "episodes", _ => "videos" };
    let new = s.total - s.watched;
    CardData {
        id: s.id,
        is_source: true,
        title: s.title.clone(),
        sub: match s.kind.as_str() {
            "movie" => if s.downloaded > 0 { "Downloaded".into() } else { "Movie".into() },
            // (of a show from an add-on the library only has what you watched or saved, not all of it)
            "show" if s.url.starts_with("show:") => if s.downloaded > 0 { format!("{} downloaded", s.downloaded) } else { "Show".into() },
            _ => format!("{} {}", s.total, if s.total == 1 { unit.trim_end_matches('s') } else { unit }),
        },
        badge: if s.kind == "show" && new > 0 && s.watched > 0 && !s.url.starts_with("show:") { format!("{new} new") } else { String::new() },
        duration: String::new(),
        progress: 0.0,
        offline: s.kind == "movie" && s.downloaded > 0,
        cover: format!("/api/cover/s/{}", s.id),
        label: "",
    }
}

/// What you added, not what you only streamed: that's under "Continue watching" and on its own page.
fn added(l: Vec<Item>, most: usize) -> Vec<Item> { l.into_iter().filter(|i| i.meta_id.is_none() || matches!(i.status.as_str(), "done" | "downloading" | "queued" | "paused")).take(most).collect() }

/// Folders you added in Settings → My files.
const OWN: &str = "Your own folders";
fn other(s: &Source) -> bool { !matches!(s.kind.as_str(), "show" | "movie" | "local") }

/// Reads the shelves straight from the library. Without internet: only what's on the phone.
pub fn fetch(engine: &lumen::Embedded) -> Vec<ShelfData> {
    if crate::net::off() { return on_phone(engine); }
    let db = &engine.app.db;
    let q = |status: Option<&str>, sort: &str, limit: i64| ItemQuery {
        section: None, q: None, source: None, status: status.map(String::from), sort: Some(sort.into()), limit: Some(limit),
    };
    let cont = going_on(engine, 20);
    let recent = added(db.items(&q(None, "added", 80)).unwrap_or_default(), 24);
    let sources = db.sources().unwrap_or_default();
    let mut shelves = Vec::new();
    if !cont.is_empty() {
        shelves.push(ShelfData { title: "Continue watching".into(), kind: "video", key: "continue".into(), cards: cont });
    }
    let list = listed(engine, 200);
    if !list.is_empty() { shelves.push(ShelfData { title: "Your list".into(), kind: "poster", key: "list".into(), cards: list.into_iter().take(20).collect() }); }
    let shows: Vec<CardData> = sources.iter().filter(|s| s.kind == "show").map(source_card).collect();
    if !shows.is_empty() { shelves.push(ShelfData { title: "Shows".into(), kind: "poster", key: "shows".into(), cards: shows }); }
    let movies: Vec<CardData> = sources.iter().filter(|s| s.kind == "movie").map(source_card).collect();
    if !movies.is_empty() { shelves.push(ShelfData { title: "Movies".into(), kind: "poster", key: "movies".into(), cards: movies }); }
    if !recent.is_empty() {
        shelves.push(ShelfData { title: "Recently added".into(), kind: "video", key: "recent".into(), cards: recent.iter().map(item_card).collect() });
    }
    let own: Vec<CardData> = sources.iter().filter(|s| s.kind == "local").map(source_card).collect();
    if !own.is_empty() { shelves.push(ShelfData { title: OWN.into(), kind: "video", key: "own".into(), cards: own }); }
    let other: Vec<CardData> = sources.iter().filter(|s| other(s)).map(source_card).collect();
    if !other.is_empty() { shelves.push(ShelfData { title: "Channels, courses & podcasts".into(), kind: "video", key: "sources".into(), cards: other }); }
    shelves
}

fn on_phone(engine: &lumen::Embedded) -> Vec<ShelfData> {
    let db = &engine.app.db;
    let q = |status: &str, sort: &str, limit: i64| ItemQuery { status: Some(status.into()), sort: Some(sort.into()), limit: Some(limit), ..Default::default() };
    let cont: Vec<CardData> = going_on(engine, 60).into_iter().filter(|c| c.offline).collect();
    let all = db.items(&q("downloaded", "added", 400)).unwrap_or_default();
    let sources = db.sources().unwrap_or_default();
    let of = |f: &dyn Fn(&Source) -> bool| -> Vec<CardData> { sources.iter().filter(|s| s.downloaded > 0 && f(s)).map(source_card).collect() };
    let shelf = |title: &str, kind: &'static str, key: &str, cards: Vec<CardData>| ShelfData { title: title.into(), kind, key: key.into(), cards };
    [
        shelf("Continue watching", "video", "continue", cont),
        shelf("Shows on your phone", "poster", "shows", of(&|s| s.kind == "show")),
        shelf("Movies on your phone", "poster", "movies", of(&|s| s.kind == "movie")),
        shelf("Everything on your phone", "video", "recent", all.iter().take(40).map(item_card).collect()),
        shelf(OWN, "video", "own", of(&|s| s.kind == "local")),
        shelf("Channels, courses & podcasts", "video", "sources", of(&other)),
    ].into_iter().filter(|s| !s.cards.is_empty()).collect()
}

/// What you have that fits a search: whole shows and movies, and single videos of anything else.
pub fn yours(engine: &lumen::Embedded, q: &str) -> Vec<CardData> {
    let (db, off) = (&engine.app.db, crate::net::off());
    let low = q.to_lowercase();
    let mut v: Vec<CardData> = db.sources().unwrap_or_default().iter().filter(|s| s.title.to_lowercase().contains(&low) && (!off || s.downloaded > 0)).map(source_card).collect();
    let items = db.items(&ItemQuery { q: Some(q.into()), sort: Some("added".into()), limit: Some(60), ..Default::default() }).unwrap_or_default();
    // (an episode only when its own name fits; its show is there already)
    v.extend(items.iter().filter(|i| i.title.to_lowercase().contains(&low) && (!off || i.status == "done")).filter(|i| !v.iter().any(|s| s.title == i.title)).map(item_card).take(20).collect::<Vec<_>>());
    v.truncate(30);
    v
}

fn to_card(c: &CardData) -> Card {
    Card {
        id: c.id as i32,
        is_source: c.is_source,
        title: c.title.as_str().into(),
        sub: c.sub.as_str().into(),
        badge: c.badge.as_str().into(),
        duration: c.duration.as_str().into(),
        progress: c.progress,
        offline: c.offline,
        image: Default::default(),
        has_image: false,
    }
}

thread_local! {
    /// What the big card opens: something you're in the middle of. (None: it's from the catalogs, or there is none.)
    static HERO: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// The big card at the top is what you watched last; it isn't in the row under it again.
fn split_hero(mut shelves: Vec<ShelfData>) -> (Option<CardData>, Vec<ShelfData>) {
    let mut hero = None;
    if let Some(s) = shelves.first_mut().filter(|s| s.key == "continue" && !s.cards.is_empty()) {
        hero = Some(s.cards.remove(0));
        if s.cards.is_empty() { shelves.remove(0); }
    }
    (hero, shelves)
}
fn show_hero(ui: &AppWindow, c: Option<&CardData>) {
    let was = HERO.replace(c.map(|c| c.id));
    let Some(c) = c else { if was.is_some() { ui.set_has_watch_hero(false); } return };
    let left = ui.get_watch_hero();
    // (the small cards have it on their picture)
    let sub = [c.sub.as_str(), c.duration.as_str()].iter().filter(|t| !t.is_empty()).filter(|t| **t == c.sub || t.ends_with(" left")).copied().collect::<Vec<_>>().join(" · ");
    let sub = if sub.chars().count() > 38 { c.sub.clone() } else { sub };
    let sub = sub.trim_start_matches("Next: "); // (said above it already)
    let same = was == Some(c.id) && ui.get_has_watch_hero();
    ui.set_watch_hero(HeroCard {
        label: c.label.into(), title: c.title.as_str().into(), sub: sub.into(), progress: c.progress,
        image: if same { left.image } else { Default::default() }, has_image: same && left.has_image,
    });
    ui.set_has_watch_hero(true);
}
/// The big card's size in pixels.
pub fn hero_px(ui: &AppWindow) -> (u32, u32) { let w = (ui.window().size().width as f32 - 32.0 * ui.window().scale_factor()).clamp(320.0, 1400.0); (w as u32, (w * 0.64) as u32) }
/// Nothing half watched: the big card may show something from the catalogs.
pub fn hero_free() -> bool { HERO.get().is_none() }
pub fn open_hero(ui: &AppWindow) { match HERO.get() { Some(id) => crate::open_item(ui, id), None => crate::discover::open_hero(ui) } }

/// Puts the shelves on screen (UI thread).
pub fn apply(ui: &AppWindow, shelves: &[ShelfData]) {
    let model: Vec<Shelf> = shelves.iter().map(|s| Shelf {
        title: s.title.as_str().into(),
        kind: SharedString::from(s.kind),
        key: s.key.as_str().into(),
        cards: ModelRc::from(Rc::new(VecModel::from(s.cards.iter().map(to_card).collect::<Vec<_>>()))),
    }).collect();
    ui.set_watch_shelves(ModelRc::from(Rc::new(VecModel::from(model))));
    crate::mark("Watch filled");
    ui.set_watch_loading(false);
}

/// Picture size in physical pixels for a card of this kind.
pub fn slot_px(kind: &str, scale: f32) -> (u32, u32, Slot) {
    let (w, h, slot) = match kind { "video" => (220.0, 124.0, Slot::Shaped), "square" => (140.0, 140.0, Slot::Square), _ => (120.0, 180.0, Slot::Shaped) };
    ((w * scale).round() as u32, (h * scale).round() as u32, slot)
}

/// Sets one picture into an on-screen card (UI thread).
pub fn set_picture(ui: &AppWindow, shelf: usize, card: usize, px: &images::Pixels) {
    let shelves = ui.get_watch_shelves();
    let Some(s) = shelves.row_data(shelf) else { return };
    let Some(mut c) = s.cards.row_data(card) else { return };
    c.image = px.to_image();
    c.has_image = true;
    s.cards.set_row_data(card, c);
}

/// Reloads the tab: text first, then the pictures as they arrive.
pub fn refresh(ui: slint::Weak<AppWindow>) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    crate::rt().spawn(async move {
        let (hero, shelves) = split_hero(fetch(&engine));
        let ask = if crate::net::off() { vec![] } else { std::mem::take(&mut *ASK.lock()) };
        if !ask.is_empty() { let (e, ui) = (engine.clone(), ui.clone()); tokio::spawn(async move { if lumen::watching::look_up(&e.app, ask).await { refresh(ui); } }); }
        let data = shelves.clone();
        let hero2 = hero.clone();
        let w = ui.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = w.upgrade() { apply(&ui, &data); show_hero(&ui, hero2.as_ref()); crate::discover::popular(&ui); let _ = tx.send((ui.window().scale_factor(), hero_px(&ui))); }
        });
        let (scale, big) = rx.await.unwrap_or((2.625, (990, 634)));
        let mut tasks = Vec::new();
        if let Some(h) = hero.filter(|h| !h.cover.is_empty()) {
            let (engine, ui) = (engine.clone(), ui.clone());
            tasks.push(tokio::spawn(async move {
                let Some(px) = images::load(&engine, &h.cover, big.0, big.1, Slot::Shaped).await else { return };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = ui.upgrade() else { return };
                    if HERO.get() != Some(h.id) { return; }
                    let mut c = ui.get_watch_hero();
                    (c.image, c.has_image) = (px.to_image(), true);
                    ui.set_watch_hero(c);
                });
            }));
        }
        for (si, s) in shelves.iter().enumerate() {
            let (w, h, slot) = slot_px(s.kind, scale);
            for (ci, c) in s.cards.iter().enumerate() {
                if c.cover.is_empty() { continue; }
                let (engine, ui, path) = (engine.clone(), ui.clone(), c.cover.clone());
                tasks.push(tokio::spawn(async move {
                    if let Some(px) = images::load(&engine, &path, w, h, slot).await {
                        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { set_picture(&ui, si, ci, &px); } });
                    }
                }));
            }
        }
        for t in tasks { let _ = t.await; }
    });
}

/// Everything in one shelf, for its "See all" page.
fn fetch_all(engine: &lumen::Embedded, key: &str) -> Option<ShelfData> {
    let db = &engine.app.db;
    let q = |status: Option<&str>, sort: &str, limit: i64| ItemQuery {
        section: None, q: None, source: None, status: status.map(String::from), sort: Some(sort.into()), limit: Some(limit),
    };
    let sources = || db.sources().unwrap_or_default();
    let (title, kind, cards): (&str, &'static str, Vec<CardData>) = match key {
        "continue" => ("Continue watching", "video", going_on(engine, 300)),
        "list" => ("Your list", "poster", listed(engine, 2000)),
        "recent" => ("Recently added", "video", added(db.items(&q(None, "added", 2000)).unwrap_or_default(), 1000).iter().map(item_card).collect()),
        "shows" => ("Shows", "poster", sources().iter().filter(|s| s.kind == "show").map(source_card).collect()),
        "movies" => ("Movies", "poster", sources().iter().filter(|s| s.kind == "movie").map(source_card).collect()),
        "own" => (OWN, "video", sources().iter().filter(|s| s.kind == "local").map(source_card).collect()),
        "sources" => ("Channels, courses & podcasts", "video", sources().iter().filter(|s| other(s)).map(source_card).collect()),
        _ => return None,
    };
    Some(ShelfData { title: title.into(), kind, key: key.into(), cards })
}

thread_local! { static GRID: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) }; }
/// A finger held on a card of "See all".
pub fn held_in_grid(ui: &AppWindow, c: Card) { let going = GRID.with(|g| *g.borrow() == "continue"); held(ui, c, going); }
/// Opens a shelf's "See all" page.
pub fn see_all(ui: &AppWindow, key: String) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let gs = ui.global::<crate::GridState>();
    if !gs.get_open() { gs.set_cards(ModelRc::default()); crate::covers::top("grid"); }
    gs.set_open(true);
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let Some(s) = fetch_all(&engine, &key) else { return };
        let data = s;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let gs = ui.global::<crate::GridState>();
            gs.set_title(data.title.as_str().into());
            gs.set_kind(data.kind.into());
            GRID.with(|g| *g.borrow_mut() = key);
            let cards = crate::covers::carry(gs.get_cards(), data.cards.iter().map(to_card).collect());
            gs.set_cards(ModelRc::from(Rc::new(VecModel::from(cards))));
            crate::covers::size("grid", slot_px(data.kind, scale));
            crate::covers::covers(&ui, "grid", data.cards.iter().map(|c| c.cover.clone()).collect(), false);
        });
    });
}

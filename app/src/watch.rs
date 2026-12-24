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
        _ if !it.uploader.is_empty() => it.uploader.clone(),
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
    }
}

/// "S01E03 · The Lake" → "The Lake"; a bare "S01E03" → "Episode 3" (season and episode are on the line below).
fn episode_title(it: &Item) -> String {
    let (Some(_), Some(e)) = (it.season, it.episode) else { return it.title.clone() };
    let t = it.title.trim();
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
            _ => format!("{} {}", s.total, if s.total == 1 { unit.trim_end_matches('s') } else { unit }),
        },
        badge: if s.kind == "show" && new > 0 && s.watched > 0 { format!("{new} new") } else { String::new() },
        duration: String::new(),
        progress: 0.0,
        offline: s.kind == "movie" && s.downloaded > 0,
        cover: format!("/api/cover/s/{}", s.id),
    }
}

/// Reads the shelves straight from the library. Without internet: only what's on the phone.
pub fn fetch(engine: &lumen::Embedded) -> Vec<ShelfData> {
    if crate::net::off() { return on_phone(engine); }
    let db = &engine.app.db;
    let q = |status: Option<&str>, sort: &str, limit: i64| ItemQuery {
        section: None, q: None, source: None, status: status.map(String::from), sort: Some(sort.into()), limit: Some(limit),
    };
    let cont = db.items(&q(Some("progress"), "played", 20)).unwrap_or_default();
    let recent = db.items(&q(None, "added", 24)).unwrap_or_default();
    let sources = db.sources().unwrap_or_default();
    let mut shelves = Vec::new();
    if !cont.is_empty() {
        shelves.push(ShelfData { title: "Continue watching".into(), kind: "video", key: "continue".into(), cards: cont.iter().map(item_card).collect() });
    }
    let shows: Vec<CardData> = sources.iter().filter(|s| s.kind == "show").map(source_card).collect();
    if !shows.is_empty() { shelves.push(ShelfData { title: "Shows".into(), kind: "poster", key: "shows".into(), cards: shows }); }
    let movies: Vec<CardData> = sources.iter().filter(|s| s.kind == "movie").map(source_card).collect();
    if !movies.is_empty() { shelves.push(ShelfData { title: "Movies".into(), kind: "poster", key: "movies".into(), cards: movies }); }
    if !recent.is_empty() {
        shelves.push(ShelfData { title: "Recently added".into(), kind: "video", key: "recent".into(), cards: recent.iter().map(item_card).collect() });
    }
    let other: Vec<CardData> = sources.iter().filter(|s| s.kind != "show" && s.kind != "movie").map(source_card).collect();
    if !other.is_empty() { shelves.push(ShelfData { title: "Channels, courses & podcasts".into(), kind: "video", key: "sources".into(), cards: other }); }
    shelves
}

fn on_phone(engine: &lumen::Embedded) -> Vec<ShelfData> {
    let db = &engine.app.db;
    let q = |status: &str, sort: &str, limit: i64| ItemQuery { status: Some(status.into()), sort: Some(sort.into()), limit: Some(limit), ..Default::default() };
    let cont: Vec<CardData> = db.items(&q("progress", "played", 60)).unwrap_or_default().iter().filter(|i| i.status == "done").map(item_card).collect();
    let all = db.items(&q("downloaded", "added", 400)).unwrap_or_default();
    let sources = db.sources().unwrap_or_default();
    let of = |f: &dyn Fn(&Source) -> bool| -> Vec<CardData> { sources.iter().filter(|s| s.downloaded > 0 && f(s)).map(source_card).collect() };
    let shelf = |title: &str, kind: &'static str, key: &str, cards: Vec<CardData>| ShelfData { title: title.into(), kind, key: key.into(), cards };
    [
        shelf("Continue watching", "video", "continue", cont),
        shelf("Shows on your phone", "poster", "shows", of(&|s| s.kind == "show")),
        shelf("Movies on your phone", "poster", "movies", of(&|s| s.kind == "movie")),
        shelf("Everything on your phone", "video", "recent", all.iter().take(40).map(item_card).collect()),
        shelf("Channels, courses & podcasts", "video", "sources", of(&|s| s.kind != "show" && s.kind != "movie")),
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
    let same = was == Some(c.id) && ui.get_has_watch_hero();
    ui.set_watch_hero(HeroCard {
        label: "Continue watching".into(), title: c.title.as_str().into(), sub: c.sub.as_str().into(), progress: c.progress,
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
        "continue" => ("Continue watching", "video", db.items(&q(Some("progress"), "played", 500)).unwrap_or_default().iter().map(item_card).collect()),
        "recent" => ("Recently added", "video", db.items(&q(None, "added", 1000)).unwrap_or_default().iter().map(item_card).collect()),
        "shows" => ("Shows", "poster", sources().iter().filter(|s| s.kind == "show").map(source_card).collect()),
        "movies" => ("Movies", "poster", sources().iter().filter(|s| s.kind == "movie").map(source_card).collect()),
        "sources" => ("Channels, courses & podcasts", "video", sources().iter().filter(|s| s.kind != "show" && s.kind != "movie").map(source_card).collect()),
        _ => return None,
    };
    Some(ShelfData { title: title.into(), kind, key: key.into(), cards })
}

/// Opens a shelf's "See all" page.
pub fn see_all(ui: &AppWindow, key: String) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let gs = ui.global::<crate::GridState>();
    gs.set_cards(ModelRc::default());
    gs.set_open(true);
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let Some(s) = fetch_all(&engine, &key) else { return };
        let data = s.clone();
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            let gs = ui.global::<crate::GridState>();
            gs.set_title(data.title.as_str().into());
            gs.set_kind(data.kind.into());
            gs.set_cards(ModelRc::from(Rc::new(VecModel::from(data.cards.iter().map(to_card).collect::<Vec<_>>()))));
        });
        let (pw, ph, slot) = slot_px(s.kind, scale);
        // pictures a few at a time, top first
        let mut set = tokio::task::JoinSet::new();
        for (i, c) in s.cards.iter().enumerate() {
            if c.cover.is_empty() { continue; }
            while set.len() >= 6 { set.join_next().await; }
            let (engine, w, path) = (engine.clone(), w.clone(), c.cover.clone());
            set.spawn(async move {
                if let Some(px) = images::load(&engine, &path, pw, ph, slot).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = w.upgrade() else { return };
                        let cards = ui.global::<crate::GridState>().get_cards();
                        if let Some(mut c) = cards.row_data(i) { c.image = px.to_image(); c.has_image = true; cards.set_row_data(i, c); }
                    });
                }
            });
        }
        while set.join_next().await.is_some() {}
    });
}

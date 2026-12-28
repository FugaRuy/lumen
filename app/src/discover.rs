//! Search & Discover: Cinemeta and your add-ons. Popular catalogs while the search is empty,
//! results as you type, and title pages (shared with library shows) with one-tap
//! "play the best stream" and downloads.

use crate::engine;
use lumen::words::enc;
use crate::model;
use crate::images::{self, Slot};
use crate::{AppWindow, Card, DetailState, Episode, SearchState, Shelf};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// A movie or series opened from Discover.
pub struct Title {
    pub typ: String,
    pub id: String,
    pub name: String,
    pub poster: String,
    pub videos: Vec<Value>,
    pub seasons: Vec<i64>,
    pub season: usize,
    /// Indices into `videos` shown for the current season.
    pub shown: Vec<usize>,
    /// What's already in the library, by episode / movie id.
    pub have: HashMap<String, Value>,
}

#[derive(Clone)]
pub struct Meta { typ: String, id: String, name: String, poster: String, sub: String }

thread_local! {
    /// The cards on the search screen, by card id.
    static CARDS: RefCell<Vec<Meta>> = const { RefCell::new(Vec::new()) };
    static DEBOUNCE: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    static SEARCH_N: RefCell<u64> = const { RefCell::new(0) };
    /// Which list of episodes the pictures are for.
    static SEASON_N: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}



pub fn wire(ui: &AppWindow) {
    let ss = ui.global::<SearchState>();
    let w = ui.as_weak();
    // Back from the search field: same order as everywhere (player → page → search).
    ss.on_back(move || { if let Some(ui) = w.upgrade() { if !ui.invoke_back() { close(&ui); } } });
    let w = ui.as_weak();
    ss.on_add_source(move || if let Some(ui) = w.upgrade() { crate::connect::open(&ui, ""); });
    let w = ui.as_weak();
    ss.on_search(move |q| { if let Some(ui) = w.upgrade() { crate::past::add(&ui, "watch", &q); search(&ui, q.to_string()); } });
    let w = ui.as_weak();
    ss.on_edited(move |q| {
        // Search shortly after you stop typing.
        let w = w.clone();
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, Duration::from_millis(450), move || { if let Some(ui) = w.upgrade() { search(&ui, q.to_string()); } });
        DEBOUNCE.with(|d| *d.borrow_mut() = Some(t));
    });
    let w = ui.as_weak();
    ss.on_hold_card(move |mut c| {
        let (Some(ui), Some(m)) = (w.upgrade(), CARDS.with(|cs| cs.borrow().get(c.id as usize).cloned())) else { return };
        if !m.typ.starts_with("your-") { return held_title(&ui, m); }
        (c.id, c.is_source) = (m.id.parse().unwrap_or(0), m.typ == "your-source");
        crate::watch::held(&ui, c, false);
    });
    let w = ui.as_weak();
    ss.on_open_card(move |c| {
        let Some(ui) = w.upgrade() else { return };
        let m = CARDS.with(|cs| cs.borrow().get(c.id as usize).cloned());
        // (found without pressing search: it was worth remembering after all)
        crate::past::add(&ui, "watch", &ui.global::<SearchState>().get_query());
        if let Some(m) = m.as_ref().filter(|m| m.typ.starts_with("your-")) {
            let id = m.id.parse().unwrap_or(0);
            if m.typ == "your-source" { crate::detail::open(&ui, id); } else { crate::open_item(&ui, id); }
            return;
        }
        if let Some(m) = m { if m.typ == "podcast" { open_podcast(&ui, m); } else { open_title(&ui, m); } }
    });
}

pub fn open(ui: &AppWindow) {
    let ss = ui.global::<SearchState>();
    ss.set_open(true);
    // (an empty field each time, not what you looked for yesterday: that's in the list of past searches)
    let old = !ss.get_query().is_empty();
    if old { ss.set_query("".into()); }
    if old || ss.get_rows().row_count() == 0 { search(ui, String::new()); }
}

pub fn close(ui: &AppWindow) {
    ui.global::<SearchState>().set_open(false);
    ui.invoke_focus_keys();
}

/// Which list of an add-on a row comes from ("Popular movies"), for the arrow next to its name.
static KEYS: parking_lot::Mutex<std::collections::BTreeMap<String, String>> = parking_lot::const_mutex(std::collections::BTreeMap::new());
/// A title out of a list, as `open_saved` and `held_title` take it.
pub fn meta_of(m: &Value, typ: &str) -> Option<Meta> {
    let year = m["year"].as_str().map(String::from).or_else(|| m["year"].as_i64().map(|y| y.to_string())).unwrap_or_default();
    let stars = m["rating"].as_str().map(String::from).or_else(|| m["rating"].as_f64().map(|r| r.to_string())).filter(|r| !r.is_empty() && r != "0").map(|r| format!("★ {r}")).unwrap_or_default();
    Some(Meta {
        typ: m["type"].as_str().filter(|t| !t.is_empty()).unwrap_or(typ).to_string(), id: m["id"].as_str()?.to_string(),
        name: m["name"].as_str().unwrap_or("").to_string(), poster: m["poster"].as_str().unwrap_or("").to_string(),
        sub: [year, stars].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "),
    })
}
pub fn poster_of(m: &Meta) -> &str { &m.poster }

/// Rows of titles by catalog (the popular ones), or by kind (found by a search).
fn group(v: &Value, popular: bool) -> Vec<(String, Vec<Meta>)> {
    let mut groups: Vec<(String, Vec<Meta>)> = Vec::new();
    for row in v.as_array().into_iter().flatten() {
        let typ = row["type"].as_str().unwrap_or("").to_string();
        let label = if popular {
            let name = row["name"].as_str().unwrap_or("");
            let t = match typ.as_str() { "movie" => "movies", "series" => "series", "anime" => "anime", t => t };
            if name.is_empty() || name.eq_ignore_ascii_case(t) { format!("Popular {t}") } else if name.to_lowercase().contains(t.trim_end_matches('s')) { name.to_string() } else { format!("{name} {t}") }
        } else {
            match typ.as_str() { "movie" => "Movies".into(), "series" => "Series".into(), "anime" => "Anime".into(), t => t.to_string() }
        };
        let metas: Vec<Meta> = row["metas"].as_array().into_iter().flatten().filter_map(|m| Some(Meta {
            typ: m["type"].as_str().unwrap_or(&typ).to_string(),
            id: m["id"].as_str()?.to_string(),
            name: m["name"].as_str().unwrap_or("").to_string(),
            poster: m["poster"].as_str().unwrap_or("").to_string(),
            sub: String::new(),
        })).collect();
        if metas.is_empty() { continue; }
        if let Some(k) = row["key"].as_str() { KEYS.lock().entry(label.clone()).or_insert_with(|| k.to_string()); }
        match groups.iter_mut().find(|g| g.0 == label) {
            Some(g) => { for m in metas { if !g.1.iter().any(|x| x.id == m.id) { g.1.push(m); } } }
            None => groups.push((label, metas)),
        }
    }
    groups
}

thread_local! {
    /// Watch's own rows from the catalogs, the one on the big card, and when they were read.
    static POPULAR: RefCell<Vec<Meta>> = const { RefCell::new(Vec::new()) };
    static TOP: RefCell<Option<Meta>> = const { RefCell::new(None) };
    static READ_AT: std::cell::Cell<Option<lumen::clock::Since>> = const { std::cell::Cell::new(None) };
    /// The add-ons they came from, and which reading it was.
    static READ_OF: RefCell<(String, u64)> = const { RefCell::new((String::new(), 0)) };
}

pub fn open_popular(ui: &AppWindow, i: usize) { if let Some(m) = POPULAR.with(|p| p.borrow().get(i).cloned()) { open_title(ui, m); } }
pub fn open_hero(ui: &AppWindow) { if let Some(m) = TOP.with(|t| t.borrow().clone()) { open_title(ui, m); } }

/// Reads them again the next time Watch is shown (pulled down, or the internet is back).
pub fn popular_again(ui: &AppWindow) {
    READ_AT.set(None);
    if crate::net::off() { ui.set_watch_popular(ModelRc::default()); TOP.with(|t| *t.borrow_mut() = None); if crate::watch::hero_free() { ui.set_has_watch_hero(false); } }
}

/// Under your own shelves in Watch: what's popular in the catalogs of your add-ons, with one of them on the big card when
/// you aren't in the middle of something. Read again after an hour.
pub fn popular(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    if crate::net::off() { return; }
    // (an add-on you added or removed counts right away)
    let of = engine.app.db.addon_ids();
    if READ_OF.with(|r| r.borrow().0 != of) {
        let had = READ_OF.with(|r| { let mut r = r.borrow_mut(); let had = !r.0.is_empty(); *r = (of.clone(), r.1 + 1); had });
        READ_AT.set(None);
        if had && of.is_empty() { ui.set_watch_popular(ModelRc::default()); if crate::watch::hero_free() { ui.set_has_watch_hero(false); TOP.with(|t| *t.borrow_mut() = None); } }
    }
    if of.is_empty() { return; }
    let nr = READ_OF.with(|r| r.borrow().1);
    if READ_AT.get().is_some_and(|t| t.elapsed() < Duration::from_secs(3600)) && (!crate::watch::hero_free() || ui.get_has_watch_hero() || TOP.with(|t| t.borrow().is_none())) { return; }
    READ_AT.set(Some(lumen::clock::Since::now()));
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    let big = crate::watch::hero_px(ui);
    crate::rt().spawn(async move {
        // (the quick add-ons first: one that takes half a minute doesn't keep the rest away)
        let v = engine.call("GET", "/api/discover?quick=1", None).await.unwrap_or(Value::Null);
        let mut late = v["late"] == true;
        let mut groups = group(&v["rows"], true);
        if groups.is_empty() && late { groups = engine.call("GET", "/api/discover", None).await.map(|v| group(&v, true)).unwrap_or_default(); late = false; }
        if groups.is_empty() { let _ = slint::invoke_from_event_loop(|| READ_AT.set(None)); return; }
        let few = |g: Vec<(String, Vec<Meta>)>| -> Vec<(String, Vec<Meta>)> { g.into_iter().take(6).map(|(l, m)| (l, m.into_iter().take(20).collect())).collect() };
        let groups = few(groups);
        // One of the first films, another one each time.
        let first: Vec<Meta> = groups.iter().find(|g| g.1.iter().any(|m| m.typ == "movie")).or(groups.first()).map(|g| g.1.iter().take(8).cloned().collect()).unwrap_or_default();
        let top = first.get(crate::music::random(first.len())).cloned();
        let t2 = top.clone();
        let want = on_screen(&w, move |ui| {
            if READ_OF.with(|r| r.borrow().1) != nr { return None; } // (other add-ons by now)
            let want = show_popular(ui, &groups, false);
            TOP.with(|t| *t.borrow_mut() = t2.clone());
            if let Some(m) = t2.filter(|_| crate::watch::hero_free()) {
                ui.set_watch_hero(crate::HeroCard { label: "Popular now".into(), title: m.name.as_str().into(), sub: "".into(), progress: 0.0, image: Default::default(), has_image: false });
                ui.set_has_watch_hero(true);
            }
            Some(want)
        }).await.flatten();
        let Some(want) = want else { return };
        if let Some(m) = top {
            let meta = engine.call("GET", &format!("/api/discover/meta/{}/{}", enc(&m.typ), enc(&m.id)), None).await.unwrap_or(Value::Null);
            let genres: Vec<&str> = meta["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()).take(2).collect();
            let sub: Vec<String> = [meta["releaseInfo"].as_str().unwrap_or("").to_string(), genres.join(", "), meta["imdbRating"].as_str().map(|r| format!("★ {r}")).unwrap_or_default()].into_iter().filter(|s| !s.is_empty()).collect();
            let art = meta["background"].as_str().filter(|b| !b.is_empty()).unwrap_or(&m.poster).to_string();
            let px = if art.is_empty() { None } else { images::load(&engine, &art, big.0, big.1, Slot::Shaped).await };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if !crate::watch::hero_free() { return; }
                let mut c = ui.get_watch_hero();
                c.sub = sub.join(" · ").into();
                if let Some(px) = px { c.image = px.to_image(); c.has_image = true; }
                ui.set_watch_hero(c);
            });
        }
        let rest = async {
            if !late { return; }
            let groups = few(engine.call("GET", "/api/discover", None).await.map(|v| group(&v, true)).unwrap_or_default());
            let want = on_screen(&w, move |ui| { if READ_OF.with(|r| r.borrow().1) != nr { return vec![]; } let mut g = groups; let has: Vec<String> = ui.get_watch_popular().iter().map(|r| r.title.to_string()).collect(); let mut room = 6usize.saturating_sub(has.len()); g.retain(|x| has.contains(&x.0) || { let r = room > 0; room = room.saturating_sub(1); r }); show_popular(ui, &g, true) }).await.unwrap_or_default();
            pictures(&engine, &w, scale, want, |ui| Some(ui.get_watch_popular())).await;
        };
        tokio::join!(pictures(&engine, &w, scale, want, |ui| Some(ui.get_watch_popular())), rest);
    });
}

/// A card that wants its picture: the row it's in, its number, the picture, and whether it's a square one.
type Want = (String, i32, String, bool);

/// Puts titles into rows: at the end of the row of that name, or in a new row below. What's there already stays where it is.
fn put_rows(rows: &ModelRc<Shelf>, all: &mut Vec<Meta>, groups: &[(String, Vec<Meta>)]) -> Vec<Want> {
    let Some(rows) = rows.as_any().downcast_ref::<VecModel<Shelf>>() else { return vec![] };
    let mut want = vec![];
    for (label, metas) in groups {
        let square = label == PODCASTS;
        let row = rows.iter().find(|r| r.title == label.as_str()).unwrap_or_else(|| {
            let r = Shelf { title: label.as_str().into(), kind: if square { "square" } else { "poster" }.into(), key: if label == YOURS { "yours".into() } else { KEYS.lock().get(label).map(|k| k.as_str().into()).unwrap_or_default() }, cards: ModelRc::from(Rc::new(VecModel::<Card>::default())) };
            rows.push(r.clone());
            r
        });
        let Some(cards) = row.cards.as_any().downcast_ref::<VecModel<Card>>() else { continue };
        for m in metas {
            if cards.iter().any(|c| all.get(c.id as usize).is_some_and(|x| x.id == m.id && x.typ == m.typ)) { continue; }
            let id = all.len() as i32;
            all.push(m.clone());
            cards.push(Card { id, title: m.name.as_str().into(), sub: m.sub.as_str().into(), ..Default::default() });
            want.push((label.clone(), id, m.poster.clone(), square));
        }
    }
    want
}

/// Loads the pictures of those cards. `rows`: where they are now, or nothing when something else is on the screen.
async fn pictures(engine: &std::sync::Arc<lumen::Embedded>, w: &slint::Weak<AppWindow>, scale: f32, want: Vec<Want>, rows: impl Fn(&AppWindow) -> Option<ModelRc<Shelf>> + Send + Sync + 'static) {
    let l = want.into_iter().map(|(label, id, poster, square)| { let (pw, ph, slot) = crate::watch::slot_px(if square { "square" } else { "poster" }, scale); ((label, id), poster, (pw, ph), slot) }).collect();
    images::several(engine, w, l, move |ui, (label, id): (String, i32), img| {
        let Some(rows) = rows(ui) else { return false };
        let Some(r) = rows.iter().find(|r| r.title == label.as_str()) else { return false };
        let at = r.cards.iter().position(|c| c.id == id);
        if let Some((ci, mut c)) = at.and_then(|ci| Some((ci, r.cards.row_data(ci)?))) { c.image = img; c.has_image = true; r.cards.set_row_data(ci, c); }
        true
    }).await;
}

/// On the screen's own thread: `f`, and what it gives back.
async fn on_screen<T: Send + 'static>(w: &slint::Weak<AppWindow>, f: impl FnOnce(&AppWindow) -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    w.upgrade_in_event_loop(move |ui| { let _ = tx.send(f(&ui)); }).ok()?;
    rx.await.ok()
}

/// The rows of the catalogs under your own shelves. `more`: from the slow add-ons, so what's there stays.
fn show_popular(ui: &AppWindow, groups: &[(String, Vec<Meta>)], more: bool) -> Vec<Want> {
    POPULAR.with(|p| {
        let mut all = p.borrow_mut();
        if !more || ui.get_watch_popular().row_count() == 0 { all.clear(); ui.set_watch_popular(ModelRc::from(Rc::new(VecModel::<Shelf>::default()))); }
        put_rows(&ui.get_watch_popular(), &mut all, groups)
    })
}

/// Something of yours changed while its search is still open.
pub fn found_again(ui: &AppWindow) { let ss = ui.global::<SearchState>(); if ss.get_open() && !ss.get_query().is_empty() { search(ui, ss.get_query().to_string()); } }

/// Empty query = the popular catalogs; otherwise search every add-on.
fn search(ui: &AppWindow, q: String) {
    let Some(engine) = engine() else { return };
    let ss = ui.global::<SearchState>();
    ss.set_busy(true);
    ss.set_note("".into());
    ss.set_none(false);
    if q.trim().is_empty() { ss.set_genres(model(crate::explore::genres(&engine).into_iter().map(SharedString::from).collect())); }
    let n = SEARCH_N.with(|s| { let mut s = s.borrow_mut(); *s += 1; *s });
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let q = q.trim().to_string();
        let path = |quick: bool| match (q.is_empty(), quick) { (true, true) => "/api/discover?quick=1".to_string(), (true, false) => "/api/discover".to_string(), (false, true) => format!("/api/discover/search?quick=1&q={}", enc(&q)), (false, false) => format!("/api/discover/search?q={}", enc(&q)) };
        // What you already have comes first, then whoever answers first. Nobody waits for the slow ones.
        let mine: Vec<Meta> = if q.is_empty() { vec![] } else { crate::watch::yours(&engine, &q).into_iter().map(|c| Meta { typ: if c.is_source { "your-source" } else { "your-video" }.into(), id: c.id.to_string(), name: c.title, poster: c.cover, sub: c.sub }).collect() };
        if !add_found(&engine, &w, n, scale, vec![(YOURS.into(), mine)], true).await { return; }
        let first = tokio::sync::Notify::new(); // (movies and shows stand above podcasts, unless they take long)
        let films = async {
            let r = engine.call("GET", &path(true), None).await;
            let Ok(v) = r else { first.notify_one(); return r.err() };
            add_found(&engine, &w, n, scale, group(&v["rows"], q.is_empty()), false).await;
            first.notify_one();
            if v["late"] != true { return None; }
            match engine.call("GET", &path(false), None).await { Ok(v) => { add_found(&engine, &w, n, scale, group(&v, q.is_empty()), false).await; None } Err(e) => Some(e) }
        };
        let pods = async {
            if q.is_empty() { return None; }
            let r = engine.call("GET", &format!("/api/podcasts?q={}", enc(&q)), None).await;
            let mut g = vec![];
            podcasts(&mut g, &r);
            let _ = tokio::time::timeout(Duration::from_secs(3), first.notified()).await;
            add_found(&engine, &w, n, scale, g, false).await;
            r.err()
        };
        let (films, pods) = tokio::join!(films, pods);
        let note = match films {
            _ if q.is_empty() && films.is_none() => NONE.to_string(),
            None => format!("Nothing found for “{q}”{}", if pods.is_some() { ". Podcasts couldn't be searched just now." } else { "" }),
            Some(_) if crate::net::off() => "No internet".into(),
            Some(e) => lumen::words::once(&format!("Couldn't search: {e}")),
        };
        on_screen(&w, move |ui| {
            if SEARCH_N.with(|s| *s.borrow()) != n { return; }
            let ss = ui.global::<SearchState>();
            if FRESH.replace(false) { ss.set_rows(ModelRc::default()); } // (nothing at all)
            let empty = ss.get_rows().row_count() == 0;
            ss.set_busy(false);
            ss.set_none(empty && note == NONE);
            ss.set_note(if empty { note } else { String::new() }.into());
        }).await;
    });
}

/// Adds what was found to the rows of the search, with its pictures. `first`: instead of what was there. False: a newer search is under way.
async fn add_found(engine: &std::sync::Arc<lumen::Embedded>, w: &slint::Weak<AppWindow>, n: u64, scale: f32, groups: Vec<(String, Vec<Meta>)>, first: bool) -> bool {
    let groups: Vec<(String, Vec<Meta>)> = groups.into_iter().filter(|g| !g.1.is_empty()).collect();
    let want = on_screen(w, move |ui| {
        if SEARCH_N.with(|s| *s.borrow()) != n { return None; }
        let ss = ui.global::<SearchState>();
        CARDS.with(|c| {
            let mut all = c.borrow_mut();
            // (the rows of the search before stay until there's something new to show)
            if first { FRESH.set(true); }
            if groups.is_empty() { return Some(vec![]); }
            if FRESH.replace(false) { all.clear(); ss.set_rows(ModelRc::from(Rc::new(VecModel::<Shelf>::default()))); }
            Some(put_rows(&ss.get_rows(), &mut all, &groups))
        })
    }).await.flatten();
    let Some(want) = want else { return false };
    if want.is_empty() { return true; }
    let (engine, w) = (engine.clone(), w.clone());
    tokio::spawn(async move { pictures(&engine, &w, scale, want, move |ui| (SEARCH_N.with(|s| *s.borrow()) == n).then(|| ui.global::<SearchState>().get_rows())).await });
    true
}
thread_local! { /// The next thing found replaces what the last search had.
    static FRESH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// No add-on yet: the page says so, with a button to add one.
const NONE: &str = "none";

const PODCASTS: &str = "Podcasts";
const YOURS: &str = "In your library";

/// Adds the podcasts found by name (free feeds) as the last row.
fn podcasts(groups: &mut Vec<(String, Vec<Meta>)>, r: &anyhow::Result<Value>) {
    let Ok(v) = r else { return };
    let metas: Vec<Meta> = v["results"].as_array().into_iter().flatten().filter_map(|p| Some(Meta {
        typ: "podcast".into(),
        id: p["feed"].as_str()?.to_string(),
        name: p["name"].as_str().unwrap_or("").to_string(),
        poster: p["art"].as_str().unwrap_or("").to_string(),
        sub: p["author"].as_str().unwrap_or("").to_string(),
    })).collect();
    if !metas.is_empty() { groups.push((PODCASTS.into(), metas)); }
}

/// A podcast's page: its feed is read and shown like any library source. It only stays in the
/// library when you follow it, play something or download something (see `detail::close`).
fn open_podcast(ui: &AppWindow, m: Meta) {
    let Some(engine) = engine() else { return };
    ui.invoke_focus_keys();
    ui.global::<SearchState>().set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let known = engine.app.db.sources().unwrap_or_default().into_iter().find(|s| s.url == m.id).map(|s| s.id);
        let r = match known {
            Some(id) => Ok((id, false)),
            None => async {
                let v = engine.call("POST", "/api/probe", Some(json!({ "url": m.id, "limit": 1000 }))).await?;
                let title = v["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(&m.name).to_string();
                let thumb = v["thumb"].as_str().filter(|t| !t.is_empty()).unwrap_or(&m.poster).to_string();
                let r = engine.call("POST", "/api/add", Some(json!({ "source_url": m.id, "title": title, "kind": "feed", "thumb": thumb, "entries": v["entries"], "download": false }))).await?;
                r["source"].as_i64().map(|s| (s, true)).ok_or_else(|| anyhow::anyhow!("no episodes in it"))
            }.await,
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            ui.global::<SearchState>().set_busy(false);
            match r {
                Ok((id, new)) => { crate::detail::open(&ui, id); if new { crate::detail::only_looking(); } }
                Err(e) => crate::toast(ui.as_weak(), format!("Couldn't open this podcast: {e}")),
            }
        });
    });
}

fn season_label(s: i64) -> String { if s == 0 { "Specials".into() } else { format!("Season {s}") } }

/// A show's page, from a notification.
pub fn open_show(ui: &AppWindow, typ: String, id: String, name: String, poster: String) { open_title(ui, Meta { typ, id, name, poster, sub: String::new() }); }
/// The same page for something that's in the library (`source`): when no add-on answers, there's still what you have.
pub fn open_from_library(ui: &AppWindow, source: i64, typ: String, id: String, name: String) {
    open_page(ui, Meta { typ, id, name, poster: format!("/api/cover/s/{source}"), sub: String::new() }, Some(source));
}
fn open_title(ui: &AppWindow, m: Meta) { open_page(ui, m, None) }

fn open_page(ui: &AppWindow, m: Meta, from: Option<i64>) {
    let Some(engine) = engine() else { return };
    ui.invoke_focus_keys(); // closes the keyboard; Back goes to the page
    let ds = ui.global::<DetailState>();
    ds.set_title(m.name.as_str().into());
    ds.set_sub(if m.typ == "movie" { "Movie".into() } else { "Series".into() });
    ds.set_summary("".into());
    ds.set_summary_open(false);
    ds.set_has_cover(false);
    ds.set_has_backdrop(false);
    crate::look::page(ui, "title", None);
    ds.set_seasons(ModelRc::default());
    ds.set_episodes(ModelRc::default());
    ds.set_season(0);
    ds.set_can_follow(true);
    ds.set_can_mark(m.typ == "movie");
    ds.set_marked(false);
    ds.set_follow(false);
    ds.set_all_offline(false);
    ds.set_getting("".into());
    ds.set_resume_label("Play".into());
    ds.set_loading(true);
    ds.set_titles(true);
    ds.set_sheet(false);
    ds.set_src_state("".into());
    crate::detail::open_title(ui, Title { typ: m.typ.clone(), id: m.id.clone(), name: m.name.clone(), poster: m.poster.clone(), videos: vec![], seasons: vec![], season: 0, shown: vec![], have: HashMap::new() });
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    let page = crate::detail::number();
    crate::rt().spawn(async move {
        let meta = engine.call("GET", &format!("/api/discover/meta/{}/{}", enc(&m.typ), enc(&m.id)), None).await;
        let have = engine.call("GET", &format!("/api/discover/have/{}", enc(&m.id)), None).await.unwrap_or(json!({}));
        let following = engine.app.db.follows().iter().any(|f| f.1 == m.id);
        // (from a notification or a search it can be in your library too)
        let from = from.or_else(|| {
            if meta.is_ok() { return None; }
            let items = have.as_object()?.values().filter_map(|h| h["id"].as_i64()).collect::<Vec<_>>();
            items.into_iter().find_map(|i| engine.app.db.item(i)?.source_id).filter(|s| crate::detail::title_of(*s).is_some())
        });
        // No add-on describes it (or it didn't answer): a movie still has its sources, a show what you have of it.
        let meta = if from.is_some() && m.typ == "movie" { Ok(meta.unwrap_or(json!({}))) } else { meta };
        if let (Some(source), true) = (from.filter(|_| m.typ != "movie"), meta.as_ref().map_or(true, |v| v["id"].is_null() && v["name"].is_null())) {
            let _ = w.upgrade_in_event_loop(move |ui| if crate::detail::with_title(|t| t.id == m.id) == Some(true) { crate::detail::open_library(&ui, source); });
            return;
        }
        let (meta, trouble) = match meta {
            Ok(v) => (v, None),
            Err(_) if crate::net::off() => (json!({}), None), // (the page and the bar at the bottom say it)
            Err(e) => (json!({}), Some(format!("Couldn't load this title: {e}"))),
        };
        let poster = meta["poster"].as_str().unwrap_or(&m.poster).to_string();
        let background = meta["background"].as_str().unwrap_or("").to_string();
        let meta2 = meta.clone();
        let w2 = w.clone();
        let poster_ui = poster.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade().filter(|_| crate::detail::number() == page) else { return }; // (you went on to another title)
            if let Some(t) = trouble { crate::toast(ui.as_weak(), t); }
            let ds = ui.global::<DetailState>();
            let meta = meta2;
            // Sub line: year · genres · runtime
            let mut sub: Vec<String> = Vec::new();
            if let Some(y) = meta["releaseInfo"].as_str().or(meta["year"].as_str()) { sub.push(y.to_string()); }
            let genres: Vec<&str> = meta["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()).take(3).collect();
            if !genres.is_empty() { sub.push(genres.join(", ")); }
            if let Some(r) = meta["runtime"].as_str() { sub.push(r.to_string()); }
            if let Some(r) = meta["imdbRating"].as_str() { sub.push(format!("★ {r}")); }
            if !sub.is_empty() { ds.set_sub(sub.join(" · ").into()); }
            if let Some(n) = meta["name"].as_str().filter(|n| (from.is_some() || ds.get_title().is_empty()) && !n.trim().is_empty()) { ds.set_title(n.into()); }
            ds.set_summary(meta["description"].as_str().unwrap_or("").into());
            ds.set_follow(following);
            let videos: Vec<Value> = meta["videos"].as_array().cloned().unwrap_or_default();
            let mut seasons: Vec<i64> = videos.iter().filter_map(|v| v["season"].as_i64()).collect();
            seasons.sort_by_key(|s| if *s == 0 { i64::MAX } else { *s });
            seasons.dedup();
            let have_map: HashMap<String, Value> = have.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
            // start at the season you go on in
            let start = next_season(&videos, &have_map).and_then(|s| seasons.iter().position(|x| *x == s)).or_else(|| seasons.iter().position(|s| videos.iter().any(|v| v["season"].as_i64() == Some(*s) && !have_map.get(v["id"].as_str().unwrap_or("")).is_some_and(|h| h["watched"] == true)))).unwrap_or(0);
            ds.set_seasons(model(seasons.iter().map(|s| SharedString::from(season_label(*s))).collect::<Vec<_>>()));
            ds.set_season(start as i32);
            ds.set_loading(false);
            crate::detail::with_title(|t| { t.videos = videos; t.seasons = seasons; t.have = have_map; t.poster = poster_ui; });
            show_season(&ui, start);
            refresh_labels(&ui);
            if crate::detail::with_title(|t| t.videos.is_empty()).unwrap_or(false) { movie_sources(&ui); }
        });
        let path_p = poster.clone();
        if !path_p.is_empty() {
            let p = images::load(&engine, &path_p, (120.0 * scale) as u32, (180.0 * scale) as u32, Slot::Shaped).await;
            let b = images::load(&engine, if background.is_empty() { &path_p } else { &background }, (412.0 * scale).min(1440.0) as u32, (220.0 * scale).min(769.0) as u32, Slot::Square).await;
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade().filter(|_| crate::detail::number() == page) else { return };
                let ds = ui.global::<DetailState>();
                if let Some(p) = p { ds.set_cover(p.to_image()); ds.set_has_cover(true); crate::look::page(&ui, "title", Some(&p)); }
                if let Some(b) = b { ds.set_backdrop(b.to_image()); ds.set_has_backdrop(true); }
            });
        }
    });
}

/// "2025-02-01" → "1 Feb 2025".
fn ep_status(vid: &str, have: Option<&Value>, now: &mut Option<crate::get::States>) -> (&'static str, f32, bool, f32) {
    let wait = || if ASKED_FOR.with(|p| p.borrow().get(vid).is_some_and(|t| t.elapsed() < Duration::from_secs(90))) { "queued" } else { "remote" };
    let Some(h) = have else { return (wait(), 0.0, false, 0.0) };
    let watched = h["watched"] == true;
    let prog = match (h["position"].as_f64(), h["duration"].as_f64()) { (Some(p), Some(d)) if d > 0.0 => (p / d) as f32, _ => 0.0 };
    let (st, pct) = match (h["id"].as_i64(), now) { _ if h["status"] == "done" => ("done", 1.0), (Some(id), Some(s)) => s.of(id), _ => ("remote", 0.0) };
    if st != "remote" { not_asked(&[vid]); }
    (if st == "remote" { wait() } else { st }, pct, watched, prog)
}
/// It began (or was stopped): nothing to wait for any more.
pub fn not_asked(ids: &[&str]) { ASKED_FOR.with(|p| { let mut p = p.borrow_mut(); for i in ids { p.remove(*i); } }); }
thread_local! {
    /// Episodes and movies you just asked to download: finding a stream takes a moment, and the button shows it.
    static ASKED_FOR: RefCell<HashMap<String, lumen::clock::Since>> = RefCell::new(HashMap::new());
}

/// Episodes of season index `i` (the movie itself shows no list).
pub fn show_season(ui: &AppWindow, i: usize) {
    let Some(engine) = engine() else { return };
    let mut now = crate::get::States::now();
    let scale = ui.window().scale_factor();
    let Some(list) = crate::detail::with_title(|t| {
        t.season = i;
        let want = t.seasons.get(i).copied();
        let mut idx: Vec<usize> = (0..t.videos.len()).filter(|n| want.is_none() || t.videos[*n]["season"].as_i64() == want).collect();
        idx.sort_by_key(|n| t.videos[*n]["episode"].as_i64().unwrap_or(0));
        t.shown = idx.clone();
        idx.into_iter().map(|n| (n, t.videos[n].clone(), t.have.get(t.videos[n]["id"].as_str().unwrap_or("")).cloned())).collect::<Vec<_>>()
    }) else { return };
    let eps: Vec<Episode> = list.iter().map(|(n, v, h)| {
        let (status, pct, watched, progress) = ep_status(v["id"].as_str().unwrap_or(""), h.as_ref(), &mut now);
        let e = v["episode"].as_i64();
        let name = v["name"].as_str().or(v["title"].as_str()).unwrap_or("").to_string();
        let mut sub = Vec::new();
        if let Some(e) = e { sub.push(format!("E{e}")); }
        // (nothing to download yet: a clock stands there)
        let status = if status == "remote" && !lumen::addons::aired(v, None) { "later".to_string() } else { status.to_string() };
        if let Some(t) = v["released"].as_str().or(v["firstAired"].as_str()).and_then(lumen::clock::read) {
            sub.push(if lumen::addons::aired(v, None) { lumen::clock::day(t) } else { format!("Out {}", lumen::clock::comes(t)) });
        }
        Episode {
            id: *n as i32,
            title: if name.is_empty() { format!("Episode {}", e.unwrap_or(0)).into() } else { name.into() },
            sub: sub.join(" · ").into(),
            progress, watched, status: status.into(), pct,
            image: Default::default(), has_image: false,
        }
    }).collect();
    ui.global::<DetailState>().set_episodes(model(eps));
    let w = ui.as_weak();
    let size = ((114.0 * scale) as u32, (64.0 * scale) as u32);
    let thumbs: Vec<_> = list.iter().enumerate().filter_map(|(row, (_, v, _))| Some((row, v["thumbnail"].as_str()?.to_string(), size, Slot::Shaped))).collect();
    let (gen, all) = (SEASON_N.with(|s| { s.set(s.get() + 1); s.get() }), list.len());
    crate::rt().spawn(async move {
        images::several(&engine, &w, thumbs, move |ui, row, img| {
            let eps = ui.global::<DetailState>().get_episodes();
            if SEASON_N.with(|s| s.get()) != gen || eps.row_count() != all { return false; } // (another season, or another title)
            if let Some(mut e) = eps.row_data(row) { e.image = img; e.has_image = true; eps.set_row_data(row, e); }
            true
        }).await;
    });
}

/// "Continue S2 E3" / "Play" / "Downloaded".
fn refresh_labels(ui: &AppWindow) {
    let ds = ui.global::<DetailState>();
    let (label, all_done) = crate::detail::with_title(|t| {
        if t.typ == "movie" || t.videos.is_empty() {
            let h = t.have.get(&t.id);
            let started = h.is_some_and(|h| h["position"].as_f64().unwrap_or(0.0) > 10.0 && h["watched"] != true);
            return (if started { "Continue".into() } else { "Play".to_string() }, h.is_some_and(|h| h["status"] == "done"));
        }
        let next = next_episode(t);
        let started = t.have.values().any(|h| h["watched"] == true || h["position"].as_f64().unwrap_or(0.0) > 10.0);
        let label = match next.map(|n| &t.videos[n]) {
            Some(v) => format!("{} S{} E{}", if started { "Continue" } else { "Play" }, v["season"].as_i64().unwrap_or(1), v["episode"].as_i64().unwrap_or(1)),
            None => "Play".into(),
        };
        let all = !t.shown.is_empty() && t.shown.iter().all(|n| t.have.get(t.videos[*n]["id"].as_str().unwrap_or("")).is_some_and(|h| h["status"] == "done"));
        (label, all)
    }).unwrap_or(("Play".into(), false));
    ds.set_resume_label(label.into());
    if ds.get_can_mark() { ds.set_marked(crate::detail::with_title(|t| t.have.get(&t.id).is_some_and(|h| h["watched"] == true)).unwrap_or(false)); }
    // How far the movie, or the episodes on screen, are.
    let mut now = crate::get::States::now();
    let going: Vec<f32> = crate::detail::with_title(|t| {
        let ids: Vec<String> = if t.shown.is_empty() { vec![t.id.clone()] } else { t.shown.iter().filter_map(|n| t.videos[*n]["id"].as_str().map(String::from)).collect() };
        ids.iter().map(|id| ep_status(id, t.have.get(id), &mut now)).filter(|s| matches!(s.0, "queued" | "downloading" | "paused")).map(|s| s.1).collect()
    }).unwrap_or_default();
    ds.set_getting(if going.is_empty() { "".into() } else { format!("{:.0} %", (going.iter().sum::<f32>() / going.len() as f32 * 100.0 + 0.01).floor()).into() });
    ds.set_all_offline(all_done);
    ds.set_any_offline(!downloaded(None).is_empty());
    ds.set_can_track(crate::detail::with_title(|t| t.typ != "movie" && !t.videos.is_empty()).unwrap_or(false) && crate::ENGINE.get().is_some_and(|e| crate::tracking::there(&e.app)) && !crate::detail::in_library().is_empty());
    let mine = !crate::detail::in_library().is_empty();
    ds.set_can_move(mine);
    ds.set_can_remove(mine);
}

fn next_season(videos: &[Value], have: &HashMap<String, Value>) -> Option<i64> {
    let t = Title { typ: String::new(), id: String::new(), name: String::new(), poster: String::new(), videos: videos.to_vec(), seasons: vec![], season: 0, shown: vec![], have: have.clone() };
    videos[next_episode(&t)?]["season"].as_i64()
}
/// The episode to continue with: one you started, else the first you haven't watched (aired ones first).
fn next_episode(t: &Title) -> Option<usize> {
    let mut order: Vec<usize> = (0..t.videos.len()).collect();
    order.sort_by_key(|n| { let s = t.videos[*n]["season"].as_i64().unwrap_or(1); (if s == 0 { i64::MAX } else { s }, t.videos[*n]["episode"].as_i64().unwrap_or(0)) });
    let l: Vec<(bool, bool, i64)> = order.iter().map(|n| { let h = t.have.get(t.videos[*n]["id"].as_str().unwrap_or("")); (h.is_some_and(|h| h["watched"] == true), h.is_some_and(|h| h["position"].as_f64().unwrap_or(0.0) > 10.0), h.and_then(|h| h["last_played"].as_i64()).unwrap_or(0)) }).collect();
    lumen::watching::go_on(&l).map(|n| order[n])
}

/// Every 2 s while the page is open: what's downloaded / watched.
pub fn update(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let Some(id) = crate::detail::with_title(|t| t.id.clone()) else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let have = engine.call("GET", &format!("/api/discover/have/{}", enc(&id)), None).await.unwrap_or(json!({}));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let map: HashMap<String, Value> = have.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
            let rows = crate::detail::with_title(|t| { t.have = map; t.shown.iter().map(|n| { let id = t.videos[*n]["id"].as_str().unwrap_or("").to_string(); let h = t.have.get(&id).cloned(); (id, h) }).collect::<Vec<_>>() });
            let Some(rows) = rows else { return };
            let eps = ui.global::<DetailState>().get_episodes();
            let mut now = crate::get::States::now();
            for (row, (id, h)) in rows.iter().enumerate() {
                let Some(mut e) = eps.row_data(row) else { continue };
                let (status, pct, watched, progress) = ep_status(id, h.as_ref(), &mut now);
                let status = if status == "remote" && e.status == "later" { "later" } else { status };
                if e.status != status || (e.pct - pct).abs() > 0.005 || e.watched != watched || (e.progress - progress).abs() > 0.01 {
                    e.status = status.into(); e.pct = pct; e.watched = watched; e.progress = progress;
                    eps.set_row_data(row, e);
                }
            }
            refresh_labels(&ui);
        });
    });
}

/// Plays a video of the open title: from the library if it's there, else the best stream.
/// When an episode of the show on screen comes out ("tomorrow at 21:00"), if it isn't out yet. "": nobody knows when.
fn comes(vid: &str) -> Option<String> {
    crate::detail::with_title(|t| t.videos.iter().find(|v| v["id"] == vid).filter(|v| !lumen::addons::aired(v, None))
        .map(|v| v["released"].as_str().or(v["firstAired"].as_str()).and_then(lumen::clock::read).map(lumen::clock::comes).unwrap_or_default())).flatten()
}

pub fn play(ui: &AppWindow, n: usize) {
    let Some((typ, vid, label, have)) = crate::detail::with_title(|t| {
        let v = t.videos.get(n).unwrap_or(&Value::Null);
        let vid = v["id"].as_str().unwrap_or("").to_string();
        let label = format!("{} · S{} E{}", t.name, v["season"].as_i64().unwrap_or(1), v["episode"].as_i64().unwrap_or(1));
        (t.typ.clone(), vid.clone(), label, t.have.get(&vid).cloned())
    }) else { return };
    if let Some(id) = have.as_ref().filter(|h| h["status"] == "done" || h["id"].is_i64()).and_then(|h| h["id"].as_i64()) {
        crate::player::open(ui.as_weak(), id);
        return;
    }
    // Not out yet: says when, and looks only if you want that.
    if let Some(when) = comes(&vid) {
        let msg = if when.is_empty() { "This episode isn't out yet".to_string() } else { format!("This episode comes out {when}") };
        crate::toast_with(ui.as_weak(), msg, "Look anyway", move |ui| play_best(ui, typ, vid, label));
        return;
    }
    play_best(ui, typ, vid, label);
}

pub fn play_resume(ui: &AppWindow) {
    let Some((typ, id, name, next, have)) = crate::detail::with_title(|t| (t.typ.clone(), t.id.clone(), t.name.clone(), next_episode(t), t.have.get(&t.id).cloned())) else { return };
    if typ == "movie" || next.is_none() {
        if let Some(item) = have.and_then(|h| h["id"].as_i64()) { crate::player::open(ui.as_weak(), item); return; }
        play_best(ui, typ, id, name);
        return;
    }
    if let Some(n) = next { play(ui, n); }
}

/// Links that didn't work a moment ago: not those again.
static DEAD: parking_lot::Mutex<Vec<(String, lumen::clock::Since)>> = parking_lot::const_mutex(vec![]);
pub fn skip_link(url: &str) { let mut d = DEAD.lock(); d.retain(|x| x.1.elapsed() < Duration::from_secs(600)); d.push((url.into(), lumen::clock::Since::now())); }
fn dead(st: &Value) -> bool { st["url"].as_str().is_some_and(|u| DEAD.lock().iter().any(|d| d.0 == u && d.1.elapsed() < Duration::from_secs(600))) }

/// The best source that answers, put in the library to be watched later (nothing plays, nothing is downloaded). None: there's none.
pub async fn take_best(engine: &lumen::Embedded, typ: &str, vid: &str, title: &str) -> Option<i64> {
    let r = engine.call("GET", &format!("/api/discover/streams/{}/{}?quick=1", enc(typ), enc(vid)), None).await.ok()?;
    let l = r["streams"].as_array().cloned().unwrap_or_default();
    for st in l.into_iter().filter(|s| s["kind"] != "external" && s["attrs"]["cam"] != true && s["attrs"]["seeders"] != 0 && !dead(s)).take(3) {
        let ok = tokio::time::timeout(Duration::from_secs(40), engine.call("POST", "/api/discover/ready", Some(json!({ "stream": st, "title": title })))).await;
        if !matches!(ok, Ok(Ok(_))) { continue; }
        let r = engine.call("POST", "/api/discover/take", Some(json!({ "stream": st, "title": title, "meta_type": typ, "meta_id": vid }))).await.ok()?;
        return r["item"].as_i64();
    }
    None
}
/// Finds the best stream (your preferred quality and size), adds it and plays it.
pub fn play_best(ui: &AppWindow, typ: String, vid: String, title: String) {
    let Some(engine) = engine() else { return };
    if nowhere(ui, &engine) { return; }
    let turn = crate::player::show_loading(ui, false, &title, "Finding the best stream…");
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        // (the add-ons that answer quickly; the slow ones only count when those have nothing that plays)
        let path = format!("/api/discover/streams/{}/{}", enc(&typ), enc(&vid));
        let good = |s: &Value| s["kind"] != "external" && s["attrs"]["cam"] != true && s["attrs"]["seeders"] != 0 && !dead(s);
        let mut r = engine.call("GET", &format!("{path}?quick=1"), None).await;
        if r.as_ref().is_ok_and(|v| v["late"] == true && !v["streams"].as_array().is_some_and(|l| l.iter().any(good))) { r = engine.call("GET", &path, None).await; }
        let streams = r.as_ref().ok().and_then(|v| v["streams"].as_array().cloned()).unwrap_or_default();
        let streams_dead = streams.iter().any(dead);
        // The best few, best first. Someone has to answer for one before it can play: if that takes long, the next
        // one is asked as well, and the first that answers is played.
        let mut few: std::collections::VecDeque<Value> = streams.into_iter().filter(good).take(5).collect();
        if few.is_empty() {
            let msg = match r { Err(e) => format!("Couldn't look for streams: {e}"), Ok(_) if streams_dead => "The links for this don't work any more, and there's no other one right now. Try again later, or look under Sources on its page.".into(), Ok(_) => "None of your add-ons has a source for this right now.".into() };
            crate::player::fail_turn(w, msg, turn);
            return;
        }
        let name = title.split(" · ").next().unwrap_or(&title).to_string();
        if few[0]["kind"] == "torrent" { crate::player::say_turn(w.clone(), "Looking for people who share this…".into(), turn); }
        crate::player::slow_turn(w.clone(), std::time::Duration::from_secs(45), turn);
        let mut asking = tokio::task::JoinSet::new();
        let (mut best, mut why, mut asked) = (None, String::new(), 0);
        loop {
            if let Some(st) = few.pop_front() {
                asked += 1;
                if asked > 1 { crate::player::say_turn(w.clone(), format!("Slow to answer. Trying source {asked} as well…"), turn); }
                let (engine, name) = (engine.clone(), name.clone());
                asking.spawn(async move { let r = engine.call("POST", "/api/discover/ready", Some(json!({ "stream": st, "title": name }))).await; (st, r) });
            } else if asking.is_empty() { break; }
            let wait = std::time::Duration::from_secs(if few.is_empty() { 130 } else { 7 });
            match tokio::time::timeout(wait, asking.join_next()).await {
                Ok(Some(Ok((st, Ok(_))))) => { best = Some(st); break; }
                Ok(Some(Ok((_, Err(e))))) => why = e.to_string(),
                _ => {}
            }
            if !crate::player::is_turn(turn) { return; }
        }
        asking.abort_all();
        let Some(best) = best else {
            crate::player::fail_turn(w, if why.contains("active peers") { "None of the best sources answered. Hardly anyone is sharing this right now.".into() } else { format!("Couldn't start it: {why}") }, turn);
            return;
        };
        match engine.call("POST", "/api/discover/take", Some(json!({ "stream": best, "title": name, "meta_type": typ, "meta_id": vid }))).await {
            Ok(res) => match res["item"].as_i64() {
                Some(item) => crate::player::open_turn(w, item, turn, None),
                None => crate::player::fail_turn(w, "That stream couldn't be added.".into(), turn),
            },
            Err(e) => crate::player::fail_turn(w, format!("Couldn't start it: {e}"), turn),
        }
    });
}

/// Download one episode (`Some(row)`) or the season on screen / the movie (`None`).
pub fn download(ui: &AppWindow, n: Option<usize>) {
    if n.is_none() {
        // A show: how much of it? (One tap took a whole season, which can be 50 GB.)
        let some = crate::detail::with_title(|t| {
            if t.typ == "movie" || t.videos.is_empty() { return None; }
            let vid = |n: &usize| t.videos[*n]["id"].as_str().unwrap_or("").to_string();
            let out = |n: &usize| lumen::addons::aired(&t.videos[*n], None);
            let have = |n: &usize| t.have.get(&vid(n)).is_some_and(|h| matches!(h["status"].as_str(), Some("done" | "downloading" | "queued" | "paused")));
            let mut all: Vec<usize> = (0..t.videos.len()).filter(|n| t.videos[*n]["season"].as_i64().unwrap_or(1) > 0).filter(out).collect();
            all.sort_by_key(|n| (t.videos[*n]["season"].as_i64().unwrap_or(1), t.videos[*n]["episode"].as_i64().unwrap_or(0)));
            let from = next_episode(t).and_then(|n| all.iter().position(|x| *x == n)).unwrap_or(0);
            let ids = |l: Vec<usize>| l.iter().map(vid).filter(|v| !v.is_empty()).collect::<Vec<_>>();
            let next = ids(all.iter().skip(from).filter(|n| !have(n)).take(3).copied().collect());
            let season = ids(t.shown.iter().filter(|n| out(n) && !have(n)).copied().collect());
            let new = ids(all.iter().filter(|n| !have(n) && !t.have.get(&vid(n)).is_some_and(|h| h["watched"] == true)).copied().collect());
            let whole = ids(all.iter().filter(|n| !have(n)).copied().collect());
            Some((t.name.clone(), season_label(t.seasons.get(t.season).copied().unwrap_or(1)), next, season, new, whole))
        }).flatten();
        if let Some((name, label, next, season, new, whole)) = some {
            use crate::menu::{row, row2};
            let ic = ui.global::<crate::Icons>();
            let many = |n: usize| format!("{n} episode{}", if n == 1 { "" } else { "s" });
            let mut rows = vec![];
            if next.len() > 1 && next.len() < whole.len() { rows.push(row("next", ic.get_download(), &format!("The next {}", many(next.len())))); }
            if !season.is_empty() { rows.push(row2("season", ic.get_download(), &label, &many(season.len()))); }
            if new.len() > season.len() && new.len() < whole.len() { rows.push(row2("new", ic.get_download(), "Everything you haven't watched", &many(new.len()))); }
            if whole.len() > season.len() { rows.push(row2("whole", ic.get_download(), "The whole show", &many(whole.len()))); }
            if rows.is_empty() { return crate::toast(ui.as_weak(), "All of it is on your phone, or on its way".into()); }
            return crate::menu::open(ui, "Download", &name, rows, move |ui, k| fetch(ui, None, match k { "next" => next, "season" => season, "new" => new, _ => whole }));
        }
    }
    fetch(ui, n, vec![]);
}
/// Nothing that says where to play or download from: says so, instead of looking for what can't be found.
fn nowhere(ui: &AppWindow, engine: &lumen::Embedded) -> bool {
    if lumen::addons::can_play(&engine.app) { return false; }
    crate::toast_with(ui.as_weak(), "Lumen doesn't know yet where to get this from. That takes an add-on".into(), "Add", |ui| crate::connect::open(ui, ""));
    true
}
fn fetch(ui: &AppWindow, n: Option<usize>, episodes: Vec<String>) {
    let Some(engine) = engine() else { return };
    if nowhere(ui, &engine) { return; }
    let Some((typ, id, body, label)) = crate::detail::with_title(|t| {
        if !episodes.is_empty() { return (t.typ.clone(), t.id.clone(), json!({ "episodes": episodes }), format!("{} episode{}", episodes.len(), if episodes.len() == 1 { "" } else { "s" })); }
        match n {
            Some(n) => { let v = t.videos.get(n).unwrap_or(&Value::Null); (t.typ.clone(), t.id.clone(), json!({ "episodes": [v["id"]] }), format!("S{} E{}", v["season"].as_i64().unwrap_or(1), v["episode"].as_i64().unwrap_or(1))) }
            None if t.typ == "movie" || t.seasons.is_empty() => (t.typ.clone(), t.id.clone(), json!({ "season": null }), t.name.clone()),
            None => { let s = t.seasons.get(t.season).copied().unwrap_or(1); (t.typ.clone(), t.id.clone(), json!({ "season": s }), season_label(s)) }
        }
    }) else { return };
    // Shown at once; the engine still has to find a stream.
    let asked: Vec<String> = match body["episodes"].as_array() {
        Some(l) => l.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        None => crate::detail::with_title(|t| if t.shown.is_empty() { vec![t.id.clone()] } else { t.shown.iter().filter_map(|n| t.videos[*n]["id"].as_str().map(String::from)).collect() }).unwrap_or_default(),
    };
    ASKED_FOR.with(|p| { let mut p = p.borrow_mut(); for a in asked { p.insert(a, lumen::clock::Since::now()); } });
    update(ui);
    let mut body = body;
    body["type"] = json!(typ);
    body["id"] = json!(id);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        match engine.call("POST", "/api/discover/bulk", Some(body)).await {
            Ok(_) => crate::toast(w, format!("{label}: finding the best source. See Downloads")),
            Err(e) => crate::toast(w, format!("Couldn't download: {e}")),
        }
    });
}

/// The library items downloaded for the open title (or for one episode of it).
pub fn downloaded(n: Option<usize>) -> Vec<i64> {
    crate::detail::with_title(|t| {
        let one = n.and_then(|n| t.videos.get(n)).and_then(|v| v["id"].as_str()).map(String::from);
        let mut v: Vec<i64> = t.have.iter().filter(|(k, h)| h["status"] == "done" && one.as_ref().is_none_or(|o| o == *k)).filter_map(|(_, h)| h["id"].as_i64()).collect();
        v.sort();
        v
    }).unwrap_or_default()
}

/// What following something does, depending on Settings → Notifications.
pub fn following() -> &'static str {
    if crate::settings::engine_flag("follow_download") { "Following. New episodes download by themselves" } else { "Following. You'll be told about new episodes" }
}

pub fn toggle_follow(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let ds = ui.global::<DetailState>();
    let on = !ds.get_follow();
    ds.set_follow(on);
    let Some(m) = crate::detail::with_title(|t| Meta { typ: t.typ.clone(), id: t.id.clone(), name: t.name.clone(), poster: t.poster.clone(), sub: String::new() }) else { return };
    save(ui, &engine, m, on);
}

/// Into "Your list" in Watch, or out of it: a movie to see later, a show whose new episodes you want to hear about.
fn save(ui: &AppWindow, engine: &lumen::Embedded, m: Meta, on: bool) {
    engine.app.db.follow_set(&m.typ, &m.id, &m.name, &m.poster, on);
    crate::watch::refresh(ui.as_weak());
    crate::watch::list_changed(ui);
    let ds = ui.global::<DetailState>();
    if crate::detail::with_title(|t| t.id == m.id) == Some(true) { ds.set_follow(on); }
    let said = match (on, m.typ == "movie") { (true, true) => "Saved in Watch → Your list".to_string(), (true, false) => following().into(), (false, true) => "Taken out of your list".into(), (false, false) => "Not following any more".into() };
    if on { return crate::toast(ui.as_weak(), said); }
    crate::toast_with(ui.as_weak(), said, "Undo", move |ui| if let Some(e) = crate::ENGINE.get().cloned() { save(ui, &e, m.clone(), true) });
}

/// What you saved or follow and don't have in your library yet (once you have, it's under Shows or Movies). The newest first.
pub fn saved(engine: &lumen::Embedded) -> Vec<(Meta, String)> {
    let have = engine.app.db.sources().unwrap_or_default();
    let mut l = engine.app.db.follows();
    l.sort_by_key(|f| std::cmp::Reverse(f.4));
    let mine = |typ: &str, id: &str| have.iter().any(|s| s.url == format!("show:{typ}:{id}") || s.url == format!("movie:{typ}:{id}"));
    // (a movie you marked as watched has been there long enough)
    l.into_iter().filter(|(typ, id, ..)| !mine(typ, id) && !(typ == "movie" && engine.app.db.seen(id).contains(id)))
        .map(|(typ, id, name, poster, ..)| { let p = poster.clone(); (Meta { sub: if typ == "movie" { "Movie".into() } else { "Show".into() }, typ, id, name, poster }, p) }).collect()
}
pub fn card_of(m: &Meta) -> (String, String) { (m.name.clone(), m.sub.clone()) }
pub fn id_of(m: &Meta) -> &str { &m.id }
pub fn open_saved(ui: &AppWindow, m: Meta) { open_title(ui, m) }

/// A finger held on the poster of something from the catalogs.
pub fn held_title(ui: &AppWindow, m: Meta) {
    let Some(engine) = engine() else { return };
    let ic = ui.global::<crate::Icons>();
    let on = engine.app.db.follows().iter().any(|f| f.1 == m.id);
    let mut rows = vec![crate::menu::row("open", ic.get_info(), "Open its page")];
    if m.typ != "podcast" {
        rows.push(match (m.typ == "movie", on) {
            (true, false) => crate::menu::row2("save", ic.get_bookmark(), "Save for later", "In Watch → Your list"),
            (true, true) => crate::menu::row("save", ic.get_bookmark_fill(), "Take out of your list"),
            (false, false) => crate::menu::row2("save", ic.get_bookmark(), "Follow", if crate::settings::engine_flag("follow_download") { "New episodes download by themselves" } else { "You'll be told about new episodes" }),
            (false, true) => crate::menu::row("save", ic.get_bookmark_fill(), "Stop following"),
        });
    }
    crate::menu::open(ui, &m.name.clone(), &m.sub.clone(), rows, move |ui, k| match k {
        "open" => if m.typ == "podcast" { open_podcast(ui, m.clone()) } else { open_title(ui, m.clone()) },
        _ => save(ui, &engine, m.clone(), !on),
    });
}
pub fn held_popular(ui: &AppWindow, i: usize) { if let Some(m) = POPULAR.with(|p| p.borrow().get(i).cloned()) { held_title(ui, m); } }

// ------------------------------------------------------------------ sources (every stream found)

/// The streams found for the movie on screen, or for the episode in the sheet.
#[derive(Default)]
struct Src {
    all: Vec<Value>,
    /// Indices into `all` for the filter that's picked.
    shown: Vec<usize>,
    filters: Vec<String>,
    typ: String,
    vid: String,
    /// The name given to what's added (the movie or the show).
    name: String,
    /// What the player shows while it starts.
    label: String,
    best: Option<usize>,
    /// The whole list once the slow add-ons answered too, until you ask to see it.
    late: Vec<Value>,
    n: u64,
}

thread_local! { static SRC: RefCell<Src> = RefCell::new(Src::default()); }

fn quality(res: i64) -> &'static str {
    match res { r if r >= 2160 => "4K", 1440 => "1440p", 1080 => "1080p", 720 => "720p", r if r > 0 => "SD", _ => "?" }
}

/// The release name: the first line of the stream's title (add-ons for torrents put the file name there).
fn release_name(st: &Value) -> String {
    let t = st["title"].as_str().or(st["description"].as_str()).unwrap_or("");
    let first = t.lines().map(str::trim).find(|l| !l.is_empty() && !l.contains('👤') && !l.contains('💾')).unwrap_or("");
    if !first.is_empty() { return readable(first); }
    st["name"].as_str().unwrap_or("Stream").replace('\n', " ")
}

/// "Red.Planet.2024.1080p.WEB-DL.DDP5.1.H.264.mkv" → "Red Planet 2024 1080p WEB-DL DDP5.1 H.264"
fn readable(name: &str) -> String {
    let lower = name.to_lowercase();
    let name = [".mkv", ".mp4", ".avi", ".m4v", ".ts", ".webm"].iter().find(|e| lower.ends_with(*e)).and_then(|e| name.get(..name.len() - e.len())).unwrap_or(name);
    if name.contains(' ') && !name.contains('.') { return name.to_string(); }
    let c: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(c.len());
    for (i, ch) in c.iter().enumerate() {
        let prev = if i > 0 { c[i - 1] } else { ' ' };
        let next = c.get(i + 1).copied().unwrap_or(' ');
        let keep = *ch == '.' && next.is_ascii_digit() && (prev.is_ascii_digit() || prev == 'H' || prev == 'h');
        out.push(if (*ch == '.' || *ch == '_') && !keep { ' ' } else { *ch });
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn provider(st: &Value) -> String {
    let t = format!("{}\n{}", st["title"].as_str().unwrap_or(""), st["description"].as_str().unwrap_or(""));
    t.split('⚙').nth(1).map(|r| r.trim_start_matches('\u{fe0f}').trim().lines().next().unwrap_or("").trim().to_string()).unwrap_or_default()
}

/// Which release this is: the torrent and the file in it, or the link.
fn src_key(st: &Value) -> String {
    match st["infoHash"].as_str() {
        Some(h) => format!("{}/{}", h.to_lowercase(), st["fileIdx"].as_u64().map(|i| i.to_string()).unwrap_or_default()),
        None => st["ytId"].as_str().map(|y| format!("https://www.youtube.com/watch?v={y}")).unwrap_or_else(|| st["url"].as_str().unwrap_or("").to_string()),
    }
}

fn src_item(st: &Value, best: bool) -> crate::SrcItem {
    let a = &st["attrs"];
    let mut info = vec![];
    if let Some(gb) = a["size_gb"].as_f64().filter(|g| *g > 0.0) { info.push(if gb < 1.0 { format!("{:.0} MB", gb * 1024.0) } else { format!("{gb:.1} GB") }); }
    if let Some(sd) = a["seeders"].as_i64() { info.push(format!("{sd} seeder{}", if sd == 1 { "" } else { "s" })); }
    let p = provider(st);
    if !p.is_empty() { info.push(p); }
    if st["kind"] == "direct" { info.push("Direct link".into()); }
    if st["kind"] == "youtube" { info.push("YouTube".into()); }
    if let Some(ad) = st["addon"].as_str().filter(|x| !x.is_empty()) { info.push(ad.to_string()); }
    let mut tags = vec![];
    let cam = a["cam"] == true;
    let dead = a["seeders"].as_i64() == Some(0);
    if cam { tags.push("Filmed in a cinema: poor quality".to_string()); }
    if dead { tags.push("Nobody shares it now, may not start".to_string()); }
    if a["hdr"] == true { tags.push("HDR".into()); }
    for (key, name) in [("hevc", "HEVC"), ("av1", "AV1")] {
        if a[key] == true { tags.push(if lumen::yt::device::lacks(key) { format!("{name}, heavy for this phone") } else { name.to_string() }); }
    }
    if a["remux"] == true { tags.push("Remux".into()); }
    if a["dual"] == true { tags.push("Dual audio".into()); } else if a["eng_dub"] == true { tags.push("English dub".into()); }
    match a["source"].as_str().unwrap_or("") { "bluray" => tags.push("Blu-ray".into()), "web" | "webrip" => tags.push("WEB".into()), "hdtv" => tags.push("TV".into()), _ => {} }
    crate::SrcItem {
        quality: quality(a["res"].as_i64().unwrap_or(0)).into(),
        name: release_name(st).into(),
        info: info.join(" · ").into(),
        tags: tags.join(" · ").into(),
        best,
        warn: cam || dead,
        key: src_key(st).into(),
        ..Default::default()
    }
}

fn matches(st: &Value, f: &str) -> bool {
    let res = st["attrs"]["res"].as_i64().unwrap_or(0);
    match f {
        "All" => true,
        "Dual audio" => st["attrs"]["dual"] == true,
        q => quality(res) == q,
    }
}

/// Shows the list for the picked filter.
fn show_sources(ui: &AppWindow) {
    let ds = ui.global::<DetailState>();
    let (mut items, filters, total, vid) = SRC.with(|s| {
        let mut s = s.borrow_mut();
        let f = s.filters.get(ds.get_src_filter() as usize).cloned().unwrap_or_else(|| "All".into());
        let shown: Vec<usize> = (0..s.all.len()).filter(|n| matches(&s.all[*n], &f)).take(80).collect();
        let items: Vec<crate::SrcItem> = shown.iter().map(|n| src_item(&s.all[*n], Some(*n) == s.best)).collect();
        s.shown = shown;
        (items, s.filters.clone(), s.all.len(), s.vid.clone())
    });
    // What you already have of this movie or episode.
    for (key, status, pct) in crate::get::of_title(&vid) {
        for i in items.iter_mut().filter(|i| crate::get::same_source(&i.key, &key)) { i.status = status.into(); i.pct = pct; }
    }
    ds.set_src_filters(model(filters.into_iter().map(SharedString::from).collect::<Vec<_>>()));
    ds.set_sources(model(items));
    ds.set_src_total(total as i32);
}

/// Looks up every stream your add-ons have for a movie or an episode.
fn load_sources(ui: &AppWindow, typ: String, vid: String, name: String, label: String) {
    let Some(engine) = engine() else { return };
    let ds = ui.global::<DetailState>();
    ds.set_src_state("loading".into());
    ds.set_src_note("".into());
    ds.set_src_filter(0);
    ds.set_sources(ModelRc::default());
    ds.set_src_filters(ModelRc::default());
    ds.set_src_total(0);
    ds.set_src_more("".into());
    let n = SRC.with(|s| {
        let mut s = s.borrow_mut();
        let n = s.n + 1;
        *s = Src { typ: typ.clone(), vid: vid.clone(), name, label, n, ..Default::default() };
        n
    });
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let path = format!("/api/discover/streams/{}/{}", enc(&typ), enc(&vid));
        let mut r = engine.call("GET", &format!("{path}?quick=1"), None).await;
        if r.as_ref().is_ok_and(|v| v["late"] == true && v["streams"].as_array().into_iter().flatten().all(|s| s["kind"] == "external")) { r = engine.call("GET", &path, None).await; }
        let late = r.as_ref().is_ok_and(|v| v["late"] == true);
        let (streams, errors) = match &r {
            Ok(v) => (v["streams"].as_array().cloned().unwrap_or_default(), v["errors"].as_array().cloned().unwrap_or_default()),
            Err(_) => (vec![], vec![]),
        };
        let streams: Vec<Value> = streams.into_iter().filter(|s| s["kind"] != "external").collect();
        // no add-on that gives streams at all?
        let no_addon = streams.is_empty() && !lumen::addons::can_play(&engine.app);
        let _ = w.upgrade_in_event_loop(move |ui| {
            if SRC.with(|s| s.borrow().n) != n { return; }
            let ds = ui.global::<DetailState>();
            if streams.is_empty() {
                let (state, note) = if no_addon { ("no-addon", String::new()) }
                    else if crate::net::off() { ("error", "No internet. Sources can be looked up when you're online again.".into()) }
                    else if let Err(e) = &r { ("error", lumen::words::once(&format!("Couldn't look for sources: {e}"))) }
                    else if let Some(e) = errors.first() { ("error", format!("{} didn't answer: {}", e["addon"].as_str().unwrap_or("An add-on"), lumen::probe::plain(e["error"].as_str().unwrap_or("")))) }
                    else { ("empty", match comes(&vid) { Some(when) if !when.is_empty() => format!("No sources yet: this episode comes out {when}."), Some(_) => "No sources yet: this episode isn't out.".into(), None => "No sources found for this yet.".to_string() }) };
                ds.set_src_state(state.into());
                ds.set_src_note(note.into());
                return;
            }
            list_of(streams);
            if late { ds.set_src_more("wait".into()); }
            ds.set_src_state("ready".into());
            show_sources(&ui);
            println!("page: {} sources to choose from for {vid}", ds.get_src_total()); // (the phone test looks for this)
        });
        if !late { return; }
        // The slow ones: what they have waits behind a button, so the list doesn't jump under your finger.
        let all: Vec<Value> = engine.call("GET", &path, None).await.ok().and_then(|v| v["streams"].as_array().cloned()).unwrap_or_default().into_iter().filter(|s| s["kind"] != "external").collect();
        on_screen(&w, move |ui| {
            let more = SRC.with(|s| {
                let mut s = s.borrow_mut();
                if s.n != n { return None; }
                let more = all.len().saturating_sub(s.all.len());
                s.late = all;
                Some(more)
            });
            if let Some(more) = more { ui.global::<DetailState>().set_src_more(if more == 0 { "".into() } else { format!("{more} more found") }.into()); }
        }).await;
    });
}

/// Remembers these as the sources on the page, with the filters that make sense for them.
fn list_of(streams: Vec<Value>) {
    let best = streams.iter().position(|s| s["attrs"]["cam"] != true && s["attrs"]["seeders"] != 0);
    let mut filters = vec!["All".to_string()];
    for q in ["4K", "1440p", "1080p", "720p", "SD"] {
        if streams.iter().any(|s| matches(s, q)) { filters.push(q.into()); }
    }
    if streams.iter().any(|s| s["attrs"]["dual"] == true) { filters.push("Dual audio".into()); }
    if filters.len() == 2 { filters.truncate(1); } // one quality only: no point filtering
    SRC.with(|s| { let mut s = s.borrow_mut(); s.all = streams; s.best = best; s.filters = filters; });
}

/// Puts the ones that came late between the others. The filter you picked stays.
pub fn more_sources(ui: &AppWindow) {
    let ds = ui.global::<DetailState>();
    let (late, was) = SRC.with(|s| { let mut s = s.borrow_mut(); let was = s.filters.get(ds.get_src_filter() as usize).cloned(); (std::mem::take(&mut s.late), was) });
    ds.set_src_more("".into());
    if late.is_empty() { return; }
    list_of(late);
    ds.set_src_filter(SRC.with(|s| s.borrow().filters.iter().position(|f| Some(f) == was.as_ref())).unwrap_or(0) as i32);
    show_sources(ui);
}

fn src_take(ui: &AppWindow, row: usize, download: bool) {
    let Some(engine) = engine() else { return };
    let Some((st, typ, vid, name, label)) = SRC.with(|s| {
        let s = s.borrow();
        let n = *s.shown.get(row)?;
        Some((s.all.get(n)?.clone(), s.typ.clone(), s.vid.clone(), s.name.clone(), s.label.clone()))
    }) else { return };
    let key = src_key(&st);
    if download {
        if !crate::get::go_ahead(ui, &ui.global::<DetailState>().get_sources().row_data(row).map(|s| s.status).unwrap_or_default()) { return; }
        crate::get::show_source(ui, &key, "queued", 0.0);
    }
    let w = ui.as_weak();
    let turn = if download { 0 } else { crate::player::show_loading(ui, false, &label, "Looking for people who share this…") };
    if !download { crate::player::slow_turn(ui.as_weak(), std::time::Duration::from_secs(20), turn); }
    crate::rt().spawn(async move {
        let body = json!({ "stream": st, "title": name, "download": download, "meta_type": typ, "meta_id": vid });
        let r = engine.call("POST", "/api/discover/take", Some(body)).await;
        match (r, download) {
            (Ok(res), false) => match res["item"].as_i64() {
                Some(item) => crate::player::open_turn(w, item, turn, None),
                None => crate::player::fail_turn(w, "That source couldn't be added.".into(), turn),
            },
            (Ok(res), true) => {
                let item = res["item"].as_i64();
                let _ = slint::invoke_from_event_loop(move || { if let (Some(ui), Some(item)) = (w.upgrade(), item) { crate::get::watch(item, None, Some(key)); crate::get::poll(&ui); } });
            }
            (Err(e), false) => crate::player::fail_turn(w, format!("Couldn't start it: {e}"), turn),
            (Err(e), true) => {
                crate::toast(w.clone(), format!("Couldn't download: {e}"));
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { crate::get::show_source(&ui, &key, "error", 0.0); } });
            }
        }
    });
}

pub fn play_source(ui: &AppWindow, row: usize) { src_take(ui, row, false); }
pub fn download_source(ui: &AppWindow, row: usize) { src_take(ui, row, true); }

pub fn pick_src_filter(ui: &AppWindow, i: i32) {
    ui.global::<DetailState>().set_src_filter(i);
    show_sources(ui);
}

/// An add-on was added: the page that had no sources looks again.
pub fn look_again(ui: &AppWindow) {
    if !matches!(ui.global::<DetailState>().get_src_state().as_str(), "no-addon" | "empty" | "error") { return; }
    let (typ, vid, name, label) = SRC.with(|s| { let s = s.borrow(); (s.typ.clone(), s.vid.clone(), s.name.clone(), s.label.clone()) });
    if !vid.is_empty() { load_sources(ui, typ, vid, name, label); }
}

/// An episode was tapped: play it if it's downloaded, else show its sources.
pub fn episode_sources(ui: &AppWindow, n: usize) {
    let Some((typ, name, vid, label, have)) = crate::detail::with_title(|t| {
        let v = t.videos.get(n)?;
        let vid = v["id"].as_str().unwrap_or("").to_string();
        let ep = v["name"].as_str().or(v["title"].as_str()).unwrap_or("").to_string();
        let se = format!("S{} E{}", v["season"].as_i64().unwrap_or(1), v["episode"].as_i64().unwrap_or(1));
        let label = if ep.is_empty() { format!("{} · {se}", t.name) } else { format!("{se} · {ep}") };
        Some((t.typ.clone(), t.name.clone(), vid.clone(), label, t.have.get(&vid).cloned()))
    }).flatten() else { return };
    if let Some(id) = have.as_ref().filter(|h| h["status"] == "done").and_then(|h| h["id"].as_i64()) {
        crate::player::open(ui.as_weak(), id);
        return;
    }
    let ds = ui.global::<DetailState>();
    ds.set_src_for(label.as_str().into());
    ds.set_sheet(true);
    let player_label = format!("{name} · {}", label);
    load_sources(ui, typ, vid, name, player_label);
}

pub fn close_sheet(ui: &AppWindow) {
    let ds = ui.global::<DetailState>();
    ds.set_sheet(false);
    SRC.with(|s| { let mut s = s.borrow_mut(); let n = s.n + 1; *s = Src { n, ..Default::default() }; });
    ds.set_src_state("".into());
}

/// A movie's own sources, shown on its page.
fn movie_sources(ui: &AppWindow) {
    let Some((typ, id, name)) = crate::detail::with_title(|t| (t.typ.clone(), t.id.clone(), t.name.clone())) else { return };
    load_sources(ui, typ, id, name.clone(), name);
}

//! One-tap downloads: the big round button on videos, songs, episodes and sources. No questions asked (the quality is
//! the one from Settings); the button then shows how far it is, here kept up to date on every screen that shows it.

use crate::{AppWindow, DetailState, ListState, MusicSearchState, MusicState, NowState, Song, Vid, YtPage, YtState, YtWatch};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc};
use std::cell::RefCell;
use std::collections::HashMap;

/// What a button belongs to besides its item: a YouTube video id, or a release in the sources list.
#[derive(Clone, Default)]
struct Shown { video: Option<String>, source: Option<String> }

thread_local! { static WATCH: RefCell<HashMap<i64, Shown>> = RefCell::new(HashMap::new()); }
fn engine() -> Option<std::sync::Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }

fn job_state(jobs: &[lumen::jobs::Job], item: i64) -> Option<(&'static str, f32)> {
    let j = jobs.iter().rev().find(|j| j.item_id == Some(item) && j.kind == "download" && matches!(j.status.as_str(), "running" | "queued" | "paused"))?;
    Some((match j.status.as_str() { "running" => "downloading", "paused" => "paused", _ => "queued" }, j.progress / 100.0))
}

/// How a library item's download stands.
fn state(e: &lumen::Embedded, item: i64, jobs: &[lumen::jobs::Job], torrents: &mut Option<Value>) -> (&'static str, f32) {
    e.app.db.item(item).map(|it| state_of(e, &it, jobs, torrents)).unwrap_or(("remote", 0.0))
}
fn state_of(e: &lumen::Embedded, it: &lumen::db::Item, jobs: &[lumen::jobs::Job], torrents: &mut Option<Value>) -> (&'static str, f32) {
    if it.status == "done" { return ("done", 1.0); }
    if let Some(s) = job_state(jobs, it.id) { return s; }
    if let Some((hash, file)) = it.url.strip_prefix("torrent:").and_then(|r| r.split_once('/')) {
        let list = torrents.get_or_insert_with(|| lumen::torrent::list(&e.app));
        if let Some(t) = list.as_array().into_iter().flatten().find(|t| t["hash"] == hash) {
            // Only watched so far, or not one of the files that are wanted: the button still offers the whole download.
            if it.status != "downloading" { return (if it.status == "error" { "error" } else { "remote" }, 0.0); }
            // (its own part: episodes of one torrent don't all stand at the same)
            let p = t["each"][file].as_f64().unwrap_or(0.0) as f32;
            if t["finished"] == true { return ("downloading", 1.0); }   // its file is being checked, a second or two
            return if t["state"] == "error" { ("error", 0.0) } else if t["state"] == "paused" { ("paused", p) } else { ("downloading", p) };
        }
    }
    (if it.status == "error" { "error" } else if it.status == "queued" || it.status == "downloading" && it.url.starts_with("torrent:") { "queued" } else { "remote" }, 0.0)
}

/// The same, for lists that look at many items at once.
pub struct States { e: std::sync::Arc<lumen::Embedded>, jobs: Vec<lumen::jobs::Job>, torrents: Option<Value> }
impl States {
    pub fn now() -> Option<Self> { let e = engine()?; let jobs = e.app.jobs.snapshot(); Some(States { e, jobs, torrents: None }) }
    pub fn of_item(&mut self, it: &lumen::db::Item) -> (&'static str, f32) { state_of(&self.e, it, &self.jobs, &mut self.torrents) }
    pub fn of(&mut self, item: i64) -> (&'static str, f32) { state(&self.e, item, &self.jobs, &mut self.torrents) }
}

/// A YouTube video or song's button when a list is filled.
pub fn of_video(id: &str) -> (&'static str, f32) {
    let Some(e) = engine() else { return ("remote", 0.0) };
    if id.is_empty() { return ("remote", 0.0); }
    for u in [format!("https://www.youtube.com/watch?v={id}"), format!("https://music.youtube.com/watch?v={id}")] {
        let Some(item) = e.app.db.item_by_url(&u) else { continue };
        let s = state(&e, item, &e.app.jobs.snapshot(), &mut None);
        if s.0 != "remote" {
            if s.0 != "done" && s.0 != "error" { WATCH.with(|w| { w.borrow_mut().entry(item).or_default().video = Some(id.to_string()); }); }
            return s;
        }
    }
    ("remote", 0.0)
}

/// A song of your own in a list of found ones.
pub fn of_item(item: i64) -> (&'static str, f32) { engine().map_or(("remote", 0.0), |e| state(&e, item, &e.app.jobs.snapshot(), &mut None)) }

/// Keeps an item's button up to date from now on.
pub fn watch(item: i64, video: Option<String>, source: Option<String>) { WATCH.with(|w| { w.borrow_mut().insert(item, Shown { video, source }); }); }

fn each<T: Clone + 'static>(m: ModelRc<T>, mut f: impl FnMut(&mut T) -> bool) {
    for i in 0..m.row_count() { if let Some(mut r) = m.row_data(i) { if f(&mut r) { m.set_row_data(i, r); } } }
}

pub fn show_video(ui: &AppWindow, id: &str, status: &str, pct: f32) {
    for m in [ui.global::<YtState>().get_feed(), ui.global::<YtPage>().get_items(), ui.global::<YtWatch>().get_related()] {
        each(m, |v: &mut Vid| { if v.id != id || v.status == status && (v.pct - pct).abs() < 0.005 { return false; } v.status = status.into(); v.pct = pct; true });
    }
    crate::music::show_remote(ui, id, status, pct);
    let yw = ui.global::<YtWatch>();
    if yw.get_id() == id { yw.set_get_status(status.into()); yw.set_get_pct(pct); }
}

fn show_song(ui: &AppWindow, item: i64, status: &str, pct: f32) {
    let ms = ui.global::<MusicState>();
    for m in [ms.get_songs(), ms.get_picks(), ui.global::<ListState>().get_songs(), ui.global::<MusicSearchState>().get_results(), ui.global::<NowState>().get_queue()] {
        each(m, |s: &mut Song| { if s.id as i64 != item || s.status == status && (s.pct - pct).abs() < 0.005 { return false; } s.status = status.into(); s.pct = pct; s.offline = status == "done"; true });
    }
}

/// Every second or so: how far the downloads on screen are.
pub fn poll(ui: &AppWindow) {
    let Some(e) = engine() else { return };
    let ns = ui.global::<NowState>();
    if ns.get_full() && !ns.get_talk() {
        if let Some(id) = crate::music::current_item() { let s = state(&e, id, &e.app.jobs.snapshot(), &mut None); ns.set_get_status(s.0.into()); ns.set_get_pct(s.1); }
    }
    let list: Vec<(i64, Shown)> = WATCH.with(|w| w.borrow().iter().map(|(k, v)| (*k, v.clone())).collect());
    if list.is_empty() { return; }
    let jobs = e.app.jobs.snapshot();
    let mut torrents = None;
    for (item, shown) in list {
        let (status, pct) = state(&e, item, &jobs, &mut torrents);
        if let Some(v) = &shown.video { show_video(ui, v, status, pct); }
        if let Some(key) = &shown.source { show_source(ui, key, status, pct); }
        show_song(ui, item, status, pct);
        if matches!(status, "done" | "error" | "remote") { WATCH.with(|w| { w.borrow_mut().remove(&item); }); }
    }
}

/// A source doesn't always say which file of the torrent it means ("hash/").
pub fn same_source(a: &str, b: &str) -> bool {
    match (a.split_once('/'), b.split_once('/')) {
        (Some((ha, ia)), Some((hb, ib))) if ha.len() >= 32 => ha == hb && (ia == ib || ia.is_empty() || ib.is_empty()),
        _ => !a.is_empty() && a == b,
    }
}

pub fn show_source(ui: &AppWindow, key: &str, status: &str, pct: f32) {
    each(ui.global::<DetailState>().get_sources(), |s: &mut crate::SrcItem| {
        if !same_source(&s.key, key) || s.status == status && (s.pct - pct).abs() < 0.005 { return false; }
        s.status = status.into(); s.pct = pct; true
    });
}

/// Which releases of a movie or episode you have (or are getting), and how far they are.
pub fn of_title(meta_id: &str) -> Vec<(String, &'static str, f32)> {
    let Some(e) = engine() else { return vec![] };
    if meta_id.is_empty() { return vec![]; }
    let (jobs, mut torrents) = (e.app.jobs.snapshot(), None);
    e.app.db.items_with_meta(meta_id).into_iter().filter_map(|it| {
        let (status, pct) = state(&e, it.id, &jobs, &mut torrents);
        if status == "remote" { return None; }
        let key = it.url.strip_prefix("torrent:").unwrap_or(&it.url).to_string();
        if status != "done" && status != "error" { watch(it.id, None, Some(key.clone())); }
        Some((key, status, pct))
    }).collect()
}

/// A tap on a button that's already busy or done says so instead of starting again. true = go ahead.
pub fn go_ahead(ui: &AppWindow, status: &str) -> bool {
    match status {
        "done" => { crate::toast(ui.as_weak(), "Already on this phone".into()); false }
        "queued" | "downloading" | "running" | "paused" => { crate::toast(ui.as_weak(), "Already downloading. Pause or cancel it in Downloads.".into()); false }
        _ => true,
    }
}

/// Downloads a YouTube video, or a song (`audio`).
pub fn video(ui: &AppWindow, v: &Value, audio: bool) {
    let Some(e) = engine() else { return };
    let id = v["id"].as_str().unwrap_or("").to_string();
    if id.is_empty() || !go_ahead(ui, of_video(&id).0) { return; }
    show_video(ui, &id, "queued", 0.0);
    let body = json!({ "id": id, "title": v["title"], "artist": v["artist"], "album": v["album"], "channel": v["channel"].as_str().or(v["artist"].as_str()), "thumb": v["thumb"], "duration": v["duration"], "audio": audio });
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = async {
            // The item only: the stream isn't needed for a download.
            let item = lumen::yt::item_for(&e.app, &body)?;
            if audio { e.call("POST", "/api/music/download", Some(json!({ "ids": [item] }))).await?; } else { e.call("POST", &format!("/api/items/{item}/download"), Some(json!({}))).await?; }
            anyhow::Ok(item)
        }.await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            match r {
                Ok(item) => { watch(item, Some(id), None); poll(&ui); }
                Err(e) => { show_video(&ui, &id, "error", 0.0); crate::toast(ui.as_weak(), format!("Couldn't download: {e}")); }
            }
        });
    });
}

/// Downloads a song that's in the library (or was played).
pub fn song(ui: &AppWindow, item: i64) {
    let Some(e) = engine() else { return };
    let s = state(&e, item, &e.app.jobs.snapshot(), &mut None).0;
    if !go_ahead(ui, s) { return; }
    show_song(ui, item, "queued", 0.0);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = e.call("POST", "/api/music/download", Some(json!({ "ids": [item] }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            match r { Ok(_) => watch(item, None, None), Err(e) => { show_song(&ui, item, "error", 0.0); crate::toast(ui.as_weak(), format!("Couldn't download: {e}")); } }
        });
    });
}

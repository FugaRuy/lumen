//! Download queue: runs yt-dlp / gallery-dl, tracks progress, and checks followed sources.
use crate::{db::now, tools::{safe_name, split_args}, App};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use parking_lot::Mutex;
use std::{collections::HashMap, path::{Path, PathBuf}, process::Stdio, sync::atomic::{AtomicU64, Ordering}, time::Duration};
use tokio::{io::{AsyncBufReadExt, BufReader}, sync::oneshot};

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Job {
    pub id: u64,
    pub item_id: Option<i64>,
    pub kind: String, // download | gallery
    pub url: String,
    pub preset: String,
    pub title: String,
    pub status: String, // queued | running | done | error | cancelled
    pub progress: f32,
    pub speed: String,
    pub eta: String,
    pub stage: String,
    pub error: String,
    pub created: i64,
    pub finished: i64,
    /// The file an export made.
    pub out: String,
    /// How big it is altogether (0 = not known).
    pub size: u64,
    /// Over how many lines it's coming in.
    pub lines: u32,
}

/// Set by the phone app: the network in use is mobile data (or another connection that counts data).
pub static METERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Are downloads waiting for Wi-Fi right now?
pub fn held(app: &App) -> bool { METERED.load(Ordering::Relaxed) && app.settings.read().wifi_only }

// ---- What Lumen starts by itself (a new episode of a show you follow, the next one, new chapters) never comes in over mobile
// data, whatever that setting says: a film of 2 GB that nobody tapped on can cost real money. "Start now" still can.
static BY_ITSELF: Mutex<Option<std::collections::HashSet<i64>>> = Mutex::new(None);
fn own<R>(app: &App, f: impl FnOnce(&mut std::collections::HashSet<i64>) -> R) -> R {
    let mut l = BY_ITSELF.lock();
    f(l.get_or_insert_with(|| app.db.kv("by_itself").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()))
}
fn keep_own(app: &App) { let v = own(app, |l| { l.retain(|i| app.db.item(*i).is_some_and(|i| i.status != "done")); serde_json::to_string(l).unwrap_or_default() }); app.db.set_kv("by_itself", &v); }
pub fn by_itself(app: &App, item: i64) { if own(app, |l| l.insert(item)) { keep_own(app); } }
/// You asked for it yourself after all.
pub fn asked_for(app: &App, item: i64) { if own(app, |l| l.remove(&item)) { keep_own(app); } }
pub fn is_by_itself(app: &App, item: i64) -> bool { own(app, |l| l.contains(&item)) }
/// Waits this one for Wi-Fi now?
pub fn waits_wifi(app: &App, j: &Job) -> bool { METERED.load(Ordering::Relaxed) && uses_data(j) && (app.settings.read().wifi_only || j.item_id.is_some_and(|i| is_by_itself(app, i))) }
/// The same for a torrent: when all that's still coming in started by itself.
pub fn torrent_waits_wifi(app: &App, hash: &str) -> bool {
    if !METERED.load(Ordering::Relaxed) { return false; }
    if app.settings.read().wifi_only { return true; }
    if own(app, |l| l.is_empty()) { return false; }
    let l: Vec<i64> = app.db.items_with_url_prefix(&format!("torrent:{hash}/")).iter().filter(|i| i.status == "downloading").map(|i| i.id).collect();
    !l.is_empty() && l.iter().all(|i| is_by_itself(app, *i))
}
/// Movies, episodes and torrents you started yourself on mobile data, that you weren't asked about yet, and how big they are
/// together: 2 GB is quickly gone. (A moment after the start: then the size is known.)
pub fn over_mobile(app: &App) -> (Vec<i64>, u64) {
    static TOLD: std::sync::LazyLock<Mutex<std::collections::HashSet<i64>>> = std::sync::LazyLock::new(Default::default);
    if !METERED.load(Ordering::Relaxed) || app.settings.read().wifi_only { return Default::default(); }
    let mut l: Vec<(i64, u64)> = app.jobs.snapshot().iter().filter(|j| j.status == "running" && j.kind == "download" && j.size > 0).filter_map(|j| j.item_id.map(|i| (i, j.size))).filter(|i| app.db.is_title(i.0)).collect();
    for (h, size) in crate::torrent::downloading_now(app).into_iter().map(|h| { let n = crate::torrent::size(app, &h); (h, n) }).filter(|x| x.1 > 1) {
        l.extend(app.db.items_with_url_prefix(&format!("torrent:{h}/")).iter().filter(|i| i.status == "downloading").enumerate().map(|(n, i)| (i.id, if n == 0 { size } else { 0 })));
    }
    l.retain(|i| !is_by_itself(app, i.0) && !NOW.lock().contains(&i.0) && TOLD.lock().insert(i.0));
    (l.iter().map(|i| i.0).collect(), l.iter().map(|i| i.1).sum())
}
/// Would what's downloading stop without Wi-Fi? (Not when you said "now" to something on mobile data.)
pub fn wants_wifi(app: &App) -> bool {
    let jobs = app.jobs.snapshot();
    if app.settings.read().wifi_only {
        return !(METERED.load(Ordering::Relaxed) && jobs.iter().any(|j| j.status == "running" && uses_data(j) || is_now(j) && j.status == "queued"));
    }
    // (or when nobody asked for any of it)
    let mut l = jobs.iter().filter(|j| matches!(j.status.as_str(), "running" | "queued") && (j.kind == "download" || j.kind == "gallery")).peekable();
    l.peek().is_some() && l.all(|j| uses_data(j) && j.item_id.is_some_and(|i| is_by_itself(app, i))) && !crate::torrent::unfinished(app)
}
/// Set by the phone app: the battery is nearly empty, and the phone isn't charging.
pub static LOW_BATTERY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn tired(app: &App) -> bool { LOW_BATTERY.load(Ordering::Relaxed) && app.settings.read().spare_battery }
const TIRED: &str = "waiting for the charger";
/// Set by the phone app: there's no internet at all. Downloads wait for it (forty chapters failed one after another).
pub static NO_NET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const NET: &str = "waiting for the internet";
/// The phone is nearly full: nothing new is started until there's room again.
static NO_ROOM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub const LOW: u64 = 150 << 20;
/// Looked at every few seconds.
fn look_for_room(app: &App, now: bool) {
    static AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    { let mut a = AT.lock(); if !now && a.is_some_and(|a| a.elapsed() < Duration::from_secs(4)) { return; } *a = Some(std::time::Instant::now()); }
    let dir = app.settings.read().media_dir.clone();
    // (the folder may not be there yet)
    let p = Path::new(&dir).ancestors().find(|p| p.exists()).map(|p| p.to_path_buf());
    NO_ROOM.store(p.and_then(|p| fs4::available_space(p).ok()).is_some_and(|f| f < LOW), Ordering::Relaxed);
}
/// The stage of a download that was stopped because Wi-Fi went away.
const WIFI: &str = "waiting for Wi-Fi";
/// Downloads that lost their connection, or whose site was too busy: tried again after a moment, three times.
static AGAIN: std::sync::LazyLock<Mutex<HashMap<u64, (u32, std::time::Instant)>>> = std::sync::LazyLock::new(Default::default);
fn too_soon(id: u64) -> bool { AGAIN.lock().get(&id).is_some_and(|a| a.1 > std::time::Instant::now()) }
/// Something that's probably over in a minute.
pub fn passing(e: &str) -> bool {
    let e = e.to_lowercase();
    ["error sending request", "connection", "dns error", "timed out", "timeout", "unreachable", "couldn't reach", "can't be reached", "temporary failure", "name resolution", "failed to resolve", "too many requests", "error decoding response body", "service unavailable", "bad gateway"].iter().any(|w| e.contains(w))
        || crate::re!(r"(?:\(|http error |status |error )(429|50[0-4]|52\d)\b").is_match(&e)
}
/// Books and chapters somebody opened to read before they were saved: those come first and don't wait for others or for
/// Wi-Fi, like a video you start.
static NOW: std::sync::LazyLock<Mutex<std::collections::HashSet<i64>>> = std::sync::LazyLock::new(Default::default);
pub fn wanted_now(item: i64) { NOW.lock().insert(item); }
pub fn is_now(j: &Job) -> bool { j.item_id.is_some_and(|i| NOW.lock().contains(&i)) }
pub fn uses_data(j: &Job) -> bool { (j.kind == "download" || j.kind == "gallery") && !is_now(j) }

// ---- "Movies and shows only at night" (Settings → Downloads): movies, episodes and torrents wait for the hours you
// chose, and then for Wi-Fi. Songs, books and chapters never wait for the night.
const NIGHT: &str = "waiting for the night";
/// The hour on this device's clock.
pub fn hour() -> u32 { crate::clock::here(crate::db::now()).hour as u32 }
fn within(from: u32, to: u32, h: u32) -> bool { if from == to { true } else if from < to { h >= from && h < to } else { h >= from || h < to } }
/// The hour from which big downloads may run, when they have to wait now.
pub fn night_wait(app: &App) -> Option<u32> {
    let s = app.settings.read();
    let (a, b) = (s.night_from % 24, s.night_to % 24);
    (s.night_only && (!within(a, b, hour()) || METERED.load(Ordering::Relaxed))).then_some(a)
}
const NO_NET_YET: &str = "Waiting for the internet";
pub const PHONE_FULL: &str = "Your phone is full. Goes on when there's room";
/// Those can't be started anyway, whatever you tap.
pub fn must_wait(words: &str) -> bool { matches!(words, NO_NET_YET | PHONE_FULL) }
/// What a download that hasn't started waits for, in words ("" = its turn).
pub fn waits_for(app: &App, j: &Job) -> String {
    if NO_NET.load(Ordering::Relaxed) && (j.kind == "download" || j.kind == "gallery") { return NO_NET_YET.into(); }
    if NO_ROOM.load(Ordering::Relaxed) && (j.kind == "download" || j.kind == "gallery") { return PHONE_FULL.into(); }
    if tired(app) && uses_data(j) { return "Battery is low. Waiting for the charger".into(); }
    if waits_wifi(app, j) { return "Waiting for Wi-Fi".into(); }
    match night_wait(app) { Some(h) if !is_now(j) && j.item_id.is_some_and(|i| app.db.is_title(i)) => night_words(app, h), _ => String::new() }
}
pub fn night_words(app: &App, from: u32) -> String {
    let to = app.settings.read().night_to % 24;
    if within(from, to, hour()) { "Waiting for Wi-Fi".into() } else { format!("Starts at {from:02}:00") }
}

#[derive(Default)]
pub struct Jobs {
    list: Mutex<Vec<Job>>,
    cancels: Mutex<HashMap<u64, oneshot::Sender<()>>>,
    /// At work, or still stopping: one that's resumed meanwhile waits until it's done with the file.
    going: Mutex<std::collections::HashSet<u64>>,
    next: AtomicU64,
    /// Something was added: no waiting for the next look.
    wake: tokio::sync::Notify,
}

impl Jobs {
    fn lock(&self) -> parking_lot::MutexGuard<'_, Vec<Job>> {
        self.list.lock()
    }

    pub fn add(&self, j: Job) -> u64 {
        self.add_with_status(j, "queued")
    }

    /// A job that runs its own task (bulk picking) instead of going through the download queue.
    pub fn add_running(&self, j: Job) -> u64 {
        self.add_with_status(j, "running")
    }

    fn add_with_status(&self, mut j: Job, status: &str) -> u64 {
        j.id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        j.created = now();
        j.status = status.into();
        let id = j.id;
        let mut l = self.lock();
        l.push(j);
        // What you stopped is kept for a minute (for "Undo"), and the 300 most recent finished ones as history.
        l.retain(|j| j.status != "cancelled" || now() - j.finished < 60);
        let finished = l.iter().filter(|j| j.finished > 0).count();
        if finished > 300 {
            let mut drop = finished - 300;
            l.retain(|j| if j.finished > 0 && drop > 0 { drop -= 1; false } else { true });
        }
        self.wake.notify_one();
        id
    }

    pub fn snapshot(&self) -> Vec<Job> {
        self.lock().clone()
    }

    pub fn get(&self, id: u64) -> Option<Job> {
        self.lock().iter().find(|j| j.id == id).cloned()
    }

    pub fn update(&self, id: u64, f: impl FnOnce(&mut Job)) {
        if let Some(j) = self.lock().iter_mut().find(|j| j.id == id) {
            f(j);
        }
    }

    pub fn active_for(&self, item: i64) -> bool {
        self.lock().iter().any(|j| j.item_id == Some(item) && (j.status == "queued" || j.status == "running"))
    }

    pub fn cancel(&self, id: u64) -> Option<i64> {
        let tx = self.cancels.lock().remove(&id);
        let mut item = None;
        self.update(id, |j| {
            item = j.item_id;
            if j.status == "queued" || j.status == "running" || j.status == "paused" {
                j.status = "cancelled".into();
                j.finished = now();
            }
        });
        if let Some(tx) = tx {
            let _ = tx.send(());
        }
        item
    }

    /// Pause: a waiting job just stays put; a running one is stopped and keeps its partial file,
    /// so resuming carries on where it left off.
    pub fn pause(&self, id: u64) -> bool {
        let mut was_running = false;
        let mut changed = false;
        self.update(id, |j| {
            if j.status == "queued" || j.status == "running" {
                was_running = j.status == "running";
                j.status = "paused".into();
                j.speed.clear();
                j.eta.clear();
                j.stage = "paused".into();
                changed = true;
            }
        });
        if was_running {
            if let Some(tx) = self.cancels.lock().remove(&id) { let _ = tx.send(()); }
        }
        changed
    }

    /// Wi-Fi is gone: running downloads stop (keeping what they have) and go back in the queue.
    fn hold_running(&self, which: impl Fn(&Job) -> bool, why: &str) {
        let ids: Vec<u64> = {
            let started = self.cancels.lock();
            self.lock().iter().filter(|j| j.status == "running" && which(j) && started.contains_key(&j.id)).map(|j| j.id).collect()
        };
        for id in ids {
            if self.pause(id) { self.update(id, |j| j.stage = why.into()); }
        }
    }

    pub fn resume(&self, id: u64) -> bool {
        let mut changed = false;
        self.update(id, |j| {
            if j.status == "paused" {
                j.status = "queued".into();
                j.stage.clear();
                changed = true;
            }
        });
        self.wake.notify_one();
        changed
    }

    pub fn ids_with(&self, status: &[&str]) -> Vec<u64> {
        self.lock().iter().filter(|j| status.contains(&j.status.as_str())).map(|j| j.id).collect()
    }

    /// Paused jobs are still waiting for you: an item with one shouldn't get a second job.
    pub fn paused_for(&self, item: i64) -> Option<u64> {
        self.lock().iter().find(|j| j.item_id == Some(item) && j.status == "paused").map(|j| j.id)
    }

    /// Forget a finished/failed job (used by Retry, which starts a fresh one).
    pub fn remove(&self, id: u64) {
        self.lock().retain(|j| j.id != id);
    }

    pub fn clear_finished(&self) {
        // (what failed stays until you've dealt with it: it has a button of its own)
        self.lock().retain(|j| j.finished == 0 || j.status == "error");
    }

    /// Finished jobs (done, failed, cancelled) as text, so they survive a restart.
    fn history_json(&self) -> String {
        let l = self.lock();
        let h: Vec<&Job> = l.iter().filter(|j| j.finished > 0 && ["done", "error", "cancelled"].contains(&j.status.as_str())).collect();
        serde_json::to_string(&h).unwrap_or_else(|_| "[]".into())
    }
}

/// Bring back the finished/failed list from last time, so failed downloads can still be retried.
/// Items that failed before this list was kept are added too.
pub fn restore(app: &App) {
    let mut old: Vec<Job> = app.db.kv("job_history").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let known: std::collections::HashSet<i64> = old.iter().filter_map(|j| j.item_id).collect();
    for it in app.db.failed_items() {
        if known.contains(&it.id) { continue; }
        let title = title_of(&it);
        old.push(Job { item_id: Some(it.id), kind: "download".into(), url: it.url.clone(), preset: it.preset.clone(), title, status: "error".into(),
            error: if it.error.is_empty() { "Download failed".into() } else { it.error.clone() }, created: it.added_at, finished: it.added_at.max(1), ..Default::default() });
    }
    old.sort_by_key(|j| j.finished);
    let mut l = app.jobs.lock();
    for mut j in old {
        // A failed item that has since been downloaded or queued again doesn't need its old error.
        if let Some(item) = j.item_id {
            match app.db.item(item) {
                None => continue,
                Some(it) if j.status == "error" && it.status != "error" => continue,
                _ => {}
            }
        }
        j.id = app.jobs.next.fetch_add(1, Ordering::SeqCst) + 1;
        j.speed.clear();
        j.eta.clear();
        l.push(j);
    }
}

/// Writes it down now (otherwise that's within two seconds).
pub fn write_history(app: &App) { app.db.set_kv("job_history", &app.jobs.history_json()); }
/// Keeps the saved history in step with the list (checked every couple of seconds).
pub async fn save_loop(app: App) {
    let mut last = String::new();
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let now = app.jobs.history_json();
        if now != last {
            app.db.set_kv("job_history", &now);
            last = now;
        }
    }
}

pub fn enqueue_download(app: &App, item_id: i64, preset: &str) -> Option<u64> { asked_for(app, item_id); enqueue(app, item_id, preset) }
/// Not asked for by anybody: a new episode, a new chapter. (Waits for Wi-Fi; no message when it's ready.)
pub fn enqueue_by_itself(app: &App, item_id: i64, preset: &str) -> Option<u64> {
    if app.jobs.active_for(item_id) { return None; }
    by_itself(app, item_id);
    let r = enqueue(app, item_id, preset);
    if r.is_some() { crate::card::quiet(item_id); }
    r
}
fn enqueue(app: &App, item_id: i64, preset: &str) -> Option<u64> {
    if let Some(p) = app.jobs.paused_for(item_id) {
        app.jobs.resume(p);
        app.db.set_status(item_id, "queued", None, "");
        return Some(p);
    }
    if app.jobs.active_for(item_id) {
        return None;
    }
    let it = app.db.item(item_id)?;
    if it.url.starts_with(crate::news::TORRENT) {
        // (first it has to be found out what's in it)
        app.db.set_status(item_id, "downloading", Some("torrent"), "");
        let (app, preset) = (app.clone(), preset.to_string());
        tokio::spawn(async move {
            match crate::lists::real(&app, it).await {
                Ok(i) => { if i.id != item_id { app.db.set_status(item_id, "remote", None, ""); } app.db.set_status(i.id, "remote", None, ""); let own = is_by_itself(&app, item_id); if own { by_itself(&app, i.id); } enqueue(&app, i.id, &preset); }
                Err(e) => app.db.set_status(item_id, "error", None, &crate::words::once(&e.to_string())),
            }
        });
        return Some(0);
    }
    if it.url.starts_with("torrent:") {
        // The torrent engine does it itself.
        return crate::torrent::fetch(app, &it).then_some(0);
    }
    if it.status == "done" && Path::new(&it.file).exists() {
        return None;
    }
    // (a chapter or a book has its own way of coming in, whoever asks for it)
    let reading = matches!(it.section.as_str(), "manga" | "comic" | "book" | "novel" | "audiobook") && !it.preset.is_empty();
    let preset = if !preset.is_empty() { preset.to_string() } else if reading { it.preset.clone() } else { app.settings().default_preset };
    app.db.set_status(item_id, "queued", Some(&preset), "");
    let title = title_of(&it);
    Some(app.jobs.add(Job {
        item_id: Some(item_id), kind: "download".into(), url: it.url, preset, title, ..Default::default()
    }))
}

/// These are being removed: what's still coming in for them stops. (Those went on, and left files that belonged to nothing.)
pub fn stop_for(app: &App, items: &[i64]) {
    let l: std::collections::HashSet<i64> = items.iter().copied().collect();
    for j in app.jobs.snapshot().iter().filter(|j| j.finished == 0 && j.kind != "export" && j.item_id.is_some_and(|i| l.contains(&i))) { app.jobs.cancel(j.id); }
}
/// It's in the library: the file is there to stay. (Not when it was removed in the meantime.)
pub fn settled(app: &App, item: i64, file: &Path) -> Result<()> {
    crate::fetch::clean(app, item);
    if app.db.item(item).is_some() { return Ok(()); }
    let _ = if file.is_dir() { std::fs::remove_dir_all(file) } else { std::fs::remove_file(file) };
    bail!("It was taken out of your library")
}

pub fn enqueue_gallery(app: &App, url: &str) -> u64 {
    app.jobs.add(Job { kind: "gallery".into(), url: url.into(), title: url.into(), ..Default::default() })
}

/// Re-queue anything that was queued or downloading when the app last closed, or when it was removed and that's undone.
pub fn resume(app: &App) {
    let mut l = vec![];
    let there: std::collections::HashSet<i64> = app.jobs.snapshot().iter().filter(|j| j.finished == 0).filter_map(|j| j.item_id).collect();
    for it in app.db.pending().into_iter().filter(|i| !i.url.starts_with("torrent:") && !there.contains(&i.id)) {
        // (something from a feed with torrents, that was still being looked up)
        if it.url.starts_with(crate::news::TORRENT) { app.db.set_status(it.id, "remote", None, ""); enqueue(app, it.id, ""); continue; }
        // (as they were in the list: nothing to look up or to write for each of a thousand chapters)
        if it.status == "downloading" { app.db.set_status(it.id, "queued", None, ""); }
        let preset = if it.preset.is_empty() { app.settings().default_preset } else { it.preset.clone() };
        let paused = it.status == "paused";
        l.push(Job { item_id: Some(it.id), kind: "download".into(), url: it.url.clone(), preset, title: title_of(&it), status: if paused { "paused" } else { "queued" }.into(), stage: if paused { "paused".into() } else { String::new() }, created: now(), ..Default::default() });
    }
    let mut all = app.jobs.lock();
    for mut j in l { j.id = app.jobs.next.fetch_add(1, Ordering::SeqCst) + 1; all.push(j); }
    drop(all);
    app.jobs.wake.notify_one();
}
/// Manga chapters say which manga they're from ("Chapter 12" alone isn't much help).
fn title_of(it: &crate::db::Item) -> String { if it.section == "manga" && !it.source_title.is_empty() && !it.title.contains(&it.source_title) { format!("{} · {}", it.source_title, it.title) } else { it.title.clone() } }

/// What may be at work at the same time: so many downloads as you chose, and next to them one song, chapter or podcast (so a
/// song doesn't wait for twenty films), and one conversion (that takes minutes, and no internet).
#[derive(Default)]
struct Lanes { limit: usize, all: usize, small: usize, made: usize }
impl Lanes {
    fn small(j: &Job) -> bool { j.kind == "download" && (j.preset == "msrc" || j.preset == "audio" || j.preset.starts_with("music-") || j.preset.starts_with("webnovel")) }
    fn count(&mut self, j: &Job) { if j.kind == "export" { self.made += 1; } else { self.all += 1; if Self::small(j) { self.small += 1; } } }
    fn room(&self, j: &Job) -> bool { if j.kind == "export" { self.made == 0 } else { self.all < self.limit || self.limit > 1 && self.small == 0 && Self::small(j) } }
    fn full(&self) -> bool { self.made > 0 && self.all >= self.limit && (self.small > 0 || self.limit < 2) }
}

pub async fn dispatcher(app: App) {
    loop {
        let _ = tokio::time::timeout(Duration::from_millis(600), app.jobs.wake.notified()).await;
        let limit = app.settings().concurrency.clamp(1, 8) as usize;
        let none = NO_NET.load(Ordering::Relaxed);
        if none { app.jobs.hold_running(|j| j.kind == "download" || j.kind == "gallery", NET); }
        look_for_room(&app, false);
        // (removed some other way: a site that took a chapter down, a list that was tidied)
        for j in app.jobs.snapshot().iter().filter(|j| j.status == "running" && j.kind == "download") { if j.item_id.is_some_and(|i| !app.db.has_item(i)) { app.jobs.cancel(j.id); } }
        let full = NO_ROOM.load(Ordering::Relaxed);
        let not_yet = |j: &Job| (none || full) && (j.kind == "download" || j.kind == "gallery") || too_soon(j.id);
        if METERED.load(Ordering::Relaxed) { app.jobs.hold_running(|j| waits_wifi(&app, j), WIFI); }
        let tired = tired(&app);
        if tired { app.jobs.hold_running(uses_data, TIRED); }
        let night: std::collections::HashSet<i64> = if night_wait(&app).is_some() { app.db.titles_going() } else { Default::default() };
        let big = |j: &Job| j.item_id.is_some_and(|i| night.contains(&i)) && !is_now(j);
        if !night.is_empty() { app.jobs.hold_running(big, NIGHT); }
        let start: Vec<u64> = {
            let mut l = app.jobs.lock();
            let mut going = app.jobs.going.lock();
            let mut ids = vec![];
            // (one that was stopped is still putting its things away: the same film again waits for that)
            let mut at: std::collections::HashSet<i64> = l.iter().filter(|j| going.contains(&j.id)).filter_map(|j| j.item_id).collect();
            let free = |at: &std::collections::HashSet<i64>, j: &Job| !going.contains(&j.id) && j.item_id.is_none_or(|i| !at.contains(&i));
            for j in l.iter_mut().filter(|j| j.status == "queued" && is_now(j) && !not_yet(j)) { if !free(&at, j) { continue; } at.extend(j.item_id); j.status = "running".into(); ids.push(j.id); }
            let mut lanes = Lanes { limit, ..Default::default() };
            for j in l.iter().filter(|j| j.status == "running" && !is_now(j)) { lanes.count(j); }
            for j in l.iter_mut().filter(|j| j.status == "queued" && !waits_wifi(&app, j) && !(tired && uses_data(j)) && !big(j) && !not_yet(j)) {
                if lanes.full() { break; }
                if lanes.room(j) && free(&at, j) {
                    at.extend(j.item_id);
                    lanes.count(j);
                    j.status = "running".into();
                    ids.push(j.id);
                }
            }
            going.extend(&ids);
            ids
        };
        for id in start {
            let app = app.clone();
            tokio::spawn(async move {
                // (whatever happens in there, it's never "at work" for ever)
                let _ = tokio::spawn(run(app.clone(), id)).await;
                app.jobs.going.lock().remove(&id);
                app.jobs.wake.notify_one(); // the next one
            });
        }
    }
}

fn item_direct(app: &App, job: &Job) -> Value { job.item_id.and_then(|i| crate::addons::direct(app, i)).unwrap_or(Value::Null) }

async fn run(app: App, id: u64) {
    let Some(job) = app.jobs.get(id) else { return };
    app.jobs.update(id, |j| { j.progress = 0.0; j.stage.clear(); }); // a resumed job reports afresh
    let (tx, rx) = oneshot::channel();
    app.jobs.cancels.lock().insert(id, tx);
    // Paused or cancelled in the moment before this.
    if app.jobs.get(id).is_none_or(|j| j.status != "running") { app.jobs.cancels.lock().remove(&id); return; }
    let res = match job.kind.as_str() {
        "gallery" => run_gallery(&app, &job, rx).await,
        "export" if job.preset == crate::eyes::TAG => crate::eyes::run(&app, job.id, rx).await,
        "export" => crate::export::run(&app, &job, rx).await,
        _ => run_download(&app, &job, rx).await,
    };
    app.jobs.cancels.lock().remove(&id);
    if res.is_ok() { AGAIN.lock().remove(&id); }
    if let Some(i) = job.item_id { NOW.lock().remove(&i); }
    // Paused and resumed again while it was still stopping: it's in the queue, and goes on from there.
    if app.jobs.get(id).is_some_and(|j| j.status == "queued") { return; }
    // (paused just when it was ready: then it's ready)
    if res.is_ok() { app.jobs.update(id, |j| if j.status == "paused" { j.status = "running".into(); }); }
    let paused = app.jobs.get(id).is_some_and(|j| j.status == "paused");
    if paused && app.jobs.get(id).is_some_and(|j| j.stage == WIFI || j.stage == TIRED || j.stage == NIGHT || j.stage == NET) {
        if let Some(item) = job.item_id {
            if app.db.item(item).is_some_and(|i| i.status != "done") { app.db.set_status(item, "queued", None, ""); }
        }
        app.jobs.resume(id); // back in the queue, which starts again on Wi-Fi
        return;
    }
    if paused {
        if let Some(item) = job.item_id {
            if app.db.item(item).is_some_and(|i| i.status != "done") { app.db.set_status(item, "paused", None, ""); }
        }
        return;
    }
    let cancelled = app.jobs.get(id).is_some_and(|j| j.status == "cancelled");
    match res {
        Ok(()) if !cancelled => {
            app.jobs.update(id, |j| {
            j.status = "done".into();
            j.progress = 100.0;
            j.finished = now();
            j.speed.clear();
            j.eta.clear();
        });
            crate::card::ended(&job.title, job.item_id, job.kind == "export", None);
        }
        // Stopped just when it was ready: you didn't want it, so it goes. (Unless you asked for it again meanwhile.)
        Ok(()) => if let Some(it) = job.item_id.filter(|i| job.kind == "download" && !app.jobs.active_for(*i) && app.jobs.paused_for(*i).is_none()).and_then(|i| app.db.item(i)).filter(|i| i.status == "done") {
            if !it.url.starts_with("file:") {
                let subs = it.subs.as_array().into_iter().flatten().filter_map(|s| s["path"].as_str());
                for f in subs.chain([it.file.as_str()]).map(Path::new) { let _ = if f.is_dir() { std::fs::remove_dir_all(f) } else { std::fs::remove_file(f) }; }
                app.db.clear_file(it.id);
            }
        },
        Err(e) if !cancelled && passing(&format!("{e:#}")) && {
            let mut a = AGAIN.lock();
            let n = a.get(&id).map_or(0, |a| a.0);
            // (without internet it doesn't count: then it waits as long as it takes)
            let more = n < 3 || NO_NET.load(Ordering::Relaxed);
            if more { a.insert(id, (n + 1, std::time::Instant::now() + Duration::from_secs(*[5, 20, 60].get(n as usize).unwrap_or(&60)))); } else { a.remove(&id); }
            more
        } => {
            app.jobs.update(id, |j| { j.status = "queued".into(); j.stage = "The connection was lost, trying again".into(); j.speed.clear(); j.eta.clear(); });
            if let Some(item) = job.item_id { app.db.set_status(item, "queued", None, ""); }
        }
        // Nearly nothing left on the phone: all of them wait, and don't fail one after another. (One film that is too big for
        // what's left does fail.)
        Err(e) if !cancelled && e.to_string() == crate::fetch::FULL && { look_for_room(&app, true); NO_ROOM.load(Ordering::Relaxed) } => {
            app.jobs.update(id, |j| { j.status = "queued".into(); j.stage.clear(); j.speed.clear(); j.eta.clear(); });
            if let Some(item) = job.item_id { app.db.set_status(item, "queued", None, ""); }
        }
        Err(e) => {
            let mut msg = crate::words::clear(&crate::ytdlp::friendly(&e.to_string()));
            if msg.starts_with("The site gave something else") { msg += "; if it keeps failing, Settings → Advanced → yt-dlp → Update often fixes it"; }
            if let Some(item) = job.item_id {
                if cancelled {
                    // (asked for again meanwhile: that one starts afresh when this is out of the way)
                    crate::fetch::clean(&app, item);
                    if !app.jobs.active_for(item) && app.jobs.paused_for(item).is_none() { app.db.set_status(item, "remote", None, ""); }
                } else {
                    app.db.set_status(item, "error", None, &msg);
                }
            }
            if !cancelled {
                crate::card::ended(&job.title, job.item_id, job.kind == "export", Some(&msg));
                app.jobs.update(id, |j| {
                    j.status = "error".into();
                    j.error = msg;
                    j.finished = now();
                });
            }
        }
    }
}

/// For other modules: run a tool with progress lines and cancel support.
pub async fn run_tool_pub(c: tokio::process::Command, cancel: oneshot::Receiver<()>, on_line: impl FnMut(&str)) -> Result<(bool, Vec<String>)> {
    run_tool(c, cancel, on_line).await
}

/// What a tool says, line by line. (As raw bytes: tools on Windows often use the console's own letters, and one odd character
/// must not end it and hide the real error.)
async fn lines_of(from: impl tokio::io::AsyncRead + Unpin, is_err: bool, to: tokio::sync::mpsc::UnboundedSender<(bool, String)>) {
    let mut r = BufReader::new(from);
    let mut buf = Vec::new();
    while r.read_until(b'\n', &mut buf).await.is_ok_and(|n| n > 0) {
        let _ = to.send((is_err, String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string()));
        buf.clear();
    }
}

/// Spawn a tool, feed every output line to `on_line`, and stop early if cancelled.
async fn run_tool(mut c: tokio::process::Command, mut cancel: oneshot::Receiver<()>, mut on_line: impl FnMut(&str)) -> Result<(bool, Vec<String>)> {
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    c.process_group(0);
    let mut child = c.spawn().map_err(|e| anyhow!("Could not start the download tool: {e}"))?;
    let (ltx, mut lrx) = tokio::sync::mpsc::unbounded_channel::<(bool, String)>();
    if let Some(out) = child.stdout.take() { tokio::spawn(lines_of(out, false, ltx.clone())); }
    if let Some(err) = child.stderr.take() { tokio::spawn(lines_of(err, true, ltx.clone())); }
    drop(ltx);
    let mut errors = vec![];
    let mut tail = String::new();
    let status = loop {
        tokio::select! {
            line = lrx.recv() => match line {
                Some((is_err, l)) => {
                    if is_err && l.contains("ERROR") { errors.push(l.replace("ERROR: ", "")); }
                    else if is_err && !l.trim().is_empty() && !l.starts_with("WARNING") { tail = l.trim().to_string(); }
                    on_line(&l);
                }
                None => break child.wait().await?,
            },
            _ = &mut cancel => {
                crate::tools::kill_tree(&mut child).await;
                bail!("Cancelled");
            }
        }
    };
    if errors.is_empty() && !status.success() && !tail.is_empty() { errors.push(tail.chars().take(300).collect()); }
    Ok((status.success(), errors))
}

async fn run_download(app: &App, job: &Job, cancel: oneshot::Receiver<()>) -> Result<()> {
    let item_id = job.item_id.ok_or_else(|| anyhow!("missing item"))?;
    let item = app.db.item(item_id).ok_or_else(|| anyhow!("It was taken out of your library"))?;
    // Books, comics, web novels and audiobook files have their own downloaders.
    if ["file", "gallery", "webnovel", "webnovel-chain", "msrc"].contains(&job.preset.as_str()) {
        return crate::books::download(app, job, cancel).await;
    }
    // (stopped at the very end and wanted after all: it's there)
    if item.status == "done" && Path::new(&item.file).exists() { return Ok(()); }
    let s = app.settings();
    let preset = s.preset(&job.preset);
    app.db.set_status(item_id, "downloading", None, "");

    let music = item.section == "music";
    let group = if item.source_title.is_empty() { item.uploader.clone() } else { item.source_title.clone() };
    let outdir = if music {
        PathBuf::from(&s.media_dir).join("Music").join(safe_name(if item.album.is_empty() { &group } else { &item.album }))
    } else {
        PathBuf::from(&s.media_dir).join(safe_name(&group))
    };
    // Music: tidy "01 Artist - Title.mp3" names, with artist/album/track written into the file's tags.
    let tmpl_escape = |x: &str| x.replace('%', "%%");
    // "@value:@(?P<field>.+)" sets a field to an exact value (a bare word would be read as a field name).
    let meta_lit = |x: &str| x.replace(['\\', '\n', '\r'], " ").replace(':', "\\:").replace('%', "%%");
    let music_name = {
        let t = item.track.map(|n| format!("{n:02} ")).unwrap_or_default();
        let artist = if item.artist.is_empty() { String::new() } else { format!("{} - ", item.artist) };
        tmpl_escape(&safe_name(&format!("{t}{artist}{}", item.title)))
    };
    std::fs::create_dir_all(&outdir).ok();
    let direct = item_direct(app, job);
    let done = |file: PathBuf| async move {
        if let Err(msg) = crate::protect::check_file(app, &file, false).await { crate::fetch::clean(app, item_id); bail!("{msg}"); }
        app.db.set_done(item_id, &file.to_string_lossy(), &find_subs(&file), preset.audio);
        settled(app, item_id, &file)?;
        if !preset.audio { crate::subs::after_download(app, item_id); }
        Ok(())
    };

    // Lumen gets it itself: that starts in a second. yt-dlp is there for the rest.
    let mut cancel = cancel;
    let tidy = if music { Some(music_name.replace("%%", "%")) } else { None };
    let own = tokio::select! {
        r = crate::fetch::run(app, job, &item, &preset, crate::fetch::Place { dir: &outdir, name: tidy }, &direct) => r,
        _ = &mut cancel => bail!("Cancelled"),
    };
    match own {
        Ok(Some(file)) => return done(file).await,
        Ok(None) => {}
        Err(e) if crate::fetch::is_final(&e.to_string()) => return Err(e),
        Err(e) => eprintln!("  download {}: {e:#}. Now with yt-dlp", item.id),
    }
    app.jobs.update(job.id, |j| { j.stage = "getting ready".into(); j.progress = 0.0; (j.speed, j.eta) = Default::default(); });

    // Spotify tracks are matched on YouTube Music (like spotDL does).
    let (target, first_only) = match item.url.strip_prefix("spotify:") {
        Some(rest) => {
            let q = rest.split_once('|').map(|x| x.1).unwrap_or(rest);
            (format!("https://music.youtube.com/search?q={}#songs", urlenc(q)), true)
        }
        None => (item.url.clone(), false),
    };
    let path_file = app.data.join("tmp").join(format!("job-{}.path", job.id));
    std::fs::create_dir_all(path_file.parent().unwrap()).ok();
    let _ = std::fs::remove_file(&path_file);
    let started = std::time::SystemTime::now() - Duration::from_secs(5);
    let build = |subs: bool, small: bool| {
        let mut a: Vec<String> = [
            "--ignore-config", "--newline", "--no-colors", "--no-playlist", "--windows-filenames", "--no-mtime",
            "--no-simulate", "--progress", "--continue",
            "--progress-template", "download:LUMENPROG %(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s",
            "--print", "after_move:LUMENFILE %(filepath)s",
        ].iter().map(|x| x.to_string()).collect();
        // The console can mangle accented names on Windows; this file is always UTF-8.
        a.extend(["--print-to-file".into(), "after_move:filepath".into(), path_file.to_string_lossy().to_string()]);
        a.push("-o".into());
        a.push(if music { format!("{music_name}.%(ext)s") } else { "%(title).120B [%(id)s].%(ext)s".into() });
        if first_only {
            a.extend(["-I".into(), "1".into()]);
        }
        if music {
            for (val, field) in [(&item.artist, "artist"), (&item.album, "album"), (&item.title, "title")] {
                if !val.is_empty() { a.extend(["--parse-metadata".into(), format!("@{}:@(?P<{field}>.+)", meta_lit(val))]); }
            }
            if let Some(n) = item.track { a.extend(["--parse-metadata".into(), format!("@{n}:@(?P<track_number>.+)")]); }
        }
        a.push("-P".into());
        a.push(outdir.to_string_lossy().into());
        // (unfinished pieces stay with Lumen's own, and go when you stop it: they were left between your videos)
        let desk = crate::fetch::desk(app, item_id);
        if std::fs::create_dir_all(&desk).is_ok() { a.extend(["-P".into(), format!("temp:{}", desk.to_string_lossy())]); }
        if let Some(ff) = &app.tools.ffmpeg_dir {
            a.push("--ffmpeg-location".into());
            a.push(ff.to_string_lossy().into());
        }
        a.extend(split_args(&preset.args));
        if subs && s.subtitles && !preset.audio {
            a.extend(["--write-subs", "--write-auto-subs", "--sub-langs", &s.sub_langs, "--convert-subs", "vtt"].map(String::from));
        }
        if s.sponsorblock && !music && !s.sb_categories.trim().is_empty() && app.tools.ffmpeg_dir.is_some() {
            a.extend(["--sponsorblock-remove".to_string(), s.sb_categories.trim().to_string()]);
        }
        if s.embed_meta {
            a.extend(["--embed-metadata", "--embed-chapters"].map(String::from));
        }
        if !s.rate_limit.trim().is_empty() {
            a.extend(["-r".to_string(), s.rate_limit.trim().to_string()]);
        } else {
            // A film that comes as a list of small pieces (m3u8): several at the same time, as with a file (lines.rs).
            let n = match crate::lines::chosen(app) { 0 => 8, n => n };
            if n > 1 { a.extend(["--concurrent-fragments".to_string(), n.to_string()]); }
        }
        for (k, v) in direct["headers"].as_object().into_iter().flatten() { if let Some(v) = v.as_str() { a.extend(["--add-header".to_string(), format!("{k}:{v}")]); } }
        if small { a.extend(["--extractor-args".to_string(), "youtube:player_client=android".to_string()]); }
        a.push("--".into());
        a.push(target.clone());
        a
    };

    let id = job.id;
    let mut attempt_subs = true;
    // YouTube refused the good versions on this connection: take the one small file it still gives (360p).
    let mut small = false;
    let mut cancel = Some(cancel);
    loop {
        let mut c = app.ytdlp();
        c.args(build(attempt_subs, small));
        let mut file: Option<String> = None;
        let mut parts = 0u32;
        let (ok, errors) = run_tool(c, cancel.take().unwrap(), |l| {
            if let Some(rest) = l.strip_prefix("LUMENPROG ") {
                let mut it = rest.split('|');
                let pct = it.next().unwrap_or("").trim().trim_end_matches('%').trim().parse::<f32>().unwrap_or(0.0);
                let speed = crate::measure::speed_of(it.next().unwrap_or(""));
                let eta = it.next().unwrap_or("").trim().to_string();
                if pct < 1.0 && parts == 0 { parts = 1; }
                app.jobs.update(id, |j| {
                    if pct + 5.0 < j.progress { parts += 1; }
                    j.progress = pct;
                    j.speed = speed;
                    j.eta = eta;
                    j.stage = if small { "downloading (360p)".into() } else if parts > 1 { format!("part {parts}") } else { "downloading".into() };
                });
            } else if let Some(f) = l.strip_prefix("LUMENFILE ") {
                file = Some(f.trim().to_string());
            } else if l.contains("[Merger]") || l.contains("[ExtractAudio]") || l.contains("[ModifyChapters]") || l.contains("[SponsorBlock]") {
                app.jobs.update(id, |j| { j.stage = "processing".into(); j.progress = 100.0; });
            }
        }).await?;

        if ok {
            let from_file = std::fs::read_to_string(&path_file).ok()
                .and_then(|t| t.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(String::from));
            let _ = std::fs::remove_file(&path_file);
            let file = from_file.filter(|f| Path::new(f).exists())
                .or(file.filter(|f| Path::new(f).exists()))
                .or_else(|| newest_media_in(&outdir, started))
                .or_else(|| if music { named_in(&outdir, &music_name.replace("%%", "%")) } else { None })
                .ok_or_else(|| anyhow!("Downloaded, but couldn't find the file in {}", outdir.display()))?;
            return done(PathBuf::from(file)).await;
        }
        let msg = errors.last().cloned().unwrap_or_else(|| "Download failed".into());
        // Subtitle hiccups (often rate limits) shouldn't cost you the video: retry once without them.
        if attempt_subs && s.subtitles && msg.to_lowercase().contains("subtitle") {
            attempt_subs = false;
            let (tx, rx) = oneshot::channel();
            app.jobs.cancels.lock().insert(id, tx);
            cancel = Some(rx);
            continue;
        }
        if !small && crate::yt::is_robot(&msg) {
            small = true;
            app.jobs.update(id, |j| { j.stage = "YouTube only gives 360p here".into(); j.progress = 0.0; });
            let (tx, rx) = oneshot::channel();
            app.jobs.cancels.lock().insert(id, tx);
            cancel = Some(rx);
            continue;
        }
        bail!("{}", msg.chars().take(400).collect::<String>());
    }
}

fn find_subs(file: &Path) -> Value {
    let (Some(dir), Some(stem)) = (file.parent(), file.file_stem().map(|s| s.to_string_lossy().to_string())) else {
        return json!([]);
    };
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with(&format!("{stem}.")) && name.ends_with(".vtt") {
                let lang = name.get(stem.len() + 1..name.len() - 4).filter(|l| !l.is_empty()).unwrap_or("Subtitles").to_string(); // "Film.vtt" has none
                out.push(json!({ "lang": lang, "path": e.path().to_string_lossy() }));
            }
        }
    }
    out.sort_by_key(|v| v["lang"].as_str().map(|l| (l.contains("orig") || l.len() > 5, l.to_string())));
    Value::Array(out)
}

async fn run_gallery(app: &App, job: &Job, cancel: oneshot::Receiver<()>) -> Result<()> {
    let s = app.settings();
    let dest = PathBuf::from(&s.media_dir).join("Gallery");
    std::fs::create_dir_all(&dest).ok();
    let mut c = app.tools.gallerydl_cmd();
    c.arg("-d").arg(&dest);
    if let Some(ff) = &app.tools.ffmpeg_dir {
        c.arg("-o").arg(format!("downloader.ytdl.cmdline-args=[\"--ffmpeg-location\",{:?}]", ff.to_string_lossy()));
    }
    c.arg("--").arg(&job.url);
    let id = job.id;
    let mut count = 0;
    let (ok, errors) = run_tool(c, cancel, |l| {
        let t = l.trim();
        if !t.is_empty() && !t.starts_with('[') && (t.contains('/') || t.contains('\\')) {
            count += 1;
            app.jobs.update(id, |j| { j.stage = format!("{count} files saved"); j.progress = 50.0; });
        }
    }).await?;
    if !ok && count == 0 {
        bail!("{}", errors.last().cloned().unwrap_or_else(|| "gallery-dl failed".into()));
    }
    if crate::protect::check_file(app, &dest, false).await.is_err() {
        bail!("A threat was found in the gallery folder and was quarantined. See Torrents → Protection log");
    }
    app.jobs.update(id, |j| j.stage = format!("{count} files saved to {}", dest.display()));
    Ok(())
}

/// In the place of a percentage: nothing is moving, so the phone can sleep.
pub const WAITS: i32 = -2;

/// Does something big wait for the night? Then the phone wakes Lumen up at that hour.
pub fn night_plans(app: &App) -> Option<u32> {
    let s = app.settings.read().clone();
    if !s.night_only { return None; }
    let going = app.db.titles_going();
    let some = app.jobs.snapshot().iter().any(|j| matches!(j.status.as_str(), "queued" | "running") && j.item_id.is_some_and(|i| going.contains(&i))) || crate::torrent::unfinished(app);
    some.then_some(s.night_from % 24)
}

/// "Delete what I've watched" (or read): downloads of videos and podcasts, and of chapters, go so many days after you watched
/// or read them. (Watched before it was here: then the clock was wrong, and it counts from the day it came.) Never your own files, never what you're still in the middle of, never a bookmarked chapter. Returns how many went and how much room that made.
pub fn tidy_watched(app: &App) -> (usize, u64) {
    let (seen, read) = { let s = app.settings(); (s.delete_watched_days as i64, s.delete_read_days as i64) };
    if seen == 0 && read == 0 { return (0, 0); }
    let (mut n, mut bytes) = (0, 0);
    for it in app.db.downloaded_items() {
        let chapter = matches!(it.section.as_str(), "manga" | "novel");
        let days = if chapter { read } else if matches!(it.section.as_str(), "" | "yt" | "audiobook") { seen } else { 0 };
        if days == 0 || chapter && app.db.is_bookmarked(it.id) || !it.watched || it.last_played == 0 || now() - it.last_played.max(it.added_at) < days * 86_400 || !crate::export::owned(app, &it) { continue; }
        bytes += std::fs::metadata(&it.file).map(|m| m.len()).unwrap_or(0);
        crate::api::remove_files_pub(app, &it);
        app.db.clear_file(it.id);
        n += 1;
    }
    if n > 0 {
        println!("  {n} watched or read downloads deleted ({})", crate::measure::size(bytes));
        app.db.set_kv("tidied", &serde_json::json!({ "at": now(), "n": n, "bytes": bytes }).to_string());
    }
    (n, bytes)
}
/// What was only watched from torrents: looked at every ten minutes, because a phone can fill up quickly.
pub async fn streamed_loop(app: App) {
    loop { tokio::time::sleep(Duration::from_secs(600)).await; if crate::clock::sure() { crate::torrent::tidy_streamed(&app).await; } }
}
pub async fn tidy_loop(app: App) {
    tokio::time::sleep(Duration::from_secs(120)).await;
    loop {
        // (a phone whose clock is a year ahead would delete all of it)
        if !crate::clock::sure() { tokio::time::sleep(Duration::from_secs(600)).await; continue; }
        let a = app.clone();
        let _ = tokio::task::spawn_blocking(move || tidy_watched(&a)).await;
        tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
    }
}

/// Every few minutes, check followed sources that are due and pull in new uploads/episodes.
pub async fn follow_loop(app: App) {
    tokio::time::sleep(Duration::from_secs(20)).await;
    loop {
        crate::news::check(&app, Default::default(), false).await;
        crate::news::flush(&app);
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}

pub async fn check_source(app: &App, source_id: i64, how: crate::news::How) -> Result<usize> {
    let src = app.db.source(source_id).ok_or_else(|| anyhow!("unknown source"))?;
    if src.url.starts_with("lumen:") {
        return Ok(0);
    }
    // YouTube channels and playlists: their public feed (one small request, no yt-dlp).
    // yt-dlp only starts if something new is to be downloaded.
    // Podcast feeds are read here too. Only other sites need yt-dlp, and those wait until Lumen is open.
    let mark = format!("feed:{source_id}");
    let mut seen = None;
    let entries: Vec<(crate::db::Entry, i64)> = if src.url.contains("youtube.com/") || src.url.contains("youtu.be/") {
        let r = youtube_entries(app, source_id, &src.url).await;
        app.db.touch_source(source_id);
        r?.into_iter().map(|e| { let ts = e.idx; (e, ts) }).collect()
    } else {
        app.db.touch_source(source_id);
        // (only for the same address, and when its episodes are really here: a number can come back for another feed)
        let had = app.db.kv(&mark).filter(|_| src.total > 0).and_then(|m| m.strip_prefix(&format!("{}\n", src.url)).map(String::from)).unwrap_or_default();
        match feed(app, &src.url, &had).await? {
            Feed::Same => return Ok(0),
            Feed::Is(_, mut feed, now) => {
                seen = Some(now);
                // The newest goes before the ones that are already there (a feed's first episode is number 1).
                let old = app.db.items(&crate::db::ItemQuery { source: Some(source_id), section: Some("*".into()), limit: Some(100_000), ..Default::default() }).unwrap_or_default();
                crate::news::only_new(app, source_id, &old, &mut feed);
                let first = old.iter().map(|i| i.idx).min().unwrap_or(1);
                let n = feed.len() as i64;
                for (i, e) in feed.iter_mut().enumerate() { e.idx = first - n + i as i64; }
                feed.into_iter().map(|e| { let ts = e.date; (e, ts) }).collect()
            }
            Feed::Not if how.light => return Ok(0),
            Feed::Not => crate::links::probe(app, &src.url, Some(30)).await?.entries.into_iter().map(|e| (e, 0)).collect(),
        }
    };
    let mut new_ids = vec![];
    let mut news = vec![];
    for (e, ts) in entries.iter().filter(|(e, _)| !app.db.has_url(&e.url)) {
        if let Ok((id, true)) = app.db.insert_item(source_id, e) {
            new_ids.push((id, e.audio));
            if src.last_checked > 0 || src.total > 0 { news.push((id, e, *ts)); }
        }
    }
    // (feeds have the newest on top; told in the order they came out)
    for (id, e, ts) in news.into_iter().rev() { crate::news::from_source(app, &src, id, e, ts, how); }
    let n = new_ids.len();
    let most = if app.settings().follow_download { src.auto_max.max(0) as usize } else { 0 };
    for (id, audio) in new_ids.into_iter().take(most) {
        let preset = if !src.preset.is_empty() { src.preset.clone() } else if audio { "audio".into() } else { String::new() };
        enqueue_by_itself(app, id, &preset); // (you're told about the new episode)
    }
    if let Some(m) = seen { app.db.set_kv(&mark, &format!("{}\n{m}", src.url)); }
    Ok(n)
}

/// The episodes of a podcast feed, newest first. None = the address isn't a feed.
pub async fn podcast(app: &App, url: &str) -> Result<Option<(crate::news::Head, Vec<crate::db::Entry>)>> {
    Ok(match feed(app, url, "").await? { Feed::Is(head, v, _) => Some((head, v)), _ => None })
}
enum Feed { Same, Not, Is(crate::news::Head, Vec<crate::db::Entry>, String) }
/// `had`: how the server marked what Lumen saw last time. When nothing changed since, it only says so: a feed can be 5 MB, and
/// is looked at four times a day.
async fn feed(app: &App, url: &str, had: &str) -> Result<Feed> {
    let mut q = app.http.get(url).header("accept", "application/rss+xml, application/xml, text/xml, */*;q=0.5").timeout(Duration::from_secs(60));
    if let Some((tag, date)) = had.split_once('\n') {
        if !tag.is_empty() { q = q.header("If-None-Match", tag); }
        if !date.is_empty() { q = q.header("If-Modified-Since", date); }
    }
    let r = q.send().await?;
    let code = r.status().as_u16();
    if code == 304 { return Ok(Feed::Same); }
    // (it has a bad moment: that says nothing about what it is)
    if code == 429 || code >= 500 { bail!("{} has a problem right now (error {code})", r.url().host_str().unwrap_or("The site")); }
    if !r.status().is_success() { return Ok(Feed::Not); }
    if r.content_length().is_some_and(|n| n > 40 << 20) { return Ok(Feed::Not); }
    let h = |k: &str| r.headers().get(k).and_then(|t| t.to_str().ok()).unwrap_or("").to_string();
    let (kind, mark) = (h("content-type").to_lowercase(), format!("{}\n{}", h("etag"), h("last-modified")));
    if kind.contains("html") || ["audio", "video", "image", "application/octet", "application/zip", "application/pdf"].iter().any(|k| kind.starts_with(k)) { return Ok(Feed::Not); }
    let text = crate::again::UpTo::text_up_to(r, 40 << 20).await?;
    let Some((head, mut v)) = crate::news::rss(&text).filter(|v| !v.1.is_empty()) else { return Ok(Feed::Not) };
    // Some feeds list the oldest first.
    if v.first().map(|x| x.date).unwrap_or(0) < v.last().map(|x| x.date).unwrap_or(0) { v.reverse(); }
    Ok(Feed::Is(head, v, mark))
}

/// New uploads of a followed YouTube channel or playlist, from its feed.
async fn youtube_entries(app: &App, source_id: i64, url: &str) -> Result<Vec<crate::db::Entry>> {
    let list = if let Some(pl) = url.split("list=").nth(1).map(|x| x.split('&').next().unwrap_or("").to_string()).filter(|x| !x.is_empty()) {
        crate::yt::playlist_feed(app, &pl).await?
    } else {
        let key = format!("ytcid:{source_id}");
        let cid = match url.split("/channel/").nth(1).map(|x| x.split(['/', '?']).next().unwrap_or("").to_string()).filter(|x| x.starts_with("UC")) {
            Some(c) => c,
            None => match app.db.kv(&key) {
                Some(c) => c,
                None => {
                    let ep = crate::yt::resolve_url(app, url).await?;
                    let c = ep["browseEndpoint"]["browseId"].as_str().filter(|b| b.starts_with("UC")).ok_or_else(|| anyhow!("Couldn't find that YouTube channel"))?.to_string();
                    app.db.set_kv(&key, &c);
                    c
                }
            },
        };
        crate::yt::channel_feed(app, &cid).await?
    };
    Ok(list.into_iter().filter(|v| v["kind"] != "short").map(|v| crate::db::Entry {
        url: format!("https://www.youtube.com/watch?v={}", v["id"].as_str().unwrap_or("")),
        title: v["title"].as_str().unwrap_or("").to_string(),
        uploader: v["channel"].as_str().unwrap_or("").to_string(),
        thumb: v["thumb"].as_str().unwrap_or("").to_string(),
        idx: v["ts"].as_i64().unwrap_or(0),
        ..Default::default()
    }).collect())
}

pub fn urlenc(x: &str) -> String {
    x.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        b' ' => "+".to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// Last resort: the newest media file written to the folder since the download started.
fn newest_media_in(dir: &Path, since: std::time::SystemTime) -> Option<String> {
    const EXT: [&str; 16] = ["mp4", "mkv", "webm", "mov", "m4v", "mp3", "m4a", "opus", "ogg", "flac", "wav", "aac", "oga", "alac", "avi", "ts"];
    std::fs::read_dir(dir).ok()?.flatten()
        .filter_map(|e| {
            let p = e.path();
            let ext = p.extension()?.to_str()?.to_lowercase();
            if !EXT.contains(&ext.as_str()) { return None; }
            let m = e.metadata().ok()?.modified().ok()?;
            (m >= since).then_some((m, p))
        })
        .max_by_key(|(m, _)| *m)
        .map(|(_, p)| p.to_string_lossy().to_string())
}

/// A file called exactly `<stem>.<audio/video ext>` (used when a song was already downloaded earlier).
fn named_in(dir: &Path, stem: &str) -> Option<String> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.file_stem().map(|x| x.to_string_lossy() == stem).unwrap_or(false)
            && p.extension().and_then(|x| x.to_str()).map(|x| !["part", "jpg", "webp", "png", "ytdl", "temp"].contains(&x.to_lowercase().as_str())).unwrap_or(false)
    }).map(|p| p.to_string_lossy().to_string())
}

#[cfg(test)]
mod wifi_tests {
    use super::*;

    /// On mobile data with "Only on Wi-Fi": nothing starts, and it goes ahead once Wi-Fi is back.
    #[tokio::test]
    async fn downloads_wait_for_wifi() {
        let dir = std::env::temp_dir().join(format!("lumen-wifi-{}", std::process::id()));
        let app = crate::boot(dir.clone(), 0).await.unwrap().0;
        app.settings.write().wifi_only = true;
        METERED.store(true, Ordering::Relaxed);
        let id = app.jobs.add(Job { kind: "download".into(), url: "http://127.0.0.1:1/x".into(), ..Default::default() });
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(app.jobs.get(id).unwrap().status, "queued");

        // One that was already running stops and goes back in the queue by itself.
        let r = app.jobs.add_running(Job { kind: "download".into(), url: "http://127.0.0.1:1/y".into(), ..Default::default() });
        let (tx, rx) = oneshot::channel();
        app.jobs.cancels.lock().insert(r, tx);
        tokio::time::timeout(Duration::from_secs(3), rx).await.expect("the running download should be told to stop").unwrap();

        METERED.store(false, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_ne!(app.jobs.get(id).unwrap().status, "queued", "it should start on Wi-Fi");

        // Without that setting: what you tap on comes in over mobile data, what Lumen started by itself doesn't.
        app.settings.write().wifi_only = false;
        METERED.store(true, Ordering::Relaxed);
        let src = app.db.upsert_source("http://127.0.0.1:1/feed", "P", "podcast", "").unwrap();
        let ep = |n: &str| app.db.insert_item(src, &crate::db::Entry { url: format!("http://127.0.0.1:1/{n}.mp3"), title: n.into(), ..Default::default() }).unwrap().0;
        let (new, mine) = (ep("new"), ep("mine"));
        let (a, b) = (enqueue_by_itself(&app, new, "audio").unwrap(), enqueue_download(&app, mine, "audio").unwrap());
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let (ja, jb) = (app.jobs.get(a).unwrap(), app.jobs.get(b).unwrap());
        assert_eq!((ja.status.as_str(), waits_for(&app, &ja).as_str()), ("queued", "Waiting for Wi-Fi"));
        assert_eq!(waits_for(&app, &jb), "");
        // (you want that one after all)
        asked_for(&app, new);
        assert_eq!(waits_for(&app, &ja), "");
        METERED.store(false, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A feed that didn't change isn't sent again, one that's packed is unpacked, and a file comes as it is.
    #[tokio::test]
    async fn a_feed_comes_only_when_it_changed() {
        use axum::{http::{HeaderMap, StatusCode}, response::IntoResponse, routing::get};
        static SAID: Mutex<Vec<String>> = Mutex::new(vec![]);
        const XML: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>T</title><item><title>One</title><guid>1</guid><pubDate>Mon, 21 Dec 2026 10:00:00 GMT</pubDate><enclosure url="http://127.0.0.1:1/1.mp3" type="audio/mpeg"/></item></channel></rss>"#;
        let r = axum::Router::new().route("/feed", get(|h: HeaderMap| async move {
            let v = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            SAID.lock().push(format!("{} {}", v("accept-encoding"), v("if-none-match")));
            if SAID.lock().len() == 3 { return StatusCode::SERVICE_UNAVAILABLE.into_response(); }
            if v("if-none-match") == "\"a\"" { return StatusCode::NOT_MODIFIED.into_response(); }
            use std::io::Write;
            let mut z = flate2::write::GzEncoder::new(vec![], Default::default());
            z.write_all(XML.as_bytes()).unwrap();
            ([("content-encoding", "gzip"), ("content-type", "application/rss+xml"), ("etag", "\"a\"")], z.finish().unwrap()).into_response()
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}/feed", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
        let dir = std::env::temp_dir().join(format!("lumen-feed-{}", std::process::id()));
        let app = crate::boot(dir.clone(), 0).await.unwrap().0;
        app.settings.write().follow_download = false;
        let src = app.db.upsert_source(&at, "P", "podcast", "").unwrap();
        assert_eq!(check_source(&app, src, Default::default()).await.unwrap(), 1);
        assert_eq!(check_source(&app, src, Default::default()).await.unwrap(), 0);
        // (a server with a bad moment is no other kind of site, which would be looked up in another way)
        assert!(check_source(&app, src, Default::default()).await.unwrap_err().to_string().contains("503"));
        assert_eq!(*SAID.lock(), ["gzip ", "gzip \"a\"", "gzip \"a\""]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Songs, chapters and books were forgotten when Lumen was closed: only videos went on.
    #[test]
    fn a_song_does_not_wait_for_twenty_films() {
        let j = |kind: &str, preset: &str| Job { kind: kind.into(), preset: preset.into(), ..Default::default() };
        let go = |limit: usize, l: &[(&str, &str)]| { let mut x = Lanes { limit, ..Default::default() }; l.iter().filter(|(k, p)| { let j = j(k, p); !x.full() && x.room(&j) && { x.count(&j); true } }).map(|x| format!("{} {}", x.0, x.1)).collect::<Vec<_>>() };
        let all = [("download", "best"), ("download", "best"), ("download", "best"), ("export", "phone"), ("download", "msrc"), ("download", "music-m4a"), ("export", "phone")];
        assert_eq!(go(2, &all), ["download best", "download best", "export phone", "download msrc"]);
        assert_eq!(go(1, &all), ["download best", "export phone"]);
        assert_eq!(go(2, &all[4..]), ["download msrc", "download music-m4a", "export phone"]);
    }

    #[tokio::test]
    async fn every_kind_goes_on_after_a_restart() {
        let app = crate::test_app();
        let sid = app.db.upsert_section_source("manga", "https://m/1", "One", "manga", "", "", "").unwrap();
        let add = |n: i64, section: &str| { let e = crate::db::Entry { url: format!("https://m/{section}/{n}"), title: format!("Chapter {n}"), idx: n, ..Default::default() }; app.db.insert_reading(sid, section, &e, "x").unwrap().0 };
        let ids: Vec<i64> = ["manga", "music", "book", "", "yt"].iter().enumerate().map(|(n, s)| add(n as i64, s)).collect();
        for i in &ids { app.db.set_status(*i, "queued", None, ""); }
        app.db.set_status(ids[2], "paused", None, "");
        app.db.set_status(ids[4], "downloading", None, "");
        super::resume(&app);
        let l = app.jobs.snapshot();
        assert_eq!(l.iter().map(|j| (j.item_id.unwrap(), j.status.as_str())).collect::<Vec<_>>(), [(ids[4], "queued"), (ids[0], "queued"), (ids[1], "queued"), (ids[2], "paused"), (ids[3], "queued")]);
        assert_eq!(l[1].title, "One · Chapter 0");
        // "Clear" next to Finished leaves what failed
        app.jobs.update(l[0].id, |j| { j.status = "error".into(); j.finished = 5; });
        app.jobs.update(l[1].id, |j| { j.status = "done".into(); j.finished = 5; });
        app.jobs.clear_finished();
        assert_eq!(app.jobs.snapshot().len(), 4);
    }

    /// Removed while it was coming in: the download stops, and Undo brings it back with the rest.
    #[test]
    fn removed_and_back() {
        let app = crate::test_app();
        let sid = app.db.upsert_section_source("manga", "https://m/1", "One", "manga", "", "", "").unwrap();
        let ids: Vec<i64> = (0..3).map(|n| app.db.insert_reading(sid, "manga", &crate::db::Entry { url: format!("https://m/c/{n}"), title: format!("Chapter {n}"), idx: n, ..Default::default() }, "msrc").unwrap().0).collect();
        for i in &ids { assert!(super::enqueue_download(&app, *i, "").is_some()); }
        assert!(app.jobs.snapshot().iter().all(|j| j.preset == "msrc"), "a chapter comes in as a chapter");
        crate::undo::begin(&app);
        super::stop_for(&app, &ids);
        app.db.delete_source(sid).unwrap();
        let n = crate::undo::end(&app).unwrap();
        assert!(app.jobs.snapshot().iter().all(|j| j.status == "cancelled"));
        crate::undo::back(&app, n).unwrap();
        assert_eq!(app.jobs.snapshot().iter().filter(|j| j.status == "queued").count(), 3);
        super::resume(&app);
        assert_eq!(app.jobs.snapshot().iter().filter(|j| j.status == "queued").count(), 3, "once each");
    }

    #[test]
    fn read_chapters_go_and_bookmarked_ones_stay() {
        let app = crate::test_app();
        let sid = app.db.upsert_section_source("manga", "https://m/1", "One", "manga", "", "", "").unwrap();
        let dir = std::path::PathBuf::from(app.settings().media_dir); std::fs::create_dir_all(&dir).unwrap();
        let ids: Vec<i64> = (0..4).map(|n| {
            let id = app.db.insert_reading(sid, "manga", &crate::db::Entry { url: format!("https://m/c/{n}"), title: format!("Chapter {n}"), idx: n, ..Default::default() }, "msrc").unwrap().0;
            let f = dir.join(format!("Chapter {n}.cbz")); std::fs::write(&f, b"pages").unwrap();
            app.db.conn().execute("UPDATE items SET status='done', file=?2, watched=?3, bookmark=?4, last_played=?5, added_at=?5-60 WHERE id=?1", rusqlite::params![id, f.to_string_lossy(), n != 1, n == 2, super::now() - if n == 3 { 3600 } else { 3 * 86_400 }]).unwrap();
            id
        }).collect();
        assert_eq!(super::tidy_watched(&app).0, 0, "never, unless you ask for it");
        app.settings.write().delete_watched_days = 1;
        assert_eq!(super::tidy_watched(&app).0, 0, "that one is about videos");
        app.settings.write().delete_read_days = 1;
        app.db.conn().execute("UPDATE items SET added_at=?1", [super::now() - 3600]).unwrap();
        assert_eq!(super::tidy_watched(&app).0, 0, "read before it was here: the clock was wrong then");
        app.db.conn().execute("UPDATE items SET added_at=last_played-60", []).unwrap();
        assert_eq!(super::tidy_watched(&app).0, 1);
        let there: Vec<bool> = ids.iter().map(|i| app.db.item(*i).unwrap().status == "done").collect();
        assert_eq!(there, [false, true, true, true], "read; not read; bookmarked; read an hour ago");
    }
    #[test]
    fn less_on_mobile_data() {
        let mut s = crate::db::Settings::default();
        assert_eq!((s.lines_on(false), s.lines_on(true)), (Some(1080), Some(1080)));
        s.mobile_quality = "480p".into();
        assert_eq!((s.lines_on(false), s.lines_on(true)), (Some(1080), Some(480)));
        s.pref_quality = "any".into();
        assert_eq!((s.lines_on(false), s.lines_on(true)), (None, Some(480)));
        s.pref_quality = "360p".into();
        assert_eq!((s.lines_on(false), s.lines_on(true)), (Some(360), Some(360)));
    }
    #[test]
    fn what_passes_by_itself() {
        for e in ["Couldn't reach x.com: error sending request", "x.com answered with an error (503 Service Unavailable)", "HTTP Error 429: Too Many Requests", "operation timed out", "Mock Scans: (502)"] { assert!(super::passing(e), "{e}"); }
        for e in ["It isn't there any more (404)", "This video is private", "Chapter 503 has no pages", "The site refused it (403)"] { assert!(!super::passing(e), "{e}"); }
    }
}

//! The notification about downloads: what it says, its button (Pause, Go on, Stop sharing), and the one that tells you they're ready
//! while you were somewhere else.

use crate::{jobs::{self, Job}, torrent, words::some, App};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashSet;

pub struct Going {
    /// 0 to 100, -1 = can't say, `jobs::WAITS` = it only waits.
    pub far: i32,
    pub title: String,
    pub text: String,
    /// Its button: "pause", "stop" (sharing) or "".
    pub can: &'static str,
}
impl Going {
    fn plain(far: i32, title: &str, can: &'static str) -> Option<Going> { Some(Going { far, title: title.into(), text: String::new(), can }) }
}

/// What's going on that should continue while other apps are used. None = nothing.
pub fn going(app: &App) -> Option<Going> {
    // (What waits for the night doesn't count: until then there's nothing to stay awake for. Night.java wakes Lumen up.)
    let night: HashSet<i64> = if jobs::night_wait(app).is_some() { app.db.titles_going() } else { Default::default() };
    let (going, waiting): (Vec<Job>, Vec<Job>) = app.jobs.snapshot().into_iter().filter(|j| matches!(j.status.as_str(), "running" | "queued"))
        .filter(|j| j.status == "running" || jobs::is_now(j) || !j.item_id.is_some_and(|i| night.contains(&i))).partition(|j| j.status == "running" || !jobs::waits_wifi(app, j) && !(jobs::tired(app) && jobs::uses_data(j)));
    let torrents = torrent::downloading(app);
    let mut parts: Vec<f32> = going.iter().map(|j| if j.status == "running" { j.progress.clamp(0.0, 100.0) } else { 0.0 }).collect();
    parts.extend(torrents.iter().map(|t| t.1));
    if parts.is_empty() {
        if crate::manga::updating() { return Going::plain(-1, "Looking for new chapters", ""); }
        // Stopped by themselves: they must be able to go on by themselves too, also in the background.
        if jobs::tired(app) && (!waiting.is_empty() || torrent::waiting(app)) { return Going::plain(jobs::WAITS, "Downloads wait for the charger", ""); }
        if !waiting.is_empty() || app.db.torrents().iter().any(|t| t.auto_paused && jobs::torrent_waits_wifi(app, &t.hash)) { return Going::plain(jobs::WAITS, "Downloads wait for Wi-Fi", ""); }
        if jobs::night_wait(app).is_none() && torrent::waiting(app) { return Going::plain(jobs::WAITS, "Torrents wait for the VPN", ""); }
        return if torrent::seeding(app) { Going::plain(-1, "Sharing torrents", "stop") } else { None };
    }
    let far = (parts.iter().sum::<f32>() / parts.len() as f32) as i32;
    let running: Vec<&Job> = going.iter().filter(|j| j.status == "running").collect();
    let first = running.first().map(|j| j.title.clone()).or_else(|| torrents.first().map(|t| t.0.clone())).or_else(|| going.first().map(|j| j.title.clone())).filter(|t| !t.is_empty());
    let mut text = vec![format!("{far} %")];
    let title = match (parts.len(), first) {
        (1, Some(t)) => {
            if let Some(j) = running.first() { text.extend([j.speed.clone(), crate::measure::left(&j.eta)]); }
            format!("Downloading {t}")
        }
        (n, first) => { text.extend(first); format!("Downloading {n} files") }
    };
    text.retain(|t| !t.is_empty() && t != "0 s left");
    Some(Going { far, title, text: text.join(" · "), can: "pause" })
}

// ---------------------------------------------------------------- its button

/// What you paused with the button: the downloads (by number) and the torrents. "Go on" starts these again, not what was paused before.
static PAUSED: Mutex<(Vec<u64>, Vec<String>)> = Mutex::new((vec![], vec![]));

/// How many of those are still paused. (Started, or taken out of the list, in Lumen itself since: then the notification goes.)
fn still(app: &App) -> usize {
    let mut p = PAUSED.lock();
    p.0.retain(|i| app.jobs.get(*i).is_some_and(|j| j.status == "paused"));
    p.1.retain(|h| torrent::is_paused(app, h));
    p.0.len() + p.1.len()
}

/// The button was pressed.
pub async fn press(app: &App, what: &str) {
    match what {
        "pause" => {
            let ids = app.jobs.ids_with(&["queued", "running"]);
            for i in &ids { crate::api::pause_one(app, *i); }
            let t = torrent::downloading_now(app);
            for h in &t { let _ = torrent::set_paused(app, h, true).await; }
            *PAUSED.lock() = (ids, t);
        }
        "resume" => {
            let (mut ids, t) = std::mem::take(&mut *PAUSED.lock());
            // (Android closed Lumen in the meantime: then all that's paused)
            if ids.is_empty() && t.is_empty() { ids = app.jobs.ids_with(&["paused"]); }
            for i in ids { crate::api::resume_one(app, i); }
            for h in t { let _ = torrent::set_paused(app, &h, false).await; }
        }
        "stop" => for h in torrent::sharing(app) { let _ = torrent::set_paused(app, &h, true).await; },
        _ => {}
    }
}

// ---------------------------------------------------------------- ready

/// Downloads that started by themselves (what you play, the next chapters, what you follow): nobody waits for those.
static QUIET: Mutex<Option<HashSet<i64>>> = Mutex::new(None);
pub fn quiet(item: i64) { QUIET.lock().get_or_insert_with(Default::default).insert(item); }
/// You asked for it yourself after all.
pub fn asked(item: i64) { if let Some(q) = QUIET.lock().as_mut() { q.remove(&item); } }

struct Ended { title: String, item: Option<i64>, why: Option<String>, export: bool, told: bool }
static ENDED: Mutex<Vec<Ended>> = Mutex::new(vec![]);
/// A download is ready, or it failed (`why`).
pub fn ended(title: &str, item: Option<i64>, export: bool, why: Option<&str>) {
    if !export && item.is_some_and(|i| QUIET.lock().as_mut().is_some_and(|q| q.remove(&i))) { return; }
    let mut l = ENDED.lock();
    // (tried again since: only the last time counts)
    if item.is_some() { l.retain(|e| e.item != item || e.export != export); }
    l.push(Ended { title: title.into(), item, why: why.map(String::from), export, told: false });
}
/// You see it yourself: nothing to tell.
pub fn seen() { ENDED.lock().clear(); }

/// What to say about it, once ({title, text, lines, open}). None = nothing. A new one takes the place of the last one, so what that
/// one said is said along with it, until you look.
pub fn ready(app: &App) -> Option<Value> {
    let mut l = ENDED.lock();
    if l.iter().all(|e| e.told) { return None; }
    if !app.settings().notify_done { l.clear(); return None; }
    l.iter_mut().for_each(|e| e.told = true);
    let (good, bad): (Vec<&Ended>, Vec<&Ended>) = l.iter().partition(|e| e.why.is_none());
    let list = json!({ "to": "downloads" }).to_string();
    if let [one] = l.as_slice() {
        if let Some(why) = &one.why { return Some(json!({ "title": format!("Couldn't download {}", one.title), "text": why, "lines": [], "open": list })); }
        let it = one.item.and_then(|i| app.db.item(i));
        let (text, open) = match it.as_ref() {
            _ if one.export => ("Saved in Downloads".to_string(), list),
            Some(i) => {
                let read = matches!(i.section.as_str(), "manga" | "comic" | "book" | "novel");
                (format!("Downloaded. Ready to {}", if read { "read" } else if i.is_audio { "play" } else { "watch" }), json!({ "to": if read { "read" } else { "play" }, "id": i.id }).to_string())
            }
            None => ("Downloaded".into(), list),
        };
        return Some(json!({ "title": one.title, "text": text, "lines": [], "open": open }));
    }
    let title = if good.is_empty() { format!("{} downloads didn't work", bad.len()) } else { format!("{} ready", some(good.len(), "download is", "downloads are")) };
    let mut lines: Vec<String> = good.iter().map(|e| e.title.clone()).collect();
    let text = if good.is_empty() || bad.is_empty() { l.iter().map(|e| e.title.as_str()).take(3).collect::<Vec<_>>().join(", ") } else { format!("{} didn't work", bad.len()) };
    lines.extend(bad.iter().map(|e| format!("Didn't work: {}", e.title)));
    Some(json!({ "title": title, "text": text, "lines": lines, "open": list }))
}

/// All of it for the phone, as it is now: "" = nothing.
pub fn now(app: &App, inside: bool) -> String {
    if let Some(g) = going(app) {
        // (in the private space it doesn't say what)
        let (title, text) = if inside { ("Downloading".to_string(), String::new()) } else { (g.title, g.text) };
        return json!({ "far": g.far, "title": title, "text": text, "can": g.can, "wifi": jobs::wants_wifi(app) }).to_string();
    }
    match still(app) {
        0 => String::new(),
        n => json!({ "paused": true, "title": "Downloads are paused", "text": if inside { String::new() } else { format!("{n} to go") } }).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn says_and_does() {
        let app = crate::test_app();
        let src = app.db.upsert_section_source("", "u", "A course", "page", "", "", "").unwrap();
        let mut ids = vec![];
        for n in 1..4 {
            app.db.conn().execute("INSERT INTO items(source_id,idx,title,url,status,section,preset) VALUES(?1,?2,?3,?4,'remote','','best')", rusqlite::params![src, n, format!("Lesson {n}"), format!("http://127.0.0.1:1/{n}")]).unwrap();
            ids.push(app.db.conn().last_insert_rowid());
        }
        assert_eq!(now(&app, false), "");
        for i in &ids { jobs::enqueue_download(&app, *i, "best"); }
        let l = app.jobs.snapshot();
        app.jobs.update(l.iter().find(|j| j.item_id == Some(ids[0])).unwrap().id, |j| { j.status = "running".into(); j.progress = 60.0; });
        let g = going(&app).unwrap();
        assert_eq!((g.far, g.title.as_str(), g.text.as_str(), g.can), (20, "Downloading 3 files", "20 % · Lesson 1", "pause"));
        assert!(!now(&app, true).contains("Lesson"), "the private space says nothing");
        // Pause, and only what it paused goes on again.
        let own = app.jobs.snapshot().iter().find(|j| j.item_id == Some(ids[2])).unwrap().id;
        crate::api::pause_one(&app, own);
        press(&app, "pause").await;
        assert!(going(&app).is_none());
        let v: Value = serde_json::from_str(&now(&app, false)).unwrap();
        assert_eq!((v["paused"] == true, v["text"].as_str()), (true, Some("2 to go")));
        press(&app, "resume").await;
        assert_eq!(app.jobs.ids_with(&["paused"]), [own]);
        assert_eq!(going(&app).unwrap().title, "Downloading 2 files");
        // Ready.
        assert!(ready(&app).is_none());
        ended("Lesson 1", Some(ids[0]), false, None);
        let v = ready(&app).unwrap();
        assert_eq!((v["title"].as_str(), v["text"].as_str()), (Some("Lesson 1"), Some("Downloaded. Ready to watch")));
        assert!(ready(&app).is_none(), "told once");
        ended("Lesson 3", Some(ids[2]), false, None);
        assert_eq!(ready(&app).unwrap()["title"], "2 downloads are ready", "together with what you haven't seen yet");
        seen();
        quiet(ids[1]);
        ended("Lesson 2", Some(ids[1]), false, None);
        assert!(ready(&app).is_none(), "it started by itself");
        ended("Lesson 1", Some(ids[0]), false, Some("no internet"));
        ended("Lesson 1", Some(ids[0]), false, None);
        ended("Lesson 2", Some(ids[1]), false, None);
        ended("Lesson 3", Some(ids[2]), false, Some("it refuses (403)"));
        let v = ready(&app).unwrap();
        assert_eq!((v["title"].as_str(), v["text"].as_str()), (Some("2 downloads are ready"), Some("1 didn't work")));
        assert_eq!(v["lines"].as_array().unwrap().len(), 3);
    }
}

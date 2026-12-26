//! "Write English subtitles" in the player: the engine listens (src/ears.rs of the engine), and what it wrote appears while
//! it goes on.
use crate::{player, AppWindow, Track};
use serde_json::{json, Value};
use slint::{ComponentHandle, Weak};
use std::time::Duration;

pub const NAME: &str = "English, by your phone";

/// The last row of the subtitle menu. Not when it's done (then it's in the list), nor when there are English ones.
pub fn row(tracks: &Value) -> Option<Track> {
    let (e, id) = (crate::ENGINE.get()?, player::playing_id()?);
    let subs = || tracks.as_array().into_iter().flatten().filter(|t| t["type"] == "sub");
    let (title, detail) = if let Some(j) = lumen::ears::job(&e.app, id) {
        (if j.stage.starts_with("getting") { format!("Getting ready to listen: {:.0} %", j.progress) } else { format!("Writing English subtitles: {:.0} %", j.progress) }, if j.status == "queued" { "Waits for another job. Tap to stop".to_string() } else { "They show up as it goes. Tap to stop".into() })
    } else if lumen::ears::file(&e.app, id).is_some() {
        if lumen::ears::whole(&e.app, id) { return None; }
        ("Go on writing English subtitles".into(), "It stopped before the end".into())
    } else {
        if subs().any(|t| t["lang"].as_str().is_some_and(|l| l.starts_with("en"))) { return None; }
        ("Write English subtitles".into(), if lumen::ears::ready(&e.app) { "By listening. They won't be perfect".to_string() } else { format!("By listening. It gets {} MB for that, only once", lumen::ears::size() / 1_000_000) })
    };
    Some(Track { id: 0, kind: "ears".into(), title: title.into(), detail: detail.into(), ..Default::default() })
}

pub fn tap(ui: &AppWindow) {
    let (Some(e), Some(id), Some(m)) = (crate::ENGINE.get().cloned(), player::playing_id(), player::mpv()) else { return };
    let w = ui.as_weak();
    if let Some(j) = lumen::ears::job(&e.app, id) { e.app.jobs.cancel(j.id); crate::toast(w, "Stopped. What it wrote stays".into()); return; }
    // The sound that's on now, counted in the file (mpv numbers them from 1).
    let track = m.get_f64("aid").map(|a| a as i64 - 1).unwrap_or(0).max(0);
    let url = m.get_string("path").filter(|p| p.starts_with("http")).unwrap_or_default();
    let b = json!({ "id": id, "at": m.get_f64("time-pos").unwrap_or(0.0), "track": track, "url": url, "title": ui.global::<crate::PlayerState>().get_title().as_str() });
    crate::rt().spawn(async move {
        match e.call("POST", "/api/ears", Some(b)).await {
            Ok(r) => { crate::toast(w.clone(), if lumen::ears::ready(&e.app) { "Listening. The first lines come in a moment".into() } else { "Getting what it needs to listen. You can go on watching".into() }); follow(w, id, r["job"].as_u64().unwrap_or(0)).await; }
            Err(x) => crate::toast(w, x.to_string()),
        }
    });
}

/// A video starts: what was written for it before is there again, and what's still being written goes on.
pub fn loaded(w: Weak<AppWindow>) {
    let (Some(e), Some(id)) = (crate::ENGINE.get().cloned(), player::playing_id()) else { return };
    if lumen::ears::file(&e.app, id).is_some() { show(id); }
    if let Some(j) = lumen::ears::job(&e.app, id) { crate::rt().spawn(follow(w, id, j.id)); }
}

/// Puts the file on, or reads it again when it's on already.
fn show(id: i64) {
    let (Some(e), Some(m)) = (crate::ENGINE.get(), player::mpv()) else { return };
    let Some(f) = lumen::ears::file(&e.app, id) else { return };
    let f = f.to_string_lossy().to_string();
    let list: Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    match list.as_array().into_iter().flatten().find(|t| t["external-filename"] == f.as_str()) {
        Some(t) => m.command_async(&["sub-reload", &t["id"].to_string()]),
        None => m.command_async(&["sub-add", &f, "select", NAME, "en"]),
    }
}

async fn follow(w: Weak<AppWindow>, id: i64, job: u64) {
    let Some(e) = crate::ENGINE.get().cloned() else { return };
    let changed = || lumen::ears::file(&e.app, id).and_then(|f| std::fs::metadata(f).ok()).and_then(|m| m.modified().ok());
    let mut last = changed();
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let j = e.app.jobs.get(job);
        let now = changed();
        if now != last { last = now; if player::playing_id() == Some(id) { show(id); } }
        match j.as_ref().map(|j| j.status.as_str()) {
            Some("done") => return crate::toast(w, "The English subtitles are complete".into()),
            Some("error") => return crate::toast(w, format!("No subtitles: {}", j.unwrap().error.lines().next().unwrap_or(""))),
            Some("running" | "queued" | "paused") => {}
            _ => return,
        }
    }
}

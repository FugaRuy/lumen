//! Downloads tab: live list of jobs and torrents with pause / resume / cancel / retry,
//! and the storage summary.

use crate::{AppWindow, DownloadsState, Job};
use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

thread_local! {
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// Torrent hashes and their library source, by row.
    static TORRENTS: RefCell<Vec<(String, Option<i64>, bool)>> = const { RefCell::new(Vec::new()) };
    static ABOUT: RefCell<String> = const { RefCell::new(String::new()) };
    static TICK: RefCell<u32> = const { RefCell::new(0) };
}

fn engine() -> Option<std::sync::Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }

pub fn size(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 { format!("{:.1} GB", b / 1e9) } else if b >= 1e6 { format!("{:.0} MB", b / 1e6) } else if b >= 1e3 { format!("{:.0} KB", b / 1e3) } else { format!("{b:.0} B") }
}

fn kind_of(j: &lumen::jobs::Job, engine: &lumen::Embedded) -> String {
    if j.kind != "download" { return j.kind.clone(); }
    match j.item_id.and_then(|i| engine.app.db.item(i)) {
        Some(it) if it.is_audio && it.section.is_empty() => "music".into(),
        Some(it) if it.section == "music" => "music".into(),
        Some(it) if matches!(it.section.as_str(), "manga" | "book" | "novel" | "comic") => "manga".into(),
        _ => "download".into(),
    }
}

fn eta_text(eta: &str) -> String {
    // yt-dlp gives "00:32" or "01:02:03"
    let parts: Vec<u64> = eta.split(':').filter_map(|p| p.trim().parse().ok()).collect();
    let secs = parts.iter().fold(0u64, |a, p| a * 60 + p);
    if parts.is_empty() { return eta.to_string(); }
    if secs < 60 { format!("{secs} s left") } else if secs < 3600 { format!("{} min left", secs.div_ceil(60)) } else { format!("{} h {} min left", secs / 3600, (secs % 3600) / 60) }
}

/// "Downloads/Lumen/Clips/x.mp4" → "Downloads/Lumen/Clips" (older ones have no name in it).
fn folder_of(out: &str) -> &str { match out.rsplit_once('/') { Some((d, n)) if n.contains('.') => d, _ => out } }

/// What went wrong, without yt-dlp's advice for people who use yt-dlp.
fn said(e: &str) -> String { e.lines().next().unwrap_or("").split("; please report this issue").next().unwrap_or("").trim_start_matches("[youtube] ").trim().to_string() }

fn job_row(j: &lumen::jobs::Job, engine: &lumen::Embedded) -> Job {
    let pct = j.progress / 100.0;
    let wait = if j.status == "queued" { lumen::jobs::waits_for(&engine.app, j) } else { String::new() };
    let line = match j.status.as_str() {
        "queued" => if wait.is_empty() { "Waiting".to_string() } else { format!("{wait}. Tap the arrow to start now") },
        "paused" => format!("Paused · {:.0}%", j.progress),
        "running" => {
            let mut p = vec![format!("{:.0}%", j.progress)];
            if !j.stage.is_empty() && j.stage != "download" && j.stage != "downloading" { p.push(j.stage.clone()); }
            if !j.speed.is_empty() { p.push(j.speed.replace("MiB/s", " MB/s").replace("KiB/s", " KB/s")); }
            if !j.eta.is_empty() { p.push(eta_text(&j.eta)); }
            p.join(" · ")
        }
        "error" => if j.error.is_empty() { "Failed".into() } else { said(&j.error) },
        "cancelled" => "Cancelled".into(),
        _ if j.preset.starts_with(lumen::ears::TAG) => format!("Finished · {}. In the player's subtitles", j.stage),
        _ if j.kind == "export" => format!("Saved in {}", folder_of(&j.out).replace('/', " → ")),
        _ => "Finished".into(),
    };
    let can_open = j.status == "done" && j.item_id.is_some();
    Job { id: j.id as i32, kind: kind_of(j, engine).into(), title: j.title.as_str().into(), line: line.into(), status: j.status.as_str().into(), pct, can_open, can_share: j.status == "done" && j.kind == "export" && folder_of(&j.out) != j.out, waits: !wait.is_empty() }
}

/// Updates a model's rows in place when the count matches (so lists don't jump);
/// otherwise returns a new model to set.
fn update_rows(m: ModelRc<Job>, rows: Vec<Job>) -> Option<ModelRc<Job>> {
    if m.row_count() == rows.len() {
        for (i, r) in rows.into_iter().enumerate() { if m.row_data(i).as_ref() != Some(&r) { m.set_row_data(i, r); } }
        None
    } else {
        Some(ModelRc::from(Rc::new(VecModel::from(rows))))
    }
}

pub fn wire(ui: &AppWindow) {
    let ds = ui.global::<DownloadsState>();
    let w = ui.as_weak();
    ds.on_show(move || { if let Some(ui) = w.upgrade() { show(&ui); } });
    let call = |path: String| {
        let Some(engine) = engine() else { return };
        crate::rt().spawn(async move { let _ = engine.call("POST", &path, None).await; });
    };
    let w = ui.as_weak();
    let c = call; ds.on_pause(move |id| { c(format!("/api/jobs/{id}/pause")); soon(&w); });
    let w = ui.as_weak();
    ds.on_resume(move |id| { call(format!("/api/jobs/{id}/resume")); soon(&w); });
    let w = ui.as_weak();
    ds.on_cancel(move |id| { call(format!("/api/jobs/{id}/cancel")); soon(&w); });
    let w = ui.as_weak();
    ds.on_retry(move |id| { call(format!("/api/jobs/{id}/retry")); soon(&w); });
    let w = ui.as_weak();
    ds.on_remove(move |id| { if let Some(e) = engine() { e.app.jobs.remove(id as u64); } soon(&w); });
    let w = ui.as_weak();
    ds.on_pause_all(move || { call("/api/jobs/all/pause".into()); soon(&w); });
    let w = ui.as_weak();
    ds.on_resume_all(move || { call("/api/jobs/all/resume".into()); soon(&w); });
    let w = ui.as_weak();
    ds.on_retry_all(move || { call("/api/jobs/all/retry".into()); soon(&w); });
    let w = ui.as_weak();
    ds.on_clear_finished(move || { call("/api/jobs/clear".into()); soon(&w); });
    let w = ui.as_weak();
    ds.on_open(move |id| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        // a torrent row: its library page
        if ui.global::<DownloadsState>().get_torrents().row_data(id as usize).is_some_and(|t| t.id == id && t.kind == "torrent") {
            if let Some(src) = TORRENTS.with(|t| t.borrow().get(id as usize).and_then(|t| t.1)) { crate::detail::open(&ui, src); }
            return;
        }
        let item = engine.app.jobs.snapshot().into_iter().find(|j| j.id == id as u64).and_then(|j| j.item_id);
        if let Some(item) = item { crate::open_item(&ui, item); }
    });
    let w = ui.as_weak();
    ds.on_share(move |id| { if let (Some(ui), Some(j)) = (w.upgrade(), engine().and_then(|e| e.app.jobs.get(id as u64))) { crate::clip::share(&ui, &j.out); } });
    let w = ui.as_weak();
    ds.on_torrent_toggle(move |i| {
        let Some((hash, _, paused)) = TORRENTS.with(|t| t.borrow().get(i as usize).cloned()) else { return };
        call(format!("/api/torrents/{hash}/{}", if paused { "resume" } else { "pause" }));
        soon(&w);
    });
    let w = ui.as_weak();
    ds.on_torrent_rest(move |i| {
        let Some((hash, _, _)) = TORRENTS.with(|t| t.borrow().get(i as usize).cloned()) else { return };
        call(format!("/api/torrents/{hash}/rest"));
        soon(&w);
    });
    let w = ui.as_weak();
    ds.on_torrent_about(|i| ABOUT.with(|a| *a.borrow_mut() = TORRENTS.with(|t| t.borrow().get(i as usize).map(|t| t.0.clone())).unwrap_or_default()));
    ds.on_torrent_remove(move |files| {
        let hash = ABOUT.with(|a| std::mem::take(&mut *a.borrow_mut()));
        if hash.is_empty() { return; }
        let Some(engine) = engine() else { return };
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("DELETE", &format!("/api/torrents/{hash}?files={files}"), None).await {
                Ok(_) => crate::toast(w.clone(), if files { "Torrent and its files removed".into() } else { "Torrent removed — files kept".into() }),
                Err(e) => crate::toast(w.clone(), format!("Couldn't remove it: {e}")),
            }
            let _ = slint::invoke_from_event_loop(move || soon(&w));
        });
    });
    let w = ui.as_weak();
    ds.on_add_link(move || { if let Some(ui) = w.upgrade() { crate::addlink::open(&ui, "", String::new()); } });
    let w = ui.as_weak();
    ds.on_open_storage(move || { if let Some(ui) = w.upgrade() { crate::storage::open(&ui); } });

    // Live updates: every second while the Downloads page is showing, every 5 s otherwise
    // (the number at the top and pages that show download state use the same data).
    let t = slint::Timer::default();
    let w = ui.as_weak();
    t.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        let Some(ui) = w.upgrade() else { return };
        let n = TICK.with(|t| { let mut t = t.borrow_mut(); *t += 1; *t });
        if ui.global::<DownloadsState>().get_open_page() || n % 5 == 0 { refresh(&ui, n % 10 == 1); }
    });
    TIMER.with(|x| *x.borrow_mut() = Some(t));
}

fn soon(w: &slint::Weak<AppWindow>) {
    let w = w.clone();
    slint::Timer::single_shot(Duration::from_millis(250), move || { if let Some(ui) = w.upgrade() { refresh(&ui, false); } });
}

/// Called when the tab opens: everything, storage included.
pub fn show(ui: &AppWindow) { ui.global::<DownloadsState>().set_open_page(true); refresh(ui, true); }

/// Everything is looked up away from the screen's own thread: scrolling never waits for the database.
pub fn refresh(ui: &AppWindow, with_storage: bool) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let mut active = vec![];
        let mut failed = vec![];
        let mut finished = vec![];
        for j in engine.app.jobs.snapshot().iter().rev() {
            match j.status.as_str() {
                "running" | "queued" | "paused" => active.push(job_row(j, &engine)),
                "error" => failed.push(job_row(j, &engine)),
                _ => if finished.len() < 100 { finished.push(job_row(j, &engine)) },
            }
        }
        // running first, then queued, then paused (stable)
        active.sort_by_key(|j| match j.status.as_str() { "running" => 0, "queued" => 1, _ => 2 });
        let jobs = active.iter().filter(|j| j.status != "paused").count() as i32;   // (the torrents are added below)
        let held = lumen::jobs::held(&engine.app);
        let night = lumen::jobs::night_wait(&engine.app).map(|h| lumen::jobs::night_words(&engine.app, h));
        let no_vpn = engine.app.torrents.blocked.load(std::sync::atomic::Ordering::Relaxed);
        let torrents = engine.call("GET", "/api/torrents", None).await.unwrap_or(Value::Null);
        let storage = if with_storage { engine.call("GET", "/api/storage", None).await.ok() } else { None };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let ds = ui.global::<DownloadsState>();
            ds.set_any_running(active.iter().any(|j| j.status != "paused"));
            ds.set_any_paused(active.iter().any(|j| j.status == "paused"));
            if let Some(m) = update_rows(ds.get_active(), active) { ds.set_active(m); }
            if let Some(m) = update_rows(ds.get_failed(), failed) { ds.set_failed(m); }
            if let Some(m) = update_rows(ds.get_finished(), finished) { ds.set_finished(m); }
            let mut meta = vec![];
            let rows: Vec<Job> = torrents.as_array().into_iter().flatten().enumerate().map(|(i, t)| {
                let state = t["state"].as_str().unwrap_or("");
                let total = t["total"].as_u64().unwrap_or(0);
                let done = t["done"].as_u64().unwrap_or(0);
                let finished = t["finished"] == true;
                let paused = state == "paused";
                let err = t["error"].as_str().unwrap_or("");
                let status = if no_vpn && !finished { "paused" } else if !err.is_empty() || state == "error" || state == "missing" { "error" } else if finished { "done" } else if paused { "paused" } else { "running" };
                // A movie or episode that was only watched: what you've seen of it stays, the rest isn't fetched.
                let (kept, of) = (t["kept"].as_u64().unwrap_or(0), t["kept_of"].as_u64().unwrap_or(0));
                let status = if total == 0 && of > 0 && status != "error" { "kept" } else { status };
                let waits = status == "paused" && !no_vpn && !finished && night.is_some() && t["auto_paused"] == true;
                let line = match status {
                    "kept" => {
                        let speed = t["down_mbps"].as_f64().unwrap_or(0.0);
                        let now = if state == "live" && speed >= 0.05 { format!("Watching, {speed:.1} MB/s · ") } else { String::new() };
                        format!("{now}Only what you watched is here: {} of {}", size(kept), size(of))
                    }
                    "error" => if err.is_empty() { "Not running".to_string() } else { err.to_string() },
                    "paused" if no_vpn => if total > 0 { format!("Waiting for your VPN · {} of {}", size(done), size(total)) } else { "Waiting for your VPN".to_string() },
                    "paused" if waits => format!("{} · {} of {}. Tap the arrow to start now", night.as_deref().unwrap_or(""), size(done), size(total)),
                    "paused" if held && t["auto_paused"] == true => format!("Waiting for Wi-Fi · {} of {}", size(done), size(total)),
                    "paused" => format!("Paused · {} of {}", size(done), size(total)),
                    "done" if paused => format!("Finished · {}", size(total)),
                    "done" => format!("{} · sharing back {:.1} MB/s", size(total), t["up_mbps"].as_f64().unwrap_or(0.0)),
                    _ => {
                        let mut p = vec![format!("{} of {}", size(done), size(total))];
                        p.push(format!("{:.1} MB/s", t["down_mbps"].as_f64().unwrap_or(0.0)));
                        p.push(match t["peers"].as_u64().unwrap_or(0) { 0 => "looking for people who share it".into(), 1 => "from 1 person".into(), n => format!("from {n} people") });
                        if let Some(e) = t["eta"].as_str() { p.push(format!("{e} left")); }
                        p.join(" · ")
                    }
                };
                meta.push((t["hash"].as_str().unwrap_or("").to_string(), t["source_id"].as_i64(), paused));
                Job {
                    id: i as i32, kind: "torrent".into(), title: t["name"].as_str().unwrap_or("Torrent").into(), line: line.into(),
                    status: status.into(), pct: if status == "kept" { kept as f32 / of as f32 } else if total > 0 { done as f32 / total as f32 } else { -1.0 }, can_open: t["source_id"].is_i64(), can_share: false, waits,
                }
            }).collect();
            TORRENTS.with(|t| *t.borrow_mut() = meta);
            ds.set_count(jobs + rows.iter().filter(|r| r.status == "running").count() as i32);
            if let Some(m) = update_rows(ds.get_torrents(), rows) { ds.set_torrents(m); }
            if let Some(s) = storage {
                let free = s["free"].as_u64().unwrap_or(0);
                let total = s["total"].as_u64().unwrap_or(0);
                let used = s["library"].as_u64().unwrap_or(0) + s["torrents"]["size"].as_u64().unwrap_or(0);
                ds.set_storage_line(if total > 0 { format!("{} free of {} · Lumen uses {}", size(free), size(total), size(used)) } else { format!("Lumen uses {}", size(used)) }.into());
                ds.set_storage_used(if total > 0 { 1.0 - free as f32 / total as f32 } else { 0.0 });
            }
        });
    });
}

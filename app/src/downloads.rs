//! Downloads tab: live list of jobs and torrents with pause / resume / cancel / retry,
//! and the storage summary.

use crate::engine;
use crate::model;
use crate::{AppWindow, DownloadsState, Job};
use lumen::measure::size;
use serde_json::Value;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::time::Duration;

thread_local! {
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// Torrent hashes and their library source, by row.
    static TORRENTS: RefCell<Vec<(String, Option<i64>, bool)>> = const { RefCell::new(Vec::new()) };
    static ABOUT: RefCell<String> = const { RefCell::new(String::new()) };
    static TICK: RefCell<u32> = const { RefCell::new(0) };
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

/// What a job is of: which show, manga or playlist (for one row for all of them), and its own name in that. Looked up once.
#[derive(Clone, Default)]
struct Of { kind: String, group: String, name: String, title: String, inside: String }
static OF: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<u64, Of>>> = std::sync::LazyLock::new(Default::default);
fn of(j: &lumen::jobs::Job, engine: &lumen::Embedded) -> Of {
    if let Some(o) = OF.lock().get(&j.id) { return o.clone(); }
    let it = j.item_id.filter(|_| j.kind != "export").and_then(|i| engine.app.db.item(i));
    let mut o = Of { kind: kind_of(j, engine), title: j.title.clone(), inside: j.title.clone(), ..Default::default() };
    if let Some(it) = it {
        let alone = it.source_id.and_then(|s| engine.app.db.source(s)).is_none_or(|s| s.url.starts_with("lumen:") || s.kind == "movie");
        let name = crate::watch::bare_title(&it.title, it.season, it.episode);
        if let (Some(s), Some(e), false) = (it.season, it.episode, it.source_title.is_empty()) {
            // "S01E07 · Slow Motion" of which show?
            let own = if name.starts_with("Episode ") { String::new() } else { format!(" · {name}") };
            (o.title, o.inside) = (format!("{} · S{s} E{e}", it.source_title), format!("S{s} E{e}{own}"));
        } else if !alone { o.inside = name; }
        if it.section == "music" { (o.group, o.name) = ("music".into(), "Songs".into()); }
        else if let Some(s) = it.source_id.filter(|_| !alone) { (o.group, o.name) = (s.to_string(), it.source_title.clone()); }
    }
    let mut all = OF.lock();
    if all.len() > 4000 { all.clear(); }
    all.insert(j.id, o.clone());
    o
}


/// librqbit counts in pieces of 1024 × 1024.
fn speed(m: &Value) -> String { lumen::measure::speed(m.as_f64().unwrap_or(0.0) * 1_048_576.0) }

/// "Downloads/Lumen/Clips/x.mp4" → "Downloads/Lumen/Clips" (older ones have no name in it).
fn folder_of(out: &str) -> &str { match out.rsplit_once('/') { Some((d, n)) if n.contains('.') => d, _ => out } }

/// What went wrong, in words that help, without yt-dlp's advice for people who use yt-dlp.
fn said(e: &str) -> String {
    let low = e.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| low.contains(w));
    if has(&["no space left", "disk full", "os error 28"]) { return "Your phone is full. Make some room and try again".into(); }
    if lumen::yt::wants_sign_in(e) { return "YouTube wants you to sign in first (Music, the person at the top)".into(); }
    if has(&["private video"]) { return "This video is private".into(); }
    if has(&["video unavailable", "has been removed", "no longer available", "account associated with this video has been terminated"]) { return "This video isn't there any more".into(); }
    if has(&["not available in your country", "geo restrict", "blocked it in your country"]) { return "This isn't available in your country".into(); }
    if has(&["premieres in", "live event will begin"]) { return "This hasn't started yet".into(); }
    if has(&["failed to extract any player response", "requested format is not available", "nsig extraction failed"]) { return "YouTube didn't hand it over. Try again in a while".into(); }
    if has(&["name resolution", "failed to resolve", "dns error", "timed out", "connection reset", "connection refused", "network is unreachable", "error sending request"]) { return "The connection was lost. Try again".into(); }
    if has(&["http error 403", "403 forbidden", "(403)"]) { return "The site refused it (403). Try again later".into(); }
    if has(&["http error 404", "404 not found", "http error 410", "(404)"]) { return "It isn't there any more (404)".into(); }
    if has(&["http error 429", "too many requests"]) { return "The site says: too many at once. Try again in a few minutes".into(); }
    let t = e.lines().next().unwrap_or("").split("; please report this issue").next().unwrap_or("").trim_start_matches("ERROR: ").trim();
    // ("[site] id: what happened")
    let t = match t.strip_prefix('[').and_then(|t| t.split_once("] ")) { Some((_, r)) => r.split_once(": ").filter(|(id, _)| !id.contains(' ')).map(|x| x.1).unwrap_or(r), None => t };
    t.trim().to_string()
}

/// "Goes by itself in 2 days".
fn goes(at: i64) -> String {
    let left = at - lumen::db::now();
    if left < 86_400 { "Goes by itself within a day".into() } else { format!("Goes by itself in {} days", (left + 43_200) / 86_400) }
}
/// How it is with a torrent, and what you can do with it.
fn details(ui: &AppWindow, i: usize) {
    let Some((hash, src, _)) = TORRENTS.with(|t| t.borrow().get(i).cloned()) else { return };
    let (Some(e), false) = (engine(), hash.starts_with("loose:")) else { return };
    let Some(v) = lumen::torrent::about(&e.app, &hash) else { return };
    let n = |k: &str| v[k].as_u64().unwrap_or(0);
    let kept = n("total") == 0 && n("kept_of") > 0;
    let mut l = vec![if kept { format!("Only what you watched is here: {} of {}", size(n("kept")), size(n("kept_of"))) } else { format!("{} of {} is here", size(n("done")), size(n("total"))) }];
    match n("found").max(n("connected")) { 0 => {} 1 => l.push("1 person shares it".into()), f => l.push(format!("Connected to {} of the {f} people who share it", n("connected"))) }
    if n("uploaded") > 0 { l.push(format!("You gave others {}, {:.1} times what you got", size(n("uploaded")), v["ratio"].as_f64().unwrap_or(0.0))); }
    if v["goes"].as_i64().unwrap_or(0) > 0 { l.push(format!("{}. It stays in your list", goes(v["goes"].as_i64().unwrap_or(0)))); }
    use crate::menu::row;
    let ic = ui.global::<crate::Icons>();
    let mut rows = vec![];
    if src.is_some() { rows.push(row("open", ic.get_play_arrow(), "Open it")); }
    if kept { rows.push(row("rest", ic.get_download(), "Download all of it")); }
    rows.push(row("share", ic.get_share(), "Share the link"));
    rows.push(row("copy", ic.get_content_paste(), "Copy the link"));
    let link = v["link"].as_str().unwrap_or("").to_string();
    crate::menu::read(ui, v["name"].as_str().unwrap_or("Torrent"), "", &l.join("\n"), rows, move |ui, k| match k {
        "open" => { if let Some(s) = src { crate::detail::open(ui, s); } }
        "rest" => { lumen::torrent::get_rest(&e.app, &hash, None); soon(&ui.as_weak()); }
        "share" => { if !crate::jvm::share_text(&link) { crate::toast(ui.as_weak(), "Sharing only works on the phone".into()); } }
        _ => { crate::jvm::set_clipboard(&link); crate::toast(ui.as_weak(), "Copied".into()); }
    });
}

fn job_row(j: &lumen::jobs::Job, engine: &lumen::Embedded, of: &Of) -> Job {
    let pct = j.progress / 100.0;
    let wait = if j.status == "queued" { lumen::jobs::waits_for(&engine.app, j) } else { String::new() };
    let far = format!("{:.0}%{}", j.progress, if j.size > 0 { format!(" of {}", size(j.size)) } else { String::new() });
    let line = match j.status.as_str() {
        "queued" if lumen::jobs::must_wait(&wait) => wait.clone(),
        "queued" => if wait.is_empty() { if j.stage.starts_with("The connection") { j.stage.clone() } else { "Waiting".to_string() } } else { format!("{wait}. Tap the arrow to start now") },
        "paused" => format!("Paused · {}", far),
        "running" => {
            let mut p = vec![far];
            if !j.stage.is_empty() && j.stage != "download" && j.stage != "downloading" { p.push(j.stage.clone()); }
            if !j.speed.is_empty() { p.push(if j.lines > 1 && lumen::yt::video_id(&j.url).is_none() { format!("{} over {} lines", j.speed, j.lines) } else { j.speed.clone() }); }
            if !j.eta.is_empty() { p.push(lumen::measure::left(&j.eta)); }
            p.join(" · ")
        }
        "error" => if j.error.is_empty() { "Failed".into() } else { said(&j.error) },
        "cancelled" => "Cancelled".into(),
        _ if j.preset.starts_with(lumen::ears::TAG) => format!("Finished · {}. In the player's subtitles", j.stage),
        _ if j.kind == "bulk" => j.stage.clone(),
        _ if j.kind == "export" => format!("Saved in {}", folder_of(&j.out).replace('/', " → ")),
        _ if j.size > 0 => format!("Finished · {}", size(j.size)),
        _ => "Finished".into(),
    };
    let can_open = j.status == "done" && j.item_id.is_some();
    Job { group: 0, open: false, inside: false, id: j.id as i32, kind: of.kind.as_str().into(), title: of.title.as_str().into(), line: line.into(), status: j.status.as_str().into(), pct, can_open, can_share: j.status == "done" && j.kind == "export" && folder_of(&j.out) != j.out, waits: !wait.is_empty() && !lumen::jobs::must_wait(&wait) }
}

thread_local! {
    /// The rows that stand for several: which list and what they're of, and the jobs. A row's number is -1 - its place here.
    static GROUPS: RefCell<Vec<(String, Vec<u64>)>> = const { RefCell::new(Vec::new()) };
}
static OPEN: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);

/// More than three of one show, manga or playlist: one row for all of them, that opens when you tap it.
fn grouped(which: &str, rows: Vec<(Job, Of)>, done: &std::collections::HashMap<String, usize>, groups: &mut Vec<(String, Vec<u64>)>) -> Vec<Job> {
    let mut many: std::collections::HashMap<&str, usize> = Default::default();
    for (_, o) in &rows { if !o.group.is_empty() { *many.entry(o.group.as_str()).or_default() += 1; } }
    let many: std::collections::HashSet<String> = many.into_iter().filter(|m| m.1 > 3).map(|m| m.0.to_string()).collect();
    let mut out: Vec<Job> = vec![];
    let mut seen = std::collections::HashSet::new();
    for (j, o) in &rows {
        if !many.contains(&o.group) { out.push(j.clone()); continue; }
        if !seen.insert(o.group.clone()) { continue; }
        let all: Vec<&(Job, Of)> = rows.iter().filter(|r| r.1.group == o.group).collect();
        let n = all.len();
        let key = format!("{which}:{}", o.group);
        let open = OPEN.lock().contains(&key);
        groups.push((key, all.iter().map(|r| r.0.id as u64).collect()));
        let has = |s: &str| all.iter().any(|r| r.0.status == s);
        let waits = !has("running") && all.iter().all(|r| r.0.waits || r.0.status == "paused") && all.iter().any(|r| r.0.waits);
        let status = match which { "active" => if has("running") { "running" } else if has("queued") { "queued" } else { "paused" }, _ => j.status.as_str() };
        let had = done.get(&o.group).copied().unwrap_or(0);
        let line = match which {
            "active" => match all.iter().find(|r| r.0.status == "running") {
                Some(r) => format!("{n} to go · {}, {:.0}%", r.1.inside, r.0.pct.max(0.0) * 100.0),
                None if status == "paused" => format!("Paused · {n} to go"),
                None if waits => format!("{} · {n} to go. Tap the arrow to start now", all.iter().find(|r| r.0.waits).map(|r| r.0.line.split(". Tap").next().unwrap_or("").to_string()).unwrap_or_default()),
                None => format!("{} · {n} to go", all[0].0.line),
            },
            "failed" => format!("{n} didn't work. {}", j.line),
            _ => format!("{n} finished"),
        };
        let pct = (had as f32 + all.iter().map(|r| r.0.pct.max(0.0)).sum::<f32>()) / (had + n) as f32;
        out.push(Job { id: -(groups.len() as i32), kind: j.kind.clone(), title: o.name.as_str().into(), line: line.into(), status: status.into(), pct, can_open: true, can_share: false, waits, group: n as i32, open, inside: false });
        if open { out.extend(all.iter().map(|r| Job { title: r.1.inside.as_str().into(), inside: true, can_open: r.0.can_open, ..r.0.clone() })); }
    }
    out
}
/// The jobs behind a row.
fn behind(id: i32) -> Vec<u64> { if id >= 0 { vec![id as u64] } else { GROUPS.with(|g| g.borrow().get((-1 - id) as usize).map(|g| g.1.clone())).unwrap_or_default() } }

/// The rows of a list that's already there, one by one: a new list would lose the tap that's under your finger. Some = it wasn't there yet.
pub fn update_rows<T: Clone + PartialEq + 'static>(m: ModelRc<T>, rows: Vec<T>) -> Option<ModelRc<T>> {
    let Some(old) = m.as_any().downcast_ref::<VecModel<T>>() else { return Some(model(rows)) };
    while old.row_count() > rows.len() { old.remove(old.row_count() - 1); }
    for (i, r) in rows.into_iter().enumerate() { if i >= old.row_count() { old.push(r); } else if old.row_data(i).as_ref() != Some(&r) { old.set_row_data(i, r); } }
    None
}

pub fn wire(ui: &AppWindow) {
    let ds = ui.global::<DownloadsState>();
    let w = ui.as_weak();
    ds.on_show(move || { if let Some(ui) = w.upgrade() { show(&ui); } });
    let call = |path: String| {
        let Some(engine) = engine() else { return };
        crate::rt().spawn(async move { let _ = engine.call("POST", &path, None).await; });
    };
    let each = |ids: Vec<u64>, what: &'static str, w: slint::Weak<AppWindow>| {
        let Some(engine) = engine() else { return };
        crate::rt().spawn(async move {
            for id in ids { let _ = engine.call("POST", &format!("/api/jobs/{id}/{what}"), None).await; }
            let _ = slint::invoke_from_event_loop(move || soon(&w));
        });
    };
    let w = ui.as_weak();
    ds.on_pause(move |id| each(behind(id), "pause", w.clone()));
    let w = ui.as_weak();
    ds.on_resume(move |id| each(behind(id), "resume", w.clone()));
    let w = ui.as_weak();
    ds.on_retry(move |id| each(behind(id), "retry", w.clone()));
    let w = ui.as_weak();
    let stop = move |ids: Vec<u64>, w: slint::Weak<AppWindow>| {
        each(ids.clone(), "cancel", w.clone());
        crate::toast_with(w.clone(), if ids.len() == 1 { "Stopped".into() } else { format!("Stopped {} downloads", ids.len()) }, "Undo", move |_| each(ids, "retry", w));
    };
    ds.on_cancel(move |id| {
        let ids = behind(id);
        if ids.len() < 2 { return stop(ids, w.clone()); }
        // (a big thumb shouldn't lose a hundred of them)
        let Some(ui) = w.upgrade() else { return };
        let (n, w) = (ids.len(), w.clone());
        let title = ui.global::<DownloadsState>().get_active().iter().find(|j| j.id == id).map(|j| j.title.to_string()).unwrap_or_default();
        crate::menu::open(&ui, &title, "What's downloaded already stays", vec![crate::menu::danger("stop", ui.global::<crate::Icons>().get_close(), &format!("Stop these {n} downloads"), "")], move |_, _| stop(ids, w));
    });
    let w = ui.as_weak();
    ds.on_remove(move |id| { if let Some(e) = engine() { for i in behind(id) { e.app.jobs.remove(i); } } soon(&w); });
    let w = ui.as_weak();
    ds.on_unfold(move |id| {
        let Some(key) = GROUPS.with(|g| g.borrow().get((-1 - id).max(0) as usize).map(|g| g.0.clone())) else { return };
        { let mut o = OPEN.lock(); if !o.remove(&key) { o.insert(key); } }
        if let Some(ui) = w.upgrade() { refresh(&ui, false); }
    });
    let w = ui.as_weak();
    ds.on_start_all(move || {
        let Some(e) = engine() else { return };
        each(e.app.jobs.snapshot().iter().filter(|j| j.status == "queued" && !{ let w = lumen::jobs::waits_for(&e.app, j); w.is_empty() || lumen::jobs::must_wait(&w) }).map(|j| j.id).collect(), "resume", w.clone());
    });
    let w = ui.as_weak();
    ds.on_clear_failed(move || { if let Some(e) = engine() { for i in e.app.jobs.ids_with(&["error"]) { e.app.jobs.remove(i); } } soon(&w); });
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
        if ui.global::<DownloadsState>().get_torrents().row_data(id as usize).is_some_and(|t| t.id == id && (t.kind == "torrent" || t.kind == "loose")) {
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
        call(match hash.strip_prefix("loose:") { Some(h) => format!("/api/torrents/{h}/again"), None => format!("/api/torrents/{hash}/{}", if paused { "resume" } else { "pause" }) });
        soon(&w);
    });
    let w = ui.as_weak();
    ds.on_torrent_rest(move |i| {
        let Some((hash, _, _)) = TORRENTS.with(|t| t.borrow().get(i as usize).cloned()) else { return };
        call(format!("/api/torrents/{hash}/rest"));
        soon(&w);
    });
    let w = ui.as_weak();
    ds.on_torrent_forget(move |i| {
        let Some((hash, _, _)) = TORRENTS.with(|t| t.borrow().get(i as usize).cloned()) else { return };
        call(format!("/api/torrents/{}/forget", hash.trim_start_matches("loose:")));
        soon(&w);
    });
    let w = ui.as_weak();
    ds.on_torrent_details({ let w = w.clone(); move |i| { if let Some(ui) = w.upgrade() { details(&ui, i as usize); } } });
    ds.on_torrent_about(|i| ABOUT.with(|a| *a.borrow_mut() = TORRENTS.with(|t| t.borrow().get(i as usize).map(|t| t.0.clone())).unwrap_or_default()));
    ds.on_torrent_remove(move |files| {
        let hash = ABOUT.with(|a| std::mem::take(&mut *a.borrow_mut()));
        if hash.is_empty() { return; }
        let Some(engine) = engine() else { return };
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("DELETE", &format!("/api/torrents/{hash}?files={files}"), None).await {
                Ok(_) => crate::toast(w.clone(), if files { "Torrent and its files removed".into() } else { "Torrent removed, files kept".into() }),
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
        let Some(ui) = w.upgrade().filter(|_| crate::smooth::on_screen()) else { return };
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
        let (mut active, mut failed, mut finished) = (vec![], vec![], vec![]);
        let mut done: std::collections::HashMap<String, usize> = Default::default();
        let all = engine.app.jobs.snapshot();
        // (how many of a show are finished since the oldest that's still going)
        let since = all.iter().filter(|j| matches!(j.status.as_str(), "running" | "queued" | "paused")).map(|j| j.created).min().unwrap_or(i64::MAX);
        for j in all.iter() {
            let o = of(j, &engine);
            let r = job_row(j, &engine, &o);
            match j.status.as_str() {
                "running" | "queued" | "paused" => active.push((r, o)),
                "error" => failed.push((r, o)),
                "cancelled" => {}
                // (finding the sources worked: the episodes themselves are here)
                "done" if j.kind == "bulk" && !j.stage.contains("not found in the quality") => {}
                s => { if s == "done" && j.created >= since - 5 && !o.group.is_empty() { *done.entry(o.group.clone()).or_default() += 1; } finished.push((r, o)); }
            }
        }
        // What's running first, then what's next, then paused; what's finished: the last one first.
        active.sort_by_key(|(j, _)| match j.status.as_str() { "running" => 0, "queued" => 1, _ => 2 });
        failed.reverse();
        finished.reverse();
        let (n_active, n_failed) = (active.len() as i32, failed.len() as i32);
        let any = |f: &dyn Fn(&Job) -> bool| active.iter().any(|(j, _)| f(j));
        let (any_running, any_paused, any_waits) = (any(&|j| j.status != "paused"), any(&|j| j.status == "paused"), any(&|j| j.waits));
        let jobs = active.iter().filter(|(j, _)| j.status != "paused").count() as i32;   // (the torrents are added below)
        let mut groups = vec![];
        let active = grouped("active", active, &done, &mut groups);
        let failed = grouped("failed", failed, &done, &mut groups);
        let finished = grouped("finished", finished, &done, &mut groups);
        let night = lumen::jobs::night_wait(&engine.app).map(|h| lumen::jobs::night_words(&engine.app, h));
        let no_vpn = engine.app.torrents.blocked.load(std::sync::atomic::Ordering::Relaxed);
        let torrents = engine.call("GET", "/api/torrents", None).await.unwrap_or(Value::Null);
        let held: std::collections::HashSet<String> = torrents.as_array().into_iter().flatten().filter_map(|t| t["hash"].as_str()).filter(|h| lumen::jobs::torrent_waits_wifi(&engine.app, h)).map(String::from).collect();
        let storage = if with_storage { engine.call("GET", "/api/storage", None).await.ok() } else { None };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let ds = ui.global::<DownloadsState>();
            (ds.set_any_running(any_running), ds.set_any_paused(any_paused), ds.set_any_waits(any_waits), ds.set_active_count(n_active), ds.set_failed_count(n_failed));
            GROUPS.with(|g| *g.borrow_mut() = groups);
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
                let loose = t["loose"] == true;
                let status = if state == "looking" { "looking" } else if no_vpn && !finished && !loose { "paused" } else if !err.is_empty() || state == "error" || state == "missing" { "error" } else if finished { "done" } else if paused { "paused" } else { "running" };
                // A movie or episode that was only watched: what you've seen of it stays, the rest isn't fetched.
                let (kept, of) = (t["kept"].as_u64().unwrap_or(0), t["kept_of"].as_u64().unwrap_or(0));
                let status = if total == 0 && of > 0 && status != "error" { "kept" } else { status };
                let waits = status == "paused" && !no_vpn && !finished && night.is_some() && t["auto_paused"] == true;
                let line = match status {
                    "kept" => {
                        let now = if state == "live" && t["down_mbps"].as_f64().is_some_and(|x| x >= 0.05) { format!("Watching, {} · ", speed(&t["down_mbps"])) } else { String::new() };
                        format!("{now}{} of {} is here from watching{}", size(kept), size(of), match t["goes"].as_i64().unwrap_or(0) { 0 => String::new(), g => format!(". {}", goes(g).replace(" by itself", "")) })
                    }
                    "looking" => "Finding people who share it…".to_string(),
                    "error" => if err.is_empty() { "Not running".to_string() } else { err.to_string() },
                    "paused" if no_vpn => if total > 0 { format!("Waiting for your VPN · {} of {}", size(done), size(total)) } else { "Waiting for your VPN".to_string() },
                    "paused" if t["full"] == true && t["auto_paused"] == true => format!("{} · {} of {}", lumen::jobs::PHONE_FULL, size(done), size(total)),
                    "paused" if waits => format!("{} · {} of {}. Tap the arrow to start now", night.as_deref().unwrap_or(""), size(done), size(total)),
                    "paused" if held.contains(t["hash"].as_str().unwrap_or("")) && t["auto_paused"] == true => format!("Waiting for Wi-Fi · {} of {}", size(done), size(total)),
                    "paused" => format!("Paused · {} of {}", size(done), size(total)),
                    "done" if paused => format!("Finished · {}", size(total)),
                    "done" => format!("{} · sharing back {}", size(total), speed(&t["up_mbps"])),
                    _ => {
                        let mut p = vec![format!("{} of {}", size(done), size(total))];
                        p.push(speed(&t["down_mbps"]));
                        p.push(match t["peers"].as_u64().unwrap_or(0) { 0 => "looking for people who share it".into(), 1 => "from 1 person".into(), n => format!("from {n} people") });
                        if let Some(e) = t["eta"].as_str() { p.push(e.to_string()); }
                        p.join(" · ")
                    }
                };
                meta.push((format!("{}{}", if loose { "loose:" } else { "" }, t["hash"].as_str().unwrap_or("")), t["source_id"].as_i64(), paused));
                Job {
                    id: i as i32, kind: if loose { "loose" } else { "torrent" }.into(), title: t["name"].as_str().unwrap_or("Torrent").into(), line: line.into(),
                    status: status.into(), pct: if status == "kept" { kept as f32 / of as f32 } else if total > 0 { done as f32 / total as f32 } else { -1.0 }, can_open: t["source_id"].is_i64(), can_share: false, waits, group: 0, open: false, inside: false,
                }
            }).collect();
            TORRENTS.with(|t| *t.borrow_mut() = meta);
            ds.set_count(jobs + rows.iter().filter(|r| r.status == "running").count() as i32);
            if let Some(m) = update_rows(ds.get_torrents(), rows) { ds.set_torrents(m); }
            if let Some(s) = storage {
                let free = s["free"].as_u64().unwrap_or(0);
                let total = s["total"].as_u64().unwrap_or(0);
                let used = crate::storage::all_of(&s);
                ds.set_storage_line(if total > 0 { format!("{} free · Lumen uses {}", size(free), size(used)) } else { format!("Lumen uses {}", size(used)) }.into());
                ds.set_storage_used(if total > 0 { 1.0 - free as f32 / total as f32 } else { 0.0 });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn errors_in_words() {
        assert_eq!(said("[youtube] okabc000001: Failed to extract any player response; please report this issue on https://x"), "YouTube didn't hand it over. Try again in a while");
        assert_eq!(said("ERROR: [vimeo] 123: The creator said no"), "The creator said no");
        assert_eq!(said("[generic] Something else"), "Something else");
        assert_eq!(said("write: No space left on device (os error 28)"), "Your phone is full. Make some room and try again");
        assert_eq!(said("This source has no pages for that chapter"), "This source has no pages for that chapter");
    }
    fn job(id: i32, status: &str, pct: f32) -> Job { Job { id, status: status.into(), pct, title: format!("t{id}").into(), ..Default::default() } }
    /// Forty chapters are one row; two episodes of a show stay two.
    #[test]
    fn one_row_for_many() {
        let of = |g: &str, n: i32| Of { group: g.into(), name: format!("Name {g}"), inside: format!("Chapter {n}"), ..Default::default() };
        let mut rows: Vec<(Job, Of)> = vec![(job(1, "running", 0.5), of("a", 1)), (job(9, "queued", 0.0), of("b", 1)), (job(10, "queued", 0.0), of("b", 2))];
        rows.extend((2..5).map(|n| (job(n, "queued", 0.0), of("a", n))));
        let (mut g, done) = (vec![], [("a".to_string(), 6)].into_iter().collect());
        let out = grouped("test", rows.clone(), &done, &mut g);
        assert_eq!(out.iter().map(|j| (j.id, j.group)).collect::<Vec<_>>(), [(-1, 4), (9, 0), (10, 0)]);
        assert_eq!(g[0].1, [1, 2, 3, 4]);
        let out = grouped("active", rows, &done, &mut vec![]);
        assert_eq!((out[0].line.as_str(), out[0].status.as_str(), out[0].pct), ("4 to go · Chapter 1, 50%", "running", 0.65));
    }
}

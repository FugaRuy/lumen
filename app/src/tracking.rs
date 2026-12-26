//! "Tracking" of a manga or show (app/ui/track.slint): its status, progress and score on AniList and MyAnimeList, and which
//! title it is there. Titles with the very same name are found by themselves (src/track.rs of the engine, `find_itself`).
use crate::{AppWindow, TrackHit, TrackState, TrackSvc};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct St { source: i64, kind: String, links: Vec<Value>, services: Vec<(String, String)>, found: Vec<Value>, turn: u64 }
thread_local! { static ST: RefCell<St> = RefCell::new(St::default()); }
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { ST.with(|s| f(&mut s.borrow_mut())) }
fn engine() -> Option<std::sync::Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
const STATUS: [&str; 5] = ["current", "completed", "paused", "dropped", "planning"];

/// Is there something to track with? (Only then it's in the menus.)
pub fn there(app: &lumen::App) -> bool { lumen::track::connected(app, "anilist") || lumen::track::connected(app, "mal") }

pub fn open(ui: &AppWindow, source: i64, title: &str) {
    with(|s| *s = St { source, turn: s.turn + 1, ..Default::default() });
    let t = ui.global::<TrackState>();
    t.set_title(title.into());
    t.set_finding("".into());
    t.set_services(ModelRc::default());
    t.set_open(true);
    load(ui, true);
}
pub fn back(ui: &AppWindow) -> bool {
    let t = ui.global::<TrackState>();
    if !t.get_open() { return false; }
    if t.get_finding().is_empty() { t.set_open(false); } else { t.set_finding("".into()); }
    ui.invoke_focus_keys();
    true
}

/// `find`: not on one of them yet: its name is looked for there first.
fn load(ui: &AppWindow, find: bool) {
    let Some(e) = engine() else { return };
    let (source, turn) = with(|s| (s.source, s.turn));
    let t = ui.global::<TrackState>();
    t.set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        for again in [find, false] {
            let v = e.call("GET", &format!("/api/track/links/{source}"), None).await.unwrap_or(Value::Null);
            let more = again && v["links"].as_array().is_some_and(|l| l.len() < 2);
            let done = w.upgrade_in_event_loop(move |ui| show(&ui, &v, turn, more));
            if done.is_err() || !more { return; }
            lumen::track::find_itself(&e.app, source).await;
        }
    });
}
fn show(ui: &AppWindow, v: &Value, turn: u64, more: bool) {
    if with(|s| s.turn) != turn { return; }
    let t = ui.global::<TrackState>();
    let text = |x: &Value, k: &str| x[k].as_str().unwrap_or("").to_string();
    let links = v["links"].as_array().cloned().unwrap_or_default();
    let services: Vec<(String, String)> = v["services"].as_array().into_iter().flatten().filter(|s| s["connected"] == true && s["id"] != "trakt").map(|s| (text(s, "id"), text(s, "name"))).collect();
    let manga = v["kind"] == "manga";
    let rows: Vec<TrackSvc> = services.iter().flat_map(|(id, name)| {
        let mine: Vec<&Value> = links.iter().filter(|l| l["service"] == id.as_str()).collect();
        let one = |l: Option<&Value>| match l {
            None => TrackSvc { svc: id.as_str().into(), name: name.as_str().into(), status: -1, ..Default::default() },
            Some(l) => TrackSvc {
                svc: id.as_str().into(), name: name.as_str().into(), link: l["id"].as_i64().unwrap_or(0) as i32, title: text(l, "title").into(),
                status: STATUS.iter().position(|s| *s == l["status"] || *s == "current" && l["status"] == "repeating").map_or(-1, |i| i as i32),
                progress: l["progress"].as_f64().unwrap_or(0.0) as i32, total: l["total"].as_i64().unwrap_or(0) as i32, score: l["score"].as_f64().unwrap_or(0.0).round() as i32,
                said: if !text(l, "error").is_empty() { lumen::words::clear(&text(l, "error")) } else if l["waiting"] == true { "Will be sent in a moment".into() } else { String::new() }.into(),
            },
        };
        if mine.is_empty() { vec![one(None)] } else { mine.into_iter().map(|l| one(Some(l))).collect() }
    }).collect();
    with(|s| { s.links = links; s.services = services; s.kind = if manga { "manga" } else { "anime" }.into(); });
    t.set_unit(if manga { "Chapters read" } else { "Episodes watched" }.into());
    t.set_statuses(ModelRc::from(Rc::new(VecModel::from([if manga { "Reading" } else { "Watching" }, "Finished", "Paused", "Dropped", "Planned"].map(slint::SharedString::from).to_vec()))));
    t.set_busy(more);
    t.set_services(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn search(ui: &AppWindow) {
    let t = ui.global::<TrackState>();
    let (q, svc) = (t.get_query().trim().to_string(), t.get_finding().to_string());
    let Some(e) = engine() else { return };
    if q.is_empty() { return; }
    ui.invoke_focus_keys();
    t.set_busy(true);
    t.set_note("".into());
    t.set_hits(ModelRc::default());
    let (kind, turn) = with(|s| { s.turn += 1; s.found.clear(); (s.kind.clone(), s.turn) });
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = lumen::track::search(&e.app, &svc, &kind, &q).await;
        let _ = w.upgrade_in_event_loop(move |ui| {
            if with(|s| s.turn) != turn { return; }
            let t = ui.global::<TrackState>();
            t.set_busy(false);
            match r {
                Ok(v) => {
                    let l = v.as_array().cloned().unwrap_or_default();
                    if l.is_empty() { t.set_note(format!("Nothing there called “{q}”. Try the Japanese name, or fewer words.").into()); }
                    t.set_hits(ModelRc::from(Rc::new(VecModel::from(l.iter().map(hit).collect::<Vec<_>>()))));
                    with(|s| s.found = l);
                }
                Err(e) => t.set_note(lumen::words::clear(&e.to_string()).into()),
            }
        });
    });
}
fn hit(m: &Value) -> TrackHit {
    let f = m["format"].as_str().unwrap_or("").to_lowercase().replace('_', " ");
    let f = match f.as_str() { "tv" => "TV".to_string(), "ova" => "OVA".into(), "ona" => "Online".into(), "one shot" => "One-shot".into(), f => f.chars().next().map(|c| c.to_uppercase().collect::<String>() + &f[c.len_utf8()..]).unwrap_or_default() };
    let mut d = vec![f, m["year"].as_i64().map(|y| y.to_string()).unwrap_or_default(), m["total"].as_i64().filter(|n| *n > 0).map(|n| format!("{n} {}", if m["url"].as_str().is_some_and(|u| u.contains("/manga/")) { "chapters" } else { "episodes" })).unwrap_or_default()];
    if m["alt"].is_string() && m["alt"] != m["title"] { d.push(m["alt"].as_str().unwrap_or("").into()); }
    d.retain(|x| !x.is_empty());
    TrackHit { title: m["title"].as_str().unwrap_or("").into(), sub: d.join(" · ").into() }
}

/// Something in the list changed: shown at once, sent a moment after the last tap.
fn change(ui: &AppWindow, link: i32, f: impl FnOnce(&mut TrackSvc)) {
    let t = ui.global::<TrackState>();
    let rows = t.get_services();
    let Some((i, mut r)) = rows.iter().enumerate().find(|x| x.1.link == link) else { return };
    f(&mut r);
    r.said = "".into();
    rows.set_row_data(i, r);
    thread_local! { static SOON: slint::Timer = slint::Timer::default(); }
    let w = ui.as_weak();
    SOON.with(|s| s.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(700), move || {
        let (Some(ui), Some(e)) = (w.upgrade(), engine()) else { return };
        let Some(r) = ui.global::<TrackState>().get_services().iter().find(|x| x.link == link) else { return };
        let b = json!({ "status": STATUS.get(r.status.max(0) as usize), "progress": r.progress, "score": r.score });
        let w = ui.as_weak();
        crate::rt().spawn(async move {
            if let Err(x) = e.call("POST", &format!("/api/track/link/{link}"), Some(b)).await { crate::toast(w.clone(), format!("Not sent yet: {}", lumen::words::clear(&x.to_string()))); }
            let _ = w.upgrade_in_event_loop(|ui| if ui.global::<TrackState>().get_open() { load(&ui, false); });
        });
    }));
}

pub fn wire(ui: &AppWindow) {
    let t = ui.global::<TrackState>();
    macro_rules! on { ($on:ident, |$ui:ident $(, $a:ident)*| $b:expr) => {{ let w = ui.as_weak(); t.$on(move |$($a),*| { if let Some($ui) = w.upgrade() { let $ui = &$ui; $b; } }); }} }
    on!(on_close, |ui| { ui.global::<TrackState>().set_open(false); ui.invoke_focus_keys(); });
    on!(on_find, |ui, svc| {
        let t = ui.global::<TrackState>();
        t.set_finding_name(with(|s| s.services.iter().find(|x| x.0 == svc.as_str()).map(|x| x.1.clone())).unwrap_or_default().into());
        t.set_query(t.get_title());
        t.set_finding(svc);
        search(ui);
    });
    on!(on_search, |ui| search(ui));
    on!(on_pick, |ui, i| {
        let t = ui.global::<TrackState>();
        let (Some(m), Some(e)) = (with(|s| s.found.get(i as usize).cloned()), engine()) else { return };
        let b = json!({ "source": with(|s| s.source), "season": -1, "service": t.get_finding().as_str(), "remote": m });
        t.set_finding("".into());
        t.set_busy(true);
        let w = ui.as_weak();
        crate::rt().spawn(async move {
            match e.call("POST", "/api/track/links", Some(b)).await {
                Ok(v) => match v["marked"].as_i64().unwrap_or(0) { 0 => {} 1 => crate::toast(w.clone(), "1 more is marked: you had finished it there".into()), n => crate::toast(w.clone(), format!("{n} more are marked: you had finished them there")) },
                Err(x) => crate::toast(w.clone(), lumen::words::clear(&x.to_string())),
            }
            let _ = w.upgrade_in_event_loop(|ui| { load(&ui, false); crate::read::refresh(&ui); });
        });
    });
    on!(on_set_status, |ui, link, i| change(ui, link, |r| { r.status = i; if i == 1 && r.total > 0 { r.progress = r.total; } }));
    on!(on_step, |ui, link, what, by| change(ui, link, |r| if what == "score" { r.score = (r.score + by).clamp(0, 10); } else { r.progress = (r.progress + by).max(0); if r.total > 0 { r.progress = r.progress.min(r.total); } }));
    on!(on_stop, |ui, link| {
        let Some(e) = engine() else { return };
        let w = ui.as_weak();
        crate::rt().spawn(async move { let _ = e.call("DELETE", &format!("/api/track/link/{link}"), None).await; let _ = w.upgrade_in_event_loop(|ui| load(&ui, false)); });
    });
    on!(on_web, |ui, link| { let _ = ui; if let Some(u) = with(|s| s.links.iter().find(|l| l["id"] == link).and_then(|l| l["url"].as_str().map(String::from))).filter(|u| u.starts_with("http")) { crate::jvm::open_url(&u); } });
}

// ---------------------------------------------------------------- signing in

static WAITING: parking_lot::Mutex<Option<(String, String)>> = parking_lot::Mutex::new(None);
/// The code Trakt wants to see on its page, for as long as you're connecting.
pub fn code(svc: &str) -> Option<String> { WAITING.lock().as_ref().filter(|w| w.0 == svc && !w.1.is_empty()).map(|w| w.1.clone()) }
/// Its page is open in the browser: looks every two seconds whether you're through, for ten minutes.
pub fn wait(ui: slint::Weak<AppWindow>, svc: String, code: String) {
    *WAITING.lock() = Some((svc.clone(), code));
    crate::rt().spawn(async move {
        let Some(e) = engine() else { return };
        let of = |v: &Value| v["services"].as_array().into_iter().flatten().find(|s| s["id"] == svc.as_str()).cloned().unwrap_or(Value::Null);
        for _ in 0..300 {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            if WAITING.lock().as_ref().is_none_or(|w| w.0 != svc) { return; }
            let s = of(&e.call("GET", "/api/track", None).await.unwrap_or(Value::Null));
            let bad = s["error"].as_str().unwrap_or("").to_string();
            if s["connected"] == true { crate::toast(ui.clone(), format!("{} is connected{}", s["name"].as_str().unwrap_or(""), s["user"].as_str().filter(|u| !u.is_empty()).map(|u| format!(" as {u}")).unwrap_or_default())); }
            else if bad.is_empty() { continue; } else { crate::toast(ui.clone(), bad); }
            break;
        }
        *WAITING.lock() = None;
        crate::settings::reload(ui);
    });
}
/// The browser sent you back to Lumen: "lumen://track/anilist#…".
pub fn returned(ui: &AppWindow, link: String) {
    let Some(e) = engine() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        match lumen::track::returned(&e.app, &link).await {
            Ok((name, user)) => crate::toast(w.clone(), format!("{name} is connected{}", if user.is_empty() { String::new() } else { format!(" as {user}") })),
            Err(x) => crate::toast(w.clone(), lumen::words::clear(&x.to_string())),
        }
        *WAITING.lock() = None;
        crate::settings::reload(w);
    });
}

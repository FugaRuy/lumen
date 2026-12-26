//! Subtitles from outside the video, for the player: puts them on by themselves in your language, and "Find more". A part of
//! player.rs. (Which there are, and getting them: src/subs.rs of the engine.)
use super::*;
use lumen::subs::{code, wanted};
use serde_json::{json, Value};

/// One that came with the video or was kept for it.
#[derive(Clone, Default)]
pub struct Outside { pub path: String, pub lang: String, pub title: String }
pub fn list(v: &Value) -> Vec<Outside> {
    let s = |x: &Value, k: &str| x[k].as_str().unwrap_or("").to_string();
    v.as_array().into_iter().flatten().filter(|x| x["path"].is_string()).map(|x| Outside { path: s(x, "path"), lang: s(x, "lang"), title: s(x, "title") }).collect()
}

fn tracks(m: &Mpv) -> Vec<Value> {
    let l: Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    l.as_array().into_iter().flatten().filter(|t| t["type"] == "sub").cloned().collect()
}
fn off() -> bool { crate::settings::local()["subs_off"] == true }
fn add(m: &Mpv, x: &Outside, on: bool) {
    if let Some(t) = tracks(m).iter().find(|t| t["external-filename"] == x.path.as_str()) { if on { let _ = m.set("sid", &t["id"].to_string()); } return; }
    // (what mpv doesn't know a language for stays without one: an empty title too)
    let _ = m.command(&["sub-add", &x.path, if on { "select" } else { "auto" }, &x.title, &x.lang]);
}
/// Does this track help you: your language, and all of what's said?
fn good(t: &Value, lang: &str) -> bool { t["forced"] != true && t["title"] != "only foreign lines" && code(t["lang"].as_str().unwrap_or("")) == lang || t["lang"].is_null() && t["title"].as_str().is_some_and(|x| code(x) == lang) }
fn yours() -> Vec<&'static str> {
    let Some(e) = crate::ENGINE.get() else { return vec!["en"] };
    let first = code(&CHOSEN.lock().sub);
    let mut v = wanted(&e.app);
    if !first.is_empty() { v.retain(|l| *l != first); v.insert(0, first); }
    v
}
/// Puts one in your language on, if there is one. (The player only does that by itself for those inside the video.)
fn settle(m: &Mpv) -> bool {
    let l = tracks(m);
    let on = l.iter().find(|t| t["selected"] == true);
    for lang in yours() {
        if on.is_some_and(|t| good(t, lang)) { return true; }
        // (a plain one before one with every sound written out)
        let mut fit: Vec<&Value> = l.iter().filter(|t| good(t, lang)).collect();
        fit.sort_by_key(|t| t["title"].as_str().is_some_and(|t| { let t = t.to_lowercase(); t.contains("sounds described") || t.contains("sdh") }));
        if let Some(t) = fit.first() { let _ = m.set("sid", &t["id"].to_string()); return true; }
    }
    // One that doesn't say which language it's in is most likely the one.
    let dumb = |t: &&Value| t["forced"] != true && code(t["lang"].as_str().unwrap_or("")).is_empty() && code(t["title"].as_str().unwrap_or("")).is_empty();
    if on.is_some_and(|t| dumb(&t)) { return true; }
    if let Some(t) = l.iter().find(dumb) { let _ = m.set("sid", &t["id"].to_string()); return true; }
    false
}

/// The video is open: the ones that came with it are added, and if none is in your language, one is looked for.
pub fn loaded(ui: slint::Weak<AppWindow>, m: Arc<Mpv>) {
    let Some(n) = NOW.lock().clone() else { return };
    if n.sound || !n.caps.is_empty() { return; }
    let turn = TURN.load(std::sync::atomic::Ordering::SeqCst);
    crate::rt().spawn(async move {
        let Some(e) = crate::ENGINE.get().cloned() else { return };
        let ask = |b: Value| { let (e, id) = (e.clone(), n.id); async move { e.call("POST", &format!("/api/items/{id}/subs"), Some(b)).await } };
        let mine = yours();
        if n.late != 0.0 { let _ = m.set("sub-delay", &format!("{:.2}", n.late)); }
        for x in &n.subs {
            if !is_turn(turn) { return; }
            // Still on the internet: only yours are gotten (some links bring forty languages). The others stand in the menu.
            if x.path.starts_with("http") {
                if off() || !mine.contains(&code(&x.lang)) { continue; }
                if let Ok(v) = ask(json!({ "do": "take", "url": x.path, "lang": x.lang, "title": x.title, "on": false })).await { if is_turn(turn) { for x in list(&json!([v])) { add(&m, &x, false); } } }
            } else { add(&m, x, !off() && x.path == n.sub_on); }
        }
        if off() || !is_turn(turn) || !n.sub_on.is_empty() || settle(&m) { return; }
        for what in ["inside", "best"] {
            if what == "inside" && n.torrent.is_none() { continue; }
            match ask(json!({ "do": what })).await {
                Ok(v) => {
                    let l = list(&v["list"]);
                    if l.is_empty() { continue; }
                    // (you left, or chose or switched off something in the meantime)
                    if !is_turn(turn) || off() || tracks(&m).iter().any(|t| t["selected"] == true) { return; }
                    for x in &l { add(&m, x, false); }
                    if settle(&m) { let ln = l.first().map(|x| lang_name(&x.lang)).unwrap_or_default(); return crate::toast(ui, format!("{} subtitles {}", if ln.is_empty() { "The".into() } else { ln }, if what == "best" { "found on the internet" } else { "from the same download" })); }
                }
                Err(x) => eprintln!("subtitles: {}", lumen::words::once(&x.to_string())),
            }
        }
    });
}

/// Which one you have on, and how you put it right, is kept with the video.
pub fn remember(path: Option<&str>) {
    let (Some(id), Some(m), Some(e)) = (playing_id(), mpv(), crate::ENGINE.get().cloned()) else { return };
    let mut b = json!({ "do": "on", "late": m.get_f64("sub-delay").unwrap_or(0.0) });
    if let Some(p) = path { b["path"] = json!(p); }
    crate::rt().spawn(async move { let _ = e.call("POST", &format!("/api/items/{id}/subs"), Some(b)).await; });
}

// ---------------------------------------------------------------- "Find more"

#[derive(Default)]
struct Found { item: i64, busy: bool, wrong: String, list: Vec<Value>, taking: Option<usize> }
static FOUND: Mutex<Found> = Mutex::new(Found { item: 0, busy: false, wrong: String::new(), list: vec![], taking: None });

/// Opens the page: looks once for each video.
pub fn find(ui: &AppWindow) {
    let Some(id) = playing_id() else { return };
    { let mut f = FOUND.lock(); if f.item == id && (f.busy || !f.list.is_empty()) { return; } *f = Found { item: id, busy: true, ..Default::default() }; }
    let (w, Some(e)) = (ui.as_weak(), crate::ENGINE.get().cloned()) else { return };
    crate::rt().spawn(async move {
        let r = e.call("GET", &format!("/api/items/{id}/subs"), None).await;
        { let mut f = FOUND.lock(); if f.item != id { return; } f.busy = false; match r { Ok(v) => f.list = v["list"].as_array().cloned().unwrap_or_default(), Err(x) => f.wrong = x.to_string() } }
        let _ = w.upgrade_in_event_loop(|ui| menu::tick(&ui));
    });
}
fn lang_of(x: &Value) -> String { let l = x["lang"].as_str().unwrap_or(""); let n = lang_name(l); if n.is_empty() { "Unknown language".into() } else { n } }
/// The page's rows: ("own" a file, "webget" one of the list, "weblang" another language, "note" words).
pub enum Row { Own, Get(usize, String, String, bool), Lang(String, usize), Note(String) }
pub fn page(lang: &str) -> Vec<Row> {
    let f = FOUND.lock();
    let on = mpv().and_then(|m| tracks(&m).into_iter().find(|t| t["selected"] == true)).and_then(|t| t["external-filename"].as_str().map(String::from)).unwrap_or_default();
    let one = |lang: &str| {
        let of: Vec<(usize, &Value)> = f.list.iter().enumerate().filter(|x| lang_of(x.1) == lang).collect();
        let many = of.len() > 1;
        of.into_iter().enumerate().map(|(n, (i, x))| {
            let own = x["title"].as_str().unwrap_or("");
            let title = if own.is_empty() { if many { format!("{lang} {}", n + 1) } else { lang.to_string() } } else { lumen::links::one_line(own) };
            let mut d: Vec<String> = vec![];
            if f.taking == Some(i) { d.push("Getting it…".into()); } else { if x["exact"] == true { d.push("Made for this very file".into()); } if let Some(b) = x["by"].as_str().filter(|b| !b.is_empty()) { d.push(b.into()); } }
            Row::Get(i, title, d.join(" · "), x["id"].as_str().is_some_and(|k| !k.is_empty() && on.contains(k)))
        }).collect::<Vec<_>>()
    };
    if !lang.is_empty() { return one(lang); }
    let mut v = vec![Row::Own];
    if f.busy { v.push(Row::Note("Looking on the internet…".into())); return v; }
    if !f.wrong.is_empty() { v.push(Row::Note(f.wrong.clone())); return v; }
    if f.list.is_empty() { v.push(Row::Note("Nobody has made subtitles for this one yet.".into())); return v; }
    let mine: Vec<String> = yours().into_iter().map(lang_name).collect();
    for l in &mine { let mut o = one(l); let more = o.len().saturating_sub(12); o.truncate(12); if more > 0 || !o.is_empty() { v.extend(o); } }
    let mut others: Vec<(String, usize)> = vec![];
    for x in &f.list { let l = lang_of(x); if mine.contains(&l) { continue; } match others.iter_mut().find(|o| o.0 == l) { Some(o) => o.1 += 1, None => others.push((l, 1)) } }
    others.sort();
    if v.len() == 1 && !others.is_empty() { v.push(Row::Note(format!("None in {}. There are some in:", mine.join(" or ")))); }
    v.extend(others.into_iter().map(|(l, n)| Row::Lang(l, n)));
    v
}

/// You chose one of the list.
pub fn take(ui: &AppWindow, i: usize) {
    let (Some(id), Some(x), Some(e)) = (playing_id(), { let mut f = FOUND.lock(); if f.taking.is_some() { return; } let x = f.list.get(i).cloned(); if x.is_some() { f.taking = Some(i); } x }, crate::ENGINE.get().cloned()) else { return };
    menu::show(ui);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = e.call("POST", &format!("/api/items/{id}/subs"), Some(json!({ "do": "take", "url": x["url"], "lang": x["lang"], "title": "", "on": true }))).await;
        FOUND.lock().taking = None;
        let _ = w.upgrade_in_event_loop(move |ui| match r { Ok(v) => put_on(&ui, id, &v), Err(x) => { menu::tick(&ui); crate::toast(ui.as_weak(), format!("Couldn't get it: {x}")); } });
    });
}
/// A file you picked on the phone.
pub fn picked(ui: &AppWindow, f: std::path::PathBuf) {
    let (Some(id), Some(e)) = (playing_id(), crate::ENGINE.get().cloned()) else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = e.call("POST", &format!("/api/items/{id}/subs"), Some(json!({ "do": "own", "file": f }))).await;
        let _ = w.upgrade_in_event_loop(move |ui| match r { Ok(v) => put_on(&ui, id, &v), Err(x) => crate::toast(ui.as_weak(), format!("{x}")) });
    });
}
fn put_on(ui: &AppWindow, id: i64, v: &Value) {
    let (Some(m), Some(x)) = (mpv().filter(|_| playing_id() == Some(id)), list(&json!([v])).pop()) else { return };
    crate::settings::keep("subs_off", false.into());
    // (how the last ones were put right says nothing about these)
    let _ = m.set("sub-delay", "0");
    add(&m, &x, true);
    if let Some(n) = NOW.lock().as_mut() { n.cap.clear(); }
    if !x.lang.is_empty() { CHOSEN.lock().sub = x.lang.clone(); }
    menu::shut(ui);
    let l = lang_name(&x.lang);
    crate::toast(ui.as_weak(), format!("{} on", if l.is_empty() { "Your subtitles are".into() } else { format!("{l} subtitles are") }));
}

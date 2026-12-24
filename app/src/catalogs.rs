//! Book catalogs (OPDS): sections inside sections, books you read or keep.
use crate::{AppWindow, CatRow, CatalogState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

/// One page on the way in: its address, name, what's on it, and where it goes on.
#[derive(Clone, Default)]
struct Level { title: String, entries: Vec<Value>, next: Option<String> }
#[derive(Default)]
struct St { levels: Vec<Level>, root: String, n: u64, asked: std::collections::HashSet<usize>, more: bool, states: std::collections::HashMap<String, (&'static str, i64)> }
thread_local! { static S: RefCell<St> = RefCell::default(); }
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { S.with(|s| f(&mut s.borrow_mut())) }
fn engine() -> Option<std::sync::Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

pub fn open(ui: &AppWindow, url: &str, title: &str) {
    with(|x| *x = St { n: x.n, root: url.to_string(), ..Default::default() });
    let c = ui.global::<CatalogState>();
    c.set_query("".into());
    c.set_can_search(false);
    c.set_open(true);
    go(ui, url, title, None);
}

/// Goes to a page of the catalog (or, with words, to what its search finds).
fn go(ui: &AppWindow, url: &str, title: &str, words: Option<String>) {
    let Some(engine) = engine() else { return };
    let c = ui.global::<CatalogState>();
    let n = with(|x| { x.n += 1; x.n });
    c.set_title(title.into());
    c.set_rows(ModelRc::default());
    c.set_note("".into());
    c.set_busy(true);
    let (w, url, title) = (ui.as_weak(), url.to_string(), title.to_string());
    crate::rt().spawn(async move {
        let q = words.map(|q| format!("&q={}", enc(&q))).unwrap_or_default();
        let r = engine.call("GET", &format!("/api/catalogs/open?url={}{q}", enc(&url)), None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if with(|x| x.n) != n { return; }
            let c = ui.global::<CatalogState>();
            c.set_busy(false);
            match r {
                Ok(v) => {
                    let first = with(|x| { x.levels.push(Level { title, entries: v["entries"].as_array().cloned().unwrap_or_default(), next: v["next"].as_str().map(String::from) }); x.levels.len() == 1 });
                    if first || !c.get_can_search() { c.set_can_search(v["search"].is_string()); }
                    show(&ui);
                }
                Err(e) => { with(|x| x.levels.push(Level { title, ..Default::default() })); c.set_note(crate::manga::plain(&e.to_string()).into()); }
            }
        });
    });
}

fn row(e: &Value) -> CatRow {
    let folder = s(e, "url").is_empty() && !s(e, "nav").is_empty();
    let mut sub = vec![];
    if !s(e, "author").is_empty() { sub.push(s(e, "author").to_string()); } else if !s(e, "summary").is_empty() { sub.push(s(e, "summary").chars().take(90).collect()); }
    if !folder && !s(e, "format").is_empty() { sub.push(s(e, "format").to_uppercase()); }
    let state = with(|x| x.states.get(s(e, "url")).map(|s| s.0)).unwrap_or("get");
    CatRow { title: s(e, "title").into(), sub: sub.join(" · ").into(), folder, state: state.into(), ..Default::default() }
}
fn show(ui: &AppWindow) {
    let c = ui.global::<CatalogState>();
    let Some(l) = with(|x| { x.asked.clear(); x.levels.last().cloned() }) else { return };
    c.set_title(l.title.as_str().into());
    if l.entries.is_empty() { c.set_note("Nothing here".into()); }
    c.set_rows(ModelRc::from(Rc::new(VecModel::from(l.entries.iter().map(row).collect::<Vec<_>>()))));
    pictures(ui, 0);
}

fn more(ui: &AppWindow) {
    let (Some(engine), Some(next)) = (engine(), with(|x| if x.more { None } else { x.levels.last().and_then(|l| l.next.clone()) })) else { return };
    with(|x| x.more = true);
    let (n, w) = (with(|x| x.n), ui.as_weak());
    ui.global::<CatalogState>().set_busy(true);
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/catalogs/open?url={}", enc(&next)), None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            with(|x| x.more = false);
            if with(|x| x.n) != n { return; }
            let c = ui.global::<CatalogState>();
            c.set_busy(false);
            let Ok(v) = r else { with(|x| if let Some(l) = x.levels.last_mut() { l.next = None; }); return };
            let new = v["entries"].as_array().cloned().unwrap_or_default();
            let m = c.get_rows();
            if let Some(m) = m.as_any().downcast_ref::<VecModel<CatRow>>() { for e in &new { m.push(row(e)); } }
            with(|x| if let Some(l) = x.levels.last_mut() { l.next = v["next"].as_str().map(String::from).filter(|u| *u != next && !new.is_empty()); l.entries.extend(new); });
        });
    });
}

fn pictures(ui: &AppWindow, first: usize) {
    let Some(engine) = engine() else { return };
    let (n, want) = with(|x| {
        let Some(l) = x.levels.last() else { return (x.n, vec![]) };
        let l: Vec<(usize, String)> = (first.saturating_sub(3)..(first + 14).min(l.entries.len())).filter(|i| x.asked.insert(*i)).map(|i| (i, s(&l.entries[i], "thumb").to_string())).filter(|x| x.1.starts_with("http")).collect();
        (x.n, l)
    });
    if want.is_empty() { return; }
    let (w, sc) = (ui.as_weak(), ui.window().scale_factor());
    crate::rt().spawn(async move {
        for (i, url) in want {
            let Some(img) = crate::images::load(&engine, &url, (46.0 * sc) as u32, (66.0 * sc) as u32, crate::images::Slot::Shaped).await else { continue };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if with(|x| x.n) != n { return; }
                let m = ui.global::<CatalogState>().get_rows();
                if let Some(mut r) = m.row_data(i) { r.image = img.to_image(); r.has_image = true; m.set_row_data(i, r); }
            });
        }
    });
}

/// A folder opens; a book is saved on the phone and opens in the reader once it's there.
fn open_row(ui: &AppWindow, i: usize) {
    let Some(e) = with(|x| x.levels.last().and_then(|l| l.entries.get(i).cloned())) else { return };
    if s(&e, "url").is_empty() { if !s(&e, "nav").is_empty() { let (u, t) = (s(&e, "nav").to_string(), s(&e, "title").to_string()); go(ui, &u, &t, None); } return; }
    let url = s(&e, "url").to_string();
    let Some(engine) = engine() else { return };
    match with(|x| x.states.get(&url).copied()) { Some(("done", id)) => { crate::open_item(ui, id); return; } Some(("busy", _)) => return, _ => {} }
    // The best place for it: comics with the manga, sound with the audiobooks, the rest with the books.
    let section = match s(&e, "format") { "cbz" => "manga", "audio" => "audiobook", _ => "book" };
    set(ui, i, &url, "busy", 0);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let back = |w: slint::Weak<AppWindow>, url: String, why: String| { crate::toast(w.clone(), why); let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { set(&ui, i, &url, "get", 0); } }); };
        let id = match engine.call("POST", "/api/read/add", Some(json!({ "section": section, "url": url, "hint": e, "download": true }))).await {
            Ok(v) => v["items"][0].as_i64().unwrap_or(0),
            Err(x) => { back(w, url, crate::manga::plain(&x.to_string())); return; }
        };
        for _ in 0..900 {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let Some(it) = engine.app.db.item(id) else { break };
            if it.status == "done" {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    set(&ui, i, &url, "done", id);
                    if ui.global::<CatalogState>().get_open() && ui.get_place().is_empty() { crate::open_item(&ui, id); }
                });
                return;
            }
            if it.status == "error" { back(w, url, if it.error.is_empty() { "The download failed. See Downloads".into() } else { format!("Couldn't get it: {}", it.error) }); return; }
        }
        back(w, url, "It's taking long. See Downloads for how far it is".into());
    });
}
fn set(ui: &AppWindow, i: usize, url: &str, state: &'static str, id: i64) {
    with(|x| { x.states.insert(url.to_string(), (state, id)); });
    if !with(|x| x.levels.last().and_then(|l| l.entries.get(i)).is_some_and(|e| s(e, "url") == url)) { return; }
    let m = ui.global::<CatalogState>().get_rows();
    if let Some(mut r) = m.row_data(i) { r.state = state.into(); m.set_row_data(i, r); }
}

/// One step back; out of the catalog from its first page.
fn back(ui: &AppWindow) {
    let c = ui.global::<CatalogState>();
    let deeper = with(|x| { x.n += 1; x.more = false; if x.levels.len() > 1 { x.levels.pop(); true } else { false } });
    c.set_busy(false);
    if deeper { c.set_query("".into()); show(ui); } else { c.set_open(false); ui.invoke_focus_keys(); if ui.get_tab() == crate::TAB_READ { crate::read::refresh(ui); } }
}

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<CatalogState>();
    let w = ui.as_weak();
    c.on_back(move || { if let Some(ui) = w.upgrade() { back(&ui); } });
    let w = ui.as_weak();
    c.on_open_row(move |i| { if let Some(ui) = w.upgrade() { open_row(&ui, i as usize); } });
    let w = ui.as_weak();
    c.on_more(move || { if let Some(ui) = w.upgrade() { more(&ui); } });
    let w = ui.as_weak();
    c.on_scrolled(move |i| { if let Some(ui) = w.upgrade() { pictures(&ui, i.max(0) as usize); } });
    let w = ui.as_weak();
    c.on_search(move |q| {
        let Some(ui) = w.upgrade() else { return };
        let q = q.trim().to_string();
        ui.invoke_focus_keys();
        if q.is_empty() { return; }
        // Back from the results goes to the catalog's first page, not through earlier searches.
        let root = with(|x| { x.levels.truncate(1); x.root.clone() });
        go(&ui, &root, &format!("“{q}”"), Some(q));
    });
}

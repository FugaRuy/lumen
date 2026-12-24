//! "My sources": which of them work, how fast, and what to do about the ones that don't (src/probe.rs does the testing).

use crate::{menu, AppWindow, Icons, TestRow, TestState, TestStep};
use futures::StreamExt;
use serde_json::{json, Value};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// How many are tested at the same time.
const AT_ONCE: usize = 3;

thread_local! {
    static LIST: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    static BUSY: RefCell<HashSet<String>> = RefCell::default();
    static OPEN: RefCell<String> = const { RefCell::new(String::new()) };
    static ICONS: RefCell<HashMap<String, Image>> = RefCell::default();
    /// Counts "Test all"s: stopping makes the running one an old one.
    static RUN: Cell<u64> = const { Cell::new(0) };
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }
fn enc(s: &str) -> String { crate::music::enc(s) }
fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> { ModelRc::from(Rc::new(VecModel::from(v))) }
fn secs(x: f64) -> String { if x < 9.95 { format!("{x:.1} s") } else { format!("{x:.0} s") } }

pub fn open(ui: &AppWindow) {
    ui.global::<TestState>().set_open(true);
    ui.invoke_focus_keys();
    load(ui, false);
}

/// Reads the list again; `then_test`: and tests what was never tested.
fn load(ui: &AppWindow, then_test: bool) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let l = engine.call("GET", "/api/tester", None).await.unwrap_or(json!([])).as_array().cloned().unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            LIST.with(|x| *x.borrow_mut() = l);
            show(&ui);
            icons(&ui);
            if then_test { let new: Vec<String> = LIST.with(|l| l.borrow().iter().filter(|x| x["last"].is_null() && x["off"] != true).map(|x| s(x, "key").to_string()).collect()); if !new.is_empty() { run(&ui, new, false); } }
        });
    });
}

fn state(x: &Value) -> String {
    if BUSY.with(|b| b.borrow().contains(s(x, "key"))) { return "busy".into(); }
    if x["off"] == true { return "off".into(); }
    s(&x["last"], "state").to_string()
}
/// What a light means, on one line.
fn line(x: &Value, st: &str) -> String {
    let t = secs(x["last"]["secs"].as_f64().unwrap_or(0.0));
    match st {
        "busy" => "Testing…".into(), "off" => "Switched off".into(), "good" => format!("Works, {t}"), "slow" => format!("Works, but slowly: {t}"),
        "empty" => "Answers, but has nothing".into(), "check" => "Wants to see that you're a person".into(), "setup" => "Something to fill in first".into(), "bad" => s(&x["last"], "why").to_string(), _ => "Not tested yet".into(),
    }
}

fn row(x: &Value, head: &str) -> TestRow {
    let key = s(x, "key");
    let st = state(x);
    let open = OPEN.with(|o| *o.borrow() == key);
    let last = &x["last"];
    let steps: Vec<TestStep> = last["steps"].as_array().into_iter().flatten().map(|t| TestStep { what: s(t, "what").into(), says: s(t, "says").into(), secs: secs(t["secs"].as_f64().unwrap_or(0.0)).into(), ok: t["ok"] == true }).collect();
    let icon = ICONS.with(|i| i.borrow().get(key).cloned());
    TestRow {
        head: head.into(), name: s(x, "name").into(), about: { let site = s(x, "site").split("://").last().unwrap_or("").trim_end_matches('/').to_string(); if site.is_empty() { s(x, "about").to_string() } else { format!("{} · {site}", s(x, "about")) } }.into(),
        line: line(x, &st).into(), why: if st == "busy" || st == "bad" { "".into() } else { s(last, "why").into() },
        has_icon: icon.is_some(), icon: icon.unwrap_or_default(), tab: x["tab"].as_i64().unwrap_or(3) as i32, open,
        steps: model(if open && st != "busy" { steps } else { vec![] }),
        site: !s(x, "site").is_empty(), settings: x["settings"] == true, update: last["update"] == true, toggle: s(x, "kind") == "manga", remove: x["builtin"] != true && key != "yt",
        state: st.into(),
    }
}

fn show(ui: &AppWindow) {
    let ts = ui.global::<TestState>();
    LIST.with(|l| {
        let l = l.borrow();
        let mut kind = "";
        let rows: Vec<TestRow> = l.iter().map(|x| {
            let head = if s(x, "kind") != kind { kind = s(x, "kind"); match kind { "youtube" => "YouTube", "addon" => "Movies and shows", "manga" => "Manga", _ => "Books" } } else { "" };
            row(x, head)
        }).collect();
        let count = |f: &dyn Fn(&str) -> bool| rows.iter().filter(|r| f(&r.state)).count();
        let (tested, works) = (count(&|s| !matches!(s, "" | "off" | "busy")), count(&|s| matches!(s, "good" | "slow")));
        let (bad, you) = (count(&|s| s == "bad"), count(&|s| matches!(s, "check" | "setup")));
        ts.set_summary(if tested == 0 { "Find out which ones work".into() } else if works == tested { if tested == 1 { "It works".into() } else { format!("All {tested} work") } } else {
            let mut t = format!("{works} of {tested} work");
            if you > 0 { t += &format!(", {you} {} you", if you == 1 { "needs" } else { "need" }); }
            else if bad > 0 { t += &format!(", {bad} {}", if bad == 1 { "doesn't" } else { "don't" }); }
            t
        }.into());
        let at = l.iter().filter_map(|x| x["last"]["at"].as_i64()).max();
        ts.set_when(match at { Some(t) => format!("Last test: {}", ago(t)), None => "Lumen asks each one for something and looks at what comes back".into() }.into());
        ts.set_rows(model(rows));
    });
}
fn ago(t: i64) -> String { let d = (lumen::db::now() - t).max(0); match d { 0..=89 => "just now".into(), 90..=5399 => format!("{} minutes ago", (d + 30) / 60), 5400..=129_599 => format!("{} hours ago", (d + 1800) / 3600), _ => crate::backup::date(t) } }

/// The pictures of the sources, once each.
fn icons(ui: &AppWindow) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let todo: Vec<(String, String)> = LIST.with(|l| l.borrow().iter().filter(|x| !s(x, "icon").is_empty() && !ICONS.with(|i| i.borrow().contains_key(s(x, "key")))).map(|x| (s(x, "key").to_string(), s(x, "icon").to_string())).collect());
    if todo.is_empty() { return; }
    let (w, px) = (ui.as_weak(), (44.0 * ui.window().scale_factor()) as u32);
    crate::rt().spawn(async move {
        for (k, url) in todo {
            let Some(p) = crate::images::load(&engine, &url, px, px, crate::images::Slot::Square).await else { continue };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ICONS.with(|i| i.borrow_mut().insert(k, p.to_image())); show(&ui); } });
        }
    });
}

/// Tests these; `all`: with the bar at the top that counts.
fn run(ui: &AppWindow, keys: Vec<String>, all: bool) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    if crate::net::missing(ui, "Testing needs it.") { return; }
    let n = if all { RUN.set(RUN.get() + 1); RUN.get() } else { RUN.get() };
    let ts = ui.global::<TestState>();
    if all { ts.set_busy(true); ts.set_done(0); ts.set_total(keys.len() as i32); } else { BUSY.with(|b| b.borrow_mut().extend(keys.iter().cloned())); }
    show(ui);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let jobs = keys.into_iter().map(|k| { let (engine, w) = (engine.clone(), w.clone()); async move {
            // Stopped in between: the rest isn't asked any more.
            if all && !on_screen(&w, { let k = k.clone(); move |ui| { if RUN.get() != n { return false; } BUSY.with(|b| b.borrow_mut().insert(k)); show(ui); true } }).await { return; }
            let r = engine.call("POST", "/api/tester", Some(json!({ "key": k }))).await;
            on_screen(&w, move |ui| {
                BUSY.with(|b| b.borrow_mut().remove(&k));
                let last = r.unwrap_or_else(|e| json!({ "state": "bad", "why": crate::manga::plain(&e.to_string()), "secs": 0.0, "steps": [], "at": lumen::db::now() }));
                LIST.with(|l| if let Some(x) = l.borrow_mut().iter_mut().find(|x| x["key"] == k.as_str()) { x["last"] = last; });
                if all && RUN.get() == n { let ts = ui.global::<TestState>(); ts.set_done(ts.get_done() + 1); }
                show(ui);
                true
            }).await;
        } });
        futures::stream::iter(jobs).buffer_unordered(AT_ONCE).collect::<Vec<_>>().await;
        on_screen(&w, move |ui| { if all && RUN.get() == n { ui.global::<TestState>().set_busy(false); show(ui); } true }).await;
    });
}
/// Runs something in the window and waits for its answer.
async fn on_screen(w: &slint::Weak<AppWindow>, f: impl FnOnce(&AppWindow) -> bool + Send + 'static) -> bool {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let w = w.clone();
    let _ = slint::invoke_from_event_loop(move || { let _ = tx.send(w.upgrade().is_some_and(|ui| f(&ui))); });
    rx.await.unwrap_or(false)
}

fn act(ui: &AppWindow, x: &Value, what: &str) {
    let key = s(x, "key").to_string();
    let id = key.split_once(':').map(|k| k.1.to_string()).unwrap_or_default();
    match what {
        "test" => run(ui, vec![key], false),
        "check" => crate::check::open(ui, s(&x["last"], "check").to_string(), move |ui| run(ui, vec![key.clone()], false)),
        "settings" => crate::settings::open_page(ui, &if x["apk"] == true { format!("manga-ext:{}", s(x, "pkg")) } else { format!("manga-src:{id}") }),
        "update" => {
            let Some(engine) = crate::ENGINE.get().cloned() else { return };
            BUSY.with(|b| b.borrow_mut().insert(key.clone()));
            show(ui);
            let (w, pkg) = (ui.as_weak(), s(x, "pkg").to_string());
            crate::rt().spawn(async move {
                let r = engine.call("POST", "/api/ext/update", Some(json!({ "pkg": pkg }))).await;
                on_screen(&w, move |ui| {
                    let trouble = match r { Ok(v) => v["trouble"][0].as_str().map(String::from), Err(e) => Some(crate::manga::plain(&e.to_string())) };
                    match trouble { Some(t) => { BUSY.with(|b| b.borrow_mut().remove(&key)); crate::toast(ui.as_weak(), t); show(ui); } None => { crate::toast(ui.as_weak(), "Updated. Testing it again…".into()); run(ui, vec![key], false); } }
                    true
                }).await;
            });
        }
        "site" => crate::jvm::open_url(s(x, "site")),
        "off" => {
            let (off, name) = (x["off"] == true, s(x, "name").to_string());
            let w = ui.as_weak();
            crate::rt().spawn(async move { crate::undo::call(w, "POST", &format!("/api/manga/sources/{}", enc(&id)), Some(json!({ "enabled": off })), move |_| format!("{name} is {}", if off { "on" } else { "off: not in Browse, and not searched" }), again).await; });
        }
        "remove" => {
            let (method, path, name) = ("DELETE", match s(x, "kind") { "addon" => format!("/api/addons/{id}"), "catalog" => format!("/api/catalogs/{id}"), _ if x["apk"] == true => format!("/api/ext/pkg/{}", s(x, "pkg")), _ => format!("/api/manga/sources/{}", enc(&id)) }, s(x, "name").to_string());
            let w = ui.as_weak();
            crate::rt().spawn(async move { crate::undo::call(w, method, &path, None, move |_| format!("{name} removed"), again).await; });
        }
        _ => {}
    }
}
fn again(ui: &AppWindow) { load(ui, false); }

fn more(ui: &AppWindow, x: Value) {
    let ic = ui.global::<Icons>();
    let mut l = vec![];
    if !s(&x, "site").is_empty() { l.push(menu::row2("site", ic.get_open_in_new(), "Open its site in the browser", s(&x, "site").split("://").last().unwrap_or(""))); }
    if x["settings"] == true { l.push(menu::row("settings", ic.get_settings(), "Its settings")); }
    if s(&x, "kind") == "manga" { l.push(if x["off"] == true { menu::row("off", ic.get_visibility(), "Switch it on") } else { menu::row2("off", ic.get_visibility_off(), "Switch it off", "It stays, but isn't searched and isn't in Browse") }); }
    if x["builtin"] != true && s(&x, "key") != "yt" { l.push(menu::danger("remove", ic.get_delete(), "Remove it", "What you saved from it stays")); }
    if l.is_empty() { l.push(menu::row("test", ic.get_refresh(), "Test it again")); }
    menu::open(ui, s(&x, "name"), s(&x, "about"), l, { let x = x.clone(); move |ui, k| act(ui, &x, k) });
}

pub fn wire(ui: &AppWindow) {
    let ts = ui.global::<TestState>();
    macro_rules! on { ($f:ident, |$ui:ident $(, $a:ident)*| $b:expr) => { { let w = ui.as_weak(); ts.$f(move |$($a),*| { let Some($ui) = w.upgrade() else { return }; $b }); } } }
    on!(on_back, |ui| { RUN.set(RUN.get() + 1); let ts = ui.global::<TestState>(); ts.set_busy(false); ts.set_open(false); ui.invoke_focus_keys(); crate::settings::reload(ui.as_weak()); });
    on!(on_test_all, |ui| { let k: Vec<String> = LIST.with(|l| l.borrow().iter().filter(|x| x["off"] != true).map(|x| s(x, "key").to_string()).collect()); run(&ui, k, true); });
    on!(on_stop, |ui| { RUN.set(RUN.get() + 1); ui.global::<TestState>().set_busy(false); show(&ui); });
    on!(on_add, |ui| crate::connect::open(&ui, ""));
    on!(on_tap, |ui, i| {
        let k = LIST.with(|l| l.borrow().get(i as usize).map(|x| s(x, "key").to_string())).unwrap_or_default();
        OPEN.with(|o| { let mut o = o.borrow_mut(); *o = if *o == k { String::new() } else { k }; });
        show(&ui);
    });
    on!(on_act, |ui, i, what| if let Some(x) = LIST.with(|l| l.borrow().get(i as usize).cloned()) { if what == "more" { more(&ui, x) } else { act(&ui, &x, &what) } });
}

/// For Settings: "5 of 7 work" (nothing yet: what it's for).
pub fn short(app: &lumen::App) -> String {
    let l = lumen::probe::list(app);
    let tested: Vec<&str> = l.iter().filter(|x| x["off"] != true).filter_map(|x| x["last"]["state"].as_str()).collect();
    if tested.is_empty() { return "Test whether they work, and how fast".into(); }
    let works = tested.iter().filter(|s| matches!(**s, "good" | "slow")).count();
    if works == tested.len() { format!("All {works} work") } else { format!("{works} of {} work. Tap to see what's wrong", tested.len()) }
}

//! "Add a source": paste any link, see what it is, add it (src/connect.rs does the looking).
use crate::{AppWindow, ConnectState};
use serde_json::{json, Value};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;

thread_local! {
    static FOUND: RefCell<Value> = const { RefCell::new(Value::Null) };
    static N: RefCell<u64> = const { RefCell::new(0) };
    static CHECK: RefCell<String> = const { RefCell::new(String::new()) };
    /// An .apk file that waits for a yes.
    static FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}
fn engine() -> Option<std::sync::Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

const TRUST: &str = "Sources from a store are small programs, written by the people behind it. Lumen runs each one in a closed box: it can't open your files, your library or your sign-ins. It does learn what you search for, open and fill in there.";

/// Opens the screen; with a link it's looked up at once.
pub fn open(ui: &AppWindow, url: &str) {
    let c = ui.global::<ConnectState>();
    clear(&c);
    c.set_url(url.into());
    c.set_can_files(lumen::ext::supported());
    c.set_open(true);
    if !url.is_empty() { look(ui); }
}
fn clear(c: &ConnectState) {
    c.set_kind("".into()); c.set_error("".into()); c.set_check("".into()); c.set_busy(false); c.set_login(false); c.set_warning("".into()); c.set_user("".into()); c.set_pass("".into());
    FOUND.with(|f| *f.borrow_mut() = Value::Null);
}
fn turn() -> u64 { N.with(|n| { let mut n = n.borrow_mut(); *n += 1; *n }) }
fn is_turn(n: u64) -> bool { N.with(|x| *x.borrow() == n) }

fn trouble(c: &ConnectState, e: &str) {
    let (words, check) = crate::check::split(e);
    c.set_error(words.into());
    c.set_check(check.clone().unwrap_or_default().into());
    CHECK.with(|x| *x.borrow_mut() = check.unwrap_or_default());
}

fn look(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let c = ui.global::<ConnectState>();
    let url = c.get_url().trim().to_string();
    clear(&c);
    ui.invoke_focus_keys();
    if url.is_empty() { c.set_error("Paste a link first".into()); return; }
    let n = turn();
    c.set_busy(true);
    c.set_busy_text(format!("Looking at {}…", host(&url)).into());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/connect/look", Some(json!({ "url": url }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if !is_turn(n) { return; }
            let c = ui.global::<ConnectState>();
            c.set_busy(false);
            match r {
                Ok(v) => {
                    c.set_kind(s(&v, "kind").into());
                    c.set_tab(v["tab"].as_i64().unwrap_or(3) as i32);
                    c.set_name(s(&v, "name").into());
                    c.set_about(format!("{}.", s(&v, "about").trim_end_matches('.')).into());
                    let l: Vec<&str> = v["sample"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
                    c.set_sample(if l.is_empty() { "".into() } else { format!("For example: {}", l.join(", ")).into() });
                    c.set_exists(v["exists"] == true);
                    c.set_login(v["login"] == true);
                    if s(&v, "kind") == "store" && v["exists"] != true { c.set_warning(TRUST.into()); }
                    FOUND.with(|f| *f.borrow_mut() = v);
                }
                Err(e) => trouble(&c, &e.to_string()),
            }
        });
    });
}
fn host(u: &str) -> String { u.split("://").last().unwrap_or(u).split(['/', '?']).next().unwrap_or(u).chars().take(60).collect() }

fn add(ui: &AppWindow) {
    let c = ui.global::<ConnectState>();
    let v = FOUND.with(|f| f.borrow().clone());
    let (kind, url) = (s(&v, "kind").to_string(), s(&v, "url").to_string());
    let close = |ui: &AppWindow| { ui.global::<ConnectState>().set_open(false); ui.invoke_focus_keys(); };
    match kind.as_str() {
        "link" | "book" | "novel" | "gutenberg" => { close(ui); crate::addlink::open(ui, if kind == "novel" { "novel" } else { "" }, url); return; }
        "store" if v["exists"] == true => { close(ui); crate::stores::open(ui, &url); return; }
        _ if v["exists"] == true => { close(ui); return; }
        "file" => { install_file(ui); return; }
        "" => return,
        _ => {}
    }
    let Some(engine) = engine() else { return };
    let (user, pass) = (c.get_user().to_string(), c.get_pass().to_string());
    if v["login"] == true && user.trim().is_empty() { crate::toast(ui.as_weak(), "Type your name and password for this catalog first".into()); return; }
    let n = turn();
    c.set_busy(true);
    c.set_busy_text("Adding…".into());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/connect/add", Some(json!({ "found": v, "username": user, "password": pass }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if !is_turn(n) { return; }
            let c = ui.global::<ConnectState>();
            c.set_busy(false);
            c.set_pass("".into());
            match r {
                Ok(o) => {
                    c.set_url("".into());
                    clear(&c);
                    c.set_open(false);
                    ui.invoke_focus_keys();
                    crate::toast(ui.as_weak(), s(&o, "said").to_string());
                    refresh(&ui);
                    if let Some(u) = o["store"].as_str() { crate::stores::open(&ui, u); crate::manga::offer_sources(ui.as_weak(), "-"); }   // (manga from a Mihon backup may wait for one of them)
                    else if let Some(u) = o["catalog"].as_str() { crate::catalogs::open(&ui, u, s(&o, "name")); }
                    else if kind == "site" || kind == "rules" { crate::read::show_browse(&ui); }
                }
                Err(e) => trouble(&c, &e.to_string()),
            }
        });
    });
}

/// What was open underneath shows the new source.
fn refresh(ui: &AppWindow) {
    crate::settings::reload(ui.as_weak());
    if ui.get_tab() == crate::TAB_READ { crate::read::refresh(ui); }
    if ui.get_tab() == crate::TAB_WATCH { crate::watch::refresh(ui.as_weak()); }
}

/// An .apk source was chosen on the phone: what it is, before it's installed.
/// The podcasts of another app (an OPML file): says which, and follows them after a yes.
fn podcasts(ui: &AppWindow, f: PathBuf) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/podcasts/file", Some(json!({ "file": f, "look": true }))).await;
        let _ = w.clone().upgrade_in_event_loop(move |ui| {
            let v = match r { Ok(v) => v, Err(e) => return crate::toast(w, e.to_string()) };
            let n = v["n"].as_u64().unwrap_or(0);
            let names: Vec<&str> = v["names"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|s| !s.is_empty()).collect();
            let sub = format!("{}{}", names.join(", "), if n as usize > names.len() { format!(" and {} more", n as usize - names.len()) } else { String::new() });
            let rows = vec![crate::menu::row2("yes", ui.global::<crate::Icons>().get_podcasts(), if n == 1 { "Follow it" } else { "Follow them" }, "In Watch, with a message when there's a new episode")];
            crate::menu::open(&ui, &if n == 1 { "1 podcast".to_string() } else { format!("{n} podcasts") }, &sub, rows, move |ui, _| {
                let w = ui.as_weak();
                crate::toast(w.clone(), "Getting the episodes…".into());
                crate::rt().spawn(async move {
                    let r = engine.call("POST", "/api/podcasts/file", Some(json!({ "file": f }))).await;
                    if cfg!(target_os = "android") { let _ = std::fs::remove_file(&f); }
                    let words = match r { Err(e) => e.to_string(), Ok(v) => followed(&v) };
                    crate::toast(w.clone(), words);
                    crate::watch::refresh(w);
                });
            });
        });
    });
}
fn followed(v: &Value) -> String {
    let (new, known, bad) = (v["new"].as_u64().unwrap_or(0), v["known"].as_u64().unwrap_or(0), v["failed"].as_array().cloned().unwrap_or_default());
    let mut s = match new { 0 if known > 0 && bad.is_empty() => "You follow them all already".to_string(), 0 => "None of them could be added".into(), 1 => "1 podcast added. It's in Watch".into(), n => format!("{n} podcasts added. They're in Watch") };
    if !bad.is_empty() { s += &format!(". Didn't answer: {}", bad.iter().filter_map(Value::as_str).take(3).collect::<Vec<_>>().join(", ")); if bad.len() > 3 { s += &format!(" and {} more", bad.len() - 3); } }
    s
}

pub fn file(ui: &AppWindow, f: PathBuf) {
    let Some(engine) = engine() else { return };
    let c = ui.global::<ConnectState>();
    clear(&c);
    c.set_open(true);
    c.set_busy(true);
    c.set_busy_text("Looking at the file…".into());
    let n = turn();
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let start = std::fs::File::open(&f).and_then(|x| { let mut b = vec![]; std::io::Read::read_to_end(&mut std::io::Read::take(x, 4096), &mut b).map(|_| b) }).unwrap_or_default();
        if String::from_utf8_lossy(&start).to_lowercase().contains("<opml") { let _ = w.upgrade_in_event_loop(move |ui| { ui.global::<ConnectState>().set_open(false); podcasts(&ui, f); }); return; }
        let r = engine.call("POST", "/api/ext/file", Some(json!({ "path": f }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if !is_turn(n) { return; }
            let c = ui.global::<ConnectState>();
            c.set_busy(false);
            match r {
                Ok(v) => {
                    let by = s(&v, "store_name");
                    c.set_kind("file".into()); c.set_tab(crate::TAB_READ); c.set_exists(false);
                    c.set_name(s(&v, "name").into());
                    c.set_about(format!("A source for manga, version {}{}.", s(&v, "version"), if v["adult"] == 2 { ", with 18+ content" } else { "" }).into());
                    c.set_sample("".into());
                    c.set_warning(if by.is_empty() { format!("None of your stores signed this file, so Lumen can't tell who made it. {} (Signed with key {}…)", TRUST.replace("Sources from a store are small programs, written by the people behind it. Lumen runs each one in a closed box: it", "A source is a small program. Lumen runs it in a closed box: it"), v["keys"][0].as_str().unwrap_or("").chars().take(12).collect::<String>()) } else { format!("Signed by {by}, one of your stores.") }.into());
                    FOUND.with(|x| *x.borrow_mut() = json!({ "kind": "file" }));
                    FILE.with(|x| *x.borrow_mut() = Some(f));
                }
                Err(e) => trouble(&c, &e.to_string()),
            }
        });
    });
}
fn install_file(ui: &AppWindow) {
    let (Some(engine), Some(f)) = (engine(), FILE.with(|x| x.borrow_mut().take())) else { return };
    let c = ui.global::<ConnectState>();
    c.set_busy(true);
    c.set_busy_text("Installing…".into());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/ext/file", Some(json!({ "path": f, "trust": true }))).await;
        if cfg!(target_os = "android") { let _ = std::fs::remove_file(&f); }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let c = ui.global::<ConnectState>();
            c.set_busy(false);
            match r {
                Ok(v) => { clear(&c); c.set_open(false); ui.invoke_focus_keys(); crate::toast(ui.as_weak(), crate::stores::said(&v)); refresh(&ui); }
                Err(e) => { clear(&c); trouble(&c, &e.to_string()); }
            }
        });
    });
}

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<ConnectState>();
    let w = ui.as_weak();
    c.on_back(move || { if let Some(ui) = w.upgrade() { turn(); ui.global::<ConnectState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    c.on_look(move || { if let Some(ui) = w.upgrade() { look(&ui); } });
    let w = ui.as_weak();
    c.on_paste(move || {
        let Some(ui) = w.upgrade() else { return };
        match crate::jvm::clipboard() { Some(t) => { ui.global::<ConnectState>().set_url(crate::addlink::pick_link(&t).as_str().into()); look(&ui); } None => crate::toast(ui.as_weak(), "Nothing to paste: copy a link first".into()) }
    });
    let w = ui.as_weak();
    c.on_add(move || { if let Some(ui) = w.upgrade() { add(&ui); } });
    c.on_file(|| crate::jvm::pick_files("source", false));
    let w = ui.as_weak();
    c.on_open_check(move || { if let Some(ui) = w.upgrade() { crate::check::open(&ui, CHECK.with(|x| x.borrow().clone()), look); } });
}

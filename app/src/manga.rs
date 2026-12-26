//! Manga extras: the sources and categories pages in Settings → Manga, Mihon backups, search in
//! every source at once, and moving a series to another source.

use crate::images::{self, Slot};
use crate::settings::{action, header, info, page_row, switch, text};
use crate::{AppWindow, FindState, PageState, Row, SetRow, SettingsState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

thread_local! {
    /// A site that was recognised and waits for a yes.
    static SITE: RefCell<Value> = const { RefCell::new(Value::Null) };
    /// Search results by row: (source, result).
    static FOUND: RefCell<Vec<(String, Value)>> = const { RefCell::new(Vec::new()) };
    static GEN: RefCell<u64> = const { RefCell::new(0) };
    /// The result picked to move to.
    static PICK: RefCell<Option<usize>> = const { RefCell::new(None) };
}

fn engine() -> Option<Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

// ---------------------------------------------------------------- settings pages

/// What a "manga-…" settings page needs to know.
pub async fn fetch(at: &str) -> Value {
    let Some(e) = engine() else { return Value::Null };
    let get = |p: &'static str| { let e = e.clone(); async move { e.call("GET", p, None).await.unwrap_or(Value::Null) } };
    if at.starts_with("manga-cat") { return json!({ "cats": get("/api/manga/cats").await }); }
    if at.starts_with("manga-ext:") || at.starts_with("manga-store:") { return crate::stores::fetch(at).await; }
    if at == "manga-sources" || at.starts_with("manga-src") {
        let (a, b, x) = tokio::join!(get("/api/manga/sources"), get("/api/manga/repos"), get("/api/ext"));
        return json!({ "sources": a["sources"], "repos": b["repos"], "available": b["available"], "ext": x });
    }
    Value::Null
}

/// The rows of a "manga-…" page; returns its title.
pub fn rows(at: &str, d: &Value, ic: &crate::Icons, v: &mut Vec<SetRow>) -> String {
    let list = |k: &str| d[k].as_array().cloned().unwrap_or_default();
    if at.starts_with("manga-ext:") || at.starts_with("manga-store:") { return crate::stores::page(at, d, v); }
    if at == "manga-many" { return crate::stores::many_rows(v); }
    if let Some(id) = at.strip_prefix("manga-src:") {
        let Some(x) = list("sources").into_iter().find(|x| s(x, "id") == id) else { v.push(info("This source is gone", "")); return "Source".into() };
        let k = |what: &str| format!("manga-src-{what}:{id}");
        v.push(switch(&k("on"), "Use this source", "Shown in Browse and searched", x["enabled"] != false));
        v.push(switch(&k("pin"), "Keep at the top", "First in Browse", x["pinned"] == true));
        if x["kind"] != "local" {
            v.push(text(&k("base"), "Address", "Change it when the site moves to another address. Empty: the original one.", s(&x, "base")));
            if s(&x, "origin") != "builtin" { v.push(action(&k("del"), "Remove", "Manga from it stay in your library, but get no new chapters", "Remove", true)); }
        }
        return s(&x, "name").to_string();
    }
    if let Some(id) = at.strip_prefix("manga-cat:") {
        let cats = list("cats");
        let Some(i) = cats.iter().position(|c| c["id"].to_string() == id) else { v.push(info("This category is gone", "")); return "Category".into() };
        v.push(text(&format!("manga-cat-name:{id}"), "Name", "", s(&cats[i], "name")));
        if i > 0 { v.push(action(&format!("manga-cat-up:{id}"), "Move up", "Order on the Read tab", "Up", false)); }
        if i + 1 < cats.len() { v.push(action(&format!("manga-cat-down:{id}"), "Move down", "Order on the Read tab", "Down", false)); }
        v.push(action(&format!("manga-cat-del:{id}"), "Delete category", "The manga in it stay in your library", "Delete", true));
        return s(&cats[i], "name").to_string();
    }
    if at == "manga-cats" {
        v.push(text("manga-cat-new", "New category", "For example Reading, Finished or Favourites", ""));
        for c in list("cats") { v.push(page_row(&format!("manga-cat:{}", c["id"]), ic.get_label(), s(&c, "name"), &format!("{} manga", c["count"].as_i64().unwrap_or(0)))); }
        v.push(info("To put a manga in a category", "Open it, then tap the three dots and Categories."));
        return "Categories".into();
    }
    v.push(SetRow { icon: ic.get_add(), kind: "big".into(), key: "connect".into(), title: "Add a source".into(), sub: "A store with sources for Mihon, a manga site's address, or a source file".into(), ..info("", "") });
    crate::stores::rows(&d["ext"], ic, v);
    let avail = list("available");
    for r in list("repos") {
        let name = if s(&r, "name").is_empty() { s(&r, "url") } else { s(&r, "name") }.to_string();
        v.push(header(&name));
        for a in avail.iter().filter(|a| a["repo"] == r["url"]) {
            let mut sub: Vec<String> = vec![];
            if !s(a, "lang").is_empty() { sub.push(crate::stores::language(s(a, "lang"))); }
            if a["nsfw"] == true { sub.push("18+".into()); }
            if !s(a, "about").is_empty() { sub.push(s(a, "about").chars().take(80).collect()); }
            if a["installed"] == true && a["update"] != true { sub.push("Installed".into()); v.push(info(s(a, "name"), &sub.join(" · "))); continue; }
            v.push(action(&format!("manga-get:{}\n{}", s(a, "repo"), s(a, "id")), s(a, "name"), &sub.join(" · "), if a["update"] == true { "Update" } else { "Add" }, false));
        }
        v.push(action(&format!("manga-repo-del:{}", s(&r, "url")), "Remove this list", "Sources you added from it stay", "Remove", true));
    }
    v.push(header("Lumen's own"));
    // (those from a store have a place of their own above)
    let mut srcs: Vec<Value> = list("sources").into_iter().filter(|x| x["kind"] != "apk").collect();
    srcs.sort_by_key(|x| (x["enabled"] == false, x["pinned"] != true, s(x, "name").to_lowercase()));
    for x in srcs {
        let mut sub = vec![];
        if x["enabled"] == false { sub.push("Off".to_string()); }
        if x["pinned"] == true { sub.push("At the top".into()); }
        if !s(&x, "lang").is_empty() { sub.push(crate::stores::language(s(&x, "lang"))); }
        if x["kind"] == "local" { sub.push("Manga in Lumen's own folder".into()); } else { sub.push(s(&x, "base").trim_start_matches("https://").trim_start_matches("http://").to_string()); }
        v.push(page_row(&format!("manga-src:{}", s(&x, "id")), ic.get_public(), s(&x, "name"), &sub.join(" · ")));
    }
    "Manga sources".into()
}

/// Does something, says how it went, and shows the page again.
fn go(ui: &AppWindow, method: &'static str, path: String, body: Value, ok: impl Fn(&Value) -> String + Send + 'static) {
    let Some(engine) = engine() else { return };
    ui.global::<SettingsState>().set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        // What's taken away can come back.
        if method == "DELETE" { crate::undo::call(w, method, &path, Some(body), ok, |ui| { crate::settings::reload(ui.as_weak()); crate::read::refresh(ui); }).await; return; }
        match engine.call(method, &path, Some(body)).await {
            Ok(v) => { let m = ok(&v); if !m.is_empty() { crate::toast(w.clone(), m); } }
            Err(e) => crate::toast(w.clone(), plain(&e.to_string())),
        }
        crate::settings::reload(w.clone());
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { crate::read::refresh(&ui); } });
    });
}
/// "400 The address must…" → "The address must…"
/// An error of the engine as words for the screen: without its number, and without the note for the "Open the site" button (check.rs).
pub fn plain(e: &str) -> String { crate::check::split(e).0 }

pub fn set_switch(ui: &AppWindow, key: &str, on: bool) {
    let Some((what, id)) = key.split_once(':') else { return };
    go(ui, "POST", format!("/api/manga/sources/{}", enc(id)), if what == "manga-src-pin" { json!({ "pinned": on }) } else { json!({ "enabled": on }) }, |_| String::new());
}

pub fn set_text(ui: &AppWindow, key: &str, val: String) {
    let val = val.trim().to_string();
    match key {
        "manga-cat-new" => { if !val.is_empty() { go(ui, "POST", "/api/manga/cats".into(), json!({ "name": val }), |_| "Category added".into()); } }
        "manga-repo" => { if !val.is_empty() { go(ui, "POST", "/api/manga/repos".into(), json!({ "url": link(&val) }), |v| match v["name"].as_str() { Some(n) => format!("Added {n}"), None => format!("Found {} sources in it", v["count"]) }); } }
        "manga-site" => { if !val.is_empty() { look_at_site(ui, link(&val)); } }
        _ => {
            let Some((what, id)) = key.split_once(':') else { return };
            if what == "manga-cat-name" { go(ui, "POST", format!("/api/manga/cats/{id}"), json!({ "name": val }), |_| String::new()); }
            else { go(ui, "POST", format!("/api/manga/sources/{}", enc(id)), json!({ "base": if val.is_empty() { val } else { link(&val) } }), |_| "Address saved".into()); }
        }
    }
}
fn link(v: &str) -> String { if v.contains("://") { v.to_string() } else { format!("https://{v}") } }

/// "Add a site": recognise it and show what was found, before anything is added.
fn look_at_site(ui: &AppWindow, url: String) {
    let Some(engine) = engine() else { return };
    ui.global::<SettingsState>().set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/manga/sites/detect", Some(json!({ "url": url }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            ui.global::<SettingsState>().set_busy(false);
            match r {
                Ok(v) => {
                    let name = s(&v["def"], "name").to_string();
                    let titles: Vec<&str> = v["sample"].as_array().into_iter().flatten().filter_map(|x| x["title"].as_str()).take(4).collect();
                    if v["exists"] == true { crate::toast(ui.as_weak(), format!("{name} is already one of your sources")); return; }
                    let body = if titles.is_empty() { format!("Lumen knows how this site is built, but found no manga on it just now{}. You can still add it.", v["error"].as_str().map(|e| format!(" ({e})")).unwrap_or_default()) }
                        else { format!("Lumen can read this site. It found, for example: {}.", titles.join(", ")) };
                    crate::backup::ask(&ui, "manga-site-yes", &format!("Add {name}?"), &body, "Add");
                    SITE.with(|x| *x.borrow_mut() = v["def"].clone());
                }
                Err(e) => crate::toast(ui.as_weak(), plain(&e.to_string())),
            }
        });
    });
}

pub fn act(ui: &AppWindow, key: &str) {
    if key == "manga-mihon" { crate::jvm::pick_files("mihon", false); return; }
    if key == "manga-site-yes" {
        let def = SITE.with(|x| std::mem::take(&mut *x.borrow_mut()));
        go(ui, "POST", "/api/manga/sites/add".into(), json!({ "def": def }), |v| format!("Added {}: see Read → Browse", v["name"].as_str().unwrap_or("it")));
        return;
    }
    let Some((what, id)) = key.split_once(':') else { return };
    let id = id.to_string();
    match what {
        "manga-get" => { let (repo, id) = id.split_once('\n').unwrap_or(("", "")); go(ui, "POST", "/api/manga/install".into(), json!({ "repo": repo, "id": id }), |v| format!("Added {}", v["name"].as_str().unwrap_or("it"))); }
        "manga-repo-del" => go(ui, "DELETE", "/api/manga/repos".into(), json!({ "url": id }), |_| "List removed".into()),
        "manga-src-del" => { crate::settings::leave_page(); go(ui, "DELETE", format!("/api/manga/sources/{}", enc(&id)), Value::Null, |_| "Source removed".into()); }
        "manga-cat-del" => { crate::settings::leave_page(); go(ui, "DELETE", format!("/api/manga/cats/{id}"), Value::Null, |_| "Category deleted".into()); }
        "manga-cat-up" | "manga-cat-down" => go(ui, "POST", format!("/api/manga/cats/{id}"), json!({ "move": if what == "manga-cat-up" { -1 } else { 1 } }), |_| String::new()),
        _ => {}
    }
}

// ---------------------------------------------------------------- Mihon

/// A Mihon (or Tachiyomi) backup was chosen: its library goes into Lumen's.
pub fn mihon(ui: &AppWindow, file: PathBuf) {
    let Some(engine) = engine() else { return };
    ui.global::<SettingsState>().set_busy(true);
    crate::toast(ui.as_weak(), "Reading the backup…".into());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let app = engine.app.clone();
        let r = tokio::task::spawn_blocking(move || {
            let r = std::fs::read(&file).map_err(anyhow::Error::from).and_then(|b| lumen::mihon::import(&app, &b));
            if cfg!(target_os = "android") { let _ = std::fs::remove_file(&file); }
            r
        }).await.map_err(anyhow::Error::from).and_then(|r| r);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            match r {
                Ok(v) => {
                    let un: Vec<String> = v["unmatched"].as_array().into_iter().flatten().map(|u| format!("{} ({})", s(u, "source"), u["count"])).collect();
                    let mut body = format!("{} manga, {} read chapters and {}.", v["manga"], v["read"], if v["categories"] == 1 { "1 category".to_string() } else { format!("{} categories", v["categories"]) });
                    if !un.is_empty() { body += &format!("\n\nThese came from sites Lumen doesn't have: {}. Add the site, or open a manga and tap the three dots → Move to another source. What you've read comes along.", un.join(", ")); }
                    crate::backup::ask(&ui, "manga-done", "Your Mihon library is here", &body, "OK");
                    crate::read::refresh(&ui);
                }
                Err(e) => crate::toast(ui.as_weak(), format!("Couldn't read it: {e}")),
            }
            crate::settings::reload(ui.as_weak());
        });
    });
}

// ---------------------------------------------------------------- categories of one manga

pub fn choose_cats(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let id = ui.global::<PageState>().get_id() as i64;
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let cats = engine.call("GET", "/api/manga/cats", None).await.unwrap_or(Value::Null);
        let lib = engine.call("GET", "/api/manga/library", None).await.unwrap_or(Value::Null);
        let mine: Vec<i64> = lib["manga"].as_array().into_iter().flatten().find(|m| m["id"].as_i64() == Some(id)).and_then(|m| m["cats"].as_array().map(|c| c.iter().filter_map(|x| x.as_i64()).collect())).unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let rows: Vec<Row> = cats.as_array().into_iter().flatten().map(|c| {
                let cid = c["id"].as_i64().unwrap_or(0);
                Row { id: cid as i32, title: s(c, "name").into(), read: mine.contains(&cid), ..Default::default() }
            }).collect();
            let ps = ui.global::<PageState>();
            ps.set_cats(ModelRc::from(Rc::new(VecModel::from(rows))));
            ps.set_picking_cats(true);
        });
    });
}

fn save_cats(ui: &AppWindow, new: String) {
    let Some(engine) = engine() else { return };
    let ps = ui.global::<PageState>();
    let id = ps.get_id();
    let mut cats: Vec<i64> = ps.get_cats().iter().filter(|c| c.read).map(|c| c.id as i64).collect();
    ps.set_picking_cats(false);
    ps.set_in_library(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = async {
            if !new.trim().is_empty() { if let Some(c) = engine.call("POST", "/api/manga/cats", Some(json!({ "name": new.trim() }))).await?["id"].as_i64() { cats.push(c); } }
            // Categories are part of the library, so the manga goes in it.
            engine.call("POST", &format!("/api/manga/m/{id}/library"), Some(json!({ "in": true }))).await?;
            engine.call("POST", "/api/manga/cats/assign", Some(json!({ "manga": [id], "cats": cats, "mode": "set" }))).await
        }.await;
        crate::toast(w.clone(), match r { Ok(_) => "Saved".into(), Err(e) => format!("Couldn't save it: {e}") });
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { crate::read::refresh(&ui); } });
    });
}

// ---------------------------------------------------------------- search every source / move

/// Opens the search over all sources. `moving`: picking a result moves the manga on screen there.
pub fn find(ui: &AppWindow, moving: bool) {
    let fs = ui.global::<FindState>();
    fs.set_moving(moving);
    fs.set_results(ModelRc::default());
    fs.set_note("".into());
    fs.set_check("".into());
    fs.set_query(if moving { ui.global::<PageState>().get_title() } else { "".into() });
    fs.set_open(true);
    if moving { search(ui); }
}

/// Looks for one title in all your sources.
pub fn find_for(ui: &AppWindow, title: &str) { find(ui, false); ui.global::<FindState>().set_query(title.into()); search(ui); }

fn search(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let fs = ui.global::<FindState>();
    let q = fs.get_query().trim().to_string();
    if q.is_empty() { return; }
    ui.invoke_focus_keys();
    fs.set_busy(true);
    fs.set_note("".into());
    fs.set_check("".into());
    let rows = Rc::new(VecModel::<Row>::default());
    fs.set_results(ModelRc::from(rows));
    FOUND.with(|f| f.borrow_mut().clear());
    let gen = GEN.with(|g| { let mut g = g.borrow_mut(); *g += 1; *g });
    let moving = fs.get_moving();
    let me = ui.global::<PageState>().get_id() as i64;
    let (w, scale) = (ui.as_weak(), ui.window().scale_factor());
    crate::rt().spawn(async move {
        let own = if moving { engine.call("GET", &format!("/api/manga/m/{me}"), None).await.unwrap_or(Value::Null) } else { Value::Null };
        // What you have already comes first (and without internet it's all there is).
        let mine = if moving { vec![] } else { have_of(&engine, &q).await };
        let have: std::collections::HashSet<String> = mine.iter().map(|m| s(m, "title").to_lowercase()).collect();
        if !mine.is_empty() { show_found(&w, &engine, String::new(), "In your library".into(), mine, gen, scale); }
        let list = engine.call("GET", "/api/manga/sources", None).await.unwrap_or(Value::Null);
        let srcs: Vec<(String, String)> = list["sources"].as_array().into_iter().flatten()
            .filter(|x| x["enabled"] != false && x["has_search"] != false && !(moving && (x["kind"] == "local" || x["id"] == own["src"])))
            .map(|x| (s(x, "id").to_string(), s(x, "name").to_string())).collect();
        let none = srcs.is_empty();
        let mut failed: Vec<String> = vec![];
        let mut checks: Vec<(String, String)> = vec![]; // (its name, its page)
        let mut set = tokio::task::JoinSet::new();
        let mut todo = srcs.into_iter();
        loop {
            while set.len() < 5 {
                let Some((id, name)) = todo.next() else { break };
                let (engine, q) = (engine.clone(), q.clone());
                set.spawn(async move {
                    let path = format!("/api/manga/src/{}/browse?mode=search&page=1&q={}", enc(&id), enc(&q));
                    let f = engine.call("GET", &path, None);
                    let r = tokio::time::timeout(std::time::Duration::from_secs(30), f).await.map_err(|_| anyhow::anyhow!("no answer")).and_then(|r| r);
                    (id, name, r)
                });
            }
            let Some(r) = set.join_next().await else { break };
            let Ok((id, name, r)) = r else { continue };
            let items: Vec<Value> = match r { Ok(v) => v["items"].as_array().cloned().unwrap_or_default().into_iter().take(6).filter(|i| !(i["in_library"] == true && have.contains(&s(i, "title").to_lowercase()))).collect(), Err(e) => { match crate::check::split(&e.to_string()).1 { Some(u) => checks.push((name, u)), None => failed.push(name) } continue; } };
            if items.is_empty() { continue; }
            show_found(&w, &engine, id, name, items, gen, scale);
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if GEN.with(|g| *g.borrow()) != gen { return; }
            let fs = ui.global::<FindState>();
            fs.set_busy(false);
            let empty = fs.get_results().row_count() == 0;
            // (one at a time: after the first, the next one asks)
            let one = checks.first().cloned().unwrap_or_default();
            fs.set_check_name(one.0.into());
            fs.set_check(one.1.into());
            fs.set_note(match (empty, failed.is_empty()) {
                (true, _) if none => if moving { "You have no other source to move it to. Add one in Settings → Manga → Manga sources.".into() } else { "No sources yet. Add one in Settings → Manga → Manga sources.".into() },
                (true, true) => format!("Nothing found for “{q}”"),
                (true, false) => format!("Nothing found. No answer from {}.", failed.join(", ")),
                (false, false) => format!("No answer from {}", failed.join(", ")),
                (false, true) => String::new(),
            }.into());
        });
    });
}

/// Of your library.
async fn have_of(engine: &lumen::Embedded, q: &str) -> Vec<Value> {
    let lib = engine.call("GET", "/api/manga/library", None).await.unwrap_or(Value::Null);
    let low = q.trim().to_lowercase();
    lib["manga"].as_array().into_iter().flatten().filter(|m| s(m, "title").to_lowercase().contains(&low)).take(12)
        .map(|m| json!({ "id": m["id"], "title": m["title"], "cover": format!("/api/manga/cover/{}", m["id"]), "in_library": true, "mine": true })).collect()
}
/// While typing: what you have. The sources are asked with Enter.
fn typed(ui: &AppWindow, q: String) {
    let Some(engine) = engine() else { return };
    let fs = ui.global::<FindState>();
    if fs.get_moving() { return; }
    let gen = GEN.with(|g| { let mut g = g.borrow_mut(); *g += 1; *g });
    (fs.set_busy(false), fs.set_note("".into()));
    if q.trim().is_empty() { fs.set_results(ModelRc::default()); FOUND.with(|f| f.borrow_mut().clear()); return; }
    let (w, scale) = (ui.as_weak(), ui.window().scale_factor());
    crate::rt().spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let mine = have_of(&engine, &q).await;
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w2.upgrade() { if GEN.with(|g| *g.borrow()) == gen { FOUND.with(|f| f.borrow_mut().clear()); ui.global::<FindState>().set_results(ModelRc::default()); } } });
        if !mine.is_empty() { show_found(&w, &engine, String::new(), "In your library".into(), mine, gen, scale); }
    });
}

/// Puts what one source found below the rest, and gets its covers.
fn show_found(w: &slint::Weak<AppWindow>, engine: &std::sync::Arc<lumen::Embedded>, id: String, name: String, items: Vec<Value>, gen: u64, scale: f32) {
    let (w2, engine2) = (w.clone(), engine.clone());
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = w2.upgrade() else { return };
        if GEN.with(|g| *g.borrow()) != gen { return; }
        let m = ui.global::<FindState>().get_results();
        let mut all: Vec<Row> = m.iter().collect();
        let start = all.len();
        for it in &items {
            all.push(Row { id: all.len() as i32, title: s(it, "title").into(), sub: SharedString::from(name.as_str()), badge: if it["in_library"] == true && it["mine"] != true { "In library".into() } else { "".into() }, ..Default::default() });
            FOUND.with(|f| f.borrow_mut().push((id.clone(), it.clone())));
        }
        ui.global::<FindState>().set_results(ModelRc::from(Rc::new(VecModel::from(all))));
        // covers
        let w3 = ui.as_weak();
        crate::rt().spawn(async move {
            for (k, it) in items.iter().enumerate() {
                let Some(img) = images::load(&engine2, s(it, "cover"), (40.0 * scale) as u32, (56.0 * scale) as u32, Slot::Shaped).await else { continue };
                let w = w3.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if GEN.with(|g| *g.borrow()) != gen { return; }
                    let m = ui.global::<FindState>().get_results();
                    if let Some(mut r) = m.row_data(start + k) { r.image = img.to_image(); r.has_image = true; m.set_row_data(start + k, r); }
                });
            }
        });
    });
}

fn pick(ui: &AppWindow, i: usize) {
    let Some((src, it)) = FOUND.with(|f| f.borrow().get(i).cloned()) else { return };
    let fs = ui.global::<FindState>();
    if fs.get_moving() {
        PICK.with(|p| *p.borrow_mut() = Some(i));
        fs.set_confirm(format!("“{}” moves to {}. What you've read, bookmarks and categories come along. Chapters you downloaded from the old source stay in Storage.", ui.global::<PageState>().get_title(),
            fs.get_results().row_data(i).map(|r| r.sub.to_string()).unwrap_or_default()).into());
        return;
    }
    crate::read::open_found(ui, src, it);
}

fn move_now(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let fs = ui.global::<FindState>();
    fs.set_confirm("".into());
    let Some((src, it)) = PICK.with(|p| p.borrow_mut().take()).and_then(|i| FOUND.with(|f| f.borrow().get(i).cloned())) else { return };
    let from = ui.global::<PageState>().get_id();
    fs.set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/manga/migrate", Some(json!({ "from": from, "src": src, "url": it["url"], "title": it["title"], "cover": it["cover"] }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let fs = ui.global::<FindState>();
            fs.set_busy(false);
            match r {
                Ok(v) => {
                    fs.set_open(false);
                    if let Some(id) = v["id"].as_i64() { crate::read::open_page(&ui, true, id); }
                    crate::toast(ui.as_weak(), format!("Moved. {} chapters were already read.", v["copied"]));
                    crate::read::refresh(&ui);
                }
                Err(e) => crate::toast(ui.as_weak(), format!("Couldn't move it: {}", plain(&e.to_string()))),
            }
        });
    });
}

pub fn wire(ui: &AppWindow) {
    let fs = ui.global::<FindState>();
    let w = ui.as_weak();
    fs.on_back(move || { if let Some(ui) = w.upgrade() { back(&ui); } });
    let w = ui.as_weak();
    fs.on_search(move || { if let Some(ui) = w.upgrade() { crate::past::add(&ui, "read", &ui.global::<FindState>().get_query()); search(&ui); } });
    let w = ui.as_weak();
    fs.on_open_check(move || { if let Some(ui) = w.upgrade() { crate::check::open(&ui, ui.global::<FindState>().get_check().to_string(), |ui| if ui.global::<FindState>().get_open() { search(ui); }); } });
    let w = ui.as_weak();
    fs.on_typed(move |q| { if let Some(ui) = w.upgrade() { typed(&ui, q.to_string()); } });
    let w = ui.as_weak();
    fs.on_pick(move |i| { if let Some(ui) = w.upgrade() { pick(&ui, i as usize); } });
    let w = ui.as_weak();
    fs.on_move_now(move || { if let Some(ui) = w.upgrade() { move_now(&ui); } });
    let ps = ui.global::<PageState>();
    let w = ui.as_weak();
    ps.on_choose_cats(move || { if let Some(ui) = w.upgrade() { choose_cats(&ui); } });
    let w = ui.as_weak();
    ps.on_toggle_cat(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<PageState>().get_cats();
        if let Some(mut c) = m.row_data(i as usize) { c.read = !c.read; m.set_row_data(i as usize, c); }
    });
    let w = ui.as_weak();
    ps.on_save_cats(move |new| { if let Some(ui) = w.upgrade() { save_cats(&ui, new.to_string()); } });
    let w = ui.as_weak();
    ui.global::<crate::PageState>().on_to_private(move || { if let Some(ui) = w.upgrade() { let ps = ui.global::<crate::PageState>(); crate::space::move_ask(&ui, vec![ps.get_id() as i64], &ps.get_title()); } });
    let w = ui.as_weak();
    ps.on_move_source(move || { if let Some(ui) = w.upgrade() { find(&ui, true); } });
}

/// Back on the search screen; true if it was open.
pub fn back(ui: &AppWindow) -> bool {
    let fs = ui.global::<FindState>();
    let ps = ui.global::<PageState>();
    if ps.get_picking_cats() { ps.set_picking_cats(false); return true; }
    if !fs.get_open() { return false; }
    if !fs.get_confirm().is_empty() { fs.set_confirm("".into()); return true; }
    fs.set_open(false);
    GEN.with(|g| *g.borrow_mut() += 1);
    ui.invoke_focus_keys();
    true
}

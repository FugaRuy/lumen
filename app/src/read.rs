//! Read tab: manga (library with categories, updates, history, browse sources), books, novels
//! and audiobooks (shelves, continue reading, free catalogs), the page for each series, source
//! browsing and book search.

use crate::images::{self, Slot};
use crate::{AppWindow, BookSearchState, BrowseState, Card, PageState, ReadState, Row};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const SECTIONS: [&str; 4] = ["manga", "book", "novel", "audiobook"];

#[derive(Default)]
struct St {
    /// manga library rows (all), for category filtering
    manga: Vec<Value>,
    cats: Vec<(i64, String)>,
    sources: Vec<Value>,
    // page
    page_rows: Vec<Value>,     // chapters / items in display order
    page_newest: bool,
    catalogs: Vec<Value>,
    // browse
    browse_src: String,
    browse_page: u32,
    browse_items: Vec<Value>,
    browse_gen: u64,
    // book search
    results: Vec<Value>,
    timer: Option<slint::Timer>,
}

thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { S.with(|s| f(&mut s.borrow_mut())) }
fn engine() -> Option<Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> { ModelRc::from(Rc::new(VecModel::from(v))) }

fn card(id: i64, title: &str, sub: String, badge: String, progress: f32, offline: bool) -> Card {
    Card { id: id as i32, is_source: true, title: title.into(), sub: sub.into(), badge: badge.into(), duration: "".into(), progress, offline, image: Default::default(), has_image: false }
}
fn row(id: i64, title: &str, sub: String) -> Row {
    Row { id: id as i32, title: title.into(), sub: sub.into(), badge: "".into(), read: false, status: "".into(), pct: 0.0, progress: 0.0, bookmark: false, image: Default::default(), has_image: false }
}

fn ago(ts: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let d = (now - ts).max(0);
    if ts <= 0 { String::new() } else if d < 3600 { format!("{} min ago", (d / 60).max(1)) } else if d < 86400 { format!("{} h ago", d / 3600) } else if d < 86400 * 2 { "1 day ago".into() } else if d < 86400 * 30 { format!("{} days ago", d / 86400) } else if d < 86400 * 60 { "1 month ago".into() } else if d < 86400 * 365 { format!("{} months ago", d / (86400 * 30)) } else if d < 86400 * 730 { "1 year ago".into() } else { format!("{} years ago", d / (86400 * 365)) }
}

/// Loads pictures into a card model (posters).
fn load_cards(ui: &AppWindow, which: &'static str, paths: Vec<String>, gen_check: impl Fn(&AppWindow) -> bool + Send + Clone + 'static) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    let (pw, ph) = ((110.0 * scale) as u32, (160.0 * scale) as u32);
    crate::rt().spawn(async move {
        for (i, p) in paths.into_iter().enumerate() {
            if p.is_empty() { continue; }
            let Some(img) = images::load(&engine, &p, pw, ph, Slot::Shaped).await else { continue };
            let w = w.clone();
            let check = gen_check.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if !check(&ui) { return; }
                let m = match which {
                    "library" => ui.global::<ReadState>().get_library(),
                    "continue" => ui.global::<ReadState>().get_continue_items(),
                    "recent" => ui.global::<ReadState>().get_recent(),
                    _ => ui.global::<BrowseState>().get_results(),
                };
                if let Some(mut c) = m.row_data(i) { c.image = img.to_image(); c.has_image = true; m.set_row_data(i, c); }
            });
        }
    });
}

fn load_rows(ui: &AppWindow, which: &'static str, paths: Vec<String>) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    let (pw, ph) = if which == "sources" { ((46.0 * scale) as u32, (46.0 * scale) as u32) } else { ((40.0 * scale) as u32, (56.0 * scale) as u32) };
    crate::rt().spawn(async move {
        for (i, p) in paths.into_iter().enumerate() {
            if p.is_empty() { continue; }
            let Some(img) = images::load(&engine, &p, pw, ph, Slot::Shaped).await else { continue };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                let m = match which {
                    "updates" => ui.global::<ReadState>().get_updates(),
                    "history" => ui.global::<ReadState>().get_history(),
                    "sources" => ui.global::<ReadState>().get_sources(),
                    _ => ui.global::<BookSearchState>().get_results(),
                };
                if let Some(mut r) = m.row_data(i) { r.image = img.to_image(); r.has_image = true; m.set_row_data(i, r); }
            });
        }
    });
}

// ---------------------------------------------------------------- tab

pub fn refresh(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let rs = ui.global::<ReadState>();
    let section = rs.get_section().clamp(0, 3) as usize;
    let view = rs.get_manga_view();
    let book_view = rs.get_book_view();
    rs.set_loading(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        if section == 0 {
            match view {
                0 => {
                    let lib = engine.call("GET", "/api/manga/library", None).await.unwrap_or(Value::Null);
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = w.upgrade() else { return };
                        let rs = ui.global::<ReadState>();
                        rs.set_loading(false);
                        rs.set_updating(lib["updating"] == true);
                        let mut manga = lib["manga"].as_array().cloned().unwrap_or_default();
                        // most recently read first, then newest chapters
                        manga.sort_by_key(|m| std::cmp::Reverse((m["last_read"].as_i64().unwrap_or(0)).max(m["fav_at"].as_i64().unwrap_or(0))));
                        let cats: Vec<(i64, String)> = lib["cats"].as_array().into_iter().flatten().map(|c| (c["id"].as_i64().unwrap_or(0), c["name"].as_str().unwrap_or("").to_string())).collect();
                        let mut names: Vec<SharedString> = vec!["All".into()];
                        names.extend(cats.iter().map(|c| SharedString::from(c.1.as_str())));
                        rs.set_cats(model(names));
                        with(|s| { s.manga = manga; s.cats = cats; });
                        show_library(&ui);
                    });
                }
                1 => {
                    let u = engine.call("GET", "/api/manga/updates", None).await.unwrap_or(Value::Null);
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = w.upgrade() else { return };
                        let rs = ui.global::<ReadState>();
                        rs.set_loading(false);
                        rs.set_updating(u["state"]["running"] == true);
                        let list = u["list"].as_array().cloned().unwrap_or_default();
                        let rows: Vec<Row> = list.iter().map(|x| {
                            let mut r = row(x["id"].as_i64().unwrap_or(0), x["manga_title"].as_str().unwrap_or(""), format!("{} · {}", x["title"].as_str().unwrap_or(""), ago(x["at"].as_i64().unwrap_or(0))));
                            r.read = x["read"] == true;
                            r.status = if x["status"] == "done" { "done".into() } else { "".into() };
                            r.bookmark = x["bookmark"] == true;
                            r
                        }).collect();
                        rs.set_updates(model(rows));
                        load_rows(&ui, "updates", list.iter().map(|x| format!("/api/manga/cover/{}", x["manga"].as_i64().unwrap_or(0))).collect());
                    });
                }
                2 => {
                    let h = engine.call("GET", "/api/manga/history", None).await.unwrap_or(Value::Null);
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = w.upgrade() else { return };
                        let rs = ui.global::<ReadState>();
                        rs.set_loading(false);
                        let list = h["list"].as_array().cloned().unwrap_or_default();
                        let rows: Vec<Row> = list.iter().map(|x| {
                            // "next" is the chapter after the last one finished
                            let (id, what) = match x["next"]["id"].as_i64() {
                                Some(n) => (n, format!("Next: {}", x["next"]["title"].as_str().unwrap_or(""))),
                                None => (x["id"].as_i64().unwrap_or(0), x["title"].as_str().unwrap_or("").to_string()),
                            };
                            row(id, x["manga_title"].as_str().unwrap_or(""), format!("{what} · {}", ago(x["at"].as_i64().unwrap_or(0))))
                        }).collect();
                        rs.set_history(model(rows));
                        load_rows(&ui, "history", list.iter().map(|x| format!("/api/manga/cover/{}", x["manga"].as_i64().unwrap_or(0))).collect());
                    });
                }
                _ => {
                    let s = engine.call("GET", "/api/manga/sources", None).await.unwrap_or(Value::Null);
                    let newer = engine.call("GET", "/api/ext", None).await.ok().and_then(|v| v["updates"].as_array().map(|u| u.len())).unwrap_or(0);
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = w.upgrade() else { return };
                        let rs = ui.global::<ReadState>();
                        rs.set_store_updates(newer as i32);
                        rs.set_loading(false);
                        let mut list: Vec<Value> = s["sources"].as_array().cloned().unwrap_or_default().into_iter().filter(|x| x["enabled"] != false).collect();
                        list.sort_by_key(|x| (x["pinned"] != true, x["name"].as_str().unwrap_or("").to_lowercase()));
                        let rows: Vec<Row> = list.iter().map(|x| {
                            let mut sub = vec![];
                            if let Some(l) = x["lang"].as_str().filter(|l| !l.is_empty()) { sub.push(crate::stores::language(l)); }
                            if let Some(a) = x["about"].as_str().filter(|a| !a.is_empty()) { sub.push(a.chars().take(80).collect()); }
                            if x["kind"] == "apk" { sub = vec![crate::stores::language(x["lang"].as_str().unwrap_or(""))]; if x["nsfw"] == true { sub.push("18+".into()); } }
                            let mut r = row(0, x["name"].as_str().unwrap_or(""), sub.join(" · "));
                            r.bookmark = x["pinned"] == true;
                            r
                        }).collect();
                        let icons: Vec<String> = list.iter().map(|x| x["icon"].as_str().unwrap_or("").to_string()).collect();
                        with(|st| st.sources = list);
                        rs.set_sources(model(rows));
                        load_rows(&ui, "sources", icons);
                    });
                }
            }
        } else {
            let sec = SECTIONS[section];
            if book_view == 1 && section != 2 {
                let l = engine.call("GET", "/api/catalogs", None).await.unwrap_or(Value::Null);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    let rs = ui.global::<ReadState>();
                    rs.set_loading(false);
                    let l = l.as_array().cloned().unwrap_or_default();
                    // (listening has its own: LibriVox)
                    let mut l: Vec<Value> = if section == 3 { l.into_iter().filter(|c| c["builtin"] != true).collect() } else { l };
                    if section == 3 { l.insert(0, json!({ "id": 0, "title": "LibriVox", "builtin": true, "listen": true })); }
                    rs.set_catalogs(model(l.iter().map(|c| { let mut r = row(c["id"].as_i64().unwrap_or(0), c["title"].as_str().unwrap_or(""), if c["listen"] == true { "Built in, thousands of free audiobooks".into() } else if c["builtin"] == true { "Built in, more than 75,000 free books".into() } else { c["url"].as_str().unwrap_or("").split("://").last().unwrap_or("").to_string() }); r.read = c["builtin"] == true; r }).collect()));
                    with(|s| s.catalogs = l);
                });
                return;
            }
            let home = engine.call("GET", &format!("/api/read/home?section={sec}"), None).await.unwrap_or(Value::Null);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                let rs = ui.global::<ReadState>();
                if rs.get_section() as usize != section { return; }
                rs.set_loading(false);
                // Without internet: what's on the phone.
                let off = crate::net::off();
                let sec2 = section;
                let mut shelves: Vec<Value> = home["shelves"].as_array().cloned().unwrap_or_default().into_iter().filter(|s| !off || s["downloaded"].as_i64().unwrap_or(0) > 0).collect();
                let mut cont: Vec<Value> = home["continue"].as_array().cloned().unwrap_or_default().into_iter().filter(|i| !off || i["status"] == "done").collect();
                // An audiobook is one book, in one file or in thirty: a file that stands alone is a book of its own, and of
                // one in parts only the part you're in is under "Continue".
                if section == 3 {
                    let alone = |s: &Value| s["url"] == "lumen:audiobooks";
                    let one = shelves.iter().find(|s| alone(s)).and_then(|s| s["id"].as_i64());
                    let mut seen = std::collections::HashSet::new();
                    cont.retain(|i| i["source_id"].as_i64() == one || seen.insert(i["source_id"].as_i64()));
                    if let (Some(at), Some(sid)) = (shelves.iter().position(alone), one) {
                        let l = crate::ENGINE.get().and_then(|e| e.app.db.items(&lumen::db::ItemQuery { source: Some(sid), sort: Some("title".into()), limit: Some(2000), ..Default::default() }).ok()).unwrap_or_default();
                        let books: Vec<Value> = l.iter().filter(|i| !off || i.status == "done").map(|i| json!({ "item": i.id, "title": i.title, "author": i.uploader, "position": i.position, "duration": i.duration, "watched": i.watched, "status": i.status, "thumb": i.thumb })).collect();
                        shelves.splice(at..=at, books);
                    }
                }
                let cont_ids: Vec<i64> = cont.iter().filter_map(|i| i["id"].as_i64()).collect();
                let recent: Vec<Value> = home["recent"].as_array().cloned().unwrap_or_default().into_iter().filter(|i| !cont_ids.contains(&i["id"].as_i64().unwrap_or(0)) && (!off || i["status"] == "done"))
                    .take(if section >= 2 { 0 } else { 20 }).collect(); // (a novel's chapters and the parts of an audiobook aren't titles: those are under "Your novels")
                let item_card = |i: &Value| {
                    let d = i["duration"].as_f64().unwrap_or(0.0);
                    let p = i["position"].as_f64().unwrap_or(0.0);
                    let mut c = card(i["id"].as_i64().unwrap_or(0), i["title"].as_str().unwrap_or(""), i["source_title"].as_str().unwrap_or("").to_string(), "".into(), if d > 0.0 { (p / d) as f32 } else { 0.0 }, i["status"] == "done");
                    c.is_source = false;
                    c
                };
                rs.set_recent(model(recent.iter().map(item_card).collect()));
                rs.set_library(model(shelves.iter().map(|s| {
                    if let Some(id) = s["item"].as_i64() {
                        let d = s["duration"].as_f64().unwrap_or(0.0);
                        let sub = match s["author"].as_str().unwrap_or("") { "" if d > 0.0 => crate::detail::how_long(d), a => a.to_string() };
                        let at = if d > 0.0 && s["watched"] != true { (s["position"].as_f64().unwrap_or(0.0) / d) as f32 } else { 0.0 };
                        let mut c = card(id, s["title"].as_str().unwrap_or(""), sub, "".into(), at, s["status"] == "done");
                        c.is_source = false;
                        return c;
                    }
                    let total = s["total"].as_i64().unwrap_or(0);
                    let read = s["read"].as_i64().unwrap_or(0);
                    let sub = if total > 1 && read == 0 && sec2 == 3 { format!("{total} parts") } else if total > 1 { format!("{read} of {total}") } else { s["author"].as_str().unwrap_or("").to_string() };
                    card(s["id"].as_i64().unwrap_or(0), s["title"].as_str().unwrap_or(""), sub, "".into(), 0.0, s["downloaded"].as_i64().unwrap_or(0) > 0 && s["downloaded"] == s["total"])
                }).collect()));
                rs.set_continue_items(model(cont.iter().map(item_card).collect()));
                let check = move |ui: &AppWindow| ui.global::<ReadState>().get_section() as usize == sec2;
                load_cards(&ui, "library", shelves.iter().map(|s| match s["item"].as_i64() { Some(i) if s["status"] == "done" => format!("/api/read/item/{i}/cover"), Some(_) => s["thumb"].as_str().unwrap_or("").to_string(), None => format!("/api/cover/s/{}", s["id"].as_i64().unwrap_or(0)) }).collect(), check);
                let cover = |i: &Value| if i["status"] == "done" { format!("/api/read/item/{}/cover", i["id"].as_i64().unwrap_or(0)) } else { i["thumb"].as_str().unwrap_or("").to_string() };
                load_cards(&ui, "continue", cont.iter().map(cover).collect(), check);
                load_cards(&ui, "recent", recent.iter().map(cover).collect(), check);
            });
        }
    });
}

/// Pulled down: new chapters in the library (Library and Updates), newer sources (Browse), else the same list again.
pub fn again(ui: &AppWindow) {
    let rs = ui.global::<ReadState>();
    if rs.get_section() == 0 && rs.get_manga_view() < 2 && !crate::net::off() { rs.invoke_check_updates(); } else { refresh(ui); }
}

fn show_library(ui: &AppWindow) {
    let rs = ui.global::<ReadState>();
    let cat = rs.get_cat();
    let (list, cats) = with(|s| (s.manga.clone(), s.cats.clone()));
    let want = if cat > 0 { cats.get(cat as usize - 1).map(|c| c.0) } else { None };
    let shown: Vec<Value> = list.into_iter().filter(|m| !crate::net::off() || m["downloaded"].as_i64().unwrap_or(0) > 0).filter(|m| want.is_none_or(|c| m["cats"].as_array().is_some_and(|a| a.iter().any(|x| x.as_i64() == Some(c))))).collect();
    rs.set_library(model(shown.iter().map(|m| {
        let unread = m["unread"].as_i64().unwrap_or(0);
        let new = m["new"].as_i64().unwrap_or(0);
        let badge = if new > 0 { format!("{new} new") } else if unread > 0 { unread.to_string() } else { String::new() };
        card(m["id"].as_i64().unwrap_or(0), m["title"].as_str().unwrap_or(""), m["src_name"].as_str().unwrap_or("").to_string(), badge, 0.0, m["downloaded"].as_i64().unwrap_or(0) > 0)
    }).collect()));
    let check = |ui: &AppWindow| ui.global::<ReadState>().get_section() == 0;
    load_cards(ui, "library", shown.iter().map(|m| format!("/api/manga/cover/{}", m["id"].as_i64().unwrap_or(0))).collect(), check);
}

// ---------------------------------------------------------------- series page

pub fn open_page(ui: &AppWindow, manga: bool, id: i64) {
    let ps = ui.global::<PageState>();
    ps.set_open(true);
    ps.set_manga(manga);
    ps.set_id(id as i32);
    ps.set_rows(ModelRc::default());
    ps.set_has_cover(false);
    crate::look::page(ui, "book", None);
    ps.set_title("".into());
    ps.set_sub("".into());
    ps.set_summary("".into());
    ps.set_warning("".into());
    ps.set_check("".into());
    load_page(ui, true);
    // keep download states fresh while open
    let t = slint::Timer::default();
    let w = ui.as_weak();
    t.start(slint::TimerMode::Repeated, Duration::from_secs(3), move || {
        let Some(ui) = w.upgrade() else { return };
        let ps = ui.global::<PageState>();
        if !ps.get_open() || ui.global::<crate::ReaderState>().get_open() { return; }
        if ps.get_rows().iter().any(|r| r.status == "queued" || r.status == "downloading") { load_page(&ui, false); }
    });
    with(|s| s.timer = Some(t));
}

fn load_page(ui: &AppWindow, full: bool) {
    let Some(engine) = engine() else { return };
    let ps = ui.global::<PageState>();
    let (manga, id) = (ps.get_manga(), ps.get_id() as i64);
    if full { ps.set_loading(true); }
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let v = if manga { engine.call("GET", &format!("/api/manga/m/{id}"), None).await } else { engine.call("GET", &format!("/api/read/shelf/{id}"), None).await };
        let jobs = engine.app.jobs.snapshot();
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            let ps = ui.global::<PageState>();
            if ps.get_id() as i64 != id { return; }
            ps.set_loading(false);
            let v = match v { Ok(v) => v, Err(e) => { ps.set_warning(format!("{}", crate::manga::plain(&e.to_string())).into()); return; } };
            let rows: Vec<Value>;
            if manga {
                ps.set_title(v["title"].as_str().unwrap_or("").into());
                let mut sub = vec![];
                if let Some(a) = v["author"].as_str().filter(|a| !a.is_empty()) { sub.push(a.to_string()); }
                if let Some(s) = v["status"].as_str().filter(|s| !s.is_empty()) { sub.push(s.to_string()); }
                if let Some(n) = v["source_name"].as_str().or(v["src_name"].as_str()).filter(|n| !n.is_empty()) { sub.push(n.to_string()); }
                ps.set_sub(sub.join(" · ").into());
                let mut summary = v["summary"].as_str().unwrap_or("").trim().to_string();
                if let Some(g) = v["genres"].as_str().filter(|g| !g.is_empty()) { summary = if summary.is_empty() { g.to_string() } else { format!("{summary}\n\n{g}") }; }
                ps.set_summary(summary.into());
                ps.set_in_library(v["in_library"] == true);
                if let Some(site) = v["mihon_site"].as_str() { ps.set_warning(format!("From your Mihon backup. Lumen doesn't have its site, “{site}”, yet. Tap the three dots → Move to another source: what you've read comes along.").into()); }
                else if let Some(wn) = v["warning"].as_str() { let (words, check) = crate::check::split(wn); ps.set_warning(words.into()); ps.set_check(check.unwrap_or_default().into()); }
                rows = v["chapters"].as_array().cloned().unwrap_or_default();
                ps.set_unit("chapter".into());
            } else {
                ps.set_title(v["source"]["title"].as_str().unwrap_or("").into());
                let author = v["shelf"]["author"].as_str().unwrap_or("");
                let n = v["items"].as_array().map(|a| a.len()).unwrap_or(0);
                let unit = match v["section"].as_str() { Some("novel") => "chapter", Some("audiobook") => "part", Some("manga") => "chapter", _ => "book" };
                ps.set_unit(unit.into());
                let n = format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
                ps.set_sub(if author.is_empty() { n } else { format!("{author} · {n}") }.into());
                ps.set_summary(v["shelf"]["summary"].as_str().unwrap_or("").into());
                ps.set_in_library(v["source"]["follow"] == true);
                rows = v["items"].as_array().cloned().unwrap_or_default().into_iter().map(|mut i| { i["read"] = i["watched"].clone(); i }).collect();
            }
            let newest = with(|s| { s.page_rows = rows.clone(); s.page_newest });
            ps.set_newest_first(newest);
            show_rows(&ui, &jobs);
            // resume: first unread (or the one in progress)
            let next = rows.iter().find(|r| r["read"] != true && r["position"].as_f64().unwrap_or(0.0) > 0.0).or_else(|| rows.iter().find(|r| r["read"] != true));
            let started = rows.iter().any(|r| r["read"] == true || r["position"].as_f64().unwrap_or(0.0) > 0.0);
            ps.set_resume_label(match next {
                Some(r) if started => format!("Continue: {}", r["title"].as_str().unwrap_or("")),
                Some(_) => if manga { "Start reading".to_string() } else { "Start".into() },
                None => if rows.is_empty() { "Nothing to read yet".into() } else { "Read again".into() },
            }.into());
        });
        if full {
            let path = if manga { format!("/api/manga/cover/{id}") } else { format!("/api/cover/s/{id}") };
            if let Some(img) = images::load(&engine, &path, (112.0 * scale) as u32, (160.0 * scale) as u32, Slot::Shaped).await {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    let ps = ui.global::<PageState>();
                    if ps.get_id() as i64 == id { ps.set_cover(img.to_image()); ps.set_has_cover(true); crate::look::page(&ui, "book", Some(&img)); }
                });
            }
        }
    });
}

fn show_rows(ui: &AppWindow, jobs: &[lumen::jobs::Job]) {
    let ps = ui.global::<PageState>();
    let (mut rows, newest) = with(|s| (s.page_rows.clone(), s.page_newest));
    if newest { rows.reverse(); }
    let manga = ps.get_manga();
    let list: Vec<Row> = rows.iter().map(|r| {
        let id = r["id"].as_i64().unwrap_or(0);
        let mut sub = vec![];
        if manga {
            if let Some(d) = r["date"].as_i64().filter(|d| *d > 0) { sub.push(ago(d)); }
            if let Some(s) = r["scanlator"].as_str().filter(|s| !s.is_empty()) { sub.push(s.to_string()); }
            let pos = r["position"].as_f64().unwrap_or(0.0);
            if r["read"] != true && pos > 0.0 { sub.push(format!("Page {}", pos as i64 + 1)); }
        } else {
            if let Some(a) = r["uploader"].as_str().filter(|a| !a.is_empty()) { sub.push(a.to_string()); }
            if r["read"] != true && r["position"].as_f64().unwrap_or(0.0) > 0.0 { sub.push("Started".into()); }
        }
        let job = jobs.iter().find(|j| j.item_id == Some(id) && (j.status == "running" || j.status == "queued"));
        let status = match (r["status"].as_str().unwrap_or(""), job) {
            ("done", _) => "done",
            (_, Some(j)) if j.status == "queued" => "queued",
            (_, Some(_)) => "downloading",
            ("error", _) => "error",
            _ => "remote",
        };
        let mut x = row(id, r["title"].as_str().unwrap_or(""), sub.join(" · "));
        x.read = r["read"] == true;
        x.status = status.into();
        x.pct = job.map(|j| j.progress / 100.0).unwrap_or(0.0);
        x.bookmark = r["bookmark"] == true;
        x
    }).collect();
    ps.set_rows(model(list));
}

/// After the reader closes: the page and lists show what you read.
pub fn after_reading(ui: &AppWindow) {
    if ui.global::<PageState>().get_open() { load_page(ui, false); }
    if ui.get_tab() == crate::TAB_READ { refresh(ui); }
}

fn open_item(ui: &AppWindow, id: i64) {
    let Some(engine) = engine() else { return };
    let Some(it) = engine.app.db.item(id) else { return };
    // (Not on the phone yet: an audiobook plays straight from the site; the reader gets a book or a chapter first.)
    if it.section == "audiobook" { crate::music::play_talk(ui, id); } else { crate::reader::open(ui, id); }
}

// ---------------------------------------------------------------- browse a manga source

fn open_source(ui: &AppWindow, i: usize) {
    let Some(src) = with(|s| s.sources.get(i).cloned()) else { return };
    let bs = ui.global::<BrowseState>();
    bs.set_open(true);
    bs.set_title(src["name"].as_str().unwrap_or("").into());
    bs.set_has_latest(src["has_latest"] == true);
    bs.set_query("".into());
    bs.set_mode(0);
    bs.set_has_filters(src["kind"] == "apk");
    bs.set_filtering(false);
    bs.set_check("".into());
    crate::filters::forget();
    with(|s| { s.browse_src = src["id"].as_str().unwrap_or("").to_string(); s.browse_page = 0; s.browse_items.clear(); });
    browse(ui, true);
}

fn browse(ui: &AppWindow, fresh: bool) {
    let Some(engine) = engine() else { return };
    let bs = ui.global::<BrowseState>();
    let mode = match bs.get_mode() { 1 => "latest", 2 => "search", _ => "popular" };
    let q = bs.get_query().to_string();
    let (src, page, gen) = with(|s| {
        if fresh { s.browse_page = 0; s.browse_items.clear(); s.browse_gen += 1; }
        s.browse_page += 1;
        (s.browse_src.clone(), s.browse_page, s.browse_gen)
    });
    if fresh { bs.set_results(ModelRc::default()); }
    let filters = if mode == "search" { crate::filters::chosen(&src) } else { Value::Null };
    bs.set_busy(true);
    bs.set_note("".into());
    bs.set_check("".into());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", &format!("/api/manga/src/{src}/browse"), Some(json!({ "mode": mode, "page": page, "q": q, "filters": filters }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if with(|s| s.browse_gen) != gen { return; }
            let bs = ui.global::<BrowseState>();
            bs.set_busy(false);
            match r {
                Ok(v) => {
                    let items = v["items"].as_array().cloned().unwrap_or_default();
                    bs.set_has_next(v["has_next"] == true);
                    let start = with(|s| { let n = s.browse_items.len(); s.browse_items.extend(items.clone()); n });
                    let m = bs.get_results();
                    let vm = if fresh || m.row_count() == 0 { let vm = Rc::new(VecModel::<Card>::default()); bs.set_results(ModelRc::from(vm.clone())); vm } else {
                        // rebuild as a VecModel we can push to
                        let all: Vec<Card> = m.iter().collect();
                        let vm = Rc::new(VecModel::from(all)); bs.set_results(ModelRc::from(vm.clone())); vm
                    };
                    for (k, it) in items.iter().enumerate() {
                        let mut c = card((start + k) as i64, it["title"].as_str().unwrap_or(""), String::new(), if it["in_library"] == true { "In library".into() } else { String::new() }, 0.0, false);
                        c.is_source = false;
                        vm.push(c);
                    }
                    if with(|s| s.browse_items.is_empty()) { bs.set_note("Nothing found".into()); }
                    // covers for the new ones (row index = start + k)
                    let paths: Vec<String> = (0..start).map(|_| String::new()).chain(items.iter().map(|it| it["cover"].as_str().unwrap_or("").to_string())).collect();
                    let g = gen;
                    load_cards(&ui, "browse", paths, move |_| with(|s| s.browse_gen) == g);
                }
                Err(e) => { let (words, check) = crate::check::split(&e.to_string()); bs.set_note(words.into()); bs.set_check(check.unwrap_or_default().into()); with(|s| s.browse_page = s.browse_page.saturating_sub(1)); }
            }
        });
    });
}

/// "Show results" in the filters: a search with them (and the words, when there are any).
pub fn filtered(ui: &AppWindow, on: bool) {
    let bs = ui.global::<BrowseState>();
    bs.set_filtering(on);
    bs.set_mode(if on || !bs.get_query().trim().is_empty() { 2 } else { 0 });
    browse(ui, true);
}

/// Read → Manga → Browse.
pub fn show_browse(ui: &AppWindow) { ui.global::<ReadState>().set_manga_view(3); show(ui, "manga"); }

/// Opens a manga found by the search over all sources.
pub fn open_found(ui: &AppWindow, src: String, it: Value) {
    with(|s| { s.browse_src = src; s.browse_items = vec![it]; });
    open_result(ui, 0);
}

fn open_result(ui: &AppWindow, i: usize) {
    let Some(engine) = engine() else { return };
    let (src, it) = with(|s| (s.browse_src.clone(), s.browse_items.get(i).cloned()));
    let Some(it) = it else { return };
    if let Some(id) = it["id"].as_i64() { open_page(ui, true, id); return; }
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/manga/open", Some(json!({ "src": src, "url": it["url"], "title": it["title"], "cover": it["cover"], "library": false }))).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            match r {
                Ok(v) => { if let Some(id) = v["id"].as_i64() { with(|s| if let Some(x) = s.browse_items.get_mut(i) { x["id"] = json!(id); }); open_page(&ui, true, id); } }
                Err(e) => crate::toast(ui.as_weak(), format!("Couldn't open it: {}", crate::manga::plain(&e.to_string()))),
            }
        });
    });
}

// ---------------------------------------------------------------- book search

/// Looks for a book by its title (from "Pick for me").
pub fn find_book(ui: &AppWindow, q: String, section: i32) {
    let rs = ui.global::<ReadState>();
    if rs.get_section() != section { rs.set_section(section); }
    let bs = ui.global::<BookSearchState>();
    bs.set_query(q.as_str().into()); bs.set_results(Default::default()); bs.set_open(true);
    book_search(ui, q);
}
fn book_search(ui: &AppWindow, q: String) {
    let Some(engine) = engine() else { return };
    let section = SECTIONS[(ui.global::<ReadState>().get_section().clamp(1, 3)) as usize];
    let bs = ui.global::<BookSearchState>();
    bs.set_busy(true);
    bs.set_note("".into());
    ui.invoke_focus_keys();
    let w = ui.as_weak();
    static NOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let gen = NOW.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    crate::rt().spawn(async move {
        let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
        let r = engine.call("GET", &format!("/api/read/search?section={section}&q={}", enc(&q)), None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if NOW.load(std::sync::atomic::Ordering::Relaxed) != gen { return; } // (something else was typed since)
            let bs = ui.global::<BookSearchState>();
            bs.set_busy(false);
            match r {
                Ok(v) => {
                    let list = v["results"].as_array().cloned().unwrap_or_default();
                    let errs: Vec<String> = v["errors"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(String::from)).collect();
                    if list.is_empty() { bs.set_note(if errs.is_empty() { format!("Nothing found for “{q}”") } else { errs.join("\n") }.into()); }
                    bs.set_results(model(list.iter().enumerate().map(|(i, x)| {
                        let mut sub = vec![];
                        if let Some(a) = x["author"].as_str().filter(|a| !a.is_empty()) { sub.push(a.to_string()); }
                        if let Some(f) = x["from"].as_str().filter(|a| !a.is_empty()) { sub.push(f.to_string()); }
                        row(i as i64, x["title"].as_str().unwrap_or(""), sub.join(" · "))
                    }).collect()));
                    load_rows(&ui, "search", list.iter().map(|x| x["thumb"].as_str().or(x["cover"].as_str()).unwrap_or("").to_string()).collect());
                    with(|s| s.results = list);
                }
                Err(e) => bs.set_note(format!("Couldn't search: {}", crate::manga::plain(&e.to_string())).into()),
            }
        });
    });
}

fn book_add(ui: &AppWindow, i: usize, download: bool) {
    let Some(engine) = engine() else { return };
    let Some(x) = with(|s| s.results.get(i).cloned()) else { return };
    let section = SECTIONS[(ui.global::<ReadState>().get_section().clamp(1, 3)) as usize];
    let url = x["url"].as_str().or(x["link"].as_str()).unwrap_or("").to_string();
    let w = ui.as_weak();
    crate::toast(ui.as_weak(), "Adding…".into());
    crate::rt().spawn(async move {
        match engine.call("POST", "/api/read/add", Some(json!({ "section": section, "url": url, "hint": x, "download": download }))).await {
            Ok(v) => {
                let q = v["queued"].as_i64().unwrap_or(0);
                crate::toast(w.clone(), if q > 0 { format!("Downloading “{}” — tap it on the Read tab when it's ready", v["title"].as_str().unwrap_or("")) } else { format!("Added “{}”", v["title"].as_str().unwrap_or("")) });
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    refresh(&ui);
                    if let Some(sid) = v["source_id"].as_i64() { ui.global::<BookSearchState>().set_open(false); open_page(&ui, false, sid); }
                });
            }
            Err(e) => crate::toast(w, format!("Couldn't add it: {}", crate::manga::plain(&e.to_string()))),
        }
    });
}

fn find_books(ui: &AppWindow) {
    let bs = ui.global::<BookSearchState>();
    let listen = ui.global::<ReadState>().get_section() == 3;
    bs.set_hint(if listen { "In LibriVox and your own sources" } else { "In Project Gutenberg, Open Library and your own sources" }.into());
    // (what was found among the books isn't something to listen to, and the other way round)
    if bs.get_listen() != listen { bs.set_listen(listen); bs.set_query("".into()); bs.set_note("".into()); bs.set_results(Default::default()); with(|s| s.results.clear()); }
    bs.set_open(true);
}

/// Goes to one part of the Read tab ("manga", "book", "novel" or "audiobook").
pub fn show(ui: &AppWindow, section: &str) {
    ui.global::<ReadState>().set_section(SECTIONS.iter().position(|s| *s == section).unwrap_or(0) as i32);
    if ui.get_tab() == crate::TAB_READ { refresh(ui); } else { ui.set_tab(crate::TAB_READ); ui.invoke_tab_changed(crate::TAB_READ); }
}

/// Read → Books → search, from anywhere.
pub fn open_search(ui: &AppWindow) {
    show(ui, "book");
    find_books(ui);
}

// ---------------------------------------------------------------- wiring

pub fn wire(ui: &AppWindow) {
    let rs = ui.global::<ReadState>();
    let w = ui.as_weak();
    rs.on_refresh(move || { if let Some(ui) = w.upgrade() { refresh(&ui); } });
    let w = ui.as_weak();
    rs.on_pick_cat(move |i| { if let Some(ui) = w.upgrade() { ui.global::<ReadState>().set_cat(i); show_library(&ui); } });
    let w = ui.as_weak();
    rs.on_open_manga(move |id| { if let Some(ui) = w.upgrade() { open_page(&ui, true, id as i64); } });
    let w = ui.as_weak();
    rs.on_open_shelf(move |id| { if let Some(ui) = w.upgrade() { open_page(&ui, false, id as i64); } });
    let w = ui.as_weak();
    rs.on_open_item(move |id| { if let Some(ui) = w.upgrade() { open_item(&ui, id as i64); } });
    let w = ui.as_weak();
    rs.on_open_source(move |i| { if let Some(ui) = w.upgrade() { open_source(&ui, i as usize); } });
    let w = ui.as_weak();
    rs.on_add_link(move || { if let Some(ui) = w.upgrade() { let s = ui.global::<ReadState>().get_section().clamp(0, 3); crate::addlink::open_reading(&ui, SECTIONS[s as usize]); } });
    let w = ui.as_weak();
    rs.on_search(move || {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReadState>();
        if rs.get_section() == 0 {
            crate::manga::find(&ui, false);
        } else { find_books(&ui); }
    });
    let w = ui.as_weak();
    rs.on_add_source(move || { if let Some(ui) = w.upgrade() { crate::connect::open(&ui, ""); } });
    let w = ui.as_weak();
    rs.on_open_stores(move || { if let Some(ui) = w.upgrade() { crate::stores::open(&ui, ""); } });
    let w = ui.as_weak();
    rs.on_source_settings(move |i| { if let (Some(ui), Some(x)) = (w.upgrade(), with(|s| s.sources.get(i as usize).cloned())) { crate::settings::open_page(&ui, &if x["kind"] == "apk" { format!("manga-ext:{}", x["origin"].as_str().unwrap_or("")) } else { format!("manga-src:{}", x["id"].as_str().unwrap_or("")) }); } });
    let w = ui.as_weak();
    rs.on_open_catalog(move |i| { if let (Some(ui), Some(c)) = (w.upgrade(), with(|s| s.catalogs.get(i as usize).cloned())) { if c["listen"] == true { find_books(&ui); return book_search(&ui, String::new()); } crate::catalogs::open(&ui, c["url"].as_str().unwrap_or(""), c["title"].as_str().unwrap_or("")); } });
    let w = ui.as_weak();
    rs.on_remove_catalog(move |i| { if let (Some(ui), Some(c)) = (w.upgrade(), with(|s| s.catalogs.get(i as usize).cloned())) { crate::backup::ask(&ui, &format!("catalog-del:{}", c["id"]), &format!("Remove {}?", c["title"].as_str().unwrap_or("this catalog")), "Books you saved from it stay.", "Remove"); } });
    let w = ui.as_weak();
    rs.on_test_sources({ let w = w.clone(); move || { if let Some(ui) = w.upgrade() { crate::tester::open(&ui); } } });
    rs.on_manage_sources(move || { if let Some(ui) = w.upgrade() { crate::settings::open_page(&ui, "manga-sources"); } });
    let w = ui.as_weak();
    rs.on_check_updates(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        ui.global::<ReadState>().set_updating(true);
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/manga/updates/run", Some(json!({}))).await {
                Ok(_) => crate::toast(w.clone(), "Checking your library for new chapters…".into()),
                Err(e) => crate::toast(w.clone(), format!("Couldn't check: {}", crate::manga::plain(&e.to_string()))),
            }
            // look again a few times while it runs
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_secs(4)).await;
                let st = engine.call("GET", "/api/manga/updates", None).await.unwrap_or(Value::Null);
                let running = st["state"]["running"] == true;
                let w2 = w.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w2.upgrade() { if ui.get_tab() == crate::TAB_READ { refresh(&ui); } } });
                if !running { break; }
            }
        });
    });

    let ps = ui.global::<PageState>();
    let w = ui.as_weak();
    ps.on_open_check(move || { if let Some(ui) = w.upgrade() { crate::check::open(&ui, ui.global::<PageState>().get_check().to_string(), |ui| { let ps = ui.global::<PageState>(); if ps.get_open() { ps.set_warning("".into()); ps.set_check("".into()); ps.invoke_refresh(); } }); } });
    let w = ui.as_weak();
    ps.on_open_site(move || {
        let (Some(ui), Some(engine)) = (w.upgrade(), engine()) else { return };
        let (id, w) = (ui.global::<PageState>().get_id(), w.clone());
        crate::rt().spawn(async move { match engine.call("GET", &format!("/api/manga/{id}/address"), None).await { Ok(v) => crate::jvm::open_url(v["url"].as_str().unwrap_or("")), Err(e) => crate::toast(w, crate::check::split(&e.to_string()).0) } });
    });
    let w = ui.as_weak();
    ps.on_back(move || { if let Some(ui) = w.upgrade() { close_page(&ui); } });
    let w = ui.as_weak();
    ps.on_refresh(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let ps = ui.global::<PageState>();
        let (manga, id) = (ps.get_manga(), ps.get_id());
        ps.set_loading(true);
        let w = w.clone();
        crate::rt().spawn(async move {
            let r = if manga { engine.call("POST", &format!("/api/manga/m/{id}/refresh"), None).await } else { engine.call("POST", &format!("/api/sources/{id}/check"), None).await };
            if let Err(e) = r { crate::toast(w.clone(), format!("Couldn't refresh: {}", crate::manga::plain(&e.to_string()))); }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { load_page(&ui, false); } });
        });
    });
    let w = ui.as_weak();
    ps.on_resume(move || {
        let Some(ui) = w.upgrade() else { return };
        let rows = with(|s| s.page_rows.clone());
        let next = rows.iter().find(|r| r["read"] != true && r["position"].as_f64().unwrap_or(0.0) > 0.0).or_else(|| rows.iter().find(|r| r["read"] != true)).or(rows.first());
        if let Some(id) = next.and_then(|r| r["id"].as_i64()) { open_item(&ui, id); }
    });
    let w = ui.as_weak();
    ps.on_open_row(move |i| {
        let Some(ui) = w.upgrade() else { return };
        if let Some(r) = ui.global::<PageState>().get_rows().row_data(i as usize) { open_item(&ui, r.id as i64); }
    });
    let w = ui.as_weak();
    ps.on_download(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let Some(r) = ui.global::<PageState>().get_rows().row_data(i as usize) else { return };
        if !crate::get::go_ahead(&ui, &r.status) { return; }
        let manga = ui.global::<PageState>().get_manga();
        let id = r.id;
        let w = w.clone();
        crate::rt().spawn(async move {
            let res = if manga { engine.call("POST", "/api/manga/chapters", Some(json!({ "ids": [id], "action": "download" }))).await }
            else { engine.call("POST", "/api/read/download", Some(json!({ "ids": [id] }))).await };
            if let Err(e) = res { crate::toast(w.clone(), format!("{}", crate::manga::plain(&e.to_string()))); }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { load_page(&ui, false); } });
        });
    });
    let w = ui.as_weak();
    ps.on_download_what(move |what| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let ps = ui.global::<PageState>();
        let (manga, id) = (ps.get_manga(), ps.get_id());
        let w = w.clone();
        crate::rt().spawn(async move {
            let r = if manga { engine.call("POST", &format!("/api/manga/m/{id}/download"), Some(json!({ "what": what.as_str() }))).await }
                    else { engine.call("POST", "/api/read/download", Some(json!({ "source": id }))).await };
            match r {
                Ok(v) => crate::toast(w.clone(), match v["queued"].as_i64() { Some(0) => "Nothing new to download".into(), Some(n) => format!("Downloading {n} — see Downloads"), None => "Downloading — see Downloads".into() }),
                Err(e) => crate::toast(w.clone(), format!("Couldn't download: {}", crate::manga::plain(&e.to_string()))),
            }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { load_page(&ui, false); } });
        });
    });
    let w = ui.as_weak();
    ps.on_export(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let ps = ui.global::<PageState>();
        if i >= 0 {
            let Some(r) = ps.get_rows().row_data(i as usize) else { return };
            crate::export::open_ids(&ui, &[r.id as i64], &format!("Export “{}”", r.title));
            return;
        }
        let Some(engine) = engine() else { return };
        let items = engine.app.db.items(&lumen::db::ItemQuery { source: Some(ps.get_id() as i64), section: Some("*".into()), sort: Some("idx".into()), limit: Some(100_000), ..Default::default() }).unwrap_or_default();
        crate::export::open(&ui, items, &format!("Export “{}”", ps.get_title()));
    });
    let w = ui.as_weak();
    ps.on_toggle_library(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let ps = ui.global::<PageState>();
        let (manga, id, on) = (ps.get_manga(), ps.get_id(), !ps.get_in_library());
        ps.set_in_library(on);
        let w = w.clone();
        crate::rt().spawn(async move {
            if manga && !on { crate::undo::call(w, "POST", &format!("/api/manga/m/{id}/library"), Some(json!({ "in": false })), |_| "Removed from your library".into(), |ui| { load_page(ui, false); refresh(ui); }).await; return; }
            let _ = if manga { engine.call("POST", &format!("/api/manga/m/{id}/library"), Some(json!({ "in": on }))).await }
                    else { engine.call("POST", &format!("/api/sources/{id}"), Some(json!({ "follow": on }))).await };
            crate::toast(w.clone(), if on { if manga { "In your library — new chapters show in Updates".into() } else { "Following — new items download by themselves".into() } } else if manga { "Removed from your library".into() } else { "Not following".into() });
        });
    });
    let w = ui.as_weak();
    ps.on_mark(move |i, what| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let Some(r) = ui.global::<PageState>().get_rows().row_data(i as usize) else { return };
        let id = r.id as i64;
        let w = w.clone();
        crate::rt().spawn(async move {
            if what == "remove-file" { crate::undo::call(w, "POST", "/api/items/bulk", Some(json!({ "ids": [id], "action": "remove-file" })), |_| "Deleted from this phone".into(), |ui| load_page(ui, false)).await; return; }
            let res = match what.as_str() {
                "bookmark" => engine.call("POST", "/api/manga/chapters", Some(json!({ "ids": [id], "action": if r.bookmark { "unbookmark" } else { "bookmark" } }))).await,
                a => engine.call("POST", "/api/manga/chapters", Some(json!({ "ids": [id], "action": a }))).await,
            };
            if let Err(e) = res { crate::toast(w.clone(), format!("{}", crate::manga::plain(&e.to_string()))); }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { load_page(&ui, false); } });
        });
    });
    let w = ui.as_weak();
    ps.on_flip_order(move || {
        let Some(ui) = w.upgrade() else { return };
        with(|s| s.page_newest = !s.page_newest);
        ui.global::<PageState>().set_newest_first(with(|s| s.page_newest));
        let jobs = engine().map(|e| e.app.jobs.snapshot()).unwrap_or_default();
        show_rows(&ui, &jobs);
    });

    let bs = ui.global::<BrowseState>();
    let w = ui.as_weak();
    bs.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<BrowseState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    bs.on_search(move |q| { if let Some(ui) = w.upgrade() { let bs = ui.global::<BrowseState>(); bs.set_mode(if q.trim().is_empty() && !bs.get_filtering() { 0 } else { 2 }); ui.invoke_focus_keys(); browse(&ui, true); } });
    let w = ui.as_weak();
    bs.on_set_mode(move |m| { if let Some(ui) = w.upgrade() { ui.global::<BrowseState>().set_mode(m); browse(&ui, true); } });
    let w = ui.as_weak();
    bs.on_filters(move || { if let Some(ui) = w.upgrade() { let src = with(|s| s.browse_src.clone()); ui.invoke_focus_keys(); crate::filters::open(&ui, &src); } });
    let w = ui.as_weak();
    bs.on_open_check(move || { if let Some(ui) = w.upgrade() { crate::check::open(&ui, ui.global::<BrowseState>().get_check().to_string(), |ui| if ui.global::<BrowseState>().get_open() { browse(ui, true); }); } });
    let w = ui.as_weak();
    bs.on_more(move || { if let Some(ui) = w.upgrade() { browse(&ui, false); } });
    let w = ui.as_weak();
    bs.on_open_result(move |i| { if let Some(ui) = w.upgrade() { open_result(&ui, i as usize); } });

    let ks = ui.global::<BookSearchState>();
    let w = ui.as_weak();
    ks.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<BookSearchState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    ks.on_search(move |q| { if let Some(ui) = w.upgrade() { crate::past::add(&ui, "read", &q); book_search(&ui, q.to_string()); } });
    let w = ui.as_weak();
    ks.on_add(move |i, dl| { if let Some(ui) = w.upgrade() { book_add(&ui, i as usize, dl); } });
}

fn close_page(ui: &AppWindow) {
    ui.global::<PageState>().set_open(false);
    with(|s| s.timer = None);
    if ui.get_tab() == crate::TAB_READ { refresh(ui); }
}

/// Back inside Read; true if handled.
pub fn page_back(ui: &AppWindow) -> bool { ui.global::<PageState>().get_open() && { close_page(ui); true } }

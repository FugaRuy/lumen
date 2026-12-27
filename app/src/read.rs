//! Read tab: manga (library with categories, updates, history, browse sources), books, novels
//! and audiobooks (shelves, continue reading, free catalogs), the page for each series, source
//! browsing and book search.

use crate::model;
use crate::covers::{carry, covers, near};
use crate::images::{self, Slot};
use crate::{AppWindow, Icons, BookSearchState, BrowseState, Card, PageState, ReadState, Row};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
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
    page_rows: std::rc::Rc<Vec<Value>>, // chapters / items in display order (thousands: never copied)
    page_newest: bool,
    page_picked: std::collections::HashSet<i64>, // chosen, while choosing several
    page_last: i64,            // the one you tapped last then
    page_only: usize,          // everything, unread, downloaded, bookmarked
    page_from: Value,          // the shelf or manga the page is about (without that list)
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

fn card(id: i64, title: &str, sub: String, badge: String, progress: f32, offline: bool) -> Card {
    Card { id: id as i32, is_source: true, picked: false, title: title.into(), sub: sub.into(), badge: badge.into(), duration: "".into(), progress, offline, image: Default::default(), has_image: false }
}
fn row(id: i64, title: &str, sub: String) -> Row {
    Row { id: id as i32, title: title.into(), sub: sub.into(), badge: "".into(), read: false, status: "".into(), pct: 0.0, progress: 0.0, bookmark: false, picked: false, image: Default::default(), has_image: false }
}

fn ago(ts: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let d = (now - ts).max(0);
    if ts <= 0 { String::new() } else if d < 3600 { format!("{} min ago", (d / 60).max(1)) } else if d < 86400 { format!("{} h ago", d / 3600) } else if d < 86400 * 2 { "1 day ago".into() } else if d < 86400 * 30 { format!("{} days ago", d / 86400) } else if d < 86400 * 60 { "1 month ago".into() } else if d < 86400 * 365 { format!("{} months ago", d / (86400 * 30)) } else if d < 86400 * 730 { "1 year ago".into() } else { format!("{} years ago", d / (86400 * 365)) }
}

// ---------------------------------------------------------------- the order of a library

/// The order of a library and what of it is shown. Kept for each part of the tab.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct View { order: usize, only: usize }
fn orders(sec: usize) -> &'static [&'static str] { if sec == 0 { &["Last read", "A to Z", "Most unread", "Newest chapters", "Last added"] } else { &["Last opened", "A to Z", "By writer", "Last added"] } }
fn onlys(sec: usize) -> &'static [&'static str] { if sec == 0 { &["Everything", "Unread", "Started", "Downloaded"] } else { &["Everything", "Not finished", "On this phone"] } }
fn view(sec: usize) -> View {
    let v = engine().and_then(|e| e.app.db.kv(&format!("read.view.{}", SECTIONS[sec]))).unwrap_or_default();
    let mut n = v.split(' ').map(|x| x.parse().unwrap_or(0));
    let (order, only) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
    View { order: if order < orders(sec).len() { order } else { 0 }, only: if only < onlys(sec).len() { only } else { 0 } }
}
fn arranged(mut l: Vec<Value>, sec: usize, v: View) -> Vec<Value> {
    let n = |x: &Value, k: &str| x[k].as_i64().unwrap_or(0);
    let t = |x: &Value, k: &str| { let s = x[k].as_str().unwrap_or("").trim().to_lowercase(); if k == "title" { ["the ", "a ", "an ", "de ", "het ", "een "].iter().find_map(|a| s.strip_prefix(a)).map(String::from).unwrap_or(s) } else { s } };
    let added = |x: &Value| n(x, "fav_at").max(n(x, "added_at"));
    l.retain(|x| match (sec, v.only) {
        (0, 1) => n(x, "unread") > 0,
        (0, 2) => x["started"] == true || n(x, "unread") > 0 && n(x, "unread") < n(x, "total"),
        (0, 3) => n(x, "downloaded") > 0,
        (1.., 1) => if x["item"].is_i64() { x["watched"] != true } else { n(x, "read") < n(x, "total") },
        (1.., 2) => if x["item"].is_i64() { x["status"] == "done" } else { n(x, "downloaded") > 0 },
        _ => true,
    });
    let by_name = |a: &Value, b: &Value| lumen::reader::natural_cmp(&t(a, "title"), &t(b, "title"));
    match (sec, v.order) {
        (_, 1) => l.sort_by(by_name),
        (0, 2) => l.sort_by(|a, b| n(b, "unread").cmp(&n(a, "unread")).then_with(|| by_name(a, b))),
        (0, 3) => l.sort_by_key(|x| std::cmp::Reverse(n(x, "latest_chapter").max(n(x, "last_update")))),
        // (no writer: at the end)
        (1.., 2) => l.sort_by(|a, b| (t(a, "author").is_empty(), t(a, "author")).cmp(&(t(b, "author").is_empty(), t(b, "author"))).then_with(|| by_name(a, b))),
        (0, 4) | (1.., 3) => l.sort_by_key(|x| std::cmp::Reverse(added(x))),
        _ => l.sort_by_key(|x| std::cmp::Reverse(n(x, "last_read").max(added(x)))),
    }
    l
}
fn section(ui: &AppWindow) -> usize { ui.global::<ReadState>().get_section().clamp(0, 3) as usize }
fn set_view(ui: &AppWindow, v: View) {
    let sec = section(ui);
    if let Some(e) = engine() { e.app.db.set_kv(&format!("read.view.{}", SECTIONS[sec]), &format!("{} {}", v.order, v.only)); }
    if sec == 0 { show_library(ui); } else { refresh(ui); }
}
fn arrange(ui: &AppWindow) {
    use crate::menu::{choice, head};
    let (sec, ic) = (section(ui), ui.global::<Icons>());
    let v = view(sec);
    let mut rows = vec![head("Order")];
    rows.extend(orders(sec).iter().enumerate().map(|(i, t)| choice(&format!("o{i}"), match *t { "A to Z" => ic.get_sort_by_alpha(), "By writer" => ic.get_person(), "Most unread" => ic.get_auto_stories(), "Newest chapters" => ic.get_new_releases(), "Last added" => ic.get_add(), _ => ic.get_history() }, t, v.order == i)));
    rows.push(head("Show"));
    rows.extend(onlys(sec).iter().enumerate().map(|(i, t)| choice(&format!("s{i}"), match *t { "Everything" => ic.get_apps(), "Started" => ic.get_menu_book(), "Downloaded" | "On this phone" => ic.get_download_done(), _ => ic.get_visibility_off() }, t, v.only == i)));
    crate::menu::open(ui, "Your library", "", rows, move |ui, k| { let n = k[1..].parse().unwrap_or(0); set_view(ui, if k.starts_with('o') { View { order: n, ..v } } else { View { only: n, ..v } }); });
}

/// Loads pictures into a card model (posters).
fn load_cards(ui: &AppWindow, which: &'static str, paths: Vec<String>, gen_check: impl Fn(&AppWindow) -> bool + Send + Sync + 'static) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    let (pw, ph) = ((110.0 * scale) as u32, (160.0 * scale) as u32);
    crate::rt().spawn(async move {
        let l = paths.into_iter().enumerate().map(|(i, p)| (i, p, (pw, ph), Slot::Shaped)).collect();
        images::several(&engine, &w, l, move |ui, i, img| {
            if !gen_check(ui) { return false; }
            let m = match which {
                "continue" => ui.global::<ReadState>().get_continue_items(),
                _ => ui.global::<ReadState>().get_recent(),
            };
            if let Some(mut c) = m.row_data(i) { c.image = img; c.has_image = true; m.set_row_data(i, c); }
            true
        }).await;
    });
}

fn load_rows(ui: &AppWindow, which: &'static str, paths: Vec<String>) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    let (pw, ph) = if which == "sources" { ((46.0 * scale) as u32, (46.0 * scale) as u32) } else { ((40.0 * scale) as u32, (56.0 * scale) as u32) };
    crate::rt().spawn(async move {
        let l = paths.into_iter().enumerate().map(|(i, p)| (i, p, (pw, ph), Slot::Shaped)).collect();
        images::several(&engine, &w, l, move |ui, i, img| {
            let m = match which {
                "updates" => ui.global::<ReadState>().get_updates(),
                "history" => ui.global::<ReadState>().get_history(),
                "sources" => ui.global::<ReadState>().get_sources(),
                _ => ui.global::<BookSearchState>().get_results(),
            };
            if let Some(mut r) = m.row_data(i) { r.image = img; r.has_image = true; m.set_row_data(i, r); }
            true
        }).await;
    });
}

// ---------------------------------------------------------------- tab

/// The check for new chapters, also the one that started by itself: the line at the top says how far it is and goes when it's done,
/// and what it found shows up while you're looking.
pub fn follow_check(ui: &AppWindow) {
    thread_local!(static WAS: std::cell::Cell<(Option<usize>, Option<std::time::Instant>)> = const { std::cell::Cell::new((None, None)) });
    let now = lumen::manga::update_part();
    let rs = ui.global::<ReadState>();
    rs.set_updating(now.is_some());
    rs.set_update_part(now.map_or(0.0, |(done, all, _)| done as f32 / all.max(1) as f32));
    let (was, at) = WAS.get();
    let found = now.map(|n| n.2);
    if was == found { return; }
    // (not more often than every six seconds; at the end always)
    if was.is_some() && found.is_some() && at.is_some_and(|t| t.elapsed() < Duration::from_secs(6)) { return; }
    WAS.set((found, Some(std::time::Instant::now())));
    if was.is_some() && ui.get_tab() == crate::TAB_READ && rs.get_section() == 0 && rs.get_manga_view() < 2 { refresh(ui); }
}

pub fn refresh(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let rs = ui.global::<ReadState>();
    let section = rs.get_section().clamp(0, 3) as usize;
    let view = rs.get_manga_view();
    let book_view = rs.get_book_view();
    if section != 0 || view != 0 { stop_choosing_manga(ui); }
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
                        follow_check(&ui);
                        let manga = lib["manga"].as_array().cloned().unwrap_or_default();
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
                        follow_check(&ui);
                        let list = u["list"].as_array().cloned().unwrap_or_default();
                        let rows: Vec<Row> = list.iter().map(|x| {
                            let mut r = row(x["id"].as_i64().unwrap_or(0), x["manga_title"].as_str().unwrap_or(""), format!("{} · {}", x["title"].as_str().unwrap_or(""), ago(x["at"].as_i64().unwrap_or(0))));
                            r.read = x["read"] == true;
                            r.status = match x["status"].as_str().unwrap_or("") { s @ ("done" | "queued" | "downloading" | "error") => s, _ => "remote" }.into();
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
                let alone = |s: &Value| s["url"].as_str().is_some_and(|u| u.starts_with("lumen:"));
                let one = shelves.iter().find(|s| alone(s)).and_then(|s| s["id"].as_i64());
                if section == 3 {
                    let mut seen = HashSet::new();
                    cont.retain(|i| i["source_id"].as_i64() == one || seen.insert(i["source_id"].as_i64()));
                }
                // Books that belong to no series each have their own cover here, not one shelf called "Books".
                if let (Some(at), Some(sid)) = (shelves.iter().position(alone), one) {
                    let l = crate::ENGINE.get().and_then(|e| e.app.db.items(&lumen::db::ItemQuery { source: Some(sid), sort: Some("title".into()), ..Default::default() }).ok()).unwrap_or_default();
                    let books: Vec<Value> = l.iter().filter(|i| !off || i.status == "done").map(|i| json!({ "item": i.id, "title": i.title, "author": i.uploader, "position": i.position, "duration": i.duration, "watched": i.watched, "status": i.status, "thumb": i.thumb, "last_read": i.last_played, "added_at": i.added_at })).collect();
                    shelves.splice(at..=at, books);
                }
                let v = self::view(section);
                rs.set_arranged(v.only > 0);
                let shelves = arranged(shelves, section, v);
                let cont_ids: Vec<i64> = cont.iter().filter_map(|i| i["id"].as_i64()).collect();
                // (a few books are all on the screen already; a novel's chapters and the parts of an audiobook aren't titles)
                let recent: Vec<Value> = home["recent"].as_array().cloned().unwrap_or_default().into_iter().filter(|i| !cont_ids.contains(&i["id"].as_i64().unwrap_or(0)) && (!off || i["status"] == "done"))
                    .take(if section >= 2 || shelves.len() < 13 { 0 } else { 20 }).collect();
                let item_card = |i: &Value| {
                    let d = i["duration"].as_f64().unwrap_or(0.0);
                    let p = i["position"].as_f64().unwrap_or(0.0);
                    let mut c = card(i["id"].as_i64().unwrap_or(0), i["title"].as_str().unwrap_or(""), if ["Books", "Novels", "Comics", "Audiobooks"].contains(&i["source_title"].as_str().unwrap_or("")) { if d > 0.0 && p > 0.0 { format!("{}%", ((p / d * 100.0) as i32).max(1)) } else { i["uploader"].as_str().unwrap_or("").to_string() } } else { i["source_title"].as_str().unwrap_or("").to_string() }, "".into(), if d > 0.0 { (p / d) as f32 } else { 0.0 }, i["status"] == "done");
                    c.is_source = false;
                    c
                };
                rs.set_recent(model(carry(rs.get_recent(), recent.iter().map(item_card).collect())));
                rs.set_library(model(carry(rs.get_library(), shelves.iter().map(|s| {
                    if let Some(id) = s["item"].as_i64() {
                        let d = s["duration"].as_f64().unwrap_or(0.0);
                        let sub = match s["author"].as_str().unwrap_or("") { "" if d > 0.0 && sec2 == 3 => crate::detail::how_long(d), a => a.to_string() };
                        let at = if d > 0.0 && s["watched"] != true { (s["position"].as_f64().unwrap_or(0.0) / d) as f32 } else { 0.0 };
                        let mut c = card(id, s["title"].as_str().unwrap_or(""), sub, "".into(), at, s["status"] == "done");
                        c.is_source = false;
                        return c;
                    }
                    let total = s["total"].as_i64().unwrap_or(0);
                    let read = s["read"].as_i64().unwrap_or(0);
                    let sub = if total > 1 && read == 0 && sec2 == 3 { format!("{total} parts") } else if total > 1 { format!("{read} of {total}") } else { s["author"].as_str().unwrap_or("").to_string() };
                    card(s["id"].as_i64().unwrap_or(0), s["title"].as_str().unwrap_or(""), sub, "".into(), 0.0, s["downloaded"].as_i64().unwrap_or(0) > 0 && s["downloaded"] == s["total"])
                }).collect())));
                rs.set_continue_items(model(carry(rs.get_continue_items(), cont.iter().map(item_card).collect())));
                let check = move |ui: &AppWindow| ui.global::<ReadState>().get_section() as usize == sec2;
                covers(&ui, "library", shelves.iter().map(|s| match s["item"].as_i64() { Some(i) if s["status"] == "done" => format!("/api/read/item/{i}/cover"), Some(_) => s["thumb"].as_str().unwrap_or("").to_string(), None => format!("/api/cover/s/{}", s["id"].as_i64().unwrap_or(0)) }).collect(), false);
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
    let v = view(0);
    rs.set_arranged(v.only > 0);
    let shown: Vec<Value> = list.into_iter().filter(|m| !crate::net::off() || m["downloaded"].as_i64().unwrap_or(0) > 0).filter(|m| want.is_none_or(|c| m["cats"].as_array().is_some_and(|a| a.iter().any(|x| x.as_i64() == Some(c))))).collect();
    let shown = arranged(shown, 0, v);
    let cards = shown.iter().map(|m| {
        let unread = m["unread"].as_i64().unwrap_or(0);
        let new = m["new"].as_i64().unwrap_or(0);
        let badge = if new > 0 { format!("{new} new") } else if unread > 0 { unread.to_string() } else { String::new() };
        card(m["id"].as_i64().unwrap_or(0), m["title"].as_str().unwrap_or(""), m["src_name"].as_str().unwrap_or("").to_string(), badge, 0.0, m["downloaded"].as_i64().unwrap_or(0) > 0)
    }).collect();
    let mut cards: Vec<Card> = cards;
    let was: std::collections::HashSet<i32> = if rs.get_selecting() { rs.get_library().iter().filter(|c| c.picked).map(|c| c.id).collect() } else { Default::default() };
    for c in cards.iter_mut() { c.picked = was.contains(&c.id); }
    rs.set_picked(cards.iter().filter(|c| c.picked).count() as i32);
    rs.set_library(model(carry(rs.get_library(), cards)));
    covers(ui, "library", shown.iter().map(|m| format!("/api/manga/cover/{}", m["id"].as_i64().unwrap_or(0))).collect(), false);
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
    ps.set_resume_label("".into());
    let newest = engine().is_some_and(|e| e.app.db.kv("read.newest").as_deref() == Some("1"));
    with(|s| { s.page_only = 0; s.page_newest = newest; s.page_from = Value::Null; s.page_picked.clear(); });
    ps.set_selecting(false);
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
        // (what a list of thousands costs is paid here, not by the screen)
        let v = v.map(|mut v| {
            let l = match v[if manga { "chapters" } else { "items" }].take() { Value::Array(l) => l, _ => vec![] };
            let l: Vec<Value> = if manga { l } else { l.into_iter().map(|mut i| { i["read"] = i["watched"].clone(); i }).collect() };
            (v, l)
        });
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            let ps = ui.global::<PageState>();
            if ps.get_id() as i64 != id { return; }
            ps.set_loading(false);
            let (mut v, rows) = match v { Ok((v, l)) => (v, std::rc::Rc::new(l)), Err(e) => { ps.set_warning(format!("{}", crate::manga::plain(&e.to_string())).into()); return; } };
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
                ps.set_unit("chapter".into());
            } else {
                ps.set_title(v["source"]["title"].as_str().unwrap_or("").into());
                let author = v["shelf"]["author"].as_str().unwrap_or("");
                let n = rows.len();
                let unit = match v["section"].as_str() { Some("novel") => "chapter", Some("audiobook") => "part", Some("manga") => "chapter", _ => "book" };
                ps.set_unit(unit.into());
                let n = format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
                ps.set_sub(if author.is_empty() { n } else { format!("{author} · {n}") }.into());
                ps.set_summary(v["shelf"]["summary"].as_str().unwrap_or("").into());
                ps.set_in_library(v["source"]["follow"] == true);
            }
            let newest = with(|s| { s.page_rows = rows.clone(); s.page_from = if manga { v } else { v["source"].take() }; s.page_newest });
            ps.set_newest_first(newest);
            show_rows(&ui, &jobs);
            // resume: first unread (or the one in progress)
            let next = go_on(rows.iter().filter(|r| r["hidden"] != true).collect());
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

/// Chapters by more than one group: each of them on its own row? (otherwise one of each)
fn every_version() -> bool { engine().is_some_and(|e| e.app.db.kv("read.versions").as_deref() == Some("1")) }
/// The same chapter by other groups.
fn versions<'a>(all: &'a [Value], r: &Value) -> Vec<&'a Value> {
    let t = r["twin"].as_i64().unwrap_or(0);
    if t == 0 { vec![] } else { all.iter().filter(|x| x["twin"].as_i64() == Some(t) && x["id"] != r["id"]).collect() }
}
/// The chapter you go on with.
fn go_on(rows: Vec<&Value>) -> Option<&Value> {
    let l: Vec<(bool, bool, i64)> = rows.iter().map(|r| (r["read"] == true, r["position"].as_f64().unwrap_or(0.0) > 0.0, r["last_played"].as_i64().or(r["last_read"].as_i64()).unwrap_or(0))).collect();
    lumen::watching::go_on(&l).map(|n| rows[n])
}

fn show_rows(ui: &AppWindow, jobs: &[lumen::jobs::Job]) {
    let ps = ui.global::<PageState>();
    let (all, newest, only) = with(|s| (s.page_rows.clone(), s.page_newest, s.page_only));
    let every = every_version();
    let mut rows: Vec<&Value> = all.iter().filter(|r| every || r["hidden"] != true).collect();
    // (looked up once for the whole list: a list of thousands times a list of thousands is felt)
    let mut twins: std::collections::HashMap<i64, usize> = Default::default();
    if !every { for t in all.iter().filter_map(|r| r["twin"].as_i64()).filter(|t| *t != 0) { *twins.entry(t).or_default() += 1; } }
    let jobs: std::collections::HashMap<i64, &lumen::jobs::Job> = jobs.iter().filter(|j| j.status == "running" || j.status == "queued").filter_map(|j| Some((j.item_id?, j))).collect();
    ps.set_total(rows.len() as i32);
    if newest { rows.reverse(); }
    rows.retain(|r| match only { 1 => r["read"] != true, 2 => r["status"] == "done", 3 => r["bookmark"] == true, _ => true });
    ps.set_filtered(only > 0);
    ps.set_order_words(format!("{}{}", ["", "Unread, ", "Downloaded, ", "Bookmarked, "][only.min(3)], if only > 0 { if newest { "newest first" } else { "oldest first" } } else if newest { "Newest first" } else { "Oldest first" }).into());
    let manga = ps.get_manga();
    let picked = with(|s| s.page_picked.clone());
    let list: Vec<Row> = rows.iter().map(|r| {
        let id = r["id"].as_i64().unwrap_or(0);
        let mut sub = vec![];
        if manga {
            if let Some(d) = r["date"].as_i64().filter(|d| *d > 0) { sub.push(ago(d)); }
            if let Some(s) = r["scanlator"].as_str().filter(|s| !s.is_empty()) { sub.push(s.to_string()); }
            if !every { match r["twin"].as_i64().and_then(|t| twins.get(&t)).map_or(0, |n| n - 1) { 0 => {} 1 => sub.push("1 other version".into()), n => sub.push(format!("{n} other versions")) } }
            let pos = r["position"].as_f64().unwrap_or(0.0);
            if r["read"] != true && pos > 0.0 { sub.push(format!("Page {}", pos as i64 + 1)); }
        } else {
            if let Some(a) = r["uploader"].as_str().filter(|a| !a.is_empty()) { sub.push(a.to_string()); }
            if r["read"] != true && r["position"].as_f64().unwrap_or(0.0) > 0.0 { sub.push("Started".into()); }
        }
        let job = jobs.get(&id).copied();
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
        x.picked = picked.contains(&id);
        x
    }).collect();
    // (what the filter hides can't be chosen)
    let on: Vec<&Row> = list.iter().filter(|r| r.picked).collect();
    ps.set_picked(on.len() as i32);
    ps.set_picked_left(on.iter().filter(|r| r.status == "remote" || r.status == "error").count() as i32);
    ps.set_picked_done(on.iter().filter(|r| r.status == "done" && engine().and_then(|e| e.app.db.item(r.id as i64)).is_some_and(|i| !own(&i))).count() as i32);
    if let Some(m) = crate::downloads::update_rows(ps.get_rows(), list) { ps.set_rows(m); }
}

/// Choosing several manga of the library. `to`: also everything between this one and the last one you tapped.
fn choose_manga(ui: &AppWindow, id: i32, to: bool) {
    thread_local!(static LAST: std::cell::Cell<i32> = const { std::cell::Cell::new(0) });
    let rs = ui.global::<ReadState>();
    let m = rs.get_library();
    let at = |id: i32| m.iter().position(|c| c.id == id);
    let Some(i) = at(id) else { return };
    let from = if rs.get_selecting() { at(LAST.get()) } else { None }.filter(|_| to);
    let put = |i: usize, on: bool| if let Some(mut c) = m.row_data(i).filter(|c| c.picked != on) { c.picked = on; m.set_row_data(i, c); };
    match from { Some(f) => { for k in f.min(i)..=f.max(i) { put(k, true); } crate::jvm::felt(); } None => put(i, to || !m.row_data(i).is_some_and(|c| c.picked)) }
    LAST.set(id);
    rs.set_picked(m.iter().filter(|c| c.picked).count() as i32);
    rs.set_selecting(true);
}
/// Nothing chosen any more (Back, the ✕, another tab).
pub fn stop_choosing_manga(ui: &AppWindow) -> bool {
    let rs = ui.global::<ReadState>();
    if !rs.get_selecting() { return false; }
    rs.set_selecting(false);
    let m = rs.get_library();
    for i in 0..m.row_count() { if let Some(mut c) = m.row_data(i).filter(|c| c.picked) { c.picked = false; m.set_row_data(i, c); } }
    rs.set_picked(0);
    true
}
fn with_chosen_manga(ui: &AppWindow, what: &str) {
    let rs = ui.global::<ReadState>();
    let m = rs.get_library();
    let ids: Vec<i64> = m.iter().filter(|c| c.picked).map(|c| c.id as i64).collect();
    let n = ids.len();
    match what {
        "all" => {
            let on = n < m.row_count();
            for i in 0..m.row_count() { if let Some(mut c) = m.row_data(i).filter(|c| c.picked != on) { c.picked = on; m.set_row_data(i, c); } }
            rs.set_picked(if on { m.row_count() as i32 } else { 0 });
            return;
        }
        "cats" => {
            let (cats, ic) = (with(|s| s.cats.clone()), ui.global::<Icons>());
            if cats.is_empty() { return crate::toast(ui.as_weak(), "You have no categories yet. Make one: hold a manga, Categories".into()); }
            let mut rows: Vec<_> = cats.iter().map(|(id, name)| crate::menu::row(&id.to_string(), ic.get_label(), &format!("Put in “{name}”"))).collect();
            rows.push(crate::menu::row("none", ic.get_close(), "Take out of every category"));
            return crate::menu::open(ui, "Categories", &format!("{n} manga"), rows, move |ui, k| {
                let to = cats.iter().find(|c| c.0.to_string() == k).cloned();
                let said = match &to { Some((_, name)) => format!("{n} manga put in “{name}”"), None => format!("{n} manga taken out of every category") };
                away(ui, "POST", "/api/manga/cats/assign".into(), Some(json!({ "manga": ids, "cats": to.iter().map(|c| c.0).collect::<Vec<_>>(), "mode": if to.is_some() { "add" } else { "set" } })), said, false);
                stop_choosing_manga(ui);
            });
        }
        "read" | "unread" => away(ui, "POST", "/api/manga/bulk".into(), Some(json!({ "manga": ids, "action": what })), format!("Everything of {n} manga marked as {what}"), false),
        "download" => ask(ui, "/api/manga/bulk", json!({ "manga": ids, "action": "download" }), |v| match v["done"].as_i64().unwrap_or(0) { 0 => "All of it is read or on this phone already".into(), 1 => "Downloading 1 chapter. See Downloads".into(), n => format!("Downloading {n} chapters. See Downloads") }),
        "out" => away(ui, "POST", "/api/manga/bulk".into(), Some(json!({ "manga": ids, "action": "remove" })), format!("{n} manga taken out of your library"), false),
        _ => {}
    }
    stop_choosing_manga(ui);
}

/// Choosing several chapters. `to`: also everything between this one and the one you tapped last (held instead of tapped).
fn choose(ui: &AppWindow, i: i32, to: bool) {
    let ps = ui.global::<PageState>();
    let ids: Vec<i64> = ps.get_rows().iter().map(|r| r.id as i64).collect();
    let Some(&id) = ids.get(i.max(0) as usize) else { return };
    with(|s| {
        let from = if ps.get_selecting() { ids.iter().position(|x| *x == s.page_last) } else { s.page_picked.clear(); None };
        match from.filter(|_| to) {
            Some(f) => { let (a, b) = (f.min(i as usize), f.max(i as usize)); s.page_picked.extend(&ids[a..=b]); }
            None if to || !s.page_picked.remove(&id) => { s.page_picked.insert(id); }
            None => {}
        }
        s.page_last = id;
    });
    ps.set_selecting(true);
    if to { crate::jvm::felt(); }
    let jobs = engine().map(|e| e.app.jobs.snapshot()).unwrap_or_default();
    show_rows(ui, &jobs);
}
fn stop_choosing(ui: &AppWindow) {
    with(|s| s.page_picked.clear());
    ui.global::<PageState>().set_selecting(false);
    show_rows(ui, &engine().map(|e| e.app.jobs.snapshot()).unwrap_or_default());
}
/// A button of the bar while choosing.
fn with_chosen(ui: &AppWindow, what: &str) {
    let ps = ui.global::<PageState>();
    let (manga, rows) = (ps.get_manga(), ps.get_rows());
    let on: Vec<Row> = rows.iter().filter(|r| r.picked).collect();
    let ids = |f: &dyn Fn(&&Row) -> bool| on.iter().filter(f).map(|r| r.id as i64).collect::<Vec<i64>>();
    let n = |n: usize| format!("{n} {}{}", ps.get_unit(), if n == 1 { "" } else { "s" });
    match what {
        "close" => {}
        "all" => {
            let every = on.len() == rows.row_count();
            with(|s| if every { s.page_picked.clear() } else { s.page_picked = rows.iter().map(|r| r.id as i64).collect() });
            return show_rows(ui, &engine().map(|e| e.app.jobs.snapshot()).unwrap_or_default());
        }
        "read" | "unread" => mark_all(ui, manga, ids(&|_| true), what == "read"),
        "bookmark" => {
            // (all of them have one: they're taken off)
            let off = on.iter().all(|r| r.bookmark);
            let said = if off { "Bookmarks taken off".to_string() } else { format!("{} bookmarked", n(on.len())) };
            ask(ui, "/api/manga/chapters", json!({ "ids": ids(&|_| true), "action": if off { "unbookmark" } else { "bookmark" } }), move |_| said);
        }
        "download" => {
            let l = ids(&|r| r.status == "remote" || r.status == "error");
            let said = format!("Downloading {}. See Downloads", n(l.len()));
            if manga { ask(ui, "/api/manga/chapters", json!({ "ids": l, "action": "download" }), move |_| said) } else { ask(ui, "/api/read/download", json!({ "ids": l }), move |_| said) }
        }
        "delete" => {
            let e = engine();
            let l = ids(&|r| r.status == "done" && e.as_ref().and_then(|e| e.app.db.item(r.id as i64)).is_some_and(|i| !own(&i)));
            let said = format!("{} deleted from this phone", n(l.len()));
            away(ui, "POST", "/api/items/bulk".into(), Some(json!({ "ids": l, "action": "remove-file" })), said, false);
        }
        _ => return,
    }
    stop_choosing(ui);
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
                    let paths = with(|s| s.browse_items.iter().map(|it| it["cover"].as_str().unwrap_or("").to_string()).collect());
                    if start == 0 { crate::covers::top("browse"); }
                    covers(&ui, "browse", paths, start > 0);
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
                    let mut list = own_books(&q, section);
                    let mine = list.len();
                    list.extend(v["results"].as_array().cloned().unwrap_or_default());
                    let errs: Vec<String> = v["errors"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(String::from)).collect();
                    if list.is_empty() { bs.set_note(if errs.is_empty() { format!("Nothing found for “{q}”") } else { errs.join("\n") }.into()); }
                    bs.set_results(model(list.iter().enumerate().map(|(i, x)| {
                        let mut sub = vec![];
                        if let Some(a) = x["author"].as_str().filter(|a| !a.is_empty()) { sub.push(a.to_string()); }
                        if let Some(f) = x["from"].as_str().filter(|a| !a.is_empty()) { sub.push(f.to_string()); }
                        let mut r = row(i as i64, x["title"].as_str().unwrap_or(""), sub.join(" · "));
                        r.read = i < mine;
                        r
                    }).collect()));
                    load_rows(&ui, "search", list.iter().map(|x| x["thumb"].as_str().or(x["cover"].as_str()).unwrap_or("").to_string()).collect());
                    with(|s| s.results = list);
                }
                Err(_) if crate::net::off() => bs.set_note("No internet".into()),
                Err(e) => bs.set_note(format!("Couldn't search: {}", crate::manga::plain(&e.to_string())).into()),
            }
        });
    });
}

/// What you have of it already: books that stand alone, and series.
fn own_books(q: &str, section: &str) -> Vec<Value> {
    let Some(e) = engine() else { return vec![] };
    let low = q.trim().to_lowercase();
    if low.is_empty() { return vec![]; }
    let fits = |t: &str| t.to_lowercase().contains(&low);
    let shelves = e.app.db.shelves(section);
    let mut l: Vec<Value> = shelves.iter().filter(|s| !s["url"].as_str().unwrap_or("").starts_with("lumen:") && (fits(s["title"].as_str().unwrap_or("")) || fits(s["author"].as_str().unwrap_or(""))))
        .map(|s| json!({ "own_shelf": s["id"], "title": s["title"], "author": s["author"], "from": "In your library", "cover": format!("/api/cover/s/{}", s["id"]) })).collect();
    let alone = shelves.iter().filter(|s| s["url"].as_str().unwrap_or("").starts_with("lumen:")).filter_map(|s| s["id"].as_i64()).next();
    if let Some(sid) = alone {
        let items = e.app.db.items(&lumen::db::ItemQuery { source: Some(sid), q: Some(q.trim().into()), sort: Some("title".into()), limit: Some(200), ..Default::default() }).unwrap_or_default();
        l.extend(items.iter().filter(|i| fits(&i.title) || fits(&i.uploader)).map(|i| json!({ "own": i.id, "title": i.title, "author": i.uploader, "from": "In your library", "cover": if i.status == "done" { format!("/api/read/item/{}/cover", i.id) } else { i.thumb.clone() } })));
    }
    l.truncate(8);
    l
}

fn book_add(ui: &AppWindow, i: usize, download: bool) {
    let Some(engine) = engine() else { return };
    let Some(x) = with(|s| s.results.get(i).cloned()) else { return };
    if let Some(id) = x["own"].as_i64() { return open_item(ui, id); }
    if let Some(id) = x["own_shelf"].as_i64() { return open_page(ui, false, id); }
    let section = SECTIONS[(ui.global::<ReadState>().get_section().clamp(1, 3)) as usize];
    let url = x["url"].as_str().or(x["link"].as_str()).unwrap_or("").to_string();
    let w = ui.as_weak();
    crate::toast(ui.as_weak(), "Adding…".into());
    crate::rt().spawn(async move {
        match engine.call("POST", "/api/read/add", Some(json!({ "section": section, "url": url, "hint": x, "download": download }))).await {
            Ok(v) => {
                let q = v["queued"].as_i64().unwrap_or(0);
                crate::toast(w.clone(), if q > 0 { format!("Downloading “{}”. Tap it on the Read tab when it's ready", v["title"].as_str().unwrap_or("")) } else { format!("Added “{}”", v["title"].as_str().unwrap_or("")) });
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
    rs.on_open_manga(move |id| { if let Some(ui) = w.upgrade() { if ui.global::<ReadState>().get_selecting() { choose_manga(&ui, id, false) } else { open_page(&ui, true, id as i64); } } });
    let w = ui.as_weak();
    rs.on_select(move |what| { if let Some(ui) = w.upgrade() { with_chosen_manga(&ui, &what); } });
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
        let next = go_on(rows.iter().filter(|r| r["hidden"] != true).collect()).or(rows.first());
        if let Some(id) = next.and_then(|r| r["id"].as_i64()) { open_item(&ui, id); }
    });
    let w = ui.as_weak();
    ps.on_open_row(move |i| {
        let Some(ui) = w.upgrade() else { return };
        if ui.global::<PageState>().get_selecting() { return choose(&ui, i, false); }
        if let Some(r) = ui.global::<PageState>().get_rows().row_data(i as usize) { open_item(&ui, r.id as i64); }
    });
    let w = ui.as_weak();
    ps.on_select(move |what| { if let Some(ui) = w.upgrade() { with_chosen(&ui, &what); } });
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
                Ok(v) => crate::toast(w.clone(), match v["queued"].as_i64() { Some(0) => "Nothing new to download".into(), Some(n) => format!("Downloading {n}. See Downloads"), None => "Downloading. See Downloads".into() }),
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
            if manga && !on { crate::undo::call(w, "POST", &format!("/api/manga/m/{id}/library"), Some(json!({ "in": false })), move |_| removed(id as i64), |ui| { load_page(ui, false); refresh(ui); }).await; return; }
            let _ = if manga { engine.call("POST", &format!("/api/manga/m/{id}/library"), Some(json!({ "in": on }))).await }
                    else { engine.call("POST", &format!("/api/sources/{id}"), Some(json!({ "follow": on }))).await };
            crate::toast(w.clone(), if on { if manga { "In your library. New chapters show in Updates".into() } else { "Following. New ones download by themselves".into() } } else if manga { "Removed from your library".into() } else { "Not following".into() });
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
    ps.on_flip_order(move || { if let Some(ui) = w.upgrade() { set_order(&ui, !with(|s| s.page_newest), with(|s| s.page_only)); } });
    let w = ui.as_weak();
    ps.on_menu(move |what, i| {
        let Some(ui) = w.upgrade() else { return };
        if what == "row" && ui.global::<PageState>().get_selecting() { return choose(&ui, i, true); }
        page_menu(&ui, &what, i);
    });
    let w = ui.as_weak();
    rs.on_arrange(move || { if let Some(ui) = w.upgrade() { arrange(&ui); } });
    let w = ui.as_weak();
    rs.on_everything(move || { if let Some(ui) = w.upgrade() { let v = view(section(&ui)); set_view(&ui, View { only: 0, ..v }); } });
    let w = ui.as_weak();
    rs.on_near(move |n| { if let Some(ui) = w.upgrade() { near(&ui, "library", n.max(0) as usize); } });
    let w = ui.as_weak();
    rs.on_held(move |id, series| { if let Some(ui) = w.upgrade() { if ui.global::<ReadState>().get_selecting() { choose_manga(&ui, id, true) } else { held(&ui, id as i64, series); } } });
    let w = ui.as_weak();
    rs.on_get_row(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<ReadState>().get_updates();
        let Some(mut r) = m.row_data(i.max(0) as usize) else { return };
        if !crate::get::go_ahead(&ui, &r.status) { return; }
        let id = r.id;
        r.status = "queued".into();
        m.set_row_data(i as usize, r);
        ask(&ui, "/api/manga/chapters", json!({ "ids": [id], "action": "download" }), |_| String::new());
    });
    let w = ui.as_weak();
    rs.on_held_row(move |id| { if let Some(ui) = w.upgrade() { held(&ui, id as i64, false); } });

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
    let w = ui.as_weak();
    bs.on_near(move |n| { if let Some(ui) = w.upgrade() { near(&ui, "browse", n.max(0) as usize); } });
    let w = ui.as_weak();
    bs.on_held(move |i| { if let Some(ui) = w.upgrade() { held_result(&ui, i as usize); } });

    let ks = ui.global::<BookSearchState>();
    let w = ui.as_weak();
    ks.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<BookSearchState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    ks.on_search(move |q| { if let Some(ui) = w.upgrade() { crate::past::add(&ui, "read", &q); book_search(&ui, q.to_string()); } });
    let w = ui.as_weak();
    // While typing: what you have. The catalogs are asked with Enter.
    ks.on_typed(move |q| {
        let Some(ui) = w.upgrade() else { return };
        let section = SECTIONS[(ui.global::<ReadState>().get_section().clamp(1, 3)) as usize];
        let list = own_books(&q, section);
        let bs = ui.global::<BookSearchState>();
        bs.set_note("".into());
        bs.set_results(model(list.iter().enumerate().map(|(i, x)| { let a = x["author"].as_str().unwrap_or(""); let mut r = row(i as i64, x["title"].as_str().unwrap_or(""), if a.is_empty() { "In your library".into() } else { format!("{a} · In your library") }); r.read = true; r }).collect()));
        load_rows(&ui, "search", list.iter().map(|x| x["cover"].as_str().unwrap_or("").to_string()).collect());
        with(|s| s.results = list);
    });
    let w = ui.as_weak();
    ks.on_add(move |i, dl| { if let Some(ui) = w.upgrade() { book_add(&ui, i as usize, dl); } });
}

// ---------------------------------------------------------------- what you can do with it

fn set_order(ui: &AppWindow, newest: bool, only: usize) {
    with(|s| { s.page_newest = newest; s.page_only = only; });
    if let Some(e) = engine() { e.app.db.set_kv("read.newest", if newest { "1" } else { "0" }); }
    ui.global::<PageState>().set_newest_first(newest);
    let jobs = engine().map(|e| e.app.jobs.snapshot()).unwrap_or_default();
    ui.global::<PageState>().set_rows(ModelRc::default()); // (another list: from the top)
    show_rows(ui, &jobs);
}

/// Asks the engine something and shows the lists again.
fn ask(ui: &AppWindow, path: &'static str, body: Value, said: impl FnOnce(&Value) -> String + Send + 'static) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        match engine.call("POST", path, Some(body)).await {
            Ok(v) => { let t = said(&v); if !t.is_empty() { crate::toast(w.clone(), t); } }
            Err(e) => crate::toast(w.clone(), crate::manga::plain(&e.to_string()).to_string()),
        }
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { fresh(&ui); } });
    });
}
fn fresh(ui: &AppWindow) { if ui.global::<PageState>().get_open() { load_page(ui, false); } if ui.get_tab() == crate::TAB_READ { refresh(ui); } }
/// The same, with "Undo".
fn away(ui: &AppWindow, method: &'static str, path: String, body: Option<Value>, said: String, close: bool) {
    let w = ui.as_weak();
    if close { close_page(ui); }
    crate::rt().spawn(async move { crate::undo::call(w, method, &path, body, |_| said, fresh).await; });
}
fn mark_all(ui: &AppWindow, manga: bool, ids: Vec<i64>, read: bool) {
    let said = format!("{} marked as {}", ids.len(), if read { "read" } else { "unread" });
    let (path, action) = if manga { ("/api/manga/chapters", if read { "read" } else { "unread" }) } else { ("/api/items/bulk", if read { "watched" } else { "unwatched" }) };
    away(ui, "POST", path.into(), Some(json!({ "ids": ids, "action": action })), said, false);
}
/// Your own file, or something Lumen downloaded?
fn own(i: &lumen::db::Item) -> bool { i.url.starts_with("file:") || i.preset == "file" }

/// The menus of a manga, novel or shelf: a chapter's, the page's own, downloading, and the order.
fn page_menu(ui: &AppWindow, what: &str, i: i32) {
    use crate::menu::{choice, danger, head, row};
    let (ps, ic) = (ui.global::<PageState>(), ui.global::<Icons>());
    let (manga, id, title, unit) = (ps.get_manga(), ps.get_id() as i64, ps.get_title().to_string(), ps.get_unit().to_string());
    let (list, from) = with(|s| (s.page_rows.clone(), s.page_from.clone()));
    let ids: Vec<i64> = list.iter().filter_map(|r| r["id"].as_i64()).collect();
    let mut rows = vec![];
    match what {
        "order" => {
            let (newest, only) = with(|s| (s.page_newest, s.page_only));
            rows.extend([head("Order"), choice("old", ic.get_history(), "Oldest first", !newest), choice("new", ic.get_new_releases(), "Newest first", newest), head("Show")]);
            rows.extend(["Everything", "Unread", "Downloaded", "Bookmarked"].iter().enumerate().filter(|(i, _)| manga || *i < 3).map(|(i, t)| choice(&i.to_string(), match i { 0 => ic.get_apps(), 1 => ic.get_visibility_off(), 2 => ic.get_download_done(), _ => ic.get_bookmark() }, t, only == i)));
            if list.iter().any(|r| r["hidden"] == true) {
                let every = every_version();
                rows.extend([head("Chapters by more than one group"), choice("one", ic.get_menu_book(), "One of each", !every), choice("every", ic.get_format_list_bulleted(), "Every version", every)]);
            }
            crate::menu::open(ui, &title, "", rows, move |ui, k| match k {
                "one" | "every" => { if let Some(e) = engine() { e.app.db.set_kv("read.versions", if k == "every" { "1" } else { "0" }); } set_order(ui, newest, only) }
                "old" => set_order(ui, false, only), "new" => set_order(ui, true, only), n => set_order(ui, newest, n.parse().unwrap_or(0)) });
        }
        "get" => {
            let list: Vec<&Value> = list.iter().filter(|r| r["hidden"] != true).collect();
            let left = |f: &dyn Fn(&&&Value) -> bool| list.iter().filter(|r| r["status"] != "done").filter(f).count();
            let (all, unread) = (left(&|_| true), left(&|r| r["read"] != true));
            if all == 0 { return crate::toast(ui.as_weak(), format!("{} on this phone already", if list.len() == 1 { "It's".to_string() } else { format!("All {} are", list.len()) })); }
            if manga && unread > 5 { rows.push(row("5", ic.get_download(), "The next 5")); }
            if manga && unread > 10 { rows.push(row("10", ic.get_download(), "The next 10")); }
            if manga && unread > 0 && unread < all { rows.push(row("unread", ic.get_download(), &format!("Everything you haven't read ({unread})"))); }
            rows.push(row("all", ic.get_download(), &format!("Everything ({all})")));
            crate::menu::open(ui, "Download", &title, rows, |ui, k| ui.global::<PageState>().invoke_download_what(k.into()));
        }
        "row" => {
            let Some(r) = ps.get_rows().row_data(i.max(0) as usize) else { return };
            let it = engine().and_then(|e| e.app.db.item(r.id as i64));
            let mine = it.as_ref().is_some_and(own);
            rows.push(row("open", if unit == "part" { ic.get_play_arrow_fill() } else { ic.get_menu_book() }, if unit == "part" { "Listen" } else { "Read" }));
            if r.status != "done" { rows.push(row("get", ic.get_download(), if r.status == "queued" || r.status == "downloading" { "Stop the download" } else { "Download" })); }
            rows.push(if r.read { row("unread", ic.get_visibility_off(), "Mark as unread") } else { row("read", ic.get_check(), "Mark as read") });
            if list.first().and_then(|f| f["id"].as_i64()) != Some(r.id as i64) && unit != "book" { rows.push(row("read_before", ic.get_done_all(), &format!("Mark every {unit} before it as read"))); }
            let others: Vec<Value> = list.iter().find(|x| x["id"].as_i64() == Some(r.id as i64)).map(|x| versions(&list, x).into_iter().cloned().collect()).unwrap_or_default();
            let group = |v: &Value| v["scanlator"].as_str().filter(|s| !s.is_empty()).unwrap_or("Nobody named").to_string();
            if !others.is_empty() { rows.push(crate::menu::row2("versions", ic.get_swap_horiz(), "Read another version", &others.iter().map(group).collect::<Vec<_>>().join(", "))); }
            if manga { rows.push(row("bookmark", ic.get_bookmark(), if r.bookmark { "Take the bookmark off" } else { "Bookmark" })); }
            if ps.get_rows().row_count() > 1 { rows.push(crate::menu::row2("select", ic.get_check_circle(), "Choose more", "Hold the last one for all in between")); }
            if r.status == "done" { rows.push(row("export", ic.get_folder_open(), "Save a copy in Downloads")); }
            if r.status == "done" && !mine { rows.push(danger("remove-file", ic.get_delete(), "Delete the download", "")); }
            if unit == "book" { rows.push(danger("gone", ic.get_delete(), "Remove from Lumen", if mine { "The file itself stays on your phone" } else { "" })); }
            let (t, sub) = (r.title.to_string(), r.sub.to_string());
            crate::menu::open(ui, &t, &sub, rows, move |ui, k| {
                let ps = ui.global::<PageState>();
                match k {
                    "open" => open_item(ui, r.id as i64),
                    "select" => choose(ui, i, false),
                    "versions" => {
                        let ic = ui.global::<Icons>();
                        let l = others.iter().map(|v| crate::menu::row2(&v["id"].to_string(), if v["status"] == "done" { ic.get_download_done() } else { ic.get_menu_book() }, &group(v), v["title"].as_str().unwrap_or(""))).collect();
                        crate::menu::open(ui, &r.title, "By another group", l, |ui, k| if let Ok(id) = k.parse() { open_item(ui, id) });
                    }
                    "get" => ps.invoke_download(i),
                    "export" => ps.invoke_export(i),
                    "gone" => away(ui, "POST", "/api/items/bulk".into(), Some(json!({ "ids": [r.id], "action": "delete" })), format!("Removed “{}”", r.title), false),
                    "read" | "unread" if !manga => mark_all(ui, false, vec![r.id as i64], k == "read"),
                    k => ps.invoke_mark(i, k.into()),
                }
            });
        }
        _ => {
            let s = |k: &str| from[k].as_str().unwrap_or("").to_string();
            let local = s("kind") == "local" || s("kind") == "shelf" || s("src") == "local" || s("url").starts_with("local:") || s("url").starts_with("lumen:");
            let read = list.iter().filter(|r| r["read"] == true).count();
            if !local { rows.push(row("refresh", ic.get_refresh(), &format!("Look for new {unit}s"))); }
            if manga { rows.push(row("cats", ic.get_label(), "Categories")); }
            if read < list.len() { rows.push(row("read", ic.get_done_all(), "Mark everything as read")); }
            if read > 0 { rows.push(row("unread", ic.get_visibility_off(), "Mark everything as unread")); }
            if list.iter().any(|r| r["status"] == "done") { rows.push(row("export", ic.get_folder_open(), "Save copies in Downloads")); }
            if manga && s("kind") != "shelf" && !s("url").starts_with("lumen:") && engine().is_some_and(|e| crate::tracking::there(&e.app)) { rows.push(row("track", ic.get_sync(), "Tracking")); }
            if manga && !local { rows.push(row("site", ic.get_public(), "Open its page on the web")); }
            if manga { rows.push(row("move", ic.get_swap_horiz(), "Move to another source")); }
            let sp = ui.global::<crate::SpaceState>();
            if sp.get_exists() { rows.push(if sp.get_inside() { row("private", ic.get_lock_open(), "Move to the normal Lumen") } else { row("private", ic.get_lock(), "Move to my private space") }); }
            let e = engine();
            let saved: Vec<i64> = list.iter().filter(|r| r["status"] == "done").filter_map(|r| r["id"].as_i64()).filter(|i| e.as_ref().and_then(|e| e.app.db.item(*i)).is_some_and(|i| !own(&i))).collect();
            if !saved.is_empty() { rows.push(danger("files", ic.get_delete(), "Delete the downloads", &format!("{} {unit}{} on this phone", saved.len(), if saved.len() == 1 { "" } else { "s" }))); }
            if !manga { rows.push(danger("gone", ic.get_delete(), "Remove from Lumen", if local { "The files themselves stay on your phone" } else { "" })); }
            if rows.is_empty() { return; }
            crate::menu::open(ui, &title.clone(), &ps.get_sub(), rows, move |ui, k| {
                let ps = ui.global::<PageState>();
                match k {
                    "refresh" => ps.invoke_refresh(),
                    "cats" => ps.invoke_choose_cats(),
                    "move" => ps.invoke_move_source(),
                    "private" => ps.invoke_to_private(),
                    "export" => ps.invoke_export(-1),
                    "site" => ps.invoke_open_site(),
                    "track" => crate::tracking::open(ui, id as i64, &title),
                    "read" | "unread" => mark_all(ui, manga, ids, k == "read"),
                    "files" => away(ui, "POST", "/api/items/bulk".into(), Some(json!({ "ids": saved, "action": "remove-file" })), "Deleted from this phone".into(), false),
                    _ => away(ui, "DELETE", format!("/api/sources/{id}?files=true"), None, format!("Removed “{title}”"), true),
                }
            });
        }
    }
}

/// A finger held on a poster, or on a chapter in Updates or History.
fn held(ui: &AppWindow, id: i64, series: bool) {
    use crate::menu::{danger, row, row2};
    let Some(engine) = engine() else { return };
    let ic = ui.global::<Icons>();
    let manga = section(ui) == 0;
    let mut rows = vec![];
    if series {
        let Some(src) = engine.app.db.source(id) else { return };
        let q = lumen::db::ItemQuery { source: Some(id), section: Some("*".into()), sort: Some("idx".into()), limit: Some(100_000), ..Default::default() };
        let mut items = engine.app.db.items(&q).unwrap_or_default();
        if manga { // (by more than one group: once)
            let l = lumen::versions::list(&engine.app, id);
            let one: Vec<i64> = lumen::versions::chosen(&l, None).into_iter().map(|i| l[i].id).collect();
            items.retain(|i| one.contains(&i.id));
        }
        let next = lumen::watching::go_on(&items.iter().map(|i| (i.watched, i.position > 0.0, i.last_played)).collect::<Vec<_>>()).map(|n| &items[n]);
        let (read, started) = (items.iter().filter(|i| i.watched).count(), items.iter().any(|i| i.watched || i.position > 0.0));
        if let Some(n) = next { rows.push(row2("go", if section(ui) == 3 { ic.get_play_arrow_fill() } else { ic.get_menu_book() }, if started { "Continue" } else { "Start" }, &n.title)); }
        let (next, ids): (Option<i64>, Vec<i64>) = (next.map(|n| n.id), items.iter().map(|i| i.id).collect());
        if manga && items.iter().any(|i| !i.watched && i.status != "done") { rows.push(row("get", ic.get_download(), "Download the next 5")); }
        if manga { rows.push(row("cats", ic.get_label(), "Categories")); }
        if read < items.len() { rows.push(row("read", ic.get_done_all(), "Mark everything as read")); }
        if read > 0 { rows.push(row("unread", ic.get_visibility_off(), "Mark everything as unread")); }
        let local = items.iter().any(own);
        if manga && ui.global::<ReadState>().get_library().row_count() > 1 { rows.push(row2("select", ic.get_check_circle(), "Choose more", "Hold the last one for all in between")); }
        rows.push(if manga { danger("out", ic.get_delete(), "Take it out of your library", "") } else { danger("gone", ic.get_delete(), "Remove from Lumen", if local { "The files themselves stay on your phone" } else { "" }) });
        let title = src.title.clone();
        crate::menu::open(ui, &src.title, &format!("{read} of {} read", items.len()), rows, move |ui, k| match k {
            "go" => if let Some(n) = next { open_item(ui, n) },
            "select" => choose_manga(ui, id as i32, false),
            "get" => { let w = ui.as_weak(); crate::rt().spawn(async move { let Some(e) = self::engine() else { return }; let r = e.call("POST", &format!("/api/manga/m/{id}/download"), Some(json!({ "what": "5" }))).await; crate::toast(w, match r { Ok(v) => match v["queued"].as_i64().unwrap_or(0) { 0 => "Nothing new to download".into(), n => format!("Downloading {n}. See Downloads") }, Err(e) => crate::manga::plain(&e.to_string()).to_string() }); }); }
            "cats" => { open_page(ui, true, id); ui.global::<PageState>().invoke_choose_cats(); }
            "read" | "unread" => mark_all(ui, manga, ids, k == "read"),
            "out" => away(ui, "POST", format!("/api/manga/m/{id}/library"), Some(json!({ "in": false })), format!("“{title}” is out of your library"), false),
            _ => away(ui, "DELETE", format!("/api/sources/{id}?files=true"), None, format!("Removed “{title}”"), false),
        });
        return;
    }
    let Some(it) = engine.app.db.item(id) else { return };
    let listen = it.section == "audiobook";
    rows.push(row(if manga { "open" } else { "go" }, if listen { ic.get_play_arrow_fill() } else { ic.get_menu_book() }, if it.position > 0.0 && !it.watched { "Continue" } else if listen { "Listen" } else { "Read" }));
    if it.source_id.and_then(|s| engine.app.db.source(s)).is_some_and(|s| !s.url.starts_with("lumen:")) { rows.push(row2("page", ic.get_auto_stories(), "Go to its page", &it.source_title)); }
    if it.status != "done" { rows.push(row("get", ic.get_download(), "Download")); }
    rows.push(if it.watched { row("unread", ic.get_visibility_off(), if listen { "Mark as not listened" } else { "Mark as unread" }) } else { row("read", ic.get_check(), if listen { "Mark as listened" } else { "Mark as read" }) });
    if it.status == "done" { rows.push(row("export", ic.get_folder_open(), "Save a copy in Downloads")); }
    if it.position > 0.0 && !it.watched && !manga { rows.push(row("start", ic.get_history(), "Take it out of Continue")); }
    if manga && ui.global::<ReadState>().get_manga_view() == 2 { rows.push(row("forget", ic.get_history(), "Take it out of History")); }
    if it.status == "done" && !own(&it) { rows.push(danger("file", ic.get_delete(), "Delete the download", "")); }
    let alone = it.source_id.and_then(|s| engine.app.db.source(s)).is_some_and(|s| s.url.starts_with("lumen:"));
    if alone { rows.push(danger("gone", ic.get_delete(), "Remove from Lumen", if own(&it) { "The file itself stays on your phone" } else { "" })); }
    let (t, from) = (it.title.clone(), it.source_title.clone());
    crate::menu::open(ui, &t, &from, rows, move |ui, k| match k {
        "open" | "go" => open_item(ui, id),
        "page" => if let Some(s) = it.source_id { open_page(ui, manga, s) },
        "get" => { let said = |_: &Value| "Downloading. See Downloads".to_string(); if manga { ask(ui, "/api/manga/chapters", json!({ "ids": [id], "action": "download" }), said) } else { ask(ui, "/api/read/download", json!({ "ids": [id] }), said) } }
        "read" | "unread" => mark_all(ui, manga, vec![id], k == "read"),
        "export" => crate::export::open_ids(ui, &[id], &format!("Export “{}”", it.title)),
        "forget" => if let Some(s) = it.source_id { ask(ui, "/api/manga/history/remove", json!({ "manga": s }), |_| "Taken out of History".into()) },
        "start" => { let w = ui.as_weak(); crate::rt().spawn(async move { if let Some(e) = self::engine() { e.app.db.from_start(&[id]); } let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { fresh(&ui); } }); }); }
        "file" => away(ui, "POST", "/api/items/bulk".into(), Some(json!({ "ids": [id], "action": "remove-file" })), "Deleted from this phone".into(), false),
        _ => away(ui, "POST", "/api/items/bulk".into(), Some(json!({ "ids": [id], "action": "delete" })), format!("Removed “{}”", it.title), false),
    });
}

/// A finger held on something a source has.
fn held_result(ui: &AppWindow, i: usize) {
    use crate::menu::row;
    let (src, it) = with(|s| (s.browse_src.clone(), s.browse_items.get(i).cloned()));
    let Some(it) = it else { return };
    let ic = ui.global::<Icons>();
    let has = it["in_library"] == true;
    let mut rows = vec![row("open", ic.get_menu_book(), "Open")];
    if !has { rows.push(row("add", ic.get_favorite(), "Put it in your library")); }
    else if it["id"].is_i64() { rows.push(crate::menu::danger("out", ic.get_delete(), "Take it out of your library", "You can put it back with the heart")); }
    let t = it["title"].as_str().unwrap_or("").to_string();
    crate::menu::open(ui, &t, if has { "In your library" } else { "" }, rows, move |ui, k| {
        if k == "open" { return open_result(ui, i); }
        if let ("out", Some(id)) = (k, it["id"].as_i64()) {
            let w = ui.as_weak();
            // (also after "Undo")
            let after = move |ui: &AppWindow| {
                let has = self::engine().is_some_and(|e| e.app.db.conn().query_row("SELECT in_library FROM sources WHERE id=?1", [id], |r| r.get::<_, i64>(0)).is_ok_and(|n| n == 1));
                with(|s| if let Some(x) = s.browse_items.get_mut(i).filter(|x| x["id"].as_i64() == Some(id)) { x["in_library"] = json!(has); });
                let m = ui.global::<BrowseState>().get_results();
                if let Some(mut c) = m.row_data(i) { c.badge = if has { "In library" } else { "" }.into(); m.set_row_data(i, c); }
            };
            crate::rt().spawn(async move { crate::undo::call(w, "POST", &format!("/api/manga/m/{id}/library"), Some(json!({ "in": false })), move |_| removed(id as i64), after).await; });
            return;
        }
        let (Some(engine), w) = (self::engine(), ui.as_weak()) else { return };
        crate::rt().spawn(async move {
            let r = engine.call("POST", "/api/manga/open", Some(json!({ "src": src, "url": it["url"], "title": it["title"], "cover": it["cover"], "library": true }))).await;
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                match r {
                    Ok(v) => {
                        with(|s| if let Some(x) = s.browse_items.get_mut(i) { x["in_library"] = json!(true); x["id"] = v["id"].clone(); });
                        let m = ui.global::<BrowseState>().get_results();
                        if let Some(mut c) = m.row_data(i) { c.badge = "In library".into(); m.set_row_data(i, c); }
                        // (its chapters come along, so Updates and the numbers are right from the start)
                        if let (Some(id), Some(e)) = (v["id"].as_i64(), self::engine()) { crate::rt().spawn(async move { let _ = e.call("POST", &format!("/api/manga/m/{id}/refresh"), None).await; }); }
                        crate::toast(ui.as_weak(), "In your library".into());
                    }
                    Err(e) => crate::toast(ui.as_weak(), format!("Couldn't add it: {}", crate::manga::plain(&e.to_string()))),
                }
            });
        });
    });
}

/// "Removed", and that its chapters are still here if they are. (They'd be forgotten otherwise: you don't see it any more.)
fn removed(id: i64) -> String {
    let n = engine().and_then(|e| e.app.db.conn().query_row("SELECT COUNT(*) FROM items WHERE source_id=?1 AND status='done'", [id], |r| r.get::<_, i64>(0)).ok()).unwrap_or(0);
    match n { 0 => "Removed from your library".into(), 1 => "Removed. Its downloaded chapter stays on your phone (Storage)".into(), n => format!("Removed. Its {n} downloaded chapters stay on your phone (Storage)") }
}
fn close_page(ui: &AppWindow) {
    ui.global::<PageState>().set_open(false);
    with(|s| s.timer = None);
    if ui.get_tab() == crate::TAB_READ { refresh(ui); }
}

/// Back inside Read; true if handled.
pub fn page_back(ui: &AppWindow) -> bool {
    let ps = ui.global::<PageState>();
    if ps.get_open() && ps.get_selecting() { stop_choosing(ui); return true; }
    ps.get_open() && { close_page(ui); true }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(l: &[Value]) -> Vec<&str> { l.iter().map(|x| x["title"].as_str().unwrap()).collect() }
    #[test]
    fn library_order() {
        let l = vec![
            json!({ "title": "The Zoo", "unread": 3, "total": 9, "downloaded": 0, "last_read": 50, "fav_at": 1 }),
            json!({ "title": "Apple 10", "unread": 0, "total": 4, "downloaded": 2, "last_read": 0, "fav_at": 80 }),
            json!({ "title": "apple 9", "unread": 7, "total": 7, "downloaded": 0, "last_read": 0, "fav_at": 5 }),
        ];
        let o = |order, only| arranged(l.clone(), 0, View { order, only });
        assert_eq!(names(&o(0, 0)), ["Apple 10", "The Zoo", "apple 9"]);
        assert_eq!(names(&o(1, 0)), ["apple 9", "Apple 10", "The Zoo"]);
        assert_eq!(names(&o(2, 0)), ["apple 9", "The Zoo", "Apple 10"]);
        assert_eq!(names(&o(0, 1)), ["The Zoo", "apple 9"]);
        assert_eq!(names(&o(0, 2)), ["The Zoo"]);
        assert_eq!(names(&o(0, 3)), ["Apple 10"]);
        // books: one alone and a series; no writer comes last
        let b = vec![json!({ "item": 1, "title": "B", "author": "", "watched": true, "status": "done" }), json!({ "title": "A", "author": "Zed", "read": 1, "total": 3, "downloaded": 0 })];
        assert_eq!(names(&arranged(b.clone(), 1, View { order: 2, only: 0 })), ["A", "B"]);
        assert_eq!(names(&arranged(b.clone(), 1, View { order: 0, only: 1 })), ["A"]);
        assert_eq!(names(&arranged(b, 1, View { order: 0, only: 2 })), ["B"]);
    }
}

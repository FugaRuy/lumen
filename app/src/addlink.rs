//! "Add a link": YouTube and other sites (yt-dlp), podcast feeds, magnet / .torrent links,
//! and picture galleries (gallery-dl).

use crate::engine;
use crate::model;
use crate::images::{self, Slot};
use crate::{AddState, AppWindow, Pick};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::cell::RefCell;

/// What the last look-up found.
enum Found {
    None,
    Media(Value),
    Torrent(Value),
}

thread_local! {
    static FOUND: RefCell<Found> = const { RefCell::new(Found::None) };
    static PRESETS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static N: RefCell<u64> = const { RefCell::new(0) };
}


fn is_torrent(u: &str) -> bool {
    let l = u.to_ascii_lowercase();
    l.starts_with("magnet:") || (l.starts_with("http") && l.split(['?', '#']).next().unwrap_or("").ends_with(".torrent"))
}


/// A .torrent file on the phone (by what's in it).
pub fn is_torrent_file(f: &std::path::Path) -> bool {
    use std::io::Read;
    let mut b = vec![];
    std::fs::File::open(f).and_then(|f| f.take(1 << 20).read_to_end(&mut b)).is_ok() && lumen::torrent::looks_like_one(&b)
}
/// Looks inside a .torrent file that was chosen here or opened from another app.
pub fn file(ui: &AppWindow, f: std::path::PathBuf) {
    let a = ui.global::<AddState>();
    a.set_section("".into());
    a.set_url("".into());
    reset_result(&a);
    a.set_from_file(true); // (the keyboard stays down)
    a.set_open(true);
    let Ok(b) = std::fs::read(&f) else { a.set_error("That file couldn't be read. Try again, or copy it to the phone first".into()); return };
    let _ = std::fs::remove_file(&f).ok().filter(|_| f.parent().is_some_and(|p| p.ends_with("picked"))); // (a copy Android made for Lumen)
    if b.len() > 20 << 20 || !lumen::torrent::looks_like_one(&b) { a.set_error("That isn't a .torrent file, or it's damaged".into()); return; }
    ask(ui, json!({ "file": lumen::torrent::as_text(&b) }), true, "Looking inside…");
}

/// Plays the first video you chose (or the first one there is), without downloading it.
fn watch(ui: &AppWindow) {
    let (Some(engine), a) = (engine(), ui.global::<AddState>()) else { return };
    let v = FOUND.with(|f| match &*f.borrow() { Found::Torrent(v) => Some(v.clone()), _ => None });
    let Some(v) = v else { return };
    let picks: Vec<bool> = a.get_picks().iter().map(|p| p.selected).collect();
    let films: Vec<(usize, &Value)> = v["files"].as_array().into_iter().flatten().enumerate().filter(|(_, f)| f["kind"] == "video" && f["locked"] != true).collect();
    let Some((_, f)) = films.iter().find(|(i, _)| picks.get(*i) == Some(&true)).or(films.first()) else { return };
    let (hash, idx) = (v["hash"].as_str().unwrap_or("").to_string(), f["idx"].as_u64().unwrap_or(0));
    a.set_busy(true);
    a.set_busy_text("Starting…".into());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", &format!("/api/torrents/{hash}/watch/{idx}"), Some(json!({}))).await;
        let _ = w.upgrade_in_event_loop(move |ui| {
            let a = ui.global::<AddState>();
            a.set_busy(false);
            match r {
                Ok(r) => { a.set_open(false); if let Some(i) = r["item"].as_i64() { crate::player::open(ui.as_weak(), i); } }
                Err(e) => a.set_error(e.to_string().into()),
            }
        });
    });
}

/// Finds a link in shared text ("Look at this https://…").
pub fn pick_link(t: &str) -> String {
    t.split_whitespace().find(|w| w.starts_with("http://") || w.starts_with("https://") || w.starts_with("magnet:") || w.starts_with("stremio://") || w.starts_with("tachiyomi://") || w.starts_with("mihon://")).unwrap_or(t.trim()).to_string()
}

pub fn wire(ui: &AppWindow) {
    let a = ui.global::<AddState>();
    let w = ui.as_weak();
    a.on_watch(move || { if let Some(ui) = w.upgrade() { watch(&ui); } });
    let w = ui.as_weak();
    a.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<AddState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    a.on_own_files(move || { if let Some(ui) = w.upgrade() { ui.global::<AddState>().set_open(false); ui.invoke_focus_keys(); crate::settings::open_page(&ui, "own"); } });
    let w = ui.as_weak();
    a.on_look_up(move |u| { if let Some(ui) = w.upgrade() { look_up(&ui, pick_link(&u)); } });
    a.on_torrent_file(|| crate::jvm::pick_files("torrent", false));
    let w = ui.as_weak();
    a.on_paste(move || {
        let Some(ui) = w.upgrade() else { return };
        match crate::jvm::clipboard() {
            Some(t) => { let l = pick_link(&t); ui.global::<AddState>().set_url(l.as_str().into()); look_up(&ui, l); }
            None => crate::toast(ui.as_weak(), "Nothing to paste. Copy a link first".into()),
        }
    });
    let w = ui.as_weak();
    a.on_toggle(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let a = ui.global::<AddState>();
        let picks = a.get_picks();
        if let Some(mut p) = picks.row_data(i as usize) {
            if p.locked { crate::toast(ui.as_weak(), "Lumen doesn't download programs: they can't do anything here, and in a torrent they're often harmful".into()); return; }
            p.selected = !p.selected;
            picks.set_row_data(i as usize, p);
        }
        count(&a);
    });
    let w = ui.as_weak();
    a.on_select_all(move |on| {
        let Some(ui) = w.upgrade() else { return };
        let a = ui.global::<AddState>();
        let picks = a.get_picks();
        for i in 0..picks.row_count() { if let Some(mut p) = picks.row_data(i) { p.selected = on && !p.locked; picks.set_row_data(i, p); } }
        count(&a);
    });
    let w = ui.as_weak();
    a.on_download(move || { if let Some(ui) = w.upgrade() { finish(&ui, true); } });
    let w = ui.as_weak();
    a.on_add_only(move || { if let Some(ui) = w.upgrade() { finish(&ui, false); } });
    let w = ui.as_weak();
    a.on_gallery(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let url = ui.global::<AddState>().get_url().to_string();
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/gallery", Some(json!({ "url": pick_link(&url) }))).await {
                Ok(_) => done(w, "Downloading the pictures. See Downloads".into(), None),
                Err(e) => crate::toast(w, format!("Couldn't start it: {e}")),
            }
        });
    });
}

/// Opens the screen from Read: the link is a manga, book, novel or audiobook.
pub fn open_reading(ui: &AppWindow, section: &str) { open(ui, section, String::new()); }

/// Links that go to the Read tab. True when this was one.
fn reading(ui: &AppWindow, url: &str) -> bool {
    let a = ui.global::<AddState>();
    let from = a.get_section().to_string();
    let kind = lumen::books::link_kind(url);
    if kind == "search" {
        a.set_url("".into());
        a.set_open(false);
        crate::read::open_search(ui);
        crate::toast(ui.as_weak(), "Project Gutenberg is built in: type a title or an author".into());
        return true;
    }
    // Opened from Read, the link belongs to that section; a book link is a book from anywhere.
    let section = match (from.as_str(), kind) { ("", "") => return false, (_, "book") if from != "manga" && from != "novel" => "book", ("", _) => "book", (f, _) => f }.to_string();
    if section == "book" && kind != "book" {
        a.set_error("That page isn't a book. Paste a link to an EPUB or PDF, or to a book on gutenberg.org. For other free books, tap the search icon in Read → Books.".into());
        return true;
    }
    let Some(engine) = engine() else { return true };
    ui.invoke_focus_keys();
    a.set_busy(true);
    a.set_busy_text(match section.as_str() { "manga" => "Reading the manga's page…", "novel" => "Looking for the chapters… long novels can take a minute.", "audiobook" => "Looking up the audiobook…", _ => "Getting the book…" }.into());
    let n = N.with(|n| { let mut n = n.borrow_mut(); *n += 1; *n });
    let (w, url) = (ui.as_weak(), url.to_string());
    crate::rt().spawn(async move {
        // One book is saved right away; of a novel or a manga you choose the chapters on its page.
        let r = if section == "manga" && kind != "book" { engine.call("POST", "/api/manga/link", Some(json!({ "url": url }))).await.map(|v| (true, v["id"].as_i64(), String::new())) }
            else { engine.call("POST", "/api/read/add", Some(json!({ "section": section, "url": url, "download": kind == "book" }))).await
                .map(|v| (false, v["source_id"].as_i64(), v["title"].as_str().unwrap_or("").to_string())) };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if N.with(|x| *x.borrow()) != n { return; }
            let a = ui.global::<AddState>();
            a.set_busy(false);
            match r {
                Ok((manga, id, title)) => {
                    a.set_url("".into());
                    a.set_open(false);
                    ui.invoke_focus_keys();
                    crate::read::show(&ui, &section);
                    if let Some(id) = id { crate::read::open_page(&ui, manga, id); }
                    if kind == "book" { crate::toast(ui.as_weak(), format!("Downloading “{title}”: tap it when it's ready")); }
                }
                Err(e) => a.set_error(format!("Couldn't add it: {e}").into()),
            }
        });
    });
    true
}

/// Opens the screen, optionally with a link (shared from another app) that's looked up at once.
pub fn open(ui: &AppWindow, section: &str, url: String) {
    let a = ui.global::<AddState>();
    a.set_section(section.into());
    a.set_from_file(false);
    a.set_open(true);
    if !url.is_empty() {
        let l = pick_link(&url);
        a.set_url(l.as_str().into());
        look_up(ui, l);
    } else if !a.get_busy() {
        a.set_url("".into());
        reset_result(&a);
    }
}

/// How many are chosen, and of a torrent how big that is together.
fn count(a: &AddState) {
    let picks = a.get_picks();
    a.set_picked(picks.iter().filter(|p| p.selected).count() as i32);
    a.set_choosable(picks.iter().filter(|p| !p.locked).count() as i32);
    a.set_chosen_size(FOUND.with(|f| match &*f.borrow() {
        Found::Torrent(v) => lumen::measure::size(v["files"].as_array().into_iter().flatten().zip(picks.iter()).filter(|x| x.1.selected).filter_map(|x| x.0["len"].as_u64()).sum()),
        _ => String::new(),
    }).into());
}

fn reset_result(a: &AddState) {
    a.set_warning("".into());
    a.set_chosen_size("".into());
    a.set_mode("".into());
    a.set_error("".into());
    a.set_can_gallery(false);
    a.set_picks(ModelRc::default());
    a.set_picked(0);
    a.set_has_thumb(false);
    a.set_can_follow(false);
    a.set_follow(false);
    FOUND.with(|f| *f.borrow_mut() = Found::None);
}

fn look_up(ui: &AppWindow, url: String) {
    let a = ui.global::<AddState>();
    reset_result(&a);
    if url.is_empty() { return; }
    if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("magnet:") || url.starts_with("stremio://") || url.starts_with("tachiyomi://") || url.starts_with("mihon://")) {
        a.set_error("That doesn't look like a link. Links start with https:// or magnet:".into());
        return;
    }
    // A source (an add-on for Stremio, a store for Mihon): that has a screen of its own.
    if url.starts_with("stremio://") || url.starts_with("tachiyomi://") || url.starts_with("mihon://") || url.split(['?', '#']).next().unwrap_or("").ends_with("/manifest.json") || lumen::ext::looks_like_store(&url) {
        a.set_url("".into());
        a.set_open(false);
        crate::connect::open(ui, &url);
        return;
    }
    // Spotify, or a playlist or album on YouTube Music: in Music.
    if crate::lists::is_list(&url) {
        a.set_url("".into());
        a.set_open(false);
        ui.invoke_focus_keys();
        crate::go(ui, crate::TAB_MUSIC);
        crate::lists::from_link(ui, &url);
        return;
    }
    if !is_torrent(&url) && reading(ui, &url) { return; }
    if is_torrent(&url) { ask(ui, json!({ "url": url }), true, "Looking up what's in it… it has to find people who share it first, so this can take a minute or two."); }
    else { ask(ui, json!({ "url": url, "limit": 500 }), false, "Looking it up… big channels and playlists can take a little while."); }
}
/// Asks the engine what's behind a link (or in a .torrent file) and shows it.
fn ask(ui: &AppWindow, what: Value, torrent: bool, busy: &str) {
    let Some(engine) = engine() else { return };
    let a = ui.global::<AddState>();
    ui.invoke_focus_keys();
    a.set_busy(true);
    a.set_busy_text(busy.into());
    let n = N.with(|n| { let mut n = n.borrow_mut(); *n += 1; *n });
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    crate::rt().spawn(async move {
        let r = engine.call("POST", if torrent { "/api/torrents/inspect" } else { "/api/probe" }, Some(what)).await;
        let settings = engine.call("GET", "/api/settings", None).await.unwrap_or(Value::Null);
        let thumb_url = r.as_ref().ok().and_then(|v| v["thumb"].as_str().map(String::from)).unwrap_or_default();
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            if N.with(|x| *x.borrow()) != n { return; }
            let a = ui.global::<AddState>();
            a.set_busy(false);
            match r {
                Err(e) => {
                    a.set_error(if torrent { e.to_string() } else { format!("Couldn't look it up: {e}") }.into());
                    a.set_can_gallery(!torrent);
                }
                Ok(v) if torrent => show_torrent(&a, v),
                Ok(v) => show_media(&a, v, &settings),
            }
        });
        if !thumb_url.is_empty() {
            if let Some(px) = images::load(&engine, &thumb_url, (112.0 * scale) as u32, (63.0 * scale) as u32, Slot::Shaped).await {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if N.with(|x| *x.borrow()) != n { return; }
                    let a = ui.global::<AddState>();
                    a.set_thumb(px.to_image());
                    a.set_has_thumb(true);
                });
            }
        }
    });
}

fn show_media(a: &AddState, v: Value, settings: &Value) {
    let entries = v["entries"].as_array().cloned().unwrap_or_default();
    if entries.is_empty() {
        a.set_error("Nothing downloadable found at that link.".into());
        a.set_can_gallery(true);
        return;
    }
    let kind = v["kind"].as_str().unwrap_or("single");
    let all_audio = entries.iter().all(|e| e["audio"] == true);
    let torrents = entries.iter().any(|e| e["url"].as_str().is_some_and(|u| u.starts_with(lumen::news::TORRENT)));
    a.set_title(v["title"].as_str().unwrap_or("").into());
    let mut sub = vec![];
    if let Some(u) = v["uploader"].as_str().filter(|u| !u.is_empty()) { sub.push(u.to_string()); }
    sub.push(match kind { "feed" if torrents => format!("Feed · {}", lumen::words::some(entries.len(), "torrent", "torrents")), "feed" => format!("Podcast · {} episodes", entries.len()), "playlist" if entries.len() > 1 => format!("{} videos", entries.len()), _ => if all_audio { "Audio".into() } else { "Video".into() } });
    a.set_sub(sub.join(" · ").into());
    let picks: Vec<Pick> = entries.iter().map(|e| {
        let mut s = vec![];
        if let Some(d) = e["duration"].as_f64().filter(|d| *d > 0.0) { s.push(lumen::measure::time(d)); }
        if let Some(u) = e["uploader"].as_str().filter(|u| !u.is_empty() && entries.len() > 1) { s.push(u.to_string()); }
        let have = e["in_library"] == true;
        Pick { title: e["title"].as_str().unwrap_or("").into(), sub: s.join(" · ").into(), selected: (!have && kind != "feed") || entries.len() == 1, have, locked: false } // (a podcast can have hundreds: you follow it, and choose what to download)
    }).collect();
    a.set_picks(model(picks));
    count(a);
    // Qualities from the settings' presets; podcasts default to audio.
    let presets = settings["presets"].as_array().cloned().unwrap_or_default();
    let default = settings["default_preset"].as_str().unwrap_or("best");
    let ids: Vec<String> = presets.iter().filter_map(|p| p["id"].as_str().map(String::from)).collect();
    let names: Vec<SharedString> = presets.iter().map(|p| p["name"].as_str().unwrap_or("").replace(" (podcasts)", "").into()).collect();
    let want = if all_audio || kind == "feed" { "audio" } else { default };
    a.set_quality(ids.iter().position(|i| i == want).unwrap_or(0) as i32);
    PRESETS.with(|p| *p.borrow_mut() = ids);
    a.set_qualities(model(names));
    a.set_can_follow(kind != "single" || entries.len() > 1);
    a.set_follow(kind == "feed");
    a.set_sound(all_audio || torrents); // (a size of picture says nothing about a podcast)
    let what = if torrents { "ones" } else if kind == "feed" && all_audio { "episodes" } else { "videos" };
    a.set_follow_note(if crate::settings::engine_flag("follow_download") { format!("New {what} download by themselves") } else { format!("You're told about new {what}") }.into());
    a.set_mode("media".into());
    FOUND.with(|f| *f.borrow_mut() = Found::Media(v));
}

fn show_torrent(a: &AddState, v: Value) {
    let files = v["files"].as_array().cloned().unwrap_or_default();
    a.set_title(v["title"].as_str().or(v["name"].as_str()).unwrap_or("Torrent").into());
    let total: u64 = files.iter().filter_map(|f| f["len"].as_u64()).sum();
    a.set_sub(format!("{} · {}{}", if files.len() == 1 { "1 file".to_string() } else { format!("{} files", files.len()) }, lumen::measure::size(total), if v["already"] == true && files.len() == 1 { "\nYou have this one already" } else if v["already"] == true { "\nYou have this one. What you choose here comes with it" } else { "" }).into());
    a.set_warning(v["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()).map(|w| w.trim_start_matches(['⚠', '\u{fe0f}', ' '])).collect::<Vec<_>>().join("\n").into());
    let picks: Vec<Pick> = files.iter().map(|f| {
        let path = f["path"].as_str().unwrap_or("");
        let mut s = vec![];
        if let Some((d, _)) = path.rsplit_once('/') { s.push(d.replace('/', " › ")); }
        s.push(lumen::measure::size(f["len"].as_u64().unwrap_or(0)));
        if let Some(r) = f["reason"].as_str().filter(|r| !r.is_empty()) { s.push(r.to_string()); }
        Pick { title: f["title"].as_str().unwrap_or(path).into(), sub: s.join(" · ").into(), selected: f["selected"] == true, have: f["have"] == true, locked: f["locked"] == true }
    }).collect();
    a.set_picks(model(picks));
    a.set_mode("torrent".into());
    a.set_can_watch(v["files"].as_array().is_some_and(|l| l.iter().any(|f| f["kind"] == "video" && f["locked"] != true)));
    FOUND.with(|f| *f.borrow_mut() = Found::Torrent(v));
    count(a);
}

fn finish(ui: &AppWindow, download: bool) {
    let Some(engine) = engine() else { return };
    let a = ui.global::<AddState>();
    let picks: Vec<bool> = a.get_picks().iter().map(|p| p.selected).collect();
    let follow = a.get_follow();
    let preset = PRESETS.with(|p| p.borrow().get(a.get_quality() as usize).cloned()).unwrap_or_default();
    let found = FOUND.with(|f| match &*f.borrow() { Found::Media(v) => Some((false, v.clone())), Found::Torrent(v) => Some((true, v.clone())), Found::None => None });
    let Some((torrent, v)) = found else { return };
    // (nothing chosen: a podcast or a list goes in your library as it is, and nothing is downloaded)
    let none = picks.iter().all(|p| !p);
    let download = download && !none;
    if none && torrent {
        crate::toast(ui.as_weak(), "Pick at least one".into());
        return;
    }
    let w = ui.as_weak();
    let note = a.get_follow_note().to_string();
    a.set_busy(true);
    a.set_busy_text("Adding…".into());
    crate::rt().spawn(async move {
        let r = if torrent {
            let idx: Vec<Value> = v["files"].as_array().into_iter().flatten().zip(&picks).filter(|(_, p)| **p).map(|(f, _)| f["idx"].clone()).collect();
            engine.call("POST", "/api/torrents/add", Some(json!({ "hash": v["hash"], "files": idx }))).await.map(|_| (if idx.len() == 1 { "Downloading 1 file. See Downloads".to_string() } else { format!("Downloading {} files. See Downloads", idx.len()) }, None))
        } else {
            let entries = v["entries"].as_array().cloned().unwrap_or_default();
            let selected: Vec<Value> = entries.iter().zip(&picks).filter(|(_, p)| **p).map(|(e, _)| e["url"].clone()).collect();
            let n = selected.len();
            let body = json!({
                "source_url": v["source_url"].as_str().filter(|s| !s.is_empty()).unwrap_or(v["url"].as_str().unwrap_or("")),
                "title": v["title"], "kind": v["kind"], "thumb": v["thumb"],
                "entries": entries, "selected": selected, "download": download, "preset": preset, "follow": follow,
            });
            engine.call("POST", "/api/add", Some(body)).await.map(|r| {
                let q = r["queued"].as_i64().unwrap_or(0);
                let page = r["source"].as_i64().filter(|_| !download);
                let said = if download && q == 0 { "Already downloaded. It's in your library".to_string() }
                else if download { format!("Downloading {q}. See Downloads") }
                else if follow { format!("Following {}. {note}", v["title"].as_str().unwrap_or("it")) }
                else if n == 0 { format!("{} is in your library", v["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("It")) }
                else { format!("Added {n} to your library") };
                (said, page)
            })
        };
        match r {
            Ok((msg, page)) => done(w, msg, page),
            Err(e) => {
                let _ = slint::invoke_from_event_loop({ let w = w.clone(); move || { if let Some(ui) = w.upgrade() { ui.global::<AddState>().set_busy(false); } } });
                crate::toast(w, format!("Couldn't add it: {e}"));
            }
        }
    });
}

/// Closes the screen and shows Downloads, or what you added (`page`) when nothing is downloaded.
fn done(w: slint::Weak<AppWindow>, msg: String, page: Option<i64>) {
    let w2 = w.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = w2.upgrade() else { return };
        let a = ui.global::<AddState>();
        a.set_busy(false);
        a.set_url("".into());
        reset_result(&a);
        a.set_open(false);
        ui.invoke_focus_keys();
        match page { Some(p) => crate::detail::open(&ui, p), None => crate::downloads::show(&ui) }
        crate::watch::refresh(ui.as_weak());
    });
    crate::toast(w, msg);
}

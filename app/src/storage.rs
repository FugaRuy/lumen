//! Storage screen: disk use, what uses it, clean-ups and the biggest downloads.

use crate::model;
use lumen::measure::size;
use crate::{AppWindow, Job, StorageState, StoreRow};
use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc};

fn rows(v: Vec<StoreRow>) -> ModelRc<StoreRow> { model(v) }
fn row(key: &str, title: &str, sub: String, action: &str) -> StoreRow { StoreRow { key: key.into(), title: title.into(), sub: sub.into(), action: action.into(), icon: Default::default(), tab: 4 } }
thread_local! {
    /// The kind that's open (its label in the engine), what's in it, which ones are unfolded, and what each row stands for.
    static HERE: std::cell::RefCell<(String, Vec<Value>, std::collections::HashSet<i64>, Vec<(usize, Option<usize>)>)> = std::cell::RefCell::default();
}
fn files(n: u64) -> String { if n == 1 { "1 file".into() } else { format!("{n} files") } }

pub fn wire(ui: &AppWindow) {
    let ss = ui.global::<StorageState>();
    let w = ui.as_weak();
    ss.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<StorageState>().set_open(false); } });
    let w = ui.as_weak();
    ss.on_clean(move |what| {
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/storage/clean", Some(json!({ "what": what.as_str() }))).await {
                Ok(r) => crate::toast(w.clone(), format!("Freed {}", size(r["freed"].as_u64().unwrap_or(0)))),
                Err(e) => crate::toast(w.clone(), format!("Couldn't clean up: {e}")),
            }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { load(&ui); } });
        });
    });
    let w = ui.as_weak();
    ss.on_export(move |what| {
        let Some(ui) = w.upgrade() else { return };
        let name = match what.as_str() { "read" => "Export manga and books", "music" => "Export music and audio", _ => "Export videos" };
        crate::export::open(&ui, crate::export::all_of(&what), name);
    });
    let w = ui.as_weak();
    ss.on_remove_file(move |id| {
        remove(w.clone(), id.split(',').filter_map(|i| i.parse().ok()).collect());
    });
    let w = ui.as_weak();
    ss.on_look(move |label, name| {
        let Some(ui) = w.upgrade() else { return };
        // (going on with them, or throwing them away, is there)
        if label == "unfinished" { ui.global::<StorageState>().set_open(false); crate::downloads::show(&ui); return; }
        HERE.with(|h| *h.borrow_mut() = (label.to_string(), vec![], Default::default(), vec![]));
        let ss = ui.global::<StorageState>();
        ss.set_here(ModelRc::default());
        ss.set_kind_line("".into());
        ss.set_kind(name);
        look(&ui);
    });
    let w = ui.as_weak();
    ss.on_sort(move |n| { if let Some(ui) = w.upgrade() { ui.global::<StorageState>().set_order(n); show_here(&ui); } });
    let w = ui.as_weak();
    ss.on_here_open(move |row| {
        let Some(ui) = w.upgrade() else { return };
        let file = HERE.with(|h| {
            let mut h = h.borrow_mut();
            let (g, f) = *h.3.get(row as usize)?;
            let of = h.1[g]["of"].as_i64().unwrap_or(0);
            if f.is_none() && of > 0 { if !h.2.remove(&of) { h.2.insert(of); } return None; }
            h.1[g]["files"][f.unwrap_or(0)]["id"].as_i64()
        });
        match file { Some(id) => crate::open_item(&ui, id), None => show_here(&ui) }
    });
    let w = ui.as_weak();
    ss.on_here_remove(move |row| {
        let Some(ui) = w.upgrade() else { return };
        let Some((title, ids, bytes)) = HERE.with(|h| {
            let h = h.borrow();
            let (g, f) = *h.3.get(row as usize)?;
            let l: Vec<&Value> = h.1[g]["files"].as_array()?.iter().enumerate().filter(|(i, x)| f.is_none_or(|f| f == *i) && x["own"] == true).map(|x| x.1).collect();
            Some((h.1[g]["title"].as_str().unwrap_or("").to_string(), l.iter().filter_map(|x| x["id"].as_i64()).collect::<Vec<_>>(), l.iter().filter_map(|x| x["size"].as_u64()).sum::<u64>()))
        }) else { return };
        if ids.len() < 2 { return remove(w.clone(), ids); }
        // (a big thumb shouldn't lose a whole show)
        let (n, w) = (ids.len() as u64, w.clone());
        crate::menu::open(&ui, &title, "It stays in your library, so you can download it again",
            vec![crate::menu::danger("yes", ui.global::<crate::Icons>().get_delete(), &format!("Delete {} from this phone", files(n)), &size(bytes))], move |_, _| remove(w, ids));
    });
}

/// Deletes downloads, with "Undo".
fn remove(w: slint::Weak<AppWindow>, ids: Vec<i64>) {
    crate::rt().spawn(async move {
        crate::undo::call(w, "POST", "/api/items/bulk", Some(json!({ "ids": ids, "action": "remove-file" })),
            |r| match r["count"].as_u64().unwrap_or(0) { 0 => "That's one of your own files, so Lumen leaves it alone".into(), 1 => "Deleted from this phone".into(), n => format!("{} deleted from this phone", files(n)) },
            |ui| { load(ui); look(ui); crate::watch::refresh(ui.as_weak()); }).await;
    });
}

/// What's here of the kind that's open.
fn look(ui: &AppWindow) {
    if ui.global::<StorageState>().get_kind() == "" { return; }
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let label = HERE.with(|h| h.borrow().0.clone());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let (e, l) = (engine.clone(), label.clone());
        let list = tokio::task::spawn_blocking(move || lumen::export::here(&e.app, Some(&l))).await.unwrap_or_default();
        let _ = w.upgrade_in_event_loop(move |ui| {
            if !HERE.with(|h| { let mut h = h.borrow_mut(); if h.0 != label { return false; } h.1 = list; true }) { return; }
            show_here(&ui);
        });
    });
}
fn show_here(ui: &AppWindow) {
    let ss = ui.global::<StorageState>();
    let order = ss.get_order();
    let (rows, line) = HERE.with(|h| {
        let mut h = h.borrow_mut();
        let h = &mut *h;
        let t = |g: &Value| g["title"].as_str().unwrap_or("").to_lowercase();
        h.1.sort_by(|a, b| match order { 1 => b["at"].as_u64().cmp(&a["at"].as_u64()), 2 => lumen::reader::natural_cmp(&t(a), &t(b)), _ => b["size"].as_u64().cmp(&a["size"].as_u64()) });
        let kind = match h.0.as_str() { "Music" | "Audiobooks" => "music", "Videos & podcasts" => "download", _ => "manga" };
        let (mut out, mut of, mut n, mut all) = (vec![], vec![], 0, 0);
        for (g, v) in h.1.iter().enumerate() {
            let fs = v["files"].as_array().map(Vec::as_slice).unwrap_or_default();
            let bytes = v["size"].as_u64().unwrap_or(0);
            n += fs.len() as u64;
            all += bytes;
            let (id, several) = (v["of"].as_i64().unwrap_or(0), v["of"].as_i64().unwrap_or(0) > 0);
            let seen = |b: bool| if kind == "manga" { if b { "read" } else { "" } } else if b { if kind == "music" && h.0 == "Music" { "" } else { "watched" } } else { "" };
            let own = fs.iter().any(|f| f["own"] == true);
            let open = several && h.2.contains(&id);
            let mut line = vec![];
            if several { line.push(files(fs.len() as u64)); }
            line.push(size(bytes));
            let w = fs.iter().filter(|f| f["watched"] == true).count();
            let word = seen(true);
            if w > 0 && !word.is_empty() { line.push(if several { format!("{w} {word}") } else { word.into() }); }
            let status = |own: bool| if own { "here" } else { "yours" };
            out.push(Job { kind: kind.into(), title: v["title"].as_str().unwrap_or("").into(), line: line.join(" · ").into(), status: status(own).into(), can_open: true, group: if several { fs.len() as i32 } else { 0 }, open, id: out.len() as i32, ..Default::default() });
            of.push((g, None));
            if !open { continue; }
            for (i, f) in fs.iter().enumerate() {
                let (s, e) = (f["season"].as_i64(), f["episode"].as_i64());
                let name = crate::watch::bare_title(f["title"].as_str().unwrap_or(""), s, e);
                let title = match (s, e) { (Some(s), Some(e)) if name.starts_with("Episode ") => format!("S{s} E{e}"), (Some(s), Some(e)) => format!("S{s} E{e} · {name}"), _ => name };
                let word = seen(f["watched"] == true);
                let mut line = size(f["size"].as_u64().unwrap_or(0));
                if !word.is_empty() { line = format!("{line} · {word}"); }
                out.push(Job { kind: kind.into(), title: title.into(), line: line.into(), status: status(f["own"] == true).into(), can_open: true, inside: true, id: out.len() as i32, ..Default::default() });
                of.push((g, Some(i)));
            }
        }
        h.3 = of;
        (out, if n == 0 { String::new() } else { format!("{}, {}", files(n), size(all)) })
    });
    ss.set_kind_line(line.into());
    ss.set_here(model(rows));
}

pub fn open(ui: &AppWindow) {
    ui.global::<StorageState>().set_kind("".into());
    ui.global::<StorageState>().set_open(true);
    load(ui);
}

fn load(ui: &AppWindow) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    ui.global::<StorageState>().set_loading(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", "/api/storage", None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let ss = ui.global::<StorageState>();
            ss.set_loading(false);
            let s = match r { Ok(s) => s, Err(e) => { ss.set_disk_line(format!("Couldn't read storage: {e}").into()); return; } };
            apply(&ss, &s, &ui.global::<crate::Icons>());
        });
    });
}

fn caches_of(s: &Value) -> u64 { s["caches"].as_array().into_iter().flatten().filter_map(|c| c["size"].as_u64()).sum() }
/// Everything of Lumen's on the phone, as Storage and Downloads both say it.
pub fn all_of(s: &Value) -> u64 {
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    n(&s["library"]) + n(&s["unfinished"]) + n(&s["torrents"]["size"]) + caches_of(s) + n(&s["exports"]["size"]) + n(&s["helpers"]["ears"]) + n(&s["helpers"]["eyes"])
}

fn apply(ss: &StorageState, s: &Value, ic: &crate::Icons) {
    let free = s["free"].as_u64().unwrap_or(0);
    let total = s["total"].as_u64().unwrap_or(0);
    let tor = s["torrents"]["size"].as_u64().unwrap_or(0);
    let caches = caches_of(s);
    let ex = s["exports"]["size"].as_u64().unwrap_or(0);
    let helpers = s["helpers"]["ears"].as_u64().unwrap_or(0) + s["helpers"]["eyes"].as_u64().unwrap_or(0);
    let lumen = all_of(s);
    ss.set_disk_line(if total > 0 { format!("{} free of {}", size(free), size(total)) } else { "Storage".into() }.into());
    ss.set_disk_used(if total > 0 { 1.0 - free as f32 / total as f32 } else { 0.0 });
    ss.set_lumen_used(if total > 0 { lumen as f32 / total as f32 } else { 0.0 });
    ss.set_lumen_line(format!("Lumen, {}", size(lumen)).into());
    let own = s["yours"]["size"].as_u64().unwrap_or(0);
    ss.set_own_line(if own == 0 { String::new() } else { format!("Your own videos and music on this phone ({}, {}) aren't Lumen's, so they don't count.", files(s["yours"]["count"].as_u64().unwrap_or(0)), size(own)) }.into());
    ss.set_where(s["media_dir"].as_str().unwrap_or("").into());

    // What it is, biggest first, three next to each other.
    let mut kinds: Vec<(u64, StoreRow)> = s["sections"].as_array().into_iter().flatten().map(|x| {
        let (name, icon, tab) = match x["name"].as_str().unwrap_or("") {
            "Music" => ("Music", ic.get_music_note_fill(), crate::TAB_MUSIC),
            "Manga & comics" => ("Manga", ic.get_menu_book_fill(), crate::TAB_READ),
            "Books" => ("Books", ic.get_menu_book_fill(), crate::TAB_READ),
            "Novels" => ("Novels", ic.get_menu_book_fill(), crate::TAB_READ),
            "Audiobooks" => ("Audiobooks", ic.get_menu_book_fill(), crate::TAB_READ),
            _ => ("Videos", ic.get_play_arrow_fill(), crate::TAB_WATCH),
        };
        let b = x["size"].as_u64().unwrap_or(0);
        (b, StoreRow { icon, tab, ..row(x["name"].as_str().unwrap_or(""), name, format!("{}\n{}", size(b), files(x["count"].as_u64().unwrap_or(0))), "") })
    }).collect();
    let mut more = |b: u64, name: &str, what: &str, icon: slint::Image| if b > 0 { kinds.push((b, StoreRow { icon, ..row("", name, format!("{}\n{what}", size(b)), "") })); };
    more(tor, "Torrents", "not finished", ic.get_swap_horiz_fill());
    more(caches, "Temporary", "made again", ic.get_storage_fill());
    more(ex, "Exports", "copies", ic.get_folder_fill());
    more(helpers, "Translating", "into English", ic.get_subtitles_fill());
    let half = s["unfinished"].as_u64().unwrap_or(0);
    if half > 1_000_000 { kinds.push((half, StoreRow { icon: ic.get_download(), ..row("unfinished", "Unfinished", format!("{}\nsee Downloads", size(half)), "") })); }
    kinds.sort_by_key(|k| std::cmp::Reverse(k.0));
    ss.set_kinds(rows(kinds.into_iter().map(|k| k.1).collect()));

    let exports: Vec<StoreRow> = [("video", "Videos"), ("music", "Music and audio"), ("read", "Manga and books")].iter().filter_map(|(k, t)| {
        let n = crate::export::all_of(k).len() as u64;
        (n > 0).then(|| row(k, t, format!("{}, for other apps and devices", files(n)), ""))
    }).collect();
    ss.set_exports(rows(exports));

    let mut clean = vec![];
    let w = &s["cleanup"]["watched"];
    if w["size"].as_u64().unwrap_or(0) > 0 {
        clean.push(row("watched", "Videos and podcasts you've watched", format!("{} · {}", files(w["count"].as_u64().unwrap_or(0)), size(w["size"].as_u64().unwrap_or(0))), "Delete"));
    }
    let r = &s["cleanup"]["read_manga"];
    if r["size"].as_u64().unwrap_or(0) > 0 {
        clean.push(row("read_manga", "Manga chapters you've read", format!("{} · {} (bookmarked ones are kept)", files(r["count"].as_u64().unwrap_or(0)), size(r["size"].as_u64().unwrap_or(0))), "Delete"));
    }
    if caches > 0 { clean.push(row("caches", "Temporary files", format!("{} · pictures, manga pages and subtitles that are fetched again when you need them", size(caches)), "Clear")); }
    for (k, t) in [("ears", "What it needs to write subtitles"), ("eyes", "What it needs to translate manga")] {
        let b = s["helpers"][k].as_u64().unwrap_or(0);
        if b > 1_000_000 { clean.push(row(k, t, format!("{} · it's downloaded again when you use it", size(b)), "Delete")); }
    }
    if ex > 0 { clean.push(row("exports", "Exported copies", size(ex), "Clear")); }
    ss.set_cleanups(rows(clean));

    let big: Vec<StoreRow> = s["shows"].as_array().into_iter().flatten().filter_map(|g| {
        let own: Vec<&Value> = g["files"].as_array()?.iter().filter(|f| f["own"] == true).collect();
        let bytes: u64 = own.iter().filter_map(|f| f["size"].as_u64()).sum();
        if bytes < 1_000_000 { return None; }
        let mut sub = vec![size(bytes)];
        if own.len() > 1 { sub.push(files(own.len() as u64)); }
        let w = own.iter().filter(|f| f["watched"] == true).count();
        if w > 0 && g["label"] != "Music" { let word = if ["Books", "Novels", "Manga & comics"].iter().any(|l| g["label"] == *l) { "read" } else { "watched" }; sub.push(if own.len() > 1 { format!("{w} {word}") } else { word.into() }); }
        Some(row(&own.iter().filter_map(|f| f["id"].as_i64()).map(|i| i.to_string()).collect::<Vec<_>>().join(","), g["title"].as_str().unwrap_or(""), sub.join(" · "), "delete"))
    }).take(8).collect();
    ss.set_biggest(rows(big));
}

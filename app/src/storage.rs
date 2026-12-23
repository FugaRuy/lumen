//! Storage screen: disk use, what uses it, clean-ups and the biggest downloads.

use crate::downloads::size;
use crate::{AppWindow, StorageState, StoreRow};
use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::rc::Rc;

fn rows(v: Vec<StoreRow>) -> ModelRc<StoreRow> { ModelRc::from(Rc::new(VecModel::from(v))) }
fn row(key: &str, title: &str, sub: String, action: &str) -> StoreRow { StoreRow { key: key.into(), title: title.into(), sub: sub.into(), action: action.into() } }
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
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        let Ok(id) = id.parse::<i64>() else { return };
        let w = w.clone();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/items/bulk", Some(json!({ "ids": [id], "action": "remove-file" }))).await {
                Ok(r) if r["count"].as_i64().unwrap_or(0) > 0 => crate::toast(w.clone(), "Deleted from this phone".into()),
                Ok(_) => crate::toast(w.clone(), "That's one of your own files, so Lumen leaves it alone".into()),
                Err(e) => crate::toast(w.clone(), format!("Couldn't delete it: {e}")),
            }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { load(&ui); crate::watch::refresh(ui.as_weak()); } });
        });
    });
}

pub fn open(ui: &AppWindow) {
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
            apply(&ss, &s);
        });
    });
}

fn apply(ss: &StorageState, s: &Value) {
    let free = s["free"].as_u64().unwrap_or(0);
    let total = s["total"].as_u64().unwrap_or(0);
    let lib = s["library"].as_u64().unwrap_or(0);
    let tor = s["torrents"]["size"].as_u64().unwrap_or(0);
    let caches: u64 = s["caches"].as_array().into_iter().flatten().filter_map(|c| c["size"].as_u64()).sum();
    let ex = s["exports"]["size"].as_u64().unwrap_or(0);
    let lumen = lib + tor + caches + ex;
    ss.set_disk_line(if total > 0 { format!("{} free of {}", size(free), size(total)) } else { "Storage".into() }.into());
    ss.set_disk_used(if total > 0 { 1.0 - free as f32 / total as f32 } else { 0.0 });
    ss.set_lumen_used(if total > 0 { lumen as f32 / total as f32 } else { 0.0 });
    ss.set_where(s["media_dir"].as_str().unwrap_or("").into());

    let mut kinds: Vec<StoreRow> = s["sections"].as_array().into_iter().flatten().map(|x| {
        row("", x["name"].as_str().unwrap_or(""), format!("{} · {}", size(x["size"].as_u64().unwrap_or(0)), files(x["count"].as_u64().unwrap_or(0))), "")
    }).collect();
    if tor > 0 { kinds.push(row("", "Torrents", size(tor), "")); }
    if caches > 0 { kinds.push(row("", "Caches", size(caches), "")); }
    if ex > 0 { kinds.push(row("", "Exports", size(ex), "")); }
    ss.set_kinds(rows(kinds));

    let exports: Vec<StoreRow> = [("video", "Videos"), ("music", "Music and audio"), ("read", "Manga and books")].iter().filter_map(|(k, t)| {
        let n = crate::export::all_of(k).len() as u64;
        (n > 0).then(|| row(k, t, format!("{}, for other apps and devices", files(n)), ""))
    }).collect();
    ss.set_exports(rows(exports));

    let mut clean = vec![];
    let w = &s["cleanup"]["watched"];
    if w["count"].as_u64().unwrap_or(0) > 0 {
        clean.push(row("watched", "Videos and podcasts you've watched", format!("{} · {}", files(w["count"].as_u64().unwrap_or(0)), size(w["size"].as_u64().unwrap_or(0))), "Delete"));
    }
    let r = &s["cleanup"]["read_manga"];
    if r["count"].as_u64().unwrap_or(0) > 0 {
        clean.push(row("read_manga", "Manga chapters you've read", format!("{} · {} (bookmarked ones are kept)", files(r["count"].as_u64().unwrap_or(0)), size(r["size"].as_u64().unwrap_or(0))), "Delete"));
    }
    for c in s["caches"].as_array().into_iter().flatten() {
        let sz = c["size"].as_u64().unwrap_or(0);
        if sz == 0 { continue; }
        clean.push(row(c["id"].as_str().unwrap_or(""), c["name"].as_str().unwrap_or(""), format!("{} · {}", size(sz), c["hint"].as_str().unwrap_or("")), "Clear"));
    }
    if ex > 0 { clean.push(row("exports", "Exported copies", size(ex), "Clear")); }
    ss.set_cleanups(rows(clean));

    let big: Vec<StoreRow> = s["biggest"].as_array().into_iter().flatten().take(30).map(|b| {
        let mut sub = vec![size(b["size"].as_u64().unwrap_or(0))];
        if let Some(g) = b["group"].as_str().filter(|g| !g.is_empty()) { sub.push(g.to_string()); }
        if b["watched"] == true { sub.push("watched".into()); }
        if b["own"] != true { sub.push("your own file".into()); }
        row(&b["id"].as_i64().unwrap_or(0).to_string(), b["title"].as_str().unwrap_or(""), sub.join(" · "), if b["own"] == true { "delete" } else { "" })
    }).collect();
    ss.set_biggest(rows(big));
}

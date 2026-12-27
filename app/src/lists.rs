//! Playlists into Lumen (a link, a file) and out of it (a file). What's in them is the engine's (`lumen::lists`).

use crate::{menu, music, AppWindow, Boxes, Icons, MusicState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Weak};
use std::path::PathBuf;

/// "Import".
pub fn bring_in(ui: &AppWindow) {
    let i = ui.global::<Icons>();
    let rows = vec![
        menu::row2("link", i.get_link(), "From a link", "A Spotify or YouTube Music playlist"),
        menu::row2("file", i.get_folder_open(), "From a file", "CSV, M3U or text, from Exportify and others"),
    ];
    menu::open(ui, "Import a playlist", "", rows, |ui, k| if k == "link" {
        // (a link you just copied stands there already)
        let l = crate::jvm::clipboard().map(|t| crate::addlink::pick_link(&t)).filter(|l| is_list(l)).unwrap_or_default();
        ui.global::<MusicState>().set_bring_link(l.as_str().into());
        ui.global::<Boxes>().set_open("import-list".into());
    } else { crate::jvm::pick_files("playlist", false) });
}

/// Does this link belong in Music?
pub fn is_list(l: &str) -> bool { lumen::music::spotify_ref(l).is_some() || l.contains("music.youtube.com/") && (l.contains("list=") || l.contains("/browse/")) }

use crate::music::songs_n as songs;

/// Everything behind a link: a playlist becomes one of yours, an album or a song comes in your library.
pub fn from_link(ui: &AppWindow, link: &str) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let (w, link) = (ui.as_weak(), link.trim().to_string());
    if link.is_empty() { return; }
    crate::toast(w.clone(), "Getting the songs…".into());
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/music/add", Some(json!({ "url": link, "download": false }))).await;
        let _ = w.upgrade_in_event_loop(move |ui| got(&ui, r.map_err(|e| e.to_string())));
    });
}

/// What came in with a link: says so and opens it.
pub fn got(ui: &AppWindow, r: Result<Value, String>) {
    let v = match r { Ok(v) => v, Err(e) => return crate::toast(ui.as_weak(), format!("Couldn't get that list: {e}")) };
    let (name, n) = (v["title"].as_str().unwrap_or("it").to_string(), v["tracks"].as_i64().unwrap_or(0));
    music::refresh(ui);
    let Some(p) = v["playlist"].as_i64() else {
        // One song: it stands at the top of Songs.
        if let (Some("Songs"), Some([id])) = (v["title"].as_str(), v["ids"].as_array().map(|l| &l[..])) {
            let t = crate::ENGINE.get().and_then(|e| e.app.db.item(id.as_i64()?)).map(|i| i.title).unwrap_or_default();
            ui.global::<MusicState>().invoke_pick_filter(3);
            return crate::toast(ui.as_weak(), format!("“{t}” is in your songs"));
        }
        crate::toast(ui.as_weak(), format!("Added {name} ({})", songs(n)));
        if let Some(s) = v["source_id"].as_i64() { music::open_list(ui, false, s); }
        return;
    };
    music::open_list(ui, true, p);
    if v["part"] == true { return only_part(ui, &name); }
    crate::toast(ui.as_weak(), said(&v, &name, n));
}
fn said(v: &Value, name: &str, n: i64) -> String {
    match (v["new"] == true, v["added"].as_i64().unwrap_or(0)) { (true, _) => format!("“{name}” is in your playlists: {}", songs(n)), (_, 0) => format!("Nothing new for “{name}”"), (_, a) => format!("{} added to “{name}”", songs(a)) }
}

/// Spotify shows only the first hundred songs of a list to others.
fn only_part(ui: &AppWindow, name: &str) {
    ui.set_toast("".into()); // ("Getting the songs…" would lie over this)
    let i = ui.global::<Icons>();
    let rows = vec![menu::row2("site", i.get_open_in_new(), "Open Exportify", "exportify.app: free, you sign in at Spotify itself"), menu::row2("file", i.get_folder_open(), "Choose the file", "Lumen adds the songs that are missing")];
    menu::read(ui, &format!("“{name}”: the first 100 songs"), "", "Spotify shows no more than 100 songs of a playlist to other apps. Is yours longer? Save it as a file with Exportify, and choose that file here. The songs you have now aren't added twice.", rows, |_, k| if k == "site" { crate::jvm::open_url("https://exportify.app/") } else { crate::jvm::pick_files("playlist", false) });
}

/// A file you chose, or opened with Lumen.
pub fn file(ui: &AppWindow, path: PathBuf) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", "/api/playlists/file", Some(json!({ "file": path }))).await;
        if cfg!(target_os = "android") { let _ = std::fs::remove_file(&path); } // (the picker's copy)
        let _ = w.upgrade_in_event_loop(move |ui| {
            let l = match r { Ok(v) => v.as_array().cloned().unwrap_or_default(), Err(e) => return crate::toast(ui.as_weak(), e.to_string()) };
            music::refresh(&ui);
            crate::go(&ui, crate::TAB_MUSIC);
            ui.global::<MusicState>().invoke_pick_filter(2);
            if let [v] = &l[..] {
                if let Some(id) = v["id"].as_i64() { music::open_list(&ui, true, id); }
                crate::toast(ui.as_weak(), said(v, v["name"].as_str().unwrap_or(""), v["songs"].as_i64().unwrap_or(0)));
            } else { crate::toast(ui.as_weak(), format!("{} playlists, {}", l.len(), songs(l.iter().filter_map(|v| v["songs"].as_i64()).sum()))); }
        });
    });
}

/// "Save the list as a file": which kind, and then it's in Downloads.
pub fn save(ui: &AppWindow, id: i64, name: &str) {
    let i = ui.global::<Icons>();
    let rows = vec![
        menu::row2("csv", i.get_format_list_bulleted(), "For another music service", "CSV, for TuneMyMusic, Soundiiz or Lumen"),
        menu::row2("m3u", i.get_music_note(), "For a music player", "M3U, with links for what isn't downloaded"),
    ];
    menu::open(ui, "Save the list as a file", name, rows, move |ui, k| { let (w, k) = (ui.as_weak(), k.to_string()); crate::rt().spawn_blocking(move || {
        let r = write(id, &k);
        crate::toast(w, match r { Ok(f) => format!("Saved in Downloads → Lumen → Playlists: {f}"), Err(e) => format!("Couldn't save it: {e}") });
    }); });
}
fn write(id: i64, kind: &str) -> anyhow::Result<String> {
    let app = &crate::ENGINE.get().ok_or_else(|| anyhow::anyhow!("Lumen is still starting"))?.app;
    let (name, b) = lumen::lists::write(app, id, kind)?;
    let dir = app.data.join("tmp");
    std::fs::create_dir_all(&dir)?;
    let f = dir.join(&name);
    std::fs::write(&f, b)?;
    let r = crate::jvm::save_to_downloads(&f, "Playlists", &name);
    let _ = std::fs::remove_file(&f);
    r.map(|_| name)
}

/// A playlist on YouTube Music as one of your own.
pub fn keep(ui: &AppWindow, id: &str) { from_link(ui, &format!("https://music.youtube.com/playlist?list={}", id.trim_start_matches("VL"))); }

pub fn wire(ui: &AppWindow) {
    let ms = ui.global::<MusicState>();
    let w: Weak<AppWindow> = ui.as_weak();
    ms.on_bring_in(move || { if let Some(ui) = w.upgrade() { bring_in(&ui); } });
    let w = ui.as_weak();
    ms.on_bring_from(move |l| { if let Some(ui) = w.upgrade() { ui.invoke_focus_keys(); from_link(&ui, &l); } });
}

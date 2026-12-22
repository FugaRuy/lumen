//! Settings screen: playback, downloads, music, reading, torrents, add-ons, tracking, appearance, about.
//! Rows are built here from the engine's settings; changes are saved straight away.

use crate::{AppWindow, SetRow, SettingsState};
use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static CUR: RefCell<Value> = const { RefCell::new(Value::Null) };
}

fn engine() -> Option<std::sync::Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }

/// Settings this app keeps for itself (look), next to the engine's data.
fn local_path() -> Option<std::path::PathBuf> { engine().map(|e| e.app.data.join("app-settings.json")) }
pub fn local() -> Value {
    local_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}))
}
pub fn save_local_pub(v: &Value) { save_local(v) }
fn save_local(v: &Value) { if let Some(p) = local_path() { let _ = std::fs::write(p, serde_json::to_vec_pretty(v).unwrap_or_default()); } }

/// A yes/no setting of the engine (e.g. "autoplay_next").
pub fn engine_flag(key: &str) -> bool {
    engine().map(|e| serde_json::to_value(e.app.settings()).ok().map(|v| v[key] == true).unwrap_or(false)).unwrap_or(false)
}

/// Applies saved look settings at start.
pub fn apply_look(ui: &AppWindow) {
    let l = local();
    ui.global::<crate::Theme>().set_oled(l["oled"] == true);
}

fn r(key: &str, kind: &str, title: &str, sub: &str) -> SetRow {
    SetRow { key: key.into(), kind: kind.into(), title: title.into(), sub: sub.into(), on: false, value: "".into(), options: ModelRc::default(), min: 0, max: 0, action: "".into(), danger: false }
}
fn header(t: &str) -> SetRow { r("", "header", t, "") }
fn switch(key: &str, title: &str, sub: &str, on: bool) -> SetRow { SetRow { on, ..r(key, "switch", title, sub) } }
fn choice(key: &str, title: &str, sub: &str, value: &str, options: &[&str]) -> SetRow {
    SetRow { value: value.into(), options: ModelRc::from(Rc::new(VecModel::from(options.iter().map(|o| SharedString::from(*o)).collect::<Vec<_>>()))), ..r(key, "choice", title, sub) }
}
fn number(key: &str, title: &str, sub: &str, value: f64, min: i32, max: i32) -> SetRow {
    let v = if value.fract() == 0.0 { format!("{}", value as i64) } else { format!("{value}") };
    SetRow { value: v.into(), min, max, ..r(key, "number", title, sub) }
}
fn text(key: &str, title: &str, sub: &str, value: &str) -> SetRow { SetRow { value: value.into(), ..r(key, "text", title, sub) } }
fn action(key: &str, title: &str, sub: &str, button: &str, danger: bool) -> SetRow { SetRow { action: button.into(), danger, ..r(key, "action", title, sub) } }
fn info(title: &str, sub: &str) -> SetRow { r("", "info", title, sub) }

// Labels for the engine's values.
const QUALITY: &[(&str, &str)] = &[("2160", "4K"), ("1080", "1080p"), ("720", "720p"), ("480", "480p"), ("any", "Any")];
const SEED: &[(&str, &str)] = &[("stop", "Stop when done"), ("ratio", "Until ratio reached"), ("always", "Keep seeding")];
const MUSIC: &[(&str, &str)] = &[("m4a", "M4A (AAC)"), ("opus", "Opus"), ("mp3", "MP3"), ("flac", "FLAC (when available)")];

fn label<'a>(table: &'a [(&str, &'a str)], v: &str) -> &'a str { table.iter().find(|x| x.0 == v).map(|x| x.1).unwrap_or(table[0].1) }
fn labels(table: &[(&str, &str)]) -> Vec<String> { table.iter().map(|x| x.1.to_string()).collect() }
fn value_of(table: &[(&str, &str)], l: &str) -> Option<String> { table.iter().find(|x| x.1 == l).map(|x| x.0.to_string()) }

fn build(s: &Value, addons: &Value, track: &Value, info_v: &Value) -> Vec<SetRow> {
    let b = |k: &str| s[k] == true;
    let st = |k: &str| s[k].as_str().unwrap_or("").to_string();
    let n = |k: &str| s[k].as_f64().unwrap_or(0.0);
    let l = local();
    let mut v = vec![];

    v.push(header("Watching"));
    v.push(switch("autoplay_next", "Play the next episode", "Starts the next one when an episode ends", b("autoplay_next")));
    v.push(switch("cache_on_play", "Keep what you stream", "Saves a copy while you watch, so it plays offline next time", b("cache_on_play")));
    {
        let q = label(QUALITY, &st("pref_quality"));
        let opts = labels(QUALITY);
        v.push(choice("pref_quality", "Preferred stream quality", "Used to pick the best stream when you tap Play", q, &opts.iter().map(String::as_str).collect::<Vec<_>>()));
    }
    v.push(number("max_size_gb", "Largest stream", "In GB — bigger ones are skipped when picking (0 = no limit)", n("max_size_gb"), 0, 200));
    v.push(switch("prefer_dual", "Prefer dual audio", "Picks streams with two languages when there's a choice", b("prefer_dual")));
    v.push(switch("prefer_dub", "Prefer dubbed anime", "", b("prefer_dub")));
    v.push(text("sub_langs", "Subtitle languages", "In order, e.g. en,de", &st("sub_langs")));
    v.push(switch("auto_subs", "Find subtitles online", "Searches OpenSubtitles when a video has none in your language", b("auto_subs")));

    v.push(header("Downloads"));
    {
        let presets = s["presets"].as_array().cloned().unwrap_or_default();
        let names: Vec<String> = presets.iter().map(|p| p["name"].as_str().unwrap_or("").to_string()).collect();
        let cur = presets.iter().find(|p| p["id"].as_str() == Some(&st("default_preset"))).and_then(|p| p["name"].as_str()).unwrap_or("");
        v.push(choice("default_preset", "Video quality", "For YouTube and other sites", cur, &names.iter().map(String::as_str).collect::<Vec<_>>()));
    }
    v.push(number("concurrency", "Downloads at once", "", n("concurrency"), 1, 8));
    v.push(text("rate_limit", "Speed limit", "e.g. 2M for 2 MB/s — empty for no limit", &st("rate_limit")));
    v.push(switch("subtitles", "Download subtitles", "Saves subtitles next to videos", b("subtitles")));
    v.push(switch("sponsorblock", "Skip sponsors (SponsorBlock)", "Jumps over sponsors, self-promotion and subscribe reminders while you watch, and cuts them from downloads", b("sponsorblock")));
    v.push(number("check_hours", "Check followed channels and shows", "Every this many hours", n("check_hours"), 1, 168));

    v.push(header("Music"));
    {
        let opts = labels(MUSIC);
        v.push(choice("music_format", "Song format", "", label(MUSIC, &st("music_format")), &opts.iter().map(String::as_str).collect::<Vec<_>>()));
    }

    v.push(header("Reading"));
    v.push(number("manga_update_hours", "Check manga for new chapters", "Every this many hours (0 = only when you ask)", n("manga_update_hours"), 0, 168));
    v.push(switch("manga_auto_dl", "Download new chapters", "Of manga in your library", b("manga_auto_dl")));
    v.push(number("manga_ahead", "Download ahead while reading", "Chapters (0 = off)", n("manga_ahead"), 0, 20));
    v.push(switch("manga_skip_completed", "Skip finished series when checking", "", b("manga_skip_completed")));

    v.push(header("Torrents"));
    {
        let opts = labels(SEED);
        v.push(choice("seed_mode", "After downloading", "", label(SEED, &st("seed_mode")), &opts.iter().map(String::as_str).collect::<Vec<_>>()));
    }
    if st("seed_mode") == "ratio" { v.push(number("seed_ratio", "Seed until ratio", "", n("seed_ratio"), 0, 10)); }
    v.push(number("dl_limit_kb", "Download limit", "KB/s (0 = no limit)", n("dl_limit_kb"), 0, 1_000_000));
    v.push(number("ul_limit_kb", "Upload limit", "KB/s (0 = no limit)", n("ul_limit_kb"), 0, 1_000_000));
    v.push(switch("block_risky", "Skip risky files", "Never downloads programs and scripts from torrents", b("block_risky")));

    v.push(header("Add-ons"));
    for a in addons.as_array().into_iter().flatten() {
        let mut sub = vec![];
        if let Some(d) = a["description"].as_str().filter(|d| !d.is_empty()) { sub.push(d.chars().take(90).collect::<String>()); }
        v.push(action(&format!("addon-remove:{}", a["id"]), a["name"].as_str().unwrap_or("Add-on"), &sub.join(""), "Remove", true));
    }
    v.push(text("addon-url", "Add an add-on", "Paste the link to a Stremio add-on's manifest.json", ""));

    v.push(header("Tracking"));
    for t in track.as_array().into_iter().flatten() {
        let id = t["id"].as_str().unwrap_or("");
        let name = t["name"].as_str().unwrap_or(id);
        if t["connected"] == true {
            let user = t["user"].as_str().unwrap_or("");
            v.push(action(&format!("track-off:{id}"), name, &format!("Connected{}", if user.is_empty() { String::new() } else { format!(" as {user}") }), "Disconnect", false));
        } else if t["has_keys"] == true {
            let err = t["error"].as_str().unwrap_or("");
            v.push(action(&format!("track-on:{id}"), name, if err.is_empty() { "Not connected" } else { err }, "Connect", false));
        } else {
            v.push(text(&format!("track-key:{id}"), &format!("{name}: app key"), &format!("Your own {name} app's client ID (redirect: {})", t["redirect"].as_str().unwrap_or("")), ""));
        }
        if t["has_keys"] == true && t["has_secret"] != true && id != "anilist" {
            v.push(text(&format!("track-secret:{id}"), &format!("{name}: client secret"), "", ""));
        }
    }
    if track.as_array().is_some_and(|a| a.iter().any(|t| t["connected"] == true)) {
        v.push(action("track-sync", "Sync now", "Sends what you've watched and read", "Sync", false));
    }

    v.push(header("Look"));
    v.push(switch("oled", "Pure black", "Black background — saves battery on OLED screens", l["oled"] == true));

    v.push(header("About"));
    let tools = &info_v["tools"];
    let build = crate::jvm::app_version();
    v.push(info(&format!("Lumen {}{}", info_v["version"].as_str().unwrap_or(""), if build.is_empty() { String::new() } else { format!(" · build {build}") }), &format!("yt-dlp {} · ffmpeg {}", tools["ytdlp"].as_str().unwrap_or("?"), tools["ffmpeg"].as_str().unwrap_or("?").split_whitespace().next().unwrap_or("?"))));
    v.push(action("ytdlp-update", "Update yt-dlp", "Gets the newest version (fixes sites that stopped working)", "Update", false));
    v.push(action("github", "Lumen on GitHub", "Updates and source code", "", false));
    v
}

pub fn wire(ui: &AppWindow) {
    let ss = ui.global::<SettingsState>();
    let w = ui.as_weak();
    ss.on_back(move || { if let Some(ui) = w.upgrade() { ui.global::<SettingsState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    ss.on_set_switch(move |k, on| {
        let Some(ui) = w.upgrade() else { return };
        if k == "oled" {
            let mut l = local(); l["oled"] = json!(on); save_local(&l);
            ui.global::<crate::Theme>().set_oled(on);
            load(&ui);
            return;
        }
        change(&ui, move |s| { s[k.as_str()] = json!(on); Ok(()) });
    });
    let w = ui.as_weak();
    ss.on_set_value(move |k, val| {
        let Some(ui) = w.upgrade() else { return };
        let k = k.to_string();
        let val = val.trim().to_string();
        if let Some(svc) = k.strip_prefix("track-key:").or_else(|| k.strip_prefix("track-secret:")) {
            let (svc, secret) = (svc.to_string(), k.starts_with("track-secret:"));
            let Some(engine) = engine() else { return };
            let w = w.clone();
            crate::rt().spawn(async move {
                let body = if secret { json!({ "client_id": current_id(&engine, &svc), "client_secret": val }) } else { json!({ "client_id": val, "client_secret": "" }) };
                if let Err(e) = engine.call("POST", &format!("/api/track/{svc}/keys"), Some(body)).await { crate::toast(w.clone(), format!("Couldn't save it: {e}")); }
                reload(w);
            });
            return;
        }
        if k == "addon-url" {
            let Some(engine) = engine() else { return };
            let w = w.clone();
            crate::rt().spawn(async move {
                match engine.call("POST", "/api/addons", Some(json!({ "url": val }))).await {
                    Ok(m) => crate::toast(w.clone(), format!("Added {}", m["name"].as_str().unwrap_or("the add-on"))),
                    Err(e) => crate::toast(w.clone(), format!("Couldn't add it: {e}")),
                }
                reload(w);
            });
            return;
        }
        change(&ui, move |s| {
            match k.as_str() {
                "pref_quality" => s[k.as_str()] = json!(value_of(QUALITY, &val).unwrap_or(val.clone())),
                "seed_mode" => s[k.as_str()] = json!(value_of(SEED, &val).unwrap_or(val.clone())),
                "music_format" => s[k.as_str()] = json!(value_of(MUSIC, &val).unwrap_or(val.clone())),
                "default_preset" => {
                    let id = s["presets"].as_array().into_iter().flatten().find(|p| p["name"].as_str() == Some(&val)).and_then(|p| p["id"].as_str()).unwrap_or("best").to_string();
                    s[k.as_str()] = json!(id);
                }
                "sub_langs" | "rate_limit" => s[k.as_str()] = json!(val),
                "max_size_gb" | "seed_ratio" => s[k.as_str()] = json!(val.replace(',', ".").parse::<f64>().map_err(|_| "Type a number".to_string())?.max(0.0)),
                _ => {
                    let x: i64 = val.parse().map_err(|_| "Type a whole number".to_string())?;
                    s[k.as_str()] = json!(x.max(0));
                }
            }
            Ok(())
        });
    });
    let w = ui.as_weak();
    ss.on_action(move |k| {
        let Some(ui) = w.upgrade() else { return };
        let Some(engine) = engine() else { return };
        let k = k.to_string();
        let w = w.clone();
        match k.as_str() {
            "github" => crate::jvm::open_url("https://github.com/FugaRuy/lumen/releases"),
            "ytdlp-update" => {
                ui.global::<SettingsState>().set_busy(true);
                crate::rt().spawn(async move {
                    match engine.call("POST", "/api/tools/ytdlp/update", None).await {
                        Ok(r) => crate::toast(w.clone(), r["message"].as_str().or(r["version"].as_str()).map(|m| format!("yt-dlp: {m}")).unwrap_or("yt-dlp is up to date".into())),
                        Err(e) => crate::toast(w.clone(), format!("Couldn't update: {e}")),
                    }
                    reload(w);
                });
            }
            "track-sync" => {
                crate::rt().spawn(async move {
                    match engine.call("POST", "/api/track/sync", None).await {
                        Ok(_) => crate::toast(w.clone(), "Synced".into()),
                        Err(e) => crate::toast(w.clone(), format!("Couldn't sync: {e}")),
                    }
                });
            }
            _ if k.starts_with("addon-remove:") => {
                let id = k.trim_start_matches("addon-remove:").to_string();
                crate::rt().spawn(async move {
                    if let Err(e) = engine.call("DELETE", &format!("/api/addons/{id}"), None).await { crate::toast(w.clone(), format!("Couldn't remove it: {e}")); }
                    reload(w);
                });
            }
            _ if k.starts_with("track-on:") => {
                let svc = k.trim_start_matches("track-on:").to_string();
                crate::rt().spawn(async move {
                    match engine.call("POST", &format!("/api/track/{svc}/connect"), None).await {
                        Ok(r) => {
                            if let Some(code) = r["code"].as_str() {
                                crate::toast(w.clone(), format!("Enter the code {code} on the page that opens"));
                            }
                            if let Some(u) = r["url"].as_str() { crate::jvm::open_url(u); }
                        }
                        Err(e) => crate::toast(w.clone(), format!("Couldn't connect: {e}")),
                    }
                    reload(w);
                });
            }
            _ if k.starts_with("track-off:") => {
                let svc = k.trim_start_matches("track-off:").to_string();
                crate::rt().spawn(async move {
                    let _ = engine.call("POST", &format!("/api/track/{svc}/disconnect"), None).await;
                    reload(w);
                });
            }
            _ => {}
        }
    });
}

fn current_id(engine: &lumen::Embedded, svc: &str) -> String {
    // The client ID is kept by the engine; re-sending an empty ID would reset it, so read it back.
    lumen::track::client_id(&engine.app, svc)
}

fn reload(w: slint::Weak<AppWindow>) {
    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { load(&ui); } });
}

/// Changes the engine's settings and saves them.
fn change(ui: &AppWindow, f: impl FnOnce(&mut Value) -> Result<(), String> + Send + 'static) {
    let Some(engine) = engine() else { return };
    let mut s = CUR.with(|c| c.borrow().clone());
    if s.is_null() { return; }
    if let Err(e) = f(&mut s) { crate::toast(ui.as_weak(), e); return; }
    CUR.with(|c| *c.borrow_mut() = s.clone());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        if let Err(e) = engine.call("POST", "/api/settings", Some(s)).await { crate::toast(w.clone(), format!("Couldn't save: {e}")); }
        reload(w);
    });
}

pub fn open(ui: &AppWindow) {
    ui.global::<SettingsState>().set_open(true);
    load(ui);
}

fn load(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let s = engine.call("GET", "/api/settings", None).await.unwrap_or(Value::Null);
        let addons = engine.call("GET", "/api/addons", None).await.unwrap_or(Value::Null);
        let track = engine.call("GET", "/api/track", None).await.map(|t| t["services"].clone()).unwrap_or(Value::Null);
        let info_v = engine.call("GET", "/api/info", None).await.unwrap_or(Value::Null);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let ss = ui.global::<SettingsState>();
            ss.set_busy(false);
            if s.is_null() { return; }
            let rows = build(&s, &addons, &track, &info_v);
            CUR.with(|c| *c.borrow_mut() = s);
            ss.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
        });
    });
}

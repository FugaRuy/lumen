//! Notifications: what to tell you about (Settings → Notifications), the "What's new" list (the bell on Watch),
//! taps on a notification, and the check Android runs while Lumen is closed (Checker.java).

use crate::engine;
use crate::settings::{action, header, page_row, switch};
use crate::{AppWindow, SetRow, SettingsState};
use serde_json::Value;
use slint::ComponentHandle;


/// Once, when the engine is ready.
pub fn start(ui: &AppWindow) {
    if !crate::space::inside() { let _ = lumen::news::SHOW.set(Box::new(|n| crate::jvm::show_news(&n))); }
    schedule();
    bell(ui);
}

/// How often Android wakes Lumen up while it's closed. Also after a change in the settings.
pub fn schedule() {
    if crate::space::inside() { return; } // (that's about the normal library)
    let Some(e) = engine() else { return };
    let s = e.app.settings();
    let any = s.notify_shows || s.notify_podcasts || s.notify_videos || s.notify_chapters;
    let manga = if s.notify_chapters && s.manga_update_hours > 0 { s.manga_update_hours } else { u32::MAX };
    crate::jvm::schedule_check(if s.notify_closed && any { s.check_hours.max(1).min(manga) } else { 0 });
}

/// How many new things haven't been looked at (the dot on the bell).
pub fn unseen() -> i32 { engine().map(|e| lumen::news::unseen(&e.app) as i32).unwrap_or(0) }
pub fn bell(ui: &AppWindow) { let n = unseen(); if ui.get_news() != n { ui.set_news(n); } }

// ---------------------------------------------------------------- pages in Settings

/// "notify": what to tell you about.
pub fn rows(s: &Value, hours: SetRow, ic: &crate::Icons, v: &mut Vec<SetRow>) {
    let b = |k: &str| s[k] == true;
    if !crate::jvm::notify_allowed() {
        v.push(action("notify-phone", "Notifications are off", "Your phone doesn't let Lumen show any. You can still see everything under What's new.", "Turn on", false));
    }
    let n = engine().map(|e| lumen::news::unseen(&e.app)).unwrap_or(0);
    v.push(page_row("news", ic.get_notifications(), "What's new", &if n == 0 { "Nothing you haven't seen".into() } else { format!("{n} new") }));
    v.push(header("Tell me about"));
    v.push(switch("notify_shows", "New episodes", "Of shows you follow", b("notify_shows")));
    v.push(switch("notify_podcasts", "Podcasts", "New episodes of podcasts you follow", b("notify_podcasts")));
    v.push(switch("notify_videos", "Videos", "Of YouTube channels you subscribed to or follow", b("notify_videos")));
    v.push(switch("notify_chapters", "Chapters", "Of manga in your library and novels you follow", b("notify_chapters")));
    v.push(switch("notify_done", "Finished downloads", "When you're not looking at Lumen", b("notify_done")));
    v.push(header("When something is new"));
    v.push(switch("follow_download", "Download it", "Shows, podcasts, channels and novels you follow. Off: you're only told.", b("follow_download")));
    v.push(header("Looking for new things"));
    v.push(switch("notify_closed", "Also while Lumen is closed", "Android decides the exact moment. Downloads start when you open Lumen.", b("notify_closed")));
    v.push(hours);
    v.push(action("news-check", "Look now", "", "Check", false));
    v.push(action("notify-phone", "Sound and more", "In your phone's settings", "Open", false));
}

/// "news": the list.
pub fn list(ic: &crate::Icons, v: &mut Vec<SetRow>) {
    let Some(e) = engine() else { return };
    let all = lumen::news::list(&e.app, 150);
    if all.is_empty() {
        v.push(crate::settings::empty(ic.get_notifications_fill(), "Nothing new yet", "New episodes, videos and chapters of what you follow show up here."));
        return;
    }
    v.push(action("news-check", "Look for more", "", "Check", false));
    let mut day = String::new();
    for n in &all {
        let d = lumen::clock::recent(n["at"].as_i64().unwrap_or(0));
        if d != day { v.push(header(&d)); day = d; }
        let icon = match n["kind"].as_str().unwrap_or("") { "shows" => ic.get_tv(), "podcasts" => ic.get_podcasts(), "videos" => ic.get_smart_display(), _ => ic.get_menu_book() };
        let text = n["text"].as_str().unwrap_or("");
        v.push(SetRow { on: n["seen"] == false, ..page_row(&format!("news-open:{}", n["key"].as_str().unwrap_or("")), icon, n["title"].as_str().unwrap_or(""), text) });
    }
    v.push(header(""));
    v.push(action("news-clear", "Clear the list", "", "Clear", false));
}

pub fn act(ui: &AppWindow, key: &str) {
    let Some(e) = engine() else { return };
    match key {
        "notify-phone" => crate::jvm::notify_settings(),
        "news-clear" => { lumen::news::clear(&e.app); crate::settings::reload(ui.as_weak()); }
        "news-check" if crate::net::off() => crate::toast(ui.as_weak(), "No internet. Lumen looks by itself when it's back".into()),
        "news-check" => {
            ui.global::<SettingsState>().set_busy(true);
            let w = ui.as_weak();
            crate::rt().spawn(async move {
                match e.call("POST", "/api/news/check", None).await {
                    Ok(r) => {
                        let n = r["new"].as_i64().unwrap_or(0).max(0);
                        let more = if r["manga"] == true { " Still looking for new chapters." } else { "" };
                        crate::toast(w.clone(), if n == 0 { format!("Nothing new.{more}") } else { format!("{n} new.{more}") });
                    }
                    Err(err) => crate::toast(w.clone(), format!("Couldn't check: {err}")),
                }
                crate::settings::reload(w);
            });
        }
        _ => if let Some(k) = key.strip_prefix("news-open:") {
            if let Some(n) = lumen::news::list(&e.app, 1000).into_iter().find(|n| n["key"] == k) { go(ui, &n["open"], false); }
        }
    }
}

// ---------------------------------------------------------------- taps

/// A notification was tapped: goes there once the engine is ready.
pub fn tapped() -> Option<Value> { engine()?; serde_json::from_str(&crate::jvm::news_tap()?).ok() }
pub fn follow(ui: &AppWindow, v: Value) {
    if v["to"] == "back1" { let r = ui.invoke_back(); println!("back: {r}"); return; } // (for tests: the Back gesture, once)
    if v["to"] == "prepare" { crate::player::menu::prepare_next(); return; } // (for tests: as if this episode is nearly over)
    if v["to"] == "state" { println!("state: {}", crate::player::state(ui)); return; } // (for tests: what the player thinks)
    if v["to"] == "now" { if ui.global::<crate::PlayerState>().get_small() { return crate::player::make_big(ui); } let ns = ui.global::<crate::NowState>(); if ns.get_has() && !ui.global::<crate::PlayerState>().get_open() { ns.set_full(true); } return; } // (the card of what plays)
    if v["to"] == "panel" { crate::player::menu::open_panel(ui, v["page"].as_str().unwrap_or("more")); return; } // (for tests: over what's open)
    // Out of whatever is open (the same steps as Back, until there's nothing left to close).
    // ("over": tests, that look whether what's open stays underneath)
    if v["over"] != true { for _ in 0..20 { if !ui.invoke_back() { break; } } }
    go(ui, &v, true);
}

/// `tapped`: from a notification, so the right tab goes underneath. Otherwise Back returns to the list.
fn go(ui: &AppWindow, o: &Value, tapped: bool) {
    let Some(e) = engine() else { return };
    let tab = |t: i32| if tapped { ui.set_tab(t); };
    let to = o["to"].as_str().unwrap_or("news");
    if to == "news" { crate::settings::open_page(ui, "news"); return; }
    if to == "settings" { crate::settings::open_page(ui, o["page"].as_str().unwrap_or("")); return; } // (for tests)
    if to == "pick" { crate::pick::open(ui, 0); return; } // (for tests)
    let id = o["id"].as_i64().unwrap_or(0);
    // It may have been removed since.
    if matches!(to, "source" | "manga" | "page") && e.app.db.source(id).is_none() { crate::toast(ui.as_weak(), "That isn't in your library any more".into()); return; }
    match to {
        "downloads" => crate::downloads::show(ui),
        "press" if !cfg!(target_os = "android") => { let w = o["what"].as_str().unwrap_or("").to_string(); std::thread::spawn(move || println!("pressed: {}", crate::keep::press(&w))); } // (the button of the notification)
        "source" => { tab(crate::TAB_WATCH); crate::detail::open(ui, id) }
        "manga" | "page" => { tab(crate::TAB_READ); crate::read::open_page(ui, to == "manga", id) }
        "show" => { tab(crate::TAB_WATCH); let s = |k: &str| o[k].as_str().unwrap_or("").to_string(); crate::discover::open_show(ui, s("type"), s("id"), s("name"), s("poster")) }
        "read" => if e.app.db.item(id).is_some() { tab(crate::TAB_READ); crate::reader::open(ui, id) },
        // (the preview's own ways in, for the checks)
        "look" if !cfg!(target_os = "android") => crate::explore::open(ui, o["key"].as_str().unwrap_or(""), o["genre"].as_str().unwrap_or("")),
        "shelf" if !cfg!(target_os = "android") => crate::catalogs::open(ui, o["file"].as_str().unwrap_or(""), "A shelf"),
        "storage" if !cfg!(target_os = "android") => crate::storage::open(ui),
        "search" if !cfg!(target_os = "android") => crate::discover::open(ui),
        "own-music" => tab(crate::TAB_MUSIC), // (for tests)
        "tab" => crate::go(ui, o["n"].as_i64().unwrap_or(0) as i32), // (as if you tapped it: for tests)
        "add-source" => { tab(crate::TAB_READ); crate::connect::open(ui, ""); }
        "play" => if e.app.db.item(id).is_some() { tab(crate::TAB_WATCH); if e.app.db.item(id).is_some_and(|i| i.section == "music" || crate::music::is_talk(&i)) { crate::open_item(ui, id) } else { crate::player::open(ui.as_weak(), id) } },
        "sign-in" => if o["open"] == true { ui.global::<crate::AccountState>().invoke_sign_in("youtube".into()) } else { crate::account::ask_now(ui, "youtube") },
        "private" => crate::space::open(ui), // (as if you tapped it in Settings: it asks for the code)
        // (the preview has no other apps to go to)
        "away" if !cfg!(target_os = "android") => { crate::smooth::went(true); crate::space::left(); crate::again::left(); }
        "open" if !cfg!(target_os = "android") => crate::shared(ui, format!("lumen-media:{}", o["file"].as_str().unwrap_or(""))),
        "link" if !cfg!(target_os = "android") => crate::shared(ui, o["file"].as_str().unwrap_or("").into()),
        "copied" if !cfg!(target_os = "android") => crate::opened(ui, vec![o["file"].as_str().unwrap_or("").into()]),
        "back" if !cfg!(target_os = "android") => { crate::smooth::went(false); crate::space::returned(); crate::again::returned(); }
        "video" => { tab(crate::TAB_YOUTUBE); crate::youtube::play(ui, o["video"].clone()) }
        _ => {}
    }
}

/// While Lumen is closed (Checker.java, or `lumen-preview --check`): what to show as notifications, "" = nothing.
pub fn check_closed(data: std::path::PathBuf) -> String {
    // The app is still running in the background: it looks for itself and shows what it finds.
    if let Some(e) = engine() {
        crate::rt().block_on(async { lumen::news::check(&e.app, Default::default(), false).await; lumen::news::flush(&e.app); });
        return String::new();
    }
    // (Checker.java starts and stops the process for sources made for Mihon around this)
    if let Some(cache) = data.ancestors().nth(2).map(|d| d.join("cache")).filter(|_| cfg!(target_os = "android")) {
        lumen::ext::set_host(lumen::ext::Host { socket: cache.join("sources.sock"), start: Box::new(|| true), stop: Box::new(|| {}) });
    }
    crate::rt().block_on(lumen::news::check_closed(data)).unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_io_github_fugaruy_lumen_Checker_check<'a>(mut env: jni::JNIEnv<'a>, _c: jni::objects::JClass<'a>, data: jni::objects::JString<'a>) -> jni::sys::jstring {
    let dir: String = env.get_string(&data).map(|s| s.into()).unwrap_or_default();
    let news = if dir.is_empty() { String::new() } else { check_closed(dir.into()) };
    env.new_string(news).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}


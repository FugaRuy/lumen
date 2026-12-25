//! Settings screen: playback, downloads, music, reading, torrents, add-ons, tracking, appearance, about.
//! Rows are built here from the engine's settings; changes are saved straight away.

use crate::{AppWindow, SetRow, SetTile, SettingsState};
use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static CUR: RefCell<Value> = const { RefCell::new(Value::Null) };
    /// Open pages, innermost last ("" = the list of categories).
    static DIRECT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STACK: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Settings pages underneath one that was opened from a screen on top of them: (pages, opened directly, over another tab).
    static OUTER: RefCell<Vec<(Vec<String>, bool, bool)>> = const { RefCell::new(Vec::new()) };
}

fn at() -> String { STACK.with(|s| s.borrow().last().cloned().unwrap_or_default()) }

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
    crate::look::again(ui);
}

fn r(key: &str, kind: &str, title: &str, sub: &str) -> SetRow {
    SetRow { key: key.into(), kind: kind.into(), title: title.into(), sub: sub.into(), on: false, value: "".into(), options: ModelRc::default(), min: 0, max: 0, action: "".into(), danger: false, icon: Default::default(), tab: 4, tiles: ModelRc::default() }
}
pub fn header(t: &str) -> SetRow { r("", "header", t, "") }
pub fn switch(key: &str, title: &str, sub: &str, on: bool) -> SetRow { SetRow { on, ..r(key, "switch", title, sub) } }
fn choice(key: &str, title: &str, sub: &str, value: &str, options: &[&str]) -> SetRow {
    SetRow { value: value.into(), options: ModelRc::from(Rc::new(VecModel::from(options.iter().map(|o| SharedString::from(*o)).collect::<Vec<_>>()))), ..r(key, "choice", title, sub) }
}
pub fn choice_row(key: &str, title: &str, sub: &str, value: &str, options: &[String]) -> SetRow { let o: Vec<&str> = options.iter().map(|x| x.as_str()).collect(); choice(key, title, sub, value, &o) }
fn number(key: &str, title: &str, sub: &str, value: f64, min: i32, max: i32) -> SetRow {
    let v = if value.fract() == 0.0 { format!("{}", value as i64) } else { format!("{value}") };
    SetRow { value: v.into(), min, max, ..r(key, "number", title, sub) }
}
pub fn text(key: &str, title: &str, sub: &str, value: &str) -> SetRow { SetRow { value: value.into(), ..r(key, "text", title, sub) } }
pub fn action(key: &str, title: &str, sub: &str, button: &str, danger: bool) -> SetRow { SetRow { action: button.into(), danger, ..r(key, "action", title, sub) } }
/// A line of text.
pub fn note(text: &str) -> SetRow { r("", "note", text, "") }
/// A wide coloured button.
pub fn big(key: &str, title: &str, sub: &str) -> SetRow { r(key, "big", title, sub) }
pub fn info(title: &str, sub: &str) -> SetRow { r("", "info", title, sub) }

// Labels for the engine's values.
const QUALITY: &[(&str, &str)] = &[("2160", "4K"), ("1080", "1080p"), ("720", "720p"), ("480", "480p"), ("any", "Any")];
const SEED: &[(&str, &str)] = &[("stop", "Stop when done"), ("ratio", "Until ratio reached"), ("always", "Keep seeding")];
const MUSIC: &[(&str, &str)] = &[("m4a", "M4A (AAC)"), ("opus", "Opus"), ("mp3", "MP3"), ("flac", "FLAC (when available)")];

/// "Delete what I've watched".
const TIDY: &[(i64, &str)] = &[(0, "Never"), (1, "After a day"), (3, "After 3 days"), (7, "After a week"), (30, "After a month")];
fn hour(h: f64) -> String { format!("{:02}:00", h as i64 % 24) }

fn label<'a>(table: &'a [(&str, &'a str)], v: &str) -> &'a str { table.iter().find(|x| x.0 == v).map(|x| x.1).unwrap_or(table[0].1) }
fn labels(table: &[(&str, &str)]) -> Vec<String> { table.iter().map(|x| x.1.to_string()).collect() }
fn value_of(table: &[(&str, &str)], l: &str) -> Option<String> { table.iter().find(|x| x.1 == l).map(|x| x.0.to_string()) }

pub fn page(key: &str, icon: slint::Image, title: &str, sub: &str) -> SetRow {
    // The icon has the colour of the tab it's about.
    let tab = match key { "music" => crate::TAB_MUSIC, "youtube" => crate::TAB_YOUTUBE, "playback" | "addons" | "sources" | "subtitles" => crate::TAB_WATCH, "reading" => crate::TAB_READ, k if k.starts_with("manga") => crate::TAB_READ, _ => crate::TAB_SETTINGS };
    SetRow { icon, tab, ..r(key, "page", title, sub) }
}

/// A group of icons in a row; the last ones of a group that isn't full leave room.
fn tiles(title: &str, l: Vec<SetRow>) -> SetRow {
    let l: Vec<SetTile> = l.into_iter().map(|p| SetTile { key: p.key, title: p.title, sub: p.sub, icon: p.icon, tab: p.tab, on: p.on }).collect();
    SetRow { tiles: ModelRc::from(Rc::new(VecModel::from(l))), ..r("", "tiles", title, "") }
}

pub use page as page_row;

/// Leaves the page on screen (its subject is about to go).
pub fn leave_page() { STACK.with(|s| { s.borrow_mut().pop(); }); }

/// The settings pages: a short list of categories, each opening its own page (Advanced has its
/// own categories inside). Returns the page title and its rows.
fn build(at: &str, s: &Value, addons: &Value, track: &Value, info_v: &Value, extra: &Value, ic: &crate::Icons) -> (String, Vec<SetRow>) {
    let b = |k: &str| s[k] == true;
    let st = |k: &str| s[k].as_str().unwrap_or("").to_string();
    let n = |k: &str| s[k].as_f64().unwrap_or(0.0);
    let l = local();
    // The PC saves "1080p", this app "1080": the same choice.
    let quality = st("pref_quality").trim_end_matches('p').to_string();
    let mut v = vec![];
    let addon_list: Vec<Value> = addons.as_array().cloned().unwrap_or_default();
    let streams_from: Vec<String> = addon_list.iter().filter(|a| a["resources"].as_array().is_some_and(|r| r.iter().any(|y| y == "stream"))).filter_map(|a| a["name"].as_str().map(String::from)).collect();
    if at.starts_with("manga-") { let t = crate::manga::rows(at, extra, ic, &mut v); return (t, v); }
    let title = match at {
        "" => {
            // Rows of three, by what they're for, each with what it's set to now. The colour says which tab it's about.
            let on = |k: &str| if b(k) { "on" } else { "off" };
            let langs = st("sub_langs").split(',').map(|l| l.trim().trim_end_matches(".*").to_uppercase()).filter(|l| !l.is_empty()).fold(Vec::<String>::new(), |mut v, l| { if !v.contains(&l) { v.push(l); } v }).join(", ");
            let kept = engine().map(|e| e.app.db.storage_bytes()).unwrap_or(0);
            let sites = engine().and_then(|e| e.app.db.conn().query_row("SELECT (SELECT COUNT(*) FROM msources) + (SELECT COUNT(*) FROM xapks)", [], |r| r.get::<_, i64>(0)).ok()).unwrap_or(0);
            let connected: Vec<String> = track.as_array().into_iter().flatten().filter(|t| t["connected"] == true).filter_map(|t| t["name"].as_str().map(String::from)).collect();
            let alerts: Vec<&str> = [("notify_shows", "shows"), ("notify_podcasts", "podcasts"), ("notify_videos", "videos"), ("notify_chapters", "manga")].iter().filter(|k| b(k.0)).map(|k| k.1).collect();
            let alerts = alerts.join(", ");
            if let Some(u) = crate::welcome::newer() { v.push(SetRow { icon: ic.get_new_releases_fill(), ..r("page:update", "big", "A new Lumen is ready", &u) }); }
            v.push(SetRow { icon: ic.get_add(), ..r("connect", "big", "Add a source", "Paste any link: add-ons, manga stores, book catalogs, sites, feeds") });
            if let Some(e) = engine() { v.push(page("tester", ic.get_monitor_heart_fill(), "My sources", &crate::tester::short(&e.app))); }
            v.push(tiles("Movies and shows", vec![
                page("playback", ic.get_play_arrow_fill(), "Playback", &format!("Autoplay {}, loads {} ahead", on("autoplay_next"), l["ahead"].as_str().unwrap_or(crate::player::AHEAD[1].0).replace("minutes", "min").replace("minute", "min"))),
                page("sources", ic.get_hd_fill(), "Quality", &format!("{}, dual audio {}", label(QUALITY, &quality), on("prefer_dual"))),
                page("subtitles", ic.get_subtitles_fill(), "Subtitles", &format!("{}, online search {}", if langs.is_empty() { "EN" } else { &langs }, on("auto_subs"))),
            ]));
            v.push(tiles("YouTube, music, manga", vec![
                page("youtube", ic.get_smart_display_fill(), "YouTube", if b("sponsorblock") { "Skips sponsors" } else { "Plays sponsors too" }),
                page("music", ic.get_music_note_fill(), "Music", &format!("Downloads as {}", label(MUSIC, &st("music_format")).split(' ').next().unwrap_or(""))),
                page("reading", ic.get_menu_book_fill(), "Manga", &match sites { 0 => "No sources added yet".to_string(), 1 => "1 source".to_string(), n => format!("{n} sources") }),
            ]));
            v.push(tiles("Sources and accounts", vec![
                page("addons", ic.get_extension_fill(), "Add-ons", &if streams_from.is_empty() { "None yet".to_string() } else { streams_from.join(", ") }),
                page("own", ic.get_folder_fill(), "My files", "Add videos, songs and books"),
                page("accounts", ic.get_sync_fill(), "Accounts", &if connected.is_empty() { "Trakt, AniList, MyAnimeList".to_string() } else { format!("{} connected", connected.join(", ")) }),
            ]));
            v.push(tiles("Downloads and storage", vec![
                page("downloads", ic.get_download_fill(), "Downloads", &format!("{} at once, {}", n("concurrency") as i64, if b("wifi_only") { "only on Wi-Fi" } else { "also on mobile data" })),
                page("storage", ic.get_storage_fill(), "Storage", &if kept == 0 { "Nothing downloaded".to_string() } else { format!("{} used by Lumen", crate::downloads::size(kept)) }),
                page("backup", ic.get_cloud_upload_fill(), "Backup", &if crate::space::inside() { "In the normal Lumen".to_string() } else { l["last_backup"].as_i64().map(|t| format!("Last: {}", crate::backup::date(t))).unwrap_or("No backup yet".into()) }),
            ]));
            v.push(tiles("App", vec![
                page("look", ic.get_palette_fill(), "Colours", match (l["colours"] == "one", l["oled"] == true) { (false, false) => "One per tab", (false, true) => "One per tab, pure black", (true, false) => "Orange everywhere", (true, true) => "Orange, pure black" }),
                page("notify", ic.get_notifications_fill(), "Notifications", &if !crate::jvm::notify_allowed() { "Off in Android's settings".to_string() } else if alerts.is_empty() { "All off".to_string() } else { format!("{}{}", alerts[..1].to_uppercase(), &alerts[1..]) }),
                page("advanced", ic.get_tune_fill(), "Advanced", "Torrents, speed limits, yt-dlp"),
            ]));
            crate::space::row(ic, &mut v);
            v.push(r("about", "foot", &format!("About Lumen {}", info_v["version"].as_str().unwrap_or("")), ""));
            "Settings"
        }
        "playback" => {
            v.push(switch("autoplay_next", "Play the next episode", "Starts the next one when an episode ends", b("autoplay_next")));
            v.push(number("watched_at", "Counts as watched at", "Percent of a video you've seen. You can also hold your finger on an episode to mark it.", n("watched_at"), 50, 98));
            let ahead: Vec<&str> = crate::player::AHEAD.iter().map(|d| d.0).collect();
            v.push(choice("skip_parts", "Skip intros and endings", "Of series and anime, when others have noted where they are", crate::player::SKIP.iter().find(|x| Some(x.0) == l["skip_parts"].as_str()).unwrap_or(&crate::player::SKIP[0]).1, &crate::player::SKIP.map(|x| x.1)));
            v.push(choice("ahead", "Load movies and shows ahead", "Only this much is fetched past where you are, and what you've watched stays on the phone. More helps on a shaky connection, less saves data.", l["ahead"].as_str().unwrap_or(ahead[1]), &ahead));
            v.push(switch("cache_on_play", "Keep links you play", "Videos and podcasts from other sites are saved while they play, for offline next time. Not YouTube, movies or shows: those only with the download button.", b("cache_on_play")));
            let names: Vec<&str> = crate::player::DECODING.iter().map(|d| d.1).collect();
            v.push(choice("decoding", "Video decoding", "If videos stutter or the phone gets hot, try Direct: less work for the phone. No picture? Go back to Standard.", l["decoding"].as_str().unwrap_or(names[0]), &names));
            "Playback"
        }
        "sources" => {
            v.push(header("Picking a stream"));
            let opts = labels(QUALITY);
            v.push(choice("pref_quality", "Preferred quality", "What Play picks first, and the best match in the sources list", label(QUALITY, &quality), &opts.iter().map(String::as_str).collect::<Vec<_>>()));
            v.push(number("max_size_gb", "Largest file", "In GB — bigger ones are ranked last (0 = no limit)", n("max_size_gb"), 0, 200));
            v.push(switch("prefer_dual", "Prefer dual audio", "Ranks streams with two languages higher", b("prefer_dual")));
            v.push(switch("prefer_dub", "Prefer dubbed anime", "", b("prefer_dub")));
            "Quality"
        }
        "addons" => {
            v.push(header("Add a source"));
            if !addon_list.iter().any(|a| a["url"].as_str().is_some_and(|u| u.contains("torrentio"))) {
                v.push(action("add-torrentio", "Torrentio", "Torrents for movies, shows and anime — one tap", "Add", false));
            }
            v.push(action("addon-paste", "Paste a link", "Copy an add-on's link (manifest.json or stremio://) in your browser, then tap here", "Paste", false));
            v.push(text("addon-url", "Type a link", "The add-on's manifest.json link", ""));
            v.push(header("Your add-ons"));
            if !addon_list.is_empty() { v.push(action("test-addons", "Do they work?", "Tests each one and says how fast it is, or why it doesn't work", "Test", false)); }
            if addon_list.is_empty() { v.push(info("None yet", "")); }
            for a in &addon_list {
                let res: Vec<String> = a["resources"].as_array().into_iter().flatten().filter_map(|r| r.as_str()).map(|r| match r { "stream" => "sources", "catalog" => "browse", "meta" => "details", "subtitles" => "subtitles", x => x }.to_string()).collect();
                let sub = if res.is_empty() { String::new() } else { format!("Gives {}", res.join(", ")) };
                v.push(action(&format!("addon-remove:{}", a["id"]), a["name"].as_str().unwrap_or("Add-on"), &sub, "Remove", true));
            }
            "Add-ons"
        }
        "subtitles" => {
            v.push(text("sub_langs", "Languages", "In order, e.g. en,de", &st("sub_langs")));
            v.push(switch("auto_subs", "Find subtitles online", "Searches OpenSubtitles when a video has none in your language", b("auto_subs")));
            v.push(switch("subtitles", "Save subtitles with downloads", "Keeps them next to downloaded videos", b("subtitles")));
            if let Some(e) = engine() {
                let mb = lumen::ears::size() / 1_000_000;
                v.push(header("None at all?"));
                v.push(info("The phone can write them", &format!("In English, by listening, whatever language it is. In the player: subtitles → Write English subtitles. The first time it gets {mb} MB; after that it works without internet.")));
                if lumen::ears::ready(&e.app) { v.push(action("ears-delete", "What it needs to listen", &format!("{mb} MB. Subtitles it wrote stay."), "Delete", true)); }
            }
            "Subtitles"
        }
        "downloads" => {
            let presets = s["presets"].as_array().cloned().unwrap_or_default();
            let names: Vec<String> = presets.iter().map(|p| p["name"].as_str().unwrap_or("").to_string()).collect();
            let cur = presets.iter().find(|p| p["id"].as_str() == Some(&st("default_preset"))).and_then(|p| p["name"].as_str()).unwrap_or("");
            v.push(choice("default_preset", "Video quality", "For YouTube and other sites", cur, &names.iter().map(String::as_str).collect::<Vec<_>>()));
            v.push(switch("wifi_only", "Only on Wi-Fi", "Downloads wait while you're on mobile data. Watching and listening still work.", b("wifi_only")));
            v.push(number("concurrency", "Downloads at once", "", n("concurrency"), 1, 8));
            v.push(header("Movies and shows"));
            v.push(switch("night_only", "Only at night", &if b("night_only") { format!("From {} until {}, on Wi-Fi, also when Lumen is closed. Leave the phone on its charger. Songs, books and chapters don't wait.", hour(n("night_from")), hour(n("night_to"))) } else { "Big downloads wait for the night and for Wi-Fi".to_string() }, b("night_only")));
            if b("night_only") {
                let hours: Vec<String> = (0..24).map(|h| hour(h as f64)).collect();
                v.push(choice_row("night_from", "From", "", &hour(n("night_from")), &hours));
                v.push(choice_row("night_to", "Until", "", &hour(n("night_to")), &hours));
            }
            v.push(header("Make room by itself"));
            let days = n("delete_watched_days") as i64;
            let names: Vec<&str> = TIDY.iter().map(|d| d.1).collect();
            v.push(choice("delete_watched_days", "Delete what I've watched", "Downloaded videos and podcasts. What you haven't finished and your own files always stay.", TIDY.iter().find(|d| d.0 == days).map(|d| d.1).unwrap_or(names[0]), &names));
            if let Some(t) = engine().and_then(|e| e.app.db.kv("tidied")).and_then(|t| serde_json::from_str::<Value>(&t).ok()) { v.push(info("Last time", &format!("{}: {} deleted, {} freed", crate::backup::date(t["at"].as_i64().unwrap_or(0)), if t["n"] == 1 { "1 video".to_string() } else { format!("{} videos", t["n"]) }, crate::downloads::size(t["bytes"].as_u64().unwrap_or(0))))); }
            "Downloads"
        }
        "youtube" => {
            v.push(switch("sponsorblock", "Skip sponsors (SponsorBlock)", "Jumps over sponsors, self-promotion and subscribe reminders, and cuts them from downloads", b("sponsorblock")));
            v.push(switch("calm_titles", "Calmer titles and pictures", "Without shouting and bait: from viewers (DeArrow, dearrow.ajay.app). The video's own title is under …more", b("calm_titles")));
            v.push(switch("show_dislikes", "Dislikes", "About how many: an estimate by Return YouTube Dislike (returnyoutubedislike.com)", b("show_dislikes")));
            v.push(switch("autoplay_next", "Autoplay", "Plays the next video when one ends", b("autoplay_next")));
            v.push(action("yt-test", "Videos or songs start slowly?", "Tries every way to play one and shows how long each takes", "Test", false));
            "YouTube"
        }
        "music" => {
            let opts = labels(MUSIC);
            v.push(choice("music_format", "Song format", "For downloaded songs", label(MUSIC, &st("music_format")), &opts.iter().map(String::as_str).collect::<Vec<_>>()));
            "Music"
        }
        "reading" => {
            v.push(page("manga-sources", ic.get_public(), "Manga sources", "Add, switch off or remove sites"));
            v.push(page("manga-cats", ic.get_label(), "Manga categories", "Order your library"));
            v.push(action("manga-mihon", "Mihon backup", "Brings your library, categories and what you've read (.tachibk)", "Choose", false));
            v.push(header("New chapters"));
            v.push(number("manga_update_hours", "Check manga for new chapters", "Every this many hours (0 = only when you ask)", n("manga_update_hours"), 0, 168));
            v.push(switch("manga_auto_dl", "Download new chapters", "Of manga in your library", b("manga_auto_dl")));
            v.push(number("manga_ahead", "Download ahead while reading", "Chapters (0 = off)", n("manga_ahead"), 0, 20));
            v.push(switch("manga_skip_completed", "Skip finished series when checking", "", b("manga_skip_completed")));
            if let Some(e) = engine() {
                let mb = lumen::eyes::size() / 1_000_000;
                v.push(header("Japanese pages in English"));
                v.push(info("English, at the bottom of the reader", &format!("The phone reads the speech bubbles and writes English in them. It gets {mb} MB for that, once. With Baberu OCR, ascon-bubble and LFM2 by Liquid AI.")));
                if lumen::eyes::ready(&e.app) { v.push(action("eyes-delete", "What it needs to translate", &format!("{mb} MB, and the pages it translated"), "Delete", true)); }
            }
            "Manga"
        }
        "accounts" => {
            v.push(header("YouTube"));
            let yt = engine().map(|e| lumen::ytaccount::list(&e.app)).unwrap_or_default();
            let names: Vec<&str> = yt["accounts"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
            v.push(action("yt-account", "YouTube and Music", &if names.is_empty() { "Not signed in".to_string() } else { format!("Signed in: {}", names.join(", ")) }, if names.is_empty() { "Sign in" } else { "Manage" }, false));
            for t in track.as_array().into_iter().flatten() {
                let id = t["id"].as_str().unwrap_or("");
                let name = t["name"].as_str().unwrap_or(id);
                v.push(header(name));
                if t["connected"] == true {
                    let user = t["user"].as_str().unwrap_or("");
                    v.push(action(&format!("track-off:{id}"), name, &format!("Connected{}", if user.is_empty() { String::new() } else { format!(" as {user}") }), "Disconnect", false));
                } else if t["has_keys"] == true {
                    let err = t["error"].as_str().unwrap_or("");
                    v.push(action(&format!("track-on:{id}"), name, if err.is_empty() { "Not connected" } else { err }, "Connect", false));
                } else {
                    v.push(text(&format!("track-key:{id}"), "App key", &format!("Your own {name} app's client ID (redirect: {})", t["redirect"].as_str().unwrap_or("")), ""));
                }
                if t["has_keys"] == true && t["has_secret"] != true && id != "anilist" {
                    v.push(text(&format!("track-secret:{id}"), "Client secret", "", ""));
                }
            }
            if track.as_array().is_some_and(|a| a.iter().any(|t| t["connected"] == true)) {
                v.push(header(""));
                v.push(action("track-sync", "Sync now", "Sends what you've watched and read", "Sync", false));
            }
            "Accounts"
        }
        "own" => { crate::own::rows(&mut v); "My files" }
        "notify" => { crate::news::rows(s, number("check_hours", "How often", "Every this many hours. Manga has its own under Settings → Manga.", n("check_hours"), 1, 168), ic, &mut v); "Notifications" }
        "news" => { crate::news::list(ic, &mut v); "What's new" }
        "update" => { crate::welcome::update_rows(&mut v); "New version" }
        "private" => { crate::space::rows(&mut v); "Private space" }
        "backup" if crate::space::inside() => { v.push(info("This space goes along by itself", "In the backup you make in the normal Lumen, locked with your code. Files you downloaded don't.")); "Backup" }
        "backup" => {
            v.push(action("backup-now", "Back up now", &format!("Saved in Downloads → Lumen on this phone{}", l["last_backup"].as_i64().map(|t| format!(". Last one: {}", crate::backup::date(t))).unwrap_or_default()), "Back up", false));
            v.push(switch("auto_backup", "Every day by itself", "Replaces the last automatic one", l["auto_backup"] != false));
            v.push(action("backup-restore", "Restore a backup", "Choose the backup file", "Choose", false));
            if let Some(e) = engine() {
                let n = lumen::backup::missing(&e.app).len();
                if n > 0 { v.push(action("backup-redownload", "Download everything again", &format!("{n} {} in your backup, but not on this phone", if n == 1 { "file was" } else { "files were" }), "Download", false)); }
                if lumen::backup::can_undo(&e.app) { v.push(action("backup-undo", "Undo the last restore", "Goes back to the library from before it", "Undo", false)); }
            }
            v.push(header("What's in it"));
            v.push(info("Library, progress, history, playlists, sources and settings", "Not your downloaded files. You sign in to Trakt, AniList and MyAnimeList again on a new phone."));
            v.push(info("Keep the file to yourself", "It shows what you watch and read, and add-on links can hold private keys."));
            "Backup"
        }
        "look" => {
            v.push(header("Colours"));
            v.push(switch("tab_colours", "A colour for each tab", "Violet for music, red for YouTube, gold for films, green for reading, blue for settings. Off: Lumen's orange everywhere.", l["colours"] != "one"));
            v.push(switch("cover_colours", "Colours from covers", "A song, album, film or book gives its page the colours of its picture", l["cover_colours"] != false));
            v.push(header("Background"));
            v.push(switch("oled", "Pure black", "Black background — saves battery on OLED screens", l["oled"] == true));
            "Colours"
        }
        "advanced" => {
            v.push(tiles("", vec![
                page("torrents", ic.get_swap_horiz_fill(), "Torrents", if b("killswitch") { "Only with a VPN" } else { "Work without a VPN" }),
                page("network", ic.get_speed_fill(), "Speed limits", &if n("dl_limit_kb") > 0.0 { format!("{} KB/s down", n("dl_limit_kb") as i64) } else { "No limit".to_string() }),
                page("tools", ic.get_update_fill(), "yt-dlp", &info_v["tools"]["ytdlp"].as_str().map(|x| format!("Version {x}")).unwrap_or_else(|| "Update it here".into())),
            ]));
            v.push(header("Privacy"));
            v.push(switch("remember_searches", "Remember my searches", "Shows what you searched for before. Off: the list is thrown away.", crate::past::on()));
            "Advanced"
        }
        "torrents" => {
            let vpn = extra;
            let on = b("killswitch");
            v.push(header("VPN protection"));
            v.push(switch("killswitch", "Only with a VPN", "Torrents stop the moment your VPN drops, so other people in a torrent never see your own address", on));
            v.push(match (on, vpn["vpn_ip"].as_str(), vpn["engine"] == true) {
                (false, _, _) => info("Not protected", "People in the same torrent can see your internet address"),
                (true, Some(_), true) => info("Protected", "Torrents only go through your VPN"),
                (true, Some(_), false) => info("Torrents are off", vpn["engine_error"].as_str().unwrap_or("Starting on your VPN…")),
                (true, None, _) => info("Waiting for your VPN", "Connect it in its own app. Torrents go on by themselves."),
            });
            v.push(action("vpn-check", "Check it", "Asks a website which address it sees", "Check", false));
            v.push(header("Downloading"));
            let opts = labels(SEED);
            v.push(choice("seed_mode", "After downloading", "Share back, or stop when it's done", label(SEED, &st("seed_mode")), &opts.iter().map(String::as_str).collect::<Vec<_>>()));
            if st("seed_mode") == "ratio" { v.push(number("seed_ratio", "Seed until ratio", "", n("seed_ratio"), 0, 10)); }
            v.push(switch("block_risky", "Skip risky files", "Never downloads programs and scripts from torrents", b("block_risky")));
            "Torrents"
        }
        "network" => {
            v.push(header("Torrents"));
            v.push(number("dl_limit_kb", "Download limit", "KB/s (0 = no limit)", n("dl_limit_kb"), 0, 1_000_000));
            v.push(number("ul_limit_kb", "Upload limit", "KB/s (0 = no limit)", n("ul_limit_kb"), 0, 1_000_000));
            v.push(header("Websites"));
            v.push(text("rate_limit", "Download limit", "e.g. 2M for 2 MB/s — empty for no limit", &st("rate_limit")));
            "Speed limits"
        }
        "tools" => {
            let tools = &info_v["tools"];
            v.push(info("yt-dlp", tools["ytdlp"].as_str().unwrap_or("?")));
            v.push(info("ffmpeg", tools["ffmpeg"].as_str().unwrap_or("?").split_whitespace().next().unwrap_or("?")));
            v.push(action("ytdlp-update", "Update yt-dlp", "Gets the newest version (fixes sites that stopped working)", "Update", false));
            "yt-dlp"
        }
        "about" => {
            let build = crate::jvm::app_version();
            v.push(r("", "logo", &format!("Lumen {}", info_v["version"].as_str().unwrap_or("")), &if build.is_empty() { String::new() } else { format!("Build {build}") }));
            v.push(action("report", "Something wrong?", "Makes a picture of the screen and a note with what went wrong, to send to whoever fixes it", "Report", false));
            v.push(switch("shake", "Shake to report", "Shake the phone and the same opens, from any screen", l["shake"] != false));
            if let Some(p) = problem() { v.push(action("problem-copy", "Last problem", p.lines().last().unwrap_or(""), "Copy", false)); }
            v.push(action("github", "Lumen on GitHub", "Updates and source code", "", false));
            v.push(header("New in this version"));
            for x in lumen::update::news() { v.push(note(&x)); }
            v.push(header("With thanks to"));
            v.push(note("AniList, AnimeThemes and Wikidata (same story), AniSkip and TheIntroDB (intros), SponsorBlock, DeArrow and Return YouTube Dislike, LRCLIB (lyrics), Wiktionary, Whisper with sherpa-onnx (subtitles), Baberu OCR, ascon-bubble and LFM2 by Liquid AI (manga in English), and Comic Neue."));
            "About"
        }
        _ => "Settings",
    };
    (title.to_string(), v)
}

pub fn wire(ui: &AppWindow) {
    let ss = ui.global::<SettingsState>();
    let w = ui.as_weak();
    ss.on_back(move || {
        let Some(ui) = w.upgrade() else { return };
        let page = STACK.with(|s| s.borrow_mut().pop().is_some());
        // Opened from another screen: Back goes there, not to the list of settings.
        if page && !(DIRECT.get() && at().is_empty()) { load(&ui); return; }
        if let Some((pages, direct, open)) = OUTER.with(|o| o.borrow_mut().pop()) {
            STACK.with(|s| *s.borrow_mut() = pages);
            DIRECT.set(direct);
            ui.global::<SettingsState>().set_open(open);
            ui.global::<crate::StoreState>().set_on_top(true);
            load(&ui);
            return;
        }
        ui.global::<SettingsState>().set_open(false);
        ui.invoke_focus_keys();
        if ui.get_tab() == crate::TAB_SETTINGS { show(&ui); } // the tab underneath showed that page too
    });
    let w = ui.as_weak();
    ss.on_set_switch(move |k, on| {
        let Some(ui) = w.upgrade() else { return };
        if crate::space::set(&k, on) { load(&ui); return; }
        if k == "oled" {
            let mut l = local(); l["oled"] = json!(on); save_local(&l);
            ui.global::<crate::Theme>().set_oled(on);
            load(&ui);
            return;
        }
        if k == "tab_colours" || k == "cover_colours" {
            let mut l = local();
            if k == "tab_colours" { l["colours"] = json!(if on { "tabs" } else { "one" }); } else { l["cover_colours"] = json!(on); }
            save_local(&l);
            crate::look::again(&ui);
            load(&ui);
            return;
        }
        if k.starts_with("manga-") { crate::manga::set_switch(&ui, &k, on); return; }
        if k.starts_with("xpref:") { crate::stores::set_pref(&ui, &k, json!(on)); return; }
        if let Some(i) = k.strip_prefix("xmany:").and_then(|i| i.parse().ok()) { crate::stores::many_set(&ui, i, on); return; }
        if k == "remember_searches" { crate::past::switch(&ui, on); load(&ui); return; }
        if k == "shake" { let mut l = local(); l["shake"] = json!(on); save_local(&l); crate::jvm::watch_shaking(on); load(&ui); return; }
        if k == "auto_backup" {
            let mut l = local(); l["auto_backup"] = json!(on); save_local(&l);
            if on { crate::backup::auto(); }
            load(&ui);
            return;
        }
        // The phone finds the VPN's adapter itself.
        if k == "killswitch" { change(&ui, move |s| { s["killswitch"] = json!(on); if on { s["vpn_adapter"] = json!(lumen::protect::AUTO); } Ok(()) }); return; }
        change(&ui, move |s| { s[k.as_str()] = json!(on); Ok(()) });
    });
    let w = ui.as_weak();
    ss.on_set_value(move |k, val| {
        let Some(ui) = w.upgrade() else { return };
        let k = k.to_string();
        if k.starts_with("xpref:") { crate::stores::set_pref(&ui, &k, json!(val.as_str())); return; }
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
        if k == "skip_parts" {
            let mut l = local(); l["skip_parts"] = json!(crate::player::SKIP.iter().find(|x| x.1 == val).unwrap_or(&crate::player::SKIP[0]).0); save_local(&l);
            reload(w.clone());
            return;
        }
        if k == "ahead" {
            let mut l = local(); l["ahead"] = json!(val); save_local(&l);
            reload(w.clone());
            return;
        }
        if k == "decoding" {
            crate::player::set_decoding(&val);
            let mut l = local(); l["decoding"] = json!(val); save_local(&l);
            reload(w.clone());
            return;
        }
        if k.starts_with("manga-") && !matches!(k.as_str(), "manga-done") { crate::manga::set_text(&ui, &k, val); return; }
        if k == "addon-url" {
            let Some(engine) = engine() else { return };
            ui.global::<SettingsState>().set_busy(true);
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
                "delete_watched_days" => s[k.as_str()] = json!(TIDY.iter().find(|d| d.1 == val).map(|d| d.0).unwrap_or(0)),
                "night_from" | "night_to" => s[k.as_str()] = json!(val.split(':').next().and_then(|h| h.parse::<u32>().ok()).unwrap_or(0)),
                "watched_at" => s[k.as_str()] = json!(val.trim_end_matches('%').trim().parse::<u32>().map_err(|_| "Type a number".to_string())?.clamp(50, 98)),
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
        if !k.starts_with("page:") && (crate::space::act(&ui, &k) || crate::translate::act(&ui, &k) || crate::stores::act(&ui, &k)) { return; }
        if k.starts_with("page:") {
            let p = k.trim_start_matches("page:").to_string();
            if p == "storage" { crate::storage::open(&ui); return; }
            if p == "tester" { crate::tester::open(&ui); return; }
            if p.starts_with("news-open:") { crate::news::act(&ui, &p); return; }
            STACK.with(|s| s.borrow_mut().push(p));
            load(&ui);
            return;
        }
        match k.as_str() {
            "test-addons" => { crate::tester::open(&ui); }
            "addon-paste" => {
                let Some(link) = crate::jvm::clipboard().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()) else { crate::toast(w, "The clipboard is empty — copy the add-on's link first".into()); return };
                let link = link.split_whitespace().find(|x| x.starts_with("http") || x.starts_with("stremio://")).unwrap_or(&link).to_string();
                ui.global::<SettingsState>().set_busy(true);
                crate::rt().spawn(async move {
                    match engine.call("POST", "/api/addons", Some(json!({ "url": link }))).await {
                        Ok(m) => crate::toast(w.clone(), format!("Added {}", m["name"].as_str().unwrap_or("the add-on"))),
                        Err(e) => crate::toast(w.clone(), format!("Couldn't add it: {e}")),
                    }
                    reload(w);
                });
            }
            "add-torrentio" => {
                ui.global::<SettingsState>().set_busy(true);
                crate::rt().spawn(async move {
                    match engine.call("POST", "/api/addons", Some(json!({ "url": crate::discover::TORRENTIO }))).await {
                        Ok(_) => crate::toast(w.clone(), "Added Torrentio — movies and episodes now list their torrents".into()),
                        Err(e) => crate::toast(w.clone(), format!("Couldn't add it: {e}")),
                    }
                    reload(w);
                });
            }
            "vpn-check" => {
                ui.global::<SettingsState>().set_busy(true);
                crate::rt().spawn(async move {
                    let r = engine.call("GET", "/api/net/ip", None).await;
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = w.upgrade() else { return };
                        ui.global::<SettingsState>().set_busy(false);
                        let Ok(r) = r else { crate::toast(ui.as_weak(), "Couldn't check: is there internet?".into()); return };
                        let ip = r["torrent_ip"].as_str().unwrap_or("");
                        let land = r["vpn"]["country"].as_str().or(r["default"]["country"].as_str()).map(|c| format!(" ({c})")).unwrap_or_default();
                        let (t, b) = match r["verdict"].as_str().unwrap_or("") {
                            "protected" => ("You're protected", format!("Torrents show {ip}{land}, which isn't your own address.")),
                            "leak" => ("Your own address is showing", format!("Torrents would show {ip}, the same address as without the VPN. Reconnect the VPN, or check that Lumen is allowed to use it.")),
                            "vpn_down" => ("No VPN connected", "Torrents are waiting until you connect it.".into()),
                            "unverified" => ("The VPN is in use", format!("Torrents show {ip}{land}. Lumen hasn't seen your own address yet, so it can't compare. Turn the VPN off for a minute, on again, and check once more.")),
                            "unprotected" if !ip.is_empty() => ("Not protected", format!("Others in a torrent see {ip}{land}. Turn on “Only with a VPN” to hide it.")),
                            _ => ("Couldn't check", "The website didn't answer. Try again.".into()),
                        };
                        crate::backup::ask(&ui, "vpn-ok", t, &b, "OK");
                        load(&ui);
                    });
                });
            }
            "problem-copy" => { if let Some(p) = problem() { crate::jvm::set_clipboard(&p); crate::toast(w, "Copied. Paste it in the chat with Claude.".into()); } }
            "yt-account" => crate::account::manage(&ui),
            "yt-test" => {
                ui.global::<SettingsState>().set_busy(true);
                crate::rt().spawn(async move {
                    let r = engine.call("GET", "/api/yt/test", None).await;
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = w.upgrade() else { return };
                        ui.global::<SettingsState>().set_busy(false);
                        let text = match r {
                            Ok(v) => v.as_array().into_iter().flatten().map(|x| format!("{}: {} ({:.1} s)", x["name"].as_str().unwrap_or(""), x["result"].as_str().unwrap_or(""), x["secs"].as_f64().unwrap_or(0.0))).collect::<Vec<_>>().join("\n"),
                            Err(e) => format!("Couldn't test: {e}"),
                        };
                        crate::backup::ask(&ui, "vpn-ok", "How YouTube answers", &format!("{text}\n\nA screenshot of this helps to find out what's slow."), "OK");
                    });
                });
            }
            "report" => crate::report::open(&ui),
            "update-get" => crate::welcome::get_update(&ui),
            "own-allow" => crate::jvm::app_settings(),
            _ if k.starts_with("manga-") => crate::manga::act(&ui, &k),
            _ if k.starts_with("news-") || k.starts_with("notify-") => crate::news::act(&ui, &k),
            _ if k.starts_with("own-") => crate::own::act(&ui, &k),
            "ears-delete" => { lumen::ears::delete(&engine.app); load(&ui); }
            "backup-now" => crate::backup::now(&ui),
            "backup-restore" => crate::backup::choose(),
            "restore-yes" => crate::backup::restore(&ui),
            "backup-undo" => crate::backup::ask(&ui, "undo-yes", "Undo the last restore?", "Your library goes back to how it was before you restored a backup. Lumen restarts.", "Undo"),
            "undo-yes" => crate::backup::undo(&ui),
            "backup-redownload" => crate::backup::redownload(&ui),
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
                crate::rt().spawn(async move { crate::undo::call(w, "DELETE", &format!("/api/addons/{id}"), None, |_| "Add-on removed".into(), |ui| reload(ui.as_weak())).await; });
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

pub fn reload(w: slint::Weak<AppWindow>) {
    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { load(&ui); } });
}

/// Called every second or so: keeps the VPN status on the Torrents page true while it's open.
pub fn refresh_vpn(ui: &AppWindow) {
    thread_local!(static LAST: RefCell<String> = const { RefCell::new(String::new()) });
    if !ui.global::<SettingsState>().get_open() || at() != "torrents" { return; }
    let Some(e) = engine() else { return };
    let chosen = e.app.settings().vpn_adapter;
    let now = format!("{} {} {}", e.app.torrents.blocked.load(std::sync::atomic::Ordering::Relaxed), lumen::torrent::current(&e.app).is_some(), lumen::protect::adapter_name(&chosen));
    if LAST.with(|l| l.replace(now.clone()) != now) { load(ui); }
}

/// What went wrong last (lib.rs writes it down).
fn problem() -> Option<String> { engine().and_then(|e| std::fs::read_to_string(e.app.data.join("last-problem.txt")).ok()).filter(|p| !p.trim().is_empty()) }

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
        crate::news::schedule();
        reload(w);
    });
}

/// The Settings tab, at its start.
pub fn show(ui: &AppWindow) {
    STACK.with(|s| s.borrow_mut().clear());
    OUTER.with(|o| o.borrow_mut().clear());
    DIRECT.set(false);
    load(ui);
}

/// One page further in.
pub fn push_page(ui: &AppWindow, p: &str) { STACK.with(|s| s.borrow_mut().push(p.to_string())); load(ui); }

/// Opens one page straight away (from another screen); Back returns there.
pub fn open_page(ui: &AppWindow, p: &str) {
    let ss = ui.global::<SettingsState>();
    // From a page that itself came from the settings (a store): those are there again afterwards.
    if ss.get_open() || ui.get_tab() == crate::TAB_SETTINGS { let now = (STACK.with(|s| s.borrow().clone()), DIRECT.get(), ss.get_open()); if !now.0.is_empty() { OUTER.with(|o| o.borrow_mut().push(now)); } }
    STACK.with(|s| *s.borrow_mut() = vec![p.to_string()]);
    DIRECT.set(true);
    // (never the page from before in the meantime)
    if !ss.get_open() { ss.set_title("".into()); ss.set_rows(ModelRc::default()); }
    ss.set_open(true);
    load(ui);
}

fn load(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let w = ui.as_weak();
    let here = at();
    crate::rt().spawn(async move {
        let s = engine.call("GET", "/api/settings", None).await.unwrap_or(Value::Null);
        let addons = engine.call("GET", "/api/addons", None).await.unwrap_or(Value::Null);
        let track = engine.call("GET", "/api/track", None).await.map(|t| t["services"].clone()).unwrap_or(Value::Null);
        // (this one waits for yt-dlp to say its version, a few seconds the first time)
        let info_v = if ["", "advanced", "tools", "about"].contains(&here.as_str()) { engine.call("GET", "/api/info", None).await.unwrap_or(Value::Null) } else { Value::Null };
        let extra = if here.starts_with("manga-") { crate::manga::fetch(&here).await } else if here == "torrents" { engine.call("GET", "/api/torrents/status", None).await.unwrap_or(Value::Null) } else { Value::Null };
        let engine2 = engine.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let ss = ui.global::<SettingsState>();
            ss.set_busy(false);
            if s.is_null() || at() != here { return; } // another page was opened meanwhile
            let (title, rows) = build(&here, &s, &addons, &track, &info_v, &extra, &ui.global::<crate::Icons>());
            CUR.with(|c| *c.borrow_mut() = s);
            ss.set_deep(!here.is_empty());
            ss.set_title(title.into());
            ss.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
            // Seen now; the marks stay until the list is opened again.
            if here == "news" { lumen::news::mark_seen(&engine2.app); crate::news::bell(&ui); }
        });
    });
}

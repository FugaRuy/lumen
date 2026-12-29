//! Settings screen: playback, downloads, music, reading, torrents, add-ons, tracking, appearance, about.
//! Rows are built here from the engine's settings; changes are saved straight away.

use crate::engine;
use crate::model;
use crate::{AppWindow, SetRow, SetTile, SettingsState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};

thread_local! {
    static CUR: RefCell<Value> = const { RefCell::new(Value::Null) };
    /// Open pages, innermost last ("" = the list of categories).
    static DIRECT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STACK: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Settings pages underneath one that was opened from a screen on top of them: (pages, opened directly, over another tab).
    static OUTER: RefCell<Vec<(Vec<String>, bool, bool)>> = const { RefCell::new(Vec::new()) };
}

fn at() -> String { STACK.with(|s| s.borrow().last().cloned().unwrap_or_default()) }


/// Settings this app keeps for itself (look), next to the engine's data.
fn local_path() -> Option<std::path::PathBuf> { engine().map(|e| e.app.data.join("app-settings.json")) }
/// What's in that file, kept in memory: it's asked for at every turn.
static KEPT: parking_lot::Mutex<Option<(std::path::PathBuf, Value)>> = parking_lot::const_mutex(None);
pub fn local() -> Value {
    let Some(p) = local_path() else { return json!({}) };
    let mut kept = KEPT.lock();
    if let Some((_, v)) = kept.as_ref().filter(|k| k.0 == p) { return v.clone(); }
    let at = |p: &std::path::Path| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(|v| v.is_object());
    let v = at(&p).or_else(|| at(&p.with_extension("old"))).unwrap_or(json!({}));
    *kept = Some((p, v.clone()));
    v
}
/// (first next to it: the phone may close Lumen halfway, and half a file is no file)
fn save_local(v: &Value) {
    let Some(p) = local_path() else { return };
    let (Ok(b), new) = (serde_json::to_vec_pretty(v), p.with_extension("new")) else { return };
    // (the one before it stays too: a phone that switches off right now can leave an empty file)
    if std::fs::write(&new, b).is_ok() { let _ = std::fs::rename(&p, p.with_extension("old")); let _ = std::fs::rename(&new, &p); }
    *KEPT.lock() = Some((p, v.clone()));
}
/// Changes one of them; the others stay what they are, also when two things are saved at the same moment.
pub fn keep(key: &str, v: Value) { keep_with(|l| l[key] = v) }
pub fn keep_with(f: impl FnOnce(&mut Value)) {
    static ONE: parking_lot::Mutex<()> = parking_lot::const_mutex(());
    let _one = ONE.lock();
    let was = local();
    let mut l = was.clone();
    f(&mut l);
    if l != was { save_local(&l); }
}
/// Whether the next YouTube video starts by itself. Its own switch: the one for episodes was the same one before.
/// Songs like the last one when a list of music is over.
pub fn music_goes_on() -> bool { local()["music_goes_on"] != false }
pub fn yt_autoplay() -> bool { local()["yt_autoplay"].as_bool().unwrap_or_else(|| engine_flag("autoplay_next")) }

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
    SetRow { key: key.into(), kind: kind.into(), title: title.into(), sub: sub.into(), on: false, value: "".into(), options: ModelRc::default(), action: "".into(), danger: false, icon: Default::default(), tab: 4, tiles: ModelRc::default() }
}
pub fn header(t: &str) -> SetRow { r("", "header", t, "") }
pub fn switch(key: &str, title: &str, sub: &str, on: bool) -> SetRow { SetRow { on, ..r(key, "switch", title, sub) } }
fn choice(key: &str, title: &str, sub: &str, value: &str, options: &[&str]) -> SetRow {
    SetRow { value: value.into(), options: model(options.iter().map(|o| SharedString::from(*o)).collect::<Vec<_>>()), ..r(key, "choice", title, sub) }
}
pub fn choice_row(key: &str, title: &str, sub: &str, value: &str, options: &[String]) -> SetRow { let o: Vec<&str> = options.iter().map(|x| x.as_str()).collect(); choice(key, title, sub, value, &o) }
/// "96": the number in the name of the file it was installed from.
fn lumen_number(info: &Value) -> String { match lumen::update::number() { "" => info["version"].as_str().unwrap_or("").to_string(), n => n.to_string() } }

/// The yt-dlp that's used now ("2026.12.08").
fn ytdlp_version(info: &Value) -> Option<&str> { info["tools"]["yt-dlp"].as_str().filter(|v| v.starts_with(|c: char| c.is_ascii_digit())) }

/// Amounts you choose from a list instead of typing them: what there is to choose, and how one reads.
const AMOUNTS: &[(&str, &[f64])] = &[
    ("watched_at", &[60.0, 70.0, 80.0, 90.0, 95.0]),
    ("max_size_gb", &[0.0, 2.0, 5.0, 10.0, 20.0, 40.0, 80.0]),
    ("concurrency", &[1.0, 2.0, 3.0, 4.0, 6.0, 8.0]),
    ("lines", &[0.0, 1.0, 2.0, 4.0, 8.0, 12.0, 16.0]),
    ("manga_update_hours", &[0.0, 1.0, 3.0, 6.0, 12.0, 24.0, 72.0, 168.0]),
    ("manga_ahead", &[0.0, 1.0, 2.0, 3.0, 5.0, 10.0]),
    ("check_hours", &[1.0, 3.0, 6.0, 12.0, 24.0]),
    ("seed_ratio", &[1.0, 1.5, 2.0, 3.0, 5.0, 10.0]),
    ("dl_limit_kb", &[0.0, 250.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0]),
    ("ul_limit_kb", &[0.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2000.0]),
];
fn amount_words(key: &str, x: f64) -> String {
    let hours = |h: f64| match h as i64 { 1 => "Every hour".into(), 24 => "Every day".into(), 168 => "Every week".into(), h if h % 24 == 0 => format!("Every {} days", h / 24), h => format!("Every {h} hours") };
    match key {
        "watched_at" => format!("{x}%"),
        "lines" => match x as i64 { 0 => "Automatic".into(), 1 => "1 line".into(), n => format!("{n} lines") },
        "max_size_gb" => if x <= 0.0 { "No limit".into() } else { format!("{x} GB") },
        "manga_update_hours" => if x <= 0.0 { "Only when I ask".into() } else { hours(x) },
        "check_hours" => hours(x),
        "manga_ahead" => match x as i64 { 0 => "Off".into(), 1 => "1 chapter".into(), n => format!("{n} chapters") },
        "seed_ratio" => format!("{x} times"),
        "dl_limit_kb" | "ul_limit_kb" => if x <= 0.0 { "No limit".into() } else if x >= 1000.0 { format!("{} MB/s", x / 1000.0) } else { format!("{x} KB/s") },
        _ => format!("{x}"),
    }
}
/// The list for one amount; what it's now is always in it, also when it was typed in an older Lumen.
fn amounts(key: &str, now: f64) -> Vec<f64> {
    let mut l: Vec<f64> = AMOUNTS.iter().find(|a| a.0 == key).map(|a| a.1.to_vec()).unwrap_or_default();
    if !l.contains(&now) { l.push(now); l.sort_by(f64::total_cmp); }
    l
}
fn amount(key: &str, title: &str, sub: &str, now: f64) -> SetRow {
    choice_row(key, title, sub, &amount_words(key, now), &amounts(key, now).into_iter().map(|x| amount_words(key, x)).collect::<Vec<_>>())
}
/// Speed on websites, as yt-dlp writes it.
const WEB_SPEED: &[(&str, &str)] = &[("", "No limit"), ("500K", "500 KB/s"), ("1M", "1 MB/s"), ("2M", "2 MB/s"), ("5M", "5 MB/s"), ("10M", "10 MB/s")];
/// Languages for subtitles.
const LANGS: &[&str] = &["en", "nl", "de", "fr", "es", "it", "pt", "pl", "sv", "da", "no", "fi", "cs", "hu", "ro", "el", "tr", "ru", "uk", "ar", "he", "hi", "id", "vi", "th", "ja", "ko", "zh"];
/// "en.*,en,nl.*,nl" → ["en", "nl"]
fn languages(s: &str) -> Vec<String> { let mut v: Vec<String> = vec![]; for l in s.split(',') { let l = l.trim().trim_end_matches(".*").to_lowercase(); if !l.is_empty() && !v.contains(&l) { v.push(l); } } v }
fn languages_line(l: &[String]) -> String { l.iter().map(|x| format!("{x}.*,{x}")).collect::<Vec<_>>().join(",") }

pub fn text(key: &str, title: &str, sub: &str, value: &str) -> SetRow { SetRow { value: value.into(), ..r(key, "text", title, sub) } }
pub fn action(key: &str, title: &str, sub: &str, button: &str, danger: bool) -> SetRow { SetRow { action: button.into(), danger, ..r(key, "action", title, sub) } }
/// A line of text.
pub fn note(text: &str) -> SetRow { r("", "note", text, "") }
/// A wide coloured button.
pub fn big(key: &str, title: &str, sub: &str) -> SetRow { r(key, "big", title, sub) }
/// Nothing on this page yet: a round picture with words under it.
pub fn empty(icon: slint::Image, title: &str, sub: &str) -> SetRow { SetRow { icon, ..r("", "empty", title, sub) } }
pub fn info(title: &str, sub: &str) -> SetRow { r("", "info", title, sub) }

// Labels for the engine's values.
const QUALITY: &[(&str, &str)] = &[("2160", "4K"), ("1440", "1440p"), ("1080", "1080p"), ("720", "720p"), ("480", "480p"), ("any", "Any")];
const SEED: &[(&str, &str)] = &[("stop", "Stop"), ("ratio", "Share back, then stop"), ("always", "Keep sharing")];
/// The most on mobile data.
const MOBILE: &[(&str, &str)] = &[("", "The same"), ("720p", "720p"), ("480p", "480p"), ("360p", "360p")];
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
    SetRow { tiles: model(l), ..r("", "tiles", title, "") }
}

pub use page as page_row;

/// Leaves the page on screen (its subject is about to go).
pub fn leave_page() { STACK.with(|s| { s.borrow_mut().pop(); }); }

// ---------------------------------------------------------------- finding a setting

thread_local! {
    /// Every page with its rows, for the search. Filled when that opens, and again after a change.
    static ALL: RefCell<Vec<(String, Vec<SetRow>)>> = const { RefCell::new(Vec::new()) };
    static WORDS: RefCell<String> = const { RefCell::new(String::new()) };
}
/// Other words for a setting than the ones it has on its page.
const ALSO: &[(&str, &str)] = &[
    ("oled", "dark mode night theme amoled"), ("tab_colours", "theme colors"), ("cover_colours", "theme colors"), ("size", "font letters bigger smaller zoom"),
    ("wifi_only", "4g 5g cellular roaming"), ("mobile_quality", "4g 5g cellular resolution data saver"), ("pref_quality", "resolution hd 4k uhd"), ("dl_limit_kb", "bandwidth"), ("rate_limit", "bandwidth"),
    ("casting", "chromecast airplay tv screen mirror"), ("output_button", "bluetooth"), ("music_app", "other app player default replace open"), ("small_window", "picture in picture pip popup background"), ("yt_small", "picture in picture pip mini player background"),
    ("sponsorblock", "ads advertisements"), ("yt-account", "login log in sign in google password"), ("skip_parts", "opening outro credits recap"), ("black_bars", "zoom fill crop letterbox"),
    ("sub_lang_1", "subtitles captions cc"), ("sub_lang_2", "subtitles captions cc"), ("auto_subs", "captions cc opensubtitles"), ("subtitles", "captions cc"), ("decoding", "hardware lag stutter battery hot"), ("ahead", "buffer cache"), ("cache_on_play", "cache offline"),
    ("watched_at", "seen finished"), ("concurrency", "parallel simultaneous"), ("lines", "faster speed slow connections threads segments download manager idm multi buffering"), ("night_only", "schedule time charger"), ("delete_watched_days", "clean storage space free"), ("streamed_days", "clean storage space free torrent cache streamed"), ("spare_battery", "power charger energy"), ("delete_read_days", "clean storage space free manga"),
    ("killswitch", "kill switch ip address hide"), ("seed_mode", "seed seeding upload ratio"), ("ul_limit_kb", "seed upload"), ("music_format", "mp3 flac opus audio quality"), ("music_goes_on", "autoplay radio similar"),
    ("yt_autoplay", "next video"), ("calm_titles", "clickbait thumbnails"), ("remember_searches", "history"), ("backup-now", "export save"), ("backup-restore", "import"), ("manga-mihon", "tachiyomi import"), ("podcasts-out", "export"),
    ("notify_closed", "background"), ("notify_done", "ready complete message background"), ("page:track-trakt", "scrobble history"), ("page:track-anilist", "scrobble anime list"), ("page:track-mal", "scrobble anime list"),
    ("connect", "repository extension store link url manga site feed rss"), ("space-open", "hidden secret code lock vault"), ("addons", "stremio plugins extensions"), ("reading", "books mihon extensions"), ("own", "folder import local usb"), ("storage", "space memory free clear cache"), ("tools", "update downloader"), ("backup", "export import"), ("about", "version number licence"), ("tester", "test broken doesn't work"),
];
/// What fits the words you typed, each under the name of its page. They work right there.
fn find(ic: &crate::Icons) -> Vec<SetRow> {
    let words: Vec<String> = WORDS.with_borrow(|w| w.to_lowercase().split_whitespace().map(String::from).collect());
    if words.is_empty() { return vec![empty(ic.get_search(), "Find a setting", "Type a word: Wi-Fi, subtitles, dark, sponsors…")]; }
    let fits = |r: &SetRow| {
        let mut t = format!("{} {} {}", r.title, r.sub, r.value).to_lowercase().replace("wi-fi", "wi-fi wifi");
        for (_, a) in ALSO.iter().filter(|a| a.0 == r.key.as_str()) { t += " "; t += a; }
        words.iter().all(|w| t.contains(w.as_str()))
    };
    ALL.with_borrow(|all| {
        let mut out = vec![];
        for (name, rows) in all {
            let l: Vec<SetRow> = rows.iter().filter(|r| fits(r)).cloned().collect();
            if !l.is_empty() { if !name.is_empty() { out.push(header(name)); } out.extend(l); }
        }
        if out.is_empty() { out.push(empty(ic.get_search(), "Nothing found", "Try another word, or a shorter one.")); }
        out
    })
}
/// Reads all pages for the search: the pages themselves first, then what's on them.
fn read_all(s: &Value, addons: &Value, track: &Value, ic: &crate::Icons) {
    let mut pages = vec![];
    let mut all = vec![];
    for at in ["", "advanced"] { for r in build(at, s, addons, track, &Value::Null, &Value::Null, ic).1 {
        if r.kind == "page" { pages.push(r); } else if r.kind == "big" { pages.push(action(&r.key, &r.title, &r.sub, "Open", false)); } else if r.kind == "tiles" { pages.extend(r.tiles.iter().map(|t| SetRow { tab: t.tab, ..page(&t.key, t.icon, &t.title, &t.sub) })); }
    } }
    let on_them: Vec<(String, String)> = pages.iter().filter(|p| !matches!(p.key.as_str(), "storage" | "tester" | "private" | "news")).map(|p| (p.key.to_string(), p.title.to_string())).collect();
    all.push((String::new(), pages));
    for (key, _) in on_them {
        let (title, rows) = build(&key, s, addons, track, &Value::Null, &Value::Null, ic);
        all.push((title, rows.into_iter().filter(|r| matches!(r.kind.as_str(), "switch" | "choice" | "action" | "text" | "page") && !(r.kind == "page" && r.key == "sources")).collect()));
    }
    ALL.with_borrow_mut(|a| *a = all);
}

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
    let streams_from: Vec<String> = addon_list.iter().filter(|a| a["resources"].as_array().is_some_and(|r| r.iter().any(|y| y == "stream"))).filter_map(|a| a["name"].as_str().map(String::from)).fold(vec![], |mut l, n| { if !l.contains(&n) { l.push(n); } l });
    if at.starts_with("manga-") { let t = crate::manga::rows(at, extra, ic, &mut v); return (t, v); }
    let title = match at {
        "" => {
            // Rows of three, by what they're for, each with what it's set to now. The colour says which tab it's about.
            let on = |k: &str| if b(k) { "on" } else { "off" };
            let langs = st("sub_langs").split(',').map(|l| l.trim().trim_end_matches(".*").to_uppercase()).filter(|l| !l.is_empty()).fold(Vec::<String>::new(), |mut v, l| { if !v.contains(&l) { v.push(l); } v }).join(", ");
            let kept = info_v["storage_bytes"].as_u64().unwrap_or(0);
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
                page("storage", ic.get_storage_fill(), "Storage", &if kept == 0 { "Nothing downloaded".to_string() } else { format!("{} of downloads", lumen::measure::size(kept)) }),
                page("backup", ic.get_cloud_upload_fill(), "Backup", &if crate::space::inside() { "In the normal Lumen".to_string() } else { l["last_backup"].as_i64().map(|t| format!("Last: {}", lumen::clock::day(t))).unwrap_or("No backup yet".into()) }),
            ]));
            v.push(tiles("App", vec![
                page("look", ic.get_palette_fill(), "Colours, size", match (l["colours"] == "one", l["oled"] == true) { (false, false) => "One per tab", (false, true) => "One per tab, pure black", (true, false) => "Orange everywhere", (true, true) => "Orange, pure black" }),
                page("notify", ic.get_notifications_fill(), "Notifications", &if !crate::jvm::notify_allowed() { "Off in Android's settings".to_string() } else if alerts.is_empty() { "All off".to_string() } else { format!("{}{}", alerts[..1].to_uppercase(), &alerts[1..]) }),
                page("advanced", ic.get_tune_fill(), "Advanced", "Torrents, speed limits, yt-dlp"),
            ]));
            crate::space::row(ic, &mut v);
            v.push(r("about", "foot", &format!("About Lumen {}", lumen_number(&info_v)), ""));
            "Settings"
        }
        "playback" => {
            v.push(switch("autoplay_next", "Play the next episode", "Starts the next one when an episode ends", b("autoplay_next")));
            v.push(amount("watched_at", "Counts as watched at", "Or hold your finger on an episode to mark it", n("watched_at")));
            let ahead: Vec<&str> = crate::player::AHEAD.iter().map(|d| d.0).collect();
            v.push(choice("skip_parts", "Skip intros and endings", "Of series and anime, when others have noted where they are", crate::player::SKIP.iter().find(|x| Some(x.0) == l["skip_parts"].as_str()).unwrap_or(&crate::player::SKIP[0]).1, &crate::player::SKIP.map(|x| x.1)));
            v.push(choice("black_bars", "Black bars in a movie", "Many movies have them inside the video. Cut off, the movie itself gets as big as your screen allows.", crate::fit::BARS.iter().find(|x| Some(x.0) == l["black_bars"].as_str()).unwrap_or(&crate::fit::BARS[0]).1, &crate::fit::BARS.map(|x| x.1)));
            v.push(choice("ahead", "Load movies and shows ahead", "Only this much is fetched past where you are, and what you've watched stays on the phone. More helps on a shaky connection, less saves data.", l["ahead"].as_str().unwrap_or(ahead[1]), &ahead));
            v.push(switch("cache_on_play", "Keep links you play", "Videos and podcasts from other sites are saved while they play, for offline next time. Not YouTube, movies or shows: those only with the download button.", b("cache_on_play")));
            v.push(switch("small_window", "Small window when you leave", "Go to your home screen or another app while a video plays, and it goes on in a corner", l["small_window"] != false));
            let names: Vec<&str> = crate::player::DECODING.iter().map(|d| d.1).collect();
            v.push(choice("decoding", "Video decoding", "If videos stutter or the phone gets hot, try Direct: less work for the phone. No picture? Go back to Standard.", l["decoding"].as_str().unwrap_or(names[0]), &names));
            v.push(header("On a TV or speaker"));
            v.push(switch("casting", "Cast to a TV or speaker", "A button in the player and in music that finds Chromecasts and TVs on your Wi-Fi. Off: no button anywhere.", l["casting"] == true));
            "Playback"
        }
        "sources" => {
            let opts = labels(QUALITY);
            v.push(choice("pref_quality", "Preferred quality", "What Play picks first for movies and shows, and the most YouTube starts with", label(QUALITY, &quality), &opts.iter().map(String::as_str).collect::<Vec<_>>()));
            v.push(choice("mobile_quality", "On mobile data", "The most Lumen picks by itself then. 480p uses about a third of the data of 1080p.", label(MOBILE, &st("mobile_quality")), &MOBILE.iter().map(|m| m.1).collect::<Vec<_>>()));
            v.push(header("In the list of sources"));
            v.push(amount("max_size_gb", "Largest file", "Bigger ones go to the end of the list", n("max_size_gb")));
            v.push(switch("prefer_dual", "Prefer dual audio", "Ranks streams with two languages higher", b("prefer_dual")));
            v.push(switch("prefer_dub", "Prefer dubbed anime", "Puts the English dub first, and plays that sound when a file has both", b("prefer_dub")));
            "Quality"
        }
        "addons" => {
            v.push(SetRow { icon: ic.get_add(), ..r("connect", "big", "Add an add-on", "Paste its link: Lumen sees what it is") });
            if addon_list.is_empty() { v.push(empty(ic.get_extension_fill(), "No add-ons yet", "They bring movies and shows, their details and subtitles.")); } else { v.push(header("Your add-ons")); }
            if !addon_list.is_empty() { v.push(action("test-addons", "Do they work?", "Tests each one and says how fast it is, or why it doesn't work", "Test", false)); }
            for a in &addon_list {
                let res: Vec<String> = a["resources"].as_array().into_iter().flatten().filter_map(|r| r.as_str()).filter(|r| !r.trim().is_empty()).map(|r| match r { "stream" => "sources", "catalog" => "browse", "meta" => "details", "subtitles" => "subtitles", x => x }.to_string()).collect();
                let sub = if res.is_empty() { String::new() } else { format!("Gives {}", res.join(", ")) };
                v.push(action(&format!("addon-remove:{}", a["id"]), a["name"].as_str().unwrap_or("Add-on"), &sub, "Remove", true));
            }
            "Add-ons"
        }
        "subtitles" => {
            let mine = languages(&st("sub_langs"));
            let mut names: Vec<String> = LANGS.iter().map(|l| crate::player::lang_name(l)).collect();
            names[1..].sort();
            let name = |i: usize| mine.get(i).map(|l| crate::player::lang_name(l));
            v.push(choice_row("sub_lang_1", "Language", "", &name(0).unwrap_or_else(|| "English".into()), &names));
            names.insert(0, "None".into());
            v.push(choice_row("sub_lang_2", "Second language", "For when there are none in the first", &name(1).unwrap_or_else(|| "None".into()), &names));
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
            v.push(switch("wifi_only", "Only on Wi-Fi", "Downloads wait while you're on mobile data. Watching and listening still work. New episodes and chapters that Lumen gets by itself always wait for Wi-Fi.", b("wifi_only")));
            v.push(switch("spare_battery", "Not when the battery is low", "Below 15 % downloads wait until your phone charges. What you're watching goes on.", b("spare_battery")));
            v.push(amount("concurrency", "Downloads at once", "One song or chapter may go next to them", n("concurrency")));
            v.push(amount("lines", "Lines to one server", "For movies and files with a direct link, also while you watch. Many servers limit the speed of every line, so more lines are faster. Automatic adds them while it helps, up to 16.", n("lines")));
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
            let days = n("streamed_days") as i64;
            v.push(choice("streamed_days", "Clear what I only watched", "Movies and episodes you watched from a torrent without downloading them. They stay in your list, and start again when you go on.", TIDY.iter().find(|d| d.0 == days).map(|d| d.1).unwrap_or(names[0]), &names));
            let days = n("delete_read_days") as i64;
            v.push(choice("delete_read_days", "Delete chapters I've read", "Downloaded ones, of manga and novels. Bookmarked chapters stay.", TIDY.iter().find(|d| d.0 == days).map(|d| d.1).unwrap_or(names[0]), &names));
            if let Some(t) = engine().and_then(|e| e.app.db.kv("tidied")).and_then(|t| serde_json::from_str::<Value>(&t).ok()) { v.push(info("Last time", &format!("{}: {} deleted, {} freed", lumen::clock::day(t["at"].as_i64().unwrap_or(0)), t["n"], lumen::measure::size(t["bytes"].as_u64().unwrap_or(0))))); }
            "Downloads"
        }
        "youtube" => {
            v.push(page("sources", ic.get_hd_fill(), "Quality", &format!("{}{}", label(QUALITY, &quality), match st("mobile_quality").as_str() { "" => ", also on mobile data".to_string(), m => format!(", on mobile data {m}") })));
            v.push(switch("sponsorblock", "Skip sponsors (SponsorBlock)", "Jumps over sponsors, self-promotion and subscribe reminders, and cuts them from downloads", b("sponsorblock")));
            v.push(switch("calm_titles", "Calmer titles and pictures", "Without shouting and bait: from viewers (DeArrow, dearrow.ajay.app). The video's own title is under …more", b("calm_titles")));
            v.push(switch("show_dislikes", "Dislikes", "About how many: an estimate by Return YouTube Dislike (returnyoutubedislike.com)", b("show_dislikes")));
            v.push(switch("yt_small", "Plays on when you go back", "Small, at the bottom, while you look for the next one. Off: it stops", l["yt_small"] != false));
            v.push(switch("yt_autoplay", "Autoplay", "Plays the next video when one ends", yt_autoplay()));
            v.push(action("yt-test", "Videos or songs start slowly?", "Tries every way to play one and shows how long each takes", "Test", false));
            "YouTube"
        }
        "music" => {
            let apps = crate::outside::apps();
            let out = crate::outside::chosen().map(|a| a.1);
            if apps.is_empty() && out.is_none() { v.push(info("The Music button", "Opens Lumen's own music. With another music app on your phone you can choose that one here.")); }
            else {
                let mut l = vec![crate::outside::OWN.to_string()]; l.extend(apps.into_iter().map(|a| a.1));
                let now = out.unwrap_or(crate::outside::OWN.into());
                if !l.contains(&now) { l.push(now.clone()); }
                v.push(choice_row("music_app", "The Music button opens", "Limusic is in Lumen, with its own settings and its own sign-in. Lumen's own music stays: hold the button for it. Other music apps on your phone can be chosen too.", &now, &l));
                if crate::outside::limusic() { v.push(info(crate::outside::KEEP.0, crate::outside::KEEP.1)); v.push(info(crate::outside::MAKER.0, crate::outside::MAKER.1)); v.push(header("Lumen's own music")); }
            }
            let opts = labels(MUSIC);
            v.push(choice("music_format", "Song format", "For downloaded songs", label(MUSIC, &st("music_format")), &opts.iter().map(String::as_str).collect::<Vec<_>>()));
            v.push(header("While it plays"));
            v.push(switch("music_goes_on", "Keep playing when a list is over", "Songs like the last one, from YouTube Music. Not on mobile data after songs you downloaded.", music_goes_on()));
            v.push(switch("output_button", "Speaker and TV button on the music card", "Your phone puts it on the card in your notifications, to play on something else. Off: a smaller card, without that button and without the time bar.", l["output_button"] != false));
            "Music"
        }
        "reading" => {
            v.push(page("manga-sources", ic.get_public(), "Manga sources", "Add, switch off or remove sites"));
            v.push(page("manga-cats", ic.get_label(), "Manga categories", "Order your library"));
            v.push(action("manga-mihon", "Mihon backup", "Brings your library, categories and what you've read (.tachibk)", "Choose", false));
            v.push(header("New chapters"));
            v.push(amount("manga_update_hours", "Check for new chapters", "Of manga in your library", n("manga_update_hours")));
            v.push(switch("manga_auto_dl", "Download new chapters", "By itself, as soon as they're found", b("manga_auto_dl")));
            v.push(amount("manga_ahead", "Download ahead while reading", "", n("manga_ahead")));
            v.push(switch("manga_skip_completed", "Skip finished series when checking", "", b("manga_skip_completed")));
            if let Some(e) = engine() {
                let mb = lumen::eyes::size() / 1_000_000;
                v.push(header("Japanese pages in English"));
                v.push(info("English, at the bottom of the reader", &format!("The phone reads the speech bubbles and writes English in them. It gets {mb} MB for that, once.")));
                if lumen::eyes::ready(&e.app) { v.push(action("eyes-delete", "What it needs to translate", &format!("{mb} MB, and the pages it translated"), "Delete", true)); }
            }
            "Manga"
        }
        "accounts" => {
            v.push(header("YouTube"));
            let yt = engine().map(|e| lumen::ytaccount::list(&e.app)).unwrap_or_default();
            let names = |ended: bool| yt["accounts"].as_array().into_iter().flatten().filter(|a| (a["ended"] == true) == ended).filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join(", ");
            let (names, gone) = (names(false), names(true));
            let who = [(!names.is_empty()).then(|| format!("Signed in: {names}")), (!gone.is_empty()).then(|| format!("Signed out by YouTube: {gone}"))].into_iter().flatten().collect::<Vec<_>>().join(". ");
            v.push(action("yt-account", "YouTube and Music", if who.is_empty() { "Not signed in" } else { &who }, if who.is_empty() { "Sign in" } else { "Manage" }, false));
            v.push(header("Your watch and read lists"));
            for t in track.as_array().into_iter().flatten() {
                let (id, user, err) = (t["id"].as_str().unwrap_or(""), t["user"].as_str().unwrap_or(""), t["error"].as_str().unwrap_or(""));
                let name = t["name"].as_str().unwrap_or(id);
                if t["connected"] == true { v.push(action(&format!("track-off:{id}"), name, &format!("Connected{}", if user.is_empty() { String::new() } else { format!(" as {user}") }), "Disconnect", false)); }
                else { v.push(action(&format!("page:track-{id}"), name, if !err.is_empty() { err } else { match id { "trakt" => "Movies and shows", _ => "Anime and manga" } }, "Connect", false)); }
            }
            if track.as_array().is_some_and(|a| a.iter().any(|t| t["connected"] == true)) {
                v.push(action("track-sync", "Sync now", "Sends what you watched and read here, and marks what you finished somewhere else", "Sync", false));
            }
            "Accounts"
        }
        // Connecting a tracker: it wants a key of your own, once.
        _ if at.starts_with("track-") => {
            let id = &at[6..];
            let none = Value::Null;
            let t = track.as_array().into_iter().flatten().find(|t| t["id"] == id).unwrap_or(&none);
            let name = t["name"].as_str().unwrap_or(id).to_string();
            if t["connected"] == true {
                v.push(info("Connected", t["user"].as_str().unwrap_or("")));
                v.push(note(if id == "trakt" { "Movies and episodes you finish in Lumen are added to your history there, and what you watched elsewhere is marked here." } else { "A manga you read is found there by itself when it has the same name. For the others, and to change your score: open the manga → ⋮ → Tracking." }));
                v.push(action(&format!("track-off:{id}"), "Disconnect", "", "Disconnect", false));
                return (name, v);
            }
            let redirect = t["redirect"].as_str().unwrap_or("");
            v.push(note(&format!("{name} only lets an app in with a key you make yourself. That's free and you do it once.")));
            v.push(action(&format!("track-site:{id}"), "1. Make an app there", "Any name will do", "Open", false));
            v.push(action(&format!("copy:{redirect}"), "2. Give it this address", redirect, "Copy", false));
            let secret = id != "anilist";
            v.push(text(&format!("track-key:{id}"), if secret { "3. Type its Client ID here" } else { "3. Type its ID here" }, if t["has_keys"] == true { "Done. Tap to change it" } else { "" }, ""));
            if secret && t["has_keys"] == true { v.push(text(&format!("track-secret:{id}"), "4. And its Client Secret", if t["has_secret"] == true { "Done. Tap to change it" } else if id == "mal" { "Leave it if there is none" } else { "" }, "")); }
            if let Some(code) = crate::tracking::code(id) { v.push(action(&format!("copy:{code}"), &format!("Your code: {code}"), &format!("Type it on the page that opened. This goes on by itself once {name} lets Lumen in"), "Copy", false)); }
            if t["has_keys"] == true && (id != "trakt" || t["has_secret"] == true) { v.push(SetRow { icon: ic.get_link(), ..big(&format!("track-on:{id}"), &format!("Connect {name}"), t["error"].as_str().filter(|e| !e.is_empty()).unwrap_or("Opens its page in your browser")) }); }
            return (name, v);
        }
        "find" => { v = find(ic); "Settings" }
        "own" => { crate::own::rows(&mut v); "My files" }
        "notify" => { crate::news::rows(s, amount("check_hours", "How often", "Manga has its own: Settings → Manga", n("check_hours")), ic, &mut v); "Notifications" }
        "news" => { crate::news::list(ic, &mut v); "What's new" }
        "update" => { crate::welcome::update_rows(&mut v); "New version" }
        "private" => { crate::space::rows(&mut v); "Private space" }
        "backup" if crate::space::inside() => { v.push(info("This space goes along by itself", "In the backup you make in the normal Lumen, locked with your code. Files you downloaded don't.")); "Backup" }
        "backup" => {
            v.push(action("backup-now", "Back up now", &format!("Saved in Downloads → Lumen on this phone{}", l["last_backup"].as_i64().map(|t| format!(". Last one: {}", lumen::clock::day(t))).unwrap_or_default()), "Back up", false));
            v.push(switch("auto_backup", "Every day by itself", "Replaces the last automatic one", l["auto_backup"] != false));
            v.push(action("backup-restore", "Restore a backup", "Choose the backup file", "Choose", false));
            if let Some(e) = engine() {
                let n = lumen::backup::missing(&e.app).len();
                if n > 0 { v.push(action("backup-redownload", "Download everything again", &format!("{n} {} in your backup, but not on this phone", if n == 1 { "file was" } else { "files were" }), "Download", false)); }
                if lumen::backup::can_undo(&e.app) { v.push(action("backup-undo", "Undo the last restore", "Goes back to the library from before it", "Undo", false)); }
            }
            if engine().is_some_and(|e| lumen::news::write_opml(&e.app).is_some()) { v.push(action("podcasts-out", "Podcasts for another app", "A file with the podcasts you follow (OPML). Other podcast apps read it", "Save", false)); }
            v.push(header("What's in it"));
            v.push(info("Library, progress, history, playlists, sources and settings", "And covers you chose yourself. Not what you downloaded: that can be downloaded again. You sign in to YouTube, Trakt, AniList and MyAnimeList again."));
            if crate::outside::limusic() { v.push(info(crate::outside::KEEP.0, crate::outside::KEEP.1)); }
            let (n, bytes, left) = extra["books"].as_array().map(|a| (a[0].as_u64().unwrap_or(0), a[1].as_u64().unwrap_or(0), a[2].as_u64().unwrap_or(0))).unwrap_or_default();
            if n > 0 { v.push(info("Books and comics you added yourself", &format!("{n} {}, {}{}", if n == 1 { "file" } else { "files" }, lumen::measure::size(bytes), match left { 0 => String::new(), 1 => ". 1 bigger one doesn't fit: keep that yourself".into(), l => format!(". {l} bigger ones don't fit: keep those yourself") }))); }
            v.push(info("Keep the file to yourself", "It shows what you watch and read, and add-on links can hold private keys."));
            "Backup"
        }
        "look" => {
            v.push(switch("tab_colours", "A colour for each tab", "Violet for music, red for YouTube, gold for films, green for reading, blue for settings. Off: Lumen's orange everywhere.", l["colours"] != "one"));
            v.push(switch("cover_colours", "Colours from covers", "A song, album, film or book gives its page the colours of its picture", l["cover_colours"] != false));
            v.push(switch("oled", "Pure black", "A black background. Saves battery on your kind of screen (OLED)", l["oled"] == true));
            v.push(header("Size"));
            let names: Vec<String> = crate::size::SIZES.iter().map(|s| s.1.to_string()).collect();
            let now = crate::size::SIZES.iter().find(|s| s.0 == l["size"].as_str().unwrap_or("")).unwrap_or(&crate::size::SIZES[0]).1;
            v.push(choice_row("size", "Text and buttons", "“Like your phone” follows the text size in your phone's settings", now, &names));
            "Colours and size"
        }
        "advanced" => {
            v.push(tiles("", vec![
                page("torrents", ic.get_swap_horiz_fill(), "Torrents", if b("killswitch") { "Only with a VPN" } else { "Work without a VPN" }),
                page("network", ic.get_speed_fill(), "Speed limits", &if n("dl_limit_kb") > 0.0 { format!("{} down", amount_words("dl_limit_kb", n("dl_limit_kb"))) } else { "No limit".to_string() }),
                page("tools", ic.get_update_fill(), "yt-dlp", &ytdlp_version(info_v).map(|x| format!("Version {x}")).unwrap_or_else(|| "Update it here".into())),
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
            v.push(choice("seed_mode", "After downloading", "A torrent can go on giving others what you have", label(SEED, &st("seed_mode")), &opts.iter().map(String::as_str).collect::<Vec<_>>()));
            if st("seed_mode") == "ratio" { v.push(amount("seed_ratio", "Share back", "How many times what you downloaded", n("seed_ratio"))); }
            v.push(switch("block_risky", "Skip risky files", "Never downloads programs and scripts from torrents", b("block_risky")));
            "Torrents"
        }
        "network" => {
            v.push(header("Torrents"));
            v.push(amount("dl_limit_kb", "Downloading", "", n("dl_limit_kb")));
            v.push(amount("ul_limit_kb", "Sharing back", "", n("ul_limit_kb")));
            v.push(header("YouTube and other sites"));
            let now = st("rate_limit");
            let mut opts = labels(WEB_SPEED);
            let shown = match WEB_SPEED.iter().find(|x| x.0 == now) { Some(x) => x.1.to_string(), None => { opts.push(now.clone()); now } };
            v.push(choice_row("rate_limit", "Downloading", "", &shown, &opts));
            "Speed limits"
        }
        "tools" => {
            // (only used for downloads)
            v.push(info("Downloads from websites", &ytdlp_version(info_v).map(|x| format!("With yt-dlp, version {x}")).unwrap_or_else(|| "With yt-dlp".into())));
            v.push(action("ytdlp-update", "A site stopped working?", "The newest version often fixes it", "Update", false));
            "yt-dlp"
        }
        "about" => {
            let build = crate::jvm::app_version();
            v.push(r("", "logo", &format!("Lumen {}", lumen_number(&info_v)), &if build.is_empty() { String::new() } else { format!("Build {build}") }));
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
        shown(&ui, &k, |r| r.on = on);
        if matches!(k.as_str(), "small_window" | "yt_small" | "output_button" | "casting" | "yt_autoplay" | "music_goes_on") {
            keep(k.as_str(), json!(on));
            if k == "output_button" { crate::jvm::media_plain(!on); }
            if k == "casting" { crate::cast::apply(&ui); }
            load(&ui);
            return;
        }
        if k == "oled" {
            keep("oled", json!(on));
            ui.global::<crate::Theme>().set_oled(on);
            load(&ui);
            return;
        }
        if k == "tab_colours" || k == "cover_colours" {
            if k == "tab_colours" { keep("colours", json!(if on { "tabs" } else { "one" })); } else { keep("cover_colours", json!(on)); }
            crate::look::again(&ui);
            load(&ui);
            return;
        }
        if k.starts_with("manga-") { crate::manga::set_switch(&ui, &k, on); return; }
        if k.starts_with("xpref:") { crate::stores::set_pref(&ui, &k, json!(on)); return; }
        if let Some(i) = k.strip_prefix("xmany:").and_then(|i| i.parse().ok()) { crate::stores::many_set(&ui, i, on); return; }
        if k == "remember_searches" { crate::past::switch(&ui, on); load(&ui); return; }
        if k == "shake" { keep("shake", json!(on)); crate::jvm::watch_shaking(on); load(&ui); return; }
        if k == "auto_backup" {
            keep("auto_backup", json!(on));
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
        if !k.starts_with("track-") && !k.starts_with("manga-") { shown(&ui, &k, |r| if r.kind == "choice" { r.value = val.as_str().into(); }); }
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
            keep("skip_parts", json!(crate::player::SKIP.iter().find(|x| x.1 == val).unwrap_or(&crate::player::SKIP[0]).0));
            reload(w.clone());
            return;
        }
        if k == "black_bars" {
            keep("black_bars", json!(crate::fit::BARS.iter().find(|x| x.1 == val).unwrap_or(&crate::fit::BARS[0]).0));
            crate::fit::fresh();
            reload(w.clone());
            return;
        }
        if k == "size" {
            keep("size", json!(crate::size::SIZES.iter().find(|x| x.1 == val).unwrap_or(&crate::size::SIZES[0]).0));
            crate::size::apply(&ui);
            reload(w.clone());
            return;
        }
        if k == "ahead" {
            keep("ahead", json!(val));
            reload(w.clone());
            return;
        }
        if k == "decoding" {
            crate::player::set_decoding(&val);
            keep("decoding", json!(val));
            reload(w.clone());
            return;
        }
        if k == "music_app" { crate::outside::choose(&ui, &val); reload(w.clone()); return; }
        if k.starts_with("manga-") && !matches!(k.as_str(), "manga-done") { crate::manga::set_text(&ui, &k, val); return; }
        change(&ui, move |s| {
            match k.as_str() {
                "pref_quality" => s[k.as_str()] = json!(value_of(QUALITY, &val).unwrap_or(val.clone())),
                "seed_mode" => s[k.as_str()] = json!(value_of(SEED, &val).unwrap_or(val.clone())),
                "music_format" => s[k.as_str()] = json!(value_of(MUSIC, &val).unwrap_or(val.clone())),
                "default_preset" => {
                    let id = s["presets"].as_array().into_iter().flatten().find(|p| p["name"].as_str() == Some(&val)).and_then(|p| p["id"].as_str()).unwrap_or("best").to_string();
                    s[k.as_str()] = json!(id);
                }
                "mobile_quality" => s[k.as_str()] = json!(value_of(MOBILE, &val).unwrap_or_default()),
                "delete_watched_days" | "delete_read_days" | "streamed_days" => s[k.as_str()] = json!(TIDY.iter().find(|d| d.1 == val).map(|d| d.0).unwrap_or(0)),
                "night_from" | "night_to" => s[k.as_str()] = json!(val.split(':').next().and_then(|h| h.parse::<u32>().ok()).unwrap_or(0)),
                "rate_limit" => s[k.as_str()] = json!(value_of(WEB_SPEED, &val).unwrap_or(val.clone())),
                "sub_lang_1" | "sub_lang_2" => {
                    let mut l = languages(s["sub_langs"].as_str().unwrap_or(""));
                    let code = LANGS.iter().find(|c| crate::player::lang_name(c) == val).map(|c| c.to_string());
                    if l.is_empty() { l.push("en".into()); }
                    if k == "sub_lang_1" { if let Some(c) = code { l[0] = c; } } else { l.truncate(1); l.extend(code); }
                    l.dedup();
                    s["sub_langs"] = json!(languages_line(&l));
                }
                _ => {
                    let now = s[k.as_str()].as_f64().unwrap_or(0.0);
                    let Some(x) = amounts(&k, now).into_iter().find(|x| amount_words(&k, *x) == val) else { return Err("That isn't in the list".into()) };
                    s[k.as_str()] = if matches!(k.as_str(), "max_size_gb" | "seed_ratio") { json!(x) } else { json!(x as i64) };
                }
            }
            Ok(())
        });
    });
    let w = ui.as_weak();
    ss.on_find(move |t| {
        let Some(ui) = w.upgrade() else { return };
        WORDS.with_borrow_mut(|x| *x = t.to_string());
        put_rows(&ui.global::<SettingsState>(), find(&ui.global::<crate::Icons>()));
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
            if p == "find" { WORDS.with_borrow_mut(|x| x.clear()); ui.global::<SettingsState>().set_query("".into()); }
            STACK.with(|s| s.borrow_mut().push(p));
            load(&ui);
            return;
        }
        match k.as_str() {
            "test-addons" => { crate::tester::open(&ui); }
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
            "podcasts-out" => { let w = ui.as_weak(); crate::rt().spawn_blocking(move || { let r = crate::backup::podcasts(); crate::toast(w, match r { Ok(()) => "Saved in Downloads → Lumen: Podcasts.opml".into(), Err(e) => format!("Couldn't save it: {e}") }); }); }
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
                crate::toast(w.clone(), "Syncing…".into());
                crate::rt().spawn(async move {
                    match engine.call("POST", "/api/track/sync", None).await {
                        Ok(v) => crate::toast(w.clone(), match v["marked"].as_i64().unwrap_or(0) { 0 => "Everything is up to date".into(), 1 => "Done. 1 thing you finished somewhere else is marked".into(), n => format!("Done. {n} things you finished somewhere else are marked") }),
                        Err(e) => crate::toast(w.clone(), format!("Couldn't sync: {e}")),
                    }
                });
            }
            _ if k.starts_with("addon-remove:") => {
                let id = k.trim_start_matches("addon-remove:").to_string();
                crate::rt().spawn(async move { crate::undo::call(w, "DELETE", &format!("/api/addons/{id}"), None, |_| "Add-on removed".into(), |ui| reload(ui.as_weak())).await; });
            }
            _ if k.starts_with("copy:") => { crate::jvm::set_clipboard(&k[5..]); crate::toast(w, "Copied".into()); }
            _ if k.starts_with("track-site:") => crate::jvm::open_url(match &k[11..] { "anilist" => "https://anilist.co/settings/developer", "mal" => "https://myanimelist.net/apiconfig", _ => "https://trakt.tv/oauth/applications" }),
            _ if k.starts_with("track-on:") => {
                let svc = k.trim_start_matches("track-on:").to_string();
                crate::rt().spawn(async move {
                    match engine.call("POST", &format!("/api/track/{svc}/connect"), None).await {
                        Ok(r) => {
                            if let Some(code) = r["code"].as_str() {
                                crate::jvm::set_clipboard(code); // (the browser hides this message: the code stays on the page too)
                                crate::toast(w.clone(), format!("Your code is {code}. It's copied: paste it on the page that opens"));
                            }
                            crate::tracking::wait(w.clone(), svc.clone(), r["code"].as_str().unwrap_or("").into());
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

thread_local! {
    /// Goes up with every change and every reading of the settings: one that was read before a change is old news.
    static TURN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
fn turn() -> u64 { TURN.set(TURN.get() + 1); TURN.get() }

/// Changes the engine's settings and saves them. Two switches right after each other: both are kept.
fn change(ui: &AppWindow, f: impl FnOnce(&mut Value) -> Result<(), String> + Send + 'static) {
    static WANT: parking_lot::Mutex<Value> = parking_lot::const_mutex(Value::Null);
    static SAVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let Some(engine) = engine() else { return };
    let mut s = CUR.with(|c| c.borrow().clone());
    if s.is_null() { return; }
    if let Err(e) = f(&mut s) { crate::toast(ui.as_weak(), e); return; }
    CUR.with(|c| *c.borrow_mut() = s.clone());
    *WANT.lock() = s;
    turn();
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let one = SAVING.lock().await;
        let s = WANT.lock().clone(); // (the last one asked for, whoever gets here first)
        if let Err(e) = engine.call("POST", "/api/settings", Some(s)).await { crate::toast(w.clone(), format!("Couldn't save: {e}")); }
        drop(one);
        crate::news::schedule();
        reload(w);
    });
}

/// What you just changed shows straight away, not only once it's saved.
fn shown(ui: &AppWindow, key: &str, f: impl Fn(&mut SetRow)) {
    let rows = ui.global::<SettingsState>().get_rows();
    for i in 0..rows.row_count() {
        if let Some(mut r) = rows.row_data(i).filter(|r| r.key == key) { f(&mut r); rows.set_row_data(i, r); }
    }
}

/// The rows of a page that's already there: only what changed is made anew, so a switch slides over instead of being replaced.
fn put_rows(ss: &SettingsState, new: Vec<SetRow>) {
    let old = ss.get_rows();
    let Some(m) = old.as_any().downcast_ref::<VecModel<SetRow>>() else { ss.set_rows(model(new)); return };
    let same = |a: &SetRow, b: &SetRow| a.kind == b.kind && a.key == b.key && (!a.key.is_empty() || a.title == b.title);
    let was: Vec<SetRow> = m.iter().collect();
    let head = was.iter().zip(&new).take_while(|(a, b)| same(a, b)).count();
    let tail = was[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    for _ in head..was.len() - tail { m.remove(head); }
    for (i, r) in new[head..new.len() - tail].iter().enumerate() { m.insert(head + i, r.clone()); }
    for (i, r) in new.into_iter().enumerate() { if m.row_data(i).as_ref() != Some(&r) { m.set_row_data(i, r); } }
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
    let my = turn();
    crate::rt().spawn(async move {
        let s = engine.call("GET", "/api/settings", None).await.unwrap_or(Value::Null);
        let addons = engine.call("GET", "/api/addons", None).await.unwrap_or(Value::Null);
        let track = engine.call("GET", "/api/track", None).await.map(|t| t["services"].clone()).unwrap_or(Value::Null);
        // (this one waits for yt-dlp to say its version, a few seconds the first time)
        let info_v = if ["", "advanced", "tools", "about"].contains(&here.as_str()) { engine.call("GET", "/api/info", None).await.unwrap_or(Value::Null) } else { Value::Null };
        let extra = if here.starts_with("manga-") { crate::manga::fetch(&here).await } else if here == "backup" { let e = engine.clone(); let b = tokio::task::spawn_blocking(move || lumen::backup::books(&e.app)).await.unwrap_or_default(); json!({ "books": [b.0, b.1, b.2] }) } else if here == "torrents" { engine.call("GET", "/api/torrents/status", None).await.unwrap_or(Value::Null) } else { Value::Null };
        let engine2 = engine.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let ss = ui.global::<SettingsState>();
            ss.set_busy(false);
            if s.is_null() || at() != here || TURN.get() != my { return; } // (another page, or something changed meanwhile)
            if here == "find" { read_all(&s, &addons, &track, &ui.global::<crate::Icons>()); }
            let (title, rows) = build(&here, &s, &addons, &track, &info_v, &extra, &ui.global::<crate::Icons>());
            CUR.with(|c| *c.borrow_mut() = s);
            thread_local!(static ON_IT: RefCell<String> = const { RefCell::new(String::new()) });
            let same = ON_IT.with(|o| o.replace(here.clone())) == here && ss.get_rows().row_count() > 0;
            ss.set_deep(!here.is_empty());
            thread_local!(static DEEP: Cell<usize> = const { Cell::new(0) });
            let deep = STACK.with(|s| s.borrow().len());
            if !same {
                if deep > DEEP.get() { crate::places::forget(&format!("set:{here}")); }
                ss.set_page(here.as_str().into());
            }
            DEEP.set(deep);
            ss.set_title(title.into());
            if same { put_rows(&ss, rows); } else { ss.set_rows(model(rows)); ss.set_put(ss.get_put() + 1); }
            // Seen now; the marks stay until the list is opened again.
            if here == "news" { lumen::news::mark_seen(&engine2.app); crate::news::bell(&ui); }
        });
    });
}

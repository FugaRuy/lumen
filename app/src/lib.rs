//! Lumen for Android: native screens (Slint), the Lumen engine running in-process.
//! `run` is shared by the Android entry point (`android.rs`) and the desktop preview.

slint::include_modules!();

pub mod account;
pub mod addlink;
mod rows;
mod lists;
mod size;
mod again;
mod catalogs;
pub mod cast;
mod check;
mod connect;
mod covers;
mod filters;
pub mod fit;
mod tracking;
mod menu;
mod stores;
mod tester;
pub mod backup;
pub mod detail;
pub mod discover;
pub mod downloads;
pub mod clip;
pub mod ears;
pub mod translate;
pub mod space;
pub mod export;
pub mod get;
pub mod explore;
pub mod keep;
pub mod smooth;
mod settings;
pub mod storage;
pub mod tunes;
pub mod undo;
pub mod images;
pub mod jvm;
pub mod look;
pub mod manga;
pub mod music;
pub mod news;
pub mod mpv;
pub mod canvas;
pub mod net;
pub mod night;
pub mod report;
pub mod welcome;
mod hub;
pub mod own;
mod past;
mod places;
pub mod player;
pub mod read;
pub mod book;
pub mod pick;
pub mod story;
pub mod songedit;
pub mod reader;
pub mod stremio;
pub mod video;
pub mod watch;
pub mod youtube;
#[cfg(target_os = "android")]
mod android;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// The engine, once it has started (it starts in the background so the window shows at once).
/// Tabs, in the order of the navigation bar.
// The bottom bar, in the order Ruy asked for. The first one is where the app opens.
pub const TAB_MUSIC: i32 = 0;
pub const TAB_YOUTUBE: i32 = 1;
pub const TAB_WATCH: i32 = 2;
pub const TAB_READ: i32 = 3;
pub const TAB_SETTINGS: i32 = 4;
// The panels to choose from, when a tab has more than one app in it (hub.rs).
pub const HUB_YOUTUBE: i32 = 5;
pub const HUB_WATCH: i32 = 6;
pub const HUB_READ: i32 = 7;

pub static ENGINE: OnceLock<Arc<lumen::Embedded>> = OnceLock::new();
/// The engine, once it has started.
pub fn engine() -> Option<Arc<lumen::Embedded>> { ENGINE.get().cloned() }
static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn rt() -> &'static tokio::runtime::Runtime {
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("lumen").on_thread_start(|| smooth::calm(5)).build().expect("tokio"))
}

/// Starts the engine (if not yet) and waits for it.
pub async fn start_engine(data: PathBuf) -> anyhow::Result<Arc<lumen::Embedded>> {
    if let Some(e) = ENGINE.get() { return Ok(e.clone()); }
    // Tests reach the engine without its key. (On a phone only a computer on a cable can turn that on.)
    let open = match jvm::test_switch("debug.lumen.open").as_deref() { Some("yes") => true, Some("no") => false, _ => cfg!(not(target_os = "android")) };
    let e = Arc::new(lumen::Embedded::start(data, open).await?);
    let _ = ENGINE.set(e.clone());
    Ok(ENGINE.get().unwrap().clone())
}

static WINDOW: parking_lot::Mutex<Option<slint::Weak<AppWindow>>> = parking_lot::Mutex::new(None);

/// Opens an item in the player from another thread (tests, "open with" links).
/// Does something in the window, from any thread.
pub fn in_window(f: impl FnOnce(&AppWindow) + Send + 'static) {
    if let Some(w) = WINDOW.lock().clone() { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { f(&ui); } }); }
}

pub fn open_player_from_outside(id: i64) {
    if let Some(w) = WINDOW.lock().clone() {
        if ENGINE.get().and_then(|e| e.app.db.item(id)).is_some_and(|i| music::is_talk(&i)) {
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { open_item(&ui, id); } });
            return;
        }
        player::open(w, id);
    }
}

/// How much memory this device has.
pub fn memory_kb() -> u64 { std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| t.split_whitespace().nth(1)?.parse().ok()).unwrap_or(8 << 20) }

/// Keeps a note of what went wrong when a part of the app fails (Settings → About → Last problem).
fn note_problems(data: &std::path::Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let file = data.join("last-problem.txt");
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |i| {
            let what = i.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| i.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
            let t = std::thread::current();
            let _ = std::fs::write(&file, format!("Lumen {} · {}\n{} ({})\n{}", env!("CARGO_PKG_VERSION"), lumen::clock::day(lumen::db::now()), i.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default(), t.name().unwrap_or("?"), what));
            before(i);
        }));
    });
}

/// How long opening takes, step by step, in the phone's log and in a report.
pub fn mark(what: &str) {
    static FROM: OnceLock<std::time::Instant> = OnceLock::new();
    static SAID: parking_lot::Mutex<Vec<String>> = parking_lot::Mutex::new(vec![]);
    let ms = FROM.get_or_init(std::time::Instant::now).elapsed().as_millis();
    let mut said = SAID.lock();
    if said.iter().any(|s| s == what) { return; }
    said.push(what.to_string());
    eprintln!("opening: {ms} ms {what}");
}

/// Builds the window, wires it to the engine and runs until the app is closed.
pub fn run(data: PathBuf) -> anyhow::Result<()> {
    mark("begins");
    let data = space::pick(data);
    note_problems(&data);
    jvm::draw_pdfs();
    size::early(&data);
    let ui = AppWindow::new()?;
    mark("window made");
    *WINDOW.lock() = Some(ui.as_weak());
    // The preview on a computer: a phone's status and gesture bars.
    if std::env::var("LUMEN_BARS").is_ok() { ui.set_fake_top(36.0); ui.set_fake_bottom(24.0); }
    // … and its process for sources made for Mihon (tests/sources_phone.py).
    if let (false, Ok(s)) = (cfg!(target_os = "android"), std::env::var("LUMEN_SOURCES_SOCKET")) {
        lumen::ext::set_host(lumen::ext::Host { socket: s.into(), start: Box::new(jvm::sources_start), stop: Box::new(jvm::sources_stop) });
    }
    wire(&ui);
    look::start(&ui);
    jvm::give_ffmpeg_java_vm();
    player::setup(&ui);
    if let Some(c) = jvm::codecs() { eprintln!("video chip: {c}"); lumen::yt::device::set_codecs(&c); }
    net::wire(&ui);
    detail::wire(&ui);
    discover::wire(&ui);
    downloads::wire(&ui);
    storage::wire(&ui);
    export::wire(&ui);
    clip::wire(&ui);
    space::wire(&ui);
    addlink::wire(&ui);
    connect::wire(&ui);
    stores::wire(&ui);
    filters::wire(&ui);
    catalogs::wire(&ui);
    account::wire(&ui);
    settings::wire(&ui);
    music::wire(&ui);
    lists::wire(&ui);
    read::wire(&ui);
    manga::wire(&ui);
    reader::wire(&ui);
    songedit::wire(&ui);
    pick::wire(&ui);
    hub::wire(&ui);
    { let w = ui.as_weak(); ui.global::<DetailState>().on_open_story(move |i| { if let Some(ui) = w.upgrade() { story::open(&ui, i.max(0) as usize); } }); }
    { let w = ui.as_weak(); ui.global::<Tops>().on_pick(move |k| { if let Some(ui) = w.upgrade() { pick::open(&ui, k); } }); }
    youtube::wire(&ui);
    past::wire(&ui);
    places::wire(&ui);
    menu::wire(&ui);
    tracking::wire(&ui);
    tester::wire(&ui);
    report::wire(&ui);
    welcome::wire(&ui);
    #[cfg(not(target_os = "android"))]
    { let w = ui.as_weak(); slint::Timer::single_shot(std::time::Duration::from_millis(50), move || { if let Some(ui) = w.upgrade() { size::first(&ui); } }); }
    mark("window wired");
    let weak = ui.as_weak();
    rt().spawn(async move {
        let reopened = std::fs::remove_file(data.join("reopened")).is_ok();
        match start_engine(data).await {
            Ok(_) => {
                mark("library open");
                if let Some(s) = lumen::safe::said() { toast(weak.clone(), s); }
                let w = weak.clone();
                tokio::spawn(async move { loop { tokio::time::sleep(std::time::Duration::from_secs(300)).await; if let Some(s) = lumen::safe::said() { toast(w.clone(), s); } } });
                if reopened { toast(weak.clone(), "Something went wrong, so Lumen opened again. Sorry about that.".into()); }
                let w = weak.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { hub::start(&ui); music::refresh(&ui); settings::apply_look(&ui); cast::apply(&ui); if settings::local()["output_button"] == false { jvm::media_plain(true); } space::start(&ui); past::load(&ui); net::show(&ui); welcome::start(&ui); music::restore(&ui); again::start(&ui); player::set_decoding(settings::local()["decoding"].as_str().unwrap_or("")); backup::auto(); own::refresh(ui.as_weak(), true); news::start(&ui); if ui.get_tab() == TAB_MUSIC { account::maybe_ask(&ui, "music"); } } });
                watch::refresh(weak.clone())
            }
            Err(e) => toast(weak, format!("Lumen couldn't start: {e:#}")),
        }
    });
    ui.run()?;
    Ok(())
}

fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.on_open_card(move |c| {
        if c.is_source {
            if let Some(ui) = weak.upgrade() { if c.id < 0 { watch::open_listed(&ui, c.id as i64) } else { detail::open(&ui, c.id as i64) } }
        } else if let Some(ui) = weak.upgrade() { open_item(&ui, c.id as i64); }
    });
    let weak = ui.as_weak();
    ui.on_back(move || {
        // Android's back gesture: close a sheet → leave the player → back to the first tab → (else) leave the app.
        let Some(ui) = weak.upgrade() else { return false };
        if let Some(done) = space::back(&ui) { return done; }
        if ui.global::<WelcomeState>().get_open() && !ui.global::<MenuState>().get_open() { return ui.global::<WelcomeState>().get_back() && { ui.global::<WelcomeState>().invoke_done(); true }; }
        for (_, page) in BACK { if page(&ui) { return true; } }
        if ui.get_tab() == TAB_SETTINGS && ui.global::<SettingsState>().get_deep() { ui.global::<SettingsState>().invoke_back(); return true; }
        if music::tab_back(&ui) { return true; }
        if ui.get_tab() == TAB_READ && read::stop_choosing_manga(&ui) { return true; }
        hub::back(&ui)
    });
    // Back from a text box (the keyboard had the focus)
    let weak = ui.as_weak();
    ui.global::<AppKeys>().on_back(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.invoke_focus_keys();
        ui.invoke_back();
    });
    let weak = ui.as_weak();
    ui.on_see_all(move |k| { if let Some(ui) = weak.upgrade() { watch::see_all(&ui, k.to_string()); } });
    explore::wire(ui);
    let gs = ui.global::<GridState>();
    let weak = ui.as_weak();
    ui.on_held_card(move |c, k| { if let Some(ui) = weak.upgrade() { watch::held(&ui, c, k == "continue"); } });
    let weak = ui.as_weak();
    ui.on_held_hero(move || { if let Some(ui) = weak.upgrade() { watch::held_hero(&ui); } });
    let weak = ui.as_weak();
    gs.on_held(move |c| { if let Some(ui) = weak.upgrade() { watch::held_in_grid(&ui, c); } });
    let weak = ui.as_weak();
    gs.on_near(move |n| { if let Some(ui) = weak.upgrade() { covers::near(&ui, "grid", n.max(0) as usize); } });
    let weak = ui.as_weak();
    gs.on_back(move || { if let Some(ui) = weak.upgrade() { ui.global::<GridState>().set_open(false); } });
    let weak = ui.as_weak();
    gs.on_open_card(move |c| { if let Some(ui) = weak.upgrade() { ui.invoke_open_card(c); } });
    let weak = ui.as_weak();
    // A second tap on a tab: to the top of the page. Already there: it loads again.
    ui.on_tab_reselected(move |t| {
        let Some(ui) = weak.upgrade() else { return };
        if t == TAB_SETTINGS { settings::show(&ui); return; }
        let tops = ui.global::<Tops>();
        if tops.get_at() { reload_tab(&ui, t); } else { tops.set_up(tops.get_up() + 1); }
    });
    let weak = ui.as_weak();
    ui.on_pulled(move |t| { if let Some(ui) = weak.upgrade() { reload_tab(&ui, t); } });
    let weak = ui.as_weak();
    ui.on_toast_do(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_toast("".into());
        if let Some(f) = TOAST_DO.with(|t| t.borrow_mut().take()) { f(&ui); }
    });
    let weak = ui.as_weak();
    ui.on_tab_changed(move |t| {
        let Some(ui) = weak.upgrade() else { return };
        look::refresh(&ui, true);
        ui.global::<Tops>().set_at(true);
        show_tab(&ui, t);
        match t { TAB_YOUTUBE => account::maybe_ask(&ui, "youtube"), TAB_MUSIC => account::maybe_ask(&ui, "music"), _ => {} }
    });
    let weak = ui.as_weak();
    ui.on_open_hero(move || { if let Some(ui) = weak.upgrade() { watch::open_hero(&ui); } });
    let weak = ui.as_weak();
    ui.on_held_popular(move |c| { if let Some(ui) = weak.upgrade() { discover::held_popular(&ui, c.id as usize); } });
    let weak = ui.as_weak();
    ui.on_open_popular(move |c| { if let Some(ui) = weak.upgrade() { discover::open_popular(&ui, c.id as usize); } });
    let weak = ui.as_weak();
    ui.on_look_changed(move || { if let Some(ui) = weak.upgrade() { look::refresh(&ui, true); } });
    let weak = ui.as_weak();
    ui.on_search(move || { if let Some(ui) = weak.upgrade() { discover::open(&ui); } });
    let weak = ui.as_weak();
    ui.on_news_list(move || { if let Some(ui) = weak.upgrade() { settings::open_page(&ui, "news"); } });
    // A link shared to Lumen from another app (or a magnet link tapped in the browser).
    let weak = ui.as_weak();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(1500), move || {
        // (not on the screen: nothing can be shared, tapped or shaken)
        let Some(ui) = weak.upgrade().filter(|_| smooth::on_screen() || !cfg!(target_os = "android")) else { return };
        own::poll(&ui);
        again::note(&ui);
        settings::refresh_vpn(&ui);
        read::follow_check(&ui);
        // The rest is asked away from the screen's own thread, so scrolling never waits for it.
        static ASKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !ASKING.swap(true, std::sync::atomic::Ordering::Relaxed) {
            let (weak, shown) = (ui.as_weak(), ui.get_news());
            rt().spawn_blocking(move || {
                let mut link = jvm::shared_link();
                if link.as_ref().is_some_and(|l| l.trim().starts_with("lumen-file:")) { jvm::expect_files(); link = None; }
                let (picked, shaken) = (jvm::picked_files(), jvm::shaken());
                let (tap, unseen) = (news::tapped(), news::unseen());
                ASKING.store(false, std::sync::atomic::Ordering::Relaxed);
                if link.is_none() && picked.is_none() && !shaken && tap.is_none() && unseen == shown { return; }
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_news(unseen);
                    if let Some(l) = link { shared(&ui, l); }
                    if let Some(p) = picked { picked_now(&ui, p); }
                    if shaken { report::open(&ui); }
                    if let Some(t) = tap { news::follow(&ui, t); }
                });
            });
        }
        let size = ui.window().size();
        lumen::yt::device::set_screen(std::env::var("LUMEN_SCREEN").ok().and_then(|s| s.parse().ok()).unwrap_or(size.width.min(size.height) as u64));
    });
    let weak = ui.as_weak();
    let g = slint::Timer::default();
    g.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(1000), move || { if !smooth::on_screen() { return; } smooth::rest(); if let Some(ui) = weak.upgrade() { get::poll(&ui); } });
    std::mem::forget(g);
    std::mem::forget(t);
    // Which network is in use: asked on its own thread, so it goes on while the app is in the background.
    // (Once: Android can close the window and open it again while the app keeps running.)
    static NETWORK: std::sync::Once = std::sync::Once::new();
    NETWORK.call_once(|| { night::OPEN.store(true, std::sync::atomic::Ordering::Relaxed); let _ = std::thread::Builder::new().name("network".into()).spawn(|| { let mut last = None; loop {
        let (metered, vpn) = (jvm::metered(), jvm::vpn());
        if last.as_ref() != Some(&(metered, vpn.clone())) { player::new_network(); last = Some((metered, vpn.clone())); }
        lumen::jobs::METERED.store(metered, std::sync::atomic::Ordering::Relaxed);
        lumen::protect::set_phone_vpn(vpn);
        // (every 20 seconds is enough for a battery)
        { static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0); if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 10 == 0 { lumen::jobs::LOW_BATTERY.store(jvm::battery().is_some_and(|b| b < 15) && !jvm::charging(), std::sync::atomic::Ordering::Relaxed); } }
        net::look();
        night::plan();
        keep::tick();
        net::mobile();
        std::thread::sleep(std::time::Duration::from_secs(2));
    } }); });
}

/// What a tab shows, read again from the library.
pub fn show_tab(ui: &AppWindow, t: i32) {
    match t { TAB_WATCH => watch::refresh(ui.as_weak()), TAB_YOUTUBE => youtube::show(ui), TAB_MUSIC => music::refresh(ui), TAB_READ => read::refresh(ui), TAB_SETTINGS => settings::show(ui), _ => hub::show(ui) }
}
/// Pulled down, or a tab tapped while it's at its top: everything on it again, also from the internet.
fn reload_tab(ui: &AppWindow, t: i32) {
    match t { TAB_WATCH => { discover::popular_again(ui); watch::refresh(ui.as_weak()); } TAB_YOUTUBE => youtube::reselect(ui), TAB_MUSIC => tunes::again(ui), TAB_READ => read::again(ui), _ => {} }
}

/// To another tab, as if you tapped it.
pub fn go(ui: &AppWindow, t: i32) { if ui.get_tab() != t { ui.set_tab(t); ui.invoke_tab_changed(t); } }

/// A link another app shared with Lumen.
fn shared(ui: &AppWindow, link: String) {
    let l = link.trim();
    if let Some(m) = l.strip_prefix("lumen-media:") { return own::open_media(ui, m); }
    if l.starts_with("lumen://track/") { return tracking::returned(ui, l.into()); }
    if l.starts_with("tachiyomi:") || l.starts_with("mihon:") || lumen::ext::looks_like_store(l) || l.starts_with("stremio:") { connect::open(ui, l); }
    else { addlink::open(ui, "", link); }
}
/// Files you chose in the phone's picker, or that another app opened with Lumen.
fn picked_now(ui: &AppWindow, p: jvm::Picked) {
    let (what, files) = match p {
        jvm::Picked::Copying => return toast(ui.as_weak(), "Getting the files…".into()),
        jvm::Picked::Failed(e) => return toast(ui.as_weak(), e),
        jvm::Picked::Files(what, files) => (what, files),
    };
    eprintln!("files for “{what}”: {}", files.len());
    let files: Vec<PathBuf> = files.into_iter().map(lumen::own::with_ending).collect();
    match what.as_str() {
        "open" => opened(ui, files),
        "subtitle" => if let Some(f) = files.into_iter().next() { player::subs::picked(ui, f) },
        "songcover" => if let Some(f) = files.into_iter().next() { songedit::picked(ui, f) },
        "torrent" => if let Some(f) = files.into_iter().next() { addlink::file(ui, f) },
        "playlist" => if let Some(f) = files.into_iter().next() { lists::file(ui, f) },
        "mihon" | "backup" | "source" => if let Some(f) = files.into_iter().next() { match what.as_str() { "mihon" => manga::mihon(ui, f), "backup" => backup::chosen(ui, f), _ => connect::file(ui, f) } },
        _ => own::chosen(ui, what, files, false),
    }
}
/// A book, comic or source opened with Lumen from another app.
fn opened(ui: &AppWindow, files: Vec<PathBuf>) {
    let files: Vec<PathBuf> = files.into_iter().map(lumen::own::with_ending).collect();
    let ext = |f: &PathBuf| f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let (apk, files): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|f| ext(f) == "apk");
    if let Some(f) = apk.into_iter().next() { connect::file(ui, f); return; }
    // (a browser can hand it over without its ending)
    if let Some(f) = files.iter().find(|f| ext(f) == "torrent" || ext(f).is_empty() && addlink::is_torrent_file(f)) { return addlink::file(ui, f.clone()); }
    // A backup: Mihon's, or Lumen's own.
    let name = |f: &PathBuf| f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if let Some(f) = files.iter().find(|f| ext(f) == "tachibk" || name(f).ends_with(".proto.gz")) { read::show(ui, "manga"); return manga::mihon(ui, f.clone()); }
    if let Some(f) = files.iter().find(|f| ext(f) == "zip" && name(f).contains("lumen") && name(f).contains("backup")) { return backup::chosen(ui, f.clone()); }
    if let Some(f) = files.iter().find(|f| ext(f) == "opml") { return connect::file(ui, f.clone()); }
    if let Some(f) = files.iter().find(|f| ["m3u", "m3u8", "csv", "tsv"].contains(&ext(f).as_str())) { return lists::file(ui, f.clone()); }
    if let Some((f, kind)) = files.first().map(|f| (f.clone(), lumen::own::kind_of(f))).filter(|x| !x.1.is_empty()) { return own::play_file(ui, kind.into(), f, true); }
    let Some(section) = files.first().map(|f| if ["cbz", "cbr", "cb7", "cbt"].contains(&ext(f).as_str()) { "manga" } else { "book" }) else { return };
    read::show(ui, section);
    own::chosen(ui, section.into(), files, true);
}

/// Opens a library item the right way for what it is.
pub fn open_item(ui: &AppWindow, id: i64) {
    if id < 0 { return watch::open_ahead(ui, id); }
    let Some(engine) = ENGINE.get() else { return };
    let Some(it) = engine.app.db.item(id) else { return };
    if music::is_talk(&it) { music::play_talk(ui, id); return; }
    match it.section.as_str() {
        "" => player::open(ui.as_weak(), id),
        "music" => music::play_ids(ui, vec![id], 0, false),
        "audiobook" if it.is_audio => music::play_ids(ui, vec![id], 0, false),
        "manga" | "book" | "novel" | "comic" => reader::open(ui, id),
        _ => player::open(ui.as_weak(), id),
    }
}

thread_local! {
    /// What the button in the message at the bottom does.
    static TOAST_DO: std::cell::RefCell<Option<Box<dyn FnOnce(&AppWindow)>>> = const { std::cell::RefCell::new(None) };
    static TOAST_N: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A list for the screen.
pub fn model<T: Clone + 'static>(v: Vec<T>) -> slint::ModelRc<T> { slint::ModelRc::from(std::rc::Rc::new(slint::VecModel::from(v))) }

/// A short message at the bottom (Material snackbar), gone after 3 s.
pub fn toast(ui: slint::Weak<AppWindow>, msg: String) {
    if msg.is_empty() { return; }
    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { let msg = lumen::words::once(&msg); show_toast(&ui, &msg, "", None, lumen::words::time_to_read(&msg)); } });
}
/// A message with a button in it ("Undo"). It stays a bit longer.
pub fn toast_with(ui: slint::Weak<AppWindow>, msg: String, button: &'static str, act: impl FnOnce(&AppWindow) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { show_toast(&ui, &msg, button, Some(Box::new(act)), 7000); } });
}
/// The same, longer on the screen: something that costs money.
pub fn toast_long(ui: slint::Weak<AppWindow>, msg: String, button: &'static str, act: impl FnOnce(&AppWindow) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = ui.upgrade() { show_toast(&ui, &msg, button, Some(Box::new(act)), 14000); } });
}
fn show_toast(ui: &AppWindow, msg: &str, button: &str, act: Option<Box<dyn FnOnce(&AppWindow)>>, ms: u64) {
    let n = TOAST_N.with(|t| { t.set(t.get() + 1); t.get() });
    TOAST_DO.with(|t| *t.borrow_mut() = act);
    ui.set_toast_button(button.into());
    ui.set_toast(msg.into());
    let w = ui.as_weak();
    // Long enough to read it.
    slint::Timer::single_shot(std::time::Duration::from_millis(ms + 45 * (msg.chars().count() as u64).saturating_sub(45)), move || {
        if let Some(ui) = w.upgrade().filter(|_| TOAST_N.get() == n) { ui.set_toast("".into()); TOAST_DO.with(|t| *t.borrow_mut() = None); }
    });
}

/// "1:02:03" / "12:34".
pub fn fmt_duration(secs: f64) -> String {
    if !(secs.is_finite() && secs > 0.0) { return String::new(); }
    let s = secs.round() as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// What Android's Back closes, the page on top first: the order in which app.slint draws them, turned around (a test checks
/// that). Each says whether there was something to close. In another order Back closes a page you can't see.
#[allow(clippy::type_complexity)]
const BACK: [(&str, fn(&AppWindow) -> bool); 36] = [
    ("MenuSheet", |ui| ui.global::<MenuState>().get_open() && { menu::close(ui); true }),
    ("PlayPanel", |ui| !ui.global::<PlayerState>().get_open() && player::menu::back(ui)), // (which TV, for a song)
    ("ReportScreen", |ui| ui.global::<ReportState>().get_open() && { ui.global::<ReportState>().invoke_close(); true }),
    ("Dialog", |ui| {
        let (b, s) = (ui.global::<crate::Boxes>(), ui.global::<SettingsState>());
        if b.get_open() != "" { b.set_open("".into()); return true; }
        s.get_confirm_key() != "" && { s.set_confirm_key("".into()); true }
    }),
    ("SignInQuestion", |ui| ui.global::<AccountState>().get_ask() != "" && { ui.global::<AccountState>().invoke_later(); true }),
    ("AccountSheet", |ui| {
        let a = ui.global::<AccountState>();
        if a.get_leaving() != "" { a.set_leaving("".into()); return true; }
        a.get_open() != "" && { a.set_open("".into()); true }
    }),
    ("YtFilterSheet", |ui| ui.global::<YtPage>().get_open() && ui.global::<YtPage>().get_filtering() && { ui.global::<YtPage>().set_filtering(false); true }),
    ("PlayerScreen", |ui| ui.global::<PlayerState>().get_open() && { player::back(ui); true }),
    ("ConnectScreen", |ui| ui.global::<ConnectState>().get_open() && { ui.global::<ConnectState>().invoke_back(); true }),
    ("TrackSheet", |ui| tracking::back(ui)),
    ("FilterSheet", |ui| ui.global::<FilterState>().get_open() && { ui.global::<FilterState>().invoke_close(); true }),
    ("ExportSheet", |ui| ui.global::<ExportState>().get_open() && { ui.global::<ExportState>().set_open(false); true }),
    ("SongSheet", music::sheet_back),
    ("SongEditScreen", songedit::back),
    ("ReaderScreen", |ui| !ui.global::<NowState>().get_full() && reader::back(ui)),
    ("FullPlayer", music::now_back),
    ("ListScreen", |ui| ui.global::<ListState>().get_open() && { music::leave(ui); true }),
    ("MusicPageScreen", |ui| ui.global::<MusicPage>().get_open() && { ui.global::<MusicPage>().invoke_back(); true }),
    ("MusicSearchScreen", |ui| ui.global::<MusicSearchState>().get_open() && !ui.global::<DetailState>().get_open() && { ui.global::<MusicSearchState>().invoke_back(); true }),
    ("FindScreen", |ui| (ui.global::<PageState>().get_picking_cats() || ui.global::<FindState>().get_moving() || !ui.global::<PageState>().get_open()) && manga::back(ui)),
    ("ReadPageScreen", read::page_back),
    ("BookSearchScreen", |ui| ui.global::<BookSearchState>().get_open() && { ui.global::<BookSearchState>().invoke_back(); true }),
    ("DetailScreen", |ui| ui.global::<DetailState>().get_open() && { detail::close(ui); true }), // (those above it are opened from it)
    ("BrowseScreen", |ui| ui.global::<BrowseState>().get_open() && { ui.global::<BrowseState>().invoke_back(); true }),
    ("CatalogScreen", |ui| ui.global::<CatalogState>().get_open() && { ui.global::<CatalogState>().invoke_back(); true }),
    ("YtPageScreen", youtube::back),
    ("TesterScreen", |ui| ui.global::<TestState>().get_open() && (!ui.global::<SettingsState>().get_open() || ui.global::<StoreState>().get_on_top()) && { ui.global::<TestState>().invoke_back(); true }),
    ("SettingsScreen", |ui| ui.global::<SettingsState>().get_open() && !(ui.global::<StoreState>().get_open() && ui.global::<StoreState>().get_on_top()) && { ui.global::<SettingsState>().invoke_back(); true }),
    ("StoreScreen", |ui| ui.global::<StoreState>().get_open() && { ui.global::<StoreState>().invoke_back(); true }),
    ("AddScreen", |ui| ui.global::<AddState>().get_open() && { ui.global::<AddState>().invoke_back(); true }),
    ("PickScreen", pick::back),
    ("StorageScreen", |ui| ui.global::<StorageState>().get_open() && {
        let s = ui.global::<StorageState>();
        if s.get_kind() != "" { s.set_kind("".into()); } else { s.set_open(false); }
        true
    }),
    ("DownloadsScreen", |ui| ui.global::<DownloadsState>().get_open_page() && { ui.global::<DownloadsState>().set_open_page(false); true }),
    ("ExploreScreen", explore::back),
    ("GridScreen", |ui| ui.global::<GridState>().get_open() && { ui.global::<GridState>().set_open(false); true }),
    ("SearchScreen", |ui| ui.global::<SearchState>().get_open() && { discover::close(ui); true }),
];

#[cfg(test)]
mod tests {
    /// The wall between YouTube and movies, shows and files: only `wall` in player.rs says which of the two is in the player, and
    /// without YouTube there's no watch page and no small video (they can't be set, they follow from it).
    #[test]
    fn a_movie_never_plays_on_youtubes_page() {
        let slint = include_str!("../ui/player.slint");
        for l in ["out property <bool> page: root.yt && root.as-page;", "out property <bool> small: root.yt && root.as-small;", "out property <bool> can-shrink: root.yt && root.as-can-shrink;"] { assert!(slint.contains(&format!("    {l}")), "{l}"); }
        let set = concat!("set_", "yt(");
        for (name, src) in [("player", include_str!("player.rs")), ("youtube", include_str!("youtube.rs")), ("cast", include_str!("cast.rs")), ("discover", include_str!("discover.rs")), ("lib", include_str!("lib.rs"))] {
            assert_eq!(src.matches(set).count(), (name == "player") as usize, "{name}.rs moves the wall");
        }
        let p = include_str!("player.rs");
        for f in ["pub fn show_loading(", "fn open_as(", "pub fn remote("] { let at = p.find(f).unwrap(); let end = p[at..].find("\n}\n").unwrap(); assert!(p[at..at + end].contains("wall("), "{f} opens a video without the wall"); }
    }
    /// The player is see-through: the picture is drawn underneath it. A page that isn't in the box for pages (app.slint) lies over the
    /// movie, as "Pick for me" did. Only these may be outside of it.
    #[test]
    fn no_page_lies_over_a_video() {
        const MAY: [&str; 12] = ["PlayerScreen", "YtFilterSheet", "AccountSheet", "SignInQuestion", "Dialog", "WelcomeScreen", "ReportScreen", "PlayPanel", "MenuSheet", "Rectangle", "SpaceScreen", "Glow"];
        let ui = include_str!("../ui/app.slint");
        let from = ui.find("    // Every page goes in here").expect("the box for pages");
        let len = ui[from..].find("\n    }\n").expect("its end");
        assert!(ui[from..from + len].contains("visible: !PlayerState.open;"));
        assert!(ui[from..from + len].contains("PickScreen {"));
        for line in ui[from + len..].lines().filter(|l| l.starts_with("    if ")) {
            let what = line.rsplit_once(": ").filter(|x| x.1.trim_end().ends_with('{')).map(|x| x.1).or_else(|| line.split_once(": ").map(|x| x.1)).unwrap_or("");
            let what = line.split(": ").find(|p| p.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && p.contains('{')).unwrap_or(what);
            let what = what.split([' ', '{']).next().unwrap_or("");
            assert!(MAY.contains(&what), "{what} isn't in the box for pages in app.slint: it would lie over a video");
        }
    }

    /// Back closes what's on top. The search under "Now playing" was closed instead of that, and it looked as if Back did nothing.
    #[test]
    fn back_goes_from_the_top_down() {
        let ui = include_str!("../ui/app.slint");
        let from = ui.find("if SearchState.open: SearchScreen {").expect("the first page");
        let mut drawn: Vec<&str> = vec![];
        for line in ui[from..].lines() {
            let l = line.trim();
            if !l.starts_with("if ") { continue; }
            let Some(what) = l.split(": ").find_map(|p| { let n = p.split([' ', '{']).next()?; (p.contains('{') && n.chars().next()?.is_ascii_uppercase()).then_some(n) }) else { continue };
            if !["Rectangle", "MiniPlayer", "SmallVideo", "CastBar", "YtWatchPanel", "Label", "SpaceScreen", "WelcomeScreen", "ListenScreen"].contains(&what) && !drawn.contains(&what) { drawn.push(what); }
        }
        // (a title page is drawn above these, but makes way for them: they're opened from it)
        let back: Vec<&str> = super::BACK.iter().map(|b| b.0).rev().collect();
        for d in &drawn { assert!(back.contains(d), "Back doesn't know {d} (BACK in lib.rs)"); }
        let but = |l: &[&str]| l.iter().filter(|x| **x != "DetailScreen").map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(but(&back), but(&drawn), "Back, turned around, isn't the order in which the pages lie on each other");
    }

    /// Every question on the screen goes away with Back. (Its page went, with the question, when that was kept inside the page.)
    #[test]
    fn back_closes_every_question() {
        let known = ["Boxes.open == ", "SettingsState.confirm-key", "AccountState.leaving", "DetailState.removing", "NowState.asking", "PageState.picking-cats", "FindState.confirm"];
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/ui")).unwrap().flatten() {
            for l in std::fs::read_to_string(f.path()).unwrap_or_default().lines().filter(|l| l.trim().starts_with("if ") && l.contains(": Dialog {")) {
                assert!(known.iter().any(|k| l.contains(k)), "{}: Back doesn't close this one: {}", f.path().display(), l.trim());
            }
        }
    }

    /// What lies under a full page isn't drawn (`covered` in app.slint). A new page that isn't in there costs the phone twice the work.
    #[test]
    fn pages_hide_what_is_under_them() {
        let ui = include_str!("../ui/app.slint");
        let covered = { let a = ui.find("property <bool> over:").unwrap(); &ui[a..a + ui[a..].find("// While the player is open").unwrap()] };
        let from = ui.find("    // Every page goes in here").unwrap();
        let mut n = 0;
        for l in ui[from..from + ui[from..].find("\n    }\n").unwrap()].lines().map(str::trim).filter(|l| l.starts_with("if ") && l.contains("Screen {")) {
            let state = l[3..].split([' ', ':']).next().unwrap().trim_start_matches('(');
            assert!(covered.contains(state), "{state} isn't in `covered` (app.slint)");
            n += 1;
        }
        assert!(n > 20, "{n} pages");
    }
}

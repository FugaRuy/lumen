//! Lumen for Android: native screens (Slint), the Lumen engine running in-process.
//! `run` is shared by the Android entry point (`android.rs`) and the desktop preview.

slint::include_modules!();

pub mod addlink;
pub mod detail;
pub mod discover;
pub mod downloads;
pub mod settings;
pub mod storage;
pub mod images;
pub mod jvm;
pub mod music;
pub mod mpv;
pub mod player;
pub mod read;
pub mod reader;
pub mod video;
pub mod watch;
#[cfg(target_os = "android")]
mod android;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// The engine, once it has started (it starts in the background so the window shows at once).
pub static ENGINE: OnceLock<Arc<lumen::Embedded>> = OnceLock::new();
static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn rt() -> &'static tokio::runtime::Runtime {
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("lumen").build().expect("tokio"))
}

/// Starts the engine (if not yet) and waits for it.
pub async fn engine(data: PathBuf) -> anyhow::Result<Arc<lumen::Embedded>> {
    if let Some(e) = ENGINE.get() { return Ok(e.clone()); }
    let e = Arc::new(lumen::Embedded::start(data).await?);
    let _ = ENGINE.set(e.clone());
    Ok(ENGINE.get().unwrap().clone())
}

static WINDOW: std::sync::Mutex<Option<slint::Weak<AppWindow>>> = std::sync::Mutex::new(None);

/// Opens an item in the player from another thread (tests, "open with" links).
pub fn open_player_from_outside(id: i64) {
    if let Some(w) = WINDOW.lock().unwrap().clone() { player::open(w, id); }
}

/// Builds the window, wires it to the engine and runs until the app is closed.
pub fn run(data: PathBuf) -> anyhow::Result<()> {
    let ui = AppWindow::new()?;
    *WINDOW.lock().unwrap() = Some(ui.as_weak());
    wire(&ui);
    jvm::give_ffmpeg_java_vm();
    player::setup(&ui);
    detail::wire(&ui);
    discover::wire(&ui);
    downloads::wire(&ui);
    storage::wire(&ui);
    addlink::wire(&ui);
    settings::wire(&ui);
    music::wire(&ui);
    read::wire(&ui);
    reader::wire(&ui);
    let weak = ui.as_weak();
    rt().spawn(async move {
        match engine(data).await {
            Ok(_) => {
                let w = weak.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { settings::apply_look(&ui); } });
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
            if let Some(ui) = weak.upgrade() { detail::open(&ui, c.id as i64); }
        } else { player::open(weak.clone(), c.id as i64); }
    });
    let weak = ui.as_weak();
    ui.on_back(move || {
        // Android's back gesture: close a sheet → leave the player → back to Watch → (else) leave the app.
        let Some(ui) = weak.upgrade() else { return false };
        let ps = ui.global::<PlayerState>();
        if ps.get_open() {
            if !ps.get_sheet().is_empty() { ps.set_sheet("".into()); } else { player::close(&ui); }
            return true;
        }
        if read::back(&ui) { return true; }
        if music::back(&ui) { return true; }
        if ui.global::<DetailState>().get_open() { detail::close(&ui); return true; }
        if ui.global::<AddState>().get_open() { ui.global::<AddState>().invoke_back(); return true; }
        if ui.global::<StorageState>().get_open() { ui.global::<StorageState>().set_open(false); return true; }
        if ui.global::<SettingsState>().get_open() { ui.global::<SettingsState>().invoke_back(); return true; }
        if ui.global::<GridState>().get_open() { ui.global::<GridState>().set_open(false); return true; }
        if ui.global::<SearchState>().get_open() { discover::close(&ui); return true; }
        if ui.get_tab() != 0 { ui.set_tab(0); return true; }
        false
    });
    let weak = ui.as_weak();
    ui.on_see_all(move |k| { if let Some(ui) = weak.upgrade() { watch::see_all(&ui, k.to_string()); } });
    let gs = ui.global::<GridState>();
    let weak = ui.as_weak();
    gs.on_back(move || { if let Some(ui) = weak.upgrade() { ui.global::<GridState>().set_open(false); } });
    let weak = ui.as_weak();
    gs.on_open_card(move |c| { if let Some(ui) = weak.upgrade() { ui.invoke_open_card(c); } });
    let weak = ui.as_weak();
    ui.on_tab_reselected(move |t| { if t == 0 { watch::refresh(weak.clone()); } });
    let weak = ui.as_weak();
    ui.on_tab_changed(move |t| {
        let Some(ui) = weak.upgrade() else { return };
        match t { 0 => watch::refresh(ui.as_weak()), 1 => music::refresh(&ui), 2 => read::refresh(&ui), 3 => downloads::show(&ui), _ => {} }
    });
    let weak = ui.as_weak();
    ui.on_search(move || { if let Some(ui) = weak.upgrade() { discover::open(&ui); } });
    let weak = ui.as_weak();
    ui.on_settings(move || { if let Some(ui) = weak.upgrade() { settings::open(&ui); } });
    // A link shared to Lumen from another app (or a magnet link tapped in the browser).
    let weak = ui.as_weak();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(1500), move || {
        let Some(ui) = weak.upgrade() else { return };
        if let Some(link) = jvm::shared_link() { addlink::open(&ui, link); }
    });
    std::mem::forget(t);
}

/// Opens a library item the right way for what it is.
pub fn open_item(ui: &AppWindow, id: i64) {
    let Some(engine) = ENGINE.get() else { return };
    let Some(it) = engine.app.db.item(id) else { return };
    match it.section.as_str() {
        "" => player::open(ui.as_weak(), id),
        "music" => music::play_ids(ui, vec![id], 0, false),
        "audiobook" if it.is_audio => music::play_ids(ui, vec![id], 0, false),
        "manga" | "book" | "novel" | "comic" => reader::open(ui, id),
        _ => player::open(ui.as_weak(), id),
    }
}

/// A short message at the bottom (Material snackbar), gone after 3 s.
pub fn toast(ui: slint::Weak<AppWindow>, msg: String) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui.upgrade() {
            ui.set_toast(msg.clone().into());
            let w = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_secs(3), move || {
                if let Some(ui) = w.upgrade() { if ui.get_toast() == msg.as_str() { ui.set_toast("".into()); } }
            });
        }
    });
}

/// "1:02:03" / "12:34".
pub fn fmt_duration(secs: f64) -> String {
    if !(secs.is_finite() && secs > 0.0) { return String::new(); }
    let s = secs.round() as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

//! Settings → Backup: save the library to Downloads, bring one back, and an automatic weekly copy.

use crate::{AppWindow, SettingsState};
use serde_json::json;
use slint::{ComponentHandle, Weak};
use std::path::{Path, PathBuf};
use parking_lot::Mutex;

const DAY: i64 = 86_400;
/// The file waiting for a yes to "Restore this backup?".
static CHOSEN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Makes a backup and puts it in Downloads/Lumen. Returns its size.
async fn make(auto: bool) -> anyhow::Result<u64> {
    let app = crate::ENGINE.get().ok_or_else(|| anyhow::anyhow!("Lumen is still starting"))?.app.clone();
    tokio::task::spawn_blocking(move || {
        let b = lumen::backup::create(&app)?;
        let name = if auto { "Lumen automatic backup.zip".to_string() } else { format!("Lumen backup {}.zip", lumen::clock::stamp().split(' ').next().unwrap_or("")) };
        let r = crate::jvm::save_to_downloads(&b.path, "", &name);
        let _ = std::fs::remove_file(&b.path);
        r.map(|_| b.size)
    }).await?
}

fn saved() { crate::settings::keep("last_backup", json!(lumen::db::now())); }

/// "Back up now".
pub fn now(ui: &AppWindow) {
    ui.global::<SettingsState>().set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        match make(false).await {
            Ok(n) => { saved(); crate::toast(w.clone(), format!("Saved in Downloads → Lumen ({})", lumen::measure::size(n))); }
            Err(e) => crate::toast(w.clone(), format!("Couldn't back up: {}", lumen::words::clear(&format!("{e:#}")))),
        }
        crate::settings::reload(w);
    });
}

/// Once a day, quietly, when that's turned on. A failure shows on the Backup page's date, and it tries again next time.
pub fn auto() {
    static GOING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::Relaxed;
    let l = crate::settings::local();
    if GOING.load(Relaxed) || crate::space::inside() || l["auto_backup"] == false || lumen::clock::ago(l["last_auto_backup"].as_i64().unwrap_or(0)) < DAY { return; }
    let Some(e) = crate::ENGINE.get() else { return };
    // Nothing worth keeping yet (a fresh install must not replace a good backup with an empty one).
    if e.app.db.sources().map(|s| s.is_empty()).unwrap_or(true) { return; }
    GOING.store(true, Relaxed);
    crate::rt().spawn(async {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await; // not while the app is starting
        match make(true).await {
            Ok(_) => { crate::settings::keep("last_auto_backup", json!(lumen::db::now())); saved(); }
            Err(e) => eprintln!("automatic backup: {e:#}"),
        }
        GOING.store(false, Relaxed);
    });
}

/// The podcasts you follow, as a file in Downloads that other podcast apps read.
pub fn podcasts() -> anyhow::Result<()> {
    let app = &crate::ENGINE.get().ok_or_else(|| anyhow::anyhow!("Lumen is still starting"))?.app;
    let f = app.data.join("tmp").join("Podcasts.opml");
    std::fs::create_dir_all(app.data.join("tmp"))?;
    std::fs::write(&f, lumen::news::write_opml(app).unwrap_or_default())?;
    let r = crate::jvm::save_to_downloads(&f, "", "Podcasts.opml");
    let _ = std::fs::remove_file(&f);
    r
}

/// "Restore": choose a file; `chosen` gets it.
pub fn choose() { crate::jvm::pick_files("backup", false); }

pub fn take(path: PathBuf) { *CHOSEN.lock() = Some(path); }
/// Before a new version: a backup, and only then the download.
pub fn before_update(ui: &AppWindow, url: String) {
    ui.global::<SettingsState>().set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        match make(false).await {
            Ok(_) => { saved(); crate::toast(w.clone(), "Backup saved. The download opens in your browser.".into()); crate::jvm::open_url(&url); }
            Err(e) => crate::toast(w.clone(), format!("Couldn't back up, so nothing was opened: {}", lumen::words::clear(&format!("{e:#}")))),
        }
        crate::settings::reload(w);
    });
}

/// A file was chosen: ask before replacing anything.
pub fn chosen(ui: &AppWindow, path: PathBuf) {
    if crate::welcome::chosen(ui, &path) { return; }
    let w = ui.as_weak();
    match lumen::backup::about(&path) {
        Ok(a) => {
            *CHOSEN.lock() = Some(path);
            ask(ui, "restore-yes", "Restore this backup?", &format!("From {}, with {} in it. It replaces the library and settings on this phone, and Lumen restarts. Files you've downloaded stay. You can undo it afterwards.", lumen::clock::day(a.created), if a.items == 1 { "1 title".to_string() } else { format!("{} titles", a.items) }), "Restore");
        }
        Err(e) => { done_with(&path); crate::toast(w, e.to_string()); }
    }
}

pub fn ask(ui: &AppWindow, key: &str, title: &str, body: &str, yes: &str) {
    let ss = ui.global::<SettingsState>();
    ss.set_confirm_key(key.into());
    ss.set_confirm_title(title.into());
    ss.set_confirm_body(body.into());
    ss.set_confirm_yes(yes.into());
}

/// The picker's copy isn't needed any more (on the phone only: elsewhere it's the file itself).
fn done_with(p: &Path) { if cfg!(target_os = "android") { let _ = std::fs::remove_file(p); } }

fn restart_after(w: Weak<AppWindow>, what: &'static str, f: impl FnOnce(&lumen::App) -> anyhow::Result<()> + Send + 'static) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    crate::rt().spawn(async move {
        let r = tokio::task::spawn_blocking(move || f(&engine.app)).await.map_err(anyhow::Error::from).and_then(|r| r);
        match r {
            Ok(()) => { crate::toast(w, format!("{what}. Lumen is restarting…")); tokio::time::sleep(std::time::Duration::from_millis(1200)).await; crate::jvm::restart(); }
            Err(e) => { crate::toast(w.clone(), lumen::words::clear(&format!("{e:#}"))); crate::settings::reload(w); }
        }
    });
}

/// A yes to "Restore this backup?".
pub fn restore(ui: &AppWindow) {
    let Some(p) = CHOSEN.lock().take() else { return };
    ui.global::<SettingsState>().set_busy(true);
    restart_after(ui.as_weak(), "Restored", move |app| { let r = lumen::backup::stage(app, &p); done_with(&p); r });
}

pub fn undo(ui: &AppWindow) {
    ui.global::<SettingsState>().set_busy(true);
    restart_after(ui.as_weak(), "Going back", lumen::backup::stage_undo);
}

/// Downloads again what was on the phone when the backup was made.
pub fn redownload(ui: &AppWindow) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let ids = lumen::backup::missing(&engine.app);
        match engine.call("POST", "/api/items/bulk", Some(json!({ "ids": ids, "action": "download" }))).await {
            Ok(r) => { lumen::backup::clear_missing(&engine.app); crate::toast(w.clone(), format!("Downloading {} again. See Downloads", r["count"])); }
            Err(e) => crate::toast(w.clone(), format!("Couldn't start: {e}")),
        }
        crate::settings::reload(w);
    });
}

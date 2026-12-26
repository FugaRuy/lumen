//! Settings → Backup: save the library to Downloads, bring one back, and an automatic weekly copy.

use crate::{AppWindow, SettingsState};
use serde_json::json;
use slint::{ComponentHandle, Weak};
use std::path::{Path, PathBuf};
use parking_lot::Mutex;

const DAY: i64 = 86_400;
/// The file waiting for a yes to "Restore this backup?".
static CHOSEN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// "23 Dec 2026" from a time in seconds (UTC).
pub fn date(t: i64) -> String {
    let (y, m, d) = civil(t);
    format!("{d} {} {y}", ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][m as usize - 1])
}
fn civil(t: i64) -> (i64, i64, i64) {
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}

/// Makes a backup and puts it in Downloads/Lumen. Returns its size.
async fn make(auto: bool) -> anyhow::Result<u64> {
    let app = crate::ENGINE.get().ok_or_else(|| anyhow::anyhow!("Lumen is still starting"))?.app.clone();
    tokio::task::spawn_blocking(move || {
        let b = lumen::backup::create(&app)?;
        let (y, m, d) = civil(lumen::db::now());
        let name = if auto { "Lumen automatic backup.zip".to_string() } else { format!("Lumen backup {y}-{m:02}-{d:02}.zip") };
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
            Ok(n) => { saved(); crate::toast(w.clone(), format!("Saved in Downloads → Lumen ({})", crate::downloads::size(n))); }
            Err(e) => crate::toast(w.clone(), format!("Couldn't back up: {e}")),
        }
        crate::settings::reload(w);
    });
}

/// Once a day, quietly, when that's turned on. A failure shows on the Backup page's date, and it tries again next time.
pub fn auto() {
    static GOING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::Relaxed;
    let l = crate::settings::local();
    if GOING.load(Relaxed) || crate::space::inside() || l["auto_backup"] == false || lumen::db::now() - l["last_auto_backup"].as_i64().unwrap_or(0) < DAY { return; }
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

/// "Restore": choose a file; `chosen` gets it.
pub fn choose() { crate::jvm::pick_files("backup", false); }

pub fn take(path: PathBuf) { *CHOSEN.lock() = Some(path); }
/// "2026-12-24 18.05", for the name of a file.
pub fn stamp() -> String {
    let t = lumen::db::now();
    let (y, m, d) = civil(t);
    // SAFETY: both only write into the values given to them.
    let l = unsafe { let now = t as libc::time_t; let mut l: libc::tm = std::mem::zeroed(); libc::localtime_r(&now, &mut l); l };
    format!("{y}-{m:02}-{d:02} {:02}.{:02}.{:02}", l.tm_hour, l.tm_min, l.tm_sec)
}
/// Before a new version: a backup, and only then the download.
pub fn before_update(ui: &AppWindow, url: String) {
    ui.global::<SettingsState>().set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        match make(false).await {
            Ok(_) => { saved(); crate::toast(w.clone(), "Backup saved. The download opens in your browser.".into()); crate::jvm::open_url(&url); }
            Err(e) => crate::toast(w.clone(), format!("Couldn't back up, so nothing was opened: {e}")),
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
            ask(ui, "restore-yes", "Restore this backup?", &format!("From {}, with {} in it. It replaces the library and settings on this phone, and Lumen restarts. Files you've downloaded stay. You can undo it afterwards.", date(a.created), if a.items == 1 { "1 title".to_string() } else { format!("{} titles", a.items) }), "Restore");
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
            Ok(()) => { crate::toast(w, format!("{what} — Lumen is restarting…")); tokio::time::sleep(std::time::Duration::from_millis(1200)).await; crate::jvm::restart(); }
            Err(e) => { crate::toast(w.clone(), format!("{e}")); crate::settings::reload(w); }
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
            Ok(r) => { lumen::backup::clear_missing(&engine.app); crate::toast(w.clone(), format!("Downloading {} again — see Downloads", r["count"])); }
            Err(e) => crate::toast(w.clone(), format!("Couldn't start: {e}")),
        }
        crate::settings::reload(w);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        assert_eq!(super::date(0), "1 Jan 1970");
        assert_eq!(super::date(1_798_035_600), "23 Dec 2026");
        assert_eq!(super::date(1_709_164_800), "29 Feb 2024");
    }
}

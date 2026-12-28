//! "Undo" after something was removed. While it's being removed, the database notes how to put every row back, and
//! Lumen's own files go into a bin next to where they were instead of being deleted. The bin is emptied after a minute, or
//! at the next start.
use crate::App;
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering::Relaxed}, time::Duration};

/// How long "Undo" is possible.
pub const FOR: Duration = Duration::from_secs(60);
/// What can be put back. (Torrents have their own data in the torrent engine: those ask before they go.)
const TABLES: [&str; 13] = ["sources", "items", "playlists", "playlist_items", "addons", "catalogs", "mcats", "mcat_items", "msources", "mrepos", "xstores", "xapks", "seen"];

struct Step { id: u64, sql: Vec<String>, files: Vec<(PathBuf, PathBuf)> }
static STEPS: Mutex<Vec<Step>> = Mutex::new(Vec::new());
/// Files put in the bin since `begin` (bin, where it was); None = nothing is being noted.
static OPEN: Mutex<Option<Vec<(PathBuf, PathBuf)>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn journal(app: &App) -> PathBuf { app.data.join("bin.json") }

fn columns(c: &Connection, table: &str) -> Vec<String> {
    c.prepare(&format!("PRAGMA table_info({table})")).and_then(|mut s| s.query_map([], |r| r.get::<_, String>(1)).map(|m| m.filter_map(|x| x.ok()).collect())).unwrap_or_default()
}

/// The triggers that write down the way back for every row that changes.
fn notes(c: &Connection) -> String {
    let mut s = String::from("CREATE TEMP TABLE IF NOT EXISTS undolog(n INTEGER PRIMARY KEY, sql TEXT NOT NULL); DELETE FROM undolog;");
    for t in TABLES {
        let cols = columns(c, t);
        if cols.is_empty() { continue; }
        let names = cols.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(",");
        let old = cols.iter().map(|x| format!("quote(old.\"{x}\")")).collect::<Vec<_>>().join("||','||");
        s += &format!(
            "CREATE TEMP TRIGGER undo_{t}_d AFTER DELETE ON main.{t} BEGIN INSERT INTO undolog(sql) VALUES('INSERT OR REPLACE INTO {t}(rowid,{names}) VALUES('||old.rowid||','||{old}||')'); END;
             CREATE TEMP TRIGGER undo_{t}_u AFTER UPDATE ON main.{t} BEGIN INSERT INTO undolog(sql) VALUES('INSERT OR REPLACE INTO {t}(rowid,{names}) VALUES('||old.rowid||','||{old}||')'); END;
             CREATE TEMP TRIGGER undo_{t}_i AFTER INSERT ON main.{t} BEGIN INSERT INTO undolog(sql) VALUES('DELETE FROM {t} WHERE rowid='||new.rowid); END;");
    }
    s
}
fn stop_notes(c: &Connection) {
    let s: String = TABLES.iter().flat_map(|t| ["d", "u", "i"].map(|k| format!("DROP TRIGGER IF EXISTS temp.undo_{t}_{k};"))).collect();
    let _ = c.execute_batch(&s);
}

/// From here on everything that's removed can come back. Always followed by `end`.
pub fn begin(app: &App) {
    let mut o = OPEN.lock();
    let c = app.db.conn();
    stop_notes(&c);
    let s = notes(&c);
    if let Err(e) = c.execute_batch(&s) { eprintln!("undo: {e}"); stop_notes(&c); return; }
    *o = Some(vec![]);
}

/// The number to undo it with, or None when nothing changed.
pub fn end(app: &App) -> Option<u64> {
    let files = OPEN.lock().take()?;
    let sql: Vec<String> = {
        let c = app.db.conn();
        stop_notes(&c);
        let l = c.prepare("SELECT sql FROM undolog ORDER BY n DESC").and_then(|mut s| s.query_map([], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect())).unwrap_or_default();
        let _ = c.execute("DELETE FROM undolog", []);
        l
    };
    if sql.is_empty() && files.is_empty() { return None; }
    let id = NEXT.fetch_add(1, Relaxed);
    STEPS.lock().push(Step { id, sql, files });
    write_journal(app);
    let app = app.clone();
    std::thread::spawn(move || { std::thread::sleep(FOR); forget(&app, id); });
    Some(id)
}

/// Takes something back.
pub fn back(app: &App, id: u64) -> Result<()> {
    let step = {
        let mut l = STEPS.lock();
        let i = l.iter().position(|s| s.id == id).ok_or_else(|| anyhow!("That's too long ago to undo"))?;
        l.remove(i)
    };
    for (bin, was) in &step.files { if !was.exists() { let _ = std::fs::rename(bin, was); } else { remove(bin); } }
    let r = (|| -> Result<()> {
        let mut c = app.db.conn();
        let tx = c.transaction()?;
        let _ = tx.execute_batch("PRAGMA defer_foreign_keys=ON");
        for s in &step.sql { tx.execute(s, [])?; }
        tx.commit()?;
        Ok(())
    })();
    crate::manga::sources_changed();
    write_journal(app);
    if r.is_ok() { crate::jobs::resume(app); } // (what was still coming in goes on)
    r
}

/// Deletes a file or folder of Lumen's own: into the bin when it can still be undone, else for good.
pub fn delete(p: &Path) -> bool {
    let mut o = OPEN.lock();
    if let (Some(l), Some(dir), Some(name)) = (o.as_mut(), p.parent(), p.file_name()) {
        let bin = dir.join(format!(".bin-{}-{}-{}", NEXT.load(Relaxed), l.len(), name.to_string_lossy().chars().take(80).collect::<String>()));
        if std::fs::rename(p, &bin).is_ok() { l.push((bin, p.to_path_buf())); return true; }
    }
    drop(o);
    remove(p)
}
fn remove(p: &Path) -> bool {
    let ok = if p.is_dir() { std::fs::remove_dir_all(p).is_ok() } else { std::fs::remove_file(p).is_ok() || !p.exists() };
    // The folder of a title that has nothing in it any more goes too: its name was still there for anyone to see. (Only inside
    // Lumen's own folder, never the first ones in it, "Music" or "Movies"; and only when it's really empty.)
    let root = ROOT.read().clone();
    let mut d = p.parent();
    while let Some(x) = d.filter(|x| ok && !root.as_os_str().is_empty() && x.strip_prefix(&root).is_ok_and(|r| r.components().count() >= 2)) {
        if std::fs::remove_dir(x).is_err() { break; }
        d = x.parent();
    }
    ok
}
/// Lumen's own folder for downloads.
static ROOT: parking_lot::RwLock<PathBuf> = parking_lot::RwLock::new(PathBuf::new());
pub fn root(dir: &str) { *ROOT.write() = PathBuf::from(dir); }

fn forget(app: &App, id: u64) {
    let step = { let mut l = STEPS.lock(); l.iter().position(|s| s.id == id).map(|i| l.remove(i)) };
    if let Some(s) = step { for (bin, _) in &s.files { remove(bin); } write_journal(app); }
}

/// The bin's contents are written down, so nothing stays behind when the app closes in between.
fn write_journal(app: &App) {
    let l: Vec<Value> = STEPS.lock().iter().flat_map(|s| s.files.iter().map(|f| json!(f.0.to_string_lossy()))).collect();
    if l.is_empty() { let _ = std::fs::remove_file(journal(app)); } else { let _ = crate::write_whole(&journal(app), json!(l).to_string()); }
}

/// At the start: empties what was left in the bin.
pub fn init(app: &App) {
    root(&app.settings().media_dir);
    let Some(l) = std::fs::read(journal(app)).ok().and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok()) else { return };
    for f in l { let p = PathBuf::from(f); if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".bin-")) { remove(&p); } }
    let _ = std::fs::remove_file(journal(app));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back() {
        let app = crate::test_app();
        let one = |q: &str| app.db.conn().query_row(q, [], |r| r.get::<_, String>(0)).unwrap_or_default();
        let sid = app.db.upsert_section_source("book", "lumen:books", "Books", "shelf", "", "", "").unwrap();
        let f = app.data.join("a book.epub");
        std::fs::write(&f, "text").unwrap();
        let e = crate::db::Entry { url: "https://x/a.epub".into(), title: "It's \"quoted\"".into(), ..Default::default() };
        let (id, _) = app.db.insert_reading(sid, "book", &e, "x").unwrap();
        app.db.set_done(id, &f.to_string_lossy(), &json!([]), false);
        app.db.set_progress(id, 12.5, Some(100.0));
        // its download
        begin(&app);
        assert!(delete(&f));
        app.db.clear_file(id);
        let n = end(&app).unwrap();
        assert!(!f.exists() && journal(&app).exists());
        assert_eq!(app.db.item(id).unwrap().status, "remote");
        back(&app, n).unwrap();
        let it = app.db.item(id).unwrap();
        assert_eq!((it.status.as_str(), it.position, it.title.as_str()), ("done", 12.5, "It's \"quoted\""));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "text");
        assert!(back(&app, n).is_err() && !journal(&app).exists());
        // the whole shelf
        begin(&app);
        app.db.delete_source(sid).unwrap();
        let n = end(&app).unwrap();
        assert!(app.db.item(id).is_none() && app.db.source(sid).is_none());
        back(&app, n).unwrap();
        assert_eq!(app.db.item(id).unwrap().source_title, "Books");
        assert_eq!(one("SELECT title FROM sources WHERE url='lumen:books'"), "Books");
        // nothing removed: nothing to undo; and outside of it a file is really gone
        begin(&app);
        assert_eq!(end(&app), None);
        assert!(delete(&f) && !f.exists());
        // left in the bin when the app closed: gone at the next start
        std::fs::write(&f, "text").unwrap();
        begin(&app);
        delete(&f);
        end(&app).unwrap();
        let bins = || std::fs::read_dir(&app.data).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".bin-")).count();
        assert_eq!(bins(), 1);
        init(&app);
        assert_eq!(bins(), 0);
    }
}

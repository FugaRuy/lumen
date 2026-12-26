//! What happens when the library file is damaged (a phone that switched off while writing, storage going bad): Lumen used to
//! say one sentence and stay empty. Now it repairs what can be read, or takes its own copy of yesterday, and says so.
use crate::db::{now, Db};
use crate::App;
use anyhow::{anyhow, Result};
use rusqlite::{types::Value as Sql, Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What to tell you after the start (once).
static SAID: parking_lot::Mutex<Option<String>> = parking_lot::Mutex::new(None);
pub fn said() -> Option<String> { SAID.lock().take() }

fn copy_of(path: &Path) -> PathBuf { path.with_extension("safe.db") }
fn damaged_of(path: &Path) -> PathBuf { path.with_extension("damaged.db") }
fn mark_of(path: &Path) -> PathBuf { path.with_extension("bad") }
fn with(path: &Path, end: &str) -> PathBuf { PathBuf::from(format!("{}{end}", path.display())) }

fn broken(e: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    e.chain().any(|c| matches!(c.downcast_ref::<rusqlite::Error>(), Some(rusqlite::Error::SqliteFailure(f, _)) if matches!(f.code, DatabaseCorrupt | NotADatabase)))
}
/// Can the things be read that Lumen can't do without?
fn usable(c: &Connection) -> rusqlite::Result<()> {
    c.query_row("SELECT COUNT(*), MAX(id) FROM items", [], |_| Ok(()))?;
    c.query_row("SELECT COUNT(*), MAX(LENGTH(value)) FROM settings", [], |_| Ok(()))?;
    c.query_row("SELECT COUNT(*), MAX(LENGTH(title)) FROM sources", [], |_| Ok(()))
}
fn healthy(path: &Path) -> bool {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).is_ok_and(|c| c.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0)).is_ok_and(|r| r == "ok"))
}

/// Opens the library; a damaged one is repaired first.
pub fn open(path: &Path) -> Result<Db> {
    let doubt = mark_of(path).exists();
    // Empty or gone while there's a copy of yesterday: that's not a new Lumen, that's one that lost its file.
    let gone = std::fs::metadata(path).map_or(0, |m| m.len()) == 0 && std::fs::metadata(with(path, "-wal")).map_or(0, |m| m.len()) == 0 && copy_of(path).exists();
    if !gone && (!doubt || healthy(path)) {
        let _ = std::fs::remove_file(mark_of(path));
        match Db::open(path) {
            Ok(d) => { let ok = usable(&d.conn()); match ok { Ok(()) => return Ok(d), Err(e) => { let e = anyhow::Error::from(e); if !broken(&e) { return Err(e); } } } }
            Err(e) if broken(&e) => {}
            Err(e) => return Err(e),
        }
    }
    eprintln!("library: damaged, repairing");
    let old = damaged_of(path);
    for end in ["", "-wal", "-shm"] {
        let (a, b) = (with(path, end), with(&old, end));
        let _ = std::fs::remove_file(&b);
        if a.exists() { std::fs::rename(&a, &b)?; }
    }
    let _ = std::fs::remove_file(mark_of(path));
    let copy = copy_of(path);
    let count = |p: &Path| Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY).ok().and_then(|c| c.query_row("SELECT (SELECT COUNT(*) FROM items) + (SELECT COUNT(*) FROM sources)", [], |r| r.get::<_, i64>(0)).ok()).unwrap_or(-1);
    let made = path.with_extension("new.db");
    let _ = std::fs::remove_file(&made);
    let got = match read_out(&old, &made) { Ok(()) if healthy(&made) => count(&made), Ok(()) => -1, Err(e) => { eprintln!("library: nothing to read: {e:#}"); -1 } };
    let have = if copy.exists() && healthy(&copy) { count(&copy) } else { -1 };
    // What's in the file itself is newer; the copy is better when much of the file is gone.
    let words = if got > 0 && got as f64 >= have as f64 * 0.95 {
        std::fs::rename(&made, path)?;
        "Your library was damaged, and Lumen repaired it. Is something missing? Settings → Backup puts back a backup".to_string()
    } else if have > 0 {
        let when = std::fs::metadata(&copy).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() / 3600).unwrap_or(0);
        std::fs::copy(&copy, path)?;
        format!("Your library was damaged. Lumen put back its own copy from {}", match when { 0 => "less than an hour ago".into(), 1 => "an hour ago".into(), h if h < 36 => format!("{h} hours ago"), h => format!("{} days ago", h / 24) })
    } else if got > 0 {
        std::fs::rename(&made, path)?;
        "Your library was badly damaged. Lumen saved what could still be read. Settings → Backup puts back a backup".into()
    } else {
        "Your library was damaged and couldn't be read any more, so it starts empty. Your files are still on your phone. Settings → Backup puts back a backup".into()
    };
    let _ = std::fs::remove_file(&made);
    println!("  {words}");
    *SAID.lock() = Some(words);
    Db::open(path)
}

/// Reads everything that can still be read out of a damaged library into a new one.
fn read_out(old: &Path, new: &Path) -> Result<()> {
    let from = Connection::open(old)?; // (what was written last is in a file next to it: read along)
    let tables: Vec<(String, String)> = from.prepare("SELECT name, sql FROM sqlite_master WHERE type='table' AND sql IS NOT NULL AND name NOT LIKE 'sqlite_%'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.map_while(|x| x.ok()).collect();
    if tables.is_empty() { return Err(anyhow!("no tables")); }
    drop(Db::open(new)?);
    let to = Connection::open(new)?;
    to.execute_batch("PRAGMA synchronous=OFF; PRAGMA foreign_keys=OFF")?;
    for (name, sql) in &tables {
        let _ = to.execute(sql, []); // (the ones Lumen always has are there already)
        let q = name.replace('"', "");
        // An older column that the new one doesn't have, or the other way around: only what both know.
        let cols = |c: &Connection| -> Vec<String> { c.prepare(&format!("SELECT name FROM pragma_table_info('{}')", q.replace('\'', ""))).and_then(|mut s| s.query_map([], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect())).unwrap_or_default() };
        let there = cols(&to);
        let both: Vec<String> = cols(&from).into_iter().filter(|c| there.contains(c)).map(|c| format!("\"{c}\"")).collect();
        if both.is_empty() { continue; }
        let list = both.join(",");
        let put = format!("INSERT OR REPLACE INTO \"{q}\"({list}) VALUES({})", (1..=both.len()).map(|n| format!("?{n}")).collect::<Vec<_>>().join(","));
        to.execute_batch("BEGIN")?;
        // In the order of the row numbers; over a hole it jumps, further each time.
        let (mut last, mut jump, mut fails) = (i64::MIN, 1i64, 0);
        loop {
            let sql = format!("SELECT rowid, {list} FROM \"{q}\" WHERE rowid > ?1 ORDER BY rowid");
            let r: rusqlite::Result<()> = (|| {
                let mut st = from.prepare(&sql)?;
                let mut rows = st.query([last])?;
                while let Some(row) = rows.next()? {
                    last = row.get(0)?;
                    let v: Vec<Sql> = (1..=both.len()).map(|n| row.get::<_, Sql>(n)).collect::<rusqlite::Result<_>>()?;
                    let _ = to.execute(&put, rusqlite::params_from_iter(v));
                    jump = 1;
                }
                Ok(())
            })();
            if r.is_ok() { break; }
            fails += 1;
            if fails > 200 || last == i64::MAX { break; }
            last = last.max(0).saturating_add(jump);
            jump = jump.saturating_mul(2);
        }
        to.execute_batch("COMMIT")?;
    }
    Ok(())
}

/// Once a day: is it still healthy, and a copy of it. A minute after the start, so it's never in the way.
pub async fn care(app: App) {
    let path = app.data.join("library.db");
    tokio::time::sleep(Duration::from_secs(60)).await;
    loop {
        let old = std::fs::metadata(copy_of(&path)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|d| d > Duration::from_secs(20 * 3600));
        if old { let p = path.clone(); let _ = tokio::task::spawn_blocking(move || look(&p)).await; }
        tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
    }
}
fn look(path: &Path) {
    if !healthy(path) {
        // (repaired at the next start: now it's in use)
        let _ = std::fs::write(mark_of(path), now().to_string());
        *SAID.lock() = Some("Your library file is damaged. Close Lumen and open it again: then it repairs itself".into());
        return;
    }
    let tmp = path.with_extension("safe.new");
    let _ = std::fs::remove_file(&tmp);
    let r = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).and_then(|c| c.execute("VACUUM INTO ?1", [tmp.to_string_lossy()]));
    match r { Ok(_) => { let _ = std::fs::rename(&tmp, copy_of(path)); } Err(e) => { eprintln!("library: no copy: {e}"); let _ = std::fs::remove_file(&tmp); } }
}
/// Something was moved to the private space or removed for good: no copy may still have it.
pub fn forget(data: &Path) {
    let path = data.join("library.db");
    for p in [copy_of(&path), damaged_of(&path)] { for end in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(with(&p, end)); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Entry;
    fn made(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lumen-safe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("library.db");
        let db = Db::open(&p).unwrap();
        let s = db.upsert_source("https://example.org/s", "A show", "series", "").unwrap();
        for i in 0..3000 { db.insert_item(s, &Entry { url: format!("https://example.org/{i}"), title: format!("Episode {i} {}", "with a long name ".repeat(6)), ..Default::default() }).unwrap(); }
        db.conn().execute_batch("CREATE TABLE extra(a TEXT, b INTEGER); INSERT INTO extra VALUES('kept', 7); PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        p
    }
    fn hurt(p: &Path, from: usize, len: usize) { let mut b = std::fs::read(p).unwrap(); let n = b.len(); for x in &mut b[from.min(n)..(from + len).min(n)] { *x = 0xA5; } std::fs::write(p, b).unwrap(); }
    fn items(d: &Db) -> i64 { d.conn().query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0)).unwrap() }

    #[test]
    fn a_damaged_library_is_repaired() {
        // A few pages in the middle: nearly everything is read out.
        let p = made("middle");
        let size = std::fs::metadata(&p).unwrap().len() as usize;
        hurt(&p, size / 2 / 4096 * 4096, 3 * 4096);
        std::fs::write(mark_of(&p), "1").unwrap(); // (as the daily look would find)
        let d = open(&p).unwrap();
        assert!(items(&d) > 2400, "{}", items(&d));
        assert_eq!(d.conn().query_row("SELECT a FROM extra WHERE b=7", [], |r| r.get::<_, String>(0)).unwrap(), "kept");
        assert!(said().unwrap().contains("repaired"));
        // The start of the file gone: only the copy helps.
        let p = made("start");
        look(&p);
        hurt(&p, 0, 4096);
        let d = open(&p).unwrap();
        assert_eq!(items(&d), 3000);
        assert!(said().unwrap().contains("its own copy"));
        // An empty file, as after a phone that switched off: the same.
        let p = made("empty");
        look(&p);
        std::fs::write(&p, b"").unwrap();
        assert_eq!(items(&open(&p).unwrap()), 3000);
        assert!(said().unwrap().contains("its own copy"));
        // … and without a copy it starts empty, and says so.
        let p = made("none");
        hurt(&p, 0, 4096);
        assert_eq!(items(&open(&p).unwrap()), 0);
        assert!(said().unwrap().contains("starts empty"));
        // A healthy one stays as it is.
        let p = made("fine");
        assert_eq!((items(&open(&p).unwrap()), said()), (3000, None));
        for n in ["middle", "start", "none", "fine"] { let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("lumen-safe-{n}-{}", std::process::id()))); }
    }
}

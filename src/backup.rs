//! Backup and restore: the library (what you follow, playlists, progress, history), add-ons,
//! manga sources and settings in one small zip. Downloads themselves aren't in it.
//!
//! Sign-ins never go in a backup: tracker keys and tokens, YouTube cookies, paired devices,
//! catalog and proxy passwords are removed from the copy first. Restoring checks the file, prepares
//! it next to the running library, and `apply_pending` swaps it in at the next start.
use crate::{db::{now, Db, Settings}, App};
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Value};
use std::{fs::File, io::{Read, Write}, path::{Path, PathBuf}};

const FORMAT: u64 = 1;
const APP_SETTINGS: &str = "app-settings.json";
/// Far above any real library; stops a broken or hostile zip from filling the phone.
const MAX_DB: u64 = 4 << 30;
const MAX_OWN: u64 = 200 << 20;
const UNDO: &str = "before-restore.db";

/// Kept by entry number next to the library, and not made again by itself: covers you chose, subtitles the phone wrote, and those you got for a video.
const OWN: [(&str, &str); 3] = [("covers/own", ""), ("subs", "heard-"), ("subs", "kept-")];
const OLD_OWN: &str = "before-restore-files";
/// What's there of it: ("subs/heard-12.srt", the file).
fn own_files(base: &Path) -> Vec<(String, PathBuf)> {
    OWN.iter().flat_map(|(d, start)| std::fs::read_dir(base.join(d)).into_iter().flatten().flatten().filter_map(move |e| {
        let n = e.file_name().to_string_lossy().to_string();
        (e.path().is_file() && n.starts_with(start) && !n.ends_with(".new") && !n.ends_with(".half")).then(|| (format!("{d}/{n}"), e.path()))
    })).collect()
}
/// Is this one of those, by its name? (A backup can come from anywhere: nothing else is ever written.)
fn own_name(n: &str) -> bool {
    n.rsplit_once('/').is_some_and(|(d, f)| OWN.iter().any(|(o, start)| *o == d && f.starts_with(start)) && f.len() < 80 && f.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !f.contains(".."))
}
/// Books and comics you copied into Lumen: they go when it's uninstalled, and nobody else has them for you. The smallest
/// first, until it's enough for one backup. (name in "My files", the file, its size)
const MAX_BOOKS: u64 = 300 << 20;
fn own_books(media: &str) -> (Vec<(String, PathBuf, u64)>, usize) {
    let root = Path::new(media).join("My files");
    let (mut dirs, mut l) = (vec![(root, 0)], vec![]);
    while let Some((d, deep)) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let (p, Ok(m)) = (e.path(), e.metadata()) else { continue };
            if m.is_dir() { if deep < 6 { dirs.push((p, deep + 1)); } } else { l.push((p, m.len())); }
        }
    }
    l.sort_by_key(|x| x.1);
    let (all, mut room) = (l.len(), MAX_BOOKS);
    let base = Path::new(media);
    let l: Vec<_> = l.into_iter().take_while(|x| { let ok = x.1 <= room; if ok { room -= x.1; } ok }).filter_map(|(p, n)| Some((p.strip_prefix(base).ok()?.to_string_lossy().replace('\\', "/"), p, n))).collect();
    let left = all - l.len();
    (l, left)
}
/// For the Backup page: how many go along, how big, and how many don't fit.
pub fn books(app: &App) -> (usize, u64, usize) { let (l, left) = own_books(&app.settings().media_dir); (l.len(), l.iter().map(|x| x.2).sum(), left) }
/// A path that stays inside "My files", whatever the backup says.
fn book_name(n: &str) -> bool { n.starts_with("My files/") && n.len() < 1000 && n.split('/').all(|p| !p.is_empty() && p != "." && p != "..") && !n.contains(['\\', '\0', ':']) }

fn put_own(from: &Path, to: &Path, take: bool) {
    for (n, f) in own_files(from) {
        let t = to.join(n);
        if let Some(d) = t.parent() { let _ = std::fs::create_dir_all(d); }
        let _ = if take { std::fs::rename(&f, &t) } else { crate::copy_file(&f, &t).map(|_| ()) };
    }
}

pub struct Made { pub path: PathBuf, pub size: u64, pub items: i64 }

/// What's in a backup, shown before anything is replaced.
#[derive(Clone, Debug)]
pub struct About { pub created: i64, pub items: i64, pub sources: i64 }

fn count(c: &Connection, table: &str) -> i64 { c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap_or(0) }

/// "http://me:secret@host:1" → "http://host:1" (then the proxy refuses, rather than the password leaking).
fn without_login(url: &str) -> String {
    match (url.find("://"), url.rfind('@')) {
        (Some(a), Some(b)) if b > a => format!("{}{}", &url[..a + 3], &url[b + 1..]),
        (None, Some(b)) => url[b + 1..].to_string(),
        _ => url.to_string(),
    }
}

fn read_settings(c: &Connection) -> Settings {
    c.query_row("SELECT value FROM settings WHERE key='settings'", [], |r| r.get::<_, String>(0)).optional().ok().flatten()
        .map(|s| Settings::read(&s)).unwrap_or_default()
}
fn write_settings(c: &Connection, s: &Settings) -> Result<()> {
    c.execute("INSERT INTO settings(key,value) VALUES('settings',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![serde_json::to_string(s)?])?;
    Ok(())
}

/// Takes sign-ins and this-device-only things out of the copy.
fn scrub(c: &Connection) -> Result<()> {
    c.execute_batch(
        "PRAGMA journal_mode=DELETE; PRAGMA secure_delete=ON;
         DELETE FROM devices; DELETE FROM torrents;
         DELETE FROM settings WHERE key LIKE 'kv:track:%' OR key LIKE 'kv:direct:%' OR key IN ('kv:job_history','kv:restore_missing','kv:yt_visitor');",
    )?;
    c.execute("UPDATE catalogs SET password=''", [])?;
    let mut s = read_settings(c);
    s.proxy_url = without_login(&s.proxy_url);
    s.yt_cookies.clear();
    s.yt_cookies_file.clear();
    write_settings(c, &s)?;
    c.execute_batch("VACUUM")?; // rewrites the file, so removed values leave no trace in it
    Ok(())
}

/// Makes a backup in Lumen's temporary folder; the caller moves it where the user can find it.
pub fn create(app: &App) -> Result<Made> {
    if crate::space::is_private(&app.data) { bail!("The private space goes along in the backup you make in the normal Lumen"); }
    let private = crate::space::pack(&app.data).context("couldn't copy the private space")?;
    make(&app.data, &app.db.conn(), &app.data.join("tmp").join("backup"), private, true)
}
/// The same of a library that isn't running (the private space).
pub(crate) fn zip_of(data: &Path, tmp: &Path) -> Result<Made> { make(data, &Connection::open(data.join("library.db"))?, tmp, None, false) }

fn make(data: &Path, db: &Connection, dir: &Path, private: Option<(Vec<u8>, Vec<u8>)>, books: bool) -> Result<Made> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let snap = dir.join("library.db");
    db.execute("VACUUM INTO ?1", params![snap.to_string_lossy()]).context("couldn't copy the library")?;
    let (items, sources) = {
        let c = Connection::open(&snap)?;
        scrub(&c)?;
        (count(&c, "items"), count(&c, "sources"))
    };
    let path = dir.join("backup.zip");
    let mut z = zip::ZipWriter::new(File::create(&path)?);
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    z.start_file("lumen.json", opt)?;
    z.write_all(&serde_json::to_vec_pretty(&json!({
        "app": "lumen", "format": FORMAT, "version": env!("CARGO_PKG_VERSION"), "platform": std::env::consts::OS,
        "created": now(), "items": items, "sources": sources,
    }))?)?;
    z.start_file("library.db", opt)?;
    std::io::copy(&mut File::open(&snap)?, &mut z)?;
    if let Ok(b) = std::fs::read(data.join(APP_SETTINGS)) {
        z.start_file(APP_SETTINGS, opt)?;
        z.write_all(&b)?;
    }
    let mut room = MAX_OWN;
    for (n, f) in own_files(data) {
        let Ok(b) = std::fs::read(&f) else { continue };
        if !own_name(&n) || b.len() as u64 > room { continue; }
        room -= b.len() as u64;
        z.start_file(format!("own/{n}"), opt)?;
        z.write_all(&b)?;
    }
    if books {
        // Nuvio's things (not from the private space: it isn't in there)
        for (n, t) in crate::others::pack(data) { z.start_file(format!("nuvio/{n}"), opt)?; z.write_all(t.as_bytes())?; }
        // (books are packed already)
        let stored = opt.compression_method(zip::CompressionMethod::Stored);
        for (n, f, _) in own_books(&read_settings(db).media_dir).0 {
            let (true, Ok(mut f)) = (book_name(&n), File::open(&f)) else { continue };
            z.start_file(format!("files/{n}"), stored)?;
            std::io::copy(&mut f, &mut z)?;
        }
    }
    if let Some((head, all)) = private {
        z.start_file(crate::space::HEAD, opt)?;
        z.write_all(&head)?;
        z.start_file(crate::space::PACKED, opt.compression_method(zip::CompressionMethod::Stored))?;
        z.write_all(&all)?;
    }
    z.finish()?.sync_all()?;
    let _ = std::fs::remove_file(&snap);
    let size = std::fs::metadata(&path)?.len();
    Ok(Made { path, size, items })
}

fn open_zip(file: &Path) -> Result<(zip::ZipArchive<File>, Value)> {
    let not = || anyhow!("That file isn't a Lumen backup");
    let mut z = zip::ZipArchive::new(File::open(file)?).map_err(|_| not())?;
    let mut m = String::new();
    z.by_name("lumen.json").map_err(|_| not())?.take(64 << 10).read_to_string(&mut m).map_err(|_| not())?;
    let m: Value = serde_json::from_str(&m).map_err(|_| not())?;
    if m["app"] != "lumen" { return Err(not()); }
    if m["format"].as_u64().unwrap_or(0) > FORMAT { bail!("This backup was made by a newer Lumen. Update Lumen first"); }
    Ok((z, m))
}

pub fn about(file: &Path) -> Result<About> {
    let (_, m) = open_zip(file)?;
    let n = |k: &str| m[k].as_i64().unwrap_or(0);
    Ok(About { created: n("created"), items: n("items"), sources: n("sources") })
}

/// Is this really a healthy Lumen library, and nothing more than tables?
fn check(path: &Path) -> Result<()> {
    let bad = || anyhow!("This backup is damaged, so nothing was changed");
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| bad())?;
    let ok: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).map_err(|_| bad())?;
    if ok != "ok" { return Err(bad()); }
    let n = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).map_err(|_| bad());
    if n("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('items','sources','settings')")? != 3 { return Err(bad()); }
    if n("SELECT COUNT(*) FROM sqlite_master WHERE type IN ('trigger','view')")? != 0 { return Err(bad()); }
    Ok(())
}

/// Checks a backup and prepares it. Nothing changes until Lumen starts again.
pub fn stage(app: &App, file: &Path) -> Result<()> { stage_into(&app.data, &app.db, &app.settings(), file) }
pub(crate) fn stage_into(data: &Path, db: &Db, cur: &Settings, file: &Path) -> Result<()> {
    let (mut z, m) = open_zip(file)?;
    let dir = data.join("restore");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let r = (|| -> Result<()> {
        let to = dir.join("library.db");
        {
            let mut f = File::create(&to)?;
            let e = z.by_name("library.db").map_err(|_| anyhow!("This backup is damaged, so nothing was changed"))?;
            let n = std::io::copy(&mut e.take(MAX_DB + 1), &mut f).map_err(|e| anyhow!("Couldn't read the backup, so nothing was changed ({e})"))?;
            if n > MAX_DB { bail!("This backup is too big to be a Lumen library"); }
        }
        check(&to)?;
        if let Ok(e) = z.by_name(APP_SETTINGS) {
            let mut b = vec![];
            e.take(16 << 20).read_to_end(&mut b)?;
            if serde_json::from_slice::<Value>(&b).is_ok_and(|v| v.is_object()) { std::fs::write(dir.join(APP_SETTINGS), b)?; }
        }
        let names: Vec<String> = z.file_names().filter(|n| n.strip_prefix("own/").is_some_and(own_name)).map(String::from).collect();
        let mut room = MAX_OWN;
        for n in names {
            let (Ok(e), t) = (z.by_name(&n), dir.join(&n)) else { continue };
            if let Some(d) = t.parent() { std::fs::create_dir_all(d)?; }
            room = room.saturating_sub(std::io::copy(&mut e.take(room), &mut File::create(&t)?)?);
        }
        let names: Vec<String> = z.file_names().filter(|n| n.strip_prefix("nuvio/").is_some_and(crate::others::file)).map(String::from).collect();
        for n in names { let (Ok(e), t) = (z.by_name(&n), dir.join(&n)) else { continue }; std::fs::create_dir_all(dir.join("nuvio"))?; std::io::copy(&mut e.take(64 << 20), &mut File::create(&t)?)?; }
        // Your own books: back in Lumen's folder. One that's there already stays.
        let names: Vec<String> = z.file_names().filter(|n| n.strip_prefix("files/").is_some_and(book_name)).map(String::from).collect();
        let mut room = MAX_BOOKS;
        for n in names {
            let (Ok(e), t) = (z.by_name(&n), Path::new(&cur.media_dir).join(&n["files/".len()..])) else { continue };
            if t.exists() || e.size() > room { continue; }
            room -= e.size();
            if let Some(d) = t.parent() { std::fs::create_dir_all(d)?; }
            let part = t.with_extension("part");
            std::io::copy(&mut e.take(MAX_BOOKS), &mut File::create(&part)?)?;
            std::fs::rename(&part, &t)?;
        }
        // (after the books: it looks which files are here)
        adapt(db, cur, &to, m["platform"].as_str() == Some(std::env::consts::OS))?;
        for f in [crate::space::HEAD, crate::space::PACKED] { if let Ok(e) = z.by_name(f) { std::io::copy(&mut e.take(MAX_DB), &mut File::create(dir.join(f))?)?; } }
        std::fs::write(dir.join("ready"), b"1")?;
        Ok(())
    })();
    if r.is_err() { let _ = std::fs::remove_dir_all(&dir); }
    r
}

/// Fits a restored library to this device: its own folders and sign-ins stay, and downloads whose
/// files aren't here any more go back to "not downloaded" (remembered, to download again).
fn adapt(db: &Db, cur: &Settings, path: &Path, same_platform: bool) -> Result<()> {
    let d = Db::open(path)?; // also brings a library from an older Lumen up to date
    let mut s = d.settings();
    let old_media = s.media_dir.clone();
    s.media_dir = cur.media_dir.clone();
    s.torrent_dir = cur.torrent_dir.clone();
    s.export_dir = cur.export_dir.clone();
    s.manga_local_dir = cur.manga_local_dir.clone();
    s.yt_cookies = cur.yt_cookies.clone();
    s.yt_cookies_file = cur.yt_cookies_file.clone();
    s.allow_lan = cur.allow_lan;
    // VPN adapters have other names on another kind of device; protection that's on now stays on.
    if !same_platform || cur.killswitch { s.killswitch = cur.killswitch; s.vpn_adapter = cur.vpn_adapter.clone(); }
    if !cur.proxy_url.is_empty() { s.proxy_url = cur.proxy_url.clone(); }
    d.save_settings(&s)?;

    let keep: Vec<(String, String)> = {
        let c = db.conn();
        let mut q = c.prepare("SELECT key,value FROM settings WHERE key LIKE 'kv:track:%'")?;
        let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        v
    };
    let devices: Vec<(String, String, i64, i64)> = {
        let c = db.conn();
        let mut q = c.prepare("SELECT token_hash,name,created,last_seen FROM devices")?;
        let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        v
    };
    let source_urls: std::collections::HashMap<i64, String> = db.sources()?.into_iter().map(|s| (s.id, s.url)).collect();
    let torrents = db.torrents();

    let mut c = d.conn();
    let tx = c.transaction()?;
    for (k, v) in keep { tx.execute("INSERT OR REPLACE INTO settings(key,value) VALUES(?1,?2)", params![k, v])?; }
    for (h, n, a, b) in devices { tx.execute("INSERT OR IGNORE INTO devices(token_hash,name,created,last_seen) VALUES(?1,?2,?3,?4)", params![h, n, a, b])?; }
    // Torrents belong to this device's torrent engine: keep the current ones, under their own entry.
    tx.execute("DELETE FROM torrents", [])?;
    for t in torrents {
        let src: Option<i64> = match t.source_id.and_then(|i| source_urls.get(&i)) {
            Some(u) => tx.query_row("SELECT id FROM sources WHERE url=?1", params![u], |r| r.get(0)).optional()?,
            None => None,
        };
        tx.execute("INSERT INTO torrents(hash,name,source_id,folder,files,added_at,auto_paused,watch_only) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![t.hash, t.name, src, t.folder, serde_json::to_string(&t.files)?, t.added_at, t.auto_paused as i64, serde_json::to_string(&t.watch_only)?])?;
    }

    let done: Vec<(i64, String, String, String, String)> = {
        let mut q = tx.prepare("SELECT id,file,url,preset,subs FROM items WHERE status='done'")?;
        let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
        v
    };
    let mut missing: Vec<i64> = vec![];
    for (id, file, url, preset, subs) in done {
        if file.is_empty() || Path::new(&file).exists() { continue; }
        // The same download, under this device's folder?
        if let Some(rest) = file.strip_prefix(old_media.as_str()).filter(|_| !old_media.is_empty()) {
            let here = format!("{}{}", s.media_dir, rest);
            if Path::new(&here).exists() {
                let esc = |p: &str| serde_json::to_string(p).map(|j| j.trim_matches('"').to_string()).unwrap_or_default();
                tx.execute("UPDATE items SET file=?2, subs=?3 WHERE id=?1", params![id, here, subs.replace(&esc(&old_media), &esc(&s.media_dir))])?;
                if url == format!("file:{file}") { tx.execute("UPDATE OR IGNORE items SET url=?2 WHERE id=?1", params![id, format!("file:{here}")])?; }
                continue;
            }
        }
        if url.starts_with("file:") || preset == "file" { continue; } // your own file: it may come back
        tx.execute("UPDATE items SET status='remote', file='', subs='[]' WHERE id=?1", params![id])?;
        // A torrent's files can come again when its link is known.
        let known = url.strip_prefix("torrent:").and_then(|r| r.split_once('/')).is_none_or(|(h, _)| tx.query_row("SELECT 1 FROM settings WHERE key='kv:magnet:'||?1", [h], |_| Ok(())).is_ok());
        if known { missing.push(id); }
    }
    tx.execute("INSERT OR REPLACE INTO settings(key,value) VALUES('kv:restore_missing',?1)", params![serde_json::to_string(&missing)?])?;
    tx.commit()?;
    let _: String = c.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?; // one file, nothing left beside it
    Ok(())
}

/// Downloads that were on the device when the backup was made but aren't here now.
pub fn missing(app: &App) -> Vec<i64> {
    let v: Vec<i64> = app.db.kv("restore_missing").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    v.into_iter().filter(|id| app.db.item(*id).is_some_and(|i| i.status == "remote")).collect()
}
pub fn clear_missing(app: &App) { app.db.set_kv("restore_missing", "[]"); }

pub fn can_undo(app: &App) -> bool { app.data.join(UNDO).exists() }

/// Prepares going back to the library from before the last restore.
pub fn stage_undo(app: &App) -> Result<()> {
    let old = app.data.join(UNDO);
    if !old.exists() { bail!("There's no earlier library to go back to"); }
    let dir = app.data.join("restore");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    // A copy through SQLite, so changes still in its side file (-wal) are included.
    Connection::open(&old)?.execute("VACUUM INTO ?1", params![dir.join("library.db").to_string_lossy()])?;
    if let Ok(b) = std::fs::read(app.data.join("before-restore.json")) { std::fs::write(dir.join(APP_SETTINGS), b)?; }
    put_own(&app.data.join(OLD_OWN), &dir.join("own"), false);
    if let Ok(l) = std::fs::read_dir(app.data.join(crate::others::OLD)) { std::fs::create_dir_all(dir.join("nuvio"))?; for e in l.flatten() { std::fs::copy(e.path(), dir.join("nuvio").join(e.file_name()))?; } }
    std::fs::write(dir.join("ready"), b"undo")?;
    Ok(())
}

/// At start, before the library opens: swaps in a prepared backup. The old library is kept for undo.
/// Safe to run again if the app was closed half-way.
pub fn pending(data: &Path) -> bool { data.join("restore").join("ready").exists() }
pub fn apply_pending(data: &Path) {
    let dir = data.join("restore");
    if !dir.join("ready").exists() { let _ = std::fs::remove_dir_all(&dir); return; }
    let undo = std::fs::read(dir.join("ready")).is_ok_and(|b| b == b"undo");
    let new = dir.join("library.db");
    if new.exists() {
        let cur = |s: &str| data.join(format!("library.db{s}"));
        let old = |s: &str| data.join(format!("{UNDO}{s}"));
        if cur("").exists() {
            for s in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(old(s)); }
            // Side files first: a library must never be left next to another one's.
            for s in ["-wal", "-shm", ""] { if cur(s).exists() { if let Err(e) = std::fs::rename(cur(s), old(s)) { eprintln!("restore: {e}"); return; } } }
        }
        if let Err(e) = std::fs::rename(&new, cur("")) {
            eprintln!("restore: {e}");
            for s in ["-wal", "-shm", ""] { let _ = std::fs::rename(old(s), cur(s)); }
            return;
        }
        crate::safe::forget(data); // (the daily copy is of the other library)
        // Pictures, lyrics and subtitles are cached by entry number, which now means something else.
        // (your own covers and the subtitles the phone wrote stay with the library they're of)
        let _ = std::fs::remove_dir_all(data.join(OLD_OWN));
        put_own(data, &data.join(OLD_OWN), true);
        for d in ["covers", "lyrics", "subs"] { let _ = std::fs::remove_dir_all(data.join(d)); }
        put_own(&dir.join("own"), data, true);
    }
    if dir.join(APP_SETTINGS).exists() {
        let _ = std::fs::rename(data.join(APP_SETTINGS), data.join("before-restore.json"));
        let _ = std::fs::rename(dir.join(APP_SETTINGS), data.join(APP_SETTINGS));
    }
    if !crate::space::is_private(data) { crate::others::put(data, &dir.join("nuvio")); }
    crate::space::arrive(data, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    if !undo && !crate::space::is_private(data) { let _ = std::fs::write(data.join("welcome-back"), b"1"); } // (the app shows what's back)
    println!("  Library restored from a backup");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Entry;

    async fn app(dir: &Path) -> App { crate::boot(dir.to_path_buf(), 0).await.unwrap().0 }
    fn tmp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("lumen-backup-{n}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); d }

    #[tokio::test]
    async fn backup_and_restore() {
        let (a_dir, b_dir) = (tmp("a").join("files/lumen"), tmp("b").join("files/lumen")); // (as on a phone)
        let a = app(&a_dir).await;
        let src = a.db.upsert_source("https://example.org/show", "Show", "show", "").unwrap();
        let add = |u: &str| a.db.insert_item(src, &Entry { url: u.into(), title: u.into(), ..Default::default() }).unwrap().0;
        let (gone, own, tor, moved) = (add("https://example.org/1"), add("file:/nowhere/own.mp4"), add("torrent:abc/0"), add("https://example.org/2"));
        let media = a.settings().media_dir;
        for (id, f) in [(gone, "/nowhere/1.mp4".to_string()), (own, "/nowhere/own.mp4".into()), (tor, "/nowhere/t.mkv".into()), (moved, format!("{media}/Show/2.mp4"))] { a.db.set_done(id, &f, &json!([]), false); }
        a.db.set_progress(gone, 42.0, Some(100.0));
        a.db.set_kv("track:trakt", "SECRET-TOKEN-A");
        a.db.device_add("SECRET-DEVICE-A", "pc");
        a.db.catalog_add("https://example.org/opds", "Mine", "me", "SECRET-PASS-A", false).unwrap();
        let mut s = a.settings();
        s.proxy_url = "socks5://me:SECRET-PROXY-A@host:1".into(); s.concurrency = 7; s.yt_cookies_file = "SECRET-COOKIE-A".into();
        a.db.save_settings(&s).unwrap();
        std::fs::write(a_dir.join(APP_SETTINGS), br#"{"oled":true}"#).unwrap();
        // A cover you chose and subtitles the phone wrote go along; what's made again by itself doesn't.
        let put = |d: &Path, n: &str, t: &str| { let f = d.join(n); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, t).unwrap(); };
        for (n, t) in [("../../shared_prefs/nuvio.nuvio_addons.xml", "<?xml ?><map><string name=\"a\">mine</string><string name=\"b_api_key_1\">SECRET-KEY</string></map>"), ("../../shared_prefs/nuvio.nuvio_simkl_auth.xml", "<?xml ?><map>SECRET-X</map>"), ("covers/own/3.img", "mine"), ("covers/7.jpg", "again"), ("subs/heard-1.srt", "heard"), ("subs/1-e0.v2.vtt", "again")] { put(&a_dir, n, t); }
        // So do books you copied in.
        std::fs::create_dir_all(format!("{media}/My files/Books")).unwrap();
        std::fs::write(format!("{media}/My files/Books/Mine.txt"), "a book").unwrap();
        assert_eq!(books(&a), (1, 6, 0));
        let book = add(&format!("file:{media}/My files/Books/Mine.txt"));
        a.db.set_done(book, &format!("{media}/My files/Books/Mine.txt"), &json!([]), false);
        let made = create(&a).unwrap();
        assert!(made.items >= 5);
        std::fs::remove_dir_all(format!("{media}/My files")).unwrap();

        // No sign-in is anywhere in the backup, not even in unused parts of the file.
        let mut z = zip::ZipArchive::new(File::open(&made.path).unwrap()).unwrap();
        for i in 0..z.len() {
            let mut b = vec![]; z.by_index(i).unwrap().read_to_end(&mut b).unwrap();
            assert!(!b.windows(7).any(|w| w == b"SECRET-"), "a sign-in is in the backup");
        }

        // Another device, with its own library and sign-in.
        let b = app(&b_dir).await;
        b.db.upsert_source("https://example.org/before", "Before", "show", "").unwrap();
        b.db.set_kv("track:trakt", "TOKEN-B");
        let b_media = b.settings().media_dir;
        std::fs::create_dir_all(format!("{b_media}/Show")).unwrap();
        std::fs::write(format!("{b_media}/Show/2.mp4"), b"x").unwrap();
        assert_eq!(about(&made.path).unwrap().items, made.items);
        put(&b_dir, "covers/own/1.img", "of before");
        put(&b_dir, "../../shared_prefs/nuvio.nuvio_addons.xml", "<?xml ?><map>before</map>");
        stage(&b, &made.path).unwrap();
        assert!(b.db.sources().unwrap().iter().any(|s| s.title == "Before"), "nothing changes before the restart");
        apply_pending(&b_dir);
        let c = app(&b_dir).await;
        assert!(c.db.sources().unwrap().iter().any(|s| s.title == "Show"));
        let it = c.db.item(gone).unwrap();
        assert_eq!((it.status.as_str(), it.position), ("remote", 42.0));
        assert_eq!(c.db.item(own).unwrap().status, "done");
        assert_eq!(c.db.item(tor).unwrap().status, "remote");
        assert_eq!(c.db.item(moved).unwrap().file, format!("{b_media}/Show/2.mp4"));
        assert_eq!(missing(&c), vec![gone]);
        assert_eq!(c.db.kv("track:trakt").as_deref(), Some("TOKEN-B"));
        assert_eq!((c.settings().concurrency, c.settings().media_dir), (7, b_media.clone()));
        assert_eq!(std::fs::read(b_dir.join(APP_SETTINGS)).unwrap(), br#"{"oled":true}"#);

        let mine = c.db.item(book).unwrap();
        assert_eq!((std::fs::read_to_string(&mine.file).unwrap().as_str(), mine.url), ("a book", format!("file:{b_media}/My files/Books/Mine.txt")));
        assert!(["My files/../x", "/x", "My files//x", "Other/x", "My files/..", "My files/a\\..\\b"].iter().all(|n| !book_name(n)) && book_name("My files/Comics/One Piece/1.cbz"));
        let has = |n: &str| std::fs::read_to_string(b_dir.join(n)).ok();
        assert_eq!((has("covers/own/3.img").as_deref(), has("subs/heard-1.srt").as_deref()), (Some("mine"), Some("heard")));
        assert_eq!(has("../../shared_prefs/nuvio.nuvio_addons.xml").as_deref(), Some("<?xml ?><map><string name=\"a\">mine</string></map>"));
        assert!(has("covers/7.jpg").is_none() && has("subs/1-e0.v2.vtt").is_none() && has("covers/own/1.img").is_none());
        assert!(["covers/own/../../x.img", "covers/x.img", "subs/1.srt", "/etc/x", "covers/own/.."].iter().all(|n| !own_name(n)));

        assert!(b_dir.join("welcome-back").exists());

        // And back again.
        std::fs::remove_file(b_dir.join("welcome-back")).unwrap();
        assert!(can_undo(&c));
        stage_undo(&c).unwrap();
        apply_pending(&b_dir);
        let d = app(&b_dir).await;
        assert!(d.db.sources().unwrap().iter().any(|s| s.title == "Before"));
        assert_eq!(has("../../shared_prefs/nuvio.nuvio_addons.xml").as_deref(), Some("<?xml ?><map>before</map>"));
        assert!(has("covers/own/1.img").as_deref() == Some("of before") && has("covers/own/3.img").is_none());
        assert!(!b_dir.join("welcome-back").exists(), "going back isn't a new start");
        for d in ["a", "b"] { tmp(d); }
    }

    /// A backup from the very first Lumen (20 December 2026): fewer columns, fewer tables, other settings.
    #[tokio::test]
    async fn from_the_first_version() {
        let dir = tmp("first");
        let a = app(&dir).await;
        let old = dir.join("old.db");
        Connection::open(&old).unwrap().execute_batch(r#"
            CREATE TABLE sources(id INTEGER PRIMARY KEY, url TEXT UNIQUE NOT NULL, title TEXT NOT NULL DEFAULT '', kind TEXT NOT NULL DEFAULT 'playlist', follow INTEGER NOT NULL DEFAULT 0, auto_max INTEGER NOT NULL DEFAULT 3, preset TEXT NOT NULL DEFAULT '', last_checked INTEGER NOT NULL DEFAULT 0, added_at INTEGER NOT NULL DEFAULT 0, thumb TEXT NOT NULL DEFAULT '');
            CREATE TABLE items(id INTEGER PRIMARY KEY, source_id INTEGER, url TEXT UNIQUE NOT NULL, title TEXT NOT NULL DEFAULT '', uploader TEXT NOT NULL DEFAULT '', duration REAL, thumb TEXT NOT NULL DEFAULT '', season INTEGER, episode INTEGER, idx INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'remote', file TEXT NOT NULL DEFAULT '', subs TEXT NOT NULL DEFAULT '[]', is_audio INTEGER NOT NULL DEFAULT 0, position REAL NOT NULL DEFAULT 0, watched INTEGER NOT NULL DEFAULT 0, last_played INTEGER NOT NULL DEFAULT 0, added_at INTEGER NOT NULL DEFAULT 0, preset TEXT NOT NULL DEFAULT '', error TEXT NOT NULL DEFAULT '');
            CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE torrents(hash TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', source_id INTEGER, folder TEXT NOT NULL DEFAULT '', files TEXT NOT NULL DEFAULT '[]', added_at INTEGER NOT NULL DEFAULT 0, auto_paused INTEGER NOT NULL DEFAULT 0);
            INSERT INTO sources(id,url,title,kind,follow) VALUES(1,'https://example.org/pod','A podcast','feed',1),(2,'torrent:abc','A film','torrent',0);
            INSERT INTO items(id,source_id,url,title,duration,status,file,position,last_played) VALUES(5,1,'https://example.org/1','One',100,'done','/gone/1.m4a',40,1700000000),(6,2,'torrent:abc/0','Film',90,'done','/gone/f.mkv',0,0),(7,2,'torrent:def/0','Other film',90,'done','/gone/g.mkv',0,0);
            INSERT INTO settings VALUES('settings','{"concurrency":4,"sub_langs":"nl,en","seed_mode":"stop","check_hours":"never"}'),('kv:magnet:abc','magnet:?xt=urn:btih:abc');"#).unwrap();
        let f = dir.join("old.zip");
        let mut z = zip::ZipWriter::new(File::create(&f).unwrap());
        for (n, b) in [("lumen.json", br#"{"app":"lumen","format":1,"items":3,"sources":2}"#.to_vec()), ("library.db", std::fs::read(&old).unwrap())] { z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap(); z.write_all(&b).unwrap(); }
        z.finish().unwrap();
        stage(&a, &f).unwrap();
        apply_pending(&dir);
        let b = app(&dir).await;
        let one = b.db.item(5).unwrap();
        assert_eq!((one.title.as_str(), one.position, one.status.as_str(), one.section.as_str()), ("One", 40.0, "remote", ""));
        assert_eq!((b.settings().concurrency, b.settings().sub_langs.as_str()), (4, "nl,en"));
        assert_eq!(missing(&b), vec![5, 6], "a film whose link is known can come again, the other one can't");
        // Everything that reads the library can.
        assert_eq!(b.db.sources().unwrap().len(), 2);
        assert!(crate::manga::q_rows(&b, "SELECT twin, bookmark, chap_num FROM items", &[], |r| Ok(json!(r.get::<_, i64>(0)?))).len() == 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn bad_files_change_nothing() {
        let dir = tmp("bad");
        let a = app(&dir).await;
        let f = dir.join("x.zip");
        let zipped = |files: &[(&str, &[u8])]| {
            let mut z = zip::ZipWriter::new(File::create(&f).unwrap());
            for (n, b) in files { z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap(); z.write_all(b).unwrap(); }
            z.finish().unwrap();
        };
        std::fs::write(&f, b"hello").unwrap();
        assert!(stage(&a, &f).unwrap_err().to_string().contains("isn't a Lumen backup"));
        zipped(&[("a.txt", b"x")]);
        assert!(stage(&a, &f).unwrap_err().to_string().contains("isn't a Lumen backup"));
        zipped(&[("lumen.json", br#"{"app":"lumen","format":99}"#)]);
        assert!(stage(&a, &f).unwrap_err().to_string().contains("newer Lumen"));
        zipped(&[("lumen.json", br#"{"app":"lumen","format":1}"#), ("library.db", b"not a database, really not one")]);
        assert!(stage(&a, &f).unwrap_err().to_string().contains("damaged"));
        assert!(!dir.join("restore").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}

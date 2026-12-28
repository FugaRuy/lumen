//! The private space: a second Lumen inside Lumen, with its own library, history, searches, downloads and settings, behind
//! a code. It's another data folder next to the normal one; only one of the two runs at a time, and Lumen always starts
//! in the normal one. Nothing of it shows in the normal one.
//!
//! The code never leaves the phone and isn't kept: it opens a key, and that key also locks the space in backups. (On the
//! phone itself the files are protected by Android, like everything of Lumen: other apps can't read them.)
use crate::{db::{now, Db}, App};
use anyhow::{anyhow, bail, Result};
use ring::{aead, pbkdf2, rand::{SecureRandom, SystemRandom}};
use rusqlite::{types::Value as Sql, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, num::NonZeroU32, path::{Path, PathBuf}};

const ROUNDS: u32 = if cfg!(test) { 1000 } else { 600_000 };
/// In a backup, and next to the space until it's opened for the first time after restoring.
pub const PACKED: &str = "private.bin";
pub const HEAD: &str = "private.json";
const LOCK: &str = "lock.json";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Lock {
    salt: String,
    rounds: u32,
    /// The space's key, locked with the code.
    sealed: String,
    /// The key itself: for backups, which are made without asking for the code. Never in a backup.
    key: String,
    wrong: u32,
    until: i64,
    /// A fingerprint or face opens it too.
    pub finger: bool,
    /// Not in Settings; holding the Settings tab opens it.
    pub hidden: bool,
}

/// "…/lumen" ↔ "…/lumen-private"
pub fn dir_of(main: &Path) -> PathBuf { main.with_file_name(format!("{}-private", main.file_name().unwrap_or_default().to_string_lossy())) }
pub fn is_private(dir: &Path) -> bool { dir.file_name().is_some_and(|n| n.to_string_lossy().ends_with("-private")) }
pub fn main_of(dir: &Path) -> PathBuf { let n = dir.file_name().unwrap_or_default().to_string_lossy().to_string(); dir.with_file_name(n.strip_suffix("-private").unwrap_or(&n)) }
fn space(dir: &Path) -> PathBuf { if is_private(dir) { dir.to_path_buf() } else { dir_of(dir) } }

/// From either of the two folders.
pub fn lock(dir: &Path) -> Option<Lock> { serde_json::from_slice(&std::fs::read(space(dir).join(LOCK)).ok()?).ok() }
pub fn exists(dir: &Path) -> bool { lock(dir).is_some() }
fn save(dir: &Path, l: &Lock) -> Result<()> {
    let (f, t) = (space(dir).join(LOCK), space(dir).join("lock.new"));
    std::fs::write(&t, serde_json::to_vec(l)?)?;
    std::fs::rename(t, f)?;
    Ok(())
}
pub fn set(dir: &Path, f: impl FnOnce(&mut Lock)) -> Result<()> { let mut l = lock(dir).ok_or_else(|| anyhow!("There's no private space"))?; f(&mut l); save(dir, &l) }

// ---------------------------------------------------------------- the code

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn unhex(s: &str) -> Vec<u8> { (0..s.len() / 2).filter_map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()).collect() }
fn random<const N: usize>() -> [u8; N] { let mut b = [0u8; N]; SystemRandom::new().fill(&mut b).expect("random numbers"); b }

fn seal(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let k = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| anyhow!("key"))?);
    let nonce = random::<12>();
    let mut out = data.to_vec();
    k.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut out).map_err(|_| anyhow!("Couldn't lock it"))?;
    let mut all = nonce.to_vec();
    all.append(&mut out);
    Ok(all)
}
fn unseal(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 28 { return None; }
    let k = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, key).ok()?);
    let mut b = data[12..].to_vec();
    let n = k.open_in_place(aead::Nonce::try_assume_unique_for_key(&data[..12]).ok()?, aead::Aad::empty(), &mut b).ok()?.len();
    b.truncate(n);
    Some(b)
}
fn from_code(code: &str, salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut k = [0u8; 32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, NonZeroU32::new(rounds.max(1)).unwrap(), salt, code.as_bytes(), &mut k);
    k
}
fn good(code: &str) -> Result<()> { if code.chars().count() < 4 { bail!("At least 4 numbers"); } Ok(()) }
fn locked_with(code: &str, key: &[u8]) -> Result<Lock> {
    let salt = random::<16>();
    Ok(Lock { salt: hex(&salt), rounds: ROUNDS, sealed: hex(&seal(&from_code(code, &salt, ROUNDS), key)?), key: hex(key), ..Default::default() })
}

/// Is this the code? After 5 wrong ones you have to wait, longer each time.
pub fn unlock(dir: &Path, code: &str) -> Result<()> {
    let mut l = lock(dir).ok_or_else(|| anyhow!("There's no private space"))?;
    let left = l.until - now();
    let long = |s: i64| if s > 90 { format!("{} minutes", (s + 59) / 60) } else { format!("{s} seconds") };
    // (a clock that was put back doesn't lock you out for a year)
    if left > 0 && left <= 3600 { bail!("Too many wrong codes. Try again in {}", long(left)); }
    match unseal(&from_code(code, &unhex(&l.salt), l.rounds), &unhex(&l.sealed)) {
        Some(k) => {
            l.key = hex(&k);
            (l.wrong, l.until) = (0, 0);
            save(dir, &l)?;
            unpack(&space(dir), &k)
        }
        None => {
            l.wrong += 1;
            if l.wrong >= 5 { l.until = now() + (30i64 << (l.wrong - 5).min(7)).min(3600); }
            save(dir, &l)?;
            if l.wrong >= 5 { bail!("That's not the code. Try again in {}", long(l.until - now())); }
            bail!("{}", if l.wrong == 4 { "That's not the code. After one more wrong one you have to wait" } else { "That's not the code" });
        }
    }
}
/// A fingerprint was recognised by the phone. False: this time the code is needed (after restoring a backup).
pub fn finger(dir: &Path) -> bool { lock(dir).is_some_and(|l| l.finger && l.key.len() == 64) && !space(dir).join(PACKED).exists() }
/// Only from inside the space, so whoever does this is already in.
pub fn change(dir: &Path, code: &str) -> Result<()> {
    good(code)?;
    let old = lock(dir).ok_or_else(|| anyhow!("There's no private space"))?;
    let new = locked_with(code, &unhex(&old.key))?;
    save(dir, &Lock { finger: old.finger, hidden: old.hidden, ..new })
}
/// Everything in it goes, files too.
pub fn remove(dir: &Path) -> Result<()> { std::fs::remove_dir_all(space(dir))?; Ok(()) }

// ---------------------------------------------------------------- making one

/// `along`: your add-ons and sources are in it too (not what you watched or read with them).
pub fn create(app: &App, code: &str, along: bool) -> Result<()> {
    good(code)?;
    if is_private(&app.data) || exists(&app.data) { bail!("There's a private space already"); }
    let dir = dir_of(&app.data);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let r = (|| -> Result<()> {
        blank(app, &dir, along)?;
        save(&dir, &locked_with(code, &random::<32>())?)
    })();
    if r.is_err() { let _ = std::fs::remove_dir_all(&dir); }
    r
}
/// How the app looks and plays. (The rest of its settings says what you did: searches, folders, backups.)
const HOW: [&str; 20] = ["ahead", "music_goes_on", "adult_sources", "black_bars", "output_button", "small_window", "sub_scale", "subs_off", "yt_autoplay", "colours", "cover_colours", "decoding", "night_sound", "oled", "remember_searches", "shake", "skip_parts", "talk_speed", "yt_apart", "yt_subs"];
/// A library with your settings and sources, and nothing of what you did.
fn blank(app: &App, dir: &Path, along: bool) -> Result<()> {
    let to = dir.join("library.db");
    let _ = std::fs::remove_file(&to);
    app.db.conn().execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
    let c = Connection::open(&to)?;
    let tables: Vec<String> = c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let sources = ["addons", "catalogs", "msources", "msrc_prefs", "mrepos", "xstores", "xapks"];
    c.execute_batch("PRAGMA secure_delete=ON")?;
    for t in tables.iter().filter(|t| *t != "settings" && !(along && sources.contains(&t.as_str()))) { c.execute(&format!("DELETE FROM \"{t}\""), [])?; }
    c.execute("DELETE FROM settings WHERE key LIKE 'kv:%'", [])?;
    c.execute_batch("PRAGMA journal_mode=DELETE; VACUUM")?;
    drop(c);
    let d = Db::open(&to)?;
    let mut s = app.settings();
    s.media_dir = dir.join("media").to_string_lossy().into();
    (s.torrent_dir, s.export_dir, s.manga_local_dir, s.yt_cookies, s.yt_cookies_file) = Default::default();
    (s.notify_shows, s.notify_podcasts, s.notify_videos, s.notify_chapters, s.notify_closed, s.notify_done) = (false, false, false, false, false, false);
    d.save_settings(&s)?;
    std::fs::create_dir_all(dir.join("media"))?;
    let _ = std::fs::write(dir.join("media").join(".nomedia"), "");
    let mut l: Value = std::fs::read(app.data.join("app-settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}));
    if let Some(o) = l.as_object_mut() { o.retain(|k, _| HOW.contains(&k.as_str()) || k.starts_with("reader_")); o.insert("auto_backup".into(), false.into()); o.insert("welcomed".into(), true.into()); }
    std::fs::write(dir.join("app-settings.json"), serde_json::to_vec_pretty(&l)?)?;
    if along { copy_all(&app.data.join("exts"), &dir.join("exts"))?; }
    Ok(())
}
fn copy_all(from: &Path, to: &Path) -> Result<()> {
    if from.is_file() { if let Some(p) = to.parent() { std::fs::create_dir_all(p)?; } crate::copy_file(from, to)?; return Ok(()); }
    let Ok(l) = std::fs::read_dir(from) else { return Ok(()) };
    std::fs::create_dir_all(to)?;
    for f in l.flatten() { copy_all(&f.path(), &to.join(f.file_name()))?; }
    Ok(())
}

// ---------------------------------------------------------------- in a backup

/// What goes in a backup of the normal library: the space, locked with its code (head, contents).
pub fn pack(main: &Path) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
    let Some(l) = lock(main) else { return Ok(None) };
    let dir = dir_of(main);
    let head = serde_json::to_vec(&json!({ "salt": l.salt, "rounds": l.rounds, "sealed": l.sealed, "finger": l.finger, "hidden": l.hidden }))?;
    // Restored but not opened yet: it goes on as it came.
    if let Ok(b) = std::fs::read(dir.join(PACKED)) { return Ok(Some((head, b))); }
    let tmp = main.join("tmp").join("private");
    let made = crate::backup::zip_of(&dir, &tmp)?;
    let b = std::fs::read(&made.path)?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(Some((head, seal(&unhex(&l.key), &b)?)))
}
/// From a restored backup. One that's on the phone already stays.
pub fn arrive(main: &Path, from: &Path) {
    let (head, bin) = (from.join(HEAD), from.join(PACKED));
    if !head.exists() || !bin.exists() || exists(main) { return; }
    let dir = dir_of(main);
    let r = (|| -> Result<()> {
        let mut l: Lock = serde_json::from_slice(&std::fs::read(&head)?)?;
        (l.key, l.wrong, l.until) = Default::default();
        std::fs::create_dir_all(&dir)?;
        std::fs::rename(&bin, dir.join(PACKED))?;
        save(&dir, &l)
    })();
    if let Err(e) = r { eprintln!("private space: {e:#}"); let _ = std::fs::remove_dir_all(&dir); }
}
/// The first time the code is given after that.
fn unpack(dir: &Path, key: &[u8]) -> Result<()> {
    let bin = dir.join(PACKED);
    if !bin.exists() { return Ok(()); }
    let zip = unseal(key, &std::fs::read(&bin)?).ok_or_else(|| anyhow!("The private space in this backup is damaged"))?;
    let tmp = dir.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    let f = tmp.join("private.zip");
    std::fs::write(&f, zip)?;
    let d = Db::open(&dir.join("library.db"))?;
    let mut s = d.settings();
    s.media_dir = dir.join("media").to_string_lossy().into();
    d.save_settings(&s)?;
    std::fs::create_dir_all(dir.join("media"))?;
    let r = crate::backup::stage_into(dir, &d, &s, &f);
    let _ = std::fs::remove_file(&f);
    r?;
    std::fs::remove_file(&bin)?;
    Ok(())
}

// ---------------------------------------------------------------- moving things in and out

fn columns(c: &Connection, t: &str) -> Vec<String> { c.prepare(&format!("PRAGMA table_info({t})")).and_then(|mut s| s.query_map([], |r| r.get::<_, String>(1)).map(|m| m.flatten().collect())).unwrap_or_default() }
fn rows(c: &Connection, t: &str, cols: &[String], wh: &str, id: i64) -> Result<Vec<HashMap<String, Sql>>> {
    let list = cols.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(",");
    let mut q = c.prepare(&format!("SELECT {list} FROM {t} WHERE {wh}"))?;
    let v = q.query_map([id], |r| cols.iter().enumerate().map(|(i, n)| Ok((n.clone(), r.get::<_, Sql>(i)?))).collect::<rusqlite::Result<HashMap<_, _>>>())?.collect::<rusqlite::Result<_>>()?;
    Ok(v)
}
/// Adds the row, or finds the one that's there with the same address. (its number, was it there)
fn put(c: &Connection, t: &str, cols: &[String], row: &HashMap<String, Sql>) -> Result<(i64, bool)> {
    if let Some(Sql::Text(u)) = row.get("url") { if let Some(id) = c.query_row(&format!("SELECT id FROM {t} WHERE url=?1"), [u], |r| r.get(0)).optional()? { return Ok((id, true)); } }
    let cols: Vec<&String> = cols.iter().filter(|x| *x != "id").collect();
    let (names, marks) = (cols.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(","), (1..=cols.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(","));
    let next = if t == "items" { crate::db::NEXT_ITEM } else { crate::db::NEXT_SOURCE };
    c.execute(&format!("INSERT INTO {t}(id,{names}) VALUES({next},{marks})"), rusqlite::params_from_iter(cols.iter().map(|x| &row[*x])))?;
    Ok((c.last_insert_rowid(), false))
}
fn text(r: &HashMap<String, Sql>, k: &str) -> String { match r.get(k) { Some(Sql::Text(s)) => s.clone(), _ => String::new() } }
fn number(r: &HashMap<String, Sql>, k: &str) -> i64 { match r.get(k) { Some(Sql::Integer(n)) => *n, _ => 0 } }

/// Copies titles with everything about them (episodes, where you were, what's downloaded) to the other side. Afterwards the
/// caller removes them here. When something fails nothing has changed there. Returns your own files that were in Lumen's
/// folder: they've moved too, and removing a title never deletes those.
pub fn carry(app: &App, sources: &[i64]) -> Result<Vec<PathBuf>> {
    let to = if is_private(&app.data) { main_of(&app.data) } else { dir_of(&app.data) };
    if !is_private(&app.data) && (!exists(&to) || to.join(PACKED).exists()) { bail!("Open your private space once first"); }
    let d = Db::open(&to.join("library.db"))?;
    let (here, there) = (PathBuf::from(app.settings().media_dir), PathBuf::from(d.settings().media_dir));
    let from = app.db.conn();
    let mut into = d.conn();
    let tx = into.transaction()?;
    let shared = |t: &str| -> Vec<String> { let b = columns(&tx, t); columns(&from, t).into_iter().filter(|x| b.contains(x)).collect() };
    let (sc, ic) = (shared("sources"), shared("items"));
    let mut files: Vec<PathBuf> = vec![];
    let mut moved: Vec<PathBuf> = vec![];
    let r = (|| -> Result<()> {
        for sid in sources {
            for s in rows(&from, "sources", &sc, "id=?1", *sid)? {
                let (new_sid, _) = put(&tx, "sources", &sc, &s)?;
                for mut i in rows(&from, "items", &ic, "source_id=?1", *sid)? {
                    let old = number(&i, "id");
                    i.insert("source_id".into(), Sql::Integer(new_sid));
                    // What Lumen downloaded goes along, wherever it was saved. Your own files stay where they are, unless you
                    // gave them to Lumen (then they're in its folder).
                    let yours = text(&i, "url").starts_with("file:") || text(&i, "preset") == "file";
                    let name = crate::tools::safe_name(&text(&s, "title"));
                    let mut goes = |p: &str| -> Result<Option<String>> {
                        let old = Path::new(p);
                        if !old.is_absolute() || !old.exists() { return Ok(None); }
                        let mut new = match old.strip_prefix(&here) {
                            Ok(rest) if !here.as_os_str().is_empty() && !rest.as_os_str().is_empty() => there.join(rest),
                            _ if yours => return Ok(None),
                            _ => there.join("Moved").join(&name).join(old.file_name().unwrap_or_default()),
                        };
                        // Another file with that name there: it keeps its own place.
                        let size = |p: &Path| std::fs::metadata(p).map(|m| (m.is_dir(), if m.is_dir() { 0 } else { m.len() })).ok();
                        let first = new.clone();
                        for n in 2..1000 { if !new.exists() || size(&new) == size(old) { break; } new = first.with_file_name(format!("{} ({n}){}", first.file_stem().unwrap_or_default().to_string_lossy(), first.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default())); }
                        if !new.exists() { copy_all(old, &new)?; files.push(new.clone()); }
                        if yours { moved.push(old.to_path_buf()); }
                        Ok(Some(new.to_string_lossy().into()))
                    };
                    if text(&i, "status") == "done" { if let Some(f) = goes(&text(&i, "file"))? { i.insert("file".into(), Sql::Text(f)); } }
                    else if text(&i, "status") != "remote" { i.insert("status".into(), Sql::Text("remote".into())); }
                    let mut subs: Value = serde_json::from_str(&text(&i, "subs")).unwrap_or(json!([]));
                    fn walk(v: &mut Value, f: &mut dyn FnMut(&str) -> Result<Option<String>>) -> Result<()> {
                        match v { Value::String(s) => { if let Some(n) = f(s)? { *s = n; } } Value::Array(a) => for x in a { walk(x, f)?; }, Value::Object(o) => for x in o.values_mut() { walk(x, f)?; }, _ => {} }
                        Ok(())
                    }
                    walk(&mut subs, &mut goes)?;
                    i.insert("subs".into(), Sql::Text(subs.to_string()));
                    let (new, was) = put(&tx, "items", &ic, &i)?;
                    // There already: the one you watched or read last counts.
                    if was {
                        tx.execute("UPDATE items SET position=?2, watched=?3, last_played=?4 WHERE id=?1 AND last_played<?4", rusqlite::params![new, i.get("position"), number(&i, "watched"), number(&i, "last_played")])?;
                        if text(&i, "status") == "done" { tx.execute("UPDATE items SET status='done', file=?2, subs=?3 WHERE id=?1 AND status!='done'", rusqlite::params![new, text(&i, "file"), text(&i, "subs")])?; }
                    }
                    // Your marks in a book, what a link needs to play, and what a song was called before you changed it.
                    for k in ["marks", "direct", "song-was"] { if let Some(m) = from.query_row("SELECT value FROM settings WHERE key=?1", [format!("kv:{k}:{old}")], |r| r.get::<_, String>(0)).optional()? { tx.execute("INSERT OR IGNORE INTO settings(key,value) VALUES(?1,?2)", rusqlite::params![format!("kv:{k}:{new}"), m])?; } }
                    // English subtitles the phone wrote for it.
                    for e in ["json", "srt"] { let f = app.data.join("subs").join(format!("heard-{old}.{e}")); if f.exists() { let _ = std::fs::create_dir_all(to.join("subs")); let _ = crate::copy_file(&f, to.join("subs").join(format!("heard-{new}.{e}"))); } }
                    // Subtitles you got for it (the number of the video is in their names).
                    if let Some(v) = from.query_row("SELECT value FROM settings WHERE key=?1", [format!("kv:subs:{old}")], |r| r.get::<_, String>(0)).optional()? {
                        tx.execute("INSERT OR IGNORE INTO settings(key,value) VALUES(?1,?2)", rusqlite::params![format!("kv:subs:{new}"), v.replace(&format!("kept-{old}-"), &format!("kept-{new}-"))])?;
                        let start = format!("kept-{old}-");
                        for f in std::fs::read_dir(app.data.join("subs")).into_iter().flatten().flatten() { let n = f.file_name().to_string_lossy().to_string(); if n.starts_with(&start) { let _ = std::fs::create_dir_all(to.join("subs")); let _ = crate::copy_file(f.path(), to.join("subs").join(n.replacen(&start, &format!("kept-{new}-"), 1))); } }
                    }
                    // "Follow this show" is kept by the show's own number.
                    let meta = text(&i, "meta_id");
                    if !meta.is_empty() {
                        // (which episode comes next)
                        let key = format!("kv:next:{}", crate::addons::split_video_id(&meta).0);
                        if let Some(v) = from.query_row("SELECT value FROM settings WHERE key=?1", [&key], |r| r.get::<_, String>(0)).optional()? { tx.execute("INSERT OR IGNORE INTO settings(key,value) VALUES(?1,?2)", [&key, &v])?; }
                        for m in ["follows", "seen"] { let cols = shared(m); let l = cols.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(",");
                        let mut q = from.prepare(&format!("SELECT {l} FROM {m} WHERE meta_id=?1 OR ?1 LIKE meta_id||':%'"))?;
                        let found: Vec<Vec<Sql>> = q.query_map([&meta], |r| (0..cols.len()).map(|k| r.get(k)).collect())?.collect::<rusqlite::Result<_>>()?;
                        for f in found { tx.execute(&format!("INSERT OR IGNORE INTO {m}({l}) VALUES({})", (1..=cols.len()).map(|k| format!("?{k}")).collect::<Vec<_>>().join(",")), rusqlite::params_from_iter(f))?; }
                    } }
                }
                crate::versions::mark(&tx, new_sid);
            }
        }
        Ok(())
    })();
    match r {
        Ok(()) => { tx.commit()?; Ok(moved) }
        Err(e) => { drop(tx); for f in files { let _ = if f.is_dir() { std::fs::remove_dir_all(f) } else { std::fs::remove_file(f) }; } Err(anyhow!("Couldn't move it, so nothing changed: {e}")) }
    }
}
/// The last thing of moving something: what was removed isn't in the left-over space of the database either.
pub fn sweep(app: &App) { crate::jobs::write_history(app); let c = app.db.conn(); let _ = c.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE)").map_err(|e| eprintln!("sweep: {e}")); }
/// What else says you had these here: the follows, "What's new", finished downloads. (Before they're removed.)
pub fn forget(app: &App, sources: &[i64]) {
    let mut bases = std::collections::HashSet::new();
    let mut all: Vec<i64> = vec![];
    for sid in sources {
        let items: Vec<i64> = { let c = app.db.conn();
            let _ = c.execute("DELETE FROM follows WHERE meta_id IN (SELECT meta_id FROM items WHERE source_id=?1) OR EXISTS(SELECT 1 FROM items WHERE source_id=?1 AND meta_id LIKE follows.meta_id||':%')", [sid]);
            let _ = c.execute("DELETE FROM seen WHERE meta_id IN (SELECT meta_id FROM items WHERE source_id=?1)", [sid]);
            // (what AniList calls it, and that it was looked for there)
            let _ = c.execute("DELETE FROM track_links WHERE source_id=?1", [sid]);
            for k in ["nolink", "linktry"] { let _ = c.execute("DELETE FROM settings WHERE key LIKE 'kv:'||?2||':'||?1||':%'", rusqlite::params![sid, k]); }
            for k in ["marks", "direct", "song-was", "subs"] { let _ = c.execute("DELETE FROM settings WHERE key IN (SELECT 'kv:'||?2||':'||id FROM items WHERE source_id=?1)", rusqlite::params![sid, k]); }
            let pics: Vec<String> = c.prepare("SELECT thumb FROM items WHERE source_id=?1 UNION SELECT thumb FROM sources WHERE id=?1").and_then(|mut q| q.query_map([sid], |r| r.get(0)).map(|m| m.flatten().collect())).unwrap_or_default();
            for u in pics.iter().filter(|u| u.starts_with("http")) { crate::pics::drop(app, u); }
            let metas: Vec<String> = c.prepare("SELECT DISTINCT meta_id FROM items WHERE source_id=?1 AND meta_id<>''").and_then(|mut q| q.query_map([sid], |r| r.get(0)).map(|m| m.flatten().collect())).unwrap_or_default();
            bases.extend(metas.iter().map(|m| crate::addons::split_video_id(m).0));
            let title: String = c.query_row("SELECT title FROM sources WHERE id=?1", [sid], |r| r.get(0)).unwrap_or_default();
            if !title.is_empty() { let _ = c.execute("DELETE FROM news WHERE title=?1", [title]); }
            c.prepare("SELECT id FROM items WHERE source_id=?1").and_then(|mut q| q.query_map([sid], |r| r.get(0)).map(|m| m.flatten().collect())).unwrap_or_default() };
        for j in app.jobs.snapshot() { if j.item_id.is_some_and(|i| items.contains(&i)) || j.url.strip_prefix("item:").and_then(|x| x.parse().ok()).is_some_and(|i: i64| items.contains(&i)) { app.jobs.remove(j.id); } }
        all.extend(items);
    }
    // Which episode comes next, what's from the same story, and what you took out of "Continue watching".
    let mut keys: Vec<String> = sources.iter().map(|s| format!("s:{s}")).chain(all.iter().map(|i| format!("i:{i}"))).collect();
    {
        let c = app.db.conn();
        // (what "Pick for me" knows of the titles you watched, by name: it learns the others again)
        let _ = c.execute("DELETE FROM settings WHERE key='kv:pick_titles'", []);
        for b in &bases {
            keys.push(format!("t:{b}"));
            let _ = c.execute("DELETE FROM settings WHERE key='kv:next:'||?1 OR (key LIKE 'kv:story%' AND substr(key, -length(?1) - 1)=':'||?1)", [b]);
        }
    }
    crate::watching::unhide(app, &keys);
    app.db.no_empty_sources();
    crate::safe::forget(&app.data);
    // Pictures, subtitles and lyrics that were kept for it.
    let starts: Vec<String> = all.iter().flat_map(|i| [format!("i{i}-"), format!("fi{i}-"), format!("{i}."), format!("{i}-"), format!("heard-{i}."), format!("kept-{i}-")]).chain(sources.iter().flat_map(|s| [format!("s{s}-"), format!("m{s}.")])).collect();
    let starts: std::collections::HashSet<&str> = starts.iter().map(String::as_str).collect();
    for d in ["covers", "covers/found", "subs", "lyrics"] {
        for f in std::fs::read_dir(app.data.join(d)).into_iter().flatten().flatten() {
            let n = f.file_name().to_string_lossy().to_string();
            let cut = if n.starts_with("heard-") { 6 } else if n.starts_with("kept-") { 5 } else { 0 };
            if n[cut..].find(['-', '.']).is_some_and(|e| starts.contains(&n[..cut + e + 1])) { let _ = std::fs::remove_file(f.path()); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Entry;

    #[tokio::test]
    async fn whole_way() {
        let base = std::env::temp_dir().join(format!("lumen-space-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let main = base.join("lumen");
        let app = crate::boot(main.clone(), 0).await.unwrap().0;
        let media = PathBuf::from(app.settings().media_dir);
        // A manga with a downloaded chapter, half read, and a book of your own.
        let sid = app.db.upsert_source("https://example.org/m", "Quiet Harbour", "manga", "").unwrap();
        let add = |u: &str| app.db.insert_item(sid, &Entry { url: u.into(), title: u.into(), ..Default::default() }).unwrap().0;
        let (a, b) = (add("https://example.org/m/1"), add("https://example.org/m/2"));
        let f = media.join("Manga/Quiet Harbour/1.cbz");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, b"pages").unwrap();
        app.db.set_done(a, &f.to_string_lossy(), &json!([{ "file": f.to_string_lossy() }]), false);
        let own = base.join("own.cbz");
        std::fs::write(&own, b"mine").unwrap();
        app.db.set_done(b, &own.to_string_lossy(), &json!([]), false);
        app.db.conn().execute("UPDATE items SET preset='file' WHERE id=?1", [b]).unwrap();
        // A download that was saved somewhere else, and a file of yours in Lumen's folder.
        let (c, e) = (add("https://example.org/m/3"), add("file:/x/4.cbz"));
        let (far, given) = (base.join("far.cbz"), media.join("Yours/4.cbz"));
        std::fs::create_dir_all(given.parent().unwrap()).unwrap();
        std::fs::write(&far, b"far").unwrap();
        std::fs::write(&given, b"given").unwrap();
        app.db.set_done(c, &far.to_string_lossy(), &json!([]), false);
        app.db.set_done(e, &given.to_string_lossy(), &json!([]), false);
        app.db.set_progress(a, 7.0, Some(20.0));
        app.db.set_kv("marks:1", "[]");
        // What's kept about a show you stream: which one comes next, what you took out, its pictures, subtitles the phone wrote.
        app.db.conn().execute("UPDATE items SET meta_id='tt77:1:2' WHERE id=?1", [a]).unwrap();
        app.db.set_kv("next:tt77", r#"{"name":"Quiet Harbour"}"#);
        app.db.set_kv("story2:series:tt77", "{}");
        app.db.set_kv("next:tt7", "{}");
        crate::watching::hide(&app, "t:tt77", false);
        crate::watching::hide(&app, "t:other", false);
        app.db.upsert_source("addon:Quiet Harbour S01E02", "Quiet Harbour S01E02", "playlist", "").unwrap();
        for f in [format!("subs/heard-{a}.srt"), format!("covers/found/i{a}-12.img"), format!("covers/found/i{a}9-12.img"), format!("covers/{a}.jpg")] { let f = main.join(f); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, b"x").unwrap(); }

        std::fs::write(main.join("library.safe.db"), b"Quiet Harbour").unwrap(); // (the daily copy)
        std::fs::write(main.join("app-settings.json"), r#"{"oled":true,"reader_font":18,"past":{"music":["rain"]},"last_backup":5}"#).unwrap();
        assert!(create(&app, "123", true).is_err());
        create(&app, "2580", true).unwrap();
        let dir = dir_of(&main);
        assert!(is_private(&dir) && !is_private(&main) && main_of(&dir) == main && exists(&main) && exists(&dir));
        let p = Db::open(&dir.join("library.db")).unwrap();
        assert!(p.sources().unwrap().is_empty() && p.kv("marks:1").is_none());
        assert_eq!(p.settings().media_dir, dir.join("media").to_string_lossy());
        assert!(!String::from_utf8_lossy(&std::fs::read(dir.join("library.db")).unwrap()).contains("Quiet Harbour"));
        drop(p);
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(dir.join("app-settings.json")).unwrap()).unwrap(), json!({ "oled": true, "reader_font": 18, "auto_backup": false, "welcomed": true }));

        // Wrong codes: a wait after five.
        for _ in 0..4 { assert!(unlock(&main, "0000").unwrap_err().to_string().starts_with("That's not")); }
        let _ = unlock(&main, "0000");
        assert!(unlock(&main, "2580").unwrap_err().to_string().contains("seconds"));
        set(&main, |l| l.until = 0).unwrap();
        unlock(&main, "2580").unwrap();
        assert!(!finger(&main));
        change(&dir, "11223344").unwrap();
        assert!(unlock(&main, "2580").is_err());
        unlock(&main, "11223344").unwrap();

        // In, with the file and where you were; your own file stays in its place.
        assert_eq!(carry(&app, &[sid]).unwrap(), [given.clone()]);
        forget(&app, &[sid]);
        let p = Db::open(&dir.join("library.db")).unwrap();
        let s = p.sources().unwrap();
        let items = p.items(&crate::db::ItemQuery { source: Some(s[0].id), ..Default::default() }).unwrap();
        let one = items.iter().find(|i| i.url.ends_with("/1")).unwrap();
        assert_eq!((s[0].title.as_str(), one.position, one.status.as_str()), ("Quiet Harbour", 7.0, "done"));
        assert!(one.file.starts_with(&*dir.join("media").to_string_lossy()) && std::fs::read(&one.file).unwrap() == b"pages");
        let file = |u: &str| items.iter().find(|i| i.url.ends_with(u)).unwrap().file.clone();
        assert_eq!(file("m/2"), own.to_string_lossy());
        for (u, what) in [("m/3", "far"), ("4.cbz", "given")] { let f = file(u); assert!(f.starts_with(&*dir.join("media").to_string_lossy()) && std::fs::read_to_string(&f).unwrap() == what, "{f}"); }
        assert!(p.kv("next:tt77").is_some() && dir.join("subs").join(format!("heard-{}.srt", one.id)).exists());
        drop(p);
        app.db.delete_source(sid).unwrap();
        // Nothing here says it was ever there, and what's about others stays.
        assert!(!main.join("library.safe.db").exists(), "the daily copy still has it");
        assert!(["next:tt77", "story2:series:tt77"].iter().all(|k| app.db.kv(k).is_none()) && app.db.kv("next:tt7").is_some());
        assert_eq!(app.db.kv("continue.out").unwrap().matches(':').count(), 2, "only the other one: {:?}", app.db.kv("continue.out"));
        assert!(app.db.conn().query_row("SELECT COUNT(*) FROM sources", [], |r| r.get::<_, i64>(0)).unwrap() == 0);
        for (f, there) in [(format!("subs/heard-{a}.srt"), false), (format!("covers/found/i{a}-12.img"), false), (format!("covers/found/i{a}9-12.img"), true), (format!("covers/{a}.jpg"), false)] { assert_eq!(main.join(&f).exists(), there, "{f}"); }

        // In a backup it's locked, and it comes back with the code.
        let made = crate::backup::create(&app).unwrap();
        assert!(!String::from_utf8_lossy(&std::fs::read(&made.path).unwrap()).contains("Quiet Harbour"));
        let other = base.join("other").join("lumen");
        let app2 = crate::boot(other.clone(), 0).await.unwrap().0;
        crate::backup::stage(&app2, &made.path).unwrap();
        crate::backup::apply_pending(&other);
        assert!(exists(&other) && !finger(&other) && dir_of(&other).join(PACKED).exists());
        assert!(unlock(&other, "2580").is_err());
        unlock(&other, "11223344").unwrap();
        assert!(!dir_of(&other).join(PACKED).exists());
        crate::backup::apply_pending(&dir_of(&other));
        let p = Db::open(&dir_of(&other).join("library.db")).unwrap();
        assert_eq!(p.sources().unwrap()[0].title, "Quiet Harbour");
        assert_eq!(p.settings().media_dir, dir_of(&other).join("media").to_string_lossy());
        drop(p);
        remove(&main).unwrap();
        assert!(!exists(&main) && main.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}

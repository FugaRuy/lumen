//! A Mihon-style manga library on top of Lumen's own sources (msrc.rs): browse sources, keep a
//! library with categories, chapter lists with read / bookmark / download state, library updates,
//! history, migration between sources, reading online through a picture cache, and offline
//! downloads (CBZ with ComicInfo.xml, like Mihon).
use crate::again::Again;
use crate::{
    api::R,
    auth::Local,
    db::now,
    jobs::{self, Job},
    msrc::{self, Src},
    tools::safe_name,
    App,
};
use anyhow::{anyhow, bail, Result};
use axum::{
    extract::{Extension, Path, Query, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    path::{Path as FsPath, PathBuf},
    sync::{atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering}, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

/// Your own folder of manga (Mihon's "Local source").
pub const LOCAL: &str = "local";
/// Manga added by pasting a link that no source knows (read with gallery-dl).
pub const LINK: &str = "link";

// ======================= database =======================

pub fn init(app: &App) {
    let c = app.db.conn();
    for sql in [
        "ALTER TABLE sources ADD COLUMN msrc TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE sources ADD COLUMN in_library INTEGER NOT NULL DEFAULT 1",
        "ALTER TABLE sources ADD COLUMN genres TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE sources ADD COLUMN mstatus TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE sources ADD COLUMN artist TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE sources ADD COLUMN reader TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE sources ADD COLUMN last_update INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE sources ADD COLUMN fav_at INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE sources ADD COLUMN fetched_at INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE items ADD COLUMN chap_num REAL",
        "ALTER TABLE items ADD COLUMN date_upload INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE items ADD COLUMN bookmark INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE items ADD COLUMN new_at INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE items ADD COLUMN pages INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE items ADD COLUMN about TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE items ADD COLUMN twin INTEGER NOT NULL DEFAULT 0",
    ] {
        let _ = c.execute(sql, []);
    }
    let _ = c.execute_batch(
        "CREATE TABLE IF NOT EXISTS mcats(id INTEGER PRIMARY KEY, name TEXT NOT NULL, pos INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS mcat_items(source_id INTEGER NOT NULL, cat_id INTEGER NOT NULL, PRIMARY KEY(source_id, cat_id));
         CREATE TABLE IF NOT EXISTS msources(id TEXT PRIMARY KEY, def TEXT NOT NULL, origin TEXT NOT NULL DEFAULT '', installed_at INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS msrc_prefs(id TEXT PRIMARY KEY, enabled INTEGER NOT NULL DEFAULT 1, pinned INTEGER NOT NULL DEFAULT 0, base TEXT NOT NULL DEFAULT '');
         CREATE TABLE IF NOT EXISTS mrepos(url TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', added_at INTEGER NOT NULL DEFAULT 0, index_json TEXT NOT NULL DEFAULT '', checked_at INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS items_new ON items(new_at);
         CREATE INDEX IF NOT EXISTS items_played ON items(last_played);
         CREATE INDEX IF NOT EXISTS items_twin ON items(twin) WHERE twin>0;",
    );
    // Manga added before sources existed: your own folders and pasted links.
    let _ = c.execute("UPDATE sources SET msrc='local' WHERE section='manga' AND msrc='' AND url LIKE 'local:%'", []);
    let _ = c.execute("UPDATE sources SET msrc='link' WHERE section='manga' AND msrc='' AND url LIKE 'http%'", []);
    let _ = c.execute("UPDATE sources SET fav_at=added_at WHERE fav_at=0 AND in_library=1", []);
    // Chapter numbers for chapters saved by older versions.
    let rows: Vec<(i64, String)> = c.prepare("SELECT id, title FROM items WHERE section='manga' AND chap_num IS NULL")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|m| m.filter_map(|x| x.ok()).collect()))
        .unwrap_or_default();
    for (id, t) in rows {
        if let Some(n) = msrc::parse_num(&t) { let _ = c.execute("UPDATE items SET chap_num=?2 WHERE id=?1", params![id, n]); }
    }
    // Chapters by more than one group (versions.rs), for what was there before Lumen knew.
    if c.query_row("SELECT 1 FROM settings WHERE key='kv:twins'", [], |_| Ok(())).is_err() {
        let all: Vec<i64> = c.prepare("SELECT source_id FROM items WHERE section='manga' AND chap_num>=0 AND uploader!='' GROUP BY source_id HAVING COUNT(DISTINCT uploader)>1")
            .and_then(|mut st| st.query_map([], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect())).unwrap_or_default();
        let _ = c.execute_batch("BEGIN");
        for m in all { crate::versions::mark(&c, m); }
        let _ = c.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('kv:twins', '1')", []);
        let _ = c.execute_batch("COMMIT");
    }
}

pub fn q_rows(app: &App, sql: &str, args: &[&dyn rusqlite::ToSql], f: impl Fn(&rusqlite::Row) -> rusqlite::Result<Value>) -> Vec<Value> {
    let c = app.db.conn();
    let Ok(mut st) = c.prepare(sql) else { return vec![] };
    st.query_map(args, |r| f(r)).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
}

pub fn exec(app: &App, sql: &str, args: &[&dyn rusqlite::ToSql]) -> usize {
    app.db.conn().execute(sql, args).unwrap_or(0)
}

pub fn one<T: rusqlite::types::FromSql>(app: &App, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Option<T> {
    app.db.conn().query_row(sql, args, |r| r.get(0)).optional().ok().flatten()
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Manga {
    pub id: i64,
    pub msrc: String,
    pub url: String,
    pub title: String,
    pub thumb: String,
    pub author: String,
    pub in_library: bool,
    pub follow: bool,
    pub fetched_at: i64,
    pub status: String,
}

pub fn manga(app: &App, id: i64) -> Option<Manga> {
    app.db.conn().query_row(
        "SELECT id, msrc, url, title, thumb, author, in_library, follow, fetched_at, mstatus FROM sources WHERE id=?1 AND section='manga'",
        params![id],
        |r| Ok(Manga {
            id: r.get(0)?, msrc: r.get(1)?, url: r.get(2)?, title: r.get(3)?, thumb: r.get(4)?, author: r.get(5)?,
            in_library: r.get::<_, i64>(6)? == 1, follow: r.get::<_, i64>(7)? == 1, fetched_at: r.get(8)?, status: r.get(9)?,
        }),
    ).ok()
}

// ======================= sources =======================

static GEN: AtomicU64 = AtomicU64::new(1);
/// (which library it's of: tests have several in one process)
fn src_cache() -> &'static Mutex<(u64, PathBuf, Vec<Src>)> {
    static C: OnceLock<Mutex<(u64, PathBuf, Vec<Src>)>> = OnceLock::new();
    C.get_or_init(|| Mutex::new((0, PathBuf::new(), vec![])))
}
pub fn sources_changed() { GEN.fetch_add(1, Ordering::SeqCst); }

/// Built-in sources plus the ones you installed (yours win if the id is the same).
pub fn all_sources(app: &App) -> Vec<Src> {
    let gen = GEN.load(Ordering::SeqCst);
    {
        let c = src_cache().lock();
        if c.0 == gen && c.1 == app.data { return c.2.clone(); }
    }
    let mut out: Vec<Src> = msrc::builtins().iter().filter_map(|d| msrc::build(d, "builtin").ok()).collect();
    let rows: Vec<(String, String)> = {
        let c = app.db.conn();
        c.prepare("SELECT def, origin FROM msources ORDER BY installed_at")
            .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|m| m.filter_map(|x| x.ok()).collect()))
            .unwrap_or_default()
    };
    for (def, origin) in rows {
        let Ok(v) = serde_json::from_str::<Value>(&def) else { continue };
        match msrc::build(&v, &origin) {
            Ok(s) => { out.retain(|x| x.id != s.id); out.push(s); }
            Err(e) => eprintln!("source {origin}: {e}"),
        }
    }
    out.extend(crate::ext::sources(app));
    let prefs = prefs(app);
    for s in out.iter_mut().filter(|s| !crate::ext::is(s)) {
        if let Some((_, _, base)) = prefs.get(&s.id) {
            if base.starts_with("http") { s.base = base.trim_end_matches('/').to_string(); s.def["base"] = json!(s.base); }
        }
    }
    *src_cache().lock() = (gen, app.data.clone(), out.clone());
    out
}

/// Sources you switched off.
pub fn switched_off(app: &App) -> HashSet<String> { prefs(app).into_iter().filter(|(_, p)| !p.0).map(|(id, _)| id).collect() }

fn prefs(app: &App) -> HashMap<String, (bool, bool, String)> {
    let c = app.db.conn();
    c.prepare("SELECT id, enabled, pinned, base FROM msrc_prefs")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? == 1, r.get::<_, i64>(2)? == 1, r.get::<_, String>(3)?)))).map(|m| m.filter_map(|x| x.ok()).collect()))
        .unwrap_or_default()
}

/// What a source that was removed was called.
fn gone_name(app: &App, id: &str) -> String { app.db.kv(&format!("srcname:{id}")).unwrap_or_else(|| if id.starts_with('x') && id[1..].bytes().all(|b| b.is_ascii_digit()) { "Unknown source".into() } else { id.to_string() }) }

pub fn get_source(app: &App, id: &str) -> Result<Src> {
    all_sources(app).into_iter().find(|s| s.id == id).ok_or_else(|| anyhow!("The source “{}” isn't installed any more. Install it again (Settings → Manga → Manga sources), or move this manga to another source: ⋮ at the top of its page", gone_name(app, id)))
}

pub fn install(app: &App, def: &Value, origin: &str) -> Result<Src> {
    msrc::check(def)?;
    let s = msrc::build(def, origin)?;
    exec(app, "INSERT INTO msources(id, def, origin, installed_at) VALUES(?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET def=excluded.def, origin=excluded.origin",
        &[&s.id, &def.to_string(), &origin, &now()]);
    sources_changed();
    Ok(s)
}

// ======================= opening and refreshing a manga =======================

/// Find (or create) the entry for a manga from a source. New ones aren't in the library yet.
pub fn open(app: &App, src: &str, url: &str, title: &str, cover: &str) -> Result<i64> {
    // Lists hand out covers as links into Lumen that end with the app: the picture's own address is what's kept.
    let real = cover.strip_prefix("/api/manga/img/").map(|k| registry().lock().get(k).map(|r| r.1.clone()).unwrap_or_default());
    let cover = real.as_deref().unwrap_or(cover);
    // Earlier versions kept such a link, which is no use later.
    exec(app, "UPDATE sources SET thumb='' WHERE url=?1 AND thumb LIKE '/api/manga/img/%'", &[&url]);
    if let Some(id) = one::<i64>(app, "SELECT id FROM sources WHERE url=?1", &[&url]) {
        if !title.is_empty() { exec(app, "UPDATE sources SET title=?2 WHERE id=?1 AND title=''", &[&id, &title]); }
        if !cover.is_empty() { exec(app, "UPDATE sources SET thumb=?2 WHERE id=?1 AND thumb=''", &[&id, &cover]); }
        exec(app, "UPDATE sources SET section='manga', msrc=?2 WHERE id=?1 AND msrc=''", &[&id, &src]);
        return Ok(id);
    }
    let c = app.db.conn();
    c.execute(
        &format!("INSERT INTO sources(id, url, title, kind, added_at, thumb, section, msrc, in_library) VALUES({}, ?1, ?2, 'manga', ?3, ?4, 'manga', ?5, 0)", crate::db::NEXT_SOURCE),
        params![url, title, now(), cover, src],
    )?;
    Ok(c.last_insert_rowid())
}

pub struct Refreshed { pub new: Vec<i64>, pub total: usize }

/// Read the manga's page again: details and/or the chapter list. New chapters are remembered for Updates.
pub async fn refresh(app: &App, id: i64, details: bool, chapters: bool) -> Result<Refreshed> {
    let m = manga(app, id).ok_or_else(|| anyhow!("That manga isn't in Lumen any more"))?;
    match m.msrc.as_str() {
        LOCAL => return refresh_local(app, &m),
        LINK | "" => return refresh_link(app, &m).await,
        _ => {}
    }
    let src = get_source(app, &m.msrc)?;
    let details = details || m.fetched_at == 0;
    // A source made for Mihon gives both at once; Lumen's own are asked one by one.
    let (mut info, mut ready) = (None, None);
    if crate::ext::is(&src) { let (i, l) = crate::ext::update(app, &src, &m, details, chapters).await?; info = i; ready = Some(l); } else { msrc::forget(&m.url); }
    if details {
        let info = match info { Some(i) => i, None if crate::ext::is(&src) => bail!("The source didn't say anything about this manga"), None => msrc::details(&src, &m.url).await? };
        exec(app, "UPDATE sources SET title=CASE WHEN ?2='' THEN title ELSE ?2 END, thumb=CASE WHEN ?3='' THEN thumb ELSE ?3 END, author=?4, artist=?5, summary=?6, genres=?7, mstatus=?8 WHERE id=?1",
            &[&id, &crate::links::one_line(&info.title), &info.cover, &info.author, &info.artist, &info.description, &info.genres.join(", "), &info.status]);
        if !info.cover.is_empty() && info.cover != m.thumb { let _ = std::fs::remove_file(cover_cache(app, id)); }
    }
    if !chapters { return Ok(Refreshed { new: vec![], total: 0 }); }
    let list = match ready { Some(l) => l, None => msrc::chapters(&src, &m.url).await? };
    if list.is_empty() { bail!("No chapters were found. The site may have changed, or this title has none yet"); }
    keep_chapters(app, id, m.in_library, &list)
}

/// Some sites put a code in every address and change it now and then: all chapters were new then, and Lumen had forgotten what you
/// read. A chapter that's gone from the list, while one with the same number (from the same people) came in at an address nobody
/// knew, is the same chapter: it gets the new address, and keeps your place and its download.
fn moved(tx: &rusqlite::Connection, id: i64, list: &[msrc::Chap]) -> Result<()> {
    let old: Vec<(i64, String, f64, String, String)> = {
        let mut st = tx.prepare("SELECT id, url, chap_num, uploader, title FROM items WHERE source_id=?1")?;
        let v = st.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<f64>>(2)?.unwrap_or(-1.0), r.get(3)?, r.get(4)?)))?.filter_map(|x| x.ok()).collect(); v
    };
    let now: HashSet<&str> = list.iter().map(|c| c.url.as_str()).collect();
    let mut gone: Vec<&(i64, String, f64, String, String)> = old.iter().filter(|o| !now.contains(o.1.as_str())).collect();
    if gone.is_empty() { return Ok(()); }
    let had: HashSet<&str> = old.iter().map(|o| o.1.as_str()).collect();
    let fresh: Vec<&msrc::Chap> = list.iter().filter(|c| !had.contains(c.url.as_str())).collect();
    // Exactly the same first; then the same number, if there's just one of that number on both sides.
    for exact in [true, false] {
        for c in &fresh {
            let name = crate::links::one_line(&c.name);
            let same = |o: &(i64, String, f64, String, String)| if let (Some(n), true) = (c.number, o.2 >= 0.0) { o.2 == n && (!exact || o.3 == c.scanlator) } else { exact && o.4 == name && o.3 == c.scanlator };
            let n = gone.iter().filter(|o| same(o)).count();
            if n == 0 || n > 1 && !exact || !exact && fresh.iter().filter(|x| x.number == c.number).count() > 1 { continue; }
            let i = gone.iter().position(|o| same(o)).unwrap_or(0);
            if tx.execute("UPDATE OR IGNORE items SET url=?2 WHERE id=?1", params![gone[i].0, c.url])? > 0 { gone.remove(i); }
        }
    }
    Ok(())
}

/// The chapters as the site has them now: new ones are added, known ones get their name, those that are gone go.
fn keep_chapters(app: &App, id: i64, in_library: bool, list: &[msrc::Chap]) -> Result<Refreshed> {
    let first_time = one::<i64>(app, "SELECT COUNT(*) FROM items WHERE source_id=?1", &[&id]).unwrap_or(0) == 0;
    let mark_new = !first_time && in_library;
    let mut new = vec![];
    {
        let c = app.db.conn();
        let tx = c.unchecked_transaction()?;
        moved(&tx, id, list)?;
        let keep: HashSet<String> = list.iter().map(|x| x.url.clone()).collect();
        for (i, ch) in list.iter().enumerate() {
            let existing: Option<(i64, Option<i64>)> = tx.query_row("SELECT id, source_id FROM items WHERE url=?1", params![ch.url], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            match existing {
                Some((iid, Some(sid))) if sid == id => {
                    tx.execute("UPDATE items SET title=?2, idx=?3, chap_num=?4, date_upload=CASE WHEN ?5>0 THEN ?5 ELSE date_upload END, uploader=?6 WHERE id=?1",
                        params![iid, crate::links::one_line(&ch.name), i as i64, ch.number, ch.date, ch.scanlator])?;
                }
                Some(_) => {} // the same chapter belongs to another entry; leave it there
                None => {
                    tx.execute(&format!("INSERT INTO items(id, source_id, url, title, uploader, idx, added_at, section, preset, chap_num, date_upload, new_at)
                                VALUES({}, ?1, ?2, ?3, ?4, ?5, ?6, 'manga', 'msrc', ?7, ?8, ?9)", crate::db::NEXT_ITEM),
                        params![id, ch.url, crate::links::one_line(&ch.name), ch.scanlator, i as i64, now(), ch.number, ch.date, if mark_new { now() } else { 0 }])?;
                    new.push(tx.last_insert_rowid());
                }
            }
        }
        // Chapters the site removed go too — unless you downloaded them or started reading.
        let gone: Vec<i64> = {
            let mut st = tx.prepare("SELECT id, url FROM items WHERE source_id=?1 AND status!='done' AND watched=0 AND position=0 AND bookmark=0")?;
            let v: Vec<(i64, String)> = st.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|x| x.ok()).collect();
            v.into_iter().filter(|(_, u)| !keep.contains(u)).map(|x| x.0).collect()
        };
        for g in gone { tx.execute("DELETE FROM items WHERE id=?1", params![g])?; }
        crate::versions::mark(&tx, id);
        new.retain(|n| tx.query_row("SELECT new_at>0 FROM items WHERE id=?1", [n], |r| r.get(0)).unwrap_or(false) || !mark_new);
        tx.execute("UPDATE sources SET fetched_at=?2, last_update=CASE WHEN ?3>0 THEN ?2 ELSE last_update END WHERE id=?1", params![id, now(), new.len() as i64 * mark_new as i64])?;
        tx.commit()?;
    }
    Ok(Refreshed { total: list.len(), new: if mark_new { new } else { vec![] } })
}

/// Pasted links: gallery-dl reads the series again.
async fn refresh_link(app: &App, m: &Manga) -> Result<Refreshed> {
    if !m.url.starts_with("http") { return Ok(Refreshed { new: vec![], total: 0 }); }
    let before: HashSet<i64> = q_rows(app, "SELECT id FROM items WHERE source_id=?1", &[&m.id], |r| Ok(json!(r.get::<_, i64>(0)?))).iter().filter_map(Value::as_i64).collect();
    let added = crate::books::add(app, "manga", &m.url, None, false).await?;
    let new: Vec<i64> = added.items.iter().copied().filter(|i| !before.contains(i)).collect();
    for i in &new {
        if let Some(it) = app.db.item(*i) { if let Some(n) = msrc::parse_num(&it.title) { exec(app, "UPDATE items SET chap_num=?2 WHERE id=?1", &[i, &n]); } }
        if !before.is_empty() && m.in_library { exec(app, "UPDATE items SET new_at=?2 WHERE id=?1", &[i, &now()]); }
    }
    exec(app, "UPDATE sources SET fetched_at=?2, last_update=CASE WHEN ?3>0 THEN ?2 ELSE last_update END WHERE id=?1", &[&m.id, &now(), &(new.len() as i64)]);
    Ok(Refreshed { total: added.items.len(), new: if before.is_empty() { vec![] } else { new } })
}

// ======================= the Local source (your own folder) =======================

pub fn local_dir(app: &App) -> PathBuf {
    let s = app.settings();
    if !s.manga_local_dir.trim().is_empty() { PathBuf::from(s.manga_local_dir.trim()) } else { PathBuf::from(&s.media_dir).join("Local manga") }
}

fn chapter_like(p: &FsPath) -> bool {
    if p.is_dir() {
        std::fs::read_dir(p).map(|rd| rd.flatten().any(|e| crate::reader::is_image(&e.file_name().to_string_lossy()))).unwrap_or(false)
    } else {
        matches!(crate::reader::kind_of(p), "images" | "pdf")
    }
}

fn local_list(app: &App, q: &str) -> Vec<(PathBuf, String)> {
    let root = local_dir(app);
    let _ = std::fs::create_dir_all(&root);
    let q = crate::words::Look::new(q);
    let mut out: Vec<(PathBuf, String)> = std::fs::read_dir(&root).into_iter().flatten().flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() || chapter_like(p))
        .map(|p| { let n = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(); (p, n) })
        .filter(|(_, n)| !n.starts_with('.') && q.fits(n))
        .collect();
    out.sort_by(|a, b| crate::reader::natural_cmp(&a.1, &b.1));
    out
}

fn local_cover_file(dir: &FsPath) -> Option<(PathBuf, String)> {
    if dir.is_file() { return crate::reader::image_list(dir).ok()?.first().map(|n| (dir.to_path_buf(), n.clone())); }
    for n in ["cover.jpg", "cover.jpeg", "cover.png", "cover.webp", "folder.jpg"] {
        let p = dir.join(n);
        if p.is_file() { return Some((dir.to_path_buf(), n.to_string())); }
    }
    let mut kids: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| chapter_like(p)).collect();
    kids.sort_by(|a, b| crate::reader::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    let first = kids.first()?;
    crate::reader::image_list(first).ok()?.first().map(|n| (first.clone(), n.clone()))
        .or_else(|| crate::reader::image_list(dir).ok()?.first().map(|n| (dir.to_path_buf(), n.clone())))
}

fn refresh_local(app: &App, m: &Manga) -> Result<Refreshed> {
    let dir = PathBuf::from(m.url.trim_start_matches("local:"));
    if !dir.exists() { bail!("The folder {} isn't there any more", dir.display()); }
    let mut chapters: Vec<PathBuf> = if dir.is_file() { vec![dir.clone()] } else {
        std::fs::read_dir(&dir)?.flatten().map(|e| e.path()).filter(|p| chapter_like(p)).collect()
    };
    // a folder that is itself one chapter
    if chapters.is_empty() && chapter_like(&dir) { chapters.push(dir.clone()); }
    chapters.sort_by(|a, b| crate::reader::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    let first_time = one::<i64>(app, "SELECT COUNT(*) FROM items WHERE source_id=?1", &[&m.id]).unwrap_or(0) == 0;
    let mut new = vec![];
    let c = app.db.conn();
    let tx = c.unchecked_transaction()?;
    let mut keep = HashSet::new();
    for (i, p) in chapters.iter().enumerate() {
        let url = format!("file:{}", p.display());
        keep.insert(url.clone());
        let name = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let num = msrc::parse_num(&name);
        let has: Option<i64> = tx.query_row("SELECT id FROM items WHERE url=?1", params![url], |r| r.get(0)).optional()?;
        match has {
            Some(iid) => { tx.execute("UPDATE items SET idx=?2, chap_num=?3, status='done', file=?4, source_id=?5 WHERE id=?1", params![iid, i as i64, num, p.to_string_lossy(), m.id])?; }
            None => {
                tx.execute(&format!("INSERT INTO items(id, source_id, url, title, idx, added_at, section, preset, chap_num, status, file, new_at) VALUES({}, ?1, ?2, ?3, ?4, ?5, 'manga', 'file', ?6, 'done', ?7, ?8)", crate::db::NEXT_ITEM),
                    params![m.id, url, name, i as i64, now(), num, p.to_string_lossy(), if first_time || !m.in_library { 0 } else { now() }])?;
                new.push(tx.last_insert_rowid());
            }
        }
    }
    let gone: Vec<i64> = {
        let mut st = tx.prepare("SELECT id, url FROM items WHERE source_id=?1")?;
        let v: Vec<(i64, String)> = st.query_map(params![m.id], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|x| x.ok()).collect();
        v.into_iter().filter(|(_, u)| u.starts_with("file:") && !keep.contains(u)).map(|x| x.0).collect()
    };
    for g in gone { tx.execute("DELETE FROM items WHERE id=?1", params![g])?; }
    tx.execute("UPDATE sources SET fetched_at=?2, kind='local' WHERE id=?1", params![m.id, now()])?;
    tx.commit()?;
    Ok(Refreshed { total: chapters.len(), new: if first_time { vec![] } else { new } })
}

// ======================= pictures (covers and pages) =======================

/// Pictures go through Lumen: sites want the right headers, and a cache makes re-reading instant.
/// Only addresses a source gave us can be fetched (a key stands for each one).
fn registry() -> &'static Mutex<HashMap<String, (String, String, String)>> {
    static R: OnceLock<Mutex<HashMap<String, (String, String, String)>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

pub fn img_key(src: &str, url: &str, referer: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("{src}\n{url}").as_bytes());
    let key: String = h.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let mut r = registry().lock();
    if r.len() > 60_000 { r.clear(); }
    r.insert(key.clone(), (src.to_string(), url.to_string(), referer.to_string()));
    key
}

fn img_url(src: &str, url: &str, referer: &str) -> String {
    if url.is_empty() { return String::new(); }
    format!("/api/manga/img/{}", img_key(src, url, referer))
}

fn cache_dir(app: &App) -> PathBuf { app.data.join("mcache") }
fn cover_cache(app: &App, id: i64) -> PathBuf { app.data.join("covers").join(format!("m{id}.img")) }

static WRITES: AtomicUsize = AtomicUsize::new(0);

/// Keep the picture cache under its size limit (oldest pictures go first).
fn prune_cache(app: &App) {
    if !WRITES.fetch_add(1, Ordering::Relaxed).is_multiple_of(40) { return; }
    let cap = app.settings().manga_cache_mb.max(50) as u64 * 1_000_000;
    let dir = cache_dir(app);
    std::thread::spawn(move || {
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = std::fs::read_dir(&dir).into_iter().flatten().flatten()
            .filter_map(|e| { let m = e.metadata().ok()?; Some((m.modified().ok()?, m.len(), e.path())) }).collect();
        let total: u64 = files.iter().map(|f| f.1).sum();
        if total <= cap { return; }
        files.sort_by_key(|f| f.0);
        let mut over = total - cap * 8 / 10;
        for (_, len, p) in files {
            if over == 0 { break; }
            let _ = std::fs::remove_file(p);
            over = over.saturating_sub(len);
        }
    });
}

fn bytes(mime: &str, body: Vec<u8>, max_age: u32) -> Response {
    let mut res = (StatusCode::OK, body).into_response();
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime) { h.insert(header::CONTENT_TYPE, v); }
    if let Ok(v) = HeaderValue::from_str(&format!("private, max-age={max_age}")) { h.insert(header::CACHE_CONTROL, v); }
    res
}

async fn get_picture(app: &App, src_id: &str, url: &str, referer: &str) -> Result<(Vec<u8>, String)> {
    if src_id == LOCAL {
        let p = PathBuf::from(url);
        let (container, name) = local_cover_file(&p).ok_or_else(|| anyhow!("no cover"))?;
        let b = tokio::task::spawn_blocking(move || crate::reader::read_page(&container, &name)).await??;
        let mime = msrc::sniff_mime(&b).unwrap_or("image/jpeg").to_string();
        return Ok((b, mime));
    }
    let headers = match get_source(app, src_id) {
        Ok(s) if crate::ext::is(&s) => return crate::ext::picture(&s, url).await,
        Ok(s) => msrc::image_headers(&s, if referer.is_empty() { &s.base } else { referer }),
        Err(_) => vec![("Referer".to_string(), referer.to_string())],
    };
    msrc::fetch_image(&headers, url).await
}

async fn img_handler(State(app): State<App>, Path(key): Path<String>) -> Response {
    if key.len() != 32 || !key.chars().all(|c| c.is_ascii_hexdigit()) { return StatusCode::BAD_REQUEST.into_response(); }
    let file = cache_dir(&app).join(&key);
    if let Ok(b) = std::fs::read(&file) {
        let mime = msrc::sniff_mime(&b).unwrap_or("image/jpeg");
        return bytes(mime, b, 86_400 * 7);
    }
    let Some((src, url, referer)) = registry().lock().get(&key).cloned() else {
        return (StatusCode::GONE, "This picture link expired. Reopen the chapter").into_response();
    };
    match get_picture(&app, &src, &url, &referer).await {
        Ok((b, mime)) => {
            if src != LOCAL {
                let _ = std::fs::create_dir_all(cache_dir(&app));
                let _ = crate::write_whole(&file, &b);
                prune_cache(&app);
            }
            bytes(&mime, b, 86_400 * 7)
        }
        Err(e) => (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    }
}

async fn cover_handler(State(app): State<App>, Path(id): Path<i64>) -> Response {
    let cache = cover_cache(&app, id);
    if let Ok(b) = std::fs::read(&cache) {
        return bytes(msrc::sniff_mime(&b).unwrap_or("image/jpeg"), b, 3600);
    }
    let Some(m) = manga(&app, id) else { return StatusCode::NOT_FOUND.into_response() };
    let got = if m.msrc == LOCAL {
        get_picture(&app, LOCAL, m.url.trim_start_matches("local:"), "").await.ok()
    } else if m.thumb.starts_with("http") {
        get_picture(&app, &m.msrc, &m.thumb, "").await.ok()
    } else { None };
    // Nothing from the site: the first page of the first saved chapter.
    let got = match got {
        Some(x) => Some(x),
        None => {
            let file: Option<String> = one(&app, "SELECT file FROM items WHERE source_id=?1 AND status='done' AND file!='' ORDER BY idx LIMIT 1", &[&id]);
            match file {
                Some(f) => tokio::task::spawn_blocking(move || -> Option<(Vec<u8>, String)> {
                    let p = PathBuf::from(f);
                    let first = crate::reader::image_list(&p).ok()?.into_iter().next()?;
                    let b = crate::reader::read_page(&p, &first).ok()?;
                    let mime = msrc::sniff_mime(&b).unwrap_or("image/jpeg").to_string();
                    Some((b, mime))
                }).await.ok().flatten(),
                None => None,
            }
        }
    };
    match got {
        Some((b, mime)) => {
            let _ = std::fs::create_dir_all(cache.parent().unwrap());
            let _ = crate::write_whole(&cache, &b);
            bytes(&mime, b, 3600)
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// ======================= downloading chapters =======================

fn xml(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

async fn pages_of(app: &App, src: &Src, url: &str) -> Result<Vec<String>> {
    if crate::ext::is(src) { crate::ext::pages(app, src, url).await } else { msrc::pages(src, url).await }
}

/// Save one chapter for offline reading (a CBZ like Mihon's, or a folder of pictures).
pub async fn download_chapter(app: &App, job: &Job, it: &crate::db::Item, dir: &FsPath, mut cancel: oneshot::Receiver<()>) -> Result<PathBuf> {
    use futures::StreamExt;
    let mid = it.source_id.ok_or_else(|| anyhow!("This chapter has no manga"))?;
    let m = manga(app, mid).ok_or_else(|| anyhow!("The manga was removed"))?;
    let src = get_source(app, &m.msrc)?;
    app.jobs.update(job.id, |j| { j.stage = "finding pages".into(); j.progress = 1.0; });
    let pages = tokio::select! { p = pages_of(app, &src, &it.url) => p?, _ = &mut cancel => bail!("Cancelled") };
    let headers = msrc::image_headers(&src, &it.url);
    let num = one::<f64>(app, "SELECT chap_num FROM items WHERE id=?1", &[&it.id]);
    let name = {
        let t = it.title.trim();
        let starts_num = t.chars().next().is_some_and(|c| c.is_ascii_digit());
        let n = match num { Some(n) if !starts_num && !t.to_lowercase().contains(&format!("{}", n as i64)) => format!("{:04} ", n), _ => String::new() };
        safe_name(&format!("{n}{t}"))
    };
    // (by its number: two groups can each have a "Chapter 5", and their pages ended up in one)
    let tmp = crate::fetch::beside(app, it.id, dir, "pages")?;
    std::fs::create_dir_all(&tmp)?;
    let have: HashSet<String> = std::fs::read_dir(&tmp).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| !n.ends_with(".half")).map(|n| n.split('.').next().unwrap_or("").to_string()).collect();
    let total = pages.len();
    let done = AtomicUsize::new(have.len().min(total));
    let width = 4.max(total.to_string().len());
    let started = Instant::now();
    let todo: Vec<(usize, String)> = pages.iter().cloned().enumerate().filter(|(i, _)| !have.contains(&format!("{:0width$}", i + 1, width = width))).collect();
    let (h_all, tmp_all, src_all) = (headers.clone(), tmp.clone(), src.clone());
    let jobs_iter = todo.into_iter().map(move |(i, u)| {
        let headers = h_all.clone();
        let src = src_all.clone();
        let tmp = tmp_all.clone();
        async move {
            let r = if crate::ext::is(&src) { crate::ext::picture(&src, &u).await } else { msrc::fetch_image(&headers, &u).await };
            match r {
                Ok((b, mime)) => {
                    let path = tmp.join(format!("{:0width$}.{}", i + 1, msrc::ext_for(&mime), width = width));
                    // (whole, or not at all: Lumen can be closed at any moment)
                    let half = path.with_extension("half");
                    match tokio::fs::write(&half, &b).await { Ok(()) => tokio::fs::rename(&half, &path).await.map(|_| b.len()).map_err(|e| anyhow!("{e}")), Err(e) => Err(anyhow!("{e}")) }
                }
                Err(e) => Err(e),
            }
        }
    });
    let mut stream = futures::stream::iter(jobs_iter).buffer_unordered(4);
    let mut failed: Vec<String> = vec![];
    let mut bytes_done = 0usize;
    loop {
        let next = tokio::select! { n = stream.next() => n, _ = &mut cancel => bail!("Cancelled") };
        let Some(r) = next else { break };
        match r {
            Ok(n) => { bytes_done += n; }
            Err(e) => failed.push(e.to_string()),
        }
        let d = done.fetch_add(1, Ordering::Relaxed) + 1;
        let secs = started.elapsed().as_secs_f64().max(0.1);
        app.jobs.update(job.id, |j| {
            j.progress = (d as f32 / total.max(1) as f32 * 97.0).max(2.0);
            j.stage = format!("{d}/{total} pages");
            j.speed = crate::measure::speed(bytes_done as f64 / secs);
        });
    }
    if !failed.is_empty() {
        bail!("{} of {total} pages didn't download ({}). Retry carries on with the missing ones", failed.len(), failed[0]);
    }
    let mut files: Vec<String> = std::fs::read_dir(&tmp)?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| crate::reader::is_image(n)).collect();
    files.sort_by(|a, b| crate::reader::natural_cmp(a, b));
    if files.is_empty() { bail!("No pages were saved"); }
    let info: (String, String, String, String) = app.db.conn().query_row("SELECT author, artist, summary, genres FROM sources WHERE id=?1", params![mid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap_or_default();
    let comicinfo = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ComicInfo xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">\n  <Title>{}</Title>\n  <Series>{}</Series>\n{}  <Writer>{}</Writer>\n  <Penciller>{}</Penciller>\n  <Summary>{}</Summary>\n  <Genre>{}</Genre>\n  <Web>{}</Web>\n  <PageCount>{}</PageCount>\n  <Translator>{}</Translator>\n</ComicInfo>\n",
        xml(&it.title), xml(&m.title), num.map(|n| format!("  <Number>{}</Number>\n", n)).unwrap_or_default(), xml(&info.0), xml(&info.1), xml(&info.2), xml(&info.3), xml(&it.url), files.len(), xml(&it.uploader));
    let out = if app.settings().manga_cbz {
        let dest = unique(dir.join(format!("{name}.cbz")));
        let (tmp2, dest2, files2, part) = (tmp.clone(), dest.clone(), files.clone(), crate::fetch::beside(app, it.id, dir, "cbz")?);
        crate::fetch::about_to_be(app, it.id, &dest);
        tokio::task::spawn_blocking(move || -> Result<()> {
            use std::io::Write;
            let f = std::fs::File::create(&part)?;
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for n in &files2 { z.start_file(n.as_str(), opts)?; z.write_all(&std::fs::read(tmp2.join(n))?)?; }
            z.start_file("ComicInfo.xml", zip::write::SimpleFileOptions::default())?;
            z.write_all(comicinfo.as_bytes())?;
            z.finish()?;
            std::fs::rename(&part, &dest2)?;
            Ok(())
        }).await??;
        let _ = std::fs::remove_dir_all(&tmp);
        dest
    } else {
        std::fs::write(tmp.join("ComicInfo.xml"), comicinfo)?;
        let dest = unique(dir.join(&name));
        crate::fetch::about_to_be(app, it.id, &dest);
        std::fs::rename(&tmp, &dest)?;
        dest
    };
    exec(app, "UPDATE items SET pages=?2 WHERE id=?1", &[&it.id, &(files.len() as i64)]);
    Ok(out)
}

fn unique(p: PathBuf) -> PathBuf {
    if !p.exists() { return p; }
    let stem = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|x| format!(".{}", x.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| p.with_file_name(format!("{stem} ({n}){ext}"))).find(|q| !q.exists()).unwrap()
}

/// Delete a chapter's downloaded file — only files Lumen made itself, never your own.
fn delete_download(app: &App, id: i64) -> bool {
    let Some(it) = app.db.item(id) else { return false };
    if it.status != "done" || it.file.is_empty() || it.preset == "file" || it.url.starts_with("file:") { return false; }
    let p = PathBuf::from(&it.file);
    let media = PathBuf::from(app.settings().media_dir);
    if !p.starts_with(&media) { return false; }
    let ok = crate::undo::delete(&p);
    if ok { app.db.clear_file(id); }
    ok
}

/// Called when a chapter is marked read: delete its download if you asked for that.
pub fn after_read(app: &App, id: i64) {
    crate::track::watched(app, &[id]);
    if !app.settings().manga_delete_read { return; }
    let bm = one::<i64>(app, "SELECT bookmark FROM items WHERE id=?1 AND section='manga'", &[&id]);
    if bm == Some(0) { delete_download(app, id); }
}

fn queue(app: &App, ids: &[i64]) -> usize { queue_as(app, ids, false) }
fn queue_as(app: &App, ids: &[i64], by_itself: bool) -> usize {
    ids.iter().filter(|id| {
        let preset = app.db.item(**id).map(|i| i.preset).unwrap_or_default();
        let p = if preset.is_empty() { "msrc".to_string() } else { preset };
        if by_itself { jobs::enqueue_by_itself(app, **id, &p).is_some() } else { jobs::enqueue_download(app, **id, &p).is_some() }
    }).count()
}

// ======================= library updates =======================

#[derive(Default)]
struct UpdState {
    running: AtomicBool,
    done: AtomicUsize,
    total: AtomicUsize,
    found: AtomicUsize,
    last: AtomicI64,
    current: Mutex<String>,
    errors: Mutex<Vec<Value>>,
}
fn upd() -> &'static UpdState { static U: OnceLock<UpdState> = OnceLock::new(); U.get_or_init(Default::default) }

/// Check library manga for new chapters (all, one category, or some). Returns false if one is running.
/// `quiet`: you asked for it on the Read tab, so new chapters aren't also a notification.
pub fn start_update(app: &App, cat: Option<i64>, only: Option<Vec<i64>>, quiet: bool) -> bool {
    let Some(ids) = begin_update(app, cat, only) else { return false };
    let app = app.clone();
    tokio::spawn(async move { run_update(&app, ids, crate::news::How { quiet, light: false }).await; crate::news::flush(&app); });
    true
}
pub fn updating() -> bool { upd().running.load(Ordering::SeqCst) }
/// How far it is: manga done, how many there are, new chapters found so far.
pub fn update_part() -> Option<(usize, usize, usize)> {
    let u = upd();
    updating().then(|| (u.done.load(Ordering::SeqCst), u.total.load(Ordering::SeqCst), u.found.load(Ordering::SeqCst)))
}

/// The timed update, if it's due, while Lumen is closed (news.rs).
pub async fn update_due(app: &App, how: crate::news::How) {
    if !due(app) { return; }
    let Some(mut ids) = begin_update(app, None, None) else { return };
    // Pasted links need gallery-dl, which only runs while Lumen is open.
    ids.retain(|id| manga(app, *id).is_some_and(|m| m.msrc != LINK && !m.msrc.is_empty()));
    // The ones that weren't looked at for longest first, in case there isn't time for all.
    ids.sort_by_key(|id| manga(app, *id).map(|m| m.fetched_at).unwrap_or(0));
    run_update(app, ids, how).await;
}
fn due(app: &App) -> bool {
    let hours = app.settings().manga_update_hours as i64;
    let last: i64 = app.db.kv("manga_last_update").and_then(|s| s.parse().ok()).unwrap_or(0);
    hours > 0 && !crate::jobs::NO_NET.load(Ordering::Relaxed) && crate::clock::ago(last) >= hours * 3600 && !updating()
}

fn begin_update(app: &App, cat: Option<i64>, only: Option<Vec<i64>>) -> Option<Vec<i64>> {
    let u = upd();
    if u.running.swap(true, Ordering::SeqCst) { return None; }
    let skip_done = app.settings().manga_skip_completed;
    let mut ids: Vec<i64> = match (&only, cat) {
        (Some(v), _) => v.clone(),
        (None, Some(c)) => q_rows(app, "SELECT s.id FROM sources s JOIN mcat_items c ON c.source_id=s.id WHERE c.cat_id=?1 AND s.in_library=1 AND s.section='manga'", &[&c], |r| Ok(json!(r.get::<_, i64>(0)?))).iter().filter_map(Value::as_i64).collect(),
        (None, None) => q_rows(app, "SELECT id FROM sources WHERE in_library=1 AND section='manga' AND (?1=0 OR mstatus NOT IN ('Completed','Cancelled')) AND url NOT LIKE 'lumen:%'", &[&(skip_done as i64)], |r| Ok(json!(r.get::<_, i64>(0)?))).iter().filter_map(Value::as_i64).collect(),
    };
    ids.dedup();
    u.done.store(0, Ordering::SeqCst);
    u.found.store(0, Ordering::SeqCst);
    u.total.store(ids.len(), Ordering::SeqCst);
    u.errors.lock().clear();
    Some(ids)
}

async fn run_update(app: &App, ids: Vec<i64>, how: crate::news::How) {
    use futures::StreamExt;
    // Also when it's stopped halfway (Android ends a check while Lumen is closed).
    struct Done;
    impl Drop for Done { fn drop(&mut self) { let u = upd(); u.current.lock().clear(); u.running.store(false, Ordering::SeqCst); } }
    let _done = Done;
    let auto = app.settings().manga_auto_dl;
    let mut s = futures::stream::iter(ids.into_iter().map(|id| {
        let app = app.clone();
        async move {
            let title = manga(&app, id).map(|m| m.title).unwrap_or_default();
            *upd().current.lock() = title.clone();
            let r = tokio::time::timeout(Duration::from_secs(120), refresh(&app, id, false, true)).await;
            (id, title, r)
        }
    })).buffer_unordered(3);
    while let Some((id, title, r)) = s.next().await {
        let u = upd();
        u.done.fetch_add(1, Ordering::SeqCst);
        match r {
            Ok(Ok(res)) => {
                u.found.fetch_add(res.new.len(), Ordering::SeqCst);
                let follow = manga(app, id).is_some_and(|m| m.follow);
                if (auto || follow) && !res.new.is_empty() { queue_as(app, &res.new, true); }
                // (a chapter list comes newest first)
                for i in res.new.iter().rev() {
                    let Some(it) = app.db.item(*i) else { continue };
                    let open = json!({ "to": "manga", "id": id });
                    crate::news::add(app, crate::news::News { kind: "chapters", key: &format!("item:{i}"), title: &title, text: &it.title, open }, how);
                }
            }
            Ok(Err(e)) => u.errors.lock().push(json!({ "id": id, "title": title, "error": e.to_string() })),
            Err(_) => u.errors.lock().push(json!({ "id": id, "title": title, "error": "took too long" })),
        }
    }
    let u = upd();
    // Nothing could be reached: try again next time (or in half an hour, while Lumen is open).
    if u.errors.lock().len() >= u.total.load(Ordering::SeqCst).max(1) {
        if !how.light { app.db.set_kv("manga_last_update", &(now() - app.settings().manga_update_hours.max(1) as i64 * 3600 + 1800).to_string()); }
        return;
    }
    u.last.store(now(), Ordering::SeqCst);
    app.db.set_kv("manga_last_update", &now().to_string());
}

/// Library updates on a timer (Settings → Manga → "Check for new chapters").
pub async fn update_loop(app: App) {
    tokio::time::sleep(Duration::from_secs(45)).await;
    loop {
        if due(&app) {
            let has = one::<i64>(&app, "SELECT COUNT(*) FROM sources WHERE in_library=1 AND section='manga'", &[]).unwrap_or(0) > 0;
            if has { start_update(&app, None, None, false); } else { app.db.set_kv("manga_last_update", &now().to_string()); }
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}

// ======================= API =======================

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/manga/sources", get(sources_list))
        .route("/api/manga/sources/{id}", post(source_set).delete(source_remove))
        .route("/api/manga/src/{id}/browse", get(browse_get).post(browse))
        .route("/api/manga/open", post(open_h))
        .route("/api/manga/link", post(link_h))
        .route("/api/manga/m/{id}", get(manga_get))
        .route("/api/manga/m/{id}/refresh", post(manga_refresh))
        .route("/api/manga/m/{id}/library", post(manga_library))
        .route("/api/manga/m/{id}/set", post(manga_set))
        .route("/api/manga/m/{id}/download", post(manga_download))
        .route("/api/manga/chapters", post(chapters_action))
        .route("/api/manga/bulk", post(manga_bulk))
        .route("/api/manga/chapter/{id}/pages", get(chapter_pages))
        .route("/api/manga/chapter/{id}/opened", post(chapter_opened))
        .route("/api/manga/img/{key}", get(img_handler))
        .route("/api/manga/cover/{id}", get(cover_handler))
        .route("/api/manga/library", get(library))
        .route("/api/manga/cats", get(cats_list).post(cat_new))
        .route("/api/manga/cats/{id}", post(cat_edit).delete(cat_del))
        .route("/api/manga/cats/assign", post(cat_assign))
        .route("/api/manga/updates", get(updates))
        .route("/api/manga/updates/run", post(updates_run))
        .route("/api/manga/updates/clear", post(updates_clear))
        .route("/api/manga/history", get(history))
        .route("/api/manga/history/remove", post(history_remove))
        .route("/api/manga/repos", get(repos_list).post(repo_add).delete(repo_remove))
        .route("/api/manga/install", post(install_h))
        .route("/api/manga/sites/detect", post(site_detect))
        .route("/api/manga/sites/add", post(site_add))
        .route("/api/manga/migrate", post(migrate))
        .route("/api/manga/{id}/address", get(address_h))
        .route("/api/manga/checked", post(checked_h))
        .route("/api/manga/export-source/{id}", get(export_source))
}

fn src_json(s: &Src, prefs: &HashMap<String, (bool, bool, String)>) -> Value {
    let p = prefs.get(&s.id).cloned().unwrap_or((true, false, String::new()));
    json!({
        "id": s.id, "name": s.name, "lang": s.lang, "base": s.base, "nsfw": s.nsfw, "version": s.version,
        "origin": s.origin, "home": s.def["home"].as_str().unwrap_or(""), "template": s.template, "reading": s.reading, "icon": s.icon,
        "about": s.def["about"].as_str().unwrap_or(""),
        "has_popular": s.has_popular, "has_latest": s.has_latest, "has_search": s.has_search,
        "enabled": p.0, "pinned": p.1, "custom_base": !p.2.is_empty(), "kind": if crate::ext::is(s) { "apk" } else { "rules" }, "settings": s.def["settings"] == true,
    })
}

async fn sources_list(State(app): State<App>) -> R {
    let prefs = prefs(&app);
    let mut list: Vec<Value> = all_sources(&app).iter().map(|s| src_json(s, &prefs)).collect();
    let lp = prefs.get(LOCAL).cloned().unwrap_or((true, false, String::new()));
    list.insert(0, json!({ "id": LOCAL, "name": "Local folder", "lang": "", "kind": "local", "origin": "builtin", "has_popular": true, "has_search": true, "has_latest": false,
        "about": format!("Your own manga in {}", local_dir(&app).display()), "enabled": lp.0, "pinned": lp.1, "base": local_dir(&app).to_string_lossy() }));
    Ok(Json(json!({ "sources": list, "templates": msrc::template_names().iter().map(|(k, n)| json!({ "id": k, "name": n })).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
struct SourceSetB { enabled: Option<bool>, pinned: Option<bool>, base: Option<String> }

async fn source_set(State(app): State<App>, Path(id): Path<String>, Json(b): Json<SourceSetB>) -> R {
    exec(&app, "INSERT OR IGNORE INTO msrc_prefs(id) VALUES(?1)", &[&id]);
    if let Some(e) = b.enabled { exec(&app, "UPDATE msrc_prefs SET enabled=?2 WHERE id=?1", &[&id, &(e as i64)]); }
    if let Some(p) = b.pinned { exec(&app, "UPDATE msrc_prefs SET pinned=?2 WHERE id=?1", &[&id, &(p as i64)]); }
    if let Some(base) = b.base {
        let base = base.trim().trim_end_matches('/').to_string();
        if !base.is_empty() && !base.starts_with("http") { return Err(anyhow!("The address must start with https://").into()); }
        exec(&app, "UPDATE msrc_prefs SET base=?2 WHERE id=?1", &[&id, &base]);
    }
    sources_changed();
    Ok(Json(json!({ "ok": true })))
}

async fn source_remove(State(app): State<App>, Path(id): Path<String>) -> R {
    let n = exec(&app, "DELETE FROM msources WHERE id=?1", &[&id]);
    sources_changed();
    if n == 0 { return Err(anyhow!("Built-in sources can't be removed. You can switch them off instead").into()); }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct BrowseQ { #[serde(default)] filters: Value, #[serde(default)] mode: String, #[serde(default)] q: String, #[serde(default)] page: Option<u32> }

fn in_library_map(app: &App, urls: &[String]) -> HashMap<String, (i64, bool)> {
    let mut out = HashMap::new();
    let c = app.db.conn();
    let Ok(mut st) = c.prepare("SELECT id, in_library FROM sources WHERE url=?1") else { return out };
    for u in urls {
        if let Ok((id, lib)) = st.query_row(params![u], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? == 1))) { out.insert(u.clone(), (id, lib)); }
    }
    out
}

/// A page of what's popular or new on a source (for "Pick for me").
pub async fn cards(app: &App, src: &Src, mode: &str, page: u32) -> anyhow::Result<Vec<Value>> {
    let (l, _) = if crate::ext::is(src) { crate::ext::browse(app, src, mode, "", page, &Default::default()).await? } else { msrc::browse(src, mode, "", page).await? };
    let lib = |u: &str| in_library_map(app, &[u.to_string()]).get(u).map(|x| x.0);
    Ok(l.iter().map(|c| json!({ "url": c.url, "title": c.title, "cover": img_url(&src.id, &c.cover, &src.base), "cover_src": c.cover, "id": lib(&c.url) })).collect())
}
async fn browse_get(s: State<App>, id: Path<String>, Query(q): Query<BrowseQ>) -> R { browse(s, id, Json(q)).await }
async fn browse(State(app): State<App>, Path(id): Path<String>, Json(q): Json<BrowseQ>) -> R {
    let page = q.page.unwrap_or(1).max(1);
    if id == LOCAL {
        let all = local_list(&app, &q.q);
        let per = 60usize;
        let slice: Vec<&(PathBuf, String)> = all.iter().skip((page as usize - 1) * per).take(per).collect();
        let urls: Vec<String> = slice.iter().map(|(p, _)| format!("local:{}", p.display())).collect();
        let lib = in_library_map(&app, &urls);
        let items: Vec<Value> = slice.iter().zip(urls.iter()).map(|((p, n), u)| json!({
            "url": u, "title": n, "cover": img_url(LOCAL, &p.to_string_lossy(), ""), "id": lib.get(u).map(|x| x.0), "in_library": lib.get(u).is_some_and(|x| x.1),
        })).collect();
        return Ok(Json(json!({ "items": items, "has_next": all.len() > page as usize * per })));
    }
    let src = get_source(&app, &id)?;
    let mode = if q.mode.is_empty() { "popular" } else { q.mode.as_str() };
    let (cards, next) = if crate::ext::is(&src) { crate::ext::browse(&app, &src, mode, &q.q, page, &q.filters).await? } else { msrc::browse(&src, mode, &q.q, page).await? };
    let urls: Vec<String> = cards.iter().map(|c| c.url.clone()).collect();
    let lib = in_library_map(&app, &urls);
    let items: Vec<Value> = cards.iter().map(|c| json!({
        "url": c.url, "title": c.title, "cover": img_url(&src.id, &c.cover, &src.base), "cover_src": c.cover,
        "id": lib.get(&c.url).map(|x| x.0), "in_library": lib.get(&c.url).is_some_and(|x| x.1),
    })).collect();
    Ok(Json(json!({ "items": items, "has_next": next })))
}

#[derive(Deserialize)]
struct OpenB { src: String, url: String, #[serde(default)] title: String, #[serde(default)] cover: String, #[serde(default)] library: bool }

async fn open_h(State(app): State<App>, Json(b): Json<OpenB>) -> R {
    if b.src != LOCAL { get_source(&app, &b.src)?; }
    let id = open(&app, &b.src, &b.url, &b.title, &b.cover)?;
    if b.library { set_library(&app, id, true, None); }
    Ok(Json(json!({ "id": id })))
}

/// A pasted link: a source that knows the site reads it; otherwise gallery-dl does.
async fn link_h(State(app): State<App>, Json(b): Json<Value>) -> R {
    let url = b["url"].as_str().unwrap_or("").trim().to_string();
    if !url.starts_with("http") { return Err(anyhow!("Paste a web link (https://…)").into()); }
    let here = msrc::site_id(&url);
    if let Some(src) = all_sources(&app).into_iter().find(|s| !crate::ext::is(s) && msrc::site_id(&s.base) == here) {
        let id = open(&app, &src.id, &url, "", "")?;
        match refresh(&app, id, true, true).await {
            Ok(_) => return Ok(Json(json!({ "id": id, "src": src.id }))),
            Err(e) => {
                // a chapter link, not a series page? fall back to gallery-dl below
                if one::<i64>(&app, "SELECT COUNT(*) FROM items WHERE source_id=?1", &[&id]).unwrap_or(0) == 0 {
                    exec(&app, "DELETE FROM sources WHERE id=?1 AND in_library=0", &[&id]);
                    eprintln!("link via {}: {e}", src.id);
                } else { return Ok(Json(json!({ "id": id, "src": src.id }))); }
            }
        }
    }
    let added = crate::books::add(&app, "manga", &url, None, false).await?;
    exec(&app, "UPDATE sources SET msrc='link', fetched_at=?2 WHERE id=?1 AND msrc=''", &[&added.source_id, &now()]);
    for i in &added.items {
        if let Some(it) = app.db.item(*i) { if let Some(n) = msrc::parse_num(&it.title) { exec(&app, "UPDATE items SET chap_num=?2 WHERE id=?1 AND chap_num IS NULL", &[i, &n]); } }
    }
    set_library(&app, added.source_id, true, None);
    Ok(Json(json!({ "id": added.source_id, "src": LINK })))
}

fn set_library(app: &App, id: i64, on: bool, cats: Option<&[i64]>) {
    if on {
        exec(app, "UPDATE sources SET in_library=1, fav_at=CASE WHEN fav_at=0 OR in_library=0 THEN ?2 ELSE fav_at END WHERE id=?1", &[&id, &now()]);
        if app.settings().manga_auto_dl { exec(app, "UPDATE sources SET follow=1 WHERE id=?1", &[&id]); }
    } else {
        exec(app, "UPDATE sources SET in_library=0 WHERE id=?1", &[&id]);
        exec(app, "DELETE FROM mcat_items WHERE source_id=?1", &[&id]);
        exec(app, "UPDATE items SET new_at=0 WHERE source_id=?1", &[&id]);
    }
    if let Some(c) = cats {
        exec(app, "DELETE FROM mcat_items WHERE source_id=?1", &[&id]);
        for cat in c { exec(app, "INSERT OR IGNORE INTO mcat_items(source_id, cat_id) VALUES(?1, ?2)", &[&id, cat]); }
    }
}

fn chapter_rows(app: &App, id: i64) -> Vec<Value> {
    let jobs = app.jobs.snapshot();
    let mut prog: HashMap<i64, (String, f32, u64, String)> = HashMap::new();
    for j in jobs.iter().filter(|j| ["queued", "running", "paused", "error"].contains(&j.status.as_str())) {
        if let Some(i) = j.item_id { prog.insert(i, (j.status.clone(), j.progress, j.id, j.stage.clone())); }
    }
    let l = crate::versions::list(app, id);
    let shown: HashSet<i64> = crate::versions::chosen(&l, None).into_iter().map(|i| l[i].id).collect();
    q_rows(app, "SELECT id, title, url, idx, status, watched, position, duration, last_played, bookmark, chap_num, date_upload, uploader, new_at, error, pages, twin FROM items WHERE source_id=?1 ORDER BY idx, id", &[&id], |r| {
        let iid: i64 = r.get(0)?;
        let p = prog.get(&iid);
        Ok(json!({
            "id": iid, "title": r.get::<_, String>(1)?, "url": r.get::<_, String>(2)?, "idx": r.get::<_, i64>(3)?, "status": r.get::<_, String>(4)?,
            "read": r.get::<_, i64>(5)? == 1, "position": r.get::<_, f64>(6)?, "duration": r.get::<_, Option<f64>>(7)?, "last_read": r.get::<_, i64>(8)?,
            "bookmark": r.get::<_, i64>(9)? == 1, "num": r.get::<_, Option<f64>>(10)?, "date": r.get::<_, i64>(11)?, "scanlator": r.get::<_, String>(12)?,
            "new": r.get::<_, i64>(13)? > 0, "error": r.get::<_, String>(14)?, "pages": r.get::<_, i64>(15)?,
            // (by more than one group: only one of them is shown)
            "twin": r.get::<_, i64>(16)?, "hidden": !shown.contains(&iid),
            "job": p.map(|x| json!({ "status": x.0, "progress": x.1, "id": x.2, "stage": x.3 })),
        }))
    })
}

fn manga_json(app: &App, id: i64) -> Option<Value> {
    let mut v = app.db.conn().query_row(
        "SELECT id, msrc, url, title, thumb, author, artist, summary, genres, mstatus, in_library, follow, reader, fetched_at, last_update, fav_at, kind FROM sources WHERE id=?1",
        params![id],
        |r| Ok(json!({
            "id": r.get::<_, i64>(0)?, "src": r.get::<_, String>(1)?, "url": r.get::<_, String>(2)?, "title": r.get::<_, String>(3)?,
            "thumb": r.get::<_, String>(4)?, "author": r.get::<_, String>(5)?, "artist": r.get::<_, String>(6)?, "summary": r.get::<_, String>(7)?,
            "genres": r.get::<_, String>(8)?, "status": r.get::<_, String>(9)?, "in_library": r.get::<_, i64>(10)? == 1, "follow": r.get::<_, i64>(11)? == 1,
            "reader": serde_json::from_str::<Value>(&r.get::<_, String>(12)?).unwrap_or(json!({})), "fetched_at": r.get::<_, i64>(13)?,
            "last_update": r.get::<_, i64>(14)?, "fav_at": r.get::<_, i64>(15)?, "kind": r.get::<_, String>(16)?,
        })),
    ).ok()?;
    let src_id = v["src"].as_str().unwrap_or("").to_string();
    let (name, reading, base) = match src_id.as_str() {
        LOCAL => ("Local folder".to_string(), String::new(), String::new()),
        LINK | "" => ("Pasted link".to_string(), String::new(), String::new()),
        s => get_source(app, s).map(|x| (x.name, x.reading, x.base)).unwrap_or((format!("{} (not installed)", gone_name(app, s)), String::new(), String::new())),
    };
    // From a Mihon backup, for a site Lumen doesn't have (yet).
    if let Some(site) = v["url"].as_str().and_then(|u| u.strip_prefix("mihon:")).and_then(|r| r.split_once(':')).map(|x| x.0.to_string()) {
        v["mihon_site"] = json!(site);
        v["src_name"] = json!(format!("{site} (from your Mihon backup)"));
        v["warning"] = json!(format!("This came from your Mihon backup, from “{site}”, which isn't added in Lumen yet. Add that site (Browse → Add a site), or use ⋯ → Migrate to find it on a source you have. Your read chapters come along."));
        return Some(v);
    }
    v["src_name"] = json!(name);
    v["src_reading"] = json!(reading);
    v["src_base"] = json!(base);
    v["cats"] = json!(q_rows(app, "SELECT cat_id FROM mcat_items WHERE source_id=?1", &[&id], |r| Ok(json!(r.get::<_, i64>(0)?))));
    Some(v)
}

async fn manga_get(State(app): State<App>, Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> R {
    let m = manga(&app, id).ok_or_else(|| anyhow!("That manga isn't in Lumen any more"))?;
    let mut warn = Value::Null;
    if (m.fetched_at == 0 || q.contains_key("refresh")) && !m.url.starts_with("mihon:") {
        if let Err(e) = refresh(&app, id, true, true).await { warn = json!(e.to_string()); }
    }
    let mut v = manga_json(&app, id).ok_or_else(|| anyhow!("Not found"))?;
    v["chapters"] = json!(chapter_rows(&app, id));
    if !warn.is_null() || v["mihon_site"].is_null() { v["warning"] = warn; }
    Ok(Json(v))
}

async fn manga_refresh(State(app): State<App>, Path(id): Path<i64>) -> R {
    let r = refresh(&app, id, true, true).await?;
    Ok(Json(json!({ "total": r.total, "new": r.new.len() })))
}

#[derive(Deserialize)]
struct LibB { #[serde(rename = "in")] on: bool, #[serde(default)] cats: Option<Vec<i64>> }

async fn manga_library(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<LibB>) -> R {
    set_library(&app, id, b.on, b.cats.as_deref());
    Ok(Json(json!({ "ok": true })))
}

async fn manga_set(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    if let Some(f) = b["follow"].as_bool() { exec(&app, "UPDATE sources SET follow=?2 WHERE id=?1", &[&id, &(f as i64)]); }
    if b.get("reader").is_some_and(|r| r.is_object()) { exec(&app, "UPDATE sources SET reader=?2 WHERE id=?1", &[&id, &b["reader"].to_string()]); }
    if let Some(t) = b["title"].as_str().filter(|t| !t.trim().is_empty()) { exec(&app, "UPDATE sources SET title=?2 WHERE id=?1", &[&id, &t.trim()]); }
    Ok(Json(json!({ "ok": true })))
}

/// The manga's page on the site itself, to open or share.
async fn address_h(State(app): State<App>, Path(id): Path<i64>) -> R {
    let m = manga(&app, id).ok_or_else(|| anyhow!("That manga isn't in Lumen any more"))?;
    let url = match get_source(&app, &m.msrc) { Ok(s) if crate::ext::is(&s) => crate::ext::address(&app, &s, Some(&m.url), None).await?, _ => m.url.clone() };
    if !url.starts_with("http") { return Err(anyhow!("This manga has no page on the web").into()); }
    Ok(Json(json!({ "url": url })))
}
/// You passed a site's "are you a person" check on the phone.
async fn checked_h(Json(b): Json<Value>) -> R { crate::ext::passed_check(b["url"].as_str().unwrap_or("")).await?; Ok(Json(json!({ "ok": true }))) }

/// "Download next 5", "unread", "all"…
async fn manga_download(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let what = b["what"].as_str().unwrap_or("unread");
    let l = crate::versions::list(&app, id);
    let rows: Vec<(i64, bool, bool)> = crate::versions::chosen(&l, None).into_iter().map(|i| (l[i].id, l[i].read, l[i].done)).collect();
    // where you are: after the last chapter you read
    let start = rows.iter().rposition(|r| r.1).map(|i| i + 1).unwrap_or(0);
    let pick: Vec<i64> = match what {
        "all" => rows.iter().filter(|r| !r.2).map(|r| r.0).collect(),
        "unread" => rows.iter().filter(|r| !r.1 && !r.2).map(|r| r.0).collect(),
        n => {
            let n: usize = n.parse().unwrap_or(1);
            rows.iter().skip(start).filter(|r| !r.1).take(n).filter(|r| !r.2).map(|r| r.0).collect()
        }
    };
    let queued = queue(&app, &pick);
    Ok(Json(json!({ "queued": queued, "picked": pick.len() })))
}

#[derive(Deserialize)]
struct BulkB { manga: Vec<i64>, action: String }

/// The library's selection bar: several manga at once.
async fn manga_bulk(State(app): State<App>, Json(b): Json<BulkB>) -> R {
    let mut n = 0;
    for m in &b.manga {
        let chapters: Vec<(i64, bool, String)> = q_rows(&app, "SELECT id, watched, status FROM items WHERE source_id=?1 ORDER BY idx", &[m], |r| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)? == 1, r.get::<_, String>(2)?])))
            .into_iter().map(|v| (v[0].as_i64().unwrap_or(0), v[1].as_bool().unwrap_or(false), v[2].as_str().unwrap_or("").to_string())).collect();
        let ids: Vec<i64> = chapters.iter().map(|c| c.0).collect();
        match b.action.as_str() {
            "read" => { app.db.set_watched(&ids, true); exec(&app, "UPDATE items SET new_at=0 WHERE source_id=?1", &[m]); for i in &ids { after_read(&app, *i); } n += ids.len(); }
            "unread" => { app.db.set_watched(&ids, false); n += ids.len(); }
            "download" => { let l = crate::versions::list(&app, *m); let pick: Vec<i64> = crate::versions::chosen(&l, None).into_iter().map(|i| &l[i]).filter(|c| !c.read && !c.done).map(|c| c.id).collect(); n += queue(&app, &pick); }
            "remove" => { set_library(&app, *m, false, None); n += 1; }
            _ => return Err(anyhow!("Unknown action").into()),
        }
    }
    Ok(Json(json!({ "done": n })))
}

#[derive(Deserialize)]
struct ChapB { ids: Vec<i64>, action: String }

async fn chapters_action(State(app): State<App>, Json(b): Json<ChapB>) -> R {
    let mut n = 0;
    match b.action.as_str() {
        "read" | "unread" => {
            let r = b.action == "read";
            app.db.set_watched(&b.ids, r);
            for id in &b.ids {
                exec(&app, "UPDATE items SET new_at=0 WHERE id=?1 AND ?2=1", &[id, &(r as i64)]);
                if r { after_read(&app, *id); }
            }
            n = b.ids.len();
        }
        "read_before" => {
            // everything before this chapter (in reading order) counts as read
            for id in &b.ids {
                let Some((sid, idx)) = app.db.conn().query_row("SELECT source_id, idx FROM items WHERE id=?1", params![id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).ok() else { continue };
                let ids: Vec<i64> = q_rows(&app, "SELECT id FROM items WHERE source_id=?1 AND idx<?2 AND watched=0", &[&sid, &idx], |r| Ok(json!(r.get::<_, i64>(0)?))).iter().filter_map(Value::as_i64).collect();
                app.db.set_watched(&ids, true);
                for i in &ids { exec(&app, "UPDATE items SET new_at=0 WHERE id=?1", &[i]); after_read(&app, *i); }
                n += ids.len();
            }
        }
        "bookmark" | "unbookmark" => {
            for id in &b.ids { n += exec(&app, "UPDATE items SET bookmark=?2 WHERE id=?1", &[id, &((b.action == "bookmark") as i64)]); }
        }
        "download" => n = queue(&app, &b.ids),
        "delete" => {
            for id in &b.ids {
                // stop a download in progress first
                for j in app.jobs.snapshot().iter().filter(|j| j.item_id == Some(*id) && ["queued", "running", "paused"].contains(&j.status.as_str())) { app.jobs.cancel(j.id); }
                if delete_download(&app, *id) { n += 1; }
            }
        }
        "cancel" => {
            for id in &b.ids {
                for j in app.jobs.snapshot().iter().filter(|j| j.item_id == Some(*id) && ["queued", "running", "paused"].contains(&j.status.as_str())) { app.jobs.cancel(j.id); n += 1; }
                app.db.set_status(*id, "remote", None, "");
            }
        }
        "seen" => for id in &b.ids { n += exec(&app, "UPDATE items SET new_at=0 WHERE id=?1", &[id]); },
        _ => return Err(anyhow!("Unknown action").into()),
    }
    Ok(Json(json!({ "done": n })))
}

/// Pages of a chapter: from the downloaded file if there is one, otherwise read online.
async fn chapter_pages(State(app): State<App>, Path(id): Path<i64>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow!("That chapter isn't in Lumen any more"))?;
    let mid = it.source_id.unwrap_or(0);
    let m = manga(&app, mid);
    let (prev, next) = {
        let l = crate::versions::list(&app, mid);
        let j = |c: Option<&crate::versions::Chapter>| c.map_or(Value::Null, |c| json!({ "id": c.id, "title": c.title, "status": if c.done { "done" } else { "remote" } }));
        let (a, b) = crate::versions::around(&l, id);
        (j(a), j(b))
    };
    let base = json!({ "item": it, "prev": prev, "next": next, "manga": m.as_ref().map(|m| json!({ "id": m.id, "title": m.title, "src": m.msrc })) });
    if it.status == "done" && !it.file.is_empty() && FsPath::new(&it.file).exists() {
        let p = PathBuf::from(&it.file);
        let kind = crate::reader::kind_of(&p);
        if kind == "pdf" { let mut v = base; v["type"] = json!("pdf"); v["src"] = json!(format!("/media/{id}")); return Ok(Json(v)); }
        let n = tokio::task::spawn_blocking(move || crate::reader::image_list(&p).map(|l| l.len())).await??;
        let mut v = base;
        v["type"] = json!("images");
        v["local"] = json!(true);
        v["pages"] = json!((0..n).map(|i| format!("/api/read/item/{id}/page/{i}")).collect::<Vec<_>>());
        return Ok(Json(v));
    }
    let m = m.ok_or_else(|| anyhow!("This chapter has no manga"))?;
    if m.msrc == LOCAL || m.msrc == LINK || m.msrc.is_empty() {
        return Err(anyhow!("Download this chapter first. It can't be read online").into());
    }
    let src = get_source(&app, &m.msrc)?;
    let pages = pages_of(&app, &src, &it.url).await?;
    exec(&app, "UPDATE items SET pages=?2 WHERE id=?1", &[&id, &(pages.len() as i64)]);
    let mut v = base;
    v["type"] = json!("images");
    v["local"] = json!(false);
    v["pages"] = json!(pages.iter().map(|u| img_url(&src.id, u, &it.url)).collect::<Vec<_>>());
    Ok(Json(v))
}

/// The reader opened a chapter: it goes to History, and the next ones download ahead if you asked.
async fn chapter_opened(State(app): State<App>, Path(id): Path<i64>) -> R {
    app.db.touch_played(id);
    exec(&app, "UPDATE items SET new_at=0 WHERE id=?1", &[&id]);
    let ahead = app.settings().manga_ahead as i64;
    let mut queued = 0;
    if ahead > 0 {
        // (bound first: a lock held inside the `if let` would block the lookups below)
        let here: Option<i64> = app.db.conn().query_row("SELECT source_id FROM items WHERE id=?1", params![id], |r| r.get(0)).ok();
        if let Some(sid) = here {
            if manga(&app, sid).is_some_and(|m| m.in_library && m.msrc != LOCAL) {
                let l = crate::versions::list(&app, sid);
                let ids: Vec<i64> = crate::versions::after(&l, id).into_iter().filter(|c| !c.read).take(ahead as usize).filter(|c| !c.done).map(|c| c.id).collect();
                queued = queue(&app, &ids);
            }
        }
    }
    Ok(Json(json!({ "queued": queued })))
}

async fn library(State(app): State<App>) -> R {
    exec(&app, "UPDATE sources SET msrc='local' WHERE section='manga' AND msrc='' AND url LIKE 'local:%'", &[]);
    exec(&app, "UPDATE sources SET msrc='link' WHERE section='manga' AND msrc='' AND url LIKE 'http%'", &[]);
    let manga = q_rows(&app,
        "SELECT s.id, s.title, s.thumb, s.msrc, s.url, s.author, s.mstatus, s.follow, s.last_update, s.fav_at, s.kind,
           (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND (i.twin=0 OR i.twin=i.id)),
           (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.watched=0 AND (i.twin=0 OR i.twin=i.id)),
           (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.status='done'),
           (SELECT COALESCE(MAX(i.last_played),0) FROM items i WHERE i.source_id=s.id),
           (SELECT GROUP_CONCAT(c.cat_id) FROM mcat_items c WHERE c.source_id=s.id),
           (SELECT i.id FROM items i WHERE i.source_id=s.id AND i.status='done' ORDER BY i.idx LIMIT 1),
           (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.new_at>0 AND i.watched=0),
           (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.watched=0 AND i.position>0),
           (SELECT COALESCE(MAX(i.date_upload),0) FROM items i WHERE i.source_id=s.id)
         FROM sources s WHERE s.section='manga' AND s.in_library=1",
        &[],
        |r| Ok(json!({
            "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "thumb": r.get::<_, String>(2)?, "src": r.get::<_, String>(3)?,
            "url": r.get::<_, String>(4)?, "author": r.get::<_, String>(5)?, "status": r.get::<_, String>(6)?, "follow": r.get::<_, i64>(7)? == 1,
            "last_update": r.get::<_, i64>(8)?, "fav_at": r.get::<_, i64>(9)?, "kind": r.get::<_, String>(10)?,
            "total": r.get::<_, i64>(11)?, "unread": r.get::<_, i64>(12)?, "downloaded": r.get::<_, i64>(13)?, "last_read": r.get::<_, i64>(14)?,
            "cats": r.get::<_, Option<String>>(15)?.unwrap_or_default().split(',').filter_map(|x| x.parse::<i64>().ok()).collect::<Vec<_>>(),
            "first_done": r.get::<_, Option<i64>>(16)?, "new": r.get::<_, i64>(17)?, "started": r.get::<_, i64>(18)? > 0, "latest_chapter": r.get::<_, i64>(19)?,
        })),
    );
    let names: HashMap<String, String> = all_sources(&app).into_iter().map(|s| (s.id, s.name)).collect();
    let manga: Vec<Value> = manga.into_iter().map(|mut m| {
        let s = m["src"].as_str().unwrap_or("").to_string();
        m["src_name"] = json!(match s.as_str() { LOCAL => "Local folder".to_string(), LINK | "" => "Pasted link".to_string(), x => names.get(x).cloned().unwrap_or_else(|| x.to_string()) });
        m
    }).collect();
    Ok(Json(json!({ "manga": manga, "cats": cats(&app), "updating": upd().running.load(Ordering::SeqCst) })))
}

fn cats(app: &App) -> Vec<Value> {
    q_rows(app, "SELECT id, name, pos, (SELECT COUNT(*) FROM mcat_items c JOIN sources s ON s.id=c.source_id WHERE c.cat_id=mcats.id AND s.in_library=1) FROM mcats ORDER BY pos, id", &[],
        |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "pos": r.get::<_, i64>(2)?, "count": r.get::<_, i64>(3)? })))
}

async fn cats_list(State(app): State<App>) -> R { Ok(Json(json!(cats(&app)))) }

async fn cat_new(State(app): State<App>, Json(b): Json<Value>) -> R {
    let name = b["name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() { return Err(anyhow!("Give the category a name").into()); }
    let pos = one::<i64>(&app, "SELECT COALESCE(MAX(pos),0)+1 FROM mcats", &[]).unwrap_or(1);
    let c = app.db.conn();
    c.execute("INSERT INTO mcats(name, pos) VALUES(?1, ?2)", params![name, pos])?;
    Ok(Json(json!({ "id": c.last_insert_rowid() })))
}

async fn cat_edit(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    if let Some(n) = b["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) { exec(&app, "UPDATE mcats SET name=?2 WHERE id=?1", &[&id, &n]); }
    if let Some(dir) = b["move"].as_i64() {
        // swap with the neighbour
        let list: Vec<i64> = cats(&app).iter().filter_map(|c| c["id"].as_i64()).collect();
        if let Some(i) = list.iter().position(|x| *x == id) {
            let j = i as i64 + dir.signum();
            if j >= 0 && (j as usize) < list.len() {
                let mut l = list.clone();
                l.swap(i, j as usize);
                for (p, cid) in l.iter().enumerate() { exec(&app, "UPDATE mcats SET pos=?2 WHERE id=?1", &[cid, &(p as i64)]); }
            }
        }
    }
    Ok(Json(json!({ "ok": true })))
}

async fn cat_del(State(app): State<App>, Path(id): Path<i64>) -> R {
    exec(&app, "DELETE FROM mcat_items WHERE cat_id=?1", &[&id]);
    exec(&app, "DELETE FROM mcats WHERE id=?1", &[&id]);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AssignB { manga: Vec<i64>, cats: Vec<i64>, #[serde(default)] mode: String }

async fn cat_assign(State(app): State<App>, Json(b): Json<AssignB>) -> R {
    for m in &b.manga {
        if b.mode != "add" { exec(&app, "DELETE FROM mcat_items WHERE source_id=?1", &[m]); }
        for c in &b.cats { exec(&app, "INSERT OR IGNORE INTO mcat_items(source_id, cat_id) VALUES(?1, ?2)", &[m, c]); }
    }
    Ok(Json(json!({ "ok": true })))
}

fn upd_json() -> Value {
    let u = upd();
    json!({
        "running": u.running.load(Ordering::SeqCst), "done": u.done.load(Ordering::SeqCst), "total": u.total.load(Ordering::SeqCst),
        "found": u.found.load(Ordering::SeqCst), "current": u.current.lock().clone(), "errors": u.errors.lock().clone(),
    })
}

async fn updates(State(app): State<App>) -> R {
    let list = q_rows(&app,
        "SELECT i.id, i.title, i.source_id, s.title, s.thumb, s.msrc, i.new_at, i.watched, i.status, i.position, i.duration, i.chap_num, i.bookmark, i.error
         FROM items i JOIN sources s ON s.id=i.source_id WHERE i.section='manga' AND i.new_at>0 AND s.in_library=1 ORDER BY i.new_at DESC, i.idx DESC LIMIT 400",
        &[],
        |r| Ok(json!({
            "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "manga": r.get::<_, i64>(2)?, "manga_title": r.get::<_, String>(3)?,
            "thumb": r.get::<_, String>(4)?, "src": r.get::<_, String>(5)?, "at": r.get::<_, i64>(6)?, "read": r.get::<_, i64>(7)? == 1,
            "status": r.get::<_, String>(8)?, "position": r.get::<_, f64>(9)?, "duration": r.get::<_, Option<f64>>(10)?, "num": r.get::<_, Option<f64>>(11)?,
            "bookmark": r.get::<_, i64>(12)? == 1, "error": r.get::<_, String>(13)?,
        })),
    );
    let last: i64 = app.db.kv("manga_last_update").and_then(|s| s.parse().ok()).unwrap_or(0);
    Ok(Json(json!({ "list": list, "state": upd_json(), "last": last, "every": app.settings().manga_update_hours })))
}

async fn updates_run(State(app): State<App>, Json(b): Json<Value>) -> R {
    let only = b["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect::<Vec<_>>());
    let started = start_update(&app, b["cat"].as_i64(), only, true);
    Ok(Json(json!({ "started": started, "state": upd_json() })))
}

async fn updates_clear(State(app): State<App>) -> R {
    exec(&app, "UPDATE items SET new_at=0 WHERE section='manga' AND new_at>0", &[]);
    Ok(Json(json!({ "ok": true })))
}

async fn history(State(app): State<App>) -> R {
    let list = q_rows(&app,
        "SELECT i.id, i.title, i.source_id, s.title, s.thumb, s.msrc, i.last_played, i.watched, i.position, i.duration, i.chap_num, i.status
         FROM items i JOIN sources s ON s.id=i.source_id
         WHERE i.section='manga' AND i.last_played>0
           AND i.id=(SELECT i2.id FROM items i2 WHERE i2.source_id=i.source_id AND i2.last_played>0 ORDER BY i2.last_played DESC LIMIT 1)
         ORDER BY i.last_played DESC LIMIT 300",
        &[],
        |r| Ok(json!({
            "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "manga": r.get::<_, i64>(2)?, "manga_title": r.get::<_, String>(3)?,
            "thumb": r.get::<_, String>(4)?, "src": r.get::<_, String>(5)?, "at": r.get::<_, i64>(6)?, "read": r.get::<_, i64>(7)? == 1,
            "position": r.get::<_, f64>(8)?, "duration": r.get::<_, Option<f64>>(9)?, "num": r.get::<_, Option<f64>>(10)?, "status": r.get::<_, String>(11)?,
        })),
    );
    // what to read next for each: the chapter after the last one read
    let list: Vec<Value> = list.into_iter().map(|mut h| {
        if h["read"].as_bool() == Some(true) {
            let mid = h["manga"].as_i64().unwrap_or(0);
            let id = h["id"].as_i64().unwrap_or(0);
            let l = crate::versions::list(&app, mid);
            let next: Option<(i64, String)> = crate::versions::around(&l, id).1.map(|c| (c.id, c.title.clone()));
            if let Some((nid, nt)) = next { h["next"] = json!({ "id": nid, "title": nt }); }
        }
        h
    }).collect();
    Ok(Json(json!({ "list": list })))
}

async fn history_remove(State(app): State<App>, Json(b): Json<Value>) -> R {
    if let Some(m) = b["manga"].as_i64() { exec(&app, "UPDATE items SET last_played=0 WHERE source_id=?1", &[&m]); }
    if let Some(i) = b["id"].as_i64() { exec(&app, "UPDATE items SET last_played=0 WHERE id=?1", &[&i]); }
    if b["all"].as_bool() == Some(true) { exec(&app, "UPDATE items SET last_played=0 WHERE section='manga'", &[]); }
    Ok(Json(json!({ "ok": true })))
}

// ---------- repositories (lists of sources other people publish) ----------

async fn fetch_json(url: &str) -> Result<Value> {
    let res = reqwest::Client::builder().user_agent(msrc::UA).timeout(Duration::from_secs(25)).build()?
        .get(url).again().await.map_err(|e| anyhow!("Couldn't reach {}: {e}", msrc::host_of(url)))?;
    if !res.status().is_success() { bail!("{} answered with an error ({})", msrc::host_of(url), res.status()); }
    let t = crate::again::UpTo::text_up_to(res, 40 << 20).await?;
    serde_json::from_str(t.trim_start_matches('\u{feff}')).map_err(|_| anyhow!("That link doesn't lead to a Lumen source or source list (JSON)"))
}

fn repo_entries(url: &str, index: &Value) -> Vec<Value> {
    index["sources"].as_array().into_iter().flatten().filter_map(|e| {
        let id = e["id"].as_str()?.to_string();
        let file = e["url"].as_str().or(e["file"].as_str()).map(|f| msrc::absolute(url, f)).unwrap_or_default();
        Some(json!({ "id": id, "name": e["name"].as_str().unwrap_or(&id), "lang": e["lang"].as_str().unwrap_or(""), "version": e["version"].as_u64().unwrap_or(1),
            "nsfw": e["nsfw"].as_bool().unwrap_or(false), "about": e["about"].as_str().unwrap_or(""), "url": file, "repo": url, "inline": e.get("pages").is_some() }))
    }).collect()
}

async fn repos_list(State(app): State<App>) -> R {
    let repos: Vec<(String, String, String, i64)> = q_rows(&app, "SELECT url, name, index_json, checked_at FROM mrepos ORDER BY added_at", &[], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?])))
        .into_iter().map(|v| (v[0].as_str().unwrap_or("").into(), v[1].as_str().unwrap_or("").into(), v[2].as_str().unwrap_or("").into(), v[3].as_i64().unwrap_or(0))).collect();
    let installed: HashMap<String, (u32, String)> = all_sources(&app).into_iter().map(|s| (s.id.clone(), (s.version, s.origin.clone()))).collect();
    let mut out = vec![];
    let mut available = vec![];
    for (url, name, idx, checked) in repos {
        // refresh lists older than 6 hours
        let index = if crate::clock::ago(checked) > 6 * 3600 {
            match fetch_json(&url).await {
                Ok(v) => { exec(&app, "UPDATE mrepos SET index_json=?2, checked_at=?3, name=CASE WHEN ?4='' THEN name ELSE ?4 END WHERE url=?1", &[&url, &v.to_string(), &now(), &v["name"].as_str().unwrap_or("")]); v }
                Err(_) => serde_json::from_str(&idx).unwrap_or(json!({})),
            }
        } else { serde_json::from_str(&idx).unwrap_or(json!({})) };
        let entries = repo_entries(&url, &index);
        out.push(json!({ "url": url, "name": if name.is_empty() { index["name"].as_str().unwrap_or("").to_string() } else { name }, "count": entries.len() }));
        for mut e in entries {
            let id = e["id"].as_str().unwrap_or("").to_string();
            let inst = installed.get(&id);
            e["installed"] = json!(inst.is_some());
            e["update"] = json!(inst.is_some_and(|(v, _)| (*v as u64) < e["version"].as_u64().unwrap_or(1)));
            available.push(e);
        }
    }
    Ok(Json(json!({ "repos": out, "available": available })))
}

/// Add a source list — or, if the link is a single source, install it straight away.
async fn repo_add(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    let url = b["url"].as_str().unwrap_or("").trim().to_string();
    if !url.starts_with("http") { return Err(anyhow!("Paste a link that starts with https://").into()); }
    let v = fetch_json(&url).await?;
    if v.get("pages").is_some() && v.get("base").is_some() {
        let s = install(&app, &v, &url)?;
        return Ok(Json(json!({ "installed": s.id, "name": s.name })));
    }
    Ok(Json(repo_keep(&app, &url, &v)?))
}
pub async fn repo_save(app: &App, url: &str) -> Result<Value> { let v = fetch_json(url).await?; repo_keep(app, url, &v) }
fn repo_keep(app: &App, url: &str, v: &Value) -> Result<Value> {
    if !v["sources"].is_array() { bail!("That isn't a Lumen source list"); }
    exec(app, "INSERT INTO mrepos(url, name, added_at, index_json, checked_at) VALUES(?1, ?2, ?3, ?4, ?3) ON CONFLICT(url) DO UPDATE SET index_json=excluded.index_json, checked_at=excluded.checked_at",
        &[&url, &v["name"].as_str().unwrap_or(""), &now(), &v.to_string()]);
    Ok(json!({ "repo": url, "count": repo_entries(url, v).len() }))
}

async fn repo_remove(State(app): State<App>, Json(b): Json<Value>) -> R {
    exec(&app, "DELETE FROM mrepos WHERE url=?1", &[&b["url"].as_str().unwrap_or("")]);
    Ok(Json(json!({ "ok": true })))
}

/// Install (or update) a source: from a source list, from its link, or pasted rules.
async fn install_h(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    let (def, origin) = if let Some(d) = b.get("def").filter(|d| d.is_object()) {
        (d.clone(), "pasted".to_string())
    } else if let Some(t) = b["text"].as_str() {
        (serde_json::from_str::<Value>(t).map_err(|e| anyhow!("That isn't valid JSON: {e}"))?, "pasted".to_string())
    } else if let (Some(repo), Some(id)) = (b["repo"].as_str(), b["id"].as_str()) {
        let idx: String = one(&app, "SELECT index_json FROM mrepos WHERE url=?1", &[&repo]).unwrap_or_default();
        let index: Value = serde_json::from_str(&idx).unwrap_or(json!({}));
        let entry = index["sources"].as_array().into_iter().flatten().find(|e| e["id"].as_str() == Some(id)).cloned().ok_or_else(|| anyhow!("That source isn't in the list any more"))?;
        let def = if entry.get("pages").is_some() { entry } else {
            let file = entry["url"].as_str().or(entry["file"].as_str()).map(|f| msrc::absolute(repo, f)).ok_or_else(|| anyhow!("The list doesn't say where this source is"))?;
            fetch_json(&file).await?
        };
        (def, repo.to_string())
    } else if let Some(url) = b["url"].as_str() {
        (fetch_json(url).await?, url.to_string())
    } else {
        return Err(anyhow!("Nothing to install").into());
    };
    let s = install(&app, &def, &origin)?;
    Ok(Json(json!({ "installed": s.id, "name": s.name })))
}

/// "Add a site": recognise its layout, try it, and show what it found.
async fn site_detect(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    let url = b["url"].as_str().unwrap_or("");
    let d = msrc::detect(url).await?;
    let def = msrc::site_def(&d);
    let src = msrc::build(&def, "site")?;
    let mut sample = vec![];
    let mut err = Value::Null;
    for mode in ["popular", "latest"] {
        match msrc::browse(&src, mode, "", 1).await {
            Ok((cards, _)) if !cards.is_empty() => { sample = cards.into_iter().take(12).map(|c| json!({ "title": c.title, "cover": img_url(&src.id, &c.cover, &src.base) })).collect(); break; }
            Ok(_) => {}
            Err(e) => err = json!(e.to_string()),
        }
    }
    Ok(Json(json!({ "detected": d, "def": def, "sample": sample, "error": err, "exists": all_sources(&app).iter().any(|s| s.id == src.id) })))
}

async fn site_add(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    let mut def = b["def"].clone();
    if !def.is_object() { return Err(anyhow!("Nothing to add").into()); }
    if let Some(n) = b["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) { def["name"] = json!(n); }
    if let Some(n) = b["nsfw"].as_bool() { def["nsfw"] = json!(n); }
    let s = install(&app, &def, "site")?;
    Ok(Json(json!({ "installed": s.id, "name": s.name })))
}

async fn export_source(State(app): State<App>, Path(id): Path<String>) -> Response {
    let def: Option<String> = one(&app, "SELECT def FROM msources WHERE id=?1", &[&id]);
    let def = def.or_else(|| msrc::builtins().into_iter().find(|d| d["id"].as_str() == Some(id.as_str())).map(|d| d.to_string()));
    match def.and_then(|d| serde_json::from_str::<Value>(&d).ok()) {
        Some(v) => {
            let mut res = (StatusCode::OK, serde_json::to_string_pretty(&v).unwrap_or_default()).into_response();
            res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
            if let Ok(h) = HeaderValue::from_str(&format!("attachment; filename=\"{}.json\"", safe_name(&id))) { res.headers_mut().insert(header::CONTENT_DISPOSITION, h); }
            res
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// ---------- migration ----------

#[derive(Deserialize)]
struct MigrateB { from: i64, src: String, url: String, #[serde(default)] title: String, #[serde(default)] cover: String, #[serde(default)] keep_old: bool }

/// Move a manga to another source, keeping what you read, bookmarks, categories and settings.
async fn migrate(State(app): State<App>, Json(b): Json<MigrateB>) -> R {
    let old = manga(&app, b.from).ok_or_else(|| anyhow!("The manga to move isn't there any more"))?;
    get_source(&app, &b.src)?;
    let new_id = open(&app, &b.src, &b.url, &b.title, &b.cover)?;
    if new_id == old.id { return Err(anyhow!("That's the same entry").into()); }
    refresh(&app, new_id, true, true).await?;
    // read / bookmarked chapters, matched by chapter number
    let old_rows: Vec<(Option<f64>, bool, bool)> = q_rows(&app, "SELECT chap_num, watched, bookmark FROM items WHERE source_id=?1", &[&old.id],
        |r| Ok(json!([r.get::<_, Option<f64>>(0)?, r.get::<_, i64>(1)? == 1, r.get::<_, i64>(2)? == 1])))
        .into_iter().map(|v| (v[0].as_f64(), v[1].as_bool().unwrap_or(false), v[2].as_bool().unwrap_or(false))).collect();
    let read: Vec<f64> = old_rows.iter().filter(|r| r.1).filter_map(|r| r.0).collect();
    let marks: Vec<f64> = old_rows.iter().filter(|r| r.2).filter_map(|r| r.0).collect();
    let new_rows: Vec<(i64, Option<f64>)> = q_rows(&app, "SELECT id, chap_num FROM items WHERE source_id=?1", &[&new_id], |r| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, Option<f64>>(1)?])))
        .into_iter().map(|v| (v[0].as_i64().unwrap_or(0), v[1].as_f64())).collect();
    let near = |a: f64, list: &[f64]| list.iter().any(|b| (a - b).abs() < 0.001);
    let mut copied = 0;
    for (id, num) in &new_rows {
        let Some(n) = num else { continue };
        if near(*n, &read) { app.db.set_watched(&[*id], true); copied += 1; }
        if near(*n, &marks) { exec(&app, "UPDATE items SET bookmark=1 WHERE id=?1", &[id]); }
    }
    exec(&app, "UPDATE sources SET in_library=1, follow=?2, reader=(SELECT reader FROM sources WHERE id=?3), fav_at=(SELECT CASE WHEN fav_at>0 THEN fav_at ELSE ?4 END FROM sources WHERE id=?3) WHERE id=?1",
        &[&new_id, &(old.follow as i64), &old.id, &now()]);
    exec(&app, "INSERT OR IGNORE INTO mcat_items(source_id, cat_id) SELECT ?1, cat_id FROM mcat_items WHERE source_id=?2", &[&new_id, &old.id]);
    if !b.keep_old { set_library(&app, old.id, false, None); }
    Ok(Json(json!({ "id": new_id, "copied": copied })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_chapter_that_moved_is_the_same_one() {
        let app = crate::test_app();
        let id = open(&app, "x", "https://m.example/one", "One", "").unwrap();
        let ch = |url: &str, n: f64, by: &str, name: &str| msrc::Chap { url: format!("https://m.example/{url}"), name: name.into(), number: (n >= 0.0).then_some(n), date: 0, scanlator: by.into() };
        let rows = || q_rows(&app, "SELECT id, url, watched, position, new_at>0 FROM items WHERE source_id=?1 ORDER BY idx", &[&id], |r| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, f64>(3)?, r.get::<_, bool>(4)?])));
        let first = vec![ch("aa/3", 3.0, "A", "Chapter 3"), ch("aa/2b", 2.0, "B", "Chapter 2"), ch("aa/2", 2.0, "A", "Chapter 2"), ch("aa/1", 1.0, "", "Chapter 1"), ch("aa/x", -1.0, "", "Extra")];
        assert_eq!(keep_chapters(&app, id, true, &first).unwrap().new.len(), 0);
        let was = rows();
        app.db.conn().execute("UPDATE items SET watched=1 WHERE url LIKE '%/1' OR url LIKE '%/2b'", []).unwrap();
        app.db.conn().execute("UPDATE items SET position=7 WHERE url LIKE '%/x'", []).unwrap();
        // The whole site has other addresses now, and there's a new chapter.
        let again = vec![ch("bb/4", 4.0, "A", "Chapter 4"), ch("bb/3", 3.0, "A", "Chapter 3"), ch("bb/2b", 2.0, "B", "Chapter 2"), ch("bb/2", 2.0, "A", "Chapter 2: with a name now"), ch("bb/1", 1.0, "C", "Chapter 1"), ch("bb/x", -1.0, "", "Extra")];
        let r = keep_chapters(&app, id, true, &again).unwrap();
        let now = rows();
        assert_eq!((r.new.len(), now.len()), (1, 6), "{now:?}");
        assert!(now.iter().all(|x| x[1].as_str().unwrap().contains("/bb/")), "{now:?}");
        assert_eq!(now[1..].iter().map(|x| x[0].clone()).collect::<Vec<_>>(), was.iter().map(|x| x[0].clone()).collect::<Vec<_>>());
        assert_eq!(now.iter().map(|x| (x[2].as_i64().unwrap(), x[4].as_bool().unwrap())).collect::<Vec<_>>(), [(0, true), (0, false), (1, false), (1, false), (1, false), (0, false)], "(2 by A counts as read along with 2 by B: versions.rs)");
        assert_eq!(now[5][3], 7.0);
        // Nothing moved: nothing changes, and a chapter that was taken away goes.
        assert_eq!(keep_chapters(&app, id, true, &again[1..]).unwrap().new.len(), 0);
        assert_eq!(rows().len(), 5);
    }
}

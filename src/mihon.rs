//! Bring in a Mihon / Tachiyomi backup (.tachibk, .proto.gz): your library, categories, read
//! and bookmarked chapters, reading history and AniList / MyAnimeList links.
//!
//! The backup is gzip-compressed protobuf; only the parts Lumen uses are read.
use crate::{db::now, App};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;

// ---------------- a tiny protobuf reader ----------------

#[derive(Debug, Clone)]
pub enum F<'a> { Var(u64), Bytes(&'a [u8]), F32(u32), F64(u64) }

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut x = 0u64;
    for shift in (0..64).step_by(7) {
        let c = *b.get(*i)?;
        *i += 1;
        x |= ((c & 0x7f) as u64) << shift;
        if c & 0x80 == 0 { return Some(x); }
    }
    None
}

fn fields(b: &[u8]) -> Vec<(u64, F<'_>)> {
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let Some(key) = varint(b, &mut i) else { break };
        let (num, wt) = (key >> 3, key & 7);
        let v = match wt {
            0 => match varint(b, &mut i) { Some(v) => F::Var(v), None => break },
            1 => { if i + 8 > b.len() { break } let v = u64::from_le_bytes(b[i..i + 8].try_into().unwrap()); i += 8; F::F64(v) }
            2 => {
                let Some(n) = varint(b, &mut i) else { break };
                let n = n as usize;
                if n > b.len() - i { break }
                let v = &b[i..i + n]; i += n; F::Bytes(v)
            }
            5 => { if i + 4 > b.len() { break } let v = u32::from_le_bytes(b[i..i + 4].try_into().unwrap()); i += 4; F::F32(v) }
            _ => break,
        };
        out.push((num, v));
    }
    out
}

pub struct Msg<'a>(Vec<(u64, F<'a>)>);
impl<'a> Msg<'a> {
    pub fn new(b: &'a [u8]) -> Self { Msg(fields(b)) }
    fn all(&self, n: u64) -> impl Iterator<Item = &F<'a>> { self.0.iter().filter(move |x| x.0 == n).map(|x| &x.1) }
    pub fn str(&self, n: u64) -> String { self.all(n).find_map(|f| if let F::Bytes(b) = f { Some(String::from_utf8_lossy(b).into_owned()) } else { None }).unwrap_or_default() }
    fn strs(&self, n: u64) -> Vec<String> { self.all(n).filter_map(|f| if let F::Bytes(b) = f { Some(String::from_utf8_lossy(b).into_owned()) } else { None }).collect() }
    pub fn int(&self, n: u64) -> i64 { self.all(n).find_map(|f| match f { F::Var(v) => Some(*v as i64), F::F64(v) => Some(*v as i64), F::F32(v) => Some(*v as i64), _ => None }).unwrap_or(0) }
    fn float(&self, n: u64) -> f32 { self.all(n).find_map(|f| match f { F::F32(v) => Some(f32::from_bits(*v)), F::Var(v) => Some(*v as f32), _ => None }).unwrap_or(0.0) }
    fn bool(&self, n: u64) -> bool { self.int(n) != 0 }
    pub fn msgs(&self, n: u64) -> Vec<Msg<'a>> { self.all(n).filter_map(|f| if let F::Bytes(b) = f { Some(Msg::new(b)) } else { None }).collect() }
    /// Repeated numbers, written one by one or packed together.
    fn ints(&self, n: u64) -> Vec<i64> {
        let mut v = vec![];
        for f in self.all(n) {
            match f {
                F::Var(x) => v.push(*x as i64),
                F::Bytes(b) => { let mut i = 0; while i < b.len() { match varint(b, &mut i) { Some(x) => v.push(x as i64), None => break } } }
                _ => {}
            }
        }
        v
    }
}

// ---------------- the backup ----------------

#[derive(Debug, Default, Clone)]
pub struct Chapter { pub url: String, pub name: String, pub scanlator: String, pub read: bool, pub bookmark: bool, pub last_page: i64, pub date_upload: i64, pub number: f32, pub order: i64, pub memo: String }
#[derive(Debug, Default, Clone)]
pub struct Track { pub service: i64, pub media_id: i64, pub url: String, pub title: String, pub last_read: f32, pub total: i64, pub score: f32, pub status: i64 }
#[derive(Debug, Default, Clone)]
pub struct Manga {
    pub source: i64, pub url: String, pub title: String, pub artist: String, pub author: String, pub description: String,
    pub genres: Vec<String>, pub status: i64, pub cover: String, pub added: i64, pub chapters: Vec<Chapter>,
    pub categories: Vec<i64>, pub tracks: Vec<Track>, pub favorite: bool, pub history: Vec<(String, i64)>,
    /// What its source wants to remember about it.
    pub memo: String,
}
#[derive(Debug, Default)]
pub struct Backup { pub manga: Vec<Manga>, pub categories: Vec<(String, i64)>, pub sources: HashMap<i64, String>,
    /// The stores your sources came from: link and name.
    pub stores: Vec<(String, String)> }

pub fn parse(data: &[u8]) -> Result<Backup> {
    let raw = if data.starts_with(&[0x1f, 0x8b]) {
        let mut out = vec![];
        use std::io::Read;
        flate2::read::GzDecoder::new(data).take(512 * 1024 * 1024).read_to_end(&mut out).map_err(|_| anyhow!("This backup file is damaged"))?;
        out
    } else { data.to_vec() };
    let top = Msg::new(&raw);
    let mut b = Backup::default();
    for c in top.msgs(2) { b.categories.push((c.str(1), c.int(2))); }
    for s in top.msgs(101) { b.sources.insert(s.int(2), s.str(1)); }
    for s in top.msgs(106) {
        // (older backups only have the folder the list is in)
        let l = s.str(1);
        if l.starts_with("http") { b.stores.push((if l.ends_with(".json") || l.ends_with(".pb") { l } else { format!("{}/index.min.json", l.trim_end_matches('/')) }, s.str(2))); }
    }
    for m in top.msgs(1) {
        let chapters = m.msgs(16).iter().map(|c| Chapter {
            url: c.str(1), name: c.str(2), scanlator: c.str(3), read: c.bool(4), bookmark: c.bool(5), last_page: c.int(6),
            date_upload: c.int(8), number: c.float(9), order: c.int(10), memo: note(c.str(13)),
        }).collect();
        let tracks = m.msgs(18).iter().map(|t| Track {
            service: t.int(1), media_id: { let x = t.int(100); if x > 0 { x } else { t.int(3) } }, url: t.str(4), title: t.str(5),
            last_read: t.float(6), total: t.int(7), score: t.float(8), status: t.int(9),
        }).collect();
        let history = m.msgs(104).iter().map(|h| (h.str(1), h.int(2))).collect();
        b.manga.push(Manga {
            source: m.int(1), url: m.str(2), title: m.str(3), artist: m.str(4), author: m.str(5), description: m.str(6),
            genres: m.strs(7), status: m.int(8), cover: m.str(9), added: m.int(13), chapters, categories: m.ints(17), tracks,
            // Older backups don't write "favorite" (it defaulted to true).
            favorite: if m.all(100).next().is_some() { m.bool(100) } else { true }, history, memo: note(m.str(112)),
        });
    }
    if b.manga.is_empty() && b.categories.is_empty() { bail!("That doesn't look like a Mihon / Tachiyomi backup"); }
    Ok(b)
}

/// (an empty one is written as "{}")
fn note(s: String) -> String { if s.trim() == "{}" { String::new() } else { s } }

fn norm(s: &str) -> String {
    let s = s.to_lowercase();
    let s = s.split(" (").next().unwrap_or(&s).to_string();
    s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().trim_end_matches("com").to_string()
}

/// Mihon's status numbers → words Lumen shows.
pub fn status_word(n: i64) -> &'static str {
    match n { 1 => "Ongoing", 2 => "Completed", 3 => "Licensed", 4 => "Publishing finished", 5 => "Cancelled", 6 => "On hiatus", _ => "" }
}

/// Put the backup into the library. Manga from a site Lumen has a source for work right away;
/// the rest are added with their chapters and read marks, ready to be moved (Migrate) once you add that site.
pub fn import(app: &App, data: &[u8]) -> Result<Value> { import_telling(app, data, |_, _| {}) }
/// `tell`: how many manga are in, of how many.
pub fn import_telling(app: &App, data: &[u8], tell: impl Fn(usize, usize)) -> Result<Value> {
    let b = parse(data)?;
    let srcs = crate::manga::all_sources(app);
    let by_name: HashMap<String, (String, String)> = srcs.iter().filter(|s| !s.base.is_empty() && !crate::ext::is(s)).map(|s| (norm(&s.name), (s.id.clone(), s.base.clone()))).collect();
    // categories: by name; Mihon refers to them by their position ("order")
    let mut cat_ids: HashMap<i64, i64> = HashMap::new();
    {
        let c = app.db.conn();
        for (name, order) in &b.categories {
            if name.trim().is_empty() { continue; }
            let id: Option<i64> = c.query_row("SELECT id FROM mcats WHERE name=?1", params![name], |r| r.get(0)).optional()?;
            let id = match id { Some(i) => i, None => {
                let pos: i64 = c.query_row("SELECT COALESCE(MAX(pos),0)+1 FROM mcats", [], |r| r.get(0))?;
                c.execute("INSERT INTO mcats(name, pos) VALUES(?1, ?2)", params![name, pos])?;
                c.last_insert_rowid()
            } };
            cat_ids.insert(*order, id);
        }
    }
    let (mut added, mut matched, mut chapters, mut read, mut links) = (0, 0, 0, 0, 0);
    let mut unmatched: HashMap<String, usize> = HashMap::new();
    let all = b.manga.iter().filter(|m| m.favorite).count();
    for (at, m) in b.manga.iter().filter(|m| m.favorite).enumerate() {
        tell(at, all);
        let sname = b.sources.get(&m.source).cloned().unwrap_or_else(|| if m.source == 0 { "Local source".into() } else { format!("Source {}", m.source) });
        // An installed source made for Mihon has the very number from the backup; otherwise Lumen's own source of that name.
        let own = format!("x{}", m.source);
        let apk = srcs.iter().any(|s| s.id == own);
        let hit = if apk { Some((own.clone(), String::new())) } else { by_name.get(&norm(&sname)).cloned() };
        let (src, url) = match &hit {
            Some((id, _)) if apk => (id.clone(), format!("{id}:{}", m.url)),
            Some((id, base)) => (id.clone(), if m.url.starts_with("http") { m.url.clone() } else { format!("{}{}", base.trim_end_matches('/'), if m.url.starts_with('/') { m.url.clone() } else { format!("/{}", m.url) }) }),
            None => { *unmatched.entry(sname.clone()).or_default() += 1; (String::new(), format!("mihon:{}:{}", sname, m.url)) }
        };
        let abs = |u: &str| -> String {
            if apk { return format!("{own}:{u}"); }
            if u.starts_with("http") || hit.is_none() { if hit.is_none() { format!("mihon:{}:{u}", sname) } else { u.to_string() } }
            else { format!("{}{}", hit.as_ref().map(|h| h.1.trim_end_matches('/')).unwrap_or(""), if u.starts_with('/') { u.to_string() } else { format!("/{u}") }) }
        };
        let id = crate::manga::open(app, &src, &url, &m.title, &m.cover)?;
        let c = app.db.conn();
        // Waits for its source: once that's installed, it works by itself (src/ext.rs, adopt).
        if hit.is_none() && m.source != 0 { let _ = c.execute("INSERT OR REPLACE INTO xmemo(url, memo) VALUES(?1, ?2)", params![url, m.source.to_string()]); }
        let keep = |u: &str, memo: &str| if !memo.is_empty() && (apk || hit.is_none() && m.source != 0) { let _ = c.execute("INSERT OR IGNORE INTO xmemo(url, memo) VALUES(?1, ?2)", params![u, memo]); };
        keep(&if apk { url.clone() } else { crate::ext::later(&url) }, &m.memo);
        let was_in: i64 = c.query_row("SELECT in_library FROM sources WHERE id=?1", params![id], |r| r.get(0)).unwrap_or(0);
        if was_in == 0 { added += 1; }
        if hit.is_some() { matched += 1; }
        let added_at = if m.added > 0 { m.added / 1000 } else { now() };
        c.execute("UPDATE sources SET in_library=1, fav_at=CASE WHEN fav_at>0 THEN fav_at ELSE ?2 END, author=CASE WHEN author='' THEN ?3 ELSE author END,
                   artist=CASE WHEN artist='' THEN ?4 ELSE artist END, summary=CASE WHEN summary='' THEN ?5 ELSE summary END,
                   genres=CASE WHEN genres='' THEN ?6 ELSE genres END, mstatus=CASE WHEN mstatus='' THEN ?7 ELSE mstatus END WHERE id=?1",
            params![id, added_at, m.author, m.artist, m.description, m.genres.join(", "), status_word(m.status)])?;
        for cat in &m.categories { if let Some(cid) = cat_ids.get(cat) { c.execute("INSERT OR IGNORE INTO mcat_items(source_id, cat_id) VALUES(?1, ?2)", params![id, cid])?; } }
        // Chapters: the backup lists them newest first (by source order); Lumen keeps reading order.
        let mut chs = m.chapters.clone();
        chs.sort_by_key(|c| std::cmp::Reverse(c.order));
        let hist: HashMap<String, i64> = m.history.iter().cloned().collect();
        let tx = c.unchecked_transaction()?;
        for (i, ch) in chs.iter().enumerate() {
            let u = abs(&ch.url);
            keep(&u, &ch.memo);
            let num: Option<f64> = (ch.number >= 0.0).then_some(ch.number as f64);
            let last = hist.get(&ch.url).copied().unwrap_or(0) / 1000;
            let existing: Option<i64> = tx.query_row("SELECT id FROM items WHERE url=?1", params![u], |r| r.get(0)).optional()?;
            let iid = match existing {
                Some(x) => x,
                None => {
                    tx.execute(&format!("INSERT INTO items(id, source_id, url, title, uploader, idx, added_at, section, preset, chap_num, date_upload)
                                VALUES({}, ?1, ?2, ?3, ?4, ?5, ?6, 'manga', 'msrc', ?7, ?8)", crate::db::NEXT_ITEM),
                        params![id, u, ch.name, ch.scanlator, i as i64, now(), num, ch.date_upload / 1000])?;
                    chapters += 1;
                    tx.last_insert_rowid()
                }
            };
            if ch.read { tx.execute("UPDATE items SET watched=1 WHERE id=?1", params![iid])?; read += 1; }
            if ch.bookmark { tx.execute("UPDATE items SET bookmark=1 WHERE id=?1", params![iid])?; }
            if !ch.read && ch.last_page > 0 { tx.execute("UPDATE items SET position=?2 WHERE id=?1 AND position=0", params![iid, ch.last_page as f64])?; }
            if last > 0 { tx.execute("UPDATE items SET last_played=MAX(last_played, ?2) WHERE id=?1", params![iid, last])?; }
        }
        // AniList (2) and MyAnimeList (1) links come along.
        for t in &m.tracks {
            let svc = match t.service { 1 => "mal", 2 => "anilist", _ => continue };
            if t.media_id <= 0 { continue; }
            // Mihon's status numbers differ a little between the two.
            let st = match (svc, t.status) { (_, 1) => "current", (_, 2) => "completed", (_, 3) => "paused", (_, 4) => "dropped",
                ("anilist", 5) | ("mal", 6) => "planning", ("anilist", 6) | ("mal", 7) => "repeating", _ => "" };
            // (Mihon keeps AniList's score as 0 to 100, MyAnimeList's as 0 to 10; Lumen both as 0 to 10)
            let score = (t.score as f64 / if svc == "anilist" { 10.0 } else { 1.0 }).clamp(0.0, 10.0);
            tx.execute("INSERT OR IGNORE INTO track_links(source_id, season, service, kind, remote_id, title, url, total, status, progress, score, dirty)
                        VALUES(?1, -1, ?2, 'manga', ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1)",
                params![id, svc, t.media_id, t.title, t.url, t.total, st, t.last_read as f64, score])?;
            links += 1;
        }
        crate::versions::mark(&tx, id);
        tx.commit()?;
    }
    let mut un: Vec<Value> = unmatched.into_iter().map(|(k, v)| json!({ "source": k, "count": v })).collect();
    un.sort_by_key(|v| std::cmp::Reverse(v["count"].as_u64().unwrap_or(0)));
    Ok(json!({ "manga": b.manga.iter().filter(|m| m.favorite).count(), "added": added, "matched": matched, "chapters": chapters, "read": read,
               "categories": cat_ids.len(), "links": links, "unmatched": un, "stores": crate::ext::unknown_stores(app, &b.stores) }))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    // Writes the same layout Mihon does, for tests.
    pub fn enc_var(mut x: u64, out: &mut Vec<u8>) { loop { let b = (x & 0x7f) as u8; x >>= 7; if x == 0 { out.push(b); break } out.push(b | 0x80); } }
    pub fn f_var(n: u64, v: u64, o: &mut Vec<u8>) { enc_var(n << 3, o); enc_var(v, o); }
    pub fn f_bytes(n: u64, v: &[u8], o: &mut Vec<u8>) { enc_var(n << 3 | 2, o); enc_var(v.len() as u64, o); o.extend_from_slice(v); }
    pub fn f_f32(n: u64, v: f32, o: &mut Vec<u8>) { enc_var(n << 3 | 5, o); o.extend_from_slice(&v.to_le_bytes()); }

    pub fn sample() -> Vec<u8> {
        let mut ch1 = vec![]; f_bytes(1, b"/manga/one/chapter-1/", &mut ch1); f_bytes(2, b"Chapter 1", &mut ch1); f_var(4, 1, &mut ch1); f_f32(9, 1.0, &mut ch1); f_var(10, 1, &mut ch1);
        let mut ch2 = vec![]; f_bytes(1, b"/manga/one/chapter-2/", &mut ch2); f_bytes(2, b"Chapter 2", &mut ch2); f_var(5, 1, &mut ch2); f_var(6, 7, &mut ch2); f_f32(9, 2.0, &mut ch2); f_var(10, 0, &mut ch2);
        let mut tr = vec![]; f_var(1, 2, &mut tr); f_bytes(5, b"One Story", &mut tr); f_f32(6, 1.0, &mut tr); f_var(100, 4242, &mut tr);
        let mut h = vec![]; f_bytes(1, b"/manga/one/chapter-1/", &mut h); f_var(2, 1_700_000_000_000, &mut h);
        let mut m = vec![];
        f_var(1, 777, &mut m); f_bytes(2, b"/manga/one/", &mut m); f_bytes(3, b"One Story", &mut m); f_bytes(5, b"Ann", &mut m);
        f_bytes(7, b"Action", &mut m); f_bytes(7, b"Drama", &mut m); f_var(8, 1, &mut m);
        f_bytes(16, &ch1, &mut m); f_bytes(16, &ch2, &mut m); f_var(17, 3, &mut m); f_bytes(18, &tr, &mut m); f_var(100, 1, &mut m); f_bytes(104, &h, &mut m);
        let mut m2 = vec![]; f_var(1, 999, &mut m2); f_bytes(2, b"/title/x", &mut m2); f_bytes(3, b"Elsewhere", &mut m2); f_var(100, 1, &mut m2);
        let mut not_fav = vec![]; f_var(1, 777, &mut not_fav); f_bytes(2, b"/manga/zzz/", &mut not_fav); f_bytes(3, b"Browsed once", &mut not_fav); f_var(100, 0, &mut not_fav);
        let mut cat = vec![]; f_bytes(1, b"Reading", &mut cat); f_var(2, 3, &mut cat);
        let mut s1 = vec![]; f_bytes(1, b"Demo Scans", &mut s1); f_var(2, 777, &mut s1);
        let mut s2 = vec![]; f_bytes(1, b"Some Other Site", &mut s2); f_var(2, 999, &mut s2);
        let mut top = vec![];
        f_bytes(1, &m, &mut top); f_bytes(1, &m2, &mut top); f_bytes(1, &not_fav, &mut top); f_bytes(2, &cat, &mut top); f_bytes(101, &s1, &mut top); f_bytes(101, &s2, &mut top);
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        use std::io::Write;
        gz.write_all(&top).unwrap();
        gz.finish().unwrap()
    }

    /// A backup from Mihon itself, with its stores and what the sources remember: nothing is lost while a manga waits for its source.
    #[test]
    fn brings_everything() {
        let app = crate::test_app();
        let mut ch = vec![]; f_bytes(1, b"/m/a/1", &mut ch); f_bytes(2, b"Chapter 1", &mut ch); f_f32(9, 1.0, &mut ch); f_bytes(13, br#"{"key":"k1"}"#, &mut ch);
        let mut tr = vec![]; f_var(1, 2, &mut tr); f_f32(8, 85.0, &mut tr); f_var(100, 7, &mut tr);
        let mut tm = vec![]; f_var(1, 1, &mut tm); f_f32(8, 9.0, &mut tm); f_var(100, 8, &mut tm);
        let mut m = vec![]; f_var(1, 42, &mut m); f_bytes(2, b"/m/a", &mut m); f_bytes(3, b"A", &mut m); f_bytes(16, &ch, &mut m); f_bytes(18, &tr, &mut m); f_bytes(18, &tm, &mut m); f_bytes(112, br#"{"own":1}"#, &mut m);
        let mut s = vec![]; f_bytes(1, b"Somewhere", &mut s); f_var(2, 42, &mut s);
        let mut old = vec![]; f_bytes(1, b"https://a.example/repo", &mut old); f_bytes(2, b"Old", &mut old);
        let mut new = vec![]; f_bytes(1, b"https://b.example/index.pb", &mut new); f_bytes(2, b"New", &mut new);
        let mut top = vec![]; f_bytes(1, &m, &mut top); f_bytes(101, &s, &mut top); f_bytes(106, &old, &mut top); f_bytes(106, &new, &mut top);
        assert_eq!(parse(&top).unwrap().stores.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["https://a.example/repo/index.min.json", "https://b.example/index.pb"]);
        import(&app, &top).unwrap();
        import(&app, &top).unwrap(); // (twice is the same as once)
        let score = |svc: &str| -> f64 { app.db.conn().query_row("SELECT score FROM track_links WHERE service=?1", params![svc], |r| r.get(0)).unwrap() };
        assert_eq!((score("anilist"), score("mal")), (8.5, 9.0));
        assert_eq!(crate::ext::adopt(&app, &[json!({ "id": "42", "name": "Somewhere" })]), 1);
        let memo = |u: &str| -> Option<String> { app.db.conn().query_row("SELECT memo FROM xmemo WHERE url=?1", params![u], |r| r.get(0)).optional().unwrap() };
        assert_eq!((memo("x42:/m/a").as_deref(), memo("x42:/m/a/1").as_deref()), (Some(r#"{"own":1}"#), Some(r#"{"key":"k1"}"#)));
        assert_eq!(app.db.conn().query_row::<i64, _, _>("SELECT COUNT(*) FROM items WHERE url='x42:/m/a/1'", [], |r| r.get(0)).unwrap(), 1);
    }

    #[test]
    fn reads_a_backup() {
        let b = parse(&sample()).unwrap();
        assert_eq!(b.manga.len(), 3);
        let m = &b.manga[0];
        assert_eq!((m.title.as_str(), m.author.as_str(), m.status), ("One Story", "Ann", 1));
        assert_eq!(m.genres, vec!["Action", "Drama"]);
        assert_eq!(m.chapters.len(), 2);
        assert!(m.chapters[0].read && !m.chapters[1].read && m.chapters[1].bookmark);
        assert_eq!(m.chapters[1].number, 2.0);
        assert_eq!(m.categories, vec![3]);
        assert_eq!((m.tracks[0].service, m.tracks[0].media_id), (2, 4242));
        assert!(!b.manga[2].favorite);
        assert_eq!(b.sources[&777], "Demo Scans");
        assert_eq!(b.categories, vec![("Reading".to_string(), 3)]);
        assert!(parse(b"not a backup").is_err());
    }
}

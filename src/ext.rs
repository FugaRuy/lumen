//! Sources made for Mihon: small Android programs (.apk) you add yourself, from a store's link or from a file. Lumen comes
//! without any. Each runs in a closed box on the phone, without files, internet or rights of its own (android/sources);
//! this is Lumen's side: stores, installing and updating with a check of who signed them, and asking them for manga,
//! chapters and pages.
//!
//! A manga or chapter from such a source is known by "x<number of the source>:<the source's own address for it>".
use crate::again::Again;
use crate::{api::R, auth::Local, db::now, manga::{exec, one, q_rows}, mihon::Msg, msrc::{Card, Chap, Info, Src}, App};
use anyhow::{anyhow, bail, Context, Result};
use axum::{extract::{Path, Query, State}, http::{header, HeaderValue, StatusCode}, response::{IntoResponse, Response}, routing::{get, post}, Extension, Json, Router};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::{collections::HashMap, path::{Path as FsPath, PathBuf}, sync::{atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::Relaxed}, OnceLock}, time::Duration};

/// The version of Mihon's source interface Lumen has (android/sources, ApkReader.LIB).
pub const LIB: &str = "1.6";
const MAX_APK: usize = 80 << 20;

// ======================= the process that runs them =======================

/// How to reach it: the app sets this at the start (app/src/android.rs).
pub struct Host { pub socket: PathBuf, pub start: Box<dyn Fn() -> bool + Send + Sync>, pub stop: Box<dyn Fn() + Send + Sync> }
static HOST: parking_lot::RwLock<Option<std::sync::Arc<Host>>> = parking_lot::RwLock::new(None);
static BUSY: AtomicUsize = AtomicUsize::new(0);
static LAST: AtomicI64 = AtomicI64::new(0);
static UP: AtomicBool = AtomicBool::new(false);
pub fn set_host(h: Host) { *HOST.write() = Some(std::sync::Arc::new(h)); crate::manga::sources_changed(); }
fn host() -> Option<std::sync::Arc<Host>> { HOST.read().clone() }
pub fn supported() -> bool { HOST.read().is_some() }

/// A site wants to see a person first: its address, for the screen where you pass that check.
#[derive(Debug)]
pub struct NeedsCheck { pub url: String, pub why: String }
impl std::fmt::Display for NeedsCheck { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{} [check:{}]", self.why, self.url) } }
impl std::error::Error for NeedsCheck {}

#[cfg(unix)]
async fn connect(h: &Host) -> Result<tokio::net::UnixStream> {
    if let Ok(s) = tokio::net::UnixStream::connect(&h.socket).await { return Ok(s); }
    if !(h.start)() { bail!("Android didn't start the part of Lumen that runs these sources"); }
    if !UP.swap(true, Relaxed) {
        // Not used for a while: it stops, and its memory goes back to the phone.
        tokio::spawn(async {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                if BUSY.load(Relaxed) == 0 && now() - LAST.load(Relaxed) > 180 { UP.store(false, Relaxed); if let Some(h) = host() { (h.stop)(); } return; }
            }
        });
    }
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Ok(s) = tokio::net::UnixStream::connect(&h.socket).await { return Ok(s); }
    }
    bail!("The part of Lumen that runs these sources didn't start. Close Lumen and open it again")
}

struct Using;
impl Using { fn new() -> Self { BUSY.fetch_add(1, Relaxed); LAST.store(now(), Relaxed); Using } }
impl Drop for Using { fn drop(&mut self) { LAST.store(now(), Relaxed); BUSY.fetch_sub(1, Relaxed); } }

#[cfg(unix)]
async fn ask(q: Value) -> Result<(Value, Vec<u8>)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let h = host().ok_or_else(|| anyhow!("Sources made for Mihon only run in Lumen on a phone"))?;
    let _using = Using::new();
    let talk = async {
        let mut s = connect(&h).await?;
        let b = serde_json::to_vec(&q)?;
        s.write_u32(b.len() as u32).await?;
        s.write_all(&b).await?;
        let gone = |_| anyhow!("The source stopped unexpectedly. Try again; if it keeps happening, look for an update of it");
        let n = s.read_u32().await.map_err(gone)? as usize;
        if n > 64 << 20 { bail!("The source sent too much"); }
        let mut j = vec![0; n];
        s.read_exact(&mut j).await.map_err(gone)?;
        let n = s.read_u32().await.map_err(gone)? as usize;
        if n > 96 << 20 { bail!("That picture is too big"); }
        let mut pic = vec![0; n];
        s.read_exact(&mut pic).await.map_err(gone)?;
        Ok((serde_json::from_slice::<Value>(&j)?, pic))
    };
    let (v, pic) = tokio::time::timeout(Duration::from_secs(150), talk).await.map_err(|_| anyhow!("The source took too long to answer"))??;
    if let Some(e) = v["error"].as_str() {
        if let Some(url) = v["check"].as_str() { return Err(NeedsCheck { url: url.into(), why: e.into() }.into()); }
        bail!("{e}");
    }
    Ok((v, pic))
}
#[cfg(not(unix))]
async fn ask(_: Value) -> Result<(Value, Vec<u8>)> { let _ = (host().map(|h| (h.socket.clone(), (h.start)(), (h.stop)())), Using::new(), &UP); bail!("Sources made for Mihon only run in Lumen on a phone") }

// ======================= what's installed =======================

pub fn init(app: &App) {
    let _ = app.db.conn().execute_batch(
        "CREATE TABLE IF NOT EXISTS xstores(url TEXT PRIMARY KEY, name TEXT NOT NULL, key TEXT NOT NULL DEFAULT '', site TEXT NOT NULL DEFAULT '', list TEXT NOT NULL DEFAULT '[]', added_at INTEGER NOT NULL DEFAULT 0, checked_at INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS xapks(pkg TEXT PRIMARY KEY, name TEXT NOT NULL, version TEXT NOT NULL, code INTEGER NOT NULL, key TEXT NOT NULL, adult INTEGER NOT NULL DEFAULT 0, store TEXT NOT NULL DEFAULT '', sources TEXT NOT NULL DEFAULT '[]', installed_at INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS xmemo(url TEXT PRIMARY KEY, memo TEXT NOT NULL);",
    );
}

fn dir(app: &App) -> PathBuf { app.data.join("exts") }
fn file(app: &App, pkg: &str) -> PathBuf { dir(app).join(format!("{pkg}.ext")) }
/// Names of Android apps have only these; anything else could point outside the folder.
fn good_pkg(p: &str) -> bool { !p.is_empty() && p.len() < 200 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') && !p.starts_with('.') && !p.contains("..") }

/// The installed ones, as the rest of Lumen sees a manga source.
pub fn sources(app: &App) -> Vec<Src> {
    if !supported() { return vec![]; }
    let mut out = vec![];
    for a in q_rows(app, "SELECT pkg, code, adult, sources FROM xapks ORDER BY installed_at", &[], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?]))) {
        let pkg = a[0].as_str().unwrap_or("").to_string();
        for s in serde_json::from_str::<Vec<Value>>(a[3].as_str().unwrap_or("[]")).unwrap_or_default() {
            let id = s["id"].as_str().unwrap_or("").to_string();
            let t = |k: &str| s[k].as_str().unwrap_or("").to_string();
            out.push(Src {
                id: format!("x{id}"), name: t("name"), lang: t("lang"), base: t("base"), nsfw: a[2].as_i64() == Some(2), version: a[1].as_i64().unwrap_or(0) as u32,
                origin: pkg.clone(), template: APK.into(), reading: String::new(), icon: format!("/api/ext/icon/{pkg}"),
                has_latest: s["latest"] == true, has_search: true, has_popular: true,
                def: json!({ "x": { "path": file(app, &pkg).to_string_lossy(), "code": a[1], "id": id }, "settings": s["settings"], "home": s["home"] }),
            });
        }
    }
    out
}
pub const APK: &str = "apk";
pub fn is(src: &Src) -> bool { src.template == APK }

/// Lumen's name for something a source gave → the source's own.
fn raw<'a>(src: &Src, url: &'a str) -> &'a str { url.strip_prefix(&src.id).and_then(|r| r.strip_prefix(':')).unwrap_or(url) }
fn named(src: &Src, url: &str) -> String { format!("{}:{url}", src.id) }

fn q(src: &Src, op: &str, more: Value) -> Value {
    let mut v = src.def["x"].clone();
    v["op"] = json!(op);
    if let (Some(o), Value::Object(m)) = (v.as_object_mut(), more) { o.extend(m); }
    v
}

/// What a source wants to have back later along with a manga or chapter (never shown).
fn keep(app: &App, src: &Src, items: &[Value]) {
    let c = app.db.conn();
    for i in items {
        let (Some(u), m) = (i["url"].as_str(), i["memo"].as_str().unwrap_or("")) else { continue };
        if m.is_empty() { continue; }
        let _ = c.execute("INSERT INTO xmemo(url, memo) VALUES(?1, ?2) ON CONFLICT(url) DO UPDATE SET memo=excluded.memo", rusqlite::params![named(src, u), m]);
    }
}
fn memo(app: &App, url: &str) -> String { one::<String>(app, "SELECT memo FROM xmemo WHERE url=?1", &[&url]).unwrap_or_default() }

// ======================= asking them =======================

pub async fn browse(app: &App, src: &Src, mode: &str, words: &str, page: u32, filters: &Value) -> Result<(Vec<Card>, bool)> {
    let mode = if mode == "search" && words.trim().is_empty() && !filters.is_array() { "popular" } else { mode };
    if mode == "latest" && !src.has_latest { bail!("This source has no “Latest” list"); }
    let (v, _) = ask(q(src, "browse", json!({ "mode": mode, "q": words.trim(), "page": page, "filters": filters }))).await?;
    let items = v["items"].as_array().cloned().unwrap_or_default();
    keep(app, src, &items);
    let t = |x: &Value, k: &str| x[k].as_str().unwrap_or("").to_string();
    let cards: Vec<Card> = items.iter().filter(|x| !t(x, "url").is_empty()).map(|x| Card { url: named(src, &t(x, "url")), title: t(x, "title"), cover: t(x, "cover") }).collect();
    let next = v["next"] == true && !cards.is_empty();
    Ok((cards, next))
}

/// The manga's page and its chapters (oldest first) in one go: sources are made for that.
pub async fn update(app: &App, src: &Src, m: &crate::manga::Manga, details: bool, list: bool) -> Result<(Option<Info>, Vec<Chap>)> {
    let have = if list {
        q_rows(app, "SELECT url, title, chap_num, date_upload, uploader FROM items WHERE source_id=?1 ORDER BY idx DESC, id DESC", &[&m.id], |r| {
            let u: String = r.get(0)?;
            Ok(json!({ "url": raw(src, &u), "full": u, "name": r.get::<_, String>(1)?, "number": r.get::<_, Option<f64>>(2)?.unwrap_or(-1.0), "date": r.get::<_, i64>(3)?, "scanlator": r.get::<_, String>(4)? }))
        }).into_iter().map(|mut v| { v["memo"] = json!(memo(app, v["full"].as_str().unwrap_or(""))); v }).collect::<Vec<_>>()
    } else { vec![] };
    let about: Value = q_rows(app, "SELECT author, artist, summary, genres FROM sources WHERE id=?1", &[&m.id], |r| Ok(json!({ "author": r.get::<_, String>(0)?, "artist": r.get::<_, String>(1)?, "about": r.get::<_, String>(2)?, "genres": r.get::<_, String>(3)? }))).pop().unwrap_or(json!({}));
    let mut ask_for = json!({ "url": raw(src, &m.url), "title": m.title, "cover": m.thumb, "memo": memo(app, &m.url), "known": m.fetched_at > 0, "details": details, "list": list, "chapters": have });
    if let (Some(a), Value::Object(b)) = (ask_for.as_object_mut(), about) { a.extend(b); }
    let (v, _) = ask(q(src, "manga", ask_for)).await?;
    let t = |x: &Value, k: &str| x[k].as_str().unwrap_or("").trim().to_string();
    let info = v.get("manga").filter(|d| d.is_object()).map(|d| {
        if !t(d, "memo").is_empty() { let _ = app.db.conn().execute("INSERT INTO xmemo(url, memo) VALUES(?1, ?2) ON CONFLICT(url) DO UPDATE SET memo=excluded.memo", rusqlite::params![m.url, t(d, "memo")]); }
        let mut had = std::collections::HashSet::new();
        Info { title: t(d, "title"), author: t(d, "author"), artist: t(d, "artist"), description: t(d, "about"),
            genres: d["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()).map(|g| g.trim().to_string()).filter(|g| !g.is_empty() && had.insert(g.to_lowercase())).collect(),
            status: crate::mihon::status_word(d["status"].as_i64().unwrap_or(0)).into(), cover: t(d, "cover") }
    });
    let chapters = v["chapters"].as_array().cloned().unwrap_or_default();
    keep(app, src, &chapters);
    let mut seen = std::collections::HashSet::new();
    let chaps = chapters.iter().filter(|c| !t(c, "url").is_empty() && seen.insert(t(c, "url"))).map(|c| {
        let name = match t(c, "name") { n if n.is_empty() => "Chapter".to_string(), n => n };
        let number = c["number"].as_f64().filter(|n| *n >= 0.0).or_else(|| crate::msrc::parse_num(&name));
        Chap { url: named(src, &t(c, "url")), name: if c["locked"] == true { format!("{name} (locked on the site)") } else { name }, number, date: c["date"].as_i64().unwrap_or(0).max(0), scanlator: t(c, "scanlator") }
    }).collect();
    Ok((info, chaps))
}

fn chapter(app: &App, src: &Src, url: &str) -> Value {
    let mut c = q_rows(app, "SELECT title, chap_num, date_upload, uploader FROM items WHERE url=?1", &[&url], |r| Ok(json!({ "name": r.get::<_, String>(0)?, "number": r.get::<_, Option<f64>>(1)?.unwrap_or(-1.0), "date": r.get::<_, i64>(2)?, "scanlator": r.get::<_, String>(3)? }))).pop().unwrap_or(json!({}));
    c["url"] = json!(raw(src, url));
    c["memo"] = json!(memo(app, url));
    c
}

/// The pages of a chapter. Only the source knows how to get one, so each is a small note for `picture`.
pub async fn pages(app: &App, src: &Src, url: &str) -> Result<Vec<String>> {
    let (v, _) = ask(q(src, "pages", chapter(app, src, url))).await?;
    let l: Vec<String> = v["pages"].as_array().into_iter().flatten().enumerate().map(|(i, p)| format!("xpage:{}", json!({ "index": i, "url": p["url"], "image": p["image"] }))).collect();
    if l.is_empty() { bail!("The source found no pages in this chapter. It may be locked, or need a sign-in on the site"); }
    Ok(l)
}

/// A page (from `pages`) or a cover's address → the picture.
pub async fn picture(src: &Src, what: &str) -> Result<(Vec<u8>, String)> {
    let more = match what.strip_prefix("xpage:") { Some(j) => serde_json::from_str(j)?, None => json!({ "cover": what }) };
    let mut last = anyhow!("no picture");
    for n in 0..3u64 {
        if n > 0 { tokio::time::sleep(Duration::from_millis(700 * n)).await; }
        match ask(q(src, "image", more.clone())).await {
            Ok((v, b)) => match crate::msrc::sniff_mime(&b) {
                Some(m) => return Ok((b, m.to_string())),
                None => { let t = v["type"].as_str().unwrap_or(""); if t.starts_with("image/") && !t.contains("svg") { return Ok((b, t.split(';').next().unwrap_or(t).to_string())); } last = anyhow!("The site sent something that isn't a picture"); }
            },
            Err(e) if e.is::<NeedsCheck>() => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Where it is on the site itself.
pub async fn address(app: &App, src: &Src, manga: Option<&str>, chap: Option<&str>) -> Result<String> {
    let mut more = json!({});
    if let Some(u) = manga { more["manga"] = json!({ "url": raw(src, u), "memo": memo(app, u) }); }
    if let Some(u) = chap { more["chapter"] = chapter(app, src, u); }
    Ok(ask(q(src, "address", more)).await?.0["url"].as_str().unwrap_or("").to_string())
}

// ======================= stores =======================

#[derive(Debug, Default, Clone)]
pub struct Store { pub url: String, pub name: String, pub key: String, pub site: String, pub list: Vec<Value> }

fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| reqwest::Client::builder().user_agent(crate::msrc::UA).connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(180)).build().expect("http client"))
}
async fn bytes(url: &str, max: usize) -> Result<Vec<u8>> {
    let host = crate::msrc::host_of(url);
    let mut r = client().get(url).again().await.map_err(|_| anyhow!("Couldn't reach {host}. Check the link and your internet"))?;
    if !r.status().is_success() { bail!("{host} answered with error {}. Try again later", r.status().as_u16()); }
    let mut out = vec![];
    while let Some(b) = r.chunk().await.map_err(|_| anyhow!("The download from {host} was cut off. Try again"))? { out.extend_from_slice(&b); if out.len() > max { bail!("{url} is too big to be a source"); } }
    if out.starts_with(&[0x1f, 0x8b]) {
        use std::io::Read;
        let mut raw = vec![];
        flate2::read::GzDecoder::new(&out[..]).take(max as u64).read_to_end(&mut raw).map_err(|_| anyhow!("{url} is damaged"))?;
        return Ok(raw);
    }
    Ok(out)
}

/// The links people share for a store: the list itself, the button on its page (tachiyomi://, mihon://), or its GitHub page.
pub fn store_link(link: &str) -> Vec<String> {
    let l = link.trim();
    if let Some((_, rest)) = l.split_once("://").filter(|x| x.0 == "tachiyomi" || x.0 == "mihon") {
        let u = reqwest::Url::parse(&format!("http://{rest}")).ok().and_then(|u| u.query_pairs().find(|(k, _)| k == "url").map(|(_, v)| v.into_owned()));
        return u.map(|u| store_link(&u)).unwrap_or_default();
    }
    let Ok(u) = reqwest::Url::parse(l) else { return vec![] };
    if !["http", "https"].contains(&u.scheme()) { return vec![]; }
    let parts: Vec<&str> = u.path_segments().map(|p| p.filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    if u.host_str() == Some("github.com") && parts.len() >= 2 {
        // …/blob/<branch>/index.min.json is the page around the file.
        if parts.len() > 4 && (parts[2] == "blob" || parts[2] == "raw") { return vec![format!("https://raw.githubusercontent.com/{}/{}/{}", parts[0], parts[1], parts[3..].join("/"))]; }
        if parts.len() == 2 || parts[2] == "tree" {
            let branches: Vec<&str> = if parts.len() > 3 { vec![parts[3]] } else { vec!["repo", "main", "master"] };
            return branches.iter().flat_map(|b| ["index.pb", "index.min.json"].map(|f| format!("https://raw.githubusercontent.com/{}/{}/{b}/{f}", parts[0], parts[1]))).collect();
        }
    }
    vec![l.to_string()]
}
/// Does this look like a store's link, without asking it?
pub fn looks_like_store(link: &str) -> bool {
    let l = link.trim().to_lowercase();
    let path = l.split(['?', '#']).next().unwrap_or("");
    l.starts_with("tachiyomi://add-repo") || l.starts_with("mihon://extension-store") || ["/index.min.json", "/index.pb", "/repo.json", "/index.json"].iter().any(|e| path.ends_with(e))
}

fn dotted(v: &str) -> String { v.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or_default() }
fn langs(s: &[Value]) -> String {
    let mut l: Vec<&str> = s.iter().filter_map(|x| x["lang"].as_str()).filter(|x| !x.is_empty()).collect();
    l.sort(); l.dedup();
    if l.len() == 1 { l[0].to_string() } else { "all".into() }
}
fn lang(l: &str) -> &str { match l { "mul" => "all", "und" => "other", l => l } }

/// The new form of a store's list (index.pb).
fn from_pb(b: &[u8]) -> Result<(Store, String)> {
    let m = Msg::new(b);
    let s = Store { name: m.str(1), key: m.str(3).to_lowercase(), site: m.msgs(4).first().map(|c| c.str(1)).unwrap_or_default(), list: m.msgs(101).first().map(|l| l.msgs(1).iter().map(pb_ext).collect()).unwrap_or_default(), url: String::new() };
    if s.name.is_empty() || s.key.is_empty() { bail!("not a store"); }
    Ok((s, m.str(102)))
}
fn pb_ext(e: &Msg) -> Value {
    let r = e.msgs(3);
    let r = |n| r.first().map(|r| r.str(n)).unwrap_or_default();
    let src: Vec<Value> = e.msgs(8).iter().map(|s| json!({ "id": s.int(1).to_string(), "name": s.str(2), "lang": lang(&s.str(3)), "base": s.str(4) })).collect();
    json!({ "name": e.str(1), "pkg": e.str(2), "apk": r(1), "icon": r(2), "lib": e.str(4), "code": e.int(5), "version": e.str(6), "adult": (e.int(7) - 1).clamp(0, 2), "lang": langs(&src), "sources": src })
}
/// The same, written as JSON.
fn from_json(v: &Value) -> Result<(Store, String)> {
    let t = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let s = Store { name: t(v, "name"), key: t(v, "signingKey").to_lowercase(), site: t(&v["contact"], "website"), list: json_exts(&v["extensionList"]), url: String::new() };
    if s.name.is_empty() || s.key.is_empty() { bail!("not a store"); }
    Ok((s, t(v, "extensionListUrl")))
}
fn id_of(v: &Value) -> String { v.as_str().map(String::from).unwrap_or_else(|| if v.is_number() { v.to_string() } else { String::new() }) }
fn json_exts(l: &Value) -> Vec<Value> {
    let t = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    l["extensions"].as_array().into_iter().flatten().map(|e| {
        let src: Vec<Value> = e["sources"].as_array().into_iter().flatten().map(|s| json!({ "id": id_of(&s["id"]), "name": t(s, "name"), "lang": lang(&t(s, "language")), "base": t(s, "homeUrl") })).collect();
        let adult = match t(e, "contentWarning").trim_start_matches("CONTENT_WARNING_") { "NSFW" => 2, "MIXED" => 1, _ => 0 };
        json!({ "name": t(e, "name"), "pkg": t(e, "packageName"), "apk": t(&e["resources"], "apkUrl"), "icon": t(&e["resources"], "iconUrl"), "lib": t(e, "extensionLib"),
            "code": id_of(&e["versionCode"]).parse::<i64>().unwrap_or(0), "version": t(e, "versionName"), "adult": adult, "lang": langs(&src), "sources": src })
    }).collect()
}
/// The old form: index.min.json, with repo.json next to it.
fn from_old(list: &Value, repo: &Value, base: &str) -> Result<Store> {
    let t = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let m = &repo["meta"];
    let exts = list.as_array().into_iter().flatten().filter_map(|e| {
        let (pkg, apk) = (t(e, "pkg"), t(e, "apk"));
        // The file is next to the list, and nowhere else.
        if !good_pkg(&pkg) || apk.is_empty() || apk.contains(['/', '\\', '?', '#']) || apk.contains("..") { return None; }
        let src: Vec<Value> = e["sources"].as_array().into_iter().flatten().map(|s| json!({ "id": id_of(&s["id"]), "name": t(s, "name"), "lang": t(s, "lang"), "base": t(s, "baseUrl") })).collect();
        Some(json!({ "name": t(e, "name").trim_start_matches("Tachiyomi: "), "pkg": pkg, "apk": format!("{base}/apk/{apk}"), "icon": format!("{base}/icon/{pkg}.png"), "lib": dotted(&t(e, "version")),
            "code": e["code"].as_i64().unwrap_or(0), "version": t(e, "version"), "adult": if e["nsfw"].as_i64() == Some(1) { 2 } else { 0 }, "lang": t(e, "lang"), "sources": src }))
    }).collect();
    let s = Store { name: t(m, "name"), key: t(m, "signingKeyFingerprint").to_lowercase().replace(':', ""), site: t(m, "website"), list: exts, url: String::new() };
    if s.name.is_empty() || s.key.is_empty() { bail!("Its repo.json doesn't say who signs its sources, so Lumen can't check them"); }
    Ok(s)
}

const NOT_A_STORE: &str = "That link doesn't lead to a store of Mihon sources. A store's link usually ends in index.pb or index.min.json";

/// Reads a store: who it is and what it has.
pub async fn read_store(link: &str) -> Result<Store> {
    let tries = store_link(link);
    if tries.is_empty() { bail!("{NOT_A_STORE}"); }
    let mut last = anyhow!("{NOT_A_STORE}");
    for u in &tries {
        match read_one(u, 0).await { Ok(s) if !s.list.is_empty() => return Ok(s), Ok(_) => last = anyhow!("That store is empty"), Err(e) => last = e }
    }
    if tries.len() > 1 { bail!("{NOT_A_STORE}"); }
    Err(last)
}
fn read_one(url: &str, depth: u8) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Store>> + Send + '_>> {
    Box::pin(async move {
        if depth > 2 { bail!("{NOT_A_STORE}"); }
        let b = bytes(url, 60 << 20).await?;
        let first = b.iter().find(|c| !c.is_ascii_whitespace()).copied().unwrap_or(0);
        let js = || serde_json::from_slice::<Value>(&b).map_err(|_| anyhow!("{NOT_A_STORE}"));
        let base = url.rsplit_once('/').map(|x| x.0).unwrap_or(url);
        let (mut s, more) = match first {
            b'[' => {
                let list = js()?;
                if !list.as_array().is_some_and(|l| l.iter().any(|e| e["pkg"].is_string() && e["apk"].is_string())) { bail!("{NOT_A_STORE}"); }
                let repo: Value = serde_json::from_slice(&bytes(&format!("{base}/repo.json"), 1 << 20).await.map_err(|_| anyhow!("This store has no repo.json, which says who signs its sources. Without it Lumen can't check them"))?).map_err(|_| anyhow!("{NOT_A_STORE}"))?;
                // Stores that moved on to the new form say where it is.
                if let Some(n) = repo["index_v2"].as_str() { return read_one(n, depth + 1).await; }
                (from_old(&list, &repo, base)?, String::new())
            }
            b'{' => {
                let v = js()?;
                if v["meta"].is_object() {
                    if let Some(n) = v["index_v2"].as_str() { let n = n.to_string(); return read_one(&n, depth + 1).await; }
                    let list: Value = serde_json::from_slice(&bytes(&format!("{base}/index.min.json"), 60 << 20).await?).map_err(|_| anyhow!("{NOT_A_STORE}"))?;
                    (from_old(&list, &v, base)?, String::new())
                } else { from_json(&v).map_err(|_| anyhow!("{NOT_A_STORE}"))? }
            }
            b'<' => bail!("That's a web page. Copy the link of the store itself: on its page, press and hold the button that adds it to Mihon, and copy that link"),
            _ => from_pb(&b).map_err(|_| anyhow!("{NOT_A_STORE}"))?,
        };
        if s.list.is_empty() && !more.is_empty() {
            let b = bytes(&more, 60 << 20).await?;
            s.list = if b.first() == Some(&b'{') { json_exts(&serde_json::from_slice(&b).unwrap_or(json!({}))) } else { Msg::new(&b).msgs(1).iter().map(pb_ext).collect() };
        }
        s.list.retain(|e| good_pkg(e["pkg"].as_str().unwrap_or("")) && e["apk"].as_str().is_some_and(|a| a.starts_with("https://") || a.starts_with("http://")));
        s.url = url.to_string();
        Ok(s)
    })
}

fn save_store(app: &App, s: &Store) {
    exec(app, "INSERT INTO xstores(url, name, key, site, list, added_at, checked_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?6) ON CONFLICT(url) DO UPDATE SET name=excluded.name, key=excluded.key, site=excluded.site, list=excluded.list, checked_at=excluded.checked_at",
        &[&s.url, &s.name, &s.key, &s.site, &json!(s.list).to_string(), &now()]);
}
fn stores(app: &App) -> Vec<(Store, i64)> {
    q_rows(app, "SELECT url, name, key, site, list, checked_at FROM xstores ORDER BY added_at", &[], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, i64>(5)?]))).into_iter().map(|v| {
        let t = |i: usize| v[i].as_str().unwrap_or("").to_string();
        (Store { url: t(0), name: t(1), key: t(2), site: t(3), list: serde_json::from_str(&t(4)).unwrap_or_default() }, v[5].as_i64().unwrap_or(0))
    }).collect()
}

/// Looks for updates of what the stores have. A store that signs with another key than before isn't taken over quietly.
pub async fn refresh_stores(app: &App, older_than: i64) -> Vec<String> {
    let mut trouble = vec![];
    for (old, checked) in stores(app) {
        if crate::clock::ago(checked) < older_than { continue; }
        match read_one(&old.url, 0).await {
            Ok(n) if n.key != old.key => trouble.push(format!("{} signs its sources with another key than before, so Lumen kept the old list. If you trust the change, remove the store and add it again", old.name)),
            Ok(mut n) => { n.url = old.url.clone(); save_store(app, &n); }
            Err(e) => trouble.push(format!("{}: {e}", old.name)),
        }
    }
    trouble
}

// ======================= installing =======================

struct Have { name: String, code: i64, version: String, key: String, store: String, adult: i64, sources: Vec<Value> }
fn installed(app: &App) -> HashMap<String, Have> {
    q_rows(app, "SELECT pkg, name, version, code, key, store, adult, sources FROM xapks", &[], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, i64>(6)?, r.get::<_, String>(7)?]))).into_iter().map(|v| {
        let t = |i: usize| v[i].as_str().unwrap_or("").to_string();
        (t(0), Have { name: t(1), version: t(2), code: v[3].as_i64().unwrap_or(0), key: t(4), store: t(5), adult: v[6].as_i64().unwrap_or(0), sources: serde_json::from_str(&t(7)).unwrap_or_default() })
    }).collect()
}

/// One at a time: two updates of the same source would get in each other's way.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Puts a source's file in place, if it's what it should be: made for this interface, signed by the store (or by whoever
/// signed the version you have), and not older. `key`: who must have signed it; None: you were asked about this file.
async fn place(app: &App, from: &FsPath, key: Option<&str>, pkg: Option<&str>, store: &str) -> Result<Value> {
    let _one = ONE.lock().await;
    let (i, _) = ask(json!({ "op": "read", "path": from.to_string_lossy() })).await?;
    let t = |k: &str| i[k].as_str().unwrap_or("").to_string();
    let (name, p, code) = (t("name"), t("pkg"), i["code"].as_i64().unwrap_or(0));
    let keys: Vec<String> = i["keys"].as_array().into_iter().flatten().filter_map(|k| k.as_str().map(String::from)).collect();
    if !good_pkg(&p) || pkg.is_some_and(|x| x != p) { bail!("The store sent another source than it says"); }
    if i["fits"] != true { bail!("{}", t("why")); }
    if keys.is_empty() { bail!("“{name}” isn't signed by anyone, so Lumen doesn't install it"); }
    if let Some(k) = key { if !keys.iter().any(|x| x == k) { bail!("“{name}” isn't signed by the store it came from. Lumen didn't install it"); } }
    let old = installed(app).remove(&p);
    if let Some(o) = &old {
        if !keys.contains(&o.key) { bail!("“{name}” is signed by someone else than the version you have. If you trust it, remove yours first"); }
        if code < o.code { bail!("You have a newer version of “{name}” ({})", o.version); }
    }
    std::fs::create_dir_all(dir(app))?;
    let to = file(app, &p);
    let (part, back) = (to.with_extension("part"), to.with_extension("old"));
    let _ = std::fs::remove_file(&part);
    std::fs::copy(from, &part)?;
    // Android 14 and up only load code from files nobody can change.
    let mut perm = std::fs::metadata(&part)?.permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&part, perm)?;
    let _ = std::fs::remove_file(&back);
    if to.exists() { std::fs::rename(&to, &back)?; }
    std::fs::rename(&part, &to)?;
    // It has to work before it counts as installed; otherwise the version you had comes back.
    let list = match ask(json!({ "op": "sources", "path": to.to_string_lossy(), "code": code })).await {
        Ok((v, _)) => v["sources"].clone(),
        Err(e) => { let _ = std::fs::remove_file(&to); if back.exists() { let _ = std::fs::rename(&back, &to); } bail!("“{name}” doesn't work in Lumen: {e}"); }
    };
    let _ = std::fs::remove_file(&back);
    exec(app, "INSERT INTO xapks(pkg, name, version, code, key, adult, store, sources, installed_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
               ON CONFLICT(pkg) DO UPDATE SET name=excluded.name, version=excluded.version, code=excluded.code, key=excluded.key, adult=excluded.adult, store=CASE WHEN excluded.store='' THEN store ELSE excluded.store END, sources=excluded.sources",
        &[&p, &name, &t("version"), &code, keys.last().unwrap_or(&String::new()), &i["adult"].as_i64().unwrap_or(0), &store, &list.to_string(), &now()]);
    crate::manga::sources_changed();
    let came = adopt(app, list.as_array().map(Vec::as_slice).unwrap_or(&[]));
    Ok(json!({ "name": name, "pkg": p, "version": t("version"), "sources": list, "updated": old.is_some(), "from_backup": came }))
}

/// Of the stores in a Mihon backup: those Lumen doesn't have.
pub fn unknown_stores(app: &App, l: &[(String, String)]) -> Value {
    let have = stores(app);
    json!(l.iter().filter(|s| supported() && !have.iter().any(|h| h.0.url == s.0 || h.0.name == s.1)).map(|s| json!({ "url": s.0, "name": s.1 })).collect::<Vec<_>>())
}
/// Where the memo of a manga is that waits for its source (under its own address is the source's number).
pub fn later(url: &str) -> String { format!("later {url}") }
/// Manga from a Mihon backup that wait, and the sources in your stores that would make them work:
/// {"sources": [{"pkg", "store", "name", "manga"}], "manga": how many wait}.
async fn waiting(State(app): State<App>) -> R {
    let numbers = q_rows(&app, "SELECT x.memo, COUNT(*) FROM sources s JOIN xmemo x ON x.url=s.url WHERE s.url LIKE 'mihon:%' AND s.in_library=1 GROUP BY x.memo", &[], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, i64>(1)?])));
    let have = installed(&app);
    let mut l: Vec<Value> = vec![];
    for (s, _) in stores(&app) {
        for e in s.list.iter().filter(|e| e["lib"] == LIB && !have.contains_key(e["pkg"].as_str().unwrap_or(""))) {
            let n: i64 = numbers.iter().filter(|w| e["sources"].as_array().into_iter().flatten().any(|x| x["id"] == w[0])).filter_map(|w| w[1].as_i64()).sum();
            if n > 0 && !l.iter().any(|x| x["pkg"] == e["pkg"]) { l.push(json!({ "pkg": e["pkg"], "store": s.url, "store_name": s.name, "name": e["name"], "manga": n })); }
        }
    }
    l.sort_by_key(|x| std::cmp::Reverse(x["manga"].as_i64()));
    Ok(Json(json!({ "sources": if supported() { l } else { vec![] }, "manga": numbers.iter().filter_map(|w| w[1].as_i64()).sum::<i64>() })))
}

/// Manga from a Mihon backup that waited for this source: they work from now on.
pub(crate) fn adopt(app: &App, list: &[Value]) -> usize {
    let mut n = 0;
    let waiting = q_rows(app, "SELECT id, url FROM sources WHERE url LIKE 'mihon:%'", &[], |r| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, String>(1)?])));
    if waiting.is_empty() { return 0; }
    for w in waiting {
        let (id, url) = (w[0].as_i64().unwrap_or(0), w[1].as_str().unwrap_or("").to_string());
        let Some((site, _)) = url.strip_prefix("mihon:").and_then(|r| r.split_once(':')) else { continue };
        let number = memo(app, &url);
        let same: Vec<&Value> = list.iter().filter(|s| if number.is_empty() { s["name"].as_str() == Some(site) } else { s["id"].as_str() == Some(number.as_str()) }).collect();
        let [s] = same.as_slice() else { continue }; // (the same name in several languages: can't tell which)
        let (from, to) = (format!("mihon:{site}:"), format!("x{}:", s["id"].as_str().unwrap_or("")));
        let new = format!("{to}{}", &url[from.len()..]);
        if one::<i64>(app, "SELECT id FROM sources WHERE url=?1", &[&new]).is_some() { continue; }
        // What the source remembers about it and its chapters comes along.
        exec(app, "UPDATE OR REPLACE xmemo SET url=?3 || substr(url, ?4) WHERE url IN (SELECT url FROM items WHERE source_id=?1 AND substr(url, 1, ?4 - 1)=?2)", &[&id, &from, &to, &(from.chars().count() as i64 + 1)]);
        exec(app, "DELETE FROM xmemo WHERE url=?1", &[&url]);
        exec(app, "UPDATE OR REPLACE xmemo SET url=?2 WHERE url=?1", &[&later(&url), &new]);
        exec(app, "UPDATE sources SET url=?2, msrc=?3, fetched_at=0 WHERE id=?1", &[&id, &new, &to.trim_end_matches(':')]);
        exec(app, "UPDATE OR IGNORE items SET url=?3 || substr(url, ?4) WHERE source_id=?1 AND substr(url, 1, ?4 - 1)=?2", &[&id, &from, &to, &(from.chars().count() as i64 + 1)]);
        n += 1;
    }
    n
}

async fn install(app: &App, e: &Value, s: &Store) -> Result<Value> {
    let t = |k: &str| e[k].as_str().unwrap_or("").to_string();
    if t("lib") != LIB { bail!("“{}” is made for another version of Mihon (interface {}; Lumen has {LIB})", t("name"), t("lib")); }
    let b = bytes(&t("apk"), MAX_APK).await?;
    let tmp = app.data.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    let f = tmp.join(format!("{}.apk", t("pkg")));
    std::fs::write(&f, &b).context("Couldn't save it: is the phone full?")?;
    let r = place(app, &f, Some(&s.key), Some(&t("pkg")), &s.url).await;
    let _ = std::fs::remove_file(&f);
    let r = r?;
    if let Ok(b) = bytes(&t("icon"), 4 << 20).await { if crate::msrc::sniff_mime(&b).is_some() { let _ = crate::write_whole(&dir(app).join(format!("{}.icon", t("pkg"))), &b); } }
    Ok(r)
}

fn updates(app: &App) -> Vec<(Value, Store)> {
    let have = installed(app);
    stores(app).into_iter().flat_map(|(s, _)| {
        let l: Vec<Value> = s.list.iter().filter(|e| have.get(e["pkg"].as_str().unwrap_or("")).is_some_and(|h| h.code < e["code"].as_i64().unwrap_or(0) && h.key == s.key) && e["lib"] == LIB).cloned().collect();
        l.into_iter().map(move |e| (e, s.clone()))
    }).collect()
}

/// Is there a newer version of the file this source ("x123") is in?
pub fn has_update(app: &App, id: &str) -> bool {
    let Some(src) = sources(app).into_iter().find(|s| s.id == id) else { return false };
    updates(app).iter().any(|(e, _)| e["pkg"].as_str() == Some(&src.origin))
}
#[cfg(test)]
pub(crate) async fn install_named(app: &App, pkg: &str) -> Result<Value> {
    let (e, s) = stores(app).into_iter().find_map(|(s, _)| s.list.iter().find(|e| e["pkg"] == pkg).cloned().map(|e| (e, s.clone()))).ok_or_else(|| anyhow!("not there"))?;
    install(app, &e, &s).await
}

/// How many installed sources have no file on this phone.
pub fn missing(app: &App) -> usize { installed(app).keys().filter(|p| !file(app, p).exists()).count() }

/// After a backup was put back (or the files are gone for another reason): gets the sources from their stores again.
pub async fn bring_back(app: &App) -> usize {
    if !supported() { return 0; }
    let missing: Vec<String> = installed(app).into_iter().filter(|(p, _)| !file(app, p).exists()).map(|x| x.0).collect();
    if missing.is_empty() { return 0; }
    let mut n = 0;
    for (s, _) in stores(app) {
        for e in s.list.iter().filter(|e| missing.iter().any(|m| e["pkg"].as_str() == Some(m))) {
            match install(app, e, &s).await { Ok(_) => n += 1, Err(x) => eprintln!("source {}: {x:#}", e["name"]) }
        }
    }
    n
}

/// While Lumen runs: sources that a restored backup names but that aren't on this phone, and once a day what the stores have.
pub async fn care(app: App) {
    tokio::time::sleep(Duration::from_secs(15)).await;
    loop {
        // What removed sources had kept: settings, cookies.
        if supported() && app.db.kv("ext_gone").is_some_and(|x| x == "1") && ask(json!({ "op": "clean", "pkgs": installed(&app).keys().collect::<Vec<_>>() })).await.is_ok() { app.db.set_kv("ext_gone", ""); }
        if supported() && !installed(&app).is_empty() {
            let n = bring_back(&app).await;
            if n > 0 { println!("  {n} manga sources installed again from their stores"); }
            for t in refresh_stores(&app, 86_400).await { eprintln!("store: {t}"); }
        }
        tokio::time::sleep(Duration::from_secs(3 * 3600)).await;
    }
}

// ======================= for the screens =======================

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/ext", get(all))
        .route("/api/ext/look", post(look))
        .route("/api/ext/stores", post(store_add).delete(store_remove))
        .route("/api/ext/refresh", post(refresh))
        .route("/api/ext/list", get(list))
        .route("/api/ext/waiting", get(waiting))
        .route("/api/ext/install", post(install_h))
        .route("/api/ext/update", post(update_all))
        .route("/api/ext/file", post(from_file))
        .route("/api/ext/pkg/{pkg}", get(one_pkg).delete(remove))
        .route("/api/ext/icon/{pkg}", get(icon))
        .route("/api/ext/src/{id}/filters", get(filters))
        .route("/api/ext/src/{id}/prefs", get(prefs).post(pref_set))
        .route("/api/ext/src/{id}/forget", post(forget))
}

fn row(e: &Value, s: &Store, have: &HashMap<String, Have>) -> Value {
    let h = have.get(e["pkg"].as_str().unwrap_or(""));
    let mut v = e.clone();
    v["store"] = json!(s.url);
    v["store_name"] = json!(s.name);
    v["fits"] = json!(e["lib"] == LIB);
    v["installed"] = json!(h.is_some());
    v["update"] = json!(h.is_some_and(|h| h.code < e["code"].as_i64().unwrap_or(0) && h.key == s.key));
    v["have"] = json!(h.map(|h| h.version.clone()));
    v["count"] = json!(e["sources"].as_array().map_or(0, Vec::len));
    if let Some(o) = v.as_object_mut() { o.remove("apk"); }
    v
}

async fn all(State(app): State<App>) -> R {
    let have = installed(&app);
    let st = stores(&app);
    let mut mine: Vec<Value> = have.iter().map(|(p, h)| json!({ "pkg": p, "name": h.name, "version": h.version, "adult": h.adult, "sources": h.sources, "store": h.store,
        "store_name": st.iter().find(|s| s.0.url == h.store).map(|s| s.0.name.clone()), "missing": !file(&app, p).exists() })).collect();
    mine.sort_by_key(|x| x["name"].as_str().unwrap_or("").to_lowercase());
    let up: Vec<Value> = updates(&app).iter().map(|(e, s)| row(e, s, &have)).collect();
    Ok(Json(json!({ "supported": supported(), "stores": st.iter().map(|(s, c)| json!({ "url": s.url, "name": s.name, "site": s.site, "count": s.list.len(), "checked": c })).collect::<Vec<_>>(), "installed": mine, "updates": up })))
}

/// What a link is, before anything is added.
async fn look(State(app): State<App>, Json(b): Json<Value>) -> R {
    let s = read_store(b["url"].as_str().unwrap_or("")).await?;
    Ok(Json(json!({ "url": s.url, "name": s.name, "site": s.site, "count": s.list.len(), "adult": s.list.iter().filter(|e| e["adult"] == 2).count(), "exists": stores(&app).iter().any(|x| x.0.url == s.url || x.0.key == s.key) })))
}
async fn store_add(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    Ok(Json(store_save(&app, b["url"].as_str().unwrap_or("")).await?))
}
pub async fn store_save(app: &App, link: &str) -> Result<Value> {
    let s = read_store(link).await?;
    // The same store under its old and new link: one is enough.
    for (o, _) in stores(app) { if o.key == s.key && o.url != s.url { exec(app, "UPDATE xapks SET store=?2 WHERE store=?1", &[&o.url, &s.url]); exec(app, "DELETE FROM xstores WHERE url=?1", &[&o.url]); } }
    save_store(app, &s);
    Ok(json!({ "url": s.url, "name": s.name, "count": s.list.len() }))
}
async fn store_remove(State(app): State<App>, Json(b): Json<Value>) -> R {
    exec(&app, "DELETE FROM xstores WHERE url=?1", &[&b["url"].as_str().unwrap_or("")]);
    Ok(Json(json!({ "ok": true })))
}
async fn refresh(State(app): State<App>, Json(b): Json<Value>) -> R {
    let trouble = refresh_stores(&app, if b["now"] == true { 0 } else { 6 * 3600 }).await;
    Ok(Json(json!({ "updates": updates(&app).len(), "trouble": trouble })))
}

async fn list(State(app): State<App>, Query(p): Query<HashMap<String, String>>) -> R {
    let g = |k: &str| p.get(k).map(|x| x.trim().to_lowercase()).unwrap_or_default();
    let (words, lang, store, adult) = (g("q"), g("lang"), p.get("store").cloned().unwrap_or_default(), g("adult") == "1");
    let have = installed(&app);
    let mut rows = vec![];
    let mut languages: HashMap<String, usize> = HashMap::new();
    let mut hidden = 0;
    for (s, _) in stores(&app).iter().filter(|s| store.is_empty() || s.0.url == store) {
        for e in &s.list {
            if e["adult"] == 2 && !adult { hidden += 1; continue; }
            let l: std::collections::HashSet<&str> = e["sources"].as_array().into_iter().flatten().filter_map(|x| x["lang"].as_str()).chain(e["lang"].as_str()).collect();
            for x in &l { *languages.entry(x.to_string()).or_default() += 1; }
            if !lang.is_empty() && !l.contains(lang.as_str()) && !l.contains("all") { continue; }
            if !words.is_empty() && !e["name"].as_str().unwrap_or("").to_lowercase().contains(&words)
                && !e["sources"].as_array().into_iter().flatten().any(|x| x["name"].as_str().unwrap_or("").to_lowercase().contains(&words) || x["base"].as_str().unwrap_or("").to_lowercase().contains(&words)) { continue; }
            rows.push(row(e, s, &have));
        }
    }
    let rank = |r: &Value| (r["update"] != true, r["installed"] != true, r["fits"] != true, !words.is_empty() && !r["name"].as_str().unwrap_or("").to_lowercase().starts_with(&words), r["name"].as_str().unwrap_or("").to_lowercase());
    rows.sort_by_key(rank);
    languages.remove("all");
    let mut languages: Vec<(String, usize)> = languages.into_iter().collect();
    languages.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(Json(json!({ "items": rows, "langs": languages.iter().map(|l| &l.0).collect::<Vec<_>>(), "hidden": hidden })))
}

async fn install_h(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    let (store, pkg) = (b["store"].as_str().unwrap_or(""), b["pkg"].as_str().unwrap_or(""));
    let (s, _) = stores(&app).into_iter().find(|s| s.0.url == store).ok_or_else(|| anyhow!("That store isn't in Lumen any more"))?;
    let e = s.list.iter().find(|e| e["pkg"].as_str() == Some(pkg)).cloned().ok_or_else(|| anyhow!("That source isn't in the store any more"))?;
    Ok(Json(install(&app, &e, &s).await?))
}
/// New versions of all of them, or of one ({"pkg"}).
async fn update_all(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    let (mut done, mut trouble) = (0, vec![]);
    for (e, s) in updates(&app).into_iter().filter(|x| b["pkg"].is_null() || x.0["pkg"] == b["pkg"]) { match install(&app, &e, &s).await { Ok(_) => done += 1, Err(x) => trouble.push(x.to_string()) } }
    Ok(Json(json!({ "done": done, "trouble": trouble })))
}

/// A source from a file on the phone. First without `trust`: what it is, and whether one of your stores signed it.
async fn from_file(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    let f = PathBuf::from(b["path"].as_str().unwrap_or(""));
    if b["trust"] == true { return Ok(Json(place(&app, &f, None, None, "").await?)); }
    let (mut i, _) = ask(json!({ "op": "read", "path": f.to_string_lossy() })).await?;
    if i["fits"] != true { return Err(anyhow!("{}", i["why"].as_str().unwrap_or("This source doesn't fit")).into()); }
    let keys: Vec<&str> = i["keys"].as_array().into_iter().flatten().filter_map(|k| k.as_str()).collect();
    let by = stores(&app).into_iter().find(|s| keys.contains(&s.0.key.as_str())).map(|s| s.0.name);
    i["store_name"] = json!(by);
    Ok(Json(i))
}

async fn one_pkg(State(app): State<App>, Path(pkg): Path<String>) -> R {
    let h = installed(&app).remove(&pkg).ok_or_else(|| anyhow!("That source isn't installed any more"))?;
    let n: i64 = h.sources.iter().filter_map(|s| s["id"].as_str()).map(|i| one::<i64>(&app, "SELECT COUNT(*) FROM sources WHERE msrc=?1 AND in_library=1", &[&format!("x{i}")]).unwrap_or(0)).sum();
    // Where it went so far (the gate writes that down).
    let hosts = ask(json!({ "op": "hosts", "pkg": pkg })).await.map(|v| v.0["hosts"].clone()).unwrap_or(json!([]));
    Ok(Json(json!({ "hosts": hosts, "pkg": pkg, "name": h.name, "version": h.version, "adult": h.adult, "sources": h.sources, "store_name": stores(&app).iter().find(|s| s.0.url == h.store).map(|s| s.0.name.clone()), "in_library": n })))
}
async fn remove(State(app): State<App>, Path(pkg): Path<String>) -> R {
    if !good_pkg(&pkg) { return Err(anyhow!("Not a source").into()); }
    // (your manga from it stay: they still say what it was called)
    for s in sources(&app).iter().filter(|s| s.origin == pkg) { app.db.set_kv(&format!("srcname:{}", s.id), &s.name); }
    exec(&app, "DELETE FROM xapks WHERE pkg=?1", &[&pkg]);
    app.db.set_kv("ext_gone", "1"); // (its settings and cookies go a bit later: you may take it back)
    crate::undo::delete(&file(&app, &pkg));
    crate::undo::delete(&dir(&app).join(format!("{pkg}.icon")));
    crate::manga::sources_changed();
    Ok(Json(json!({ "ok": true })))
}

/// The picture of a source: kept for the installed ones, from its store otherwise.
async fn icon(State(app): State<App>, Path(pkg): Path<String>) -> Response {
    if !good_pkg(&pkg) { return StatusCode::NOT_FOUND.into_response(); }
    let kept = dir(&app).join(format!("{pkg}.icon"));
    static SEEN: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    let mut b = std::fs::read(&kept).ok().or_else(|| seen.lock().get(&pkg).cloned());
    if b.is_none() {
        let url = stores(&app).iter().flat_map(|s| s.0.list.iter()).find(|e| e["pkg"].as_str() == Some(&pkg)).and_then(|e| e["icon"].as_str().map(String::from)).unwrap_or_default();
        if url.starts_with("http") {
            if let Ok(x) = bytes(&url, 2 << 20).await { if crate::msrc::sniff_mime(&x).is_some() { let mut s = seen.lock(); if s.len() > 400 { s.clear(); } s.insert(pkg.clone(), x.clone()); b = Some(x); } }
        }
    }
    let Some(b) = b else { return StatusCode::NOT_FOUND.into_response() };
    let mime = crate::msrc::sniff_mime(&b).unwrap_or("image/png");
    let mut r = b.into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    r
}

fn find(app: &App, id: &str) -> Result<Src> {
    let s = crate::manga::get_source(app, id)?;
    if !is(&s) { bail!("This source has none of that"); }
    Ok(s)
}
async fn filters(State(app): State<App>, Path(id): Path<String>) -> R { Ok(Json(ask(q(&find(&app, &id)?, "filters", json!({}))).await?.0)) }
async fn prefs(State(app): State<App>, Path(id): Path<String>) -> R { Ok(Json(ask(q(&find(&app, &id)?, "prefs", json!({}))).await?.0)) }
async fn pref_set(State(app): State<App>, Extension(Local(local)): Extension<Local>, Path(id): Path<String>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    let v = ask(q(&find(&app, &id)?, "pref", json!({ "key": b["key"], "value": b["value"] }))).await?.0;
    // Another address or language can make it another source.
    Ok(Json(v))
}
async fn forget(State(app): State<App>, Path(id): Path<String>) -> R {
    let s = find(&app, &id)?;
    ask(q(&s, "forget", json!({ "url": s.base }))).await?;
    Ok(Json(json!({ "ok": true })))
}

/// The cookies you got by passing a site's check on the phone, for Lumen's own sources (src/msrc.rs) of that site.
pub async fn passed_check(url: &str) -> Result<()> {
    let (v, _) = ask(json!({ "op": "cookies", "url": url })).await?;
    let c: Vec<(String, String)> = v["cookies"].as_str().unwrap_or("").split(';').filter_map(|p| p.trim().split_once('=')).map(|(a, b)| (a.to_string(), b.to_string())).collect();
    if !c.is_empty() { crate::msrc::site_passed(url, c, v["ua"].as_str().unwrap_or("")); }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;

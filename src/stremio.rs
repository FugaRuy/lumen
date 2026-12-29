//! What Stremio's own pages ask of the program around them, for Stremio inside Lumen (app/src/stremio.rs has the player and the
//! window). Stremio calls it its "streaming server": it plays torrents, passes on videos that want a certain header, and turns
//! subtitles into what a page can show. The original is closed; this answers the same questions with Lumen's own torrent engine.
//! The questions are in Stremio's open code (stremio-core, models/streaming_server.rs; stremio-video, withStreamingServer).
//!
//! It only runs while Stremio is open, only on this device, and only Stremio's own site gets to read its answers. Torrents from
//! here stay apart from Lumen's library, and the VPN rule holds for them too.

use crate::{torrent, App};
use axum::{
    body::Body,
    extract::{Path, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{any, get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{collections::HashMap, net::SocketAddr, time::Duration};

/// Where Stremio looks for it, on every device.
pub const PORT: u16 = 11470;
/// How much of what you watched stays, unless you choose something else in Stremio's settings (its own default).
const KEEP: f64 = 2147483648.0;

static STOP: parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<()>>> = parking_lot::const_mutex(None);

/// Starts it (again: nothing happens). `Err`: something else has the address, such as the Stremio app itself: then that answers.
pub async fn start(app: &App) -> anyhow::Result<()> {
    if STOP.lock().is_some() { return Ok(()); }
    let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], PORT))).await?;
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    *STOP.lock() = Some(tx);
    let r = router(app.clone());
    let a = app.clone();
    tokio::spawn(async move {
        let rest = async { let _ = rx.await; };
        // (a video that's still being read doesn't keep it open)
        tokio::select! { _ = axum::serve(l, r) => {} _ = rest => {} }
        torrent::rest_borrowed(&a, true).await;
    });
    let a = app.clone();
    tokio::spawn(async move {
        while STOP.lock().is_some() { tokio::time::sleep(Duration::from_secs(15)).await; torrent::rest_borrowed(&a, false).await; torrent::tidy_borrowed(&a, cache(&a)).await; }
    });
    Ok(())
}
pub fn stop() { if let Some(t) = STOP.lock().take() { let _ = t.send(()); } }

fn settings(app: &App) -> Value { app.db.kv("stremio_settings").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({})) }
/// In bytes; None: as much as you like.
fn cache(app: &App) -> Option<u64> { match &settings(app)["cacheSize"] { Value::Null if settings(app).get("cacheSize").is_some() => None, v => Some(v.as_f64().unwrap_or(KEEP).max(0.0) as u64) } }

/// Whose pages may read the answers.
fn stremios(origin: &str) -> bool {
    let Some(host) = origin.strip_prefix("https://") else { return cfg!(test) || std::env::var("LUMEN_STREMIO").is_ok_and(|u| u.trim_end_matches('/') == origin) };
    ["stremio.com", "strem.io"].iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|h| h.ends_with('.')))
}
async fn door(req: Request, next: Next) -> Response {
    let origin = req.headers().get(header::ORIGIN).and_then(|o| o.to_str().ok()).map(String::from);
    // A page of somebody else's, or a name that was pointed at this device: nothing for them.
    if origin.as_deref().is_some_and(|o| !stremios(o)) { return StatusCode::FORBIDDEN.into_response(); }
    if !req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).is_some_and(|h| matches!(h.split(':').next(), Some("127.0.0.1" | "localhost"))) { return StatusCode::FORBIDDEN.into_response(); }
    let mut res = if req.method() == Method::OPTIONS { StatusCode::NO_CONTENT.into_response() } else { next.run(req).await };
    if let Some(o) = origin.and_then(|o| HeaderValue::from_str(&o).ok()) {
        let h = res.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
        h.insert(header::VARY, HeaderValue::from_static("Origin"));
        h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type, range"));
        h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, HEAD, OPTIONS"));
        h.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("content-length, content-range"));
        // (Chrome asks this of a page on the web that wants something from the device itself)
        h.insert("access-control-allow-private-network", HeaderValue::from_static("true"));
        h.insert("access-control-allow-local-network", HeaderValue::from_static("true"));
    }
    res
}

pub fn router(app: App) -> Router {
    Router::new()
        .route("/settings", get(get_settings).post(set_settings))
        .route("/casting", get(|| async { Json(json!([])) }))
        .route("/network-info", get(|| async { Json(json!({ "availableInterfaces": [] })) }))
        .route("/device-info", get(|| async { Json(json!({ "availableHardwareAccelerations": [] })) }))
        .route("/stats.json", get(|| async { Json(json!({})) }))
        .route("/heartbeat", get(|| async { Json(json!({ "success": true })) }))
        .route("/create", post(create_from_file))
        .route("/opensubHash", get(sub_hash))
        .route("/subtitles.vtt", get(subtitles_vtt))
        .route("/subtitles.srt", get(subtitles_srt))
        .route("/proxy/{opts}/{*path}", any(proxy))
        .route("/{hash}/create", get(create_get).post(create))
        .route("/{hash}/remove", get(remove))
        .route("/{hash}/stats.json", get(stats))
        .route("/{hash}/{idx}/stats.json", get(stats_of))
        .route("/{hash}/{idx}", get(play))
        .route("/{hash}/{idx}/{*name}", get(play_named))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(axum::extract::DefaultBodyLimit::max(40 << 20))
        .layer(axum::middleware::from_fn(door))
        .with_state(app)
}

fn failed(e: anyhow::Error) -> Response { eprintln!("stremio: {e:#}"); (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response() }

async fn get_settings(State(app): State<App>) -> Json<Value> {
    let s = settings(&app);
    let dir = app.data.to_string_lossy().to_string();
    let n = |k: &str, d: f64| s[k].as_f64().unwrap_or(d);
    Json(json!({
        "options": [
            { "id": "cacheSize", "label": "CACHING", "type": "select", "class": "caching", "icon": true, "selections": [
                { "name": "no caching", "val": 0 }, { "name": "2GB", "val": 2147483648u64 }, { "name": "5GB", "val": 5368709120u64 }, { "name": "10GB", "val": 10737418240u64 }, { "name": "∞", "val": null } ] },
        ],
        "values": {
            "serverVersion": "4.20.8", "appPath": dir, "cacheRoot": dir, "cacheSize": cache(&app),
            "btMaxConnections": n("btMaxConnections", 55.0) as u64, "btHandshakeTimeout": n("btHandshakeTimeout", 20000.0) as u64, "btRequestTimeout": n("btRequestTimeout", 4000.0) as u64,
            "btDownloadSpeedSoftLimit": n("btDownloadSpeedSoftLimit", 2621440.0), "btDownloadSpeedHardLimit": n("btDownloadSpeedHardLimit", 3670016.0), "btMinPeersForStable": n("btMinPeersForStable", 5.0) as u64,
            "remoteHttps": "", "localAddonEnabled": false, "transcodeProfile": null, "allTranscodeProfiles": [], "proxyStreamsEnabled": s["proxyStreamsEnabled"] == true,
        },
        "baseUrl": format!("http://127.0.0.1:{PORT}"),
    }))
}
async fn set_settings(State(app): State<App>, Json(b): Json<Value>) -> Json<Value> {
    let mut s = settings(&app);
    // (only what's known, and not where files go)
    if let Some(m) = b.as_object() { for k in ["cacheSize", "btMaxConnections", "btHandshakeTimeout", "btRequestTimeout", "btDownloadSpeedSoftLimit", "btDownloadSpeedHardLimit", "btMinPeersForStable", "proxyStreamsEnabled"] { if let Some(v) = m.get(k) { s[k] = v.clone(); } } }
    app.db.set_kv("stremio_settings", &s.to_string());
    Json(json!({ "success": true }))
}

// ---------------------------------------------------------------- torrents

/// The address people who share it are found at ("tracker:udp://…"), as Stremio's pages and add-ons write them.
fn trackers<'a>(l: impl Iterator<Item = &'a str>) -> Vec<String> { l.filter(|s| !s.starts_with("dht:")).map(|s| s.strip_prefix("tracker:").unwrap_or(s).to_string()).filter(|s| s.contains("://")).collect() }
fn link(hash: &str, tr: &[String]) -> String { format!("magnet:?xt=urn:btih:{hash}{}", tr.iter().map(|t| format!("&tr={}", crate::jobs::urlenc(t))).collect::<String>()) }

/// Which file it's about: the one with this season and episode, else the biggest video.
fn guess(files: &[(usize, String, u64)], torrent: &str, season: Option<i64>, episode: Option<i64>) -> Option<usize> {
    let films: Vec<_> = files.iter().filter(|f| crate::protect::classify(&f.1, "").0 == "video").collect();
    if episode.is_some() {
        let n: Vec<_> = films.iter().map(|f| (torrent::numbered(&f.1, torrent), f)).collect();
        let hit = n.iter().filter(|x| x.0 == (season, episode)).max_by_key(|x| x.1 .2).or_else(|| n.iter().filter(|x| x.0 .0.is_none() && x.0 .1 == episode).max_by_key(|x| x.1 .2));
        if let Some(h) = hit { return Some(h.1 .0); }
    }
    films.iter().max_by_key(|f| f.2).map(|f| f.0).or_else(|| files.iter().max_by_key(|f| f.2).map(|f| f.0))
}

async fn create(State(app): State<App>, Path(hash): Path<String>, body: axum::body::Bytes) -> Response {
    let b: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let tr = trackers(b["peerSearch"]["sources"].as_array().into_iter().flatten().filter_map(|s| s.as_str()));
    let g = &b["guessFileIdx"];
    match open(&app, &hash, &tr).await {
        Ok(()) => { let i = g.is_object().then(|| torrent::borrowed_files(&app, &hash)).flatten().and_then(|(n, f)| guess(&f, &n, g["season"].as_i64(), g["episode"].as_i64())); told(&app, &hash, None, i) }
        Err(e) => failed(e),
    }
}
async fn create_get(s: State<App>, p: Path<String>) -> Response { create(s, p, Default::default()).await }
/// A .torrent file, as letters.
async fn create_from_file(State(app): State<App>, Json(b): Json<Value>) -> Response {
    let hex = b["blob"].as_str().unwrap_or("");
    let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| hex.get(i * 2..i * 2 + 2).and_then(|h| u8::from_str_radix(h, 16).ok())).collect();
    match torrent::inspect(&app, None, Some(torrent::as_text(&bytes))).await {
        Ok(v) => told(&app, v["hash"].as_str().unwrap_or(""), None, None),
        Err(e) => failed(e),
    }
}
/// Its details are known after this.
async fn open(app: &App, hash: &str, tr: &[String]) -> anyhow::Result<()> {
    let hash = hash.to_lowercase();
    if hash.len() != 40 || !hash.chars().all(|c| c.is_ascii_hexdigit()) { anyhow::bail!("bad torrent hash"); }
    if torrent::borrowed_files(app, &hash).is_some() { return Ok(()); }
    // (right after Lumen started, the engine needs a moment)
    for _ in 0..40 { if torrent::current(app).is_some() || app.torrents.start_error.lock().is_some() { break; } tokio::time::sleep(Duration::from_millis(250)).await; }
    torrent::inspect(app, Some(link(&hash, tr)), None).await.map(|_| ())
}
fn told(app: &App, hash: &str, idx: Option<usize>, guessed: Option<usize>) -> Response {
    let hash = hash.to_lowercase();
    let Some((name, files)) = torrent::borrowed_files(app, &hash) else { return Json(Value::Null).into_response() };
    let st = torrent::borrowed_stats(app, &hash);
    let f = idx.and_then(|i| files.iter().find(|f| f.0 == i));
    let have = |i: usize| st["file_progress"][i].as_u64().unwrap_or(0);
    let mut off = 0u64;
    // (in the torrent's own order, or the numbers would mean another file)
    let mut l: Vec<Value> = vec![];
    for (i, path, len) in &files {
        while l.len() < *i { l.push(json!({ "name": "", "path": "", "length": 0, "offset": off })); }
        l.push(json!({ "name": path.rsplit('/').next().unwrap_or(path), "path": path, "length": len, "offset": off }));
        off += len;
    }
    let speed = |k: &str| st["live"][k]["mbps"].as_f64().unwrap_or(0.0) * 1048576.0;
    let peers = |k: &str| st["live"]["snapshot"]["peer_stats"][k].as_u64().unwrap_or(0);
    let mut v = json!({
        "infoHash": hash, "name": name, "files": l, "sources": [],
        "opts": { "dht": true, "growler": { "flood": 0, "pulse": 39321600 }, "path": "", "peerSearch": { "max": 200, "min": 40, "sources": [] }, "swarmCap": { "maxSpeed": null, "minPeers": null }, "tracker": true, "virtual": true },
        "downloadSpeed": speed("download_speed"), "uploadSpeed": speed("upload_speed"), "downloaded": st["progress_bytes"].as_u64().unwrap_or(0), "uploaded": st["uploaded_bytes"].as_u64().unwrap_or(0),
        "unchoked": peers("live"), "peers": peers("live"), "queued": peers("queued"), "unique": peers("seen"), "connectionTries": peers("seen"), "peerSearchRunning": st["finished"] != true,
        "swarmConnections": peers("live"), "swarmPaused": st["state"] == "paused", "swarmSize": peers("seen"),
    });
    if let Some(f) = f { v["streamName"] = json!(f.1.rsplit('/').next().unwrap_or(&f.1)); v["streamLen"] = json!(f.2); v["streamProgress"] = json!(have(f.0) as f64 / f.2.max(1) as f64); }
    if let Some(g) = guessed { v["guessedFileIdx"] = json!(g); }
    Json(v).into_response()
}
async fn stats(State(app): State<App>, Path(hash): Path<String>) -> Response { told(&app, &hash, None, None) }
async fn stats_of(State(app): State<App>, Path((hash, idx)): Path<(String, String)>) -> Response { told(&app, &hash, idx.parse().ok(), None) }
async fn remove(State(app): State<App>, Path(hash): Path<String>) -> Response { torrent::end_borrowed(&app, &hash.to_lowercase()).await; Json(json!({ "success": true })).into_response() }

async fn play_named(s: State<App>, Path((hash, idx, _)): Path<(String, String, String)>, q: axum::extract::RawQuery, h: HeaderMap) -> Response { play(s, Path((hash, idx)), q, h).await }
async fn play(State(app): State<App>, Path((hash, idx)): Path<(String, String)>, axum::extract::RawQuery(q): axum::extract::RawQuery, h: HeaderMap) -> Response {
    let hash = hash.to_lowercase();
    if idx.parse::<i64>().is_err() { return StatusCode::NOT_FOUND.into_response(); }
    let pairs = pairs(q.as_deref().unwrap_or(""));
    let tr = trackers(pairs.iter().filter(|p| p.0 == "tr").map(|p| p.1.as_str()));
    let go = async {
        open(&app, &hash, &tr).await?;
        let (name, files) = torrent::borrowed_files(&app, &hash).ok_or_else(|| anyhow::anyhow!("that torrent has no files"))?;
        let i = match idx.parse::<usize>() { Ok(i) => i, Err(_) => guess(&files, &name, None, None).ok_or_else(|| anyhow::anyhow!("there's no video in it"))? };
        torrent::borrow(&app, &hash, i).await?;
        anyhow::Ok(i)
    };
    match go.await { Ok(i) => crate::api::torrent_part(&app, &hash, i, h.get(header::RANGE).and_then(|v| v.to_str().ok())).await, Err(e) => failed(e) }
}

// ---------------------------------------------------------------- passing on

fn unenc(s: &str) -> String {
    let b = s.as_bytes();
    let (mut o, mut i) = (vec![], 0);
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => match std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) { Some(x) => { o.push(x); i += 2; } None => o.push(b'%') },
            b'+' => o.push(b' '),
            x => o.push(x),
        }
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}
fn pairs(q: &str) -> Vec<(String, String)> { q.split('&').filter(|p| !p.is_empty()).map(|p| { let (k, v) = p.split_once('=').unwrap_or((p, "")); (unenc(k), unenc(v)) }).collect() }

fn client() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| reqwest::Client::builder().user_agent(crate::msrc::UA).connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(60)).build().expect("http client"))
}

/// A video whose site wants a certain header (add-ons say which): /proxy/d=<site>&h=<name:value>/<path>. The path is taken from the
/// address as it was sent, so nothing in it changes.
async fn proxy(req: Request) -> Response {
    let raw = req.uri().path().trim_start_matches("/proxy/").to_string();
    let Some((opts, path)) = raw.split_once('/') else { return StatusCode::BAD_REQUEST.into_response() };
    let o = pairs(&if opts.contains('=') { opts.to_string() } else { unenc(opts) });
    let Some(site) = o.iter().find(|p| p.0 == "d").map(|p| p.1.trim_end_matches('/').to_string()).filter(|s| s.starts_with("http://") || s.starts_with("https://")) else { return StatusCode::BAD_REQUEST.into_response() };
    let url = format!("{site}/{path}{}", req.uri().query().map(|q| format!("?{q}")).unwrap_or_default());
    let mut r = client().request(if req.method() == Method::HEAD { reqwest::Method::HEAD } else { reqwest::Method::GET }, &url);
    if let Some(v) = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok()) { r = r.header("range", v); }
    for (_, h) in o.iter().filter(|p| p.0 == "h") { if let Some((k, v)) = h.split_once(':') { r = r.header(k.trim(), v.trim()); } }
    let res = match r.send().await { Ok(r) => r, Err(e) => return failed(e.into()) };
    let mut out = Response::builder().status(res.status().as_u16());
    for k in ["content-type", "content-length", "content-range", "accept-ranges", "last-modified", "etag"] { if let Some(v) = res.headers().get(k).and_then(|v| v.to_str().ok()) { out = out.header(k, v); } }
    for (_, h) in o.iter().filter(|p| p.0 == "r") { if let Some((k, v)) = h.split_once(':') { out = out.header(k.trim(), v.trim()); } }
    let all = futures::stream::unfold(res, |mut r| async move { match r.chunk().await { Ok(Some(b)) => Some((Ok(b), r)), Ok(None) => None, Err(e) => Some((Err(e), r)) } });
    out.body(Body::from_stream(all)).unwrap_or_else(|e| failed(anyhow::anyhow!("{e}")))
}

// ---------------------------------------------------------------- subtitles

async fn fetch_text(url: &str) -> anyhow::Result<String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) { anyhow::bail!("not a web address"); }
    let r = client().get(url).timeout(Duration::from_secs(40)).send().await?.error_for_status()?;
    Ok(crate::subs::letters(&r.bytes().await?, ""))
}
/// Times with a dot and hours, as a page wants them; styles of .ass files out.
pub fn vtt(t: &str) -> String {
    let t = t.replace("\r\n", "\n").replace('\r', "\n");
    if t.trim_start_matches('\u{feff}').trim_start().starts_with("WEBVTT") { return t.trim_start_matches('\u{feff}').trim_start().to_string(); }
    let mut o = String::from("WEBVTT\n\n");
    if t.contains("[Events]") && t.contains("Dialogue:") {
        let at = |s: &str| { let mut p = s.trim().splitn(3, ':'); let (h, m, s) = (p.next().unwrap_or("0"), p.next().unwrap_or("0"), p.next().unwrap_or("0")); let s = s.parse::<f64>().unwrap_or(0.0); format!("{:02}:{:02}:{:06.3}", h.parse::<u32>().unwrap_or(0), m.parse::<u32>().unwrap_or(0), s) };
        for l in t.lines().filter_map(|l| l.strip_prefix("Dialogue:")) {
            let p: Vec<&str> = l.splitn(10, ',').collect();
            if p.len() < 10 { continue; }
            let words = crate::re!(r"\{[^}]*\}").replace_all(p[9], "").replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ");
            if !words.trim().is_empty() { o += &format!("{} --> {}\n{}\n\n", at(p[1]), at(p[2]), words.trim()); }
        }
        return o;
    }
    let times = crate::re!(r"(?:(\d{1,3}):)?(\d{1,2}):(\d{2})[,.:](\d{1,3})\s*-->\s*(?:(\d{1,3}):)?(\d{1,2}):(\d{2})[,.:](\d{1,3})");
    for l in t.lines() {
        match times.captures(l) {
            Some(c) => {
                let g = |i: usize| c.get(i).map(|m| m.as_str()).unwrap_or("0").to_string();
                let one = |a: usize| format!("{:0>2}:{:0>2}:{}.{:0<3}", g(a), g(a + 1), g(a + 2), g(a + 3));
                o += &format!("{} --> {}\n", one(1), one(5));
            }
            None => { o += l.trim_end(); o.push('\n'); }
        }
    }
    o
}
async fn subtitles_vtt(Query(q): Query<HashMap<String, String>>) -> Response {
    match fetch_text(q.get("from").map(String::as_str).unwrap_or("")).await { Ok(t) => ([(header::CONTENT_TYPE, "text/vtt; charset=utf-8")], vtt(&t)).into_response(), Err(e) => failed(e) }
}
async fn subtitles_srt(Query(q): Query<HashMap<String, String>>) -> Response {
    match fetch_text(q.get("from").map(String::as_str).unwrap_or("")).await { Ok(t) => ([(header::CONTENT_TYPE, "application/x-subrip; charset=utf-8")], t).into_response(), Err(e) => failed(e) }
}

/// The number subtitle sites know a video by: its size, and its first and last 64 KB added up.
async fn sub_hash(Query(q): Query<HashMap<String, String>>) -> Response {
    let url = q.get("videoUrl").cloned().unwrap_or_default();
    let work = async {
        const N: u64 = 65536;
        let part = |r: String| { let url = url.clone(); async move { let r = client().get(&url).header("range", r).timeout(Duration::from_secs(60)).send().await?; if r.status() != 206 { anyhow::bail!("no parts of it: {}", r.status()); } let size = r.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit('/').next()?.parse::<u64>().ok()).unwrap_or(0); anyhow::Ok((size, r.bytes().await?)) } };
        let (size, a) = part(format!("bytes=0-{}", N - 1)).await?;
        if size < N * 2 { anyhow::bail!("too small"); }
        let (_, b) = part(format!("bytes={}-{}", size - N, size - 1)).await?;
        let sum = |b: &[u8]| b.chunks_exact(8).fold(0u64, |s, c| s.wrapping_add(u64::from_le_bytes(c.try_into().unwrap_or_default())));
        anyhow::Ok(json!({ "size": size, "hash": format!("{:016x}", size.wrapping_add(sum(&a)).wrapping_add(sum(&b))) }))
    };
    match work.await { Ok(v) => Json(json!({ "error": null, "result": v })).into_response(), Err(e) => Json(json!({ "error": e.to_string(), "result": null })).into_response() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn who_may_read() {
        for o in ["https://web.stremio.com", "https://app.strem.io", "https://stremio.com"] { assert!(stremios(o), "{o}"); }
        for o in ["https://notstremio.com", "https://stremio.com.evil.example", "https://evilstrem.io"] { assert!(!stremios(o), "{o}"); }
    }
    #[test]
    fn subtitles_for_a_page() {
        let v = vtt("1\r\n00:01:02,5 --> 00:01:04,250\r\nHello\r\n\r\n2\r\n1:05.100 --> 1:06.000\r\nthere\r\n");
        assert!(v.starts_with("WEBVTT\n\n1\n00:01:02.500 --> 00:01:04.250\nHello\n"), "{v}");
        assert!(v.contains("00:1:05.100 --> 00:1:06.000") || v.contains("00:01:05.100 --> 00:01:06.000"), "{v}");
        let a = vtt("[Script Info]\n[Events]\nFormat: x\nDialogue: 0,0:00:01.50,0:00:03.00,Default,,0,0,0,,{\\i1}Hi, you{\\i0}\\Nthere\n");
        assert_eq!(a, "WEBVTT\n\n00:00:01.500 --> 00:00:03.000\nHi, you\nthere\n\n");
        assert_eq!(vtt("\u{feff}WEBVTT\n\n"), "WEBVTT\n\n");
    }
    #[test]
    fn the_right_file() {
        let f = |l: &[(&str, u64)]| l.iter().enumerate().map(|(i, f)| (i, f.0.to_string(), f.1)).collect::<Vec<_>>();
        let l = f(&[("S/readme.txt", 5), ("S/Show.S01E01.mkv", 900), ("S/Show.S01E02.mkv", 800), ("S/Show.S02E02.mkv", 990)]);
        assert_eq!(guess(&l, "Show", Some(1), Some(2)), Some(2));
        assert_eq!(guess(&l, "Show", Some(2), Some(2)), Some(3));
        assert_eq!(guess(&l, "Show", None, None), Some(3));
        assert_eq!(guess(&f(&[("a.txt", 5)]), "x", None, None), Some(0));
    }
    #[test]
    fn addresses() {
        assert_eq!(pairs("d=https%3A%2F%2Fa.example&h=Referer%3Ahttps%3A%2F%2Fb.example%2F&h=X%3A1+2"), [("d".into(), "https://a.example".into()), ("h".into(), "Referer:https://b.example/".into()), ("h".into(), "X:1 2".into())]);
        assert_eq!(trackers(["dht:aa", "tracker:udp://x:1/announce", "http://y/announce"].into_iter()), ["udp://x:1/announce", "http://y/announce"]);
    }
}

//! HTTP API and file serving for the web interface.
use crate::{db::{Entry, ItemQuery, Settings}, jobs, protect, torrent, ytdlp, App};
use axum::{
    body::Body,
    extract::{Path, Query, Request, State},
    http::{header, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, time::{Duration, Instant}};
use tower::ServiceExt;
use tower_http::services::ServeFile;

pub struct ApiErr(anyhow::Error);
impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({ "error": self.0.to_string() }))).into_response()
    }
}
impl<E: Into<anyhow::Error>> From<E> for ApiErr {
    fn from(e: E) -> Self { ApiErr(e.into()) }
}
type R = Result<Json<Value>, ApiErr>;

const INDEX: &str = include_str!("../web/index.html");
const MANIFEST: &str = include_str!("../web/manifest.json");
const ICON: &str = include_str!("../web/icon.svg");

pub fn router(app: App) -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX) }))
        .route("/manifest.json", get(|| async { ([(header::CONTENT_TYPE, "application/manifest+json")], MANIFEST) }))
        .route("/icon.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "max-age=86400")], ICON) }))
        .route("/api/info", get(info))
        .route("/api/settings", get(get_settings).post(save_settings))
        .route("/api/items", get(list_items))
        .route("/api/items/bulk", post(bulk))
        .route("/api/items/{id}", get(get_item).delete(delete_item))
        .route("/api/items/{id}/play", post(play))
        .route("/api/items/{id}/next", get(next_item))
        .route("/api/items/{id}/progress", post(progress))
        .route("/api/items/{id}/download", post(download_item))
        .route("/api/items/{id}/remove-file", post(remove_file))
        .route("/api/sources", get(list_sources))
        .route("/api/sources/{id}", post(update_source).delete(delete_source))
        .route("/api/sources/{id}/check", post(check_source))
        .route("/api/probe", post(probe))
        .route("/api/add", post(add))
        .route("/api/gallery", post(gallery))
        .route("/api/podcasts", get(podcasts))
        .route("/api/jobs", get(list_jobs))
        .route("/api/jobs/clear", post(clear_jobs))
        .route("/api/jobs/{id}/cancel", post(cancel_job))
        .route("/api/torrents", get(torrents_list))
        .route("/api/torrents/status", get(torrents_status))
        .route("/api/torrents/inspect", post(torrents_inspect))
        .route("/api/torrents/add", post(torrents_add))
        .route("/api/torrents/{hash}/pause", post(torrent_pause))
        .route("/api/torrents/{hash}/resume", post(torrent_resume))
        .route("/api/torrents/{hash}", axum::routing::delete(torrent_remove))
        .route("/api/net/ip", get(net_ip))
        .route("/api/scan/test", post(scan_test))
        .route("/torrent/{hash}/{idx}", get(torrent_stream))
        .route("/media/{id}", get(media))
        .route("/media/{id}/sub/{n}", get(subtitle))
        .with_state(app)
}

async fn info(State(app): State<App>) -> R {
    let s = app.settings();
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "port": app.port,
        "lan": app.lan_url(),
        "data_dir": app.data.to_string_lossy(),
        "media_dir": s.media_dir,
        "tools": app.versions.lock().unwrap().clone(),
        "bundled": app.tools.bundled,
        "storage_bytes": app.db.storage_bytes(),
    })))
}

async fn get_settings(State(app): State<App>) -> R {
    Ok(Json(serde_json::to_value(app.settings())?))
}

async fn save_settings(State(app): State<App>, Json(mut s): Json<Settings>) -> R {
    if s.media_dir.trim().is_empty() {
        s.media_dir = app.settings().media_dir;
    }
    std::fs::create_dir_all(&s.media_dir).map_err(|e| anyhow::anyhow!("Can't use that download folder: {e}"))?;
    if s.presets.is_empty() {
        s.presets = Settings::default().presets;
    }
    app.db.save_settings(&s)?;
    *app.settings.write().unwrap() = s.clone();
    Ok(Json(serde_json::to_value(s)?))
}

async fn list_items(State(app): State<App>, Query(q): Query<ItemQuery>) -> R {
    Ok(Json(serde_json::to_value(app.db.items(&q)?)?))
}

async fn get_item(State(app): State<App>, Path(id): Path<i64>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    Ok(Json(serde_json::to_value(it)?))
}

async fn next_item(State(app): State<App>, Path(id): Path<i64>) -> R {
    Ok(Json(serde_json::to_value(app.db.next_item(id))?))
}

#[derive(Deserialize)]
struct PlayQ { refresh: Option<bool> }

async fn play(State(app): State<App>, Path(id): Path<i64>, Query(q): Query<PlayQ>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    app.db.touch_played(id);
    if it.status == "done" && std::path::Path::new(&it.file).exists() {
        let subs: Vec<Value> = it.subs.as_array().cloned().unwrap_or_default().iter().enumerate()
            .map(|(n, s)| json!({ "lang": s["lang"], "src": format!("/media/{id}/sub/{n}") }))
            .collect();
        prefetch_next(&app, id);
        return Ok(Json(json!({ "local": true, "src": format!("/media/{id}"), "subs": subs, "audio": it.is_audio })));
    }
    if it.status == "done" {
        app.db.clear_file(id); // file was moved or deleted outside the app
    }
    if let Some(rest) = it.url.strip_prefix("torrent:") {
        if app.torrents.blocked.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(anyhow::anyhow!("Kill switch: connect your VPN to stream torrents").into());
        }
        if it.status == "error" {
            return Err(anyhow::anyhow!(it.error.clone()).into());
        }
        prefetch_next(&app, id);
        return Ok(Json(json!({ "local": false, "src": format!("/torrent/{rest}"), "subs": [], "audio": it.is_audio, "caching": true, "torrent": true })));
    }
    let src = stream_url(&app, id, &it.url, it.is_audio, q.refresh.unwrap_or(false)).await?;
    let s = app.settings();
    let mut caching = false;
    if s.cache_on_play && !app.jobs.active_for(id) {
        let preset = if !it.preset.is_empty() { it.preset.clone() } else if it.is_audio { "audio".into() } else { s.default_preset.clone() };
        caching = jobs::enqueue_download(&app, id, &preset).is_some();
    } else if app.jobs.active_for(id) {
        caching = true;
    }
    prefetch_next(&app, id);
    Ok(Json(json!({ "local": false, "src": src, "subs": [], "audio": it.is_audio, "caching": caching })))
}

/// Resolved stream links are kept for a few hours so reopening a video is instant.
async fn stream_url(app: &App, id: i64, url: &str, audio: bool, refresh: bool) -> anyhow::Result<String> {
    if !refresh {
        if let Some((u, t)) = app.streams.lock().unwrap().get(&id) {
            if t.elapsed() < Duration::from_secs(3 * 3600) {
                return Ok(u.clone());
            }
        }
    }
    let u = ytdlp::resolve(app, url, audio).await?;
    app.streams.lock().unwrap().insert(id, (u.clone(), Instant::now()));
    Ok(u)
}

fn prefetch_next(app: &App, id: i64) {
    let app = app.clone();
    tokio::spawn(async move {
        if let Some(n) = app.db.next_item(id) {
            if n.status != "done" && !n.url.starts_with("torrent:") && !app.streams.lock().unwrap().contains_key(&n.id) {
                let _ = stream_url(&app, n.id, &n.url, n.is_audio, false).await;
            }
        }
    });
}

#[derive(Deserialize)]
struct ProgressB { position: f64, duration: Option<f64>, watched: Option<bool> }

async fn progress(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<ProgressB>) -> R {
    app.db.set_progress(id, b.position, b.duration);
    if let Some(w) = b.watched {
        app.db.set_watched(&[id], w);
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
struct PresetB { preset: Option<String> }

async fn download_item(State(app): State<App>, Path(id): Path<i64>, body: Option<Json<PresetB>>) -> R {
    let p = body.map(|b| b.0.preset.unwrap_or_default()).unwrap_or_default();
    Ok(Json(json!({ "job": jobs::enqueue_download(&app, id, &p) })))
}

fn remove_files(it: &crate::db::Item) {
    if !it.file.is_empty() {
        let _ = std::fs::remove_file(&it.file);
    }
    for s in it.subs.as_array().into_iter().flatten() {
        if let Some(p) = s["path"].as_str() {
            let _ = std::fs::remove_file(p);
        }
    }
}

async fn remove_file(State(app): State<App>, Path(id): Path<i64>) -> R {
    if let Some(it) = app.db.item(id) {
        remove_files(&it);
        app.db.clear_file(id);
    }
    Ok(Json(json!({ "ok": true })))
}

async fn delete_item(State(app): State<App>, Path(id): Path<i64>) -> R {
    if let Some(it) = app.db.item(id) {
        remove_files(&it);
        app.db.delete_item(id);
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct BulkB { ids: Vec<i64>, action: String, preset: Option<String> }

async fn bulk(State(app): State<App>, Json(b): Json<BulkB>) -> R {
    let mut n = 0;
    match b.action.as_str() {
        "download" => {
            let p = b.preset.unwrap_or_default();
            for id in &b.ids {
                if jobs::enqueue_download(&app, *id, &p).is_some() { n += 1; }
            }
        }
        "watched" | "unwatched" => {
            app.db.set_watched(&b.ids, b.action == "watched");
            n = b.ids.len();
        }
        "remove-file" => {
            for id in &b.ids {
                if let Some(it) = app.db.item(*id) { remove_files(&it); app.db.clear_file(*id); n += 1; }
            }
        }
        "delete" => {
            for id in &b.ids {
                if let Some(it) = app.db.item(*id) { remove_files(&it); app.db.delete_item(*id); n += 1; }
            }
        }
        _ => return Err(anyhow::anyhow!("unknown action").into()),
    }
    Ok(Json(json!({ "count": n })))
}

async fn list_sources(State(app): State<App>) -> R {
    Ok(Json(serde_json::to_value(app.db.sources()?)?))
}

async fn update_source(State(app): State<App>, Path(id): Path<i64>, Json(v): Json<Value>) -> R {
    app.db.update_source(id, &v)?;
    Ok(Json(serde_json::to_value(app.db.source(id))?))
}

#[derive(Deserialize)]
struct DelQ { files: Option<bool> }

async fn delete_source(State(app): State<App>, Path(id): Path<i64>, Query(q): Query<DelQ>) -> R {
    if let Some(t) = app.db.torrent_for_source(id) {
        torrent::remove(&app, &t.hash, q.files.unwrap_or(false)).await?;
        return Ok(Json(json!({ "ok": true })));
    }
    let items = app.db.delete_source(id)?;
    if q.files.unwrap_or(false) {
        items.iter().for_each(remove_files);
    }
    Ok(Json(json!({ "ok": true })))
}

async fn check_source(State(app): State<App>, Path(id): Path<i64>) -> R {
    let n = jobs::check_source(&app, id).await?;
    Ok(Json(json!({ "new": n })))
}

#[derive(Deserialize)]
struct ProbeB { url: String, limit: Option<u32> }

async fn probe(State(app): State<App>, Json(b): Json<ProbeB>) -> R {
    if b.url.contains("open.spotify.com") {
        return Err(anyhow::anyhow!("spotify").into());
    }
    let p = ytdlp::probe(&app, &b.url, b.limit).await?;
    // Mark what's already in the library so the list can show it.
    let mut v = serde_json::to_value(&p)?;
    if let Some(arr) = v["entries"].as_array_mut() {
        for e in arr {
            let have = e["url"].as_str().map_or(false, |u| app.db.has_url(u));
            e["in_library"] = json!(have);
        }
    }
    Ok(Json(v))
}

#[derive(Deserialize)]
struct AddB {
    source_url: String,
    title: String,
    kind: String,
    #[serde(default)] thumb: String,
    entries: Vec<Entry>,
    #[serde(default)] selected: Vec<String>,
    #[serde(default)] download: bool,
    #[serde(default)] preset: String,
    #[serde(default)] follow: bool,
    #[serde(default)] auto_max: Option<i64>,
}

async fn add(State(app): State<App>, Json(b): Json<AddB>) -> R {
    let kind = if b.kind == "single" { "playlist" } else { b.kind.as_str() };
    let sid = app.db.upsert_source(&b.source_url, &b.title, kind, &b.thumb)?;
    let mut patch = json!({});
    if b.follow { patch["follow"] = json!(true); }
    if let Some(n) = b.auto_max { patch["auto_max"] = json!(n); }
    if !b.preset.is_empty() && b.follow { patch["preset"] = json!(b.preset); }
    app.db.update_source(sid, &patch)?;

    let selected: std::collections::HashSet<&str> = b.selected.iter().map(String::as_str).collect();
    let (mut added, mut queued) = (0, 0);
    // With follow on, everything listed is remembered (so it won't be re-downloaded as "new"),
    // but only the selected entries go into the library view as wanted.
    for e in &b.entries {
        let pick = selected.is_empty() || selected.contains(e.url.as_str());
        if !pick && !b.follow { continue; }
        let (id, new) = app.db.insert_item(sid, e)?;
        if new { added += 1; }
        if pick && b.download {
            let preset = if !b.preset.is_empty() { b.preset.clone() } else if e.audio { "audio".into() } else { String::new() };
            if jobs::enqueue_download(&app, id, &preset).is_some() { queued += 1; }
        }
    }
    if b.follow { app.db.touch_source(sid); }
    Ok(Json(json!({ "source": sid, "added": added, "queued": queued })))
}

#[derive(Deserialize)]
struct UrlB { url: String }

async fn gallery(State(app): State<App>, Json(b): Json<UrlB>) -> R {
    Ok(Json(json!({ "job": jobs::enqueue_gallery(&app, b.url.trim()) })))
}

#[derive(Deserialize)]
struct SearchQ { q: String }

async fn podcasts(State(app): State<App>, Query(q): Query<SearchQ>) -> R {
    Ok(Json(ytdlp::podcast_search(&app, &q.q).await?))
}

async fn list_jobs(State(app): State<App>) -> R {
    let mut l = app.jobs.snapshot();
    l.reverse();
    Ok(Json(serde_json::to_value(l)?))
}

async fn clear_jobs(State(app): State<App>) -> R {
    app.jobs.clear_finished();
    Ok(Json(json!({ "ok": true })))
}

async fn cancel_job(State(app): State<App>, Path(id): Path<u64>) -> R {
    if let Some(item) = app.jobs.cancel(id) {
        if app.db.item(item).map_or(false, |i| i.status == "queued") {
            app.db.set_status(item, "remote", None, "");
        }
    }
    Ok(Json(json!({ "ok": true })))
}

async fn serve(path: &str, req: Request, download_name: Option<String>) -> Response {
    match ServeFile::new(path).oneshot(req).await {
        Ok(res) => {
            let mut res = res.map(Body::new);
            if let Some(name) = download_name {
                let ascii: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || " .-_[]()".contains(c) { c } else { '_' }).collect();
                if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{ascii}\"")) {
                    res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
                }
            }
            res
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn media(State(app): State<App>, Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>, req: Request) -> Response {
    let Some(it) = app.db.item(id).filter(|i| !i.file.is_empty()) else { return StatusCode::NOT_FOUND.into_response() };
    let name = q.contains_key("dl").then(|| {
        std::path::Path::new(&it.file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "video.mp4".into())
    });
    serve(&it.file, req, name).await
}

async fn subtitle(State(app): State<App>, Path((id, n)): Path<(i64, usize)>, req: Request) -> Response {
    let path = app.db.item(id).and_then(|i| i.subs.get(n).and_then(|s| s["path"].as_str().map(String::from)));
    match path {
        Some(p) => serve(&p, req, None).await,
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// ---------------- torrents & protection ----------------

async fn torrents_list(State(app): State<App>) -> R {
    Ok(Json(torrent::list(&app)))
}

async fn torrents_status(State(app): State<App>) -> R {
    let mut v = torrent::status(&app);
    v["scanner_ok"] = json!(protect::scanner_available().await);
    Ok(Json(v))
}

#[derive(Deserialize)]
struct InspectB { url: Option<String>, file: Option<String> }

async fn torrents_inspect(State(app): State<App>, Json(b): Json<InspectB>) -> R {
    Ok(Json(torrent::inspect(&app, b.url, b.file).await?))
}

#[derive(Deserialize)]
struct TAddB { hash: String, files: Vec<usize> }

async fn torrents_add(State(app): State<App>, Json(b): Json<TAddB>) -> R {
    Ok(Json(torrent::add(&app, &b.hash, b.files).await?))
}

async fn torrent_pause(State(app): State<App>, Path(hash): Path<String>) -> R {
    torrent::set_paused(&app, &hash, true).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn torrent_resume(State(app): State<App>, Path(hash): Path<String>) -> R {
    torrent::set_paused(&app, &hash, false).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn torrent_remove(State(app): State<App>, Path(hash): Path<String>, Query(q): Query<DelQ>) -> R {
    torrent::remove(&app, &hash, q.files.unwrap_or(false)).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn net_ip(State(app): State<App>) -> R {
    Ok(Json(protect::public_ip(&app).await))
}

/// Writes the harmless EICAR test string to prove the virus scanner and quarantine work.
async fn scan_test(State(app): State<App>) -> R {
    let dir = app.data.join("scan-test");
    std::fs::create_dir_all(&dir)?;
    let p = dir.join("eicar-test.com.txt");
    let eicar = concat!("X5O!P%@AP[4\\PZX54(P^)7CC)7}$", "EICAR-STANDARD-ANTIVIRUS-TEST-FILE!$H+H*");
    // Real-time protection (e.g. Defender) may remove the file the moment it's written — that's a pass too.
    if std::fs::write(&p, eicar).is_err() {
        return Ok(Json(json!({ "result": "ok", "msg": "Working: real-time protection blocked the test file instantly" })));
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    if !p.exists() {
        protect::log(&app, "test", "Scanner test OK: real-time protection removed the test file instantly");
        return Ok(Json(json!({ "result": "ok", "msg": "Working: real-time protection removed the test file instantly" })));
    }
    let res = match protect::scan(&p).await {
        protect::Scan::Clean => json!({ "result": "clean", "msg": "Scanner ran but didn't flag the test file." }),
        protect::Scan::Threat(t) => {
            let action = protect::neutralize(&app, &p);
            protect::log(&app, "test", &format!("Scanner test OK: {t} — {action}"));
            json!({ "result": "ok", "msg": format!("Working: {t}") })
        }
        protect::Scan::Unavailable(w) => json!({ "result": "unavailable", "msg": w }),
    };
    let _ = std::fs::remove_file(&p);
    Ok(Json(res))
}

fn mime_for(path: &str) -> &'static str {
    match protect::ext_of(path).as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "ts" => "video/mp2t",
        "mp3" => "audio/mpeg",
        "m4a" | "m4b" | "aac" => "audio/mp4",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// Stream a file straight out of a torrent while it downloads (pieces are fetched in playback order).
async fn torrent_stream(State(app): State<App>, Path((hash, idx)): Path<(String, usize)>, req: Request) -> Response {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    if app.torrents.blocked.load(std::sync::atomic::Ordering::Relaxed) {
        return (StatusCode::FORBIDDEN, "Kill switch: VPN not connected").into_response();
    }
    let Some(sess) = app.torrents.session.get().cloned() else { return StatusCode::SERVICE_UNAVAILABLE.into_response() };
    let Ok(id) = <librqbit::dht::Id20 as std::str::FromStr>::from_str(&hash) else { return StatusCode::BAD_REQUEST.into_response() };
    let Some(h) = sess.get(librqbit::api::TorrentIdOrHash::Hash(id)) else { return StatusCode::NOT_FOUND.into_response() };
    let name = h.with_metadata(|m| m.file_infos.get(idx).map(|f| f.relative_filename.to_string_lossy().to_string())).ok().flatten().unwrap_or_default();
    let mut stream = match h.clone().stream(idx).await {
        Ok(s) => s,
        Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    };
    let len = stream.len();
    let (start, end) = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok())
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| {
            let (a, b) = r.split_once('-')?;
            if a.is_empty() {
                let n: u64 = b.parse().ok()?;
                Some((len.saturating_sub(n), len.saturating_sub(1)))
            } else {
                let a: u64 = a.parse().ok()?;
                let b: u64 = if b.is_empty() { len.saturating_sub(1) } else { b.parse().ok()? };
                Some((a, b.min(len.saturating_sub(1))))
            }
        })
        .map(|(a, b)| (a, b, true))
        .map(|(a, b, _)| (Some(a), b))
        .unwrap_or((None, len.saturating_sub(1)));
    let from = start.unwrap_or(0);
    if from >= len && len > 0 {
        return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{len}"))]).into_response();
    }
    if from > 0 && stream.seek(std::io::SeekFrom::Start(from)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let count = end + 1 - from;
    let body = Body::from_stream(tokio_util::io::ReaderStream::with_capacity(stream.take(count), 256 * 1024));
    let mut res = Response::new(body);
    *res.status_mut() = if start.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
    let hd = res.headers_mut();
    hd.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime_for(&name)));
    hd.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    hd.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
    if start.is_some() {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {from}-{end}/{len}")) { hd.insert(header::CONTENT_RANGE, v); }
    }
    res
}

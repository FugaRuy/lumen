//! HTTP API and file serving for the web interface.
use crate::{addons, auth::{self, Local}, media, db::{Entry, ItemQuery, Settings}, jobs, protect, tools, torrent, ytdlp, App};
use axum::{
    body::Body,
    extract::{Extension, Path, Query, Request, State},
    http::{header, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use tower::ServiceExt;
use tower_http::services::ServeFile;

pub struct ApiErr(anyhow::Error);
impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({ "error": crate::words::clear(&self.0.to_string()) }))).into_response()
    }
}
impl<E: Into<anyhow::Error>> From<E> for ApiErr {
    fn from(e: E) -> Self { ApiErr(e.into()) }
}
pub type R = Result<Json<Value>, ApiErr>;

/// The pages of the PC version. The phone app draws its own screens, so they aren't in it.
#[cfg(not(target_os = "android"))]
fn pages() -> Router<App> {
    const INDEX: &str = include_str!("../web/index.html");
    const MANIFEST: &str = include_str!("../web/manifest.json");
    const ICON: &str = include_str!("../web/icon.svg");
    const MANGA_JS: &str = include_str!("../web/manga.js");
    const TRACK_JS: &str = include_str!("../web/track.js");
    Router::new()
        .route("/", get(|| async { Html(INDEX) }))
        .route("/manifest.json", get(|| async { ([(header::CONTENT_TYPE, "application/manifest+json")], MANIFEST) }))
        .route("/manga.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], MANGA_JS) }))
        .route("/track.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], TRACK_JS) }))
        .route("/icon.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "max-age=86400")], ICON) }))
}
#[cfg(target_os = "android")]
fn pages() -> Router<App> { Router::new() }

pub fn router(app: App) -> Router {
    pages()
        .route("/api/info", get(info))
        .route("/api/settings", get(get_settings).post(save_settings))
        .route("/api/items", get(list_items))
        .route("/api/items/bulk", post(bulk))
        .route("/api/items/{id}", get(get_item).delete(delete_item))
        .route("/api/items/{id}/play", post(play))
        .route("/api/items/{id}/source", post(native_source))
        .route("/api/items/{id}/next", get(next_item))
        .route("/api/items/{id}/progress", post(progress))
        .route("/api/items/{id}/download", post(download_item))
        .route("/api/items/{id}/remove-file", post(remove_file))
        .route("/api/items/{id}/sitesubs", get(site_subs))
        .route("/api/items/{id}/keyframe", get(keyframe))
        .route("/api/sources", get(list_sources))
        .route("/api/sources/{id}", post(update_source).delete(delete_source))
        .route("/api/sources/{id}/check", post(check_source))
        .route("/api/probe", post(probe))
        .route("/api/add", post(add))
        .route("/api/gallery", post(gallery))
        .route("/api/podcasts/file", post(podcast_file))
        .route("/api/podcasts", get(podcasts))
        .route("/api/jobs", get(list_jobs))
        .route("/api/jobs/clear", post(clear_jobs))
        .route("/api/jobs/{id}/cancel", post(cancel_job))
        .route("/api/jobs/{id}/pause", post(pause_job))
        .route("/api/jobs/{id}/resume", post(resume_job))
        .route("/api/jobs/{id}/retry", post(retry_job))
        .route("/api/jobs/all/{action}", post(jobs_all))
        .route("/api/export", get(export_profiles).post(export_start))
        .route("/api/clip", post(crate::clips::post))
        .route("/api/ears", post(crate::ears::post))
        .route("/api/ears/{id}", get(crate::ears::text))
        .route("/api/eyes", post(crate::eyes::post))
        .route("/api/eyes/page", post(crate::eyes::try_page).layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024)))
        .route("/api/export/job/{id}/file", get(export_file))
        .route("/api/storage", get(storage))
        .route("/api/storage/here", get(storage_here))
        .route("/api/manga/check", get(site_check_state).post(site_check_open))
        .route("/api/manga/check/passed", post(site_check_passed))
        .route("/api/manga/import/mihon", post(mihon_import).layer(axum::extract::DefaultBodyLimit::max(256 * 1024 * 1024)))
        .route("/api/track", get(track_home))
        .route("/api/track/search", get(track_search))
        .route("/api/track/links/{source}", get(track_links))
        .route("/api/track/links", post(track_link_add))
        .route("/api/track/link/{id}", post(track_link_edit).delete(track_link_del))
        .route("/api/track/link/{id}/refresh", post(track_link_refresh))
        .route("/api/track/anilist/token", post(track_anilist_token))
        .route("/api/track/trakt/pull", post(track_trakt_pull))
        .route("/api/track/sync", post(track_sync))
        .route("/api/track/{svc}/keys", post(track_keys))
        .route("/api/track/{svc}/connect", post(track_connect))
        .route("/api/track/{svc}/disconnect", post(track_disconnect))
        .route("/api/track/{svc}/callback", get(track_callback))
        .route("/api/import/videos", post(import_videos))
        .route("/api/storage/clean", post(storage_clean))
        .route("/api/cookies", post(cookies_set).delete(cookies_clear))
        .route("/api/read/home", get(read_home))
        .route("/api/read/search", get(read_search))
        .route("/api/read/add", post(read_add))
        .route("/api/read/import", post(read_import))
        .route("/api/read/shelf/{id}", get(read_shelf))
        .route("/api/read/download", post(read_download))
        .route("/api/read/export", post(read_export))
        .route("/api/read/exports/{name}", get(read_export_file))
        .route("/api/read/item/{id}/info", get(read_info))
        .route("/api/read/item/{id}/cover", get(read_cover))
        .route("/api/read/item/{id}/marks", get(crate::reading::marks_get).post(crate::reading::marks_set))
        .route("/api/read/item/{id}/marks/{mark}", axum::routing::delete(crate::reading::marks_drop))
        .route("/api/read/item/{id}/find", get(crate::reading::find_get))
        .route("/api/read/word", get(crate::reading::word_get))
        .route("/api/read/item/{id}/page/{n}", get(read_page))
        .route("/api/read/item/{id}/f/{*path}", get(read_file))
        .route("/api/catalogs", get(catalogs_list).post(catalogs_add))
        .route("/api/catalogs/{id}", axum::routing::delete(catalogs_remove))
        .route("/api/catalogs/open", get(catalogs_open))
        .route("/api/reveal", post(reveal))
        .route("/api/discover/have/{id}", get(discover_have))
        .route("/api/discover/seen", post(discover_seen))
        .route("/api/yt/home", get(yt_home))
        .route("/api/yt/subs", get(yt_subs_feed))
        .route("/api/yt/subs/list", get(yt_subs_list))
        .route("/api/yt/subscribe", post(yt_subscribe))
        .route("/api/yt/history", get(yt_history))
        .route("/api/yt/phone", get(|State(app): State<App>| async move { Json(json!({ "items": crate::yt::on_phone(&app), "next": null })) }))
        .route("/api/yt/test", get(yt_test))
        .route("/api/news", get(news_list))
        .route("/api/news/check", post(news_check))
        .route("/api/yt/search", get(yt_search))
        .route("/api/yt/suggest", get(yt_suggest))
        .route("/api/yt/video/{id}", get(yt_video))
        .route("/api/yt/channel/{id}", get(yt_channel))
        .route("/api/yt/playlist/{id}", get(yt_playlist))
        .route("/api/yt/open", post(yt_open))
        .route("/api/yt/sponsor/{id}", get(yt_sponsor))
        .route("/api/yt/caption/{id}/{key}", get(yt_caption))
        .route("/api/ytm/home", get(ytm_home))
        .route("/api/ytm/browse/{id}", get(ytm_browse))
        .route("/api/ytm/radio/{id}", get(ytm_radio))
        .route("/api/ytm/search", get(ytm_search))
        .route("/api/ytm/recent", get(ytm_recent))
        .route("/api/ytm/foryou", get(ytm_foryou))
        .route("/api/ytm/taste", post(ytm_taste))
        .route("/api/ytm/artists", get(ytm_artists))
        .route("/api/ytm/albums", get(ytm_albums))
        .route("/api/ytm/moods", get(ytm_moods))
        .route("/api/ytm/mood", get(ytm_mood))
        .route("/api/ytm/account", get(ytm_account))
        .route("/api/music/like", post(music_like))
        .route("/api/music", get(music_home))
        .route("/api/music/search", get(music_search))
        .route("/api/music/add", post(music_add))
        .route("/api/music/download", post(music_download))
        .route("/api/music/import", post(music_import))
        .route("/api/music/forget/{id}", post(music_forget))
        .route("/api/music/lyrics/{id}", get(music_lyrics))
        .route("/api/music/cover/{id}", get(music_cover))
        .route("/api/items/{id}/song", get(crate::songs::get).post(crate::songs::set))
        .route("/api/own-cover/{id}/{n}", get(crate::songs::cover))
        .route("/api/cover/i/{id}", get(cover_item))
        .route("/api/cover/s/{id}", get(cover_source))
        .route("/api/playlists", get(playlists_list).post(playlist_new))
        .route("/api/playlists/file", post(playlist_from))
        .route("/api/playlists/{id}/file", get(playlist_file))
        .route("/api/playlists/{id}", get(playlist_get).post(playlist_edit).delete(playlist_del))
        .route("/api/torrents", get(torrents_list))
        .route("/api/torrents/status", get(torrents_status))
        .route("/api/torrents/inspect", post(torrents_inspect))
        .route("/api/torrents/add", post(torrents_add))
        .route("/api/torrents/{hash}/pause", post(torrent_pause))
        .route("/api/torrents/{hash}/resume", post(torrent_resume))
        .route("/api/torrents/{hash}/rest", post(torrent_rest))
        .route("/api/torrents/{hash}/again", post(|State(app): State<App>, Path(hash): Path<String>| async move { Json(json!({ "count": torrent::once_more(&app, &hash) })) }))
        .route("/api/torrents/{hash}/forget", post(|State(app): State<App>, Path(hash): Path<String>| async move { torrent::never_mind(&app, &hash); Json(json!({ "ok": true })) }))
        .route("/api/torrents/{hash}", axum::routing::delete(torrent_remove))
        .route("/api/net/ip", get(net_ip))
        .route("/api/scan/test", post(scan_test))
        .route("/torrent/{hash}/{idx}", get(torrent_stream))
        .route("/stream/yt/{token}", get(yt_proxy))
        .route("/stream/{id}", get(stream_media))
        .route("/subs/{id}/{key}", get(subs_vtt))
        .route("/subs/live/{sid}/{key}", get(subs_live))
        .route("/media/{id}", get(media))
        .route("/media/{id}/sub/{n}", get(subtitle))
        .route("/api/addons", get(addons_list).post(addons_add))
        .route("/api/addons/{id}", axum::routing::delete(addons_remove))
        .route("/api/discover", get(discover))
        .route("/api/pick", get(crate::pick::get))
        .route("/api/story/{typ}/{id}", get(crate::story::get))
        .route("/api/story-of/{id}", get(crate::story::of_source))
        .route("/api/discover/search", get(discover_search))
        .route("/api/discover/meta/{typ}/{id}", get(discover_meta))
        .route("/api/discover/streams/{typ}/{id}", get(discover_streams))
        .route("/api/discover/take", post(discover_take))
        .route("/api/discover/ready", post(discover_ready))
        .route("/api/discover/bulk", post(discover_bulk))
        .route("/api/discover/subtitles/{typ}/{id}", get(discover_subs))
        .route("/api/items/{id}/subs", get(subs_find).post(subs_do))
        .route("/api/discover/follow", get(follows_list).post(discover_follow))
        .route("/api/discover/next-ahead", post(discover_next_ahead))
        .route("/api/whoami", get(whoami))
        .route("/api/app/show", post(app_show))
        .route("/api/pair", post(pair))
        .route("/api/pair/start", post(pair_start))
        .route("/api/devices", get(devices))
        .route("/api/devices/{id}", axum::routing::delete(device_remove))
        .route("/api/tools/ytdlp/latest", get(ytdlp_latest))
        .route("/api/tools/ytdlp/update", post(ytdlp_update))
        .route("/api/tools/ytdlp/builtin", post(ytdlp_builtin))
        .merge(crate::manga::routes())
        .merge(crate::ext::routes())
        .merge(crate::connect::routes())
        .merge(crate::probe::routes())
        .merge(crate::skip::routes())
        .merge(crate::cast::routes())
        .merge(crate::ytmore::routes())
        .merge(crate::update::routes())
        .layer(axum::middleware::from_fn_with_state(app.clone(), auth::guard))
        .with_state(app)
}

async fn info(State(app): State<App>) -> R {
    let a = app.clone();
    let kept = tokio::task::spawn_blocking(move || crate::export::library_bytes(&a)).await.unwrap_or(0);
    let s = app.settings();
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "port": app.port,
        "lan": app.lan_url(),
        "data_dir": app.data.to_string_lossy(),
        "media_dir": s.media_dir,
        "tools": app.versions.lock().clone(),
        "bundled": app.tools.bundled,
        "storage_bytes": kept,
    })))
}

async fn get_settings(State(app): State<App>) -> R {
    Ok(Json(serde_json::to_value(app.settings())?))
}

async fn save_settings(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(mut s): Json<Settings>) -> R {
    let cur = app.settings();
    if !local {
        // From a phone, only everyday preferences can change. Folders, presets (raw yt-dlp
        // options), phone access and all protection settings can only be changed on the PC.
        let keep = cur.clone();
        s = Settings {
            default_preset: s.default_preset, subtitles: s.subtitles, sub_langs: s.sub_langs,
            sponsorblock: s.sponsorblock, calm_titles: s.calm_titles, show_dislikes: s.show_dislikes, sb_categories: s.sb_categories, embed_meta: s.embed_meta,
            concurrency: s.concurrency, cache_on_play: s.cache_on_play, wifi_only: s.wifi_only, check_hours: s.check_hours, follow_download: s.follow_download,
            notify_shows: s.notify_shows, notify_podcasts: s.notify_podcasts, notify_videos: s.notify_videos, notify_chapters: s.notify_chapters, notify_closed: s.notify_closed,
            autoplay_next: s.autoplay_next, seed_mode: s.seed_mode, seed_ratio: s.seed_ratio,
            prefer_dub: s.prefer_dub, auto_subs: s.auto_subs, stream_profile: s.stream_profile, pref_quality: s.pref_quality, mobile_quality: s.mobile_quality, prefer_dual: s.prefer_dual, max_size_gb: s.max_size_gb,
            music_format: s.music_format,
            manga_update_hours: s.manga_update_hours, manga_skip_completed: s.manga_skip_completed, manga_auto_dl: s.manga_auto_dl,
            manga_ahead: s.manga_ahead, manga_delete_read: s.manga_delete_read, manga_cbz: s.manga_cbz, manga_cache_mb: s.manga_cache_mb, manga_nsfw: s.manga_nsfw,
            ..keep
        };
    }
    if s.media_dir.trim().is_empty() {
        s.media_dir = cur.media_dir.clone();
    }
    std::fs::create_dir_all(&s.media_dir).map_err(|e| anyhow::anyhow!("Can't use that download folder: {e}"))?;
    if s.presets.is_empty() {
        s.presets = Settings::default().presets;
    }
    app.db.save_settings(&s)?;
    *app.settings.write() = s.clone();
    let net_changed = cur.killswitch != s.killswitch || cur.vpn_adapter != s.vpn_adapter || cur.proxy_url != s.proxy_url
        || cur.blocklist_url != s.blocklist_url || cur.upnp != s.upnp || cur.peer_limit != s.peer_limit
        || cur.dl_limit_kb != s.dl_limit_kb || cur.ul_limit_kb != s.ul_limit_kb || cur.torrent_dir != s.torrent_dir
        || cur.stream_profile != s.stream_profile;
    if net_changed {
        // Apply right away: the engine restarts with the new protection settings.
        tokio::spawn(torrent::start(app.clone()));
    }
    let mut v = serde_json::to_value(s)?;
    v["restarted_torrents"] = json!(net_changed);
    Ok(Json(v))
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

#[derive(Deserialize, Default)]
struct PlayB {
    /// Codecs this screen can play (sent by the player).
    #[serde(default)] caps: Vec<String>,
    /// Audio track chosen in the player (None = your preference).
    #[serde(default)] audio: Option<usize>,
}

/// Local files and torrents: look inside, pick audio + subtitles, and decide how to play.
async fn smart_play(app: &App, it: &crate::db::Item, input: &str, b: &PlayB) -> anyhow::Result<Value> {
    let info = media::probe(app, input).await?;
    let set = app.settings();
    let caps: Vec<String> = if b.caps.is_empty() { ["h264", "aac", "mp3"].map(String::from).to_vec() } else { b.caps.clone() };
    let audio_n = b.audio.unwrap_or_else(|| media::pick_audio(&info, set.prefer_dub));
    let mode = media::decide(&info, &caps, audio_n, input);
    let direct_src = if it.status == "done" { format!("/media/{}", it.id) } else { format!("/torrent/{}", it.url.trim_start_matches("torrent:")) };
    let src = if mode == "direct" { direct_src } else {
        format!("/stream/{}?a={audio_n}&m={mode}&caps={}", it.id, caps.join(","))
    };
    let subs = media::subtitle_list(app, it, Some(&info)).await;
    // Start reading subtitles out of the file now, so they're ready when you turn them on.
    if it.status == "done" && subs.iter().any(|s| s["key"].as_str().is_some_and(|k| k.starts_with('e'))) {
        let (app2, it2, input2, info2) = (app.clone(), it.clone(), input.to_string(), info.clone());
        tokio::spawn(async move { if let Err(e) = media::extract_embedded(&app2, &it2, &input2, &info2).await { eprintln!("subtitles for {}: {e:#}", it2.id); } });
    }
    let default_sub = if set.auto_subs { subs.iter().find(|s| s["eng"] == true && s["forced"] != true).or(subs.iter().find(|s| s["eng"] == true)).map(|s| s["key"].clone()) } else { None };
    let audio: Vec<Value> = info["audio"].as_array().cloned().unwrap_or_default().into_iter().map(|a| {
        let lang = a["lang"].as_str().unwrap_or("").to_string();
        let title = a["title"].as_str().unwrap_or("").to_string();
        let lname = media::lang_name(&lang);
        let name = if title.is_empty() { if lang.is_empty() { format!("Track {}", a["n"].as_u64().unwrap_or(0) + 1) } else { lname } } else { format!("{title} · {lname}") };
        json!({ "n": a["n"], "label": name, "eng": media::is_english(&lang, &title), "codec": a["codec"] })
    }).collect();
    Ok(json!({
        "local": it.status == "done", "torrent": it.url.starts_with("torrent:"), "caching": it.status != "done",
        "src": src, "mode": mode, "duration": info["duration"], "audio": it.is_audio || info["video"].is_null(),
        "audio_tracks": audio, "audio_n": audio_n, "subs": subs, "default_sub": default_sub, "video": info["video"],
    }))
}

async fn play(State(app): State<App>, Path(id): Path<i64>, Query(q): Query<PlayQ>, body: Option<Json<PlayB>>) -> R {
    let b = body.map(|j| j.0).unwrap_or_default();
    let mut it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    if media::input_for(&app, &it).is_none() { it = crate::lists::real(&app, it).await?; }
    app.db.touch_played(id);
    let torrent_blocked = it.url.starts_with("torrent:") && it.status != "done" && app.torrents.blocked.load(std::sync::atomic::Ordering::Relaxed);
    if torrent_blocked {
        return Err(anyhow::anyhow!("Kill switch: connect your VPN to stream torrents").into());
    }
    if it.status == "error" && it.url.starts_with("torrent:") {
        return Err(anyhow::anyhow!(it.error.clone()).into());
    }
    if let Some(input) = media::input_for(&app, &it) {
        prefetch_next(&app, id);
        match smart_play(&app, &it, &input, &b).await {
            Ok(v) => return Ok(Json(v)),
            Err(e) => eprintln!("smart play failed for {id}: {e:#}"),
        }
        // Fall back to the plain behaviour below.
        if it.status == "done" && std::path::Path::new(&it.file).exists() {
            let subs: Vec<Value> = it.subs.as_array().cloned().unwrap_or_default().iter().enumerate()
                .map(|(n, s)| json!({ "lang": s["lang"], "src": format!("/media/{id}/sub/{n}") })).collect();
            return Ok(Json(json!({ "local": true, "src": format!("/media/{id}"), "subs": subs, "audio": it.is_audio, "mode": "direct" })));
        }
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
        torrent::again(&app, rest).await?;
        prefetch_next(&app, id);
        return Ok(Json(json!({ "local": false, "src": format!("/torrent/{rest}"), "subs": [], "audio": it.is_audio, "caching": true, "torrent": true, "mode": "direct" })));
    }
    let src = stream_url(&app, id, &it.url, it.is_audio, q.refresh.unwrap_or(false)).await?;
    let s = app.settings();
    let mut caching = false;
    if s.cache_on_play && !watched_only(&it) && !app.jobs.active_for(id) {
        let preset = if !it.preset.is_empty() { it.preset.clone() }
            else if it.section == "music" { crate::music::preset_for(&s.music_format) }
            else if it.is_audio { "audio".into() } else { s.default_preset.clone() };
        caching = jobs::enqueue_download(&app, id, &preset).is_some();
    } else if app.jobs.active_for(id) {
        caching = true;
    }
    prefetch_next(&app, id);
    Ok(Json(json!({ "local": false, "src": src, "subs": [], "audio": it.is_audio, "caching": caching, "mode": "direct" })))
}

// ---------------- YouTube / YouTube Music (no yt-dlp) ----------------

type Q = Query<HashMap<String, String>>;
fn qs<'a>(q: &'a Q, k: &str) -> Option<&'a str> { q.get(k).map(String::as_str).filter(|s| !s.is_empty()) }

async fn yt_home(State(app): State<App>, q: Q) -> R { Ok(Json(crate::yt::home(&app, qs(&q, "next")).await?)) }
async fn yt_subs_feed(State(app): State<App>) -> R { Ok(Json(crate::yt::subscriptions(&app).await?)) }
async fn yt_subs_list(State(app): State<App>) -> R { Ok(Json(crate::yt::subs(&app).await)) }
async fn yt_subscribe(State(app): State<App>, Json(b): Json<Value>) -> R {
    let id = b["id"].as_str().unwrap_or("");
    if !id.starts_with("UC") { return Err(anyhow::anyhow!("That isn't a channel").into()); }
    crate::yt::subscribe(&app, id, b["title"].as_str().unwrap_or(""), b["avatar"].as_str().unwrap_or(""), b["on"] != false);
    Ok(Json(json!({ "ok": true })))
}
async fn news_list(State(app): State<App>) -> R { Ok(Json(json!({ "items": crate::news::list(&app, 200), "unseen": crate::news::unseen(&app) }))) }
/// Looks for new episodes, uploads and chapters now. Answers when the shows and channels are done (manga goes on by itself).
async fn news_check(State(app): State<App>) -> R {
    let before = crate::news::unseen(&app);
    crate::manga::start_update(&app, None, None, false);
    crate::news::check(&app, Default::default(), true).await;
    crate::news::flush(&app);
    Ok(Json(json!({ "new": crate::news::unseen(&app) - before, "manga": crate::manga::updating() })))
}
async fn yt_history(State(app): State<App>) -> R { Ok(Json(json!({ "items": crate::yt::history(&app, 300), "next": null }))) }
async fn yt_search(State(app): State<App>, q: Q) -> R {
    Ok(Json(crate::yt::search(&app, qs(&q, "q").unwrap_or(""), qs(&q, "filter").unwrap_or(""), (qs(&q, "sort").unwrap_or(""), qs(&q, "date").unwrap_or(""), qs(&q, "long").unwrap_or("")), qs(&q, "next")).await?))
}
async fn yt_suggest(State(app): State<App>, q: Q) -> R { Ok(Json(json!(crate::yt::suggestions(&app, qs(&q, "q").unwrap_or("")).await.unwrap_or_default()))) }
async fn yt_video(State(app): State<App>, Path(id): Path<String>) -> R {
    let mut v = crate::yt::watch_next(&app, &id).await?;
    let cid = v["channel_id"].as_str().unwrap_or("").to_string();
    v["subscribed"] = json!(crate::yt::is_subscribed(&app, &cid));
    v["later"] = json!(crate::ytmore::later(&app).iter().any(|x| x["id"] == json!(id)));
    v["downloaded"] = json!(app.db.item_by_url(&format!("https://www.youtube.com/watch?v={id}")).and_then(|i| app.db.item(i)).is_some_and(|i| i.status == "done"));
    Ok(Json(v))
}
async fn yt_channel(State(app): State<App>, Path(id): Path<String>, q: Q) -> R { Ok(Json(crate::yt::channel(&app, &id, qs(&q, "tab").unwrap_or("videos"), qs(&q, "next")).await?)) }
async fn yt_playlist(State(app): State<App>, Path(id): Path<String>, q: Q) -> R { Ok(Json(crate::yt::playlist(&app, &id, qs(&q, "next")).await?)) }
/// A video or song you tap: its library item (made on first play; keeps your place and history).
async fn yt_open(State(app): State<App>, Json(b): Json<Value>) -> R {
    let item = crate::yt::item_for(&app, &b)?;
    // start fetching the stream now, so it's ready when the player asks
    let (a2, id, audio) = (app.clone(), b["id"].as_str().unwrap_or("").to_string(), b["audio"] == true);
    tokio::spawn(async move { let _ = crate::yt::stream(&a2, &id, audio).await; });
    Ok(Json(json!({ "item": item })))
}
async fn yt_test(State(app): State<App>) -> R { Ok(Json(json!(crate::yt::test_play(&app, "jNQXAC9IVRw").await))) }
async fn yt_sponsor(State(app): State<App>, Path(id): Path<String>) -> R { Ok(Json(crate::yt::sponsor_segments(&app, &id).await)) }
async fn yt_caption(State(app): State<App>, Path((id, key)): Path<(String, String)>) -> R { Ok(Json(json!({ "path": crate::yt::caption(&app, &id, &key).await? }))) }
async fn yt_proxy(State(app): State<App>, Path(token): Path<String>, headers: axum::http::HeaderMap) -> Response {
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map(String::from);
    crate::yt::proxy_serve(&app, &token, range.as_deref()).await
}

async fn ytm_home(State(app): State<App>, q: Q) -> R { Ok(Json(crate::yt::music_home(&app, qs(&q, "next")).await?)) }
async fn ytm_browse(State(app): State<App>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> R {
    Ok(Json(match (q.get("next"), q.contains_key("part")) {
        (Some(t), _) => crate::yt::music_more(&app, t).await?,
        (_, true) => crate::yt::music_part(&app, &id).await?,
        _ => crate::yt::music_browse(&app, &id).await?,
    }))
}
async fn ytm_radio(State(app): State<App>, Path(id): Path<String>) -> R { Ok(Json(json!(crate::yt::music_radio(&app, &id).await?))) }
async fn ytm_foryou(State(app): State<App>, q: Q) -> R { Ok(Json(crate::taste::for_you(&app, qs(&q, "fresh").is_some()).await?)) }
async fn ytm_taste(State(app): State<App>, Json(b): Json<Value>) -> R { Ok(Json(crate::taste::change(&app, b["what"].as_str().unwrap_or(""), b["value"].as_str().unwrap_or("")))) }
async fn ytm_artists(State(app): State<App>) -> R { Ok(Json(json!(crate::collection::artists(&app).await))) }
async fn ytm_albums(State(app): State<App>, q: Q) -> R { Ok(Json(json!(crate::collection::albums(&app, qs(&q, "fresh").is_some()).await?))) }
async fn ytm_moods(State(app): State<App>) -> R { Ok(Json(json!(crate::collection::moods(&app).await?))) }
async fn ytm_mood(State(app): State<App>, q: Q) -> R { Ok(Json(crate::yt::music_mood(&app, qs(&q, "params").unwrap_or("")).await?)) }
async fn ytm_account(State(app): State<App>) -> R { Ok(Json(crate::yt::music_account(&app).await?)) }
async fn ytm_recent(State(app): State<App>) -> R { Ok(Json(json!(crate::yt::music_recent(&app, 30)))) }
async fn ytm_search(State(app): State<App>, q: Q) -> R { Ok(Json(json!(crate::yt::music_search(&app, qs(&q, "q").unwrap_or(""), qs(&q, "filter").unwrap_or("songs")).await?))) }

/// For YouTube, `quality` is the size you picked in the player; without it it's the best this connection and phone can
/// handle, and not more than `limit` (a bigger one just stalled).
/// The same as the player asks for, for a TV (src/cast).
pub async fn source_for(app: &App, id: i64, how: Value) -> anyhow::Result<Value> { Ok(native_source(State(app.clone()), Path(id), Some(Json(how))).await.map_err(|e| e.0)?.0) }
pub async fn progress_for(app: &App, id: i64, position: f64, duration: f64) { let _ = progress(State(app.clone()), Path(id), Json(ProgressB { position, duration: Some(duration), watched: None })).await; }

/// Subtitles on the internet for this video.
async fn subs_find(State(app): State<App>, Path(id): Path<i64>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    Ok(Json(json!({ "list": crate::subs::online(&app, &it).await?, "wanted": crate::subs::wanted(&app) })))
}
/// "more": the video has none in your language, so those in its torrent, else the best from the internet. "take": one of the list.
/// "own": a file of yours. "on": which one is on, or how late it was put.
async fn subs_do(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    let s = |k: &str| b[k].as_str().unwrap_or("");
    Ok(Json(match s("do") {
        "inside" => json!({ "list": crate::subs::inside(&app, &it).await }),
        "best" => json!({ "list": crate::subs::best(&app, &it).await?.into_iter().collect::<Vec<_>>() }),
        "take" => crate::subs::take(&app, id, s("url"), s("lang"), s("title"), true).await?,
        "own" => crate::subs::own(&app, id, std::path::Path::new(s("file")))?,
        "on" => { crate::subs::chosen(&app, id, b["path"].as_str(), b["late"].as_f64()); json!({}) }
        _ => return Err(anyhow::anyhow!("?").into()),
    }))
}

/// For players that read everything themselves (the Android app's mpv): where to read the video,
/// where to resume, and subtitle files next to it. No repackaging or transcoding.
async fn native_source(State(app): State<App>, Path(id): Path<i64>, body: Option<Json<Value>>) -> R {
    let want = body.as_ref().and_then(|b| b["quality"].as_u64());
    let limit = body.as_ref().and_then(|b| b["limit"].as_u64()).filter(|l| *l > 0);
    // (a song from another list: the one on YouTube Music, looked up now if that didn't happen yet)
    let mut it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    if media::input_for(&app, &it).is_none() { it = crate::lists::real(&app, it).await?; }
    // "ahead": it only follows in a moment, so that there's no gap between two songs. It hasn't been played yet.
    if body.as_ref().is_none_or(|b| b["ahead"] != true) { app.db.touch_played(id); }
    let dur = it.duration.unwrap_or(0.0);
    // (Watched, but stopped before the end: also there it goes on where you were.)
    let start = if it.position > 10.0 && (dur <= 0.0 || it.position < dur - 30.0) && !(it.watched && dur > 0.0 && it.position > dur * 0.95) { it.position } else { 0.0 };
    let mut caching = false;
    let mut extra = json!({});
    let yt_id = crate::yt::video_id(&it.url);
    let url = if let (Some(vid), None) = (&yt_id, media::input_for(&app, &it)) {
        // YouTube: straight from YouTube in one request (no yt-dlp); streams aren't saved unless you download.
        if it.status == "done" { app.db.clear_file(id); }
        let audio_only = it.is_audio || it.section == "music" || body.as_ref().is_some_and(|b| b["sound"] == true);
        let st = crate::yt::stream(&app, vid, audio_only).await?;
        let ua = st["ua"].as_str().unwrap_or("").to_string();
        let live = st["live"] == true;
        // (the player asks for the parts to skip by itself: waiting for them here would hold up the start)
        let px = |u: &str, sound: bool| if live { u.to_string() } else { crate::yt::proxied(&app, u, &ua, Some((vid.clone(), audio_only, sound))) };
        let audio = st["audio"].as_str().map(|a| px(a, true));
        let video = if audio_only { None } else { crate::yt::choose(&app, &st, want, limit) };
        let sizes: Vec<Value> = st["videos"].as_array().into_iter().flatten().map(|v| json!({ "h": v["h"], "fps": v["fps"], "rate": v["rate"] })).collect();
        extra = json!({ "audio_url": if audio_only || st["whole"] == true { Value::Null } else { json!(audio) }, "whole": st["whole"], "user_agent": st["ua"], "live": st["live"], "height": video.as_ref().map(|v| v["h"].clone()), "sizes": sizes, "captions": crate::yt::captions(&app, &st), "sheets": st["sheets"] });
        if audio_only { audio.unwrap_or_default() } else { video.as_ref().and_then(|v| v["url"].as_str()).or(st["video"].as_str()).map(|v| px(v, false)).or(audio).unwrap_or_default() }
    } else if let Some(input) = media::input_for(&app, &it) {
        if it.url.starts_with("torrent:") && it.status != "done" {
            if app.torrents.blocked.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(anyhow::anyhow!("Kill switch: connect your VPN to stream torrents").into());
            }
            if it.status == "error" { return Err(anyhow::anyhow!(it.error.clone()).into()); }
            torrent::again(&app, it.url.trim_start_matches("torrent:")).await?;
            caching = true;
        }
        input
    } else if let Some(d) = crate::addons::direct(&app, id) {
        // A link from an add-on: played as it is, with what its site wants to be told.
        if it.status == "done" { app.db.clear_file(id); }
        still_there(&app, &it.url, &d).await?;
        extra = json!({ "headers": d["headers"] });
        it.url.clone()
    } else if watched_only(&it) && it.url.starts_with("http") && yt_id.is_none() {
        // (from a backup: the link stayed behind on purpose, it can hold a key. The player looks for a new one)
        return Err(anyhow::anyhow!("this link has run out. Open the movie or show again and pick a source").into());
    } else if it.url.starts_with("file:") {
        // (nothing is forgotten: it may be on a card that's out for a moment)
        let name = it.file.rsplit('/').next().unwrap_or("").to_string();
        return Err(anyhow::anyhow!("{} isn't on your phone any more. It was moved, renamed or deleted.", if name.is_empty() { "this file".into() } else { format!("“{name}”") }).into());
    } else {
        if it.status == "done" { app.db.clear_file(id); }
        let u = stream_url(&app, id, &it.url, it.is_audio, false).await?;
        let s = app.settings();
        if s.cache_on_play && !watched_only(&it) && !app.jobs.active_for(id) {
            let preset = if !it.preset.is_empty() { it.preset.clone() }
                else if it.section == "music" { crate::music::preset_for(&s.music_format) }
                else if it.is_audio { "audio".into() } else { s.default_preset.clone() };
            caching = jobs::enqueue_download(&app, id, &preset).is_some();
        } else if app.jobs.active_for(id) { caching = true; }
        u
    };
    prefetch_next(&app, id);
    // (YouTube's own are "captions")
    let subs = if yt_id.is_some() && it.status != "done" || it.is_audio { json!({}) } else { crate::subs::here(&app, &it) };
    let next = if it.section == "yt" || it.meta_type.as_deref() == Some("movie") { None } else { app.db.next_item(id) }.map(|n| json!({ "id": n.id, "title": n.title, "season": n.season, "episode": n.episode }));
    let mut out = json!({
        "url": url, "start": start, "subs": subs["list"], "sub_on": subs["on"], "sub_late": subs["late"], "audio": it.is_audio, "caching": caching,
        "title": it.title, "show": it.source_title, "season": it.season, "episode": it.episode,
        "duration": dur, "next": next, "youtube": yt_id, "film": watched_only(&it),
    });
    if let (Some(o), Some(e)) = (out.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
    Ok(Json(out))
}

/// These links often work for a few hours only. An older one is asked first, so you hear what's wrong instead of "couldn't be opened".
async fn still_there(app: &App, url: &str, d: &Value) -> anyhow::Result<()> {
    if crate::db::now() - d["at"].as_i64().unwrap_or(0) < 1800 { return Ok(()); }
    let mut r = app.http.get(url).header(header::RANGE, "bytes=0-1").timeout(Duration::from_secs(8));
    for (k, v) in d["headers"].as_object().into_iter().flatten() { if let Some(v) = v.as_str() { r = r.header(k.as_str(), v); } }
    match r.send().await {
        Ok(a) if matches!(a.status().as_u16(), 401 | 403 | 404 | 410) => Err(anyhow::anyhow!("this link has run out. Open the movie or show again and pick a source")),
        _ => Ok(()), // (anything else: the player finds out)
    }
}

/// Resolved stream links are kept for a few hours so reopening a video is instant.
async fn stream_url(app: &App, id: i64, url: &str, audio: bool, refresh: bool) -> anyhow::Result<String> {
    if !refresh {
        if let Some((u, t)) = app.streams.lock().get(&id) {
            if t.elapsed() < Duration::from_secs(3 * 3600) {
                return Ok(u.clone());
            }
        }
    }
    let u = ytdlp::resolve(app, &crate::music::stream_target(url), audio).await?;
    app.streams.lock().insert(id, (u.clone(), crate::clock::Since::now()));
    Ok(u)
}

/// Movies and shows: "Keep what you stream" doesn't fetch the whole film next to the one that's playing; that would take
/// the connection away from it. (From torrents, the parts that were played stay by themselves.)
fn watched_only(it: &crate::db::Item) -> bool { it.meta_id.is_some() }

fn prefetch_next(app: &App, id: i64) {
    let app = app.clone();
    tokio::spawn(async move {
        if let Some(n) = app.db.next_item(id) {
            if n.status != "done" {
                let Ok(n) = crate::lists::real(&app, n).await else { return };
                if let Some(vid) = crate::yt::video_id(&n.url) { let _ = crate::yt::stream(&app, &vid, n.is_audio || n.section == "music").await; return; }
            }
            // (Other sites need yt-dlp for it: that never runs by itself, only once you play or download.)
        }
    });
}

#[derive(Deserialize)]
struct ProgressB { position: f64, duration: Option<f64>, watched: Option<bool> }

/// Watched by itself: a video, once you've seen as much of it as you chose (Settings → Playback).
fn seen_enough(app: &App, it: &crate::db::Item, pos: f64, dur: Option<f64>) -> bool {
    let dur = dur.filter(|d| *d > 0.0).or(it.duration).unwrap_or(0.0);
    let at = (app.settings().watched_at.clamp(1, 100) as f64 / 100.0).min(0.98);
    !it.watched && !it.is_audio && (it.section.is_empty() || it.section == "yt") && dur > 0.0 && pos / dur >= at
}

async fn progress(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<ProgressB>) -> R {
    let enough = b.watched.is_none() && app.db.item(id).is_some_and(|i| seen_enough(&app, &i, b.position, b.duration));
    app.db.set_progress(id, b.position, b.duration);
    if let Some(w) = b.watched.or(enough.then_some(true)) {
        app.db.set_watched(&[id], w);
        if w {
            // (manga::after_read tells the trackers for manga chapters)
            if let Some((typ, vid)) = app.db.item(id).and_then(|i| Some((i.meta_type?, i.meta_id?))).filter(|(t, _)| t != "movie") { let app = app.clone(); tokio::spawn(async move { crate::watching::find_next(&app, &typ, &vid).await; }); }
            if app.db.item(id).is_some_and(|i| i.section == "manga") { crate::manga::after_read(&app, id); } else { crate::track::watched(&app, &[id]); }
        }
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
struct PresetB { preset: Option<String> }

async fn download_item(State(app): State<App>, Path(id): Path<i64>, body: Option<Json<PresetB>>) -> R {
    let p = body.map(|b| b.0.preset.unwrap_or_default()).unwrap_or_default();
    Ok(Json(json!({ "job": jobs::enqueue_download(&app, id, &p) })))
}

pub(crate) fn remove_files_pub(app: &App, it: &crate::db::Item) { remove_files(app, it) }
fn remove_files(app: &App, it: &crate::db::Item) {
    // Files you brought in yourself (imported folders) are never deleted — only Lumen's own downloads.
    if it.url.starts_with("file:") || it.preset == "file" { return; }
    if !it.file.is_empty() {
        let f = std::path::Path::new(&it.file);
        crate::undo::delete(f);
        let pics = crate::reader::pictures_of(f);
        if it.section == "novel" && pics.is_dir() { crate::undo::delete(&pics); }
    }
    if it.status == "done" { crate::torrent::file_gone(app, it); }
    for s in it.subs.as_array().into_iter().flatten() {
        if let Some(p) = s["path"].as_str() { crate::undo::delete(std::path::Path::new(p)); }
    }
}

fn imported(it: &crate::db::Item) -> bool { it.url.starts_with("file:") || it.preset == "file" }

async fn remove_file(State(app): State<App>, Path(id): Path<i64>) -> R {
    if let Some(it) = app.db.item(id) {
        if imported(&it) { return Err(anyhow::anyhow!("That's one of your own files — Lumen never deletes those").into()); }
        remove_files(&app, &it);
        app.db.clear_file(id);
    }
    Ok(Json(json!({ "ok": true })))
}

async fn delete_item(State(app): State<App>, Path(id): Path<i64>) -> R {
    if let Some(it) = app.db.item(id) {
        jobs::stop_for(&app, &[id]);
        remove_files(&app, &it);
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
            app.db.from_start(&b.ids);
            if b.action == "watched" { crate::track::watched(&app, &b.ids); }
            n = b.ids.len();
        }
        "stop" => {
            for j in app.jobs.snapshot() { if j.finished == 0 && j.kind != "export" && j.item_id.is_some_and(|i| b.ids.contains(&i)) { app.jobs.cancel(j.id); n += 1; } }
            for id in &b.ids { if let Some(it) = app.db.item(*id).filter(|i| i.url.starts_with("torrent:") && i.status == "downloading") { torrent::stop_file(&app, &it); n += 1; } }
        }
        "remove-file" => {
            for id in &b.ids {
                if let Some(it) = app.db.item(*id).filter(|i| !imported(i)) { remove_files(&app, &it); app.db.clear_file(*id); n += 1; }
            }
        }
        "delete" => {
            jobs::stop_for(&app, &b.ids);
            for id in &b.ids {
                if let Some(it) = app.db.item(*id) { remove_files(&app, &it); app.db.delete_item(*id); n += 1; }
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
    // A show/movie gathers episodes from several torrents: stop those torrents too
    // (unless something else still uses them).
    if app.db.source(id).is_some_and(|s| s.url.starts_with("show:") || s.url.starts_with("movie:")) {
        let items = app.db.items(&ItemQuery { source: Some(id), limit: Some(100_000), ..Default::default() })?;
        let mut hashes: Vec<String> = items.iter().filter_map(|i| i.url.strip_prefix("torrent:")).filter_map(|r| r.split('/').next()).map(String::from).collect();
        hashes.sort();
        hashes.dedup();
        for h in hashes {
            let used_elsewhere = app.db.torrents().into_iter().find(|t| t.hash == h)
                .and_then(|t| t.source_id).is_some_and(|sid| sid != id && app.db.items(&ItemQuery { source: Some(sid), limit: Some(1), ..Default::default() }).is_ok_and(|v| !v.is_empty()));
            if !used_elsewhere { let _ = torrent::remove(&app, &h, q.files.unwrap_or(false)).await; }
        }
    }
    let items = app.db.delete_source(id)?;
    jobs::stop_for(&app, &items.iter().map(|i| i.id).collect::<Vec<_>>());
    if q.files.unwrap_or(false) {
        items.iter().for_each(|i| remove_files(&app, i));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn check_source(State(app): State<App>, Path(id): Path<i64>) -> R {
    let n = jobs::check_source(&app, id, crate::news::How { quiet: true, light: false }).await?;
    Ok(Json(json!({ "new": n })))
}

#[derive(Deserialize)]
struct ProbeB { url: String, limit: Option<u32> }

async fn probe(State(app): State<App>, Json(b): Json<ProbeB>) -> R {
    if b.url.contains("open.spotify.com") {
        return Err(anyhow::anyhow!("spotify").into());
    }
    let p = crate::links::probe(&app, &b.url, b.limit).await?;
    // Mark what's already in the library so the list can show it.
    let mut v = serde_json::to_value(&p)?;
    if let Some(arr) = v["entries"].as_array_mut() {
        for e in arr {
            let have = e["url"].as_str().is_some_and(|u| app.db.has_url(u));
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

/// The podcasts in a file of another app. `look`: only what's in it.
async fn podcast_file(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let t = crate::subs::letters(&std::fs::read(b["file"].as_str().unwrap_or("")).map_err(|e| anyhow::anyhow!("Couldn't read the file: {e}"))?, "");
    let l = crate::news::opml(&t).filter(|l| !l.is_empty()).ok_or_else(|| anyhow::anyhow!("There are no podcasts in this file"))?;
    if b["look"] == true { return Ok(Json(json!({ "n": l.len(), "names": l.iter().take(4).map(|x| x.0.clone()).collect::<Vec<_>>() }))); }
    Ok(Json(crate::news::add_podcasts(&app, l).await))
}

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
        if app.db.item(item).is_some_and(|i| i.status == "queued" || i.status == "paused") {
            crate::fetch::clean(&app, item);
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
    Ok(Json(torrent::add(&app, &b.hash, b.files, false).await?))
}

async fn torrent_pause(State(app): State<App>, Path(hash): Path<String>) -> R {
    torrent::set_paused(&app, &hash, true).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn torrent_resume(State(app): State<App>, Path(hash): Path<String>) -> R {
    if jobs::night_wait(&app).is_some() { torrent::wanted_now(&hash); }
    torrent::set_paused(&app, &hash, false).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn torrent_rest(State(app): State<App>, Path(hash): Path<String>) -> R {
    Ok(Json(json!({ "ok": torrent::get_rest(&app, &hash, None) })))
}

async fn torrent_remove(State(app): State<App>, Path(hash): Path<String>, Query(q): Query<DelQ>) -> R {
    torrent::remove(&app, &hash, q.files.unwrap_or(false)).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn net_ip(State(app): State<App>) -> R {
    Ok(Json(protect::leak_test(&app).await))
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
    let Some(sess) = torrent::current(&app) else { return StatusCode::SERVICE_UNAVAILABLE.into_response() };
    let Ok(id) = <librqbit::dht::Id20 as std::str::FromStr>::from_str(&hash) else { return StatusCode::BAD_REQUEST.into_response() };
    let Some(h) = sess.get(librqbit::api::TorrentIdOrHash::Hash(id)) else { return StatusCode::NOT_FOUND.into_response() };
    let name = h.with_metadata(|m| m.file_infos.get(idx).map(|f| f.relative_filename.to_string_lossy().to_string())).ok().flatten().unwrap_or_default();
    // Being watched: it keeps loading even while downloads wait for Wi-Fi.
    let watching = torrent::watch(&app, &hash).await;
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
    let body = Body::from_stream(tokio_util::io::ReaderStream::with_capacity(torrent::Watched(stream.take(count), watching), 256 * 1024));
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

// ---------------- pairing, devices, tools ----------------

pub(crate) fn pc_only(local: bool) -> Result<(), ApiErr> {
    if local { Ok(()) } else { Err(anyhow::anyhow!("This can only be done on the PC itself").into()) }
}

async fn whoami(State(app): State<App>, Extension(Local(local)): Extension<Local>, req: Request) -> R {
    let paired = app.auth.valid(&auth::cookie_token(&req));
    Ok(Json(json!({ "local": local, "paired": local || paired, "lan": app.settings().allow_lan })))
}

async fn pair_start(State(app): State<App>, Extension(Local(local)): Extension<Local>) -> R {
    pc_only(local)?;
    let code = app.auth.new_code();
    protect::log(&app, "info", "Pairing code created on the PC");
    Ok(Json(json!({ "code": code, "seconds": 300, "url": app.lan_url() })))
}

#[derive(Deserialize)]
struct PairB { code: String }

async fn pair(State(app): State<App>, req: Request) -> Response {
    let ua = req.headers().get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let body = axum::body::to_bytes(req.into_body(), 4096).await.unwrap_or_default();
    let Ok(b) = serde_json::from_slice::<PairB>(&body) else { return (StatusCode::BAD_REQUEST, Json(json!({"error":"Enter the code"}))).into_response() };
    match app.auth.redeem(&b.code) {
        Ok(token) => {
            let name = auth::device_name(&ua);
            app.db.device_add(&auth::hash(&token), &name);
            protect::log(&app, "info", &format!("New device paired: {name}"));
            let mut res = Json(json!({ "ok": true, "name": name })).into_response();
            if let Ok(v) = HeaderValue::from_str(&auth::set_cookie(&token)) {
                res.headers_mut().insert(header::SET_COOKIE, v);
            }
            res
        }
        Err(msg) => {
            protect::log(&app, "warning", &format!("Failed pairing attempt: {msg}"));
            (StatusCode::FORBIDDEN, Json(json!({ "error": msg }))).into_response()
        }
    }
}

async fn devices(State(app): State<App>, Extension(Local(local)): Extension<Local>) -> R {
    pc_only(local)?;
    let code = app.auth.code_status().map(|(c, left)| json!({ "code": c, "seconds": left }));
    Ok(Json(json!({ "devices": app.db.devices(), "code": code, "url": app.lan_url() })))
}

async fn device_remove(State(app): State<App>, Extension(Local(local)): Extension<Local>, Path(id): Path<i64>) -> R {
    pc_only(local)?;
    if let Some(h) = app.db.device_remove(id) {
        app.auth.revoke(&h);
    }
    Ok(Json(json!({ "ok": true })))
}

async fn ytdlp_latest(State(app): State<App>) -> R {
    let r = app.http.get("https://github.com/yt-dlp/yt-dlp/releases/latest").send().await?;
    let tag = r.url().path_segments().and_then(|mut p| p.next_back()).unwrap_or("").to_string();
    let current = app.tools.version_of(&app.tools.ytdlp()).await;
    Ok(Json(json!({ "latest": tag, "current": current, "updated_copy": app.tools.ytdlp_loose.exists(),
                    "builtin": app.tools.version_of(&app.tools.ytdlp_builtin).await })))
}

async fn ytdlp_update(State(app): State<App>, Extension(Local(local)): Extension<Local>) -> R {
    pc_only(local)?;
    let v = tools::update_ytdlp(&app.http, &app.tools).await?;
    protect::log(&app, "info", &format!("yt-dlp updated to {v} (checksum verified)"));
    refresh_versions(app.clone()).await;
    Ok(Json(json!({ "version": v })))
}

async fn ytdlp_builtin(State(app): State<App>, Extension(Local(local)): Extension<Local>) -> R {
    pc_only(local)?;
    tools::use_builtin_ytdlp(&app.tools)?;
    protect::log(&app, "info", "Switched back to the built-in yt-dlp");
    refresh_versions(app.clone()).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn refresh_versions(app: App) {
    let ff = match &app.tools.ffmpeg_dir {
        Some(d) => d.join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" }),
        None => std::path::PathBuf::from("ffmpeg"),
    };
    let v = json!({
        "yt-dlp": app.tools.version_of(&app.tools.ytdlp()).await,
        "gallery-dl": app.tools.version_of(&app.tools.gallerydl).await,
        "ffmpeg": if app.tools.python.is_some() { "built in".into() } else { tools::version(&ff, "-version").await },
        "deno": match (&app.tools.deno, &app.tools.qjs) { (Some(d), _) => tools::version(d, "--version").await, (None, Some(_)) => "QuickJS (Android)".into(), _ => "not found".into() },
    });
    *app.versions.lock() = v;
}

/// A second copy of Lumen was started: bring this one's window to the front instead.
async fn app_show(Extension(Local(local)): Extension<Local>) -> R {
    pc_only(local)?;
    if let Some(f) = crate::SHOW_WINDOW.get() { f(); }
    Ok(Json(json!({ "ok": true })))
}

// ---------------- Stremio addons / Discover ----------------

async fn addons_list(State(app): State<App>) -> R {
    let v: Vec<Value> = app.db.addons().into_iter().map(|a| json!({
        "id": a.id, "url": a.url, "name": a.manifest["name"], "description": a.manifest["description"],
        "logo": a.manifest["logo"], "types": a.manifest["types"], "version": a.manifest["version"],
        "resources": a.manifest["resources"].as_array().map(|r| r.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x["name"].as_str().unwrap_or("").to_string())).collect::<Vec<_>>()),
        "catalogs": a.manifest["catalogs"].as_array().map(|c| c.len()).unwrap_or(0),
    })).collect();
    Ok(Json(Value::Array(v)))
}

async fn addons_add(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<UrlB>) -> R {
    pc_only(local)?;
    let mut m = addons::add(&app, &b.url).await?;
    if !b.url.contains("cinemeta") {
        let mut st = app.settings();
        if st.cinemeta_removed { st.cinemeta_removed = false; app.db.save_settings(&st)?; *app.settings.write() = st; }
    }
    if let Some(name) = addons::ensure_catalog(&app).await {
        m["also_added"] = json!(name);
    }
    Ok(Json(m))
}

async fn addons_remove(State(app): State<App>, Extension(Local(local)): Extension<Local>, Path(id): Path<i64>) -> R {
    pc_only(local)?;
    if let Some(a) = app.db.addons().into_iter().find(|a| a.id == id && (a.url.contains("cinemeta") || a.url.contains("opensubtitles"))) {
        let mut st = app.settings();
        if a.url.contains("cinemeta") { st.cinemeta_removed = true; } else { st.opensubs_removed = true; }
        app.db.save_settings(&st)?;
        *app.settings.write() = st;
    }
    app.db.addon_remove(id);
    Ok(Json(json!({ "ok": true })))
}

/// `quick=1`: { rows, late } without waiting for a slow add-on; asked again without it, you get all of them.
async fn discover(State(app): State<App>, q: Q) -> R {
    let quick = qs(&q, "quick").is_some();
    let (rows, late) = addons::discover(&app, quick).await;
    Ok(Json(if quick { json!({ "rows": rows, "late": late }) } else { rows }))
}

async fn discover_search(State(app): State<App>, q: Q) -> R {
    let quick = qs(&q, "quick").is_some();
    let (rows, late) = addons::search(&app, qs(&q, "q").unwrap_or("").trim(), quick).await;
    Ok(Json(if quick { json!({ "rows": rows, "late": late }) } else { rows }))
}

async fn discover_meta(State(app): State<App>, Path((typ, id)): Path<(String, String)>) -> R {
    Ok(Json(addons::meta(&app, &typ, &id).await?))
}

async fn discover_streams(State(app): State<App>, Path((typ, id)): Path<(String, String)>, q: Q) -> R {
    Ok(Json(addons::streams_quick(&app, &typ, &id, qs(&q, "quick").is_some()).await))
}

#[derive(Deserialize)]
struct TakeB {
    stream: Value,
    title: String,
    #[serde(default)] download: bool,
    #[serde(default)] meta_type: Option<String>,
    #[serde(default)] meta_id: Option<String>,
}

async fn discover_ready(State(app): State<App>, Json(b): Json<TakeB>) -> R { addons::ready(&app, &b.stream, &b.title).await?; Ok(Json(json!({ "ok": true }))) }

async fn discover_take(State(app): State<App>, Json(b): Json<TakeB>) -> R {
    let meta = match (&b.meta_type, &b.meta_id) { (Some(t), Some(i)) => Some((t.as_str(), i.as_str())), _ => None };
    Ok(Json(addons::take(&app, &b.stream, &b.title, b.download, meta).await?))
}

// ---------------- play anything ----------------

#[derive(Deserialize)]
struct StreamQ { a: Option<usize>, m: Option<String>, t: Option<f64>, caps: Option<String>, sid: Option<String> }

/// Repackaged / converted playback (fragmented MP4 straight from ffmpeg). Seeking restarts at `t`.
async fn stream_media(State(app): State<App>, Path(id): Path<i64>, Query(q): Query<StreamQ>) -> Response {
    let Some(it) = app.db.item(id) else { return StatusCode::NOT_FOUND.into_response() };
    let Some(input) = media::input_for(&app, &it) else { return StatusCode::NOT_FOUND.into_response() };
    let info = match media::probe(&app, &input).await { Ok(i) => i, Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response() };
    let caps: Vec<String> = q.caps.unwrap_or_default().split(',').filter(|c| !c.is_empty()).map(String::from).collect();
    let mode = q.m.unwrap_or_else(|| "remux".into());
    let mut child = match media::spawn_stream(&app, &input, &info, &mode, q.a.unwrap_or(0), q.t.unwrap_or(0.0), &caps,
        q.sid.as_deref().filter(|s| !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric()))).await {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };
    let Some(out) = child.stdout.take() else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    // Keep ffmpeg alive exactly as long as the player is reading; it's killed when playback stops.
    let child = std::sync::Arc::new(tokio::sync::Mutex::new(child));
    let stream = tokio_util::io::ReaderStream::with_capacity(out, 256 * 1024);
    let guard = child.clone();
    let body = Body::from_stream(futures_lite_map(stream, guard));
    let mut res = Response::new(body);
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn futures_lite_map<S>(s: S, guard: std::sync::Arc<tokio::sync::Mutex<tokio::process::Child>>) -> impl futures_core::Stream<Item = std::io::Result<bytes::Bytes>> + Send + 'static
where S: futures_core::Stream<Item = std::io::Result<bytes::Bytes>> + Send + Unpin + 'static {
    GuardedStream { inner: s, _guard: guard }
}

struct GuardedStream<S> { inner: S, _guard: std::sync::Arc<tokio::sync::Mutex<tokio::process::Child>> }

impl<S: futures_core::Stream<Item = std::io::Result<bytes::Bytes>> + Unpin> futures_core::Stream for GuardedStream<S> {
    type Item = std::io::Result<bytes::Bytes>;
    fn poll_next(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Self::Item>> {
        std::pin::Pin::new(&mut self.inner).poll_next(cx)
    }
}

#[derive(Deserialize)]
struct SubQ { offset: Option<f64> }

#[derive(Deserialize)]
struct LiveQ { from: Option<u64> }
/// Subtitles written so far by a running stream (see media::spawn_stream).
async fn subs_live(State(app): State<App>, Path((sid, key)): Path<(String, String)>, Query(q): Query<LiveQ>) -> R {
    if sid.is_empty() || sid.len() > 32 || !sid.chars().all(|c| c.is_ascii_alphanumeric()) { return Err(anyhow::anyhow!("bad session").into()); }
    let n: u64 = key.strip_prefix('e').and_then(|x| x.parse().ok()).ok_or_else(|| anyhow::anyhow!("bad subtitle"))?;
    let (cues, next, exists) = media::live_cues(&media::live_sub_path(&app, &sid, n), q.from.unwrap_or(0));
    Ok(Json(json!({ "cues": cues, "next": next, "started": exists })))
}

/// Subtitles offered by the video's site (YouTube), for videos you stream or downloaded without subtitles.
async fn site_subs(State(app): State<App>, Path(id): Path<i64>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    let list = crate::ytdlp::subtitles(&app, &it).await.unwrap_or_default();
    Ok(Json(Value::Array(list.iter().enumerate().map(|(n, s)| {
        let lang = s["lang"].as_str().unwrap_or("");
        json!({ "key": format!("y{n}"), "lang": lang, "label": format!("{} ({})", s["label"].as_str().unwrap_or(lang), if s["auto"] == true { "site, automatic" } else { "site" }), "eng": media::is_english(lang, ""), "auto": s["auto"] })
    }).collect())))
}

#[derive(Deserialize)]
struct KfQ { t: f64 }
/// Where a repackaged stream really starts for a requested time (the keyframe before it).
async fn keyframe(State(app): State<App>, Path(id): Path<i64>, Query(q): Query<KfQ>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    let input = media::input_for(&app, &it).ok_or_else(|| anyhow::anyhow!("Not available"))?;
    Ok(Json(json!({ "t": media::keyframe_before(&app, &input, q.t).await })))
}

async fn subs_vtt(State(app): State<App>, Path((id, key)): Path<(i64, String)>, Query(q): Query<SubQ>) -> Response {
    let Some(it) = app.db.item(id) else { return StatusCode::NOT_FOUND.into_response() };
    match media::subtitle_vtt(&app, &it, &key).await {
        Ok(v) => ([(header::CONTENT_TYPE, "text/vtt; charset=utf-8")], media::shift_vtt(&v, q.offset.unwrap_or(0.0))).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct BulkDl {
    #[serde(rename = "type")] typ: String,
    id: String,
    #[serde(default)] season: Option<i64>,
    /// Exact episodes (video ids like tt…:1:3); empty = the whole season / show.
    #[serde(default)] episodes: Vec<String>,
    #[serde(default)] filters: addons::Filters,
}

async fn discover_bulk(State(app): State<App>, Json(b): Json<BulkDl>) -> R {
    Ok(Json(json!({ "job": addons::bulk(&app, b.typ, b.id, b.season, b.episodes, b.filters) })))
}

#[derive(Deserialize)]
struct FollowB { #[serde(rename = "type")] typ: String, id: String, name: String, #[serde(default)] poster: String, on: bool }

async fn discover_follow(State(app): State<App>, Json(b): Json<FollowB>) -> R {
    app.db.follow_set(&b.typ, &b.id, &b.name, &b.poster, b.on);
    Ok(Json(json!({ "following": b.on })))
}

async fn follows_list(State(app): State<App>) -> R {
    let v: Vec<Value> = app.db.follows().into_iter().map(|(t, id, name, poster, added, checked)|
        json!({ "type": t, "id": id, "name": name, "poster": poster, "added_at": added, "last_check": checked })).collect();
    Ok(Json(Value::Array(v)))
}

#[derive(Deserialize)]
struct AheadB { item: i64 }

/// Called by the player while you watch an episode: start downloading the next one.
async fn discover_next_ahead(State(app): State<App>, Json(b): Json<AheadB>) -> R {
    let it = app.db.item(b.item).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    let (Some(t), Some(id)) = (it.meta_type, it.meta_id) else { return Ok(Json(json!({ "next": null }))) };
    if t != "series" { return Ok(Json(json!({ "next": null }))); }
    Ok(Json(json!({ "next": addons::get_next_ahead(&app, &t, &id).await.unwrap_or(None) })))
}

async fn discover_subs(State(app): State<App>, Path((typ, id)): Path<(String, String)>) -> R {
    Ok(Json(Value::Array(addons::subtitles(&app, &typ, &id).await)))
}

// ---------------- music ----------------

async fn music_home(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> R {
    let query = q.get("q").cloned().unwrap_or_default();
    if q.get("only").map(String::as_str) == Some("albums") {
        return Ok(Json(json!({ "albums": app.db.music_sources() })));
    }
    Ok(Json(json!({
        "albums": app.db.music_sources(),
        "playlists": app.db.playlists(),
        "songs": app.db.music_items(&query, crate::db::ALL),
        "format": app.settings().music_format,
    })))
}

async fn music_search(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> R {
    let query = q.get("q").cloned().unwrap_or_default();
    let kind = q.get("kind").cloned().unwrap_or_else(|| "songs".into());
    Ok(Json(crate::music::search(&app, &query, &kind).await?))
}

#[derive(Deserialize)]
struct MusicAddB {
    url: String,
    #[serde(default)] download: bool,
    #[serde(default)] format: Option<String>,
    /// Details from a search result (title, artist, album, duration, thumb).
    #[serde(default)] hint: Option<crate::db::Track>,
}

async fn music_add(State(app): State<App>, Json(b): Json<MusicAddB>) -> R {
    // A playlist becomes one of your own: with another order, more songs, another name.
    if b.hint.is_none() && !b.download { if let Some(v) = crate::lists::from_link(&app, b.url.trim()).await? { return Ok(Json(json!({ "playlist": v["id"], "title": v["name"], "tracks": v["songs"], "added": v["added"], "new": v["new"], "part": v["part"] }))); } }
    let fmt = b.format.unwrap_or_else(|| app.settings().music_format);
    let a = crate::music::add(&app, &b.url, b.download, &fmt, b.hint).await?;
    Ok(Json(json!({ "source_id": a.source_id, "title": a.title, "tracks": a.tracks, "queued": a.queued, "ids": a.ids })))
}

#[derive(Deserialize, Default)]
struct MusicDlB {
    #[serde(default)] ids: Vec<i64>,
    #[serde(default)] source: Option<i64>,
    #[serde(default)] playlist: Option<i64>,
    #[serde(default)] format: Option<String>,
}

async fn music_download(State(app): State<App>, Json(b): Json<MusicDlB>) -> R {
    let preset = crate::music::preset_for(&b.format.unwrap_or_else(|| app.settings().music_format));
    let mut ids = b.ids;
    if let Some(sid) = b.source {
        ids.extend(app.db.items(&ItemQuery { source: Some(sid), ..Default::default() })?.into_iter().map(|i| i.id));
    }
    if let Some(pid) = b.playlist {
        ids.extend(app.db.playlist_items(pid).into_iter().map(|i| i.id));
    }
    let queued = ids.iter().filter(|id| jobs::enqueue_download(&app, **id, &preset).is_some()).count();
    Ok(Json(json!({ "queued": queued, "total": ids.len() })))
}

/// {"item": id, "on": bool} puts a song in Liked songs or takes it out; without "on" it only says whether it's there.
async fn music_like(State(app): State<App>, Json(b): Json<Value>) -> R {
    let item = b["item"].as_i64().ok_or_else(|| anyhow::anyhow!("Which song?"))?;
    if let Some(on) = b["on"].as_bool() { app.db.like(item, on)?; }
    Ok(Json(json!({ "liked": app.db.is_liked(item), "playlist": app.db.liked_playlist() })))
}

async fn music_forget(State(app): State<App>, Path(id): Path<i64>) -> R {
    crate::yt::forget_song(&app, id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn music_import(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let folder = b["folder"].as_str().unwrap_or("").to_string();
    Ok(Json(crate::music::import_folder(&app, &folder).await?))
}

async fn music_lyrics(State(app): State<App>, Path(id): Path<i64>) -> R {
    Ok(Json(crate::music::lyrics(&app, id).await?))
}

async fn music_cover(State(app): State<App>, Path(id): Path<i64>) -> Response {
    let Some(it) = app.db.item(id).filter(|i| !i.file.is_empty()) else { return StatusCode::NOT_FOUND.into_response() };
    if let Some(b) = crate::songs::own_cover(&app, id).and_then(|p| std::fs::read(p).ok()) { return (([(header::CONTENT_TYPE, "image/jpeg")]), b).into_response(); }
    match crate::music::cover_of(&app, id, &it.file).await {
        Some(b) => ([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "max-age=86400")], b).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// ---------- covers ----------
fn cover_response(c: Option<crate::covers::Cover>) -> Response {
    match c {
        Some(crate::covers::Cover::Bytes(b)) => {
            let mime = if b.starts_with(&[0x89, b'P']) { "image/png" } else if b.starts_with(b"RIFF") { "image/webp" } else { "image/jpeg" };
            ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "max-age=86400")], b).into_response()
        }
        Some(crate::covers::Cover::Url(u)) if u.starts_with("http") || u.starts_with('/') => {
            let mut r = StatusCode::FOUND.into_response();
            if let Ok(v) = HeaderValue::from_str(&u) { r.headers_mut().insert(header::LOCATION, v); }
            r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("max-age=3600"));
            r
        }
        _ => ([(header::CACHE_CONTROL, "no-store")], StatusCode::NOT_FOUND).into_response(),
    }
}
async fn cover_item(State(app): State<App>, Path(id): Path<i64>) -> Response {
    let Some(it) = app.db.item(id) else { return StatusCode::NOT_FOUND.into_response() };
    cover_response(crate::covers::item(&app, &it).await)
}
async fn cover_source(State(app): State<App>, Path(id): Path<i64>) -> Response {
    let Some(s) = app.db.source(id) else { return StatusCode::NOT_FOUND.into_response() };
    cover_response(crate::covers::source(&app, &s).await)
}

async fn playlists_list(State(app): State<App>) -> R {
    Ok(Json(json!(app.db.playlists())))
}

async fn playlist_new(State(app): State<App>, Json(b): Json<Value>) -> R {
    let name = b["name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() { return Err(anyhow::anyhow!("Give the playlist a name").into()); }
    let id = app.db.playlist_create(&name)?;
    let items: Vec<i64> = b["add"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    app.db.playlist_add(id, &items);
    Ok(Json(json!({ "id": id })))
}

async fn playlist_get(State(app): State<App>, Path(id): Path<i64>) -> R {
    let p = app.db.playlists().into_iter().find(|p| p["id"].as_i64() == Some(id)).ok_or_else(|| anyhow::anyhow!("No such playlist"))?;
    Ok(Json(json!({ "playlist": p, "songs": app.db.playlist_items(id) })))
}

async fn playlist_edit(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    if let Some(n) = b["name"].as_str().filter(|n| !n.trim().is_empty()) { app.db.playlist_rename(id, n); }
    let add: Vec<i64> = b["add"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let added = app.db.playlist_add(id, &add);
    if let Some(r) = b["remove"].as_i64() { app.db.playlist_remove(id, r); }
    if let (Some(item), Some(to)) = (b["move"].as_i64(), b["to"].as_u64()) { app.db.playlist_move(id, item, to as usize)?; }
    app.db.playlist_used(id);
    Ok(Json(json!({ "ok": true, "added": added })))
}

/// Playlists from a file on this device.
async fn playlist_from(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let p = std::path::PathBuf::from(b["file"].as_str().unwrap_or(""));
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let l = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<Value>> { let b = std::fs::read(&p).map_err(|e| anyhow::anyhow!("Couldn't read the file: {e}"))?; crate::lists::add(&app, crate::lists::read(&name, &b)?) }).await??;
    Ok(Json(json!(l)))
}
async fn playlist_file(State(app): State<App>, Path(id): Path<i64>, q: Q) -> Result<Response, ApiErr> {
    let (name, b) = crate::lists::write(&app, id, qs(&q, "kind").unwrap_or("csv"))?;
    let mut r = b.into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename*=UTF-8''{}", crate::music::enc(&name))) { r.headers_mut().insert(header::CONTENT_DISPOSITION, v); }
    Ok(r)
}

async fn playlist_del(State(app): State<App>, Path(id): Path<i64>) -> R {
    app.db.playlist_delete(id);
    Ok(Json(json!({ "ok": true })))
}

fn pause_one(app: &App, id: u64) {
    if app.jobs.pause(id) {
        if let Some(item) = app.jobs.get(id).and_then(|j| j.item_id) {
            if app.db.item(item).is_some_and(|i| i.status != "done") { app.db.set_status(item, "paused", None, ""); }
        }
    }
}
fn resume_one(app: &App, id: u64) {
    if app.jobs.resume(id) {
        if let Some(item) = app.jobs.get(id).and_then(|j| j.item_id) { app.db.set_status(item, "queued", None, ""); }
    }
}
fn retry_one(app: &App, id: u64) -> bool {
    let Some(j) = app.jobs.get(id).filter(|j| j.status == "error" || j.status == "cancelled") else { return false };
    app.jobs.remove(id);
    match (j.kind.as_str(), j.item_id) {
        ("gallery", _) => { jobs::enqueue_gallery(app, &j.url); true }
        ("export", _) => j.url.strip_prefix("item:").and_then(|x| x.parse().ok()).is_some_and(|i| crate::export::enqueue(app, &[i], &j.preset).is_ok()),
        (_, Some(item)) => jobs::enqueue_download(app, item, &j.preset).is_some(),
        _ => false,
    }
}

async fn pause_job(State(app): State<App>, Path(id): Path<u64>) -> R {
    pause_one(&app, id);
    Ok(Json(json!({ "ok": true })))
}
async fn resume_job(State(app): State<App>, Path(id): Path<u64>) -> R {
    // One that waits for Wi-Fi or for the night: you want it now.
    if let Some(i) = app.jobs.get(id).filter(|j| j.status == "queued" && !jobs::waits_for(&app, j).is_empty()).and_then(|j| j.item_id) { jobs::wanted_now(i); }
    resume_one(&app, id);
    Ok(Json(json!({ "ok": true })))
}
async fn retry_job(State(app): State<App>, Path(id): Path<u64>) -> R {
    Ok(Json(json!({ "ok": retry_one(&app, id) })))
}
/// pause | resume | cancel | retry — for every job it applies to.
async fn jobs_all(State(app): State<App>, Path(action): Path<String>) -> R {
    let n = match action.as_str() {
        "pause" => { let ids = app.jobs.ids_with(&["queued", "running"]); ids.iter().for_each(|i| pause_one(&app, *i)); ids.len() }
        "resume" => { let ids = app.jobs.ids_with(&["paused"]); ids.iter().for_each(|i| resume_one(&app, *i)); ids.len() }
        "retry" => app.jobs.ids_with(&["error"]).into_iter().filter(|i| retry_one(&app, *i)).count(),
        "cancel" => {
            let ids = app.jobs.ids_with(&["queued", "running", "paused"]);
            for i in &ids {
                if let Some(item) = app.jobs.cancel(*i) {
                    if app.db.item(item).is_some_and(|x| x.status == "queued" || x.status == "paused") { crate::fetch::clean(&app, item); }
                    if app.db.item(item).is_some_and(|x| x.status != "done") { app.db.set_status(item, "remote", None, ""); }
                }
            }
            ids.len()
        }
        _ => return Err(anyhow::anyhow!("Unknown action").into()),
    };
    Ok(Json(json!({ "ok": true, "count": n })))
}

// ---------------- YouTube sign-in (cookies) ----------------

/// Accepts a cookie export (JSON from a browser extension, or cookies.txt) pasted/uploaded in the app.
/// Only YouTube/Google cookies are kept, in Lumen's own data folder. PC only.
async fn cookies_set(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let text = b["text"].as_str().unwrap_or("");
    let (txt, n) = if text.trim_start().starts_with(['[', '{']) {
        tools::cookies_json_to_netscape(text)?
    } else {
        let n = text.lines().filter(|l| !l.starts_with('#') && l.split('\t').count() >= 7 && (l.contains("youtube.com") || l.contains("google.com"))).count();
        if n == 0 { return Err(anyhow::anyhow!("No YouTube cookies found in that file").into()); }
        (text.to_string(), n)
    };
    let dest = app.data.join("yt-cookies.txt");
    std::fs::write(&dest, txt)?;
    let mut s = app.settings();
    s.yt_cookies = "file".into();
    s.yt_cookies_file = dest.to_string_lossy().to_string();
    app.db.save_settings(&s)?;
    *app.settings.write() = s;
    Ok(Json(json!({ "ok": true, "cookies": n })))
}

async fn cookies_clear(State(app): State<App>, Extension(Local(local)): Extension<Local>) -> R {
    pc_only(local)?;
    let _ = std::fs::remove_file(app.data.join("yt-cookies.txt"));
    let mut s = app.settings();
    s.yt_cookies.clear();
    s.yt_cookies_file.clear();
    app.db.save_settings(&s)?;
    *app.settings.write() = s;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- reading: books, manga & comics, novels, audiobooks ----------------

async fn read_home(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> R {
    let section = crate::books::section_ok(q.get("section").map(String::as_str).unwrap_or("book"))?;
    let items = |status: &str, sort: &str, limit| app.db.items(&ItemQuery { section: Some(section.into()), status: Some(status.into()), sort: Some(sort.into()), limit: Some(limit), ..Default::default() }).unwrap_or_default();
    Ok(Json(json!({
        "shelves": app.db.shelves(section),
        "continue": items("opened", "played", 20),
        "recent": items("all", "added", 30),
    })))
}

async fn read_search(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> R {
    let section = q.get("section").cloned().unwrap_or_else(|| "book".into());
    Ok(Json(crate::books::search(&app, &section, q.get("q").map(String::as_str).unwrap_or("")).await?))
}

#[derive(Deserialize)]
struct ReadAddB { section: String, url: String, #[serde(default)] hint: Option<Value>, #[serde(default)] download: bool }

async fn read_add(State(app): State<App>, Json(b): Json<ReadAddB>) -> R {
    let a = crate::books::add(&app, &b.section, &b.url, b.hint.as_ref(), b.download).await?;
    Ok(Json(json!({ "source_id": a.source_id, "title": a.title, "items": a.items, "queued": a.queued })))
}

async fn read_import(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    Ok(Json(crate::books::import_folder(&app, b["section"].as_str().unwrap_or("book"), b["folder"].as_str().unwrap_or("")).await?))
}

async fn read_shelf(State(app): State<App>, Path(id): Path<i64>) -> R {
    let src = app.db.source(id).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    let section = app.db.source_section(id);
    let shelf = app.db.shelves(&section).into_iter().find(|s| s["id"].as_i64() == Some(id)).unwrap_or(json!({}));
    let items = app.db.items(&ItemQuery { source: Some(id), sort: Some("idx".into()), limit: Some(100_000), ..Default::default() })?;
    Ok(Json(json!({ "source": src, "shelf": shelf, "section": section, "items": items })))
}

#[derive(Deserialize, Default)]
struct ReadDlB { #[serde(default)] now: bool, #[serde(default)] ids: Vec<i64>, #[serde(default)] source: Option<i64> }

async fn read_download(State(app): State<App>, Json(b): Json<ReadDlB>) -> R {
    let mut ids = b.ids;
    if let Some(sid) = b.source {
        ids.extend(app.db.items(&ItemQuery { source: Some(sid), sort: Some("idx".into()), limit: Some(100_000), ..Default::default() })?.into_iter().filter(|i| i.status != "done").map(|i| i.id));
    }
    let mut queued = 0;
    for id in &ids {
        let Some(it) = app.db.item(*id) else { continue };
        // Chained web novels keep fetching the next chapter after the last one known.
        let chain = it.preset == "webnovel" && it.source_id.and_then(|s| app.db.source(s)).is_some_and(|s| s.kind == "crawl");
        // (Opened to read: just this one.)
        let preset = if chain && !b.now { "webnovel-chain".to_string() } else { it.preset.clone() };
        if b.now && it.status != "done" { jobs::wanted_now(*id); }
        if jobs::enqueue_download(&app, *id, &preset).is_some() { queued += 1; }
    }
    Ok(Json(json!({ "queued": queued, "total": ids.len() })))
}

async fn read_export(State(app): State<App>, Json(b): Json<Value>) -> R {
    let _ = &b;
    let mut ids: Vec<i64> = b["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    if let Some(sid) = b["source"].as_i64() {
        ids.extend(app.db.items(&ItemQuery { source: Some(sid), sort: Some("idx".into()), limit: Some(100_000), ..Default::default() })?.into_iter().filter(|i| i.status == "done").map(|i| i.id));
    }
    let path = crate::books::export(&app, &ids, b["format"].as_str().unwrap_or("original"), b["name"].as_str().unwrap_or("")).await?;
    let exports = std::path::PathBuf::from(app.settings().media_dir).join("Exports");
    let name = path.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let url = if path.starts_with(&exports) { format!("/api/read/exports/{}", crate::jobs::urlenc(&name).replace('+', "%20")) }
        else { format!("/media/{}?dl=1", ids.first().copied().unwrap_or(0)) };
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(Json(json!({ "path": path, "name": name, "url": url, "size": size })))
}

async fn export_profiles(State(app): State<App>) -> R {
    Ok(Json(json!({ "profiles": crate::export::profiles_json(), "folder": crate::export::root(&app) })))
}
async fn export_start(State(app): State<App>, Json(b): Json<Value>) -> R {
    let mut ids: Vec<i64> = b["ids"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    if let Some(sid) = b["source"].as_i64() {
        ids.extend(app.db.items(&ItemQuery { source: Some(sid), sort: Some("idx".into()), limit: Some(100_000), ..Default::default() })?.into_iter().filter(|i| i.status == "done").map(|i| i.id));
    }
    let n = crate::export::enqueue(&app, &ids, b["profile"].as_str().unwrap_or("phone"))?;
    Ok(Json(json!({ "count": n, "folder": crate::export::root(&app) })))
}
async fn export_file(State(app): State<App>, Path(id): Path<u64>, req: Request) -> Response {
    let Some(p) = app.jobs.get(id).and_then(|j| crate::export::job_file(&app, &j)) else { return StatusCode::NOT_FOUND.into_response() };
    let name = p.file_name().map(|x| x.to_string_lossy().to_string());
    serve(&p.to_string_lossy(), req, name).await
}
async fn import_videos(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    Ok(Json(crate::media::import_folder(&app, b["folder"].as_str().unwrap_or("")).await?))
}
// ---------- tracking ----------
async fn track_home(State(app): State<App>) -> R {
    Ok(Json(json!({ "services": crate::track::services(&app), "waiting": crate::track::waiting(&app) })))
}
async fn track_keys(State(app): State<App>, Extension(Local(local)): Extension<Local>, Path(svc): Path<String>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    crate::track::set_keys(&app, &svc, b["client_id"].as_str().unwrap_or(""), b["client_secret"].as_str().unwrap_or(""))?;
    Ok(Json(json!({ "ok": true })))
}
async fn track_connect(State(app): State<App>, Extension(Local(local)): Extension<Local>, Path(svc): Path<String>) -> R {
    pc_only(local)?;
    let r = crate::track::connect(&app, &svc).await?;
    if let Some(u) = r["url"].as_str().filter(|_| svc != "trakt" && std::env::var("LUMEN_TRACK_MOCK").is_err()) { let _ = open::that_detached(u); }
    Ok(Json(r))
}
async fn track_disconnect(State(app): State<App>, Extension(Local(local)): Extension<Local>, Path(svc): Path<String>) -> R {
    pc_only(local)?;
    crate::track::disconnect(&app, &svc);
    Ok(Json(json!({ "ok": true })))
}
async fn track_anilist_token(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    Ok(Json(json!({ "user": crate::track::anilist_token(&app, b["token"].as_str().unwrap_or("")).await? })))
}
#[derive(Deserialize)]
struct CbQ { code: Option<String>, state: Option<String>, error: Option<String> }
async fn track_callback(State(app): State<App>, Path(svc): Path<String>, Query(q): Query<CbQ>) -> Response {
    let page = |title: &str, msg: &str, script: &str| axum::response::Html(format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Lumen</title><body style='font:16px system-ui;background:#14121a;color:#eee;display:grid;place-items:center;height:90vh;text-align:center'><div><h2 id=t>{}</h2><p id=m>{}</p></div><script>{script}</script>",
        html_esc(title), html_esc(msg))).into_response();
    if let Some(e) = q.error { return page("Not connected", &format!("The site said: {e}"), ""); }
    match svc.as_str() {
        // The token comes after # in the address, which only this page can see.
        "anilist" => page("Connecting AniList…", "One moment.", "const p=new URLSearchParams(location.hash.slice(1));const t=p.get('access_token');            if(!t){document.getElementById('t').textContent='Not connected';document.getElementById('m').textContent='AniList sent no sign-in. Try Connect again in Lumen.';}            else fetch('/api/track/anilist/token',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({token:t})}).then(r=>r.json()).then(r=>{history.replaceState(null,'',location.pathname);            document.getElementById('t').textContent=r.user?'AniList connected':'Not connected';document.getElementById('m').textContent=r.user?('Signed in as '+r.user+'. You can close this tab and go back to Lumen.'):(r.error||'Something went wrong.');});"),
        "mal" => match crate::track::mal_callback(&app, q.code.as_deref().unwrap_or(""), q.state.as_deref().unwrap_or("")).await {
            Ok(u) => page("MyAnimeList connected", &format!("Signed in as {u}. You can close this tab and go back to Lumen."), ""),
            Err(e) => page("Not connected", &e.to_string(), ""),
        },
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
fn html_esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }
#[derive(Deserialize)]
struct TrackSearchQ { svc: String, kind: String, q: String }
async fn track_search(State(app): State<App>, Query(q): Query<TrackSearchQ>) -> R {
    Ok(Json(crate::track::search(&app, &q.svc, &q.kind, &q.q).await?))
}
async fn track_links(State(app): State<App>, Path(source): Path<i64>) -> R {
    let src = app.db.source(source).ok_or_else(|| anyhow::anyhow!("Not found"))?;
    let kind = crate::track::source_kind(&app, source);
    let imdb = src.url.split(':').find(|p| p.starts_with("tt")).is_some();
    let seasons: Vec<i64> = { let mut v: Vec<i64> = app.db.items(&ItemQuery { source: Some(source), limit: Some(100_000), ..Default::default() })?.iter().filter_map(|i| i.season).filter(|s| *s > 0).collect(); v.sort(); v.dedup(); v };
    Ok(Json(json!({ "title": src.title, "kind": kind, "imdb": imdb, "seasons": seasons, "links": crate::track::links_json(&app, source), "services": crate::track::services(&app) })))
}
async fn track_link_add(State(app): State<App>, Json(b): Json<Value>) -> R {
    Ok(Json(crate::track::add_link(&app, b["source"].as_i64().unwrap_or(0), b["season"].as_i64().unwrap_or(-1), b["service"].as_str().unwrap_or(""), &b["remote"]).await?))
}
async fn track_link_edit(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    crate::track::edit(&app, id, b["status"].as_str(), b["progress"].as_f64(), b["score"].as_f64()).await?;
    Ok(Json(json!({ "ok": true })))
}
async fn track_link_del(State(app): State<App>, Path(id): Path<i64>) -> R {
    crate::track::remove_link(&app, id);
    Ok(Json(json!({ "ok": true })))
}
async fn track_link_refresh(State(app): State<App>, Path(id): Path<i64>) -> R {
    Ok(Json(json!({ "marked": crate::track::refresh_link(&app, id, true).await? })))
}
async fn track_sync(State(app): State<App>) -> R {
    let marked = crate::track::everything(&app).await?;
    Ok(Json(json!({ "waiting": crate::track::waiting(&app), "marked": marked })))
}
async fn track_trakt_pull(State(app): State<App>) -> R {
    crate::track::flush(&app).await;
    Ok(Json(json!({ "marked": crate::track::trakt_pull(&app).await? })))
}

/// A Mihon / Tachiyomi backup file, sent as the request body.
async fn mihon_import(State(app): State<App>, body: bytes::Bytes) -> R {
    let a = app.clone();
    let r = tokio::task::spawn_blocking(move || crate::mihon::import(&a, &body)).await??;
    // Links to AniList / MyAnimeList from the backup go out when online.
    let a = app.clone();
    tokio::spawn(async move { crate::track::flush(&a).await; });
    Ok(Json(r))
}
#[derive(Deserialize)]
struct CheckQ { url: String }
/// Open a site in Lumen's own window to pass its "are you human?" check (desktop app only).
async fn site_check_open(Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let url = b["url"].as_str().unwrap_or("").to_string();
    if !url.starts_with("http") { return Err(anyhow::anyhow!("No site address").into()); }
    match crate::SOLVE_SITE.get() {
        Some(f) => { f(url); Ok(Json(json!({ "ok": true }))) }
        None => Err(anyhow::anyhow!("This works in the Lumen app on your PC (not in a browser tab)").into()),
    }
}
/// The Android app's check screen reports the cookies and browser identity it got.
async fn site_check_passed(Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let cookies: Vec<(String, String)> = b["cookies"].as_str().unwrap_or("").split(';')
        .filter_map(|p| p.trim().split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).filter(|(k, _)| !k.is_empty()).collect();
    crate::msrc::site_passed(b["url"].as_str().unwrap_or(""), cookies, b["ua"].as_str().unwrap_or(""));
    Ok(Json(json!({ "ok": true })))
}
async fn site_check_state(Query(q): Query<CheckQ>) -> R {
    Ok(Json(json!({ "passed": crate::msrc::has_passed(&q.url) })))
}
async fn storage(State(app): State<App>) -> R {
    let a = app.clone();
    Ok(Json(tokio::task::spawn_blocking(move || crate::export::report(&a)).await?))
}
/// What's on this phone, by show, manga or album.
async fn storage_here(State(app): State<App>, q: Q) -> R {
    let (a, l) = (app.clone(), qs(&q, "label").map(str::to_string));
    Ok(Json(json!(tokio::task::spawn_blocking(move || crate::export::here(&a, l.as_deref())).await?)))
}
async fn storage_clean(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let what = b["what"].as_str().unwrap_or("").to_string();
    let a = app.clone();
    let (n, bytes) = tokio::task::spawn_blocking(move || crate::export::cleanup(&a, &what)).await??;
    Ok(Json(json!({ "count": n, "freed": bytes })))
}

async fn read_export_file(State(app): State<App>, Path(name): Path<String>, req: Request) -> Response {
    if name.contains(['/', '\\']) || name.contains("..") { return StatusCode::BAD_REQUEST.into_response(); }
    let p = std::path::PathBuf::from(app.settings().media_dir).join("Exports").join(&name);
    serve(&p.to_string_lossy(), req, Some(name)).await
}

fn item_path(app: &App, id: i64) -> Option<(crate::db::Item, std::path::PathBuf)> {
    let it = app.db.item(id).filter(|i| i.status == "done" && !i.file.is_empty())?;
    let p = std::path::PathBuf::from(&it.file);
    p.exists().then_some((it, p))
}

async fn read_info(State(app): State<App>, Path(id): Path<i64>) -> R {
    let (it, p) = item_path(&app, id).ok_or_else(|| match app.db.item(id) {
        // It was here: say which file it is, and how to get it back.
        Some(i) if i.status == "done" => { let own = i.url.starts_with("file:") || i.preset == "file";
            anyhow::anyhow!("“{}” isn't on your phone any more. {}", std::path::Path::new(&i.file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(i.title), if own { "Choose it again in Settings → My files, and you go on where you were." } else { "Download it again." }) }
        _ => anyhow::anyhow!("Download it first"),
    })?;
    let kind = crate::reader::kind_of(&p);
    let mut v = match kind {
        "epub" | "text" | "html" => { let (p2, t) = (p.clone(), it.title.clone()); tokio::task::spawn_blocking(move || crate::reader::book_info(&p2, &t)).await?? }
        "images" => { let p2 = p.clone(); json!({ "type": "images", "pages": tokio::task::spawn_blocking(move || crate::reader::image_list(&p2)).await?? }) }
        "pdf" => json!({ "type": "pdf", "src": format!("/media/{id}") }),
        "audio" => json!({ "type": "audio" }),
        _ => return Err(anyhow::anyhow!("Lumen can't open this kind of file").into()),
    };
    v["item"] = serde_json::to_value(&it)?;
    if it.section == "novel" { crate::books::read_ahead(&app, id); }
    // neighbours in the same series, for "next chapter"
    if let Some(sid) = it.source_id.filter(|_| !app.db.source(it.source_id.unwrap_or(0)).is_none_or(|s| s.url.starts_with("lumen:"))) {
        let list = app.db.items(&ItemQuery { source: Some(sid), sort: Some("idx".into()), limit: Some(100_000), ..Default::default() })?;
        if let Some(i) = list.iter().position(|x| x.id == id) {
            v["prev"] = list.get(i.wrapping_sub(1)).map(|x| json!({ "id": x.id, "title": x.title, "status": x.status })).unwrap_or(Value::Null);
            v["next"] = list.get(i + 1).map(|x| json!({ "id": x.id, "title": x.title, "status": x.status })).unwrap_or(Value::Null);
        }
    }
    Ok(Json(v))
}

fn bytes_response(mime: &str, body: Vec<u8>, sandbox: bool) -> Response {
    let mut res = (StatusCode::OK, body).into_response();
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime) { h.insert(header::CONTENT_TYPE, v); }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    if sandbox {
        // Book pages can't run scripts or load things from the internet.
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'self' data:; style-src 'self' 'unsafe-inline' data:; img-src 'self' data:; font-src 'self' data:; script-src 'none'; object-src 'none'"));
    }
    res
}

async fn read_file(State(app): State<App>, Path((id, path)): Path<(i64, String)>) -> Response {
    let Some((it, p)) = item_path(&app, id) else { return StatusCode::NOT_FOUND.into_response() };
    let path = crate::reader::percent_decode(&path);
    let res: anyhow::Result<(String, Vec<u8>)> = tokio::task::spawn_blocking(move || {
        // (a book's page, not a picture in it: with what its style sheet says about slanted and bold words)
        let kind = |f: &str| crate::reader::kind_of(&p) == "epub" && crate::reader::mime_of(f).contains("html");
        match crate::reader::kind_of(&p) {
            "text" => { let c = crate::reader::chapter(&p, &it.title, &path)?; Ok((c.0.to_string(), c.1.into_bytes())) }
            _ if path.contains("~part") || kind(&path) => { let c = crate::reader::chapter(&p, &it.title, &path)?; Ok((c.0.to_string(), c.1.into_bytes())) }
            "epub" => Ok((crate::reader::mime_of(&path).to_string(), crate::reader::zip_read(&p, &path)?)),
            // (the drawings of a saved chapter are next to it)
            "html" if path.starts_with("pictures/") && !path.contains("..") => Ok((crate::reader::mime_of(&path).to_string(), std::fs::read(crate::reader::pictures_of(&p).join(&path[9..]))?)),
            "html" => Ok(("text/html; charset=utf-8".into(), std::fs::read(&p)?)),
            _ => anyhow::bail!("no"),
        }
    }).await.unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")));
    match res {
        Ok((mime, body)) => bytes_response(&mime, body, true),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `w`: how wide a PDF's page is drawn (when you zoom in).
async fn read_page(State(app): State<App>, Path((id, n)): Path<(i64, usize)>, q: Q) -> Response {
    let wide = qs(&q, "w").and_then(|w| w.parse::<u32>().ok()).unwrap_or(crate::reader::PDF_WIDE).clamp(200, 4096);
    let Some((_, p)) = item_path(&app, id) else { return StatusCode::NOT_FOUND.into_response() };
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<(String, Vec<u8>)> {
        let list = crate::reader::image_list(&p)?;
        let name = list.get(n).ok_or_else(|| anyhow::anyhow!("no page"))?;
        Ok((crate::reader::mime_of(name).to_string(), crate::reader::read_page_wide(&p, name, wide)?))
    }).await;
    match res {
        Ok(Ok((mime, body))) => bytes_response(&mime, body, false),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Cover: the book's own cover image, or the first page of a comic chapter (cached).
async fn read_cover(State(app): State<App>, Path(id): Path<i64>) -> Response {
    let cache = app.data.join("covers").join(format!("r{id}.img"));
    if let Ok(b) = std::fs::read(&cache) {
        let mime = if b.starts_with(&[0x89, b'P']) { "image/png" } else if b.starts_with(b"RIFF") { "image/webp" } else { "image/jpeg" };
        return bytes_response(mime, b, false);
    }
    let Some((_, p)) = item_path(&app, id) else { return StatusCode::NOT_FOUND.into_response() };
    let got = tokio::task::spawn_blocking(move || -> Option<Vec<u8>> {
        match crate::reader::kind_of(&p) {
            "epub" => { let info = crate::reader::epub_info(&p).ok()?; crate::reader::zip_read(&p, info["cover"].as_str()?).ok() }
            "images" => { let l = crate::reader::image_list(&p).ok()?; crate::reader::read_page(&p, l.first()?).ok() }
            _ => None,
        }
    }).await.ok().flatten();
    match got {
        Some(b) => {
            let _ = std::fs::create_dir_all(cache.parent().unwrap());
            let _ = std::fs::write(&cache, &b);
            let mime = if b.starts_with(&[0x89, b'P']) { "image/png" } else if b.starts_with(b"RIFF") { "image/webp" } else { "image/jpeg" };
            bytes_response(mime, b, false)
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn catalogs_list(State(app): State<App>) -> R {
    Ok(Json(json!(app.db.catalogs())))
}

async fn catalogs_add(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let t = |k: &str| b[k].as_str().unwrap_or("").to_string();
    Ok(Json(catalog_save(&app, t("url").trim(), &t("title"), t("username").trim(), &t("password")).await?))
}
pub async fn catalog_save(app: &App, url: &str, title: &str, user: &str, pass: &str) -> anyhow::Result<Value> {
    if !url.starts_with("http") { anyhow::bail!("Paste the catalog's address (starts with http)"); }
    let had = app.db.catalogs().into_iter().find(|c| c.url == url);
    // Save first (so the login is used), then check it opens.
    let id = app.db.catalog_add(url, title, user, pass, false)?;
    match crate::books::opds_open(app, url).await {
        Ok(feed) => {
            let title = Some(title).filter(|t| !t.is_empty()).map(String::from).or(feed["title"].as_str().filter(|t| !t.is_empty()).map(String::from)).unwrap_or_else(|| crate::books::host_of(url));
            app.db.catalog_add(url, &title, user, pass, false)?;
            Ok(json!({ "id": id, "title": title, "entries": feed["entries"].as_array().map(|a| a.len()).unwrap_or(0) }))
        }
        Err(e) => { match had { Some(o) => { let _ = app.db.catalog_add(url, &o.title, &o.username, &o.password, false); } None => app.db.catalog_remove(id) } Err(e) }
    }
}

async fn catalogs_remove(State(app): State<App>, Extension(Local(local)): Extension<Local>, Path(id): Path<i64>) -> R {
    pc_only(local)?;
    app.db.catalog_remove(id);
    Ok(Json(json!({ "ok": true })))
}

async fn catalogs_open(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> R {
    let url = q.get("url").cloned().unwrap_or_default();
    let url = match q.get("q") {
        Some(term) => {
            let root = crate::books::opds_open(&app, &url).await?;
            let tpl = root["search"].as_str().ok_or_else(|| anyhow::anyhow!("This catalog has no search"))?;
            crate::books::fill(tpl, term)
        }
        None => url,
    };
    let mut v = crate::books::opds_open(&app, &url).await?;
    v["url"] = json!(url);
    Ok(Json(v))
}

/// Show a file or folder in Explorer (PC only).
async fn reveal(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    pc_only(local)?;
    let p = std::path::PathBuf::from(b["path"].as_str().unwrap_or(""));
    let media = std::path::PathBuf::from(app.settings().media_dir);
    let target = if p.is_dir() { p.clone() } else { p.parent().map(|x| x.to_path_buf()).unwrap_or(p.clone()) };
    if !target.exists() { return Err(anyhow::anyhow!("That folder doesn't exist anymore").into()); }
    let _ = media;
    open::that_detached(&target)?;
    Ok(Json(json!({ "ok": true })))
}

/// "Mark as watched" for movies and episodes from the add-ons, also ones that aren't in your library.
async fn discover_seen(State(app): State<App>, Json(b): Json<Value>) -> R {
    let ids: Vec<String> = b["ids"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    let on = b["seen"] != false;
    let items = app.db.set_seen(&ids, on);
    app.db.set_watched(&items, on);
    app.db.from_start(&items);
    if on { crate::track::watched(&app, &items); }
    Ok(Json(json!({ "count": ids.len() })))
}

/// Which episodes of a show (or which movie) are already in your library, and their state.
async fn discover_have(State(app): State<App>, Path(id): Path<String>) -> R {
    let mut out = serde_json::Map::new();
    // (streamed from one place and saved from another: the saved one counts, else the last one you were in)
    let mut items = app.db.items_for_title(&id);
    items.sort_by_key(|i| (i.status == "done", i.status == "downloading", i.last_played));
    for it in items {
        if let Some(m) = &it.meta_id {
            out.insert(m.clone(), json!({ "id": it.id, "status": it.status, "watched": it.watched, "position": it.position, "duration": it.duration, "last_played": it.last_played }));
        }
    }
    for m in app.db.seen(&id) { out.entry(m).or_insert(json!({}))["watched"] = json!(true); }
    Ok(Json(Value::Object(out)))
}

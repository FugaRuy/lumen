//! Looking things up with yt-dlp: playlists/channels/feeds, direct stream URLs, podcast search.
use crate::{db::Entry, App};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Serialize, Debug)]
pub struct Probe {
    pub url: String,
    pub title: String,
    pub kind: String, // single | playlist | feed
    pub uploader: String,
    pub source_url: String,
    pub thumb: String,
    pub entries: Vec<Entry>,
}

pub(crate) const AUDIO_EXT: [&str; 8] = ["mp3", "m4a", "aac", "opus", "ogg", "wav", "flac", "oga"];

pub(crate) async fn run_json(app: &App, args: &[String]) -> Result<Value> {
    let mut c = app.ytdlp();
    c.args(["--no-warnings", "--ignore-config", "--no-check-formats"]);
    if let Some(ff) = &app.tools.ffmpeg_dir {
        c.arg("--ffmpeg-location").arg(ff);
    }
    c.args(args);
    let out = tokio::time::timeout(Duration::from_secs(240), c.output())
        .await
        .map_err(|_| anyhow!("That took too long to look up. Try again"))?
        .map_err(|e| anyhow!("Couldn't start yt-dlp ({e}). See Settings → Advanced → yt-dlp."))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let line = stdout.lines().rev().find(|l| l.trim_start().starts_with('{'));
    match line {
        Some(l) => Ok(serde_json::from_str(l)?),
        None => {
            let err = String::from_utf8_lossy(&out.stderr);
            let msg = err.lines().filter(|l| l.contains("ERROR")).next_back().unwrap_or(err.trim());
            let msg = msg.replace("ERROR: ", "");
            if msg.trim().is_empty() { bail!("Lumen couldn't get anything from that link"); }
            bail!("{}", friendly(&msg.chars().take(400).collect::<String>()))
        }
    }
}

pub(crate) fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

pub(crate) fn best_thumb(v: &Value) -> String {
    if let Some(t) = v.get("thumbnail").and_then(Value::as_str) {
        return t.to_string();
    }
    let Some(list) = v.get("thumbnails").and_then(Value::as_array) else { return String::new() };
    // Prefer a mid-sized thumbnail: big enough for cards, small enough to load fast on a phone.
    let mut best: Option<(&Value, i64)> = None;
    for t in list {
        let w = t.get("width").and_then(Value::as_i64).unwrap_or(0);
        let score = if w == 0 { 1 } else if w <= 720 { w } else { 720 - (w - 720) / 4 };
        if best.is_none_or(|(_, b)| score >= b) {
            best = Some((t, score));
        }
    }
    best.map(|(t, _)| s(t, "url")).unwrap_or_default()
}

fn entry_from(v: &Value, i: usize) -> Option<Entry> {
    // Flat entries point at their page via "url"; full entries carry "webpage_url".
    let mut url = if s(v, "_type") == "url" { s(v, "url") } else { s(v, "webpage_url") };
    if url.is_empty() {
        url = s(v, "url");
    }
    if !url.starts_with("http") {
        let id = s(v, "id");
        if s(v, "ie_key") == "Youtube" && !id.is_empty() {
            url = format!("https://www.youtube.com/watch?v={id}");
        } else {
            return None;
        }
    }
    let ext = s(v, "ext");
    let lower = url.to_lowercase();
    let path_ext = lower.split(['?', '#']).next().unwrap_or("").rsplit('.').next().unwrap_or("").to_string();
    let audio = s(v, "vcodec") == "none"
        || AUDIO_EXT.contains(&ext.as_str())
        || AUDIO_EXT.contains(&path_ext.as_str());
    let title = s(v, "title");
    Some(Entry {
        title: if title.is_empty() { format!("Episode {}", i + 1) } else { title },
        uploader: { let u = s(v, "uploader"); if u.is_empty() { s(v, "channel") } else { u } },
        duration: v.get("duration").and_then(Value::as_f64),
        thumb: best_thumb(v),
        season: v.get("season_number").and_then(Value::as_i64),
        episode: v.get("episode_number").and_then(Value::as_i64),
        idx: v.get("playlist_index").and_then(Value::as_i64).unwrap_or(i as i64 + 1),
        audio,
        url,
        ..Default::default()
    })
}

fn entries_dup_page(entry: &str, page: &str) -> bool {
    entry.trim_end_matches('/') == page.trim_end_matches('/')
}

fn is_channel(url: &str) -> bool {
    ["/@", "/channel/", "/c/", "/user/"].iter().any(|p| url.contains(p))
}

pub async fn probe(app: &App, url: &str, limit: Option<u32>) -> Result<Probe> {
    let mut url = url.trim().to_string();
    for _ in 0..2 {
        let mut args = vec!["-J".to_string(), "--flat-playlist".to_string()];
        if let Some(n) = limit {
            args.push("-I".into());
            args.push(format!("1:{n}"));
        }
        args.push(url.clone());
        let v = run_json(app, &args).await?;

        if s(&v, "_type") == "playlist" {
            let raw = v.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
            // A YouTube channel's front page lists its tabs; jump into the Videos tab.
            let tabs = !raw.is_empty() && raw.iter().all(|e| s(e, "ie_key") == "YoutubeTab" || s(e, "_type") == "playlist");
            if tabs {
                let pick = raw.iter().map(|e| s(e, "url")).find(|u| u.ends_with("/videos"))
                    .or_else(|| raw.first().map(|e| s(e, "url")))
                    .filter(|u| u.starts_with("http"));
                if let Some(u) = pick {
                    url = u;
                    continue;
                }
            }
            let mut entries: Vec<Entry> = raw.iter().enumerate().filter_map(|(i, e)| entry_from(e, i)).collect();
            // Several videos embedded in one page share its URL; use each one's own media link instead.
            let mut seen = std::collections::HashSet::new();
            for (e, r) in entries.iter_mut().zip(raw.iter()) {
                if !seen.insert(e.url.clone()) {
                    let direct = s(r, "url");
                    if direct.starts_with("http") && seen.insert(direct.clone()) { e.url = direct; }
                }
            }
            if let (Some(first), Some(r0)) = (entries.first_mut(), raw.first()) {
                let direct = s(r0, "url");
                if entries_dup_page(&first.url, &url) && direct.starts_with("http") { first.url = direct; }
            }
            let lower = url.to_lowercase();
            let all_audio = !entries.is_empty() && entries.iter().all(|e| e.audio);
            let feed = is_channel(&url) || lower.contains("rss") || lower.contains("feed") || lower.ends_with(".xml")
                || (s(&v, "extractor_key") == "Generic" && all_audio);
            let mut title = s(&v, "title");
            for suffix in [" - Videos", " - Home"] {
                if let Some(t) = title.strip_suffix(suffix) { title = t.to_string(); }
            }
            return Ok(Probe {
                title: if title.is_empty() { url.clone() } else { title },
                kind: if feed { "feed".into() } else { "playlist".into() },
                uploader: { let u = s(&v, "uploader"); if u.is_empty() { s(&v, "channel") } else { u } },
                source_url: url.clone(),
                thumb: best_thumb(&v),
                url,
                entries,
            });
        }

        // A single video or episode: group it under its channel when we know one.
        let e = entry_from(&v, 0).ok_or_else(|| anyhow!("Nothing playable found at that link"))?;
        let chan_url = [s(&v, "channel_url"), s(&v, "uploader_url")].into_iter().find(|u| u.starts_with("http"));
        let uploader = e.uploader.clone();
        return Ok(Probe {
            title: e.title.clone(),
            kind: "single".into(),
            source_url: chan_url.unwrap_or_else(|| "lumen:singles".into()),
            uploader: if uploader.is_empty() { "Singles".into() } else { uploader },
            thumb: e.thumb.clone(),
            url,
            entries: vec![e],
        });
    }
    bail!("Couldn't read that channel")
}

/// Does this address give sound or picture straight away, and not a page?
pub(crate) async fn is_media(app: &App, url: &str) -> bool {
    let r = crate::again::AsItIs::as_it_is(app.http.get(url)).header("Range", "bytes=0-1").timeout(Duration::from_secs(6)).send().await;
    r.is_ok_and(|r| r.status().is_success() && r.headers().get("content-type").and_then(|t| t.to_str().ok()).is_some_and(|t| { let t = t.to_lowercase(); t.starts_with("video/") || t.starts_with("audio/") || t.contains("mpegurl") || t.contains("dash+xml") }))
}

/// A direct, browser-playable stream URL (single file with audio+video, or audio only).
pub async fn resolve(app: &App, url: &str, audio: bool) -> Result<String> {
    let lower = url.to_lowercase();
    let path = lower.split('?').next().unwrap_or("");
    if [".mp3", ".m4a", ".m4b", ".mp4", ".m4v", ".mkv", ".webm", ".mov", ".ts", ".aac", ".ogg", ".opus", ".flac", ".wav", ".m3u8", ".mpd"].iter().any(|e| path.ends_with(e)) {
        return Ok(url.to_string());
    }
    // A link that doesn't look like a file can still be one: asking takes a moment, yt-dlp takes seconds.
    if url.starts_with("http") && is_media(app, url).await { return Ok(url.to_string()); }
    let fmt = if audio { "ba[acodec^=mp4a]/ba/b" } else { "b[vcodec!=none][acodec!=none][ext=mp4]/b[vcodec!=none][acodec!=none]/b" };
    let mut c = app.ytdlp();
    c.args(["--no-warnings", "--ignore-config", "--no-playlist", "-g", "-f", fmt, url]);
    let out = tokio::time::timeout(Duration::from_secs(90), c.output())
        .await
        .map_err(|_| anyhow!("That took too long to answer. Try again"))?
        .map_err(|e| anyhow!("Couldn't start yt-dlp ({e}). See Settings → Advanced → yt-dlp."))?;
    let text = String::from_utf8_lossy(&out.stdout);
    match text.lines().find(|l| l.starts_with("http")) {
        Some(u) => Ok(u.trim().to_string()),
        None => {
            let err = String::from_utf8_lossy(&out.stderr);
            bail!("{}", friendly(&err.lines().filter(|l| l.contains("ERROR")).next_back().unwrap_or("Could not stream this").replace("ERROR: ", "")))
        }
    }
}

/// Find free RSS feeds for a podcast by name, or by a Spotify show link (Spotify itself can't be downloaded).
pub async fn podcast_search(app: &App, q: &str) -> Result<Value> {
    let mut term = q.trim().to_string();
    let mut note = String::new();
    if term.contains("spotify.com") {
        let v: Value = app.http.get("https://open.spotify.com/oembed").query(&[("url", term.as_str())])
            .send().await?.json().await?;
        term = s(&v, "title");
        if term.is_empty() {
            bail!("Couldn't read that Spotify link. Try typing the show's name instead.");
        }
        note = format!("Spotify can't be downloaded, so here are free feeds for \"{term}\".");
    }
    // (LUMEN_PODCAST_API: a pretend service for tests.)
    let api = std::env::var("LUMEN_PODCAST_API").unwrap_or_else(|_| "https://itunes.apple.com/search".into());
    let v: Value = app.http.get(api)
        .query(&[("media", "podcast"), ("entity", "podcast"), ("limit", "15"), ("term", term.as_str())])
        .send().await?.json().await?;
    let results: Vec<Value> = v.get("results").and_then(Value::as_array).cloned().unwrap_or_default()
        .into_iter()
        .filter(|r| r.get("feedUrl").is_some())
        .map(|r| json!({
            "name": s(&r, "collectionName"),
            "author": s(&r, "artistName"),
            "feed": s(&r, "feedUrl"),
            "art": s(&r, "artworkUrl600"),
            "episodes": r.get("trackCount"),
        }))
        .collect();
    Ok(json!({ "term": term, "note": note, "results": results }))
}

/// Turn yt-dlp's most common YouTube refusal into something you can act on.
pub fn friendly(msg: &str) -> String {
    let l = msg.to_lowercase();
    if l.contains("not a bot") || l.contains("sign in to confirm") {
        if cfg!(target_os = "android") {
            return "YouTube takes this internet connection for a robot and wants a sign-in. It often works again after switching between Wi-Fi and mobile data, or without a VPN.".to_string();
        }
        return "YouTube wants a sign-in check for this connection. Turn on Advanced → Downloads & formats → \"YouTube sign-in\" \
                (uses your browser's YouTube login) and try again.".to_string();
    }
    if l.contains("could not copy") && l.contains("cookie") {
        return "Couldn't read your browser's cookies. Close that browser completely and try again, or pick Firefox / a cookies.txt file in Advanced → Downloads & formats.".to_string();
    }
    if l.contains("player response") || l.contains("unable to extract") || l.contains("unable to download api page") { return "The site gave something else than a video. Try again in a while".into(); }
    if l.contains("video unavailable") || l.contains("has been removed") { return "This video isn't there any more".into(); }
    if l.contains("private video") { return "This video is private".into(); }
    if l.contains("no space left") { return "The phone is full. Make room in Settings → Storage and try again".into(); }
    // Without the notes for yt-dlp's own makers, and in plain words where the reason is known.
    let short = msg.split("; please report").next().unwrap_or(msg).split(" (caused by").next().unwrap_or(msg);
    let short = short.strip_prefix('[').and_then(|m| m.split_once("] ")).map(|x| x.1).unwrap_or(short).trim();
    if l.contains("unable to connect to proxy") || l.contains("connection refused") { return "The site can't be reached right now".into(); }
    crate::probe::plain(short)
}

/// Subtitles a video site offers (YouTube: uploaded ones, plus automatic captions in the
/// video's own language and English). Remembered for a few hours per video.
pub async fn subtitles(app: &App, it: &crate::db::Item) -> Result<Vec<Value>> {
    use parking_lot::Mutex;
    use std::{collections::HashMap, sync::OnceLock};
    use crate::clock::Since;
    static CACHE: OnceLock<Mutex<HashMap<i64, (Vec<Value>, Since)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((v, t)) = cache.lock().get(&it.id) {
        if t.elapsed() < Duration::from_secs(3 * 3600) { return Ok(v.clone()); }
    }
    if !it.url.starts_with("http") { return Ok(vec![]); }
    let mut c = app.ytdlp();
    c.args(["--no-warnings", "--ignore-config", "--no-playlist", "--skip-download", "-J", &crate::music::stream_target(&it.url)]);
    let out = tokio::time::timeout(Duration::from_secs(60), c.output()).await.map_err(|_| anyhow!("That took too long. Try again"))??;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| anyhow!("No subtitle list"))?;
    let want: Vec<String> = app.settings().sub_langs.split(',').map(|x| x.trim().trim_end_matches(".*").to_lowercase()).filter(|x| !x.is_empty()).collect();
    let pick = |m: &Value, auto: bool| -> Vec<Value> {
        let mut r = vec![];
        for (lang, fmts) in m.as_object().into_iter().flatten() {
            let l = lang.to_lowercase();
            if l == "live_chat" { continue; }
            // Automatic captions come translated into ~150 languages: keep the original and the ones you read.
            if auto && !(l.ends_with("-orig") || l == "en" || want.iter().any(|w| l == *w || l.starts_with(&format!("{w}-")))) { continue; }
            let Some(f) = fmts.as_array().and_then(|a| a.iter().find(|f| f["ext"] == "vtt")) else { continue };
            let name = f["name"].as_str().unwrap_or(lang).to_string();
            let code = l.trim_end_matches("-orig").to_string();
            r.push(json!({ "lang": code, "url": f["url"], "label": if auto && !name.contains("auto") { format!("{name} (auto-generated)") } else { name }, "auto": auto }));
        }
        r
    };
    let mut list = pick(&v["subtitles"], false);
    list.extend(pick(&v["automatic_captions"], true));
    cache.lock().insert(it.id, (list.clone(), Since::now()));
    Ok(list)
}

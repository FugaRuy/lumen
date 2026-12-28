//! Music: search (YouTube Music, SoundCloud), albums & playlists from links (YouTube Music,
//! SoundCloud, Bandcamp, Spotify), your own music folder, lyrics, and downloads in the
//! format you pick (MP3 / M4A / Opus / FLAC) with proper tags and cover art.
//!
//! Spotify doesn't let anyone download its audio, so a Spotify playlist or album is read for
//! its track list and every song is fetched from YouTube Music instead (the way spotDL works).
use crate::again::Again;
use crate::{
    db::{now, Track},
    jobs, ytdlp, App,
};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FORMATS: [&str; 4] = ["mp3", "m4a", "opus", "flac"];
pub const AUDIO_EXT: [&str; 11] = ["mp3", "m4a", "aac", "opus", "ogg", "oga", "flac", "wav", "wma", "alac", "aiff"];

pub fn preset_for(fmt: &str) -> String {
    let f = fmt.trim().to_lowercase();
    format!("music-{}", if FORMATS.contains(&f.as_str()) { f.as_str() } else { "mp3" })
}

pub fn enc(x: &str) -> String {
    jobs::urlenc(x)
}

/// "Artist - Topic" (YouTube's auto channels) → "Artist".
pub fn clean_artist(a: &str) -> String {
    let a = a.trim();
    a.strip_suffix(" - Topic").unwrap_or(a).trim().to_string()
}

fn artists_of(e: &Value) -> String {
    if let Some(list) = e.get("artists").and_then(Value::as_array) {
        let names: Vec<&str> = list.iter().filter_map(|a| a.as_str().or(a["name"].as_str())).collect();
        if !names.is_empty() { return names.join(", "); }
    }
    for k in ["artist", "creator", "uploader", "channel"] {
        let v = ytdlp::s(e, k);
        if !v.is_empty() { return clean_artist(&v); }
    }
    String::new()
}

// ---------------- search ----------------

/// kind: "songs" | "albums" | "soundcloud"
pub async fn search(app: &App, q: &str, kind: &str) -> Result<Value> {
    let q = q.trim();
    if q.is_empty() { return Ok(json!([])); }
    // YouTube Music's own search gives artist, album, length and cover art; yt-dlp is the fallback.
    if kind != "soundcloud" {
        match ytm_search(app, q, kind).await {
            Ok(list) if !list.is_empty() => return Ok(Value::Array(list)),
            Ok(_) => {}
            Err(e) => eprintln!("YouTube Music search: {e:#}"),
        }
    }
    let urls: Vec<String> = match kind {
        "albums" => vec![format!("https://music.youtube.com/search?q={}#albums", enc(q))],
        "soundcloud" => vec![format!("scsearch20:{q}")],
        _ => vec![format!("https://music.youtube.com/search?q={}#songs", enc(q)), format!("ytsearch20:{q} song")],
    };
    let mut last_err = None;
    for u in urls {
        let args = vec!["-J".into(), "--flat-playlist".into(), "-I".into(), "1:24".into(), u.clone()];
        match ytdlp::run_json(app, &args).await {
            Ok(v) => {
                let list = parse_search(&v, kind);
                if !list.is_empty() { return Ok(Value::Array(list)); }
            }
            Err(e) => last_err = Some(e),
        }
    }
    match last_err {
        Some(e) => Err(e),
        None => Ok(json!([])),
    }
}

pub fn parse_search(v: &Value, kind: &str) -> Vec<Value> {
    let entries = v.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    entries.iter().filter_map(|e| {
        let mut url = ytdlp::s(e, "url");
        if url.is_empty() { url = ytdlp::s(e, "webpage_url"); }
        if url.is_empty() {
            let id = ytdlp::s(e, "id");
            if id.is_empty() { return None; }
            url = format!("https://music.youtube.com/watch?v={id}");
        }
        let title = ytdlp::s(e, "title");
        if title.is_empty() { return None; }
        let album_like = kind == "albums" || url.contains("/browse/") || url.contains("list=") || ytdlp::s(e, "_type") == "playlist";
        Some(json!({
            "url": url, "title": title, "artist": artists_of(e),
            "album": ytdlp::s(e, "album"),
            "duration": e.get("duration").and_then(Value::as_f64),
            "thumb": ytdlp::best_thumb(e),
            "kind": if album_like { "album" } else { "song" },
        }))
    }).collect()
}

const YTM_VERSION: &str = "1.20260707.12.00";
const YTM_SONGS: &str = "EgWKAQIIAWoKEAoQAxAEEAkQBQ==";
const YTM_ALBUMS: &str = "EgWKAQIYAWoKEAoQAxAEEAkQBQ==";

async fn ytm_search(app: &App, q: &str, kind: &str) -> Result<Vec<Value>> {
    let body = json!({
        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": YTM_VERSION, "hl": "en", "gl": "US" } },
        "query": q,
        "params": if kind == "albums" { YTM_ALBUMS } else { YTM_SONGS },
    });
    let v: Value = app.http.post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
        .header("Origin", "https://music.youtube.com")
        .header("X-Youtube-Client-Name", "67")
        .header("X-Youtube-Client-Version", YTM_VERSION)
        .json(&body).again().await?.error_for_status()?.json().await?;
    Ok(parse_ytm(&v, kind))
}

fn collect<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>, depth: u32) {
    if depth > 30 { return; }
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == key { out.push(x); } else { collect(x, key, out, depth + 1); }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| collect(x, key, out, depth + 1)),
        _ => {}
    }
}

fn is_dur(t: &str) -> Option<f64> {
    let parts: Vec<&str> = t.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 || !parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) { return None; }
    Some(parts.iter().fold(0.0, |acc, p| acc * 60.0 + p.parse::<f64>().unwrap_or(0.0)))
}

/// Bigger cover art from Google's image server (sizes are part of the URL).
pub(crate) fn big_thumb(u: &str) -> String {
    match u.rfind('=') {
        Some(i) if u.contains("googleusercontent.com") && u[i..].starts_with("=w") => format!("{}=w544-h544-l90-rj", &u[..i]),
        _ => u.to_string(),
    }
}

pub fn parse_ytm(v: &Value, kind: &str) -> Vec<Value> {
    let mut items = vec![];
    collect(v, "musicResponsiveListItemRenderer", &mut items, 0);
    let mut out = vec![];
    for r in items {
        let col = |n: usize| r["flexColumns"][n]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array().cloned().unwrap_or_default();
        let title: String = col(0).iter().filter_map(|x| x["text"].as_str()).collect();
        if title.is_empty() { continue; }
        let (mut artists, mut album, mut duration, mut plain) = (vec![], String::new(), None, vec![]);
        for run in col(1) {
            let t = run["text"].as_str().unwrap_or("").trim().to_string();
            if t.is_empty() || t == "•" || t == "&" || t == "," { continue; }
            let nav = &run["navigationEndpoint"]["browseEndpoint"];
            let page = nav["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"].as_str().unwrap_or("");
            let bid = nav["browseId"].as_str().unwrap_or("");
            if page.contains("ARTIST") || page.contains("USER_CHANNEL") || bid.starts_with("UC") { artists.push(t); }
            else if page.contains("ALBUM") || bid.starts_with("MPRE") { album = t; }
            else if let Some(d) = is_dur(&t) { duration = Some(d); }
            else { plain.push(t); }
        }
        // Text-only runs look like "Song • Artist • Album • 3:12" or "Album • Artist • 2001".
        let label = ["Song", "Video", "Album", "Single", "EP", "Playlist", "Episode"];
        let rest: Vec<String> = plain.into_iter().filter(|t| !label.contains(&t.as_str()) && !(t.len() == 4 && t.chars().all(|c| c.is_ascii_digit()))).collect();
        if artists.is_empty() { if let Some(a) = rest.first() { artists.push(a.clone()); } }
        let thumbs = r["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].as_array();
        let thumb = thumbs.and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(big_thumb).unwrap_or_default();
        let vid = r["playlistItemData"]["videoId"].as_str()
            .or(r["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"]["videoId"].as_str());
        let browse = r["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().unwrap_or("");
        let (url, k) = if kind == "albums" && !browse.is_empty() {
            (format!("https://music.youtube.com/browse/{browse}"), "album")
        } else if let Some(id) = vid {
            (format!("https://music.youtube.com/watch?v={id}"), "song")
        } else if !browse.is_empty() {
            (format!("https://music.youtube.com/browse/{browse}"), "album")
        } else { continue };
        out.push(json!({ "url": url, "title": title, "artist": artists.join(", "), "album": album, "duration": duration, "thumb": thumb, "kind": k }));
    }
    out
}

// ---------------- Spotify (track lists only) ----------------

/// open.spotify.com/(intl-xx/)(playlist|album|track)/ID → ("playlist", ID)
pub fn spotify_ref(url: &str) -> Option<(String, String)> {
    let u = url.trim();
    if let Some(rest) = u.strip_prefix("spotify:") {
        let mut p = rest.split(':');
        let (t, id) = (p.next()?, p.next()?);
        return ["playlist", "album", "track"].contains(&t).then(|| (t.to_string(), id.to_string()));
    }
    if !u.contains("open.spotify.com/") { return None; }
    let path = u.split("open.spotify.com/").nth(1)?;
    let mut parts = path.split(['/', '?', '#']).filter(|x| !x.is_empty());
    let mut t = parts.next()?;
    if t.starts_with("intl-") || t == "embed" { t = parts.next()?; }
    let id = parts.next()?;
    (["playlist", "album", "track"].contains(&t) && id.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| (t.to_string(), id.to_string()))
}

fn find_key<'a>(v: &'a Value, key: &str, depth: u32) -> Option<&'a Value> {
    if depth > 12 { return None; }
    match v {
        Value::Object(m) => {
            if let Some(x) = m.get(key) { return Some(x); }
            m.values().find_map(|x| find_key(x, key, depth + 1))
        }
        Value::Array(a) => a.iter().find_map(|x| find_key(x, key, depth + 1)),
        _ => None,
    }
}

/// Reads the public embed page: (title, cover, tracks). Track URLs are "spotify:<uri>|<artist> - <title>".
pub fn parse_spotify_embed(html: &str, kind: &str) -> Result<(String, String, Vec<Track>)> {
    let start = html.find("id=\"__NEXT_DATA__\"").ok_or_else(|| anyhow!("Spotify page didn't have a track list"))?;
    let body = &html[start..];
    let open = body.find('>').ok_or_else(|| anyhow!("bad page"))? + 1;
    let close = body[open..].find("</script>").ok_or_else(|| anyhow!("bad page"))?;
    let data: Value = serde_json::from_str(&body[open..open + close])?;
    let entity = find_key(&data, "entity", 0).ok_or_else(|| anyhow!("Spotify page didn't have a track list"))?;
    let title = entity["name"].as_str().or(entity["title"].as_str()).unwrap_or("Spotify").to_string();
    let cover = entity["coverArt"]["sources"].as_array()
        .and_then(|s| s.iter().max_by_key(|x| x["width"].as_i64().unwrap_or(0)))
        .and_then(|x| x["url"].as_str())
        .or(entity["visualIdentity"]["image"][0]["url"].as_str())
        .unwrap_or("").to_string();
    let album_artist = entity["subtitle"].as_str().unwrap_or("").to_string();
    let artist_of = |t: &Value| -> String {
        if let Some(s) = t["subtitle"].as_str() { return s.replace('\u{a0}', " "); }
        t["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
    };
    let mut tracks = vec![];
    if let Some(list) = entity["trackList"].as_array() {
        for (i, t) in list.iter().enumerate() {
            let name = t["title"].as_str().or(t["name"].as_str()).unwrap_or("").to_string();
            if name.is_empty() { continue; }
            let uri = t["uri"].as_str().unwrap_or("").to_string();
            let artist = { let a = artist_of(t); if a.is_empty() { album_artist.clone() } else { a } };
            tracks.push(Track {
                url: format!("spotify:{}|{} - {}", if uri.is_empty() { format!("{title}:{i}") } else { uri }, artist, name),
                title: name,
                artist,
                album: if kind == "album" { title.clone() } else { String::new() },
                track: (kind == "album").then_some(i as i64 + 1),
                duration: t["duration"].as_f64().map(|ms| ms / 1000.0),
                thumb: cover.clone(),
            });
        }
    } else if kind == "track" {
        let uri = entity["uri"].as_str().unwrap_or("").to_string();
        let artist = artist_of(entity);
        tracks.push(Track {
            url: format!("spotify:{uri}|{artist} - {title}"),
            title: title.clone(), artist, duration: entity["duration"].as_f64().map(|ms| ms / 1000.0),
            thumb: cover.clone(), ..Default::default()
        });
    }
    if kind == "track" { tracks.truncate(1); }
    if tracks.is_empty() { bail!("there are no songs in it, or it's private"); }
    Ok((title, cover, tracks))
}

pub async fn spotify_tracks(app: &App, kind: &str, id: &str) -> Result<(String, String, Vec<Track>)> {
    // (the tests' own Spotify)
    let url = format!("{}/embed/{kind}/{id}", std::env::var("LUMEN_SPOTIFY").unwrap_or_else(|_| "https://open.spotify.com".into()));
    let html = app.http.get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
        .header("Accept-Language", "en")
        .again().await.map_err(|e| anyhow!("Couldn't reach Spotify: {e}"))?
        .error_for_status().map_err(|e| if e.status().is_some_and(|s| s == 404) { anyhow!("it isn't on Spotify any more, or it's private") } else { anyhow!("Spotify said no: {e}") })?
        .text().await?;
    parse_spotify_embed(&html, kind)
}

// ---------------- adding albums / playlists / songs ----------------

pub struct Added {
    pub source_id: i64,
    pub title: String,
    pub tracks: usize,
    pub queued: usize,
    pub ids: Vec<i64>,
}

/// Add a link (song, album, playlist, artist page, Spotify list) to the music library,
/// optionally downloading everything right away.
pub async fn add(app: &App, url: &str, download: bool, fmt: &str, hint: Option<Track>) -> Result<Added> {
    let url = url.trim();
    // A song picked from search already has its details: no need to look it up again.
    let hint = hint.filter(|h| !h.title.is_empty() && url.contains("watch?v=") && !url.contains("list="));
    let (source_url, title, kind, thumb, tracks) = if let Some(h) = hint {
        ("lumen:songs".to_string(), "Songs".to_string(), "playlist".to_string(), String::new(), vec![Track { url: url.to_string(), ..h }])
    } else if let Some((kind, id)) = spotify_ref(url) {
        let (title, cover, tracks) = spotify_tracks(app, &kind, &id).await?;
        let src = if kind == "track" { "lumen:songs".to_string() } else { format!("https://open.spotify.com/{kind}/{id}") };
        (src, if kind == "track" { "Songs".to_string() } else { title }, if kind == "album" { "album" } else { "playlist" }.to_string(), cover, tracks)
    } else {
        let p = crate::links::probe(app, url, Some(500)).await?;
        let single = p.kind == "single";
        let artist = if single && p.uploader == "Singles" { String::new() } else { clean_artist(&p.uploader) };
        let lower = p.source_url.to_lowercase();
        let is_album = !single && (lower.contains("olak5uy") || lower.contains("/browse/mpre") || lower.contains("/album/")
            || p.title.to_lowercase().starts_with("album - "));
        let album = p.title.trim_start_matches("Album - ").to_string();
        let tracks: Vec<Track> = p.entries.iter().enumerate().map(|(i, e)| Track {
            url: e.url.clone(),
            title: e.title.clone(),
            artist: { let a = clean_artist(&e.uploader); if a.is_empty() { artist.clone() } else { a } },
            album: if is_album { album.clone() } else { String::new() },
            track: is_album.then_some(i as i64 + 1),
            duration: e.duration,
            thumb: if e.thumb.is_empty() { p.thumb.clone() } else { e.thumb.clone() },
        }).collect();
        if single {
            ("lumen:songs".into(), "Songs".into(), "playlist".into(), String::new(), tracks)
        } else {
            (p.source_url.clone(), album, if is_album { "album" } else { "playlist" }.into(), p.thumb.clone(), tracks)
        }
    };
    let sid = app.db.upsert_music_source(&source_url, &title, &kind, &thumb)?;
    let mut queued = 0;
    let mut ids = vec![];
    let preset = preset_for(fmt);
    // Loose songs keep piling into "Songs"; give each a fresh position at the end.
    let base = if source_url == "lumen:songs" { now() } else { 0 };
    for (i, t) in tracks.iter().enumerate() {
        let (id, _) = app.db.insert_track(sid, t, base + i as i64)?;
        ids.push(id);
        if download && jobs::enqueue_download(app, id, &preset).is_some() { queued += 1; }
    }
    Ok(Added { source_id: sid, title, tracks: tracks.len(), queued, ids })
}

// ---------------- your own music folder ----------------

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 6 || out.len() > 20000 { return; }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, depth + 1, out);
        } else if p.extension().and_then(|x| x.to_str()).map(|x| AUDIO_EXT.contains(&x.to_lowercase().as_str())).unwrap_or(false) {
            out.push(p);
        }
    }
}

fn tagv(tags: &Value, k: &str) -> String {
    if let Some(m) = tags.as_object() {
        for (key, v) in m {
            if key.eq_ignore_ascii_case(k) { return v.as_str().unwrap_or("").trim().to_string(); }
        }
    }
    String::new()
}

async fn read_tags(app: &App, file: &Path) -> (Value, Option<f64>) {
    let out = tokio::time::timeout(Duration::from_secs(20),
        crate::tools::cmd(&crate::media::tool(app, "ffprobe"))
            .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]).arg(file).output()).await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            let v: Value = serde_json::from_slice(&o.stdout).unwrap_or(Value::Null);
            let d = v["format"]["duration"].as_str().and_then(|x| x.parse().ok());
            // (.ogg and .opus keep them with the sound, the others with the file)
            let mut tags = v["format"]["tags"].as_object().cloned().unwrap_or_default();
            for (k, t) in v["streams"].as_array().into_iter().flatten().filter(|s| s["codec_type"] == "audio").flat_map(|s| s["tags"].as_object().cloned().unwrap_or_default()) { tags.entry(k).or_insert(t); }
            (if tags.is_empty() { Value::Null } else { Value::Object(tags) }, d)
        }
        _ => (Value::Null, None),
    }
}

/// How long a file on the phone is, when that isn't known yet (the parts of an audiobook you haven't played).
pub async fn length_of(app: &App, id: i64) -> Option<f64> {
    let it = app.db.item(id).filter(|i| i.status == "done" && !i.file.is_empty())?;
    if let Some(d) = it.duration.filter(|d| *d > 0.0) { return Some(d); }
    let d = read_tags(app, Path::new(&it.file)).await.1.filter(|d| *d > 0.0)?;
    let _ = app.db.conn().execute("UPDATE items SET duration=?2 WHERE id=?1", rusqlite::params![id, d]);
    Some(d)
}

/// Bring in music you already have. Files stay where they are; Lumen just lists them.
pub async fn import_folder(app: &App, folder: &str) -> Result<Value> {
    let root = PathBuf::from(folder.trim());
    if !root.is_dir() { bail!("That folder doesn't exist"); }
    let mut files = vec![];
    walk(&root, 0, &mut files);
    if files.is_empty() { bail!("No music files found in that folder"); }
    import_files(app, &root, &files).await
}

/// The same for a list of files (the phone finds them itself). Ones already in the library are quick.
pub async fn import_files(app: &App, root: &Path, files: &[PathBuf]) -> Result<Value> {
    let (mut added, mut albums) = (0usize, std::collections::HashSet::new());
    for f in files {
        if let Some(it) = app.db.item_by_url(&format!("file:{}", f.display())).and_then(|i| app.db.item(i)) { albums.extend(it.source_id); continue; }
        let (tags, duration) = read_tags(app, f).await;
        let parent = f.parent().unwrap_or(root);
        let folder_name = parent.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "Music".into());
        let album = { let a = tagv(&tags, "album"); if a.is_empty() { folder_name.clone() } else { a } };
        let artist = { let a = tagv(&tags, "album_artist"); if a.is_empty() { tagv(&tags, "artist") } else { a } };
        let title = { let t = tagv(&tags, "title"); if t.is_empty() { f.file_stem().map(|x| x.to_string_lossy().replace('_', " ")).unwrap_or_default() } else { t } };
        // Without any tags the file's name says who it is: "03 Juno Vale - Paper Boats".
        let (artist, title) = if artist.is_empty() && tagv(&tags, "title").is_empty() { let (a, t) = guess_artist_title("", crate::re!(r"^\d{1,3}[\s.\-]+").replace(&title, "").trim()); if t.is_empty() { (artist, title) } else { (a, t) } } else { (artist, title) };
        let track = tagv(&tags, "track").split('/').next().and_then(|x| x.trim().parse::<i64>().ok());
        let src_url = format!("local:{}#{}", parent.display(), album);
        let sid = app.db.upsert_music_source(&src_url, &album, "album", "")?;
        albums.insert(sid);
        let t = Track {
            url: format!("file:{}", f.display()), title,
            artist: { let a = tagv(&tags, "artist"); if a.is_empty() { artist.clone() } else { a } },
            album: album.clone(), track, duration, thumb: String::new(),
        };
        let (id, new) = app.db.insert_track(sid, &t, track.unwrap_or(0))?;
        app.db.set_local_done(id, &f.to_string_lossy());
        if new { added += 1; }
    }
    Ok(json!({ "files": files.len(), "added": added, "albums": albums.len() }))
}

/// Cover art for a song: the picture embedded in its file (kept on disk after the first look).
pub async fn cover_of(app: &App, id: i64, file: &str) -> Option<Vec<u8>> {
    let cache = app.data.join("covers").join(format!("{id}.jpg"));
    let miss = app.data.join("covers").join(format!("{id}.none"));
    if let Ok(b) = std::fs::read(&cache) { return Some(b); }
    if miss.exists() { return None; }
    let got = extract_cover(app, file).await;
    let _ = std::fs::create_dir_all(cache.parent().unwrap());
    match &got {
        Some(b) => { let _ = crate::write_whole(&cache, b); }
        None => { let _ = std::fs::write(&miss, b""); }
    }
    got
}

async fn extract_cover(app: &App, file: &str) -> Option<Vec<u8>> {
    let out = tokio::time::timeout(Duration::from_secs(15),
        crate::tools::cmd(&crate::media::tool(app, "ffmpeg"))
            .args(["-v", "error", "-i"]).arg(file)
            .args(["-an", "-frames:v", "1", "-vf", "scale=400:-2", "-f", "image2", "-c:v", "mjpeg", "-"]).output()).await.ok()?.ok()?;
    (out.status.success() && out.stdout.len() > 100).then_some(out.stdout)
}

// ---------------- lyrics (LRCLIB, free & open) ----------------

pub async fn lyrics(app: &App, id: i64) -> Result<Value> {
    let it = app.db.item(id).ok_or_else(|| anyhow!("No such song"))?;
    if it.status == "done" && !it.file.is_empty() { if let Some(own) = own_lyrics(app, Path::new(&it.file)).await { return Ok(own); } }
    let cache = app.data.join("lyrics").join(format!("{id}.json"));
    if let Ok(s) = std::fs::read_to_string(&cache) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) { return Ok(v); }
    }
    let (artist, title) = guess_artist_title(&it.artist, &it.title);
    let ua = "Lumen/0.1 (personal media app; https://github.com/FugaRuy/lumen)";
    let mut url = format!("https://lrclib.net/api/get?artist_name={}&track_name={}", enc(&artist), enc(&title));
    if !it.album.is_empty() { url += &format!("&album_name={}", enc(&it.album)); }
    if let Some(d) = it.duration { url += &format!("&duration={}", d.round() as i64); }
    let (mut hit, mut answered): (Option<Value>, bool) = (None, false);
    if let Ok(r) = app.http.get(&url).header("User-Agent", ua).again().await {
        answered = true;
        if r.status().is_success() { hit = r.json::<Value>().await.ok(); }
    }
    if hit.is_none() {
        let q = format!("https://lrclib.net/api/search?q={}", enc(&format!("{artist} {title}")));
        if let Ok(r) = app.http.get(&q).header("User-Agent", ua).again().await {
            answered = true;
            if let Ok(Value::Array(list)) = r.json::<Value>().await { hit = same_version(list, it.duration); }
        }
    }
    let v = match hit {
        Some(h) => json!({
            "found": true, "synced": h["syncedLyrics"], "plain": h["plainLyrics"],
            "instrumental": h["instrumental"].as_bool().unwrap_or(false),
        }),
        None => json!({ "found": false, "unreachable": !answered }),
    };
    if v["found"].as_bool() == Some(true) {
        let _ = std::fs::create_dir_all(cache.parent().unwrap());
        let _ = crate::write_whole(&cache, v.to_string());
    }
    Ok(v)
}

/// Lyrics that came with the song: an .lrc file next to it, or written in the file itself.
async fn own_lyrics(app: &App, file: &Path) -> Option<Value> {
    let beside = std::fs::read(file.with_extension("lrc")).ok().map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string());
    let words = match beside.filter(|t| !t.trim().is_empty()) {
        Some(t) => t,
        None => read_tags(app, file).await.0.as_object()?.iter().filter(|(k, _)| { let k = k.to_lowercase(); k.starts_with("lyrics") || k.ends_with("syncedlyrics") }).filter_map(|(_, v)| v.as_str()).map(String::from).max_by_key(|t| (has_times(t), t.len())).filter(|t| !t.trim().is_empty())?,
    };
    Some(if has_times(&words) { json!({ "found": true, "synced": words, "plain": null }) } else { json!({ "found": true, "synced": null, "plain": words }) })
}
fn has_times(t: &str) -> bool { t.lines().filter(|l| crate::re!(r"^\s*\[\d{1,3}:\d{1,2}").is_match(l)).count() > 1 }

/// Of what a search gave: lyrics whose times fit this recording. When only another version is there (live, longer), its words
/// without the times.
fn same_version(list: Vec<Value>, long: Option<f64>) -> Option<Value> {
    let has = |v: &Value, k: &str| v[k].as_str().is_some_and(|t| !t.trim().is_empty());
    let off = |v: &Value| match (long, v["duration"].as_f64()) { (Some(a), Some(b)) => (a - b).abs(), _ => 0.0 };
    let mut l: Vec<Value> = list.into_iter().filter(|v| has(v, "syncedLyrics") || has(v, "plainLyrics")).collect();
    l.sort_by_key(|v| (off(v) > 4.0, !has(v, "syncedLyrics"))); // (else in the order they came: the best match first)
    let mut v = l.into_iter().next()?;
    if off(&v) > 4.0 { if has(&v, "plainLyrics") { v["syncedLyrics"] = Value::Null; } else { return None; } }
    Some(v)
}

/// Video titles often look like "Artist - Song (Official Video)".
pub fn guess_artist_title(artist: &str, title: &str) -> (String, String) {
    let mut t = title.to_string();
    for junk in ["(Official Video)", "(Official Music Video)", "(Official Audio)", "(Lyrics)", "(Lyric Video)", "[Official Video]",
                 "(Official Visualizer)", "(Audio)", "[Official Audio]", "(Visualizer)", "(Official Lyric Video)"] {
        if let Some(p) = t.to_ascii_lowercase().find(&junk.to_ascii_lowercase()) { t.replace_range(p..p + junk.len(), ""); }
    }
    let t = t.trim().to_string();
    let a = clean_artist(artist);
    let squash = |x: &str| x.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>().replace("vevo", "").replace("official", "");
    if let Some((x, y)) = t.split_once(" - ") {
        let (sa, sx) = (squash(&a), squash(x));
        if a.is_empty() || sa.is_empty() || sx.contains(&sa) || sa.contains(&sx) {
            return (x.trim().to_string(), y.trim().to_string());
        }
    }
    (a, t)
}

/// What to hand yt-dlp when *streaming* a song that has no file of its own (Spotify entries).
pub fn stream_target(url: &str) -> String {
    match url.strip_prefix("spotify:") {
        Some(rest) => format!("ytsearch1:{} audio", rest.split_once('|').map(|x| x.1).unwrap_or(rest)),
        None => url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_of_the_same_version() {
        let l = |d: f64, s: Option<&str>, p: Option<&str>| json!({ "duration": d, "syncedLyrics": s, "plainLyrics": p });
        let pick = |l: Vec<Value>, d: Option<f64>| same_version(l, d).map(|v| (v["duration"].as_f64().unwrap(), v["syncedLyrics"].is_string()));
        assert_eq!(pick(vec![l(300.0, Some("[00:01]a"), Some("a")), l(201.0, Some("[00:01]b"), Some("b"))], Some(200.0)), Some((201.0, true)));
        assert_eq!(pick(vec![l(300.0, Some("[00:01]a"), Some("a"))], Some(200.0)), Some((300.0, false)), "another version: only its words");
        assert_eq!(pick(vec![l(300.0, Some("[00:01]a"), None)], Some(200.0)), None);
        assert_eq!(pick(vec![l(200.0, None, Some("a")), l(202.0, Some("[00:01]b"), None)], Some(200.0)), Some((202.0, true)));
        assert_eq!(pick(vec![l(300.0, Some("[00:01]a"), None)], None), Some((300.0, true)));
        assert!(has_times("[ti:Song]\n[00:01.20]One\n[00:03.00]Two") && !has_times("One\n[Chorus]\nTwo"));
    }

    #[test]
    fn spotify_links() {
        assert_eq!(spotify_ref("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=abc"), Some(("playlist".into(), "37i9dQZF1DXcBWIGoYBM5M".into())));
        assert_eq!(spotify_ref("https://open.spotify.com/intl-de/album/4aawyAB9vmqN3uQ7FjRGTy"), Some(("album".into(), "4aawyAB9vmqN3uQ7FjRGTy".into())));
        assert_eq!(spotify_ref("spotify:track:11dFghVXANMlKmJXsNCbNl"), Some(("track".into(), "11dFghVXANMlKmJXsNCbNl".into())));
        assert_eq!(spotify_ref("https://open.spotify.com/user/abc"), None);
        assert_eq!(spotify_ref("https://music.youtube.com/watch?v=x"), None);
    }

    #[test]
    fn spotify_embed() {
        let html = r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"type":"album","name":"Test Album","subtitle":"Some Band","coverArt":{"sources":[{"url":"https://i.scdn.co/a","width":64},{"url":"https://i.scdn.co/b","width":640}]},"trackList":[{"uri":"spotify:track:1","title":"First","subtitle":"Some Band","duration":201000},{"uri":"spotify:track:2","title":"Second","subtitle":"Some Band,\u00a0Guest","duration":185500}]}}}}}}</script></html>"#;
        let (title, cover, t) = parse_spotify_embed(html, "album").unwrap();
        assert_eq!(title, "Test Album");
        assert_eq!(cover, "https://i.scdn.co/b");
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].artist, "Some Band, Guest");
        assert_eq!(t[1].track, Some(2));
        assert_eq!(t[0].url, "spotify:spotify:track:1|Some Band - First");
        assert!((t[1].duration.unwrap() - 185.5).abs() < 0.01);
    }

    #[test]
    fn titles() {
        assert_eq!(guess_artist_title("", "İİİ (Official Video)"), ("".into(), "İİİ".into())); // (its small letters are longer)
        assert_eq!(guess_artist_title("Daft Punk - Topic", "One More Time"), ("Daft Punk".into(), "One More Time".into()));
        assert_eq!(guess_artist_title("DaftPunkVEVO", "Daft Punk - One More Time (Official Video)"), ("Daft Punk".into(), "One More Time".into()));
        assert_eq!(preset_for("FLAC"), "music-flac");
        assert_eq!(preset_for("wav?"), "music-mp3");
    }

    #[test]
    fn ytm_parse() {
        let run = |t: &str, page: &str, id: &str| if page.is_empty() { json!({"text": t}) } else {
            json!({"text": t, "navigationEndpoint": {"browseEndpoint": {"browseId": id, "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": page}}}}}) };
        let song = json!({"musicResponsiveListItemRenderer": {
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "One More Time"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [run("Daft Punk", "MUSIC_PAGE_TYPE_ARTIST", "UCx"), run(" • ", "", ""), run("Discovery", "MUSIC_PAGE_TYPE_ALBUM", "MPREb_1"), run(" • ", "", ""), run("5:21", "", "")]}}}],
            "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": "https://lh3.googleusercontent.com/abc=w60-h60-l90-rj"}, {"url": "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj"}]}}},
            "playlistItemData": {"videoId": "FGBhQbmPwH8"}}});
        let album = json!({"musicResponsiveListItemRenderer": {
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Discovery"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [run("Album", "", ""), run(" • ", "", ""), run("Daft Punk", "MUSIC_PAGE_TYPE_ARTIST", "UCx"), run(" • ", "", ""), run("2001", "", "")]}}}],
            "navigationEndpoint": {"browseEndpoint": {"browseId": "MPREb_abc"}}}});
        let v = json!({"contents": {"tabs": [{"x": {"contents": [song, album]}}]}});
        let s = parse_ytm(&v, "songs");
        assert_eq!(s[0]["artist"], "Daft Punk");
        assert_eq!(s[0]["album"], "Discovery");
        assert_eq!(s[0]["duration"], 321.0);
        assert_eq!(s[0]["url"], "https://music.youtube.com/watch?v=FGBhQbmPwH8");
        assert_eq!(s[0]["thumb"], "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj");
        let a = parse_ytm(&v, "albums");
        assert_eq!(a[1]["kind"], "album");
        assert_eq!(a[1]["url"], "https://music.youtube.com/browse/MPREb_abc");
        assert_eq!(a[1]["artist"], "Daft Punk");
    }

    #[test]
    fn search_parse() {
        let v = json!({"entries":[
            {"url":"https://music.youtube.com/watch?v=abc","title":"Song","channel":"Band - Topic","duration":200.0},
            {"url":"https://music.youtube.com/browse/MPREb_x","title":"An Album","_type":"url"},
            {"id":"zzz","title":"No url"},
            {"title":""}
        ]});
        let r = parse_search(&v, "songs");
        assert_eq!(r.len(), 3);
        assert_eq!(r[0]["artist"], "Band");
        assert_eq!(r[1]["kind"], "album");
        assert_eq!(r[2]["url"], "https://music.youtube.com/watch?v=zzz");
    }
}

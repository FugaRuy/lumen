//! The real cover for anything in the library: the picture inside the file (album art, a movie's
//! cover attachment, an EPUB cover), a picture next to it (poster.jpg, folder.jpg, cover.jpg…),
//! the one it came with, or — when there is none — the official one looked up by name
//! (Cinemeta posters for movies and shows, Deezer for album art, Open Library for books).
//! Nothing is invented: if no real cover exists, the card keeps its plain placeholder.

use crate::again::Again;
use crate::db::Item;
use crate::App;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::Semaphore;

pub enum Cover {
    Bytes(Vec<u8>),
    Url(String),
}

/// Covers that weren't found are looked for again after this long (a lookup site may have been down).
const RETRY_SECS: u64 = 3 * 86400;
const IMG_EXT: &[&str] = &["jpg", "jpeg", "png", "webp"];

fn gate() -> &'static Semaphore {
    static G: OnceLock<Semaphore> = OnceLock::new();
    G.get_or_init(|| Semaphore::new(4)) // a page full of cards must not start 100 ffprobes at once
}

fn fingerprint(parts: &[&str]) -> String {
    let mut h = DefaultHasher::new();
    parts.hash(&mut h);
    format!("{:x}", h.finish() & 0xffff_ffff)
}

/// Remember what was found (or that nothing was), keyed by what it depended on.
async fn remembered(app: &App, key: &str, compute: impl std::future::Future<Output = Option<Cover>>) -> Option<Cover> {
    let dir = app.data.join("covers").join("found");
    let (img, url, none) = (dir.join(format!("{key}.img")), dir.join(format!("{key}.url")), dir.join(format!("{key}.none")));
    if let Ok(b) = std::fs::read(&img) { return Some(Cover::Bytes(b)); }
    if let Ok(u) = std::fs::read_to_string(&url) { return Some(Cover::Url(u)); }
    if let Ok(m) = std::fs::metadata(&none).and_then(|m| m.modified()) {
        if m.elapsed().map_or(true, |e| e.as_secs() < RETRY_SECS) { return None; }
    }
    let _permit = gate().acquire().await.ok()?;
    // Someone else may have just found it while we waited.
    if let Ok(b) = std::fs::read(&img) { return Some(Cover::Bytes(b)); }
    if let Ok(u) = std::fs::read_to_string(&url) { return Some(Cover::Url(u)); }
    let got = compute.await;
    let _ = std::fs::create_dir_all(&dir);
    match &got {
        Some(Cover::Bytes(b)) => { let _ = crate::write_whole(&img, b); }
        Some(Cover::Url(u)) => { let _ = crate::write_whole(&url, u); }
        None => { let _ = std::fs::write(&none, b""); }
    }
    got
}

fn web_song(it: &Item) -> bool {
    !it.url.starts_with("file:") && it.section == "music"
}

/// Cover for one library item.
pub async fn item(app: &App, it: &Item) -> Option<Cover> {
    if let Some(b) = crate::songs::own_cover(app, it.id).and_then(|p| std::fs::read(p).ok()) { return Some(Cover::Bytes(b)); }
    let key = format!("i{}-{}", it.id, fingerprint(&[&it.file, &it.status, &it.thumb, &it.title, &it.artist, &it.album]));
    let own = remembered(app, &key, item_own(app, it)).await;
    if own.is_some() { return own; }
    // Your own video without any picture: one out of the video itself.
    if it.url.starts_with("file:") && it.section.is_empty() && !it.is_audio && Path::new(&it.file).exists() {
        let f = remembered(app, &format!("f{key}"), async { frame(app, Path::new(&it.file), it.duration.unwrap_or(0.0)).await.map(Cover::Bytes) }).await;
        if f.is_some() { return f; }
    }
    // An episode or chapter without its own picture shows its show's / book's cover.
    let group = match it.source_id.and_then(|n| app.db.source(n)) { Some(s) => source(app, &s).await, None => None };
    if group.is_some() { return group; }
    // Something you downloaded that nobody has a picture of (a plain link to a video).
    if it.status == "done" && it.section.is_empty() && !it.is_audio && Path::new(&it.file).exists() {
        return remembered(app, &format!("f{key}"), async { frame(app, Path::new(&it.file), it.duration.unwrap_or(0.0)).await.map(Cover::Bytes) }).await;
    }
    None
}

async fn item_own(app: &App, it: &Item) -> Option<Cover> {
    let file = (it.status == "done" && !it.file.is_empty()).then(|| PathBuf::from(&it.file)).filter(|p| p.exists());
    // Songs from YouTube & co: the picture inside is just the video thumbnail — the album's real
    // art comes first when it can be found.
    if web_song(it) {
        if let Some(u) = music_online(app, &it.artist, &it.album, &it.title).await { return Some(Cover::Url(u)); }
    }
    if let Some(f) = &file {
        if let Some(b) = embedded(app, f).await { return Some(Cover::Bytes(b)); }
        if let Some(b) = beside(f) { return Some(Cover::Bytes(b)); }
    }
    if !it.thumb.is_empty() { return Some(Cover::Url(it.thumb.clone())); }
    if !app.settings().cover_lookup { return None; }
    match it.section.as_str() {
        "music" => music_online(app, &it.artist, &it.album, &it.title).await.map(Cover::Url),
        "book" | "audiobook" | "novel" => book_online(app, &it.title, &it.artist).await.map(Cover::Url),
        "" if it.url.starts_with("file:") || it.url.starts_with("magnet:") || it.url.contains("torrent") => {
            // Episodes take their show's poster (through the source); a movie file looks itself up.
            let name = Path::new(it.file.as_str()).file_stem().map(|x| x.to_string_lossy().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| it.title.clone());
            // (what you filmed yourself isn't a movie, and nobody's business)
            if it.url.starts_with("file:") && !could_be_film(&name, it.duration) { return None; }
            let r = parse_release(&name);
            if r.episode || it.episode.is_some() { return None; }
            screen_online(app, &r.title, r.year, false).await.map(Cover::Url)
        }
        _ => None,
    }
}

/// Cover for a group: an album, a show, a movie, a book series, a channel.
pub async fn source(app: &App, s: &crate::db::Source) -> Option<Cover> {
    let items = app.db.items_of_source(s.id, 4);
    let first = items.first();
    let key = format!("s{}-{}", s.id, fingerprint(&[&s.thumb, &s.title, &s.url, &first.map(|i| format!("{}{}", i.id, i.status)).unwrap_or_default()]));
    remembered(app, &key, async {
        let section = app.db.source_section(s.id);
        let music = section == "music";
        let artist = items.iter().map(|i| i.artist.as_str()).find(|a| !a.is_empty()).unwrap_or("").to_string();
        let web = items.iter().any(web_song);
        // Albums from YouTube: their own picture is a video still — the real album art first.
        if music && web && app.settings().cover_lookup {
            if let Some(u) = music_online(app, &artist, &s.title, "").await { return Some(Cover::Url(u)); }
        }
        if !s.thumb.is_empty() { return Some(Cover::Url(s.thumb.clone())); }
        // A folder you imported: poster.jpg / folder.jpg / cover.jpg in it.
        if let Some(dir) = s.url.strip_prefix("local:") {
            if let Some(b) = folder_picture(Path::new(dir)) { return Some(Cover::Bytes(b)); }
        }
        // The picture inside (or next to) the first files.
        for it in &items {
            if it.status != "done" || it.file.is_empty() { continue; }
            let f = PathBuf::from(&it.file);
            if !f.exists() { continue; }
            if let Some(b) = embedded(app, &f).await { return Some(Cover::Bytes(b)); }
            if let Some(b) = beside(&f) { return Some(Cover::Bytes(b)); }
        }
        if app.settings().cover_lookup {
            let found = match section.as_str() {
                "music" => music_online(app, &artist, &s.title, "").await,
                // (a folder of the phone is only looked up when its name or what's in it says it's a movie or a show: "Camera" is also a film)
                "" if s.url.starts_with("local:") && parse_release(&s.title).year.is_none() && !items.iter().any(|i| i.episode.is_some()) => None,
                "" if s.url.starts_with("local:") || s.kind == "torrent" || s.kind == "show" || s.kind == "movie" => {
                    let r = parse_release(&s.title);
                    let series = s.kind == "show" || items.iter().any(|i| i.episode.is_some());
                    screen_online(app, &r.title, r.year, series).await
                }
                _ => None,
            };
            if found.is_some() { return found.map(Cover::Url); }
        }
        if let Some(c) = items.iter().find(|i| !i.thumb.is_empty()).map(|i| Cover::Url(i.thumb.clone())) { return Some(c); }
        for it in items.iter().filter(|i| i.url.starts_with("file:") && i.section.is_empty() && !i.is_audio) {
            if let Some(b) = frame(app, Path::new(&it.file), it.duration.unwrap_or(0.0)).await { return Some(Cover::Bytes(b)); }
        }
        None
    }).await
}

/// Whether a video on the phone may be a film: long enough, or it says so in its name.
fn could_be_film(name: &str, duration: Option<f64>) -> bool {
    if crate::media::filmed(name).is_some() { return false; }
    parse_release(name).year.is_some() || duration.is_some_and(|d| d > 45.0 * 60.0)
}

/// A picture out of a video: the best of a few, a bit after its start (the first ones are often black).
async fn frame(app: &App, f: &Path, duration: f64) -> Option<Vec<u8>> {
    for at in [(duration * 0.15).min(240.0), 0.0] {
        let out = tokio::time::timeout(Duration::from_secs(25), crate::tools::cmd(&crate::media::tool(app, "ffmpeg"))
            .args(["-v", "error", "-skip_frame", "nokey", "-ss", &format!("{at:.1}"), "-i"]).arg(f)
            .args(["-map", "0:v:0", "-frames:v", "1", "-vf", "thumbnail=4,scale=640:640:force_original_aspect_ratio=decrease:force_divisible_by=2", "-q:v", "4", "-c:v", "mjpeg", "-f", "image2", "-"]).output()).await.ok()?.ok()?;
        if out.status.success() && out.stdout.len() > 200 { return Some(out.stdout); }
    }
    None
}

// ---------------- pictures in and next to files ----------------

/// The cover stored inside a file: album art, a video's cover attachment, an EPUB/comic cover.
/// (A frame out of the video is only for your own files without any other picture: `frame`.)
pub async fn embedded(app: &App, f: &Path) -> Option<Vec<u8>> {
    match crate::reader::kind_of(f) {
        "epub" => { let p = f.to_path_buf(); return tokio::task::spawn_blocking(move || { let info = crate::reader::epub_info(&p).ok()?; crate::reader::zip_read(&p, info["cover"].as_str()?).ok() }).await.ok().flatten(); }
        "images" => { let p = f.to_path_buf(); return tokio::task::spawn_blocking(move || { let l = crate::reader::image_list(&p).ok()?; crate::reader::read_page(&p, l.first()?).ok() }).await.ok().flatten(); }
        "pdf" | "text" | "html" | "image" | "unsupported-kindle" => return None,
        _ => {}
    }
    let probe = tokio::time::timeout(Duration::from_secs(20), crate::tools::cmd(&crate::media::tool(app, "ffprobe"))
        .args(["-v", "error", "-show_streams", "-of", "json"]).arg(f).output()).await.ok()?.ok()?;
    let v: Value = serde_json::from_slice(&probe.stdout).ok()?;
    let streams = v["streams"].as_array()?.clone();
    let pick = pick_picture(&streams)?;
    let idx = streams[pick]["index"].as_i64()?;
    if streams[pick]["codec_type"] == "attachment" {
        let tmp = std::env::temp_dir().join(format!("lumen-cover-{}-{}-{idx}", std::process::id(), rand_u64()));
        let _ = tokio::time::timeout(Duration::from_secs(20), crate::tools::cmd(&crate::media::tool(app, "ffmpeg"))
            .args(["-v", "quiet", "-y", &format!("-dump_attachment:{idx}")]).arg(&tmp).arg("-i").arg(f).output()).await;
        let b = std::fs::read(&tmp).ok();
        let _ = std::fs::remove_file(&tmp);
        return b.filter(|b| b.len() > 200);
    }
    let out = tokio::time::timeout(Duration::from_secs(20), crate::tools::cmd(&crate::media::tool(app, "ffmpeg"))
        .args(["-v", "error", "-i"]).arg(f)
        .args(["-map", &format!("0:{idx}"), "-frames:v", "1", "-vf", "scale='min(800,iw)':-2", "-c:v", "mjpeg", "-f", "image2", "-"]).output()).await.ok()?.ok()?;
    (out.status.success() && out.stdout.len() > 200).then_some(out.stdout)
}

fn rand_u64() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

/// Which stream is a cover picture: one marked as attached picture, an image attachment
/// (Matroska "cover.jpg" first), or the only picture in a sound file.
pub fn pick_picture(streams: &[Value]) -> Option<usize> {
    let is_pic_codec = |s: &Value| matches!(s["codec_name"].as_str(), Some("mjpeg" | "png" | "bmp" | "webp" | "gif"));
    if let Some(i) = streams.iter().position(|s| s["disposition"]["attached_pic"] == 1) { return Some(i); }
    let atts: Vec<usize> = streams.iter().enumerate()
        .filter(|(_, s)| s["codec_type"] == "attachment" && s["tags"]["mimetype"].as_str().is_some_and(|m| m.starts_with("image/")))
        .map(|(i, _)| i).collect();
    let name = |i: usize| streams[i]["tags"]["filename"].as_str().unwrap_or("").to_lowercase();
    if let Some(&i) = atts.iter().find(|&&i| name(i).starts_with("cover") && !name(i).contains("land"))
        .or_else(|| atts.iter().find(|&&i| name(i).contains("cover") || name(i).contains("poster")))
        .or(atts.first()) { return Some(i); }
    let videos: Vec<usize> = streams.iter().enumerate().filter(|(_, s)| s["codec_type"] == "video").map(|(i, _)| i).collect();
    if !videos.is_empty() && videos.iter().all(|&i| is_pic_codec(&streams[i])) { return videos.first().copied(); }
    None
}

fn read_small(p: &Path) -> Option<Vec<u8>> {
    let m = std::fs::metadata(p).ok()?;
    (m.is_file() && m.len() > 200 && m.len() < 20_000_000).then(|| std::fs::read(p).ok()).flatten()
}

/// Pictures in a folder, by lower-case name.
fn pictures_in(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.filter_map(|e| e.ok()).map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| IMG_EXT.contains(&x.to_lowercase().as_str())))
        .map(|p| (p.file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default(), p)).collect()
}

/// The usual names for a folder's cover picture, best first.
const FOLDER_NAMES: &[&str] = &["poster", "cover", "folder", "front", "movie", "show", "album", "albumart", "albumartlarge"];

fn folder_picture(dir: &Path) -> Option<Vec<u8>> {
    let pics = pictures_in(dir);
    FOLDER_NAMES.iter().find_map(|n| pics.iter().find(|(s, _)| s == n).and_then(|(_, p)| read_small(p)))
}

/// A picture next to a file: "Movie (2020).jpg", "Movie (2020)-poster.jpg", poster.jpg, folder.jpg…
/// For an episode in "Show/Season 1/", the show folder's poster too.
pub fn beside(f: &Path) -> Option<Vec<u8>> {
    let dir = f.parent()?;
    let stem = f.file_stem()?.to_string_lossy().to_lowercase();
    let pics = pictures_in(dir);
    for want in [stem.clone(), format!("{stem}-poster"), format!("{stem}-cover"), format!("{stem}-thumb")] {
        if let Some((_, p)) = pics.iter().find(|(s, _)| *s == want) { if let Some(b) = read_small(p) { return Some(b); } }
    }
    if let Some(b) = folder_picture(dir) { return Some(b); }
    let dname = dir.file_name()?.to_string_lossy().to_lowercase();
    if dname.starts_with("season") || dname.starts_with("s0") || dname == "specials" || dname.starts_with("disc") || dname.starts_with("cd") {
        return folder_picture(dir.parent()?);
    }
    None
}

// ---------------- official covers looked up by name ----------------

/// Lower-case letters and digits only, "&" as "and", "the" dropped — so names compare loosely.
pub fn norm(s: &str) -> String {
    let s = s.to_lowercase().replace('&', " and ");
    let words: Vec<String> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && *w != "the").map(String::from).collect();
    words.join(" ")
}

/// Album names on YouTube often carry extras: "Album (Deluxe Edition)", "Album - EP".
fn base_album(s: &str) -> String {
    let re = crate::re!(r"(?i)\s*[\(\[][^)\]]*(edition|deluxe|remaster|version|expanded|anniversary|bonus)[^)\]]*[\)\]]|\s+-\s+(ep|single)$");
    re.replace_all(s, "").trim().to_string()
}

pub struct Release {
    pub title: String,
    pub year: Option<i64>,
    pub episode: bool,
}

/// "The.Matrix.1999.1080p.BluRay.x264-GRP" → "The Matrix", 1999. "Show.S01E02.720p" → "Show", episode.
pub fn parse_release(name: &str) -> Release {
    let mut s = name.replace(['.', '_'], " ");
    // [YTS.MX], [1080p] and similar tags
    s = crate::re!(r"\[[^\]]*\]").replace_all(&s, " ").to_string();
    let mut episode = false;
    let ep = crate::re!(r"(?i)\b(s\d{1,2}\s?e\d{1,3}|\d{1,2}x\d{2,3}|season\s?\d+|episode\s?\d+|s\d{1,2})\b");
    if let Some(m) = ep.find(&s) { episode = true; s.truncate(m.start()); }
    let mut year = None;
    let yr = crate::re!(r"[\(\s]((?:19[2-9]|20[0-4])\d)[\)\s]|[\(\s]((?:19[2-9]|20[0-4])\d)$");
    // the last year that isn't the very start ("2001 A Space Odyssey 1968" → 1968)
    let found: Vec<(usize, i64)> = yr.captures_iter(&s).filter_map(|c| { let m = c.get(1).or(c.get(2))?; Some((m.start(), m.as_str().parse().ok()?)) }).filter(|(p, _)| *p > 1).collect();
    if let Some(&(p, y)) = found.last() { year = Some(y); s.truncate(p); }
    let junk = crate::re!(r"(?i)\b(2160p|1080p|720p|576p|480p|4k|uhd|bluray|blu-ray|bdrip|brrip|web-?dl|webrip|web|hdtv|dvdrip|dvd|remux|x264|x265|h264|h265|hevc|av1|hdr|hdr10|dv|10bit|proper|repack|extended|unrated|directors cut|multi|dual audio|aac|ac3|dts|atmos)\b");
    if let Some(m) = junk.find(&s) { s.truncate(m.start()); }
    let title = s.trim_matches(|c: char| c.is_whitespace() || "-([{,".contains(c)).split_whitespace().collect::<Vec<_>>().join(" ");
    Release { title, year, episode }
}

fn year_of(v: &Value) -> Option<i64> {
    let s = v.as_str().map(String::from).or_else(|| v.as_i64().map(|y| y.to_string()))?;
    s.get(0..4)?.parse().ok()
}

/// Pick the result that is really this title (same name, and same year when we know it).
pub fn pick_screen(metas: &[Value], title: &str, year: Option<i64>, series: bool) -> Option<String> {
    let want = norm(title);
    if want.is_empty() { return None; }
    let typ = if series { "series" } else { "movie" };
    metas.iter()
        .filter(|m| m["type"].as_str().is_none_or(|t| t == typ))
        .filter(|m| norm(m["name"].as_str().unwrap_or("")) == want)
        .find(|m| match (year, year_of(&m["year"])) { (Some(y), Some(my)) => (y - my).abs() <= 1, (Some(_), None) => false, _ => true })
        .and_then(|m| m["poster"].as_str().filter(|p| p.starts_with("http")).map(String::from))
}

async fn screen_online(app: &App, title: &str, year: Option<i64>, series: bool) -> Option<String> {
    if title.trim().len() < 2 { return None; }
    let rows = crate::addons::search(app, title, false).await.0;
    let metas: Vec<Value> = rows.as_array()?.iter().flat_map(|r| r["metas"].as_array().cloned().unwrap_or_default()).collect();
    pick_screen(&metas, title, year, series)
}

async fn get(app: &App, url: &str) -> Option<Value> {
    crate::again::UpTo::json_up_to(app.http.get(url).timeout(Duration::from_secs(12)).again().await.ok()?.error_for_status().ok()?, 20 << 20).await.ok()
}

/// Deezer's catalogue (no account needed): the album's art, or the album art of the song.
pub fn pick_music(v: &Value, artist: &str, album: &str, song: &str) -> Option<String> {
    let (a, al, so) = (norm(artist), norm(&base_album(album)), norm(song));
    let artist_ok = |x: &Value| a.is_empty() || { let n = norm(x["name"].as_str().unwrap_or("")); !n.is_empty() && (n == a || n.contains(&a) || a.contains(&n)) };
    let cover = |x: &Value| x["cover_xl"].as_str().or(x["cover_big"].as_str()).filter(|u| u.starts_with("http") && !u.contains("/images/cover//")).map(String::from);
    for d in v["data"].as_array()? {
        if d["type"] == "album" || d.get("record_type").is_some() {
            if !al.is_empty() && norm(&base_album(d["title"].as_str().unwrap_or(""))) == al && artist_ok(&d["artist"]) { if let Some(c) = cover(d) { return Some(c); } }
        } else if d["type"] == "track" {
            let t = norm(d["title_short"].as_str().or(d["title"].as_str()).unwrap_or(""));
            if !so.is_empty() && (t == so || t.starts_with(&so)) && artist_ok(&d["artist"]) { if let Some(c) = cover(&d["album"]) { return Some(c); } }
        }
    }
    None
}

async fn music_online(app: &App, artist: &str, album: &str, song: &str) -> Option<String> {
    if !app.settings().cover_lookup { return None; }
    let (artist, song) = crate::music::guess_artist_title(artist, song);
    if !album.trim().is_empty() && !artist.is_empty() {
        let q = format!("artist:\"{}\" album:\"{}\"", artist, base_album(album));
        if let Some(v) = get(app, reqwest::Url::parse_with_params("https://api.deezer.com/search/album", &[("limit", "10"), ("q", q.as_str())]).ok()?.as_str()).await {
            if let Some(c) = pick_music(&v, &artist, album, "") { return Some(c); }
        }
    }
    if !song.trim().is_empty() && !artist.is_empty() {
        let q = format!("artist:\"{}\" track:\"{}\"", artist, song);
        if let Some(v) = get(app, reqwest::Url::parse_with_params("https://api.deezer.com/search/track", &[("limit", "10"), ("q", q.as_str())]).ok()?.as_str()).await {
            return pick_music(&v, &artist, "", &song);
        }
    }
    None
}

/// Open Library's covers for a book you have.
pub fn pick_book(v: &Value, title: &str) -> Option<String> {
    let want = norm(title);
    if want.is_empty() { return None; }
    v["docs"].as_array()?.iter()
        .filter(|d| { let t = norm(d["title"].as_str().unwrap_or("")); t == want || (want.len() > 6 && (t.starts_with(&want) || want.starts_with(&t)) && t.len() > 6) })
        .find_map(|d| d["cover_i"].as_i64().filter(|c| *c > 0))
        .map(|c| format!("https://covers.openlibrary.org/b/id/{c}-L.jpg"))
}

async fn book_online(app: &App, title: &str, author: &str) -> Option<String> {
    let t = crate::re!(r"(?i)\s*[\(\[][^)\]]*[\)\]]|\.(epub|pdf|cbz|mobi|m4b|mp3)$").replace_all(title, "").replace(['_', '.'], " ");
    if t.trim().len() < 2 { return None; }
    let mut q = vec![("limit", "10"), ("fields", "title,cover_i"), ("title", t.trim())];
    if !author.trim().is_empty() { q.push(("author", author.trim())); }
    let url = reqwest::Url::parse_with_params("https://openlibrary.org/search.json", &q).ok()?;
    pick_book(&get(app, url.as_str()).await?, &t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn release_names() {
        let r = parse_release("The.Matrix.1999.1080p.BluRay.x264-GRP");
        assert_eq!((r.title.as_str(), r.year, r.episode), ("The Matrix", Some(1999), false));
        let r = parse_release("2001 A Space Odyssey (1968) [YTS.MX]");
        assert_eq!((r.title.as_str(), r.year), ("2001 A Space Odyssey", Some(1968)));
        let r = parse_release("Breaking.Bad.S01E02.720p.WEB");
        assert_eq!((r.title.as_str(), r.episode), ("Breaking Bad", true));
        let r = parse_release("Long Movie 2024");
        assert_eq!((r.title.as_str(), r.year), ("Long Movie", Some(2024)));
        let r = parse_release("Dune Part Two 2160p UHD");
        assert_eq!((r.title.as_str(), r.year), ("Dune Part Two", None));
        let r = parse_release("My Show");
        assert_eq!((r.title.as_str(), r.year, r.episode), ("My Show", None, false));
    }

    #[test]
    fn picks_the_right_poster() {
        let metas = vec![
            json!({"type": "movie", "name": "The Matrix Reloaded", "year": "2003", "poster": "https://p/reloaded.jpg"}),
            json!({"type": "movie", "name": "The Matrix", "year": "1999", "poster": "https://p/matrix.jpg"}),
            json!({"type": "series", "name": "Dune: Prophecy", "year": "2024–", "poster": "https://p/prophecy.jpg"}),
        ];
        assert_eq!(pick_screen(&metas, "The Matrix", Some(1999), false).as_deref(), Some("https://p/matrix.jpg"));
        assert_eq!(pick_screen(&metas, "Matrix", None, false).as_deref(), Some("https://p/matrix.jpg"));
        assert_eq!(pick_screen(&metas, "The Matrix", Some(2010), false), None); // wrong year: no guess
        assert_eq!(pick_screen(&metas, "Dune Prophecy", Some(2024), true).as_deref(), Some("https://p/prophecy.jpg"));
        assert_eq!(pick_screen(&metas, "Dune Prophecy", None, false), None); // it's a show, not a movie
    }

    #[test]
    fn picks_album_art() {
        let albums = json!({"data": [
            {"type": "album", "title": "Random Access Memories (Drumless Edition)", "artist": {"name": "Daft Punk"}, "cover_xl": "https://d/ram-drumless.jpg"},
            {"type": "album", "title": "Discovery", "artist": {"name": "Daft Punk"}, "cover_xl": "https://d/discovery.jpg"},
        ]});
        assert_eq!(pick_music(&albums, "Daft Punk", "Discovery", "").as_deref(), Some("https://d/discovery.jpg"));
        assert_eq!(pick_music(&albums, "Daft Punk", "Random Access Memories", "").as_deref(), Some("https://d/ram-drumless.jpg"));
        assert_eq!(pick_music(&albums, "Someone Else", "Discovery", ""), None);
        let tracks = json!({"data": [
            {"type": "track", "title": "One More Time (Radio Edit)", "title_short": "One More Time", "artist": {"name": "Daft Punk"}, "album": {"cover_xl": "https://d/omt.jpg"}},
        ]});
        assert_eq!(pick_music(&tracks, "Daft Punk", "", "One More Time").as_deref(), Some("https://d/omt.jpg"));
        assert_eq!(pick_music(&tracks, "Daft Punk", "", "Digital Love"), None);
    }

    #[test]
    fn picks_book_cover() {
        let v = json!({"docs": [{"title": "Dune Messiah", "cover_i": 11}, {"title": "Dune", "cover_i": 22}, {"title": "Dune", "cover_i": null}]});
        assert_eq!(pick_book(&v, "Dune").as_deref(), Some("https://covers.openlibrary.org/b/id/22-L.jpg"));
        assert_eq!(pick_book(&v, "Something else"), None);
    }

    #[test]
    fn finds_cover_streams() {
        let mkv = vec![
            json!({"index": 0, "codec_type": "video", "codec_name": "hevc"}),
            json!({"index": 1, "codec_type": "audio", "codec_name": "eac3"}),
            json!({"index": 2, "codec_type": "attachment", "tags": {"filename": "cover_land.jpg", "mimetype": "image/jpeg"}}),
            json!({"index": 3, "codec_type": "attachment", "tags": {"filename": "cover.jpg", "mimetype": "image/jpeg"}}),
            json!({"index": 4, "codec_type": "attachment", "tags": {"filename": "font.ttf", "mimetype": "font/ttf"}}),
        ];
        assert_eq!(pick_picture(&mkv), Some(3));
        let plain = vec![json!({"index": 0, "codec_type": "video", "codec_name": "h264"}), json!({"index": 1, "codec_type": "audio"})];
        assert_eq!(pick_picture(&plain), None); // never a frame of the film
        let song = vec![json!({"index": 0, "codec_type": "audio"}), json!({"index": 1, "codec_type": "video", "codec_name": "mjpeg"})];
        assert_eq!(pick_picture(&song), Some(1));
        let mp4 = vec![json!({"index": 0, "codec_type": "video", "codec_name": "h264"}), json!({"index": 1, "codec_type": "video", "codec_name": "png", "disposition": {"attached_pic": 1}})];
        assert_eq!(pick_picture(&mp4), Some(1));
    }
}

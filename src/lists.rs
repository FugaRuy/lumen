//! Playlists into Lumen and out of it: a link (Spotify, YouTube Music) or a file (CSV as Exportify, TuneMyMusic, Soundiiz and
//! YouTube's Takeout make them, M3U, lines of text, or a ZIP with several of those).
//!
//! A song that isn't from YouTube is looked up on YouTube Music: at once when you play or download it, the others quietly one
//! after another (`later`). Until then its address is "spotify:<where it's from>|<artist> - <title>".

use crate::{db::Item, db::Track, App};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

/// One line of a list. `at`: its address, when it says so (a YouTube link, a Spotify number, a file).
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Line { pub title: String, pub artist: String, pub album: String, pub seconds: Option<f64>, pub at: String, pub thumb: String }
#[derive(Default, Debug)]
pub struct List { pub name: String, pub songs: Vec<Line> }

/// The most songs of one file (a mistake with another kind of file shouldn't fill the library).
const MOST: usize = 20_000;

// ------------------------------------------------------------------ reading files

/// The lists in a file. `name`: the file's own name, for lists that don't say theirs.
pub fn read(name: &str, bytes: &[u8]) -> Result<Vec<List>> {
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Playlist".into());
    let mut out: Vec<List> = vec![];
    if bytes.starts_with(b"PK\x03\x04") {
        // "Export all" gives a ZIP with a file for each list.
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| anyhow!("This ZIP file is damaged"))?;
        for i in 0..z.len().min(500) {
            let Ok(f) = z.by_index(i) else { continue };
            let inner = f.name().replace('\\', "/");
            if f.is_dir() || inner.contains("__MACOSX/") || ![".csv", ".tsv", ".m3u", ".m3u8", ".txt"].iter().any(|e| inner.to_lowercase().ends_with(e)) { continue; }
            let mut b = vec![];
            if std::io::Read::read_to_end(&mut std::io::Read::take(f, 20 << 20), &mut b).is_err() || b.starts_with(b"PK\x03\x04") { continue; }
            if let Ok(l) = read(inner.rsplit('/').next().unwrap_or(&inner), &b) { out.extend(l); }
        }
    } else {
        if bytes.len() > 40 << 20 { bail!("This file is too big for a playlist"); }
        // (a song, a picture or a film: not text)
        if bytes.iter().take(4000).filter(|b| **b == 0).count() > bytes.len().min(4000) * 6 / 10 || !letters_mostly(bytes) { bail!("This isn't a playlist Lumen can read. CSV, M3U and text files work"); }
        let text = crate::subs::letters(bytes, "");
        let low = name.to_lowercase();
        out = if low.ends_with(".m3u") || low.ends_with(".m3u8") || text.trim_start().starts_with("#EXTM3U") { m3u(&stem, &text) } else { table(&stem, &text).unwrap_or_else(|| lines(&stem, &text)) };
    }
    for l in &mut out { l.songs.truncate(MOST); l.name = crate::links::one_line(&l.name).chars().take(120).collect(); }
    out.retain(|l| !l.songs.is_empty());
    if out.is_empty() { bail!("There are no songs in this file"); }
    Ok(out)
}

fn letters_mostly(b: &[u8]) -> bool {
    let s = &b[..b.len().min(4000)];
    s.iter().filter(|c| **c < 9 && **c != 0 || (14..32).contains(*c)).count() * 50 <= s.len()
}

/// A table with one song on each row. It has to say what its columns are; None: it isn't a table.
fn table(stem: &str, text: &str) -> Option<Vec<List>> {
    let first = text.lines().find(|l| !l.trim().is_empty())?;
    let sep = [',', ';', '\t'].into_iter().max_by_key(|c| first.matches(*c).count()).filter(|c| first.contains(*c));
    let rows = rows(text, sep.unwrap_or(','));
    let heads: Vec<String> = rows.first()?.iter().map(|h| h.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()).collect();
    let col = |names: &[&str]| names.iter().find_map(|n| heads.iter().position(|h| h == n));
    let title = col(&["trackname", "songtitle", "tracktitle", "songname", "videotitle", "title", "track", "song", "name"]);
    let artist = col(&["artistnames", "artistname", "artists", "artist", "trackartist", "albumartistnames", "creator"]);
    let album = col(&["albumname", "albumtitle", "album"]);
    let link = col(&["videoid", "songurl", "videourl", "youtubeurl", "link", "url"]);
    let from = col(&["trackuri", "spotifyuri", "spotifyid", "trackid", "uri", "isrc"]);
    let ms = col(&["trackdurationms", "durationms", "lengthms"]);
    let secs = col(&["durationsec", "durationseconds", "seconds", "duration", "length", "time"]);
    let pic = col(&["albumimageurl"]);
    let list = col(&["playlistname", "playlist"]);
    let video = |x: &str| -> Option<String> { let x = x.trim(); if is_video(x) { Some(x.into()) } else { crate::yt::video_id(x) } };
    // YouTube's own files: the numbers of the videos and nothing else, with a heading in your language.
    if title.is_none() && rows.len() > 1 && rows[1..].iter().filter(|r| r.iter().any(|c| !c.trim().is_empty())).all(|r| r.first().is_some_and(|c| video(c).is_some())) {
        return Some(vec![List { name: stem.into(), songs: rows[1..].iter().filter_map(|r| Some(Line { at: watch(&video(r.first()?)?), ..Default::default() })).collect() }]);
    }
    let title = title?;
    // (any other table can have a "name" in it)
    if heads.len() > 1 && artist.or(link).or(from).is_none() { return None; }
    // One column called "title", with "Artist - Title" on each row, is just lines.
    if heads.len() == 1 { return Some(lines(stem, &rows[1..].iter().filter_map(|r| r.first().cloned()).collect::<Vec<_>>().join("\n"))); }
    let mut out: Vec<List> = vec![];
    for r in &rows[1..] {
        let get = |c: Option<usize>| c.and_then(|c| r.get(c)).map(|x| crate::links::one_line(x)).unwrap_or_default();
        let mut l = Line { title: get(Some(title)), artist: get(artist), album: get(album), thumb: get(pic), ..Default::default() };
        if !l.thumb.starts_with("https://") { l.thumb.clear(); }
        l.at = match video(&get(link)) { Some(v) => watch(&v), None => get(from) };
        if l.title.is_empty() && !l.at.starts_with("https://") { continue; }
        l.seconds = get(ms).parse::<f64>().ok().map(|m| m / 1000.0).or_else(|| time(&get(secs))).filter(|s| *s > 0.0);
        let name = Some(get(list)).filter(|n| !n.is_empty()).unwrap_or_else(|| stem.into());
        match out.iter_mut().find(|x| x.name == name) { Some(x) => x.songs.push(l), None => out.push(List { name, songs: vec![l] }) }
    }
    Some(out)
}

/// "3:45", "1:02:03" or a number of seconds (or milliseconds: no song lasts three hours as a bare number).
fn time(s: &str) -> Option<f64> {
    if s.contains(':') { let p: Option<Vec<f64>> = s.split(':').map(|x| x.trim().parse().ok()).collect(); return p.map(|p| p.iter().fold(0.0, |a, x| a * 60.0 + x)); }
    s.trim().parse::<f64>().ok().map(|n| if n > 10_800.0 { n / 1000.0 } else { n })
}

/// Rows of a CSV file: a field in quotes can hold commas, line breaks and "" for a quote.
fn rows(text: &str, sep: char) -> Vec<Vec<String>> {
    let (mut out, mut row, mut cell, mut quoted) = (vec![], vec![], String::new(), false);
    let mut it = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        if quoted { if c == '"' { if it.peek() == Some(&'"') { it.next(); cell.push('"'); } else { quoted = false; } } else { cell.push(c); } continue; }
        match c {
            '"' if cell.trim().is_empty() => { cell.clear(); quoted = true; }
            c if c == sep => row.push(std::mem::take(&mut cell)),
            '\r' => {}
            '\n' => { row.push(std::mem::take(&mut cell)); if row.iter().any(|c: &String| !c.trim().is_empty()) { out.push(std::mem::take(&mut row)); } else { row.clear(); } if out.len() > MOST { return out; } }
            c => cell.push(c),
        }
    }
    row.push(cell);
    if row.iter().any(|c| !c.trim().is_empty()) { out.push(row); }
    out
}

fn m3u(stem: &str, text: &str) -> Vec<List> {
    let mut l = List { name: stem.into(), songs: vec![] };
    let mut said: Option<Line> = None;
    for t in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|t| !t.is_empty()) {
        if let Some(x) = t.strip_prefix("#EXTINF:") {
            // "#EXTINF:215 key="a,b",Artist - Title"
            let (head, name) = split_outside_quotes(x);
            let (artist, title) = two(name);
            said = Some(Line { artist, title, seconds: head.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0), ..Default::default() });
        } else if let Some(n) = t.strip_prefix("#PLAYLIST:") { if !n.trim().is_empty() { l.name = n.trim().into(); } }
        else if let Some(a) = t.strip_prefix("#EXTALB:") { if let Some(s) = &mut said { s.album = a.trim().into(); } }
        else if t.starts_with('#') {}
        else {
            let mut s = said.take().unwrap_or_default();
            let file = t.replace('\\', "/");
            s.at = match crate::yt::video_id(t) { Some(v) => watch(&v), None => file.clone() };
            if s.title.is_empty() && !s.at.starts_with("https://music.youtube.com/") {
                let name = file.rsplit('/').next().unwrap_or("").to_string();
                let name = if name.contains('%') { crate::reader::percent_decode(&name) } else { name };
                (s.artist, s.title) = two(name.rsplit_once('.').map(|x| x.0).unwrap_or(&name));
                s.title = no_number(&s.title);
            }
            l.songs.push(s);
        }
    }
    vec![l]
}
fn split_outside_quotes(x: &str) -> (&str, &str) {
    let mut q = false;
    for (i, c) in x.char_indices() { match c { '"' => q = !q, ',' if !q => return (&x[..i], &x[i + 1..]), _ => {} } }
    (x, "")
}

/// Just lines: "Artist - Title", or links.
fn lines(stem: &str, text: &str) -> Vec<List> {
    let songs = text.lines().map(str::trim).filter(|t| !t.is_empty() && !t.starts_with('#')).filter_map(|t| {
        if let Some(v) = crate::yt::video_id(t) { return Some(Line { at: watch(&v), ..Default::default() }); }
        if t.starts_with("http") || t.chars().count() > 300 { return None; }
        let (artist, title) = two(&no_number(t));
        // (a length at the end)
        let (title, seconds) = match title.rsplit_once(' ') { Some((a, b)) if b.trim_matches(['(', ')', '[', ']']).contains(':') => match time(b.trim_matches(['(', ')', '[', ']'])) { Some(s) => (a.trim().to_string(), Some(s)), None => (title, None) }, _ => (title, None) };
        // A line without an artist is as likely a heading or a sentence.
        (!artist.is_empty() && !title.is_empty()).then_some(Line { title, artist, seconds, ..Default::default() })
    }).collect();
    vec![List { name: stem.into(), songs }]
}

/// "Artist - Title" → its two halves; without a dash it's all title.
fn two(s: &str) -> (String, String) {
    for d in [" - ", " – ", " — ", " | "] { if let Some((a, b)) = s.split_once(d) { if !a.trim().is_empty() && !b.trim().is_empty() { return (a.trim().into(), b.trim().into()); } } }
    (String::new(), s.trim().into())
}
/// "12. Song", "03 - Song", "7) Song" without the number.
fn no_number(s: &str) -> String { crate::re!(r"^\s*\d{1,3}\s*(?:[.)]\s+|[-–]\s+)").replace(s, "").trim().to_string() }
fn is_video(s: &str) -> bool { s.len() == 11 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') }
fn watch(id: &str) -> String { format!("https://music.youtube.com/watch?v={id}") }

// ------------------------------------------------------------------ into the library

/// Names compared loosely: "Song (Remastered 2011)" is "song", "The Beatles" is "beatles".
fn key(artist: &str, title: &str) -> String { format!("{}|{}", crate::covers::norm(first_artist(artist)), bare(title)) }
fn first_artist(a: &str) -> &str { a.split([',', ';', '&', '•', '/']).next().unwrap_or(a).split(" feat").next().unwrap_or(a).split(" ft.").next().unwrap_or(a).trim() }
/// A title without what's put behind it: who sings along, which remaster it is.
fn bare(t: &str) -> String {
    let t = crate::re!(r"(?i)\s*[\(\[][^)\]]*\b(feat|ft|with|remaster|remastered|mono|stereo|deluxe|bonus|explicit|official|lyrics?|audio|video|album version|single version|original version)\b[^)\]]*[\)\]]").replace_all(t, "").into_owned();
    let t = crate::re!(r"(?i)\s+[-–]\s+(\d{4}\s+)?(remaster(ed)?|mono|stereo|single|album|radio)\b.*$|\s+(feat|ft)\.?\s.*$").replace_all(&t, "").into_owned();
    crate::covers::norm(&t)
}

/// Puts lists in your playlists. One with the same name gets what it doesn't have yet, so bringing in the same list again only
/// adds what's new.
pub fn add(app: &App, lists: Vec<List>) -> Result<Vec<Value>> {
    let mine = app.db.music_items("", i64::MAX);
    let mut known: HashMap<String, i64> = HashMap::new();
    // (one that's on the phone counts first)
    for i in &mine { let k = key(if i.artist.is_empty() { &i.uploader } else { &i.artist }, &i.title); if i.status == "done" { known.insert(k, i.id); } else { known.entry(k).or_insert(i.id); } }
    let files: HashMap<String, i64> = mine.iter().filter(|i| !i.file.is_empty()).filter_map(|i| Some((Path::new(&i.file).file_name()?.to_string_lossy().to_lowercase(), i.id))).collect();
    let songs = app.db.upsert_music_source("lumen:songs", "Songs", "playlist", "")?;
    let base = crate::db::now();
    let (mut out, mut search) = (vec![], vec![]);
    for l in lists {
        let mut ids = vec![];
        for (n, s) in l.songs.iter().enumerate() {
            let k = key(&s.artist, &s.title);
            let file = (!s.at.starts_with("http")).then(|| s.at.rsplit('/').next().unwrap_or("").to_lowercase()).and_then(|f| files.get(&f)).copied();
            let there = file.or_else(|| crate::yt::video_id(&s.at).and_then(|v| app.db.item_by_url(&watch(&v)).or_else(|| app.db.item_by_url(&format!("https://www.youtube.com/watch?v={v}")))))
                .or_else(|| (!s.artist.is_empty() && !s.title.is_empty()).then(|| known.get(&k).copied()).flatten());
            let id = match there {
                Some(i) => i,
                None => {
                    let yt = crate::yt::video_id(&s.at).is_some();
                    let url = if yt { s.at.clone() } else {
                        if s.title.is_empty() { continue; }
                        // (its Spotify number when it has one; otherwise its name is what makes it the same song)
                        let from = s.at.trim_start_matches("spotify:");
                        let from = if from.len() < 80 && !from.is_empty() && !from.contains(['/', '|', ' ']) { from.to_string() } else { format!("name:{k}") };
                        format!("spotify:{from}|{}", if s.artist.is_empty() { s.title.clone() } else { format!("{} - {}", s.artist, s.title) })
                    };
                    let t = Track { url, title: if s.title.is_empty() { "YouTube video".into() } else { s.title.clone() }, artist: s.artist.clone(), album: s.album.clone(), track: None, duration: s.seconds, thumb: s.thumb.clone() };
                    let (id, new) = app.db.insert_track(songs, &t, base + n as i64)?;
                    if new && (!yt || s.title.is_empty()) { search.push(id); }
                    if !s.artist.is_empty() { known.insert(k, id); }
                    id
                }
            };
            ids.push(id);
        }
        if ids.is_empty() { continue; }
        let same = app.db.playlists().iter().find(|p| p["name"].as_str().is_some_and(|n| n.trim().to_lowercase() == l.name.trim().to_lowercase())).and_then(|p| p["id"].as_i64());
        let id = match same { Some(i) => i, None => app.db.playlist_create(&l.name)? };
        let added = app.db.playlist_add(id, &ids);
        app.db.playlist_used(id);
        out.push(json!({ "id": id, "name": l.name, "songs": ids.len(), "added": added, "new": same.is_none() }));
    }
    if out.is_empty() { bail!("There are no songs in it"); }
    later(app, search);
    Ok(out)
}

/// A playlist behind a link, as one of your own. (An album, a song or another site: `music::add`.)
pub async fn from_link(app: &App, url: &str) -> Result<Option<Value>> {
    if let Some((kind, id)) = crate::music::spotify_ref(url).filter(|r| r.0 == "playlist") {
        let (name, _, tracks) = crate::music::spotify_tracks(app, &kind, &id).await?;
        // Its page only ever shows the first hundred.
        let part = tracks.len() == 100;
        let songs = tracks.into_iter().map(|t| Line { at: t.url.split('|').next().unwrap_or("").to_string(), title: t.title, artist: t.artist, album: t.album, seconds: t.duration, thumb: String::new() }).collect();
        let mut v = add(app, vec![List { name, songs }])?.remove(0);
        v["part"] = json!(part);
        return Ok(Some(v));
    }
    let Some(id) = url.split("list=").nth(1).map(|x| x.split(['&', '#']).next().unwrap_or("").to_string()).filter(|i| url.contains("youtu") && !i.is_empty()) else { return Ok(None) };
    // (an album, a mix that never ends, and lists only you can see)
    if id.starts_with("OLAK") || id.starts_with("RD") || id == "WL" || id == "LL" || id == "LM" { return Ok(None); }
    let v = crate::yt::music_browse(app, &id).await?;
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let songs: Vec<Line> = v["songs"].as_array().into_iter().flatten().filter_map(|x| Some(Line { at: watch(x["id"].as_str()?), title: s(x, "title"), artist: s(x, "artist"), album: s(x, "album"), seconds: time(&s(x, "duration")), thumb: s(x, "thumb") })).collect();
    if songs.is_empty() { bail!("There are no songs in that playlist, or only its owner can see it"); }
    let name = Some(s(&v, "title")).filter(|t| !t.is_empty()).unwrap_or_else(|| "Playlist".into());
    Ok(Some(add(app, vec![List { name, songs }])?.remove(0)))
}

// ------------------------------------------------------------------ the same song on YouTube Music

/// How well a song that was found is the one you want. Below 3 it's another one.
fn fits(want: &Line, v: &Value) -> f64 {
    let s = |k: &str| v[k].as_str().unwrap_or("");
    let (a, b) = (bare(&want.title), bare(s("title")));
    // (a title of signs only: "???")
    if a.is_empty() || b.is_empty() { return if want.title.trim().to_lowercase() == s("title").trim().to_lowercase() { 3.0 } else { 0.0 }; }
    let words = |t: &str| t.split(' ').map(String::from).collect::<std::collections::HashSet<_>>();
    let (wa, wb) = (words(&a), words(&b));
    let mut p = if a == b { 3.0 } else { 2.6 * wa.intersection(&wb).count() as f64 / wa.len().max(wb.len()) as f64 };
    let (wanted, by) = (crate::covers::norm(&want.artist), crate::covers::norm(s("artist")));
    let one = crate::covers::norm(first_artist(&want.artist));
    if wanted.is_empty() || by.is_empty() { p += 0.6; } else if by == wanted { p += 2.0; } else if by.contains(&one) || one.contains(&by) || wanted.contains(&crate::covers::norm(first_artist(s("artist")))) { p += 1.7; } else { p -= 0.8; }
    if let (Some(x), Some(y)) = (want.seconds, time(s("duration"))) { let d = (x - y).abs(); p += if d <= 3.0 { 1.2 } else if d <= 10.0 { 0.5 } else if d > 40.0 { -1.0 } else { 0.0 }; }
    if !want.album.is_empty() && crate::covers::norm(&want.album) == crate::covers::norm(s("album")) { p += 0.4; }
    // Another version of it: only when that's what you had.
    let all = |t: &str| format!(" {} ", crate::covers::norm(t));
    for w in ["live", "remix", "karaoke", "cover", "instrumental", "acoustic", "sped up", "slowed", "nightcore", "8d", "tribute", "demo", "reverb"] {
        let w = format!(" {w} ");
        if all(s("title")).contains(&w) != all(&want.title).contains(&w) { p -= 1.5; }
    }
    p
}

/// Songs that were found just now: the app shows their covers.
pub static FOUND: parking_lot::Mutex<Vec<i64>> = parking_lot::Mutex::new(Vec::new());
fn tell(id: i64) { let mut f = FOUND.lock(); if f.len() < 1000 { f.push(id); } }

async fn find(app: &App, want: &Line) -> Result<Value> {
    let q = format!("{} {}", want.artist, want.title);
    // Songs first; what never came out as one (a cover, an old recording) is there as a video.
    for kind in ["songs", "videos"] {
        let l = crate::yt::music_search(app, q.trim(), kind).await?;
        let best = l.iter().filter(|s| s["kind"] == "song").take(12).map(|s| (fits(want, s), s)).max_by(|a, b| a.0.total_cmp(&b.0)).filter(|x| x.0 >= 3.0);
        if let Some((_, s)) = best { return Ok(s.clone()); }
    }
    bail!("“{}” isn't on YouTube Music", want.title)
}

/// A song from another list, as the one on YouTube Music. Others are left as they are.
pub async fn real(app: &App, it: Item) -> Result<Item> {
    if let Some(link) = it.url.strip_prefix(crate::news::TORRENT) { return crate::torrent::from_feed(app, &it, link).await; }
    if let Some(rest) = it.url.strip_prefix("spotify:") {
        let said = rest.split_once('|').map(|x| two(x.1)).unwrap_or_default();
        let want = Line { title: if it.title.is_empty() { said.1 } else { it.title.clone() }, artist: if it.artist.is_empty() { said.0 } else { it.artist.clone() }, album: it.album.clone(), seconds: it.duration, ..Default::default() };
        let s = find(app, &want).await?;
        let vid = s["id"].as_str().ok_or_else(|| anyhow!("no video"))?;
        app.db.set_found(it.id, &watch(vid), &s, time(s["duration"].as_str().unwrap_or("")));
        tell(it.id);
        return app.db.item(it.id).ok_or_else(|| anyhow!("Not found"));
    }
    // From a list with only the number of the video in it.
    if it.title == "YouTube video" { if let Some(v) = crate::yt::video_id(&it.url) {
        let n = crate::yt::watch_next(app, &v).await?;
        let title = n["title"].as_str().unwrap_or("");
        if !title.is_empty() {
            let (artist, title) = crate::music::guess_artist_title(n["channel"].as_str().unwrap_or(""), title);
            app.db.set_named(it.id, &title, &artist, &format!("https://i.ytimg.com/vi/{v}/hqdefault.jpg"));
            tell(it.id);
            return app.db.item(it.id).ok_or_else(|| anyhow!("Not found"));
        }
    } }
    Ok(it)
}

/// Looks them up one after another, slowly: YouTube doesn't like a hundred questions at once. On mobile data, or when
/// something goes wrong a few times, it stops; a song is looked up then when you play it.
pub fn later(app: &App, ids: Vec<i64>) {
    use parking_lot::Mutex;
    use std::sync::atomic::Ordering::Relaxed;
    static WAITING: Mutex<Option<std::collections::VecDeque<i64>>> = Mutex::new(None);
    if ids.is_empty() || cfg!(test) { return; }
    {
        let mut w = WAITING.lock();
        if let Some(q) = w.as_mut() { q.extend(ids); return; }
        *w = Some(ids.into());
    }
    let app = app.clone();
    tokio::spawn(async move {
        let (mut wrong, mut n) = (0, 0);
        loop {
            let next = { let mut w = WAITING.lock(); let x = w.as_mut().and_then(|q| q.pop_front()); if x.is_none() || wrong >= 4 || n >= 600 || crate::jobs::METERED.load(Relaxed) || crate::jobs::NO_NET.load(Relaxed) { *w = None; None } else { x } };
            let Some(id) = next else { return };
            let Some(it) = app.db.item(id) else { continue };
            if !it.url.starts_with("spotify:") && it.title != "YouTube video" { continue; }
            n += 1;
            match real(&app, it).await { Ok(_) => wrong = 0, Err(e) if e.to_string().contains("isn't on YouTube Music") => wrong = 0, Err(_) => wrong += 1 }
            tokio::time::sleep(std::time::Duration::from_millis(if std::env::var_os("LUMEN_YT_API").is_some() { 200 } else { 1300 })).await;
        }
    });
}

// ------------------------------------------------------------------ out of Lumen

/// A playlist as a file. "m3u": for music players. "csv": for Spotify, Apple Music and others (TuneMyMusic and Soundiiz read it),
/// and for Lumen itself.
pub fn write(app: &App, id: i64, kind: &str) -> Result<(String, Vec<u8>)> {
    let name = app.db.playlists().iter().find(|p| p["id"].as_i64() == Some(id)).and_then(|p| p["name"].as_str().map(String::from)).ok_or_else(|| anyhow!("No such playlist"))?;
    let songs = app.db.playlist_items(id);
    if songs.is_empty() { bail!("There are no songs in it yet"); }
    let by = |i: &Item| if i.artist.is_empty() { i.uploader.clone() } else { i.artist.clone() };
    let link = |i: &Item| crate::yt::video_id(&i.url).map(|v| watch(&v)).unwrap_or_default();
    let text = if kind == "m3u" {
        let mut t = format!("#EXTM3U\n#PLAYLIST:{name}\n");
        for i in &songs {
            let at = if !i.file.is_empty() { i.file.clone() } else { link(i) };
            if at.is_empty() { continue; }
            let a = by(i);
            t += &format!("#EXTINF:{},{}{}\n{at}\n", i.duration.unwrap_or(-1.0).round() as i64, if a.is_empty() { String::new() } else { format!("{a} - ") }, i.title);
        }
        t
    } else {
        // (the first character says that it's UTF-8: Excel shows "é" as "Ã©" without it)
        let q = |s: &str| if s.contains([',', '"', '\n']) || s.starts_with(['=', '+', '-', '@']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
        let mut t = String::from("\u{feff}Track name,Artist name,Album,Duration (ms),URL\r\n");
        for i in &songs { t += &format!("{},{},{},{},{}\r\n", q(&i.title), q(&by(i)), q(&i.album), i.duration.map(|d| ((d * 1000.0) as i64).to_string()).unwrap_or_default(), link(i)); }
        t
    };
    let safe: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { ' ' } else { c }).collect::<String>().trim().chars().take(80).collect();
    Ok((format!("{}.{}", if safe.is_empty() { "Playlist" } else { &safe }, if kind == "m3u" { "m3u8" } else { "csv" }), text.into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn one(name: &str, t: &str) -> List { read(name, t.as_bytes()).unwrap().remove(0) }

    #[test]
    fn files_of_other_apps() {
        // Exportify: commas and quotes in the names, milliseconds.
        let l = one("rainy_day.csv", "\"Track URI\",\"Track Name\",\"Artist URI(s)\",\"Artist Name(s)\",\"Album Name\",\"Album Artist Name(s)\",\"Track Duration (ms)\"\n\"spotify:track:aa11\",\"Hello, \"\"Again\"\"\",\"x\",\"Night Bakery, Juno\",\"Rooms\",\"Night Bakery\",\"215000\"\n\n");
        assert_eq!(l.name, "rainy_day");
        assert_eq!(l.songs, vec![Line { title: "Hello, \"Again\"".into(), artist: "Night Bakery, Juno".into(), album: "Rooms".into(), seconds: Some(215.0), at: "spotify:track:aa11".into(), thumb: String::new() }]);
        // TuneMyMusic: several lists in one file.
        let l = read("My Spotify Library.csv", "Track name,Artist name,Album,Playlist name,Type,ISRC,Spotify - id\nA,B,C,Morning,Playlist,US1,1\nD,E,F,Night,Playlist,US2,2\nG,H,I,Morning,Playlist,US3,3\n".as_bytes()).unwrap();
        assert_eq!(l.iter().map(|l| (l.name.as_str(), l.songs.len())).collect::<Vec<_>>(), [("Morning", 2), ("Night", 1)]);
        // Soundiiz: semicolons. And tabs.
        assert_eq!(one("a.csv", "title;artist;album;isrc\nA;B;C;D\n").songs[0].artist, "B");
        assert_eq!(one("a.tsv", "Title\tArtist\tDuration\nA\tB\t3:05\n").songs[0].seconds, Some(185.0));
        // Takeout: only numbers, with a heading in Dutch; and the library with names.
        let l = one("Zomer-video's.csv", "Video-ID,Tijdstempel\ndQw4w9WgXcQ,2024-01-01T10:00:00+00:00\n aaaaaaaaaaa,2024\n");
        assert_eq!(l.songs.iter().map(|s| s.at.as_str()).collect::<Vec<_>>(), ["https://music.youtube.com/watch?v=dQw4w9WgXcQ", "https://music.youtube.com/watch?v=aaaaaaaaaaa"]);
        assert_eq!(one("m.csv", "Video ID,Song Title,Album Title,Artist Name 1\ndQw4w9WgXcQ,T,A,X\n").songs[0].title, "T");
    }

    #[test]
    fn m3u_and_text() {
        let l = one("mix.m3u8", "\u{feff}#EXTM3U\r\n#PLAYLIST:Late, night\r\n#EXTINF:215 logo=\"a,b\",Juno Vale - Ferry - Live\r\n/music/a.mp3\r\n#EXTINF:-1,Only a title\r\nhttps://youtu.be/dQw4w9WgXcQ\r\nC:\\Music\\03 - Harbor Lights - Undertow.flac\r\n");
        assert_eq!(l.name, "Late, night");
        assert_eq!((l.songs[0].artist.as_str(), l.songs[0].title.as_str(), l.songs[0].seconds), ("Juno Vale", "Ferry - Live", Some(215.0)));
        assert_eq!((l.songs[1].title.as_str(), l.songs[1].at.as_str()), ("Only a title", "https://music.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert_eq!(l.songs.len(), 3);
        let l = one("list.txt", "My favourites\n1. Slow Garden – Moss (3:12)\n12) Juno Vale - Ferry\nhttps://www.youtube.com/watch?v=dQw4w9WgXcQ\nhttps://example.com/x\n");
        assert_eq!(l.songs.iter().map(|s| (s.artist.as_str(), s.title.as_str(), s.seconds)).collect::<Vec<_>>(), [("Slow Garden", "Moss", Some(192.0)), ("Juno Vale", "Ferry", None), ("", "", None)]);
        for (n, b) in [("a.txt", &b"just some words\nand more"[..]), ("a.csv", b"colour,size\nred,3\n"), ("a.jpg", b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x02\x03\x04\x05\x06\x07\x01\x01\x01"), ("a.csv", b"")] { assert!(read(n, b).is_err(), "{n}"); }
    }

    #[test]
    fn the_right_version() {
        let w = Line { title: "Undertow - 2011 Remaster".into(), artist: "Harbor Lights, Juno".into(), seconds: Some(200.0), ..Default::default() };
        let v = |t: &str, a: &str, d: &str| json!({ "title": t, "artist": a, "duration": d, "album": "" });
        assert!(fits(&w, &v("Undertow", "Harbor Lights", "3:21")) >= 5.0);
        let good = fits(&w, &v("Undertow", "Harbor Lights & Juno", "3:19"));
        for (t, a, d) in [("Undertow (Live)", "Harbor Lights", "4:40"), ("Undertow (Karaoke Version)", "Sing Along", "3:20"), ("Undertow", "Somebody Else", "2:10"), ("Lanterns", "Harbor Lights", "3:20")] { assert!(fits(&w, &v(t, a, d)) < good, "{t} by {a}"); }
        assert!(fits(&w, &v("Lanterns", "Harbor Lights", "3:20")) < 3.4 && fits(&w, &v("Lanterns", "Another", "3:20")) < 3.0);
        // A live one when you had a live one.
        let live = Line { title: "Undertow (Live)".into(), artist: "Harbor Lights".into(), ..Default::default() };
        assert!(fits(&live, &v("Undertow (Live)", "Harbor Lights", "")) > fits(&live, &v("Undertow", "Harbor Lights", "")));
    }

    #[tokio::test]
    async fn in_and_out_again() {
        let app = crate::test_app();
        let csv = "Track name,Artist name,Album,Duration (ms),URL\nMoss,Slow Garden,Green,192000,https://music.youtube.com/watch?v=aaaaaaaaaaa\nFerry,Juno Vale,,,\n\"Hello, \"\"you\"\"\",\"A, B\",,100000,\n";
        let v = add(&app, read("Rainy.csv", csv.as_bytes()).unwrap()).unwrap();
        assert_eq!((v[0]["songs"].as_i64(), v[0]["added"].as_i64(), v[0]["new"].as_bool()), (Some(3), Some(3), Some(true)));
        let id = v[0]["id"].as_i64().unwrap();
        // The same file again: nothing twice. One more song: only that one.
        let v = add(&app, read("rainy.csv", format!("{csv}New,Somebody,,,\n").as_bytes()).unwrap()).unwrap();
        assert_eq!((v[0]["id"].as_i64(), v[0]["added"].as_i64(), v[0]["new"].as_bool()), (Some(id), Some(1), Some(false)));
        let l = app.db.playlist_items(id);
        assert_eq!(l.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Moss", "Ferry", "Hello, \"you\"", "New"]);
        assert!(l[1].url.starts_with("spotify:name:"), "{}", l[1].url);
        // Out and in again: the same songs, no new ones.
        let (name, b) = write(&app, id, "csv").unwrap();
        assert_eq!(name, "Rainy.csv");
        let v = add(&app, read(&name, &b).unwrap()).unwrap();
        assert_eq!(v[0]["added"].as_i64(), Some(0));
        let (_, m) = write(&app, id, "m3u").unwrap();
        assert!(String::from_utf8(m).unwrap().contains("#EXTINF:192,Slow Garden - Moss\nhttps://music.youtube.com/watch?v=aaaaaaaaaaa\n"));
    }
}

//! What's behind a link, looked up without yt-dlp wherever that's possible: YouTube (a video, a playlist, a channel), podcast
//! feeds, and links that are simply a file. yt-dlp is for downloading; it takes seconds to start on a phone.
use crate::{db::Entry, ytdlp::{self, Probe}, App};
use anyhow::{anyhow, Result};
use serde_json::Value;

pub async fn probe(app: &App, url: &str, limit: Option<u32>) -> Result<Probe> {
    let url = url.trim();
    let most = limit.unwrap_or(2000) as usize;
    match ours(app, url, most).await {
        Ok(Some(p)) if !p.entries.is_empty() => return Ok(p),
        Ok(_) => {}
        Err(e) => eprintln!("links: {e:#}"),
    }
    ytdlp::probe(app, url, limit).await
}

async fn ours(app: &App, url: &str, most: usize) -> Result<Option<Probe>> {
    let low = url.to_lowercase();
    if low.contains("youtube.com/") || low.contains("youtu.be/") { return youtube(app, url, most).await; }
    if !low.starts_with("http") { return Ok(None); }
    if let Some((head, list)) = crate::jobs::podcast(app, url).await.unwrap_or(None) {
        let entries: Vec<Entry> = list.into_iter().take(most).enumerate().map(|(i, e)| Entry { idx: i as i64 + 1, thumb: if e.thumb.is_empty() { head.image.clone() } else { e.thumb.clone() }, ..e }).collect();
        return Ok(Some(Probe { url: url.into(), title: if head.title.is_empty() { url.into() } else { head.title }, kind: "feed".into(), uploader: head.author, source_url: url.into(), thumb: head.image, entries }));
    }
    if ytdlp::is_media(app, url).await {
        let name = crate::reader::percent_decode(low.split(['?', '#']).next().map(|p| &url[..p.len()]).unwrap_or(url).rsplit('/').next().unwrap_or(""));
        let title = name.rsplit_once('.').map(|x| x.0.to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| if name.is_empty() { url.into() } else { name.clone() });
        let audio = ytdlp::AUDIO_EXT.iter().any(|e| name.to_lowercase().ends_with(&format!(".{e}")));
        let e = Entry { url: url.into(), title: title.replace(['_', '+'], " "), audio, idx: 1, ..Default::default() };
        return Ok(Some(Probe { url: url.into(), title: e.title.clone(), kind: "single".into(), uploader: "Singles".into(), source_url: "lumen:singles".into(), thumb: String::new(), entries: vec![e] }));
    }
    Ok(None)
}

fn secs(d: &str) -> Option<f64> { d.split(':').map(|x| x.trim().parse::<f64>().ok()).try_fold(0.0, |a, x| Some(a * 60.0 + x?)).filter(|d| *d > 0.0) }

/// A result of ours as something for the library. `music`: a link of YouTube Music stays one.
fn entry(v: &Value, i: usize, music: bool) -> Option<Entry> {
    let id = v["id"].as_str().filter(|x| x.len() == 11)?;
    if !matches!(v["kind"].as_str(), Some("video" | "short" | "live" | "song")) { return None; }
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Some(Entry {
        url: format!("https://{}.youtube.com/watch?v={id}", if music { "music" } else { "www" }),
        title: s("title"), uploader: s("channel"), duration: secs(v["duration"].as_str().unwrap_or("")), thumb: s("thumb"), idx: i as i64 + 1, ..Default::default()
    })
}

fn part(url: &str, after: &str) -> Option<String> { url.split(after).nth(1).map(|x| x.split(['&', '?', '/', '#']).next().unwrap_or("").to_string()).filter(|x| !x.is_empty()) }

async fn youtube(app: &App, url: &str, most: usize) -> Result<Option<Probe>> {
    let music = url.contains("music.youtube.com");
    // A playlist or an album. (Mixes, "RD…", never end and are different for everyone.)
    if let Some(id) = part(url, "list=").filter(|l| !l.starts_with("RD") && l != "WL" && l != "LL") {
        let mut v = crate::yt::playlist(app, &id, None).await?;
        let title = v["title"].as_str().unwrap_or("").to_string();
        let mut l: Vec<Value> = vec![];
        for _ in 0..30 {
            l.extend(v["items"].as_array().cloned().unwrap_or_default());
            let Some(next) = v["next"].as_str().map(String::from).filter(|_| l.len() < most) else { break };
            v = crate::yt::playlist(app, &id, Some(&next)).await?;
        }
        let entries: Vec<Entry> = l.iter().enumerate().filter_map(|(i, v)| entry(v, i, music)).take(most).collect();
        let first = entries.first().ok_or_else(|| anyhow!("nothing in that playlist"))?;
        let (by, thumb) = (if entries.iter().all(|e| e.uploader == first.uploader) { first.uploader.clone() } else { String::new() }, first.thumb.clone());
        return Ok(Some(Probe { url: url.into(), title, kind: "playlist".into(), uploader: by, source_url: url.into(), thumb, entries }));
    }
    if let Some(id) = crate::yt::video_id(url).or_else(|| part(url, "/shorts/")).or_else(|| part(url, "/live/")) {
        let v = crate::yt::watch_next(app, &id).await?;
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        if s("title").is_empty() { return Ok(None); }
        let e = Entry { url: format!("https://{}.youtube.com/watch?v={id}", if music { "music" } else { "www" }), title: s("title"), uploader: s("channel"), thumb: format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"), idx: 1, ..Default::default() };
        let from = if s("channel_id").is_empty() { "lumen:singles".into() } else { format!("https://www.youtube.com/channel/{}", s("channel_id")) };
        return Ok(Some(Probe { url: url.into(), title: e.title.clone(), kind: "single".into(), uploader: if e.uploader.is_empty() { "Singles".into() } else { e.uploader.clone() }, source_url: from, thumb: e.thumb.clone(), entries: vec![e] }));
    }
    if ["/@", "/channel/", "/c/", "/user/"].iter().any(|p| url.contains(p)) {
        let base = url.split(['?', '#']).next().unwrap_or(url).trim_end_matches('/').trim_end_matches("/videos").trim_end_matches("/featured").to_string();
        let id = match part(&base, "/channel/").filter(|c| c.starts_with("UC")) {
            Some(c) => c,
            None => crate::yt::resolve_url(app, &base).await?["browseEndpoint"]["browseId"].as_str().filter(|b| b.starts_with("UC")).ok_or_else(|| anyhow!("that channel isn't there"))?.to_string(),
        };
        let mut v = crate::yt::channel(app, &id, "videos", None).await?;
        let (title, thumb) = (v["title"].as_str().unwrap_or("").to_string(), v["avatar"].as_str().unwrap_or("").to_string());
        let mut l: Vec<Value> = vec![];
        for _ in 0..70 {
            l.extend(v["items"].as_array().cloned().unwrap_or_default());
            let Some(next) = v["next"].as_str().map(String::from).filter(|_| l.len() < most) else { break };
            v = crate::yt::channel(app, &id, "videos", Some(&next)).await?;
        }
        let entries = l.iter().enumerate().filter_map(|(i, v)| entry(v, i, false)).take(most).map(|e| Entry { uploader: title.clone(), ..e }).collect();
        return Ok(Some(Probe { url: url.into(), title: title.clone(), kind: "feed".into(), uploader: title, source_url: format!("{base}/videos"), thumb, entries }));
    }
    Ok(None)
}

/// "&amp;" and the like, as what they stand for.
pub fn unescape(s: &str) -> String {
    if !s.contains('&') { return s.to_string(); }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| {
            let n = &rest[1..e];
            if let Some(d) = n.strip_prefix('#') { return d.strip_prefix(['x', 'X']).map(|h| u32::from_str_radix(h, 16)).unwrap_or_else(|| d.parse()).ok().and_then(char::from_u32); }
            Some(match n { "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => ' ', "mdash" => '—', "ndash" => '–', "hellip" => '…', "rsquo" => '’', "lsquo" => '‘', "ldquo" => '“', "rdquo" => '”', "bull" => '•', "middot" => '·', "eacute" => 'é', "euml" => 'ë', "euro" => '€', _ => return None })
        });
        match (c, end) { (Some(c), Some(e)) => { out.push(c); rest = &rest[e + 1..]; } _ => { out.push('&'); rest = &rest[1..]; } }
    }
    out.push_str(rest);
    out
}

/// A name on one line, as it's meant to be read: no line breaks or rows of spaces, "&amp;" as "&", and none of the invisible
/// characters that turn the rest of the line around.
pub fn one_line(s: &str) -> String {
    let odd = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{200b}') || c.is_control() && !c.is_whitespace();
    if !s.contains('&') && !s.contains(odd) && !s.contains("  ") && !s.contains(['\n', '\r', '\t']) && s.trim().len() == s.len() { return s.to_string(); }
    unescape(s).chars().filter(|c| !odd(*c)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of a piece of HTML: a line for each paragraph, a dot for each point of a list.
pub fn words(html: &str, most: usize) -> String {
    let mut out = String::new();
    let (mut tag, mut in_tag) = (String::new(), false);
    for c in html.chars() {
        match c {
            '<' => { in_tag = true; tag.clear(); }
            '>' if in_tag => {
                in_tag = false;
                let t = tag.trim_start_matches('/').split([' ', '/']).next().unwrap_or("").to_lowercase();
                if t == "li" && !tag.starts_with('/') { out.push_str("\n• "); }
                else if matches!(t.as_str(), "p" | "br" | "div" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4") { out.push('\n'); }
            }
            _ if in_tag => tag.push(c),
            _ => out.push(c),
        }
    }
    let text = unescape(&out);
    let mut lines: Vec<String> = vec![];
    for l in text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")) {
        if l.is_empty() && lines.last().is_none_or(|p: &String| p.is_empty()) { continue; }
        lines.push(l);
    }
    let t = lines.join("\n").trim().to_string();
    if t.chars().count() > most { t.chars().take(most).collect::<String>().trim_end().to_string() + "…" } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_on_one_line() {
        for (a, b) in [("Line one\nLine two\r\n three", "Line one Line two three"), ("  a &amp; b  ", "a & b"), ("L'\u{202e}été", "L'été"), ("plain & simple", "plain & simple"), ("two  spaces", "two spaces"), ("進撃の巨人　完結編", "進撃の巨人　完結編")] { assert_eq!(super::one_line(a), b); }
    }

    #[test]
    fn html_to_words() {
        assert_eq!(words("<p>In this one: <b>two</b> stories &amp; a song.</p><p>Links: <a href=\"https://x/1\">notes</a></p><ul><li>00:30 The start</li><li>12:10 Halfway</li></ul>", 900),
            "In this one: two stories & a song.\n\nLinks: notes\n\n• 00:30 The start\n• 12:10 Halfway");
        assert_eq!(words("Just   text\nand more", 900), "Just text\nand more");
        assert_eq!(words("abcdef", 3), "abc…");
        assert_eq!(unescape("Tom &#38; Jerry&#x2019;s &eacute;t&eacute; &unknown; & more &"), "Tom & Jerry’s été &unknown; & more &");
        assert_eq!(words("", 3), "");
    }
    #[test]
    fn parts_of_a_link() {
        assert_eq!(part("https://www.youtube.com/watch?v=abc&list=PLx&index=2", "list=").as_deref(), Some("PLx"));
        assert_eq!(part("https://www.youtube.com/shorts/abcdefghijk?feature=share", "/shorts/").as_deref(), Some("abcdefghijk"));
        assert_eq!(secs("1:02:03"), Some(3723.0));
        assert_eq!(secs("LIVE"), None);
    }
}

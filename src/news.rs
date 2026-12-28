//! What's new: episodes, podcasts, uploads and chapters found by the background checks. Each one is told
//! once (a notification on the phone) and stays in the "What's new" list.
//! The phone also runs these checks while Lumen is closed (`check_closed`), without starting the whole engine.

use crate::{db::now, jobs, App};
use rusqlite::params;
use serde_json::{json, Value};
use std::{path::PathBuf, sync::OnceLock, time::Duration};

/// (kind, name of a group of them, one, several)
pub const KINDS: [(&str, &str, &str, &str); 4] = [
    ("shows", "New episodes", "new episode", "new episodes"),
    ("podcasts", "New podcast episodes", "new podcast episode", "new podcast episodes"),
    ("videos", "New videos", "new video", "new videos"),
    ("chapters", "New chapters", "new chapter", "new chapters"),
];
/// Older things aren't news any more (e.g. after not opening Lumen for a month).
const FRESH: i64 = 7 * 86_400;

/// How a check runs.
#[derive(Clone, Copy, Default)]
pub struct How {
    /// Lumen is closed: only look things up over the internet. Downloads are queued for the next start.
    pub light: bool,
    /// You're looking at it right now: goes in the list, but no notification.
    pub quiet: bool,
}

pub struct News<'a> {
    pub kind: &'a str,
    /// What makes it the same thing next time (never told twice).
    pub key: &'a str,
    /// The show, channel or series.
    pub title: &'a str,
    /// The episode, video or chapter.
    pub text: &'a str,
    /// Where a tap goes: {"to": "source" | "manga" | "page" | "show" | "video", …}
    pub open: Value,
}

/// Set by the phone app: shows notifications (what `take` returns).
pub static SHOW: OnceLock<Box<dyn Fn(String) + Send + Sync>> = OnceLock::new();

pub fn init(app: &App) {
    let _ = app.db.conn().execute_batch(
        "CREATE TABLE IF NOT EXISTS news(key TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, text TEXT NOT NULL, open TEXT NOT NULL,
           at INTEGER NOT NULL, sent INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0);");
    let _ = app.db.conn().execute("DELETE FROM news WHERE at<?1", params![now() - 60 * 86_400]);
    app.db.no_future();
}

pub fn wanted(app: &App, kind: &str) -> bool {
    let s = app.settings();
    match kind { "shows" => s.notify_shows, "podcasts" => s.notify_podcasts, "videos" => s.notify_videos, _ => s.notify_chapters }
}

/// Is something from this moment (0 = unknown) still news?
pub fn fresh(ts: i64) -> bool { ts <= 0 || now() - ts < FRESH }

pub fn add(app: &App, n: News, how: How) -> bool {
    app.db.conn().execute("INSERT OR IGNORE INTO news(key,kind,title,text,open,at,sent,seen) VALUES(?1,?2,?3,?4,?5,?6,?7,?7)",
        params![n.key, n.kind, n.title, n.text, n.open.to_string(), now(), how.quiet as i64]).unwrap_or(0) > 0
}

/// "What's new", newest first.
pub fn list(app: &App, limit: i64) -> Vec<Value> {
    rows(app, "SELECT key,kind,title,text,open,at,seen FROM news WHERE seen<2 ORDER BY at DESC, rowid DESC LIMIT ?1", limit)
}
fn rows(app: &App, sql: &str, arg: i64) -> Vec<Value> {
    let c = app.db.conn();
    let Ok(mut st) = c.prepare(sql) else { return vec![] };
    st.query_map(params![arg], |r| Ok(json!({
        "key": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?, "text": r.get::<_, String>(3)?,
        "open": serde_json::from_str::<Value>(&r.get::<_, String>(4)?).unwrap_or(Value::Null), "at": r.get::<_, i64>(5)?, "seen": r.get::<_, i64>(6)? == 1,
    }))).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
}
pub fn unseen(app: &App) -> i64 { app.db.conn().query_row("SELECT COUNT(*) FROM news WHERE seen=0", [], |r| r.get(0)).unwrap_or(0) }
pub fn mark_seen(app: &App) { let _ = app.db.conn().execute("UPDATE news SET seen=1 WHERE seen=0", []); }
/// Empties the list (what was in it still counts as told).
pub fn clear(app: &App) { let _ = app.db.conn().execute("UPDATE news SET seen=2, sent=1", []); }

/// What hasn't been told yet, ready for notifications: one per show or series, grouped by kind. Counts as told from now on.
pub fn take(app: &App) -> Option<String> {
    let new = rows(app, "SELECT key,kind,title,text,open,at,seen FROM news WHERE sent=?1 ORDER BY at, rowid", 0);
    if new.is_empty() { return None; }
    // A new one about the same show takes the place of the last one. What that one told since yesterday, and you didn't look at,
    // is told along with it.
    let told = rows(app, "SELECT key,kind,title,text,open,at,seen FROM news WHERE sent=1 AND seen=0 AND at>?1 ORDER BY at, rowid", now() - 86_400);
    let mut new = new;
    let at = new.len();
    new.splice(0..0, told.into_iter().filter(|o| new.iter().any(|n| n["kind"] == o["kind"] && n["title"] == o["title"])).collect::<Vec<_>>());
    if new.len() > at { new.sort_by_key(|n| n["at"].as_i64().unwrap_or(0)); }
    let _ = app.db.conn().execute("UPDATE news SET sent=1 WHERE sent=0", []);
    let groups: Vec<Value> = KINDS.iter().filter(|k| wanted(app, k.0)).filter_map(|(kind, name, one, many)| {
        let of: Vec<&Value> = new.iter().filter(|n| n["kind"] == *kind).collect();
        if of.is_empty() { return None; }
        let count = |n: usize| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
        let mut titles: Vec<&str> = vec![];
        for n in &of { let t = n["title"].as_str().unwrap_or(""); if !titles.contains(&t) { titles.push(t); } }
        let items: Vec<Value> = titles.iter().map(|t| {
            let its: Vec<&Value> = of.iter().filter(|n| n["title"] == *t).copied().collect();
            let texts: Vec<&str> = its.iter().filter_map(|n| n["text"].as_str()).collect();
            // Several videos of a channel: the tap can't choose one, so it goes to the list.
            let open = if its.len() > 1 && its[0]["open"]["to"] == "video" { json!({ "to": "news" }) } else { its[0]["open"].clone() };
            json!({ "id": id_of(&format!("{kind}/{t}")), "title": t, "text": if texts.len() == 1 { texts[0].to_string() } else { count(texts.len()) }, "lines": texts, "open": open.to_string() })
        }).collect();
        let lines: Vec<String> = items.iter().map(|i| format!("{}: {}", i["title"].as_str().unwrap_or(""), i["text"].as_str().unwrap_or(""))).collect();
        Some(json!({ "kind": kind, "name": name, "id": id_of(kind), "title": count(of.len()), "lines": lines, "items": items, "open": json!({ "to": "news" }).to_string() }))
    }).collect();
    (!groups.is_empty()).then(|| json!(groups).to_string())
}
/// A steady number for a notification, so a newer one about the same show replaces it.
fn id_of(s: &str) -> i32 { 1000 + (s.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32) % 1_000_000_000) as i32 }

/// Tells what hasn't been told yet.
pub fn flush(app: &App) {
    let Some(show) = SHOW.get() else { return };
    if let Some(n) = take(app) { show(n); }
}

/// Looks for everything that's due (everything at all with `force`).
pub async fn check(app: &App, how: How, force: bool) {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    if jobs::NO_NET.load(std::sync::atomic::Ordering::Relaxed) { return; } // (when it's back, everything that was due still is)
    let hours = if force { 0 } else { app.settings().check_hours.max(1) as i64 };
    for src in app.db.sources().unwrap_or_default() {
        if src.follow && crate::clock::ago(src.last_checked) >= hours * 3600 {
            if let Err(e) = jobs::check_source(app, src.id, how).await {
                eprintln!("check {}: {e}", src.id);
                // (a lost connection counts for nothing: once more in half an hour. A feed that's gone waits its turn.)
                if jobs::passing(&format!("{e:#}")) { app.db.touch_source_at(src.id, now() - hours.max(1) * 3600 + 1800); }
            }
        }
    }
    crate::addons::check_follows(app, hours, how).await;
    crate::books::check_follows(app, hours, how).await;
    youtube(app, hours, how).await;
}

/// New uploads of the YouTube channels you're subscribed to (their public feeds; no yt-dlp).
async fn youtube(app: &App, hours: i64, how: How) {
    use futures::StreamExt;
    if !wanted(app, "videos") { return; }
    let last: i64 = app.db.kv("news_yt_at").and_then(|s| s.parse().ok()).unwrap_or(0);
    if crate::clock::ago(last) < hours * 3600 { return; }
    // When each channel was first looked at: only later uploads are news. "" = the account's own feed.
    let mut since: serde_json::Map<String, Value> = app.db.kv("news_yt_since").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut found: Vec<(Value, i64)> = vec![];
    if let Some(items) = crate::yt::account_subscriptions(app).await {
        let from = since.entry("").or_insert(json!(now())).as_i64().unwrap_or(0).min(now());
        for v in items { let ts = now() - ago_secs(v["published"].as_str().unwrap_or("")); if ts > from { found.push((v, ts)); } }
    }
    let channels: Vec<String> = crate::yt::subs_list(app).iter().filter_map(|s| s["id"].as_str().map(String::from)).collect();
    since.retain(|k, _| k.is_empty() || channels.contains(k));
    let mut feeds = futures::stream::iter(channels.clone().into_iter().map(|c| async move { let r = crate::yt::channel_feed(app, &c).await; (c, r) })).buffer_unordered(6);
    let mut reached = channels.is_empty();
    while let Some((c, r)) = feeds.next().await {
        let Ok(list) = r else { continue };
        reached = true;
        let from = since.entry(c).or_insert(json!(now())).as_i64().unwrap_or(0).min(now());
        for v in list { let ts = v["ts"].as_i64().unwrap_or(0); if ts > from { found.push((v, ts)); } }
    }
    if !reached { return; } // no internet: try again next time
    app.db.set_kv("news_yt_since", &Value::Object(since).to_string());
    app.db.set_kv("news_yt_at", &now().to_string());
    let watched = crate::yt::history_ids(app, 300);
    found.sort_by_key(|f| f.1);
    for (v, ts) in found {
        let id = v["id"].as_str().unwrap_or("");
        if id.is_empty() || v["kind"] == "short" || !fresh(ts) || watched.iter().any(|w| w == id) { continue; }
        video(app, &v, how);
    }
}

/// A new YouTube video, whether its channel is a subscription or in the library.
fn video(app: &App, v: &Value, how: How) {
    let id = v["id"].as_str().unwrap_or("");
    let open = json!({ "to": "video", "video": { "kind": "video", "id": id, "title": v["title"], "channel": v["channel"], "channel_id": v["channel_id"], "thumb": v["thumb"], "duration": v["duration"], "published": v["published"] } });
    add(app, News { kind: "videos", key: &format!("yt:{id}"), title: v["channel"].as_str().unwrap_or("YouTube"), text: v["title"].as_str().unwrap_or(""), open }, how);
}

/// "3 hours ago" in seconds (a very long time when it isn't clear).
fn ago_secs(s: &str) -> i64 {
    let mut w = s.split_whitespace().skip_while(|x| x.parse::<i64>().is_err());
    let (Some(n), Some(unit)) = (w.next().and_then(|x| x.parse::<i64>().ok()), w.next()) else { return i64::MAX / 4 };
    n * match unit.trim_end_matches('s') { "second" => 1, "minute" => 60, "hour" => 3600, "day" => 86_400, "week" => 604_800, _ => return i64::MAX / 4 }
}

/// A followed library source got something new.
pub fn from_source(app: &App, src: &crate::db::Source, item: i64, e: &crate::db::Entry, ts: i64, how: How) {
    if !fresh(ts) { return; }
    if let Some(id) = crate::yt::video_id(&e.url) {
        // The same key as for a subscription, so a channel that's both is told once.
        video(app, &json!({ "id": id, "title": e.title, "channel": if e.uploader.is_empty() { &src.title } else { &e.uploader }, "thumb": e.thumb }), how);
        return;
    }
    add(app, News { kind: if e.audio { "podcasts" } else { "videos" }, key: &format!("item:{item}"), title: &src.title, text: &e.title, open: json!({ "to": "source", "id": src.id }) }, how);
}

// ---------------------------------------------------------------- podcast feeds

/// The podcast itself: its name, who makes it, its picture.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Head { pub title: String, pub author: String, pub image: String }

/// The torrent something in a feed is about: a magnet, or where its .torrent file is.
fn torrent_of(it: roxmltree::Node) -> Option<String> {
    let l: Vec<(&str, String)> = it.children().filter(|c| c.is_element()).filter_map(|c| {
        let name = c.tag_name().name();
        let v = if name == "enclosure" { c.attribute("url") } else { c.text() }?.trim().to_string();
        Some((if name == "enclosure" && c.attribute("type").is_some_and(|t| t.contains("bittorrent")) { "torrent" } else { name }, v))
    }).collect();
    let file = |u: &str| u.starts_with("http") && u.split(['?', '#']).next().unwrap_or("").to_lowercase().ends_with(".torrent");
    l.iter().find(|x| x.1.starts_with("magnet:?")).or_else(|| l.iter().find(|x| x.0 == "torrent" && x.1.starts_with("http"))).or_else(|| l.iter().find(|x| matches!(x.0, "enclosure" | "link") && file(&x.1))).map(|x| x.1.clone())
}
/// An address of something in such a feed, before it's looked up: "tor:" and the link.
pub const TORRENT: &str = "tor:";

/// Reads a podcast feed (RSS): the newest episodes with the time they came out. The addresses are written the way
/// yt-dlp writes them, because that's how the feed was added.
pub fn rss(xml: &str) -> Option<(Head, Vec<crate::db::Entry>)> {
    let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(xml.trim_start_matches('\u{feff}').trim_start(), opt).ok()?;
    let channel = doc.root_element().children().find(|n| n.tag_name().name() == "channel")?;
    let author = channel.children().find(|n| n.tag_name().name() == "author").and_then(|n| n.text()).unwrap_or("").trim().to_string();
    let own = |name: &str| channel.children().find(|n| n.tag_name().name() == name && n.tag_name().namespace().is_none());
    let head = Head {
        title: own("title").and_then(|n| n.text()).unwrap_or("").trim().to_string(), author: author.clone(),
        image: channel.children().find(|n| n.tag_name().name() == "image" && n.attribute("href").is_some()).and_then(|n| n.attribute("href"))
            .or_else(|| own("image")?.children().find(|n| n.tag_name().name() == "url")?.text()).unwrap_or("").trim().to_string(),
    };
    let mut out = vec![];
    for it in channel.children().filter(|n| n.tag_name().name() == "item") {
        let plain = |name: &str| it.children().find(|c| c.tag_name().name() == name && c.tag_name().namespace().is_none()).and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        let itunes = |name: &str| it.children().find(|c| c.tag_name().name() == name && c.tag_name().namespace().is_some_and(|n| n.contains("itunes"))).and_then(|c| c.text()).map(|t| t.trim().to_string());
        if let Some(link) = torrent_of(it) {
            let size = it.children().find(|c| c.tag_name().name() == "size").and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| t.len() < 20 && t.contains('B')).unwrap_or_default();
            let ts = plain("pubDate").and_then(|d| chrono::DateTime::parse_from_rfc2822(&d).ok()).map(|d| d.timestamp()).unwrap_or(0);
            out.push(crate::db::Entry { url: format!("{TORRENT}{link}"), title: plain("title").unwrap_or_else(|| "Torrent".into()), uploader: size, date: ts, ..Default::default() });
            continue;
        }
        let enc = it.children().find(|c| c.tag_name().name() == "enclosure");
        let Some(mut url) = enc.and_then(|e| e.attribute("url")).map(String::from).or_else(|| plain("link")).filter(|u| u.starts_with("http")) else { continue };
        let ext = url.split(['?', '#']).next().unwrap_or("").rsplit('.').next().unwrap_or("").to_lowercase();
        let audio = enc.and_then(|e| e.attribute("type")).is_some_and(|t| t.starts_with("audio")) || ["mp3", "m4a", "ogg", "opus", "aac", "flac", "wav"].contains(&ext.as_str());
        if let Some(g) = it.children().find(|c| c.tag_name().name() == "guid").and_then(|c| c.text()).filter(|g| !g.is_empty()) {
            url = format!("{url}#__youtubedl_smuggle={}", jobs::urlenc(&format!("{{\"force_videoid\": {}}}", ascii_json(g))));
        }
        let ts = plain("pubDate").and_then(|d| chrono::DateTime::parse_from_rfc2822(&d).ok()).map(|d| d.timestamp()).unwrap_or(0);
        let duration = itunes("duration").and_then(|d| d.split(':').map(|x| x.trim().parse::<f64>().ok()).try_fold(0.0, |a, x| Some(a * 60.0 + x?))).filter(|d| *d > 0.0);
        // (the longest of the places where makers write it)
        let about = [it.children().find(|c| c.tag_name().name() == "encoded").and_then(|c| c.text()).map(String::from), plain("description"), itunes("summary")].into_iter().flatten().map(|h| crate::links::words(&h, 6000)).max_by_key(|t| t.len()).unwrap_or_default();
        let thumb = it.children().find(|c| c.tag_name().name() == "image").and_then(|c| c.attribute("href")).unwrap_or("").to_string();
        // Chapters written next to it, for those that don't have the times in their words.
        let marks: Vec<String> = it.descendants().filter(|c| c.tag_name().name() == "chapter").filter_map(|c| Some(format!("{} {}", c.attribute("start")?.split('.').next()?, c.attribute("title")?.trim()))).collect();
        let about = if marks.len() > 1 && times(&about, 0.0).is_empty() { format!("{about}\n\n{}", marks.join("\n")).trim().to_string() } else { about };
        out.push(crate::db::Entry {
            url, title: plain("title").or_else(|| itunes("title")).unwrap_or_else(|| "New episode".into()), uploader: author.clone(), duration,
            episode: itunes("episode").and_then(|e| e.parse().ok()), season: itunes("season").and_then(|e| e.parse().ok()), audio, date: ts, about, thumb, ..Default::default()
        });
    }
    Some((head, out))
}
/// The chapters in what an episode is about: "00:30 The start" on lines of their own. `long`: how long it is (0: not known).
pub fn times(about: &str, long: f64) -> Vec<(f64, String)> {
    let at = |t: &str| t.split(':').map(|x| x.parse::<f64>().ok()).try_fold(0.0, |a, x| Some(a * 60.0 + x?));
    let mut l: Vec<(f64, String)> = vec![];
    for line in about.lines() {
        let first = crate::re!(r"^[\s•*·–—-]*[\(\[]?(\d{1,2}(?::\d{2}){1,2})(?:[.,]\d+)?(?:\s*[-–—]\s*\d{1,2}(?::\d{2}){1,2})?[\)\]]?[\s:–—-]*(.*)$").captures(line).map(|c| (c[1].to_string(), c[2].to_string()));
        let last = || crate::re!(r"^[\s•*·–—-]*(.+?)[\s:–—-]*[\(\[]?\b(\d{1,2}(?::\d{2}){1,2})[\)\]]?\s*$").captures(line).map(|c| (c[2].to_string(), c[1].to_string()));
        let Some((t, name)) = first.filter(|x| !x.1.trim().is_empty()).or_else(last) else { continue };
        let (Some(s), name) = (at(&t), name.trim()) else { continue };
        // (a sentence with a time of the day in it isn't a chapter)
        if name.chars().count() > 160 || long > 0.0 && s >= long { continue; }
        if l.last().is_some_and(|p| s <= p.0) { continue; }
        l.push((s, name.chars().take(120).collect()));
    }
    if l.len() < 2 { return vec![]; }
    if l[0].0 > 0.5 { l.insert(0, (0.0, "The beginning".into())); }
    l
}

// ---------------------------------------------------------------- the podcasts of another app (OPML)

/// The podcasts in an OPML file: name and feed.
pub fn opml(xml: &str) -> Option<Vec<(String, String)>> {
    let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    // (some apps forget to write "&amp;" in an address)
    let fixed = crate::re!(r"&(?:(amp|lt|gt|quot|apos|#\d+|#x[0-9a-fA-F]+);)?").replace_all(xml.trim_start_matches('\u{feff}').trim_start(), |c: &regex::Captures| if c.get(1).is_some() { c[0].to_string() } else { "&amp;".to_string() }).into_owned();
    let doc = roxmltree::Document::parse_with_options(&fixed, opt).ok().filter(|d| d.root_element().tag_name().name().eq_ignore_ascii_case("opml"))?;
    let mut out: Vec<(String, String)> = vec![];
    for n in doc.descendants().filter(|n| n.tag_name().name() == "outline") {
        let attr = |k: &str| n.attributes().find(|a| a.name().eq_ignore_ascii_case(k)).map(|a| a.value().trim().to_string()).filter(|v| !v.is_empty());
        let Some(url) = attr("xmlUrl").map(|u| u.replacen("feed://", "https://", 1)).filter(|u| u.starts_with("http")) else { continue };
        if !out.iter().any(|x| x.1 == url) { out.push((attr("title").or_else(|| attr("text")).unwrap_or_default(), url)); }
    }
    Some(out)
}
/// Follows them. The ones you have already stay as they are. What comes back: how many are new, known, and which didn't answer.
pub async fn add_podcasts(app: &App, list: Vec<(String, String)>) -> Value {
    use futures::StreamExt;
    let l = futures::stream::iter(list.into_iter().map(|(name, url)| { let app = app.clone(); async move {
        // (here already, but only listened to: from now on it's followed)
        if let Some(s) = app.db.sources().unwrap_or_default().into_iter().find(|s| s.url == url) { let _ = app.db.update_source(s.id, &json!({ "follow": true })); return (if s.follow { 0 } else { 1 }, name); }
        let Ok(Some((head, entries))) = jobs::podcast(&app, &url).await else { return (2, if name.is_empty() { url } else { name }) };
        let title = if head.title.is_empty() { name } else { head.title.clone() };
        let done = (|| -> anyhow::Result<()> {
            let s = app.db.upsert_source(&url, &title, "feed", &head.image)?;
            app.db.update_source(s, &json!({ "follow": true }))?;
            for (n, e) in entries.iter().enumerate() { app.db.insert_item(s, &crate::db::Entry { idx: n as i64 + 1, ..e.clone() })?; }
            app.db.touch_source(s);
            Ok(())
        })();
        (if done.is_ok() { 1 } else { 2 }, title)
    } })).buffer_unordered(4).collect::<Vec<(i32, String)>>().await;
    json!({ "new": l.iter().filter(|x| x.0 == 1).count(), "known": l.iter().filter(|x| x.0 == 0).count(), "failed": l.iter().filter(|x| x.0 == 2).map(|x| x.1.clone()).collect::<Vec<_>>() })
}
/// The podcasts you follow, for another app. None: there aren't any.
pub fn write_opml(app: &App) -> Option<String> {
    let q = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let l: Vec<String> = app.db.sources().unwrap_or_default().iter().filter(|s| s.kind == "feed" && s.url.starts_with("http") && !s.url.contains("youtube.com/"))
        .map(|s| format!("    <outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\"/>\n", q(&s.title), q(&s.url))).collect();
    (!l.is_empty()).then(|| format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head><title>Podcasts from Lumen</title></head>\n  <body>\n{}  </body>\n</opml>\n", l.concat()))
}

/// The address without yt-dlp's note at the end.
pub fn bare(url: &str) -> &str { url.split("#__youtubedl_smuggle=").next().unwrap_or(url) }
/// The episode's own number in its feed ("guid"), from that note.
fn number_of(url: &str) -> Option<String> {
    let note = crate::reader::percent_decode(&url.split_once("#__youtubedl_smuggle=")?.1.replace('+', " "));
    serde_json::from_str::<Value>(&note).ok()?["force_videoid"].as_str().filter(|g| !g.trim().is_empty()).map(String::from)
}
/// Leaves the episodes in `feed` that aren't in the library yet. An address says little: a lot of podcasts change it (another
/// advertisement, uploaded again, moved to another host), and all episodes came in twice then, with a notification for each. So it's
/// the episode's own number that counts, or else its name together with the second it came out. A known one gets its new address, and
/// keeps your place, its download, everything.
pub fn only_new(app: &App, source: i64, old: &[crate::db::Item], feed: &mut Vec<crate::db::Entry>) {
    use std::collections::HashMap;
    // (some feeds give every episode the same number: those say nothing)
    fn once<K: std::hash::Hash + Eq>(l: impl Iterator<Item = (Option<K>, i64)>) -> HashMap<K, i64> {
        let mut m: HashMap<K, Option<i64>> = HashMap::new();
        for (k, v) in l { if let Some(k) = k { m.entry(k).and_modify(|x| *x = None).or_insert(Some(v)); } }
        m.into_iter().filter_map(|(k, v)| Some((k, v?))).collect()
    }
    let dates = app.db.dates(source);
    let name = |t: &str| crate::words::bare(&crate::links::one_line(t));
    // (something from a feed with torrents that was looked up has another address now: its link is kept with the torrent)
    let links: Vec<(String, i64)> = old.iter().filter_map(|i| { let h = i.url.strip_prefix("torrent:")?.split('/').next()?; Some((format!("{TORRENT}{}", app.db.kv(&format!("magnet:{h}"))?), i.id)) }).collect();
    let by_url: HashMap<&str, i64> = old.iter().map(|i| (bare(&i.url), i.id)).chain(links.iter().map(|l| (l.0.as_str(), l.1))).collect();
    let by_number = once(old.iter().map(|i| (number_of(&i.url), i.id)));
    let by_time = once(old.iter().map(|i| (dates.get(&i.id).map(|d| (name(&i.title), *d)), i.id)));
    let numbers = once(feed.iter().enumerate().map(|(n, e)| (number_of(&e.url), n as i64)));
    let mut taken: std::collections::HashSet<i64> = feed.iter().filter_map(|e| by_url.get(bare(&e.url)).copied()).collect();
    feed.retain(|e| {
        let known = by_url.get(bare(&e.url)).copied();
        let id = known.or_else(|| {
            number_of(&e.url).filter(|g| numbers.contains_key(g)).and_then(|g| by_number.get(&g).copied())
                .or_else(|| (e.date > 0).then(|| by_time.get(&(name(&e.title), e.date)).copied()).flatten())
                .filter(|id| taken.insert(*id))
        });
        let Some(id) = id else { return true };
        // (something from a feed with torrents got its real address when it was looked up: that stays)
        if known.is_none() && !old.iter().any(|i| i.id == id && i.url.starts_with("torrent:")) { app.db.moved_to(id, &e.url); }
        // (episodes from before Lumen kept dates and notes get them now)
        if !dates.contains_key(&id) { app.db.set_about(id, e.date, &e.about); }
        false
    });
}
/// Like Python's json.dumps: anything that isn't ASCII is written as \uXXXX.
fn ascii_json(s: &str) -> String {
    let q = serde_json::to_string(s).unwrap_or_default();
    q.chars().map(|c| if c.is_ascii() { c.to_string() } else { let mut b = [0u16; 2]; c.encode_utf16(&mut b).iter().map(|u| format!("\\u{u:04x}")).collect() }).collect()
}

/// The phone woke Lumen up while it's closed: looks for new things and returns the notifications to show.
pub async fn check_closed(data: PathBuf) -> Option<String> {
    let app = crate::open_light(data).await?;
    if !app.settings().notify_closed { return None; }
    let how = How { light: true, quiet: false };
    // Android stops a check after 10 minutes. What was found until then is told; the rest comes next time.
    let _ = tokio::time::timeout(Duration::from_secs(8 * 60), async { check(&app, how, false).await; crate::manga::update_due(&app, how).await; }).await;
    take(&app)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A feed with torrents: a magnet or a .torrent file, however it's written. Pages and pictures aren't torrents.
    #[test]
    fn a_feed_with_torrents() {
        let x = r#"<rss version="2.0" xmlns:n="https://x/n" xmlns:torrent="http://xmlns.ezrss.it/0.1/"><channel><title>Things</title>
            <item><title>One - 01 (1080p)</title><link>https://x.example/download/1.torrent</link><guid isPermaLink="true">https://x.example/view/1</guid><pubDate>Mon, 21 Dec 2026 10:00:00 -0000</pubDate><n:size>1.4 GiB</n:size></item>
            <item><title>Two</title><link>https://x.example/view/2</link><enclosure url="https://x.example/get?id=2" type="application/x-bittorrent" length="5"/></item>
            <item><title>Three</title><link>https://x.example/view/3</link><torrent:magnetURI><![CDATA[magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x]]></torrent:magnetURI></item>
            <item><title>Four</title><link>https://x.example/a page</link></item></channel></rss>"#;
        let l = rss(x).unwrap().1;
        assert_eq!(l.iter().take(3).map(|e| e.url.as_str()).collect::<Vec<_>>(), ["tor:https://x.example/download/1.torrent", "tor:https://x.example/get?id=2", "tor:magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x"]);
        assert_eq!((l[0].uploader.as_str(), l[0].date > 0, l[3].url.starts_with("tor:")), ("1.4 GiB", true, false));
    }
    #[test]
    fn an_episode_that_moved_is_the_same_one() {
        let app = crate::test_app();
        let sid = app.db.upsert_source("https://pod.example/feed", "Pod", "feed", "").unwrap();
        let ep = |url: &str, guid: &str, title: &str, date: i64| crate::db::Entry { url: if guid.is_empty() { url.into() } else { format!("{url}#__youtubedl_smuggle={}", jobs::urlenc(&format!("{{\"force_videoid\": {}}}", ascii_json(guid)))) }, title: title.into(), date, audio: true, ..Default::default() };
        let items = || app.db.items(&crate::db::ItemQuery { source: Some(sid), section: Some("*".into()), limit: Some(99), ..Default::default() }).unwrap();
        for e in [ep("https://a/1.mp3?t=1", "g é 1", "One", 100), ep("https://a/2.mp3?t=1", "g2", "Two", 200), ep("https://a/3.mp3", "", "Three", 300), ep("https://a/4.mp3", "", "Three", 400)] { app.db.insert_item(sid, &e).unwrap(); }
        let ids: Vec<i64> = items().iter().map(|i| i.id).collect();
        app.db.set_progress(ids[0], 33.0, Some(100.0));
        // The same feed with other addresses, and one that's really new.
        let mut feed = vec![ep("https://b/5.mp3?t=2", "g5", "Five", 500), ep("https://b/4.mp3", "", "Three", 400), ep("https://b/3.mp3", "", "three", 300), ep("https://b/2.mp3?t=2", "g2", "Two (with a better sound)", 201), ep("https://b/1.mp3?t=2", "g é 1", "One", 100)];
        only_new(&app, sid, &items(), &mut feed);
        assert_eq!(feed.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Five"]);
        let now = items();
        assert_eq!(now.iter().map(|i| i.id).collect::<Vec<_>>(), ids);
        assert!(now.iter().all(|i| i.url.starts_with("https://b/")), "{:?}", now.iter().map(|i| &i.url).collect::<Vec<_>>());
        // A feed that gives all of them the same number: then that isn't a number.
        let mut feed: Vec<_> = (6..9).map(|n| ep(&format!("https://c/{n}.mp3"), "always the same", &format!("E{n}"), n * 100)).collect();
        only_new(&app, sid, &items(), &mut feed);
        assert_eq!(feed.len(), 3);
        for e in &feed { app.db.insert_item(sid, e).unwrap(); }
        let mut feed: Vec<_> = (6..11).map(|n| ep(&format!("https://c/{n}.mp3"), "always the same", &format!("E{n}"), n * 100)).collect();
        only_new(&app, sid, &items(), &mut feed);
        assert_eq!(feed.len(), 2);
    }
    const FEED: &str = r#"<?xml version="1.0"?><rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" version="2.0"><channel><title>T</title><itunes:author>Me</itunes:author><itunes:image href="http://h/a.jpg"/>
        <item><title>Two</title><itunes:title>x</itunes:title><guid>1-3 é"</guid><pubDate>Thu, 03 Dec 2026 08:00:00 GMT</pubDate><itunes:duration>1:06:40</itunes:duration><description>Short</description><itunes:summary>&lt;p&gt;Longer &amp;amp; better&lt;/p&gt;</itunes:summary><enclosure url="http://h/e.mp3?f=1&amp;e=3" type="audio/mpeg"/></item>
        <item><title>No file</title></item></channel></rss>"#;

    #[test]
    fn reads_podcast_feeds_like_yt_dlp() {
        let (head, v) = rss(FEED).unwrap();
        assert_eq!((head.title.as_str(), head.author.as_str(), head.image.as_str()), ("T", "Me", "http://h/a.jpg"));
        assert_eq!(v.len(), 1);
        let e = &v[0];
        assert_eq!(e.about, "Longer & better");
        // (what Python's yt-dlp makes of the same guid)
        assert_eq!(e.url, "http://h/e.mp3?f=1&e=3#__youtubedl_smuggle=%7B%22force_videoid%22%3A+%221-3+%5Cu00e9%5C%22%22%7D");
        assert_eq!((bare(&e.url), e.title.as_str(), e.duration, e.audio, e.date), ("http://h/e.mp3?f=1&e=3", "Two", Some(4000.0), true, 1796284800));
        assert!(rss("<html><body>no</body></html>").is_none());
    }

    #[test]
    fn reads_ages() {
        assert_eq!(ago_secs("Streamed 3 hours ago"), 10_800);
        assert_eq!(ago_secs("1 day ago"), 86_400);
        assert!(ago_secs("2 months ago") > 1 << 40 && ago_secs("") > 1 << 40);
    }

    #[tokio::test]
    async fn tells_once_and_only_what_you_want() {
        let dir = std::env::temp_dir().join(format!("lumen-news-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = crate::boot(dir.clone(), 0).await.unwrap().0;
        let n = |key: &'static str, kind: &'static str, title: &'static str| News { kind, key, title, text: key, open: json!({ "to": "manga", "id": 1 }) };
        assert!(add(&app, n("c1", "chapters", "Berserk"), How::default()));
        assert!(!add(&app, n("c1", "chapters", "Berserk"), How::default()), "the same thing again");
        add(&app, n("c2", "chapters", "Berserk"), How::default());
        add(&app, n("c3", "chapters", "Naruto"), How::default());
        add(&app, n("e1", "shows", "Dark"), How::default());
        add(&app, n("q1", "shows", "Dark"), How { quiet: true, light: false });
        let mut s = app.settings();
        s.notify_shows = false;
        *app.settings.write() = s;
        let g: Value = serde_json::from_str(&take(&app).unwrap()).unwrap();
        assert_eq!(g.as_array().unwrap().len(), 1, "episodes are switched off");
        assert_eq!(g[0]["title"], "3 new chapters");
        assert_eq!(g[0]["items"][0]["text"], "2 new chapters");
        assert_eq!(g[0]["items"][1]["text"], "c3");
        assert!(take(&app).is_none(), "told once");
        assert_eq!((list(&app, 50).len(), unseen(&app)), (5, 4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chapters_in_the_notes() {
        let t = "In this one: 25 stories & a song.\n\n• 00:30 The start\n• 12:10 – Halfway\n(1:02:03) The end\nWe met at 10:30 in the evening, and what happened then is a very long story that nobody in the whole wide world would ever call a chapter, whatever the clock said to them.";
        assert_eq!(times(t, 0.0), vec![(0.0, "The beginning".into()), (30.0, "The start".into()), (730.0, "Halfway".into()), (3723.0, "The end".into())]);
        assert_eq!(times("Intro 0:00\nThe guest - 4:20\nGoodbye [58:01]", 0.0), vec![(0.0, "Intro".into()), (260.0, "The guest".into()), (3481.0, "Goodbye".into())]);
        assert_eq!(times("0:00 a\n5:00 b\n9:00 c", 400.0).len(), 2, "past its end isn't in it");
        assert!(times("Only 12:30 here", 0.0).is_empty());
        assert!(times("No times at all.\nNone.", 0.0).is_empty());
    }
    #[test]
    fn podcasts_of_another_app() {
        let x = "\u{feff}<?xml version=\"1.0\"?><opml version=\"1.0\"><head/><body><outline text=\"All\"><outline type=\"rss\" text=\"Small &amp; Machines\" xmlUrl=\"https://a.example/feed?x=1&y=2\"/><outline text=\"B\" xmlurl=\"feed://b.example/rss\"/><outline text=\"twice\" xmlUrl=\"https://a.example/feed?x=1&amp;y=2\"/><outline text=\"no feed\"/></outline></body></opml>";
        assert_eq!(opml(x).unwrap(), vec![("Small & Machines".to_string(), "https://a.example/feed?x=1&y=2".to_string()), ("B".into(), "https://b.example/rss".into())]);
        assert!(opml("<rss/>").is_none() && opml("not xml").is_none());
        let app = crate::test_app();
        assert!(write_opml(&app).is_none());
        app.db.upsert_source("https://a.example/feed?x=1&y=2", "Small & \"Machines\"", "feed", "").unwrap();
        assert_eq!(opml(&write_opml(&app).unwrap()).unwrap(), vec![("Small & \"Machines\"".to_string(), "https://a.example/feed?x=1&y=2".to_string())]);
    }

    /// Episode 5 took the place of the notification about episode 4, which nobody had seen yet.
    #[test]
    fn a_second_one_doesnt_hide_the_first() {
        let app = crate::test_app();
        init(&app);
        app.settings.write().notify_shows = true;
        let one = |k: &str, t: &str, x: &str| add(&app, News { kind: "shows", key: k, title: t, text: x, open: json!({ "to": "show" }) }, How::default());
        let said = || take(&app).map(|t| serde_json::from_str::<Value>(&t).unwrap()[0]["items"].as_array().unwrap().iter().map(|i| format!("{}: {}", i["title"].as_str().unwrap(), i["text"].as_str().unwrap())).collect::<Vec<_>>());
        one("a4", "Lamp", "E4"); one("b1", "Quay", "E1");
        assert_eq!(said().unwrap(), ["Lamp: E4", "Quay: E1"]);
        assert_eq!(said(), None);
        one("a5", "Lamp", "E5");
        assert_eq!(said().unwrap(), ["Lamp: 2 new episodes"]);
        mark_seen(&app);
        one("a6", "Lamp", "E6");
        assert_eq!(said().unwrap(), ["Lamp: E6"]);
    }

    /// The phone's clock was a year ahead for a day, and Lumen looked for new things then.
    #[test]
    fn the_clock_was_wrong() {
        let app = crate::test_app();
        let src = app.db.upsert_source("https://x/feed", "Talk", "feed", "").unwrap();
        app.db.touch_source_at(src, now() + 300 * 86_400);
        assert!(crate::clock::ago(app.db.source(src).unwrap().last_checked) > 86_400 * 1000);
        let (id, _) = app.db.insert_item(src, &crate::db::Entry { url: "https://x/1.mp3".into(), title: "One".into(), ..Default::default() }).unwrap();
        app.db.conn().execute("UPDATE items SET last_played=?1", params![now() + 300 * 86_400]).unwrap();
        app.db.no_future();
        assert_eq!((app.db.source(src).unwrap().last_checked, app.db.item(id).unwrap().last_played <= now()), (0, true));
        assert_eq!((crate::clock::ago(now()), crate::clock::ago(now() - 50)), (0, 50));
    }
}

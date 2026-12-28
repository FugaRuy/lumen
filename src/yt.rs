//! YouTube and YouTube Music, straight from Rust (YouTube's own "InnerTube" API) — no yt-dlp.
//! Downloads use the same links (fetch.rs); yt-dlp only does what that can't.
//!
//! - Feeds: home (personal when you've signed in with your cookies), subscriptions, search,
//!   channels, playlists, the watch page (details + related videos), shorts.
//! - Streams: a direct video + audio link for the player in one request (a few hundred ms).
//!   Nothing from YouTube's ad system is ever requested, so there are no ads.
//! - SponsorBlock: segments to skip (sponsors, self-promotion, intros…), looked up privately
//!   (only the first 4 characters of a hash of the video id are sent).
//! - YouTube Music: home shelves, albums / playlists, and radio ("up next") for any song.

use crate::again::Again;
use crate::{ytaccount, ytjs, ytjs::Edition, App};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use parking_lot::Mutex;
use crate::clock::Since;
use std::time::{Duration, Instant};

const WEB_VERSION: &str = "2.20251212.01.00";
const REMIX_VERSION: &str = "1.20251208.03.00";
pub(crate) const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// A kind of client to ask for a video as, best first. `js`: its links have a puzzle only YouTube's player script can
/// solve (ytjs.rs), with that edition of the script. `account`: asked as the account you signed in with.
struct PlayerClient { name: &'static str, shown: &'static str, id: &'static str, version: &'static str, ua: &'static str, extra: fn() -> Value, js: Option<Edition>, account: bool }
const PLAYER_CLIENTS: &[PlayerClient] = &[
    PlayerClient {
        name: "TVHTML5", shown: "your account", id: "7", version: "5.20260707", js: Some(Edition::Tcl), account: true,
        ua: "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version",
        extra: || json!({}),
    },
    PlayerClient {
        name: "VISIONOS", shown: "headset", id: "101", version: "1.02", js: None, account: false,
        ua: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
        extra: || json!({ "deviceMake": "Apple", "deviceModel": "RealityDevice17,1", "osName": "visionOS", "osVersion": "26.5.23O471" }),
    },
    PlayerClient {
        name: "TVHTML5", shown: "TV", id: "7", version: "5.20260707", js: Some(Edition::Tv), account: false,
        ua: "Mozilla/5.0 (SMART-TV; Linux; Tizen 2.4.0) AppleWebKit/538.1 (KHTML, like Gecko) Version/2.4.0 TV Safari/538.1",
        extra: || json!({ "deviceMake": "Samsung", "deviceModel": "UKS9800", "osName": "Tizen", "osVersion": "2.4.0" }),
    },
    // Its separate picture and sound links are often refused, but the small file with both in it (360p) isn't.
    PlayerClient {
        name: "ANDROID", shown: "Android", id: "3", version: "21.26.364", js: None, account: false,
        ua: "com.google.android.youtube/21.26.364 (Linux; U; Android 11) gzip",
        extra: || json!({ "androidSdkVersion": 30, "osName": "Android", "osVersion": "11" }),
    },
    PlayerClient {
        name: "IOS", shown: "iPhone", id: "5", version: "21.26.4", js: None, account: false,
        ua: "com.google.ios.youtube/21.26.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
        extra: || json!({ "deviceMake": "Apple", "deviceModel": "iPhone16,2", "osName": "iPhone", "osVersion": "18.3.2.22D82" }),
    },
];

/// Resolved streams are kept for a while, so going back to a video is instant.
static STREAMS: Mutex<Vec<(String, bool, Since, Value)>> = Mutex::new(Vec::new());
static SPONSOR: Mutex<Vec<(String, Since, Value)>> = Mutex::new(Vec::new());

// ------------------------------------------------------------------ requests

/// YouTube itself, or a pretend one for tests (LUMEN_YT_API).
pub(crate) fn api_base(real: &str) -> String { std::env::var("LUMEN_YT_API").unwrap_or_else(|_| real.into()) }

fn context(client: &str, version: &str, extra: Value) -> Value {
    let mut c = json!({ "clientName": client, "clientVersion": version, "hl": "en", "gl": "US", "utcOffsetMinutes": 0 });
    if let (Some(o), Some(e)) = (c.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
    json!({ "client": c })
}

/// YouTube gives everyone who comes by an id (a browser keeps it as a cookie). Without it every question seems to come
/// from someone new, and YouTube takes that for a robot much sooner. Kept on this device, sent to YouTube only.
fn known_visitor(app: &App) -> Option<String> {
    let v = app.db.kv("yt_visitor")?;
    let (made, id) = v.split_once(' ')?;
    (now_secs().saturating_sub(made.parse().ok()?) < 150 * 86400 && !id.is_empty()).then(|| id.to_string())
}

fn now_secs() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

fn keep_visitor(app: &App, answer: &Value) {
    if known_visitor(app).is_some() { return; }
    if let Some(id) = answer["responseContext"]["visitorData"].as_str().filter(|i| !i.is_empty()) { app.db.set_kv("yt_visitor", &format!("{} {id}", now_secs())); }
}

/// The same, and asks YouTube for one the first time.
async fn visitor(app: &App) -> Option<String> {
    static ONE: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
    if let Some(v) = known_visitor(app) { return Some(v); }
    let mut last = ONE.lock().await;
    if let Some(v) = known_visitor(app) { return Some(v); }
    if last.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) { return None; }
    *last = Some(Instant::now());
    let _ = tokio::time::timeout(Duration::from_secs(4), call(app, false, "visitor_id", json!({}))).await;
    known_visitor(app)
}

/// Who's asking: the account you signed in with (for YouTube, or for YouTube Music), as headers, and its id here.
/// On a PC that can also be a cookies file (Settings → YouTube sign-in). Only sent to YouTube.
fn signed_in(app: &App, music: bool, origin: &str) -> Option<(Vec<(&'static str, String)>, Option<String>)> {
    if let Some(a) = ytaccount::current(app, music) { return Some((a.headers(origin), Some(a.id))); }
    let s = app.settings();
    if s.yt_cookies != "file" || s.yt_cookies_file.is_empty() { return None; }
    let txt = std::fs::read_to_string(&s.yt_cookies_file).ok()?;
    let mut jar = vec![];
    let mut sapisid = String::new();
    for line in txt.lines() {
        let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        if line.starts_with('#') || line.trim().is_empty() { continue; }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 || !f[0].contains("youtube.com") { continue; }
        if f[5] == "SAPISID" || (f[5] == "__Secure-3PAPISID" && sapisid.is_empty()) { sapisid = f[6].to_string(); }
        jar.push(format!("{}={}", f[5], f[6]));
    }
    if jar.is_empty() || sapisid.is_empty() { return None; }
    Some((vec![("Cookie", jar.join("; ")), ("Authorization", sid_hash("SAPISIDHASH", &sapisid, origin)), ("X-Origin", origin.to_string()), ("X-Goog-AuthUser", "0".into())], None))
}
pub fn has_account(app: &App, music: bool) -> bool { signed_in(app, music, "https://www.youtube.com").is_some() }

pub(crate) fn sid_hash(scheme: &str, id: &str, origin: &str) -> String {
    use sha1::{Digest, Sha1};
    let ts = now_secs();
    let h = Sha1::digest(format!("{ts} {id} {origin}").as_bytes());
    format!("{scheme} {ts}_{}", h.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// After signing in or out: what was refused or looked up before says nothing any more.
pub fn other_account() {
    *RESTING.lock() = [None; PLAYER_CLIENTS.len()];
    STREAMS.lock().clear();
}

/// Someone's about to look for something to play: gets the player script ready (the first time per version, that takes a
/// few seconds). Costs nothing when it's there.
pub fn warm(app: &App, music: bool) { ytjs::prepare(app, if has_account(app, music) { Edition::Tcl } else { Edition::Tv }); }

/// The name, handle and picture of an account that just signed in.
pub(crate) async fn who(app: &App, a: &ytaccount::Account) -> Result<Value> {
    let origin = "https://www.youtube.com";
    let mut r = app.http.post(format!("{}/youtubei/v1/account/account_menu?prettyPrint=false", api_base(origin)))
        .header("User-Agent", UA).header("Origin", origin).header("X-Youtube-Client-Name", "1").header("X-Youtube-Client-Version", WEB_VERSION)
        .timeout(Duration::from_secs(15)).json(&json!({ "context": context("WEB", WEB_VERSION, json!({})), "deviceTheme": "DEVICE_THEME_SELECTED", "userInterfaceTheme": "USER_INTERFACE_THEME_DARK" }));
    for (k, v) in a.headers(origin) { r = r.header(k, v); }
    let v: Value = r.again().await?.json().await?;
    let h = find(&v, "activeAccountHeaderRenderer").ok_or_else(|| anyhow!("YouTube didn't say who that is"))?;
    let detail = [txt(&h["channelHandle"]), txt(&h["email"])].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
    Ok(json!({ "name": txt(&h["accountName"]), "detail": detail, "photo": best_thumb(&h["accountPhoto"]) }))
}

/// POST to InnerTube. `music` = music.youtube.com (WEB_REMIX), else www.youtube.com (WEB).
pub(crate) async fn call(app: &App, music: bool, endpoint: &str, body: Value) -> Result<Value> { call_q(app, music, endpoint, "", body).await }

/// The same, with extra query parameters (YouTube Music's next pages use "ctoken").
async fn call_q(app: &App, music: bool, endpoint: &str, query: &str, mut body: Value) -> Result<Value> {
    let (host, client, ver, cid) = if music { ("music.youtube.com", "WEB_REMIX", REMIX_VERSION, "67") } else { ("www.youtube.com", "WEB", WEB_VERSION, "1") };
    body["context"] = context(client, ver, json!({}));
    let origin = format!("https://{host}");
    let (asked, mut twice) = (body.clone(), false);
    loop {
    let mut body = asked.clone();
    let r = app.http.post(format!("{}/youtubei/v1/{endpoint}?prettyPrint=false{query}", api_base(&origin)))
        .header("User-Agent", UA)
        .header("Origin", &origin)
        .header("X-Youtube-Client-Name", cid)
        .header("X-Youtube-Client-Version", ver)
        .timeout(Duration::from_secs(15));
    let signed_in = signed_in(app, music, &origin);
    let known = known_visitor(app).filter(|_| signed_in.is_none());
    if let Some(id) = &known { body["context"]["client"]["visitorData"] = json!(id); }
    let mut r = r.json(&body);
    if let Some(id) = known { r = r.header("X-Goog-Visitor-Id", id); }
    let mut account = None;
    if let Some((headers, id)) = signed_in { for (k, v) in headers { r = r.header(k, v); } account = id; }
    let resp = r.again().await.context("Couldn't reach YouTube")?;
    let status = resp.status();
    if !status.is_success() { bail!("YouTube doesn't work right now ({}). Try again in a few minutes", status.as_u16()); }
    if let Some(id) = &account { ytaccount::keep(app, id, resp.headers()); }
    let v: Value = resp.json().await.context("YouTube sent something unexpected")?;
    match &account {
        // (once can be a hiccup, while it renews its cookies: only when it says so twice)
        Some(_) if v["responseContext"]["mainAppWebResponseContext"]["loggedOut"] == true && !twice => { twice = true; tokio::time::sleep(Duration::from_millis(700)).await; continue; }
        Some(id) if v["responseContext"]["mainAppWebResponseContext"]["loggedOut"] == true => ytaccount::ended(app, id),
        Some(_) => {}
        None => keep_visitor(app, &v),
    }
    return Ok(v);
    }
}

// ------------------------------------------------------------------ reading YouTube's answers

/// Text from {simpleText} / {runs:[{text}]} / {content}.
pub fn txt(v: &Value) -> String {
    if let Some(s) = v.as_str() { return s.to_string(); }
    if let Some(s) = v["simpleText"].as_str() { return s.to_string(); }
    if let Some(s) = v["content"].as_str() { return s.to_string(); }
    if let Some(r) = v["runs"].as_array() { return r.iter().filter_map(|x| x["text"].as_str()).collect(); }
    String::new()
}

fn best_thumb(v: &Value) -> String {
    let list = v["thumbnails"].as_array().or_else(|| v["sources"].as_array());
    let mut url = list.and_then(|l| l.iter().max_by_key(|t| t["width"].as_u64().unwrap_or(0)).and_then(|t| t["url"].as_str())).unwrap_or("").to_string();
    if url.starts_with("//") { url = format!("https:{url}"); }
    url
}

/// First value under `key` anywhere inside `v`.
pub(crate) fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => { if let Some(x) = m.get(key) { return Some(x); } m.values().find_map(|x| find(x, key)) }
        Value::Array(a) => a.iter().find_map(|x| find(x, key)),
        _ => None,
    }
}
pub(crate) fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => { for (k, x) in m { if k == key { out.push(x); } else { find_all(x, key, out); } } }
        Value::Array(a) => { for x in a { find_all(x, key, out); } }
        _ => {}
    }
}

fn channel_of(runs_holder: &Value) -> (String, String) {
    let name = txt(runs_holder);
    let id = runs_holder["runs"][0]["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().unwrap_or("").to_string();
    (name, id)
}

fn vid_thumb(id: &str, from: String) -> String {
    if cfg!(not(target_os = "android")) && std::env::var("LUMEN_YT_API").is_ok() && !from.is_empty() { return from; } // (a pretend YouTube has its own pictures)
    if from.is_empty() || from.contains("/vi/") && !from.contains("hq720") && !from.contains("maxres") && !from.contains("sddefault") { format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg") } else { from }
}

fn parse_video(r: &Value, kind: &str) -> Option<Value> {
    let id = r["videoId"].as_str()?.to_string();
    let title = { let t = txt(&r["title"]); if t.is_empty() { txt(&r["headline"]) } else { t } };
    let by = if r["longBylineText"].is_object() { &r["longBylineText"] } else if r["ownerText"].is_object() { &r["ownerText"] } else { &r["shortBylineText"] };
    let (channel, channel_id) = channel_of(by);
    let mut duration = txt(&r["lengthText"]);
    if duration.is_empty() {
        let mut o = vec![]; find_all(&r["thumbnailOverlays"], "thumbnailOverlayTimeStatusRenderer", &mut o);
        duration = o.first().map(|x| txt(&x["text"])).unwrap_or_default();
    }
    let views = { let v = txt(&r["shortViewCountText"]); if v.is_empty() { txt(&r["viewCountText"]) } else { v } };
    let live = r["badges"].to_string().contains("LIVE") || views.contains("watching") || duration.eq_ignore_ascii_case("live");
    Some(json!({
        "kind": if live { "live" } else { kind }, "id": id, "title": title, "channel": channel, "channel_id": channel_id,
        "thumb": vid_thumb(&id, best_thumb(&r["thumbnail"])), "duration": duration, "views": views,
        "published": txt(&r["publishedTimeText"]), "avatar": best_thumb(&r["channelThumbnailSupportedRenderers"]["channelThumbnailWithLinkRenderer"]["thumbnail"]),
    }))
}

fn parse_lockup(r: &Value) -> Option<Value> {
    let id = r["contentId"].as_str()?.to_string();
    let ctype = r["contentType"].as_str().unwrap_or("");
    let meta = &r["metadata"]["lockupMetadataViewModel"];
    let title = txt(&meta["title"]);
    let mut parts: Vec<Vec<String>> = vec![];
    for row in meta["metadata"]["contentMetadataViewModel"]["metadataRows"].as_array().into_iter().flatten() {
        parts.push(row["metadataParts"].as_array().into_iter().flatten().map(|p| txt(&p["text"])).filter(|s| !s.is_empty()).collect());
    }
    let channel = parts.first().and_then(|r| r.first()).cloned().unwrap_or_default();
    let second: Vec<String> = parts.get(1).cloned().unwrap_or_default();
    let channel_id = find(&meta["metadata"], "browseId").and_then(|b| b.as_str()).filter(|b| b.starts_with("UC")).unwrap_or("").to_string();
    let thumb = best_thumb(find(&r["contentImage"], "image").unwrap_or(&Value::Null));
    let mut badges = vec![]; find_all(&r["contentImage"], "thumbnailBadgeViewModel", &mut badges);
    let badge = badges.first().map(|b| txt(&b["text"])).unwrap_or_default();
    let avatar = find(&meta["image"], "sources").map(|s| best_thumb(&json!({ "sources": s }))).unwrap_or_default();
    if ctype.contains("PLAYLIST") || ctype.contains("ALBUM") || ctype.contains("PODCAST") {
        return Some(json!({ "kind": "playlist", "id": id, "title": title, "channel": channel, "channel_id": channel_id, "thumb": thumb, "count": badge }));
    }
    if !ctype.contains("VIDEO") && !ctype.is_empty() { return None; }
    let views = second.iter().find(|s| s.contains("view") || s.contains("watching")).cloned().unwrap_or_default();
    let published = second.iter().find(|s| s.contains("ago") || s.contains("Streamed") || s.contains("Premiere")).cloned().unwrap_or_default();
    let live = badge.eq_ignore_ascii_case("live") || views.contains("watching");
    Some(json!({
        "kind": if live { "live" } else { "video" }, "id": id.clone(), "title": title, "channel": channel, "channel_id": channel_id,
        "thumb": vid_thumb(&id, thumb), "duration": if live { String::new() } else { badge }, "views": views, "published": published, "avatar": avatar,
    }))
}

fn parse_short(r: &Value) -> Option<Value> {
    let id = find(&r["onTap"], "videoId").and_then(|v| v.as_str()).or(r["videoId"].as_str())?.to_string();
    let title = { let t = txt(&r["overlayMetadata"]["primaryText"]); if t.is_empty() { txt(&r["headline"]) } else { t } };
    let views = { let t = txt(&r["overlayMetadata"]["secondaryText"]); if t.is_empty() { txt(&r["viewCountText"]) } else { t } };
    Some(json!({ "kind": "short", "id": id.clone(), "title": title, "views": views, "thumb": format!("https://i.ytimg.com/vi/{id}/oar2.jpg"), "channel": "", "channel_id": "", "duration": "", "published": "" }))
}

/// Every video / short / channel / playlist in an answer, in order, without repeats.
pub fn items(v: &Value) -> Vec<Value> {
    fn walk(v: &Value, out: &mut Vec<Value>, seen: &mut HashSet<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    let got = match k.as_str() {
                        "videoRenderer" | "gridVideoRenderer" | "compactVideoRenderer" | "videoWithContextRenderer" => parse_video(x, "video"),
                        "playlistVideoRenderer" | "playlistPanelVideoRenderer" => parse_video(x, "video"),
                        "lockupViewModel" => parse_lockup(x),
                        "reelItemRenderer" | "shortsLockupViewModel" => parse_short(x),
                        "channelRenderer" | "gridChannelRenderer" => x["channelId"].as_str().map(|id| {
                            let vc = txt(&x["videoCountText"]);
                            let subs = if vc.contains("subscriber") { vc } else { txt(&x["subscriberCountText"]) };
                            json!({ "kind": "channel", "id": id, "title": txt(&x["title"]), "thumb": best_thumb(&x["thumbnail"]), "subs": subs })
                        }),
                        "playlistRenderer" | "gridPlaylistRenderer" => x["playlistId"].as_str().map(|id| {
                            let t0 = best_thumb(&x["thumbnails"][0]);
                            let thumb = if t0.is_empty() { best_thumb(&x["thumbnail"]) } else { t0 };
                            let c = txt(&x["videoCountText"]);
                            let count = if c.is_empty() { x["videoCount"].as_str().map(|n| format!("{n} videos")).unwrap_or_default() } else { c };
                            json!({ "kind": "playlist", "id": id, "title": txt(&x["title"]), "channel": txt(&x["shortBylineText"]), "thumb": thumb, "count": count })
                        }),
                        // ads are never shown: skip anything promoted
                        "adSlotRenderer" | "promotedSparklesWebRenderer" | "displayAdRenderer" | "promotedVideoRenderer" | "searchPyvRenderer" | "inFeedAdLayoutRenderer" => { continue; }
                        _ => { walk(x, out, seen); continue; }
                    };
                    if let Some(it) = got {
                        let key = format!("{}:{}", it["kind"].as_str().unwrap_or(""), it["id"].as_str().unwrap_or(""));
                        if seen.insert(key) { out.push(it); }
                    }
                }
            }
            Value::Array(a) => for x in a { walk(x, out, seen); },
            _ => {}
        }
    }
    let mut out = vec![];
    walk(v, &mut out, &mut HashSet::new());
    out
}

/// The token for the next page, if there is one.
fn next_token(v: &Value) -> Option<String> {
    let mut all = vec![];
    find_all(v, "continuationCommand", &mut all);
    all.last().and_then(|c| c["token"].as_str()).map(String::from)
        .or_else(|| find(v, "nextContinuationData").and_then(|c| c["continuation"].as_str()).map(String::from))
}

fn page(v: &Value) -> Value {
    json!({ "items": items(v), "next": next_token(v) })
}

// ------------------------------------------------------------------ YouTube

/// What kind of result, in which order, how recent and how long, the way YouTube writes it down.
fn search_params(kind: &str, sort: &str, date: &str, long: &str) -> String {
    use base64::Engine;
    let one = |f: u8, v: u8| if v > 0 { vec![f << 3, v] } else { vec![] };
    let inner: Vec<u8> = [
        one(1, match date { "today" => 2, "week" => 3, "month" => 4, "year" => 5, _ => 0 }),
        one(2, match kind { "videos" => 1, "channels" => 2, "playlists" => 3, "shorts" => 9, _ => 0 }),
        one(3, match long { "short" => 1, "long" => 2, "middle" => 3, _ => 0 }),
    ].concat();
    let mut out = one(1, match sort { "new" => 2, "views" => 3, _ => 0 });
    if !inner.is_empty() { out.extend([0x12, inner.len() as u8]); out.extend(inner); }
    base64::engine::general_purpose::STANDARD.encode(out)
}

/// `how`: (order, how recent, how long).
pub async fn search(app: &App, q: &str, filter: &str, how: (&str, &str, &str), cont: Option<&str>) -> Result<Value> {
    let body = match cont {
        Some(c) => json!({ "continuation": c }),
        None => {
            // Recent or long is about videos.
            let kind = if filter.is_empty() && (!how.1.is_empty() || !how.2.is_empty()) { "videos" } else { filter };
            let params = if matches!(kind, "" | "videos" | "shorts") { search_params(kind, how.0, how.1, how.2) } else { search_params(kind, "", "", "") };
            if params.is_empty() { json!({ "query": q }) } else { json!({ "query": q, "params": params }) }
        }
    };
    Ok(page(&call(app, false, "search", body).await?))
}

pub async fn suggestions(app: &App, q: &str) -> Result<Vec<String>> {
    let url = format!("https://suggestqueries-clients6.youtube.com/complete/search?client=youtube&ds=yt&hl=en&q={}", crate::jobs::urlenc(q));
    let t = app.http.get(url).header("User-Agent", UA).timeout(Duration::from_secs(5)).again().await?.text().await?;
    // window.google.ac.h(["q",[["a",0,[]],…],…])
    let start = t.find('[').ok_or_else(|| anyhow!("no suggestions"))?;
    let end = t.rfind(']').ok_or_else(|| anyhow!("no suggestions"))?;
    let v: Value = serde_json::from_str(t.get(start..=end).unwrap_or(""))?;
    Ok(v[1].as_array().into_iter().flatten().filter_map(|x| x[0].as_str().map(String::from)).take(8).collect())
}

/// Home: your own feed when signed in; otherwise built from your subscriptions and what you watched.
/// The first videos of the last home page, to show at once while the new one loads (YouTube takes a second or more).
/// Only for who it was made for, and not when it's days old.
pub fn kept_home(app: &App) -> Vec<Value> {
    let k: Value = app.db.kv("yt_home").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    if k["who"] != json!(crate::ytaccount::current(app, false).map(|a| a.id).unwrap_or_default()) || crate::clock::ago(k["at"].as_i64().unwrap_or(0)) > 3 * 86_400 { return vec![]; }
    k["items"].as_array().cloned().unwrap_or_default()
}
pub async fn home(app: &App, cont: Option<&str>) -> Result<Value> {
    let r = home_page(app, cont).await?;
    if let Some(l) = r["items"].as_array().filter(|l| cont.is_none() && !l.is_empty()) {
        let who = crate::ytaccount::current(app, false).map(|a| a.id).unwrap_or_default();
        app.db.set_kv("yt_home", &json!({ "at": crate::db::now(), "who": who, "items": l.iter().take(12).collect::<Vec<_>>() }).to_string());
    }
    Ok(r)
}
async fn home_page(app: &App, cont: Option<&str>) -> Result<Value> {
    if let Some(c) = cont {
        if let Some(rest) = c.strip_prefix("lumen-related:") {
            return related_mix(app, rest.parse().unwrap_or(0)).await;
        }
        return Ok(page(&call(app, false, "browse", json!({ "continuation": c })).await?));
    }
    if has_account(app, false) {
        if let Ok(v) = call(app, false, "browse", json!({ "browseId": "FEwhat_to_watch" })).await {
            let p = page(&v);
            if p["items"].as_array().is_some_and(|a| a.len() > 3) { return Ok(p); }
        }
    }
    related_mix(app, 0).await
}

/// Signed out: related videos of what you watched recently + new uploads from subscriptions,
/// mixed. `round` pages through older history.
async fn related_mix(app: &App, round: usize) -> Result<Value> {
    let seeds: Vec<String> = history_ids(app, 40).into_iter().skip(round * 3).take(3).collect();
    let mut lists: Vec<Vec<Value>> = vec![];
    let futs = seeds.iter().map(|id| watch_next(app, id));
    for r in futures::future::join_all(futs).await.into_iter().flatten() {
        lists.push(r["related"].as_array().cloned().unwrap_or_default().into_iter().filter(|x| x["kind"] == "video").collect());
    }
    if round == 0 {
        if let Ok(s) = subscriptions(app).await { lists.insert(0, s["items"].as_array().cloned().unwrap_or_default().into_iter().take(12).collect()); }
    }
    if lists.iter().all(|l| l.is_empty()) && round == 0 {
        // nothing watched yet: popular music, gaming, news and so on
        let qs = ["trending today", "new music videos", "gaming highlights", "documentary", "podcast clips"];
        let found = futures::future::join_all(qs.iter().map(|q| search(app, q, "videos", Default::default(), None))).await;
        // (YouTube is gone, which is something else than having nothing for you)
        if found.iter().all(|r| r.is_err()) { if let Some(Err(e)) = found.into_iter().next() { return Err(e); } return Ok(json!({ "items": [] })); }
        for r in found.into_iter().flatten() {
            lists.push(r["items"].as_array().cloned().unwrap_or_default().into_iter().take(8).collect());
        }
    }
    // interleave, no repeats, nothing already watched
    let watched: HashSet<String> = history_ids(app, 300).into_iter().collect();
    let mut seen = HashSet::new();
    let mut out = vec![];
    let longest = lists.iter().map(|l| l.len()).max().unwrap_or(0);
    for i in 0..longest {
        for l in &lists {
            if let Some(x) = l.get(i) {
                let id = x["id"].as_str().unwrap_or("").to_string();
                if !watched.contains(&id) && seen.insert(id) { out.push(x.clone()); }
            }
        }
    }
    let more = history_ids(app, 40).len() > (round + 1) * 3;
    Ok(json!({ "items": out, "next": if more { Some(format!("lumen-related:{}", round + 1)) } else { None } }))
}

/// Channels you subscribed to in Lumen (and on YouTube, when signed in): newest videos first.
pub async fn subscriptions(app: &App) -> Result<Value> {
    if has_account(app, false) {
        if let Ok(v) = call(app, false, "browse", json!({ "browseId": "FEsubscriptions" })).await {
            let p = page(&v);
            if p["items"].as_array().is_some_and(|a| !a.is_empty()) { return Ok(p); }
        }
    }
    let subs = subs_list(app);
    let futs = subs.iter().map(|s| channel_feed(app, s["id"].as_str().unwrap_or("")));
    let mut got = futures::future::join_all(futs).await;
    // (none of them answered: that's not "nothing new")
    if !got.is_empty() && got.iter().all(|r| r.is_err()) { return Err(got.swap_remove(0).unwrap_err()); }
    let mut all: Vec<Value> = got.into_iter().flatten().flatten().collect();
    all.sort_by(|a, b| b["ts"].as_i64().cmp(&a["ts"].as_i64()));
    Ok(json!({ "items": all.into_iter().take(150).collect::<Vec<_>>(), "next": null }))
}

/// The newest videos of the signed-in account's own subscriptions (None = not signed in).
pub async fn account_subscriptions(app: &App) -> Option<Vec<Value>> {
    if !has_account(app, false) { return None; }
    page(&call(app, false, "browse", json!({ "browseId": "FEsubscriptions" })).await.ok()?)["items"].as_array().cloned()
}

/// A channel's latest uploads from its public feed (one small request; no yt-dlp).
pub async fn channel_feed(app: &App, channel_id: &str) -> Result<Vec<Value>> {
    feed(app, &format!("channel_id={channel_id}")).await
}
pub async fn playlist_feed(app: &App, playlist_id: &str) -> Result<Vec<Value>> {
    feed(app, &format!("playlist_id={playlist_id}")).await
}
async fn feed(app: &App, q: &str) -> Result<Vec<Value>> {
    let xml = app.http.get(format!("{}?{q}", std::env::var("LUMEN_YT_FEED").unwrap_or_else(|_| "https://www.youtube.com/feeds/videos.xml".into()))).header("User-Agent", UA).timeout(Duration::from_secs(10)).again().await?.error_for_status()?.text().await?;
    let doc = roxmltree::Document::parse(&xml)?;
    let mut out = vec![];
    let author = doc.descendants().find(|n| n.tag_name().name() == "author").and_then(|a| a.children().find(|c| c.tag_name().name() == "name")).and_then(|n| n.text()).unwrap_or("").to_string();
    for e in doc.descendants().filter(|n| n.tag_name().name() == "entry") {
        let child = |name: &str| e.descendants().find(|c| c.tag_name().name() == name);
        let Some(id) = child("videoId").and_then(|n| n.text()) else { continue };
        let title = child("title").and_then(|n| n.text()).unwrap_or("").to_string();
        let published = child("published").and_then(|n| n.text()).unwrap_or("");
        let ts = crate::clock::read(published).unwrap_or(0);
        let views = child("statistics").and_then(|n| n.attribute("views")).and_then(|v| v.parse::<u64>().ok()).map(crate::measure::count).map(|v| format!("{v} views")).unwrap_or_default();
        let channel_id = child("channelId").and_then(|n| n.text()).unwrap_or("").to_string();
        let is_short = child("link").and_then(|n| n.attribute("href")).is_some_and(|h| h.contains("/shorts/"));
        out.push(json!({
            "kind": if is_short { "short" } else { "video" }, "id": id, "title": title, "channel": author, "channel_id": channel_id,
            "thumb": format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"), "duration": "", "views": views, "published": ago(ts), "ts": ts,
        }));
    }
    Ok(out)
}

fn ago(ts: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let s = (now - ts).max(0);
    let (n, u) = if s < 3600 { (s / 60, "minute") } else if s < 86400 { (s / 3600, "hour") } else if s < 86400 * 30 { (s / 86400, "day") } else if s < 86400 * 365 { (s / (86400 * 30), "month") } else { (s / (86400 * 365), "year") };
    let n = n.max(1);
    format!("{n} {u}{} ago", if n == 1 { "" } else { "s" })
}

/// The watch page: details, channel, description, related videos.
pub async fn watch_next(app: &App, id: &str) -> Result<Value> {
    let v = call(app, false, "next", json!({ "videoId": id })).await?;
    let p = find(&v, "videoPrimaryInfoRenderer").cloned().unwrap_or(Value::Null);
    let s = find(&v, "videoSecondaryInfoRenderer").cloned().unwrap_or(Value::Null);
    let owner = &s["owner"]["videoOwnerRenderer"];
    let (channel, channel_id) = channel_of(&owner["title"]);
    let desc = { let d = txt(&s["attributedDescription"]); if d.is_empty() { txt(&s["description"]) } else { d } };
    let views = txt(&p["viewCount"]["videoViewCountRenderer"]["shortViewCount"]);
    let views = if views.is_empty() { txt(&p["viewCount"]["videoViewCountRenderer"]["viewCount"]) } else { views };
    let likes = find(&p["videoActions"], "likeCountWithLikeText").map(|x| txt(&x["title"])).or_else(|| find(&p["videoActions"], "likeCount").and_then(|x| x.as_str()).map(String::from)).unwrap_or_default();
    let secondary = find(&v, "secondaryResults").cloned().unwrap_or(Value::Null);
    let mut related: Vec<Value> = items(&secondary).into_iter().filter(|x| x["id"] != id).collect();
    if related.is_empty() { related = items(&v).into_iter().filter(|x| x["id"] != id).collect(); }
    // chapters (for the seek bar)
    let mut chapters = vec![];
    let mut ch = vec![]; find_all(&v, "chapterRenderer", &mut ch);
    for c in ch { chapters.push(json!({ "title": txt(&c["title"]), "start": c["timeRangeStartMillis"].as_f64().unwrap_or(0.0) / 1000.0 })); }
    Ok(json!({
        "id": id, "title": txt(&p["title"]), "views": views, "date": txt(&p["dateText"]), "relative_date": txt(&p["relativeDateText"]), "likes": likes,
        "channel": channel, "channel_id": channel_id, "avatar": best_thumb(&owner["thumbnail"]), "subs": txt(&owner["subscriberCountText"]),
        "description": desc, "related": related, "next": next_token(&secondary), "chapters": chapters, "comments": crate::ytmore::comments_token(&v),
    }))
}

/// A channel: header and videos (or shorts / playlists).
pub async fn channel(app: &App, id: &str, tab: &str, cont: Option<&str>) -> Result<Value> {
    if let Some(c) = cont { return Ok(page(&call(app, false, "browse", json!({ "continuation": c })).await?)); }
    let params = match tab { "shorts" => "EgZzaG9ydHPyBgUKA5oBAA%3D%3D", "playlists" => "EglwbGF5bGlzdHPyBgQKAkIA", "live" => "EgdzdHJlYW1z8gYECgJ6AA%3D%3D", _ => "EgZ2aWRlb3PyBgQKAjoA" };
    let v = call(app, false, "browse", json!({ "browseId": id, "params": params.replace("%3D", "=") })).await?;
    let meta = &v["metadata"]["channelMetadataRenderer"];
    let header = find(&v["header"], "pageHeaderViewModel").cloned().unwrap_or(Value::Null);
    let mut header_rows = vec![];
    for row in find(&header, "metadataRows").and_then(|r| r.as_array()).cloned().unwrap_or_default() {
        for p in row["metadataParts"].as_array().cloned().unwrap_or_default() { header_rows.push(txt(&p["text"])); }
    }
    let subs = header_rows.iter().find(|s| s.contains("subscriber")).cloned().unwrap_or_else(|| txt(&find(&v["header"], "subscriberCountText").cloned().unwrap_or(Value::Null)));
    let banner = find(&header, "imageBannerViewModel").map(|b| best_thumb(&b["image"])).unwrap_or_default();
    Ok(json!({
        "id": id, "title": meta["title"].as_str().unwrap_or(""), "avatar": best_thumb(&meta["avatar"]), "banner": banner,
        "description": meta["description"].as_str().unwrap_or(""), "subs": subs, "subscribed": is_subscribed(app, id),
        "items": items(&v["contents"]), "next": next_token(&v["contents"]),
    }))
}

pub async fn playlist(app: &App, id: &str, cont: Option<&str>) -> Result<Value> {
    if let Some(c) = cont { return Ok(page(&call(app, false, "browse", json!({ "continuation": c })).await?)); }
    let bid = if id.starts_with("VL") { id.to_string() } else { format!("VL{id}") };
    let v = call(app, false, "browse", json!({ "browseId": bid })).await?;
    let title = v["metadata"]["playlistMetadataRenderer"]["title"].as_str().map(String::from)
        .unwrap_or_else(|| find(&v["header"], "title").map(txt).unwrap_or_default());
    Ok(json!({ "id": id, "title": title, "items": items(&v["contents"]), "next": next_token(&v["contents"]) }))
}

/// "https://www.youtube.com/@handle" → channel id (for channel feeds).
pub async fn resolve_url(app: &App, url: &str) -> Result<Value> {
    let v = call(app, false, "navigation/resolve_url", json!({ "url": url })).await?;
    Ok(v["endpoint"].clone())
}

/// A link to a channel or a playlist → what it is and its id. Nothing: it's neither.
pub async fn place(app: &App, url: &str) -> Result<Option<(&'static str, String)>> {
    let u = url.trim();
    if !u.contains("youtube.com/") || u.contains(char::is_whitespace) { return Ok(None); }
    if let Some(id) = u.split(['?', '&']).skip(1).find_map(|p| p.strip_prefix("list=")).and_then(|l| l.split('#').next()).filter(|l| !l.is_empty()) { return Ok(Some(("playlist", id.to_string()))); }
    let base = u.split(['?', '#']).next().unwrap_or(u);
    let Some((_, path)) = base.split_once("youtube.com/") else { return Ok(None) };
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let first = match parts.next() {
        Some("channel") => return Ok(parts.next().filter(|c| c.starts_with("UC")).map(|c| ("channel", c.to_string()))),
        Some(h) if h.starts_with('@') => h.to_string(),
        Some(k @ ("c" | "user")) => match parts.next() { Some(n) => format!("{k}/{n}"), None => return Ok(None) },
        _ => return Ok(None),
    };
    let v = resolve_url(app, &format!("https://www.youtube.com/{first}")).await?;
    v["browseEndpoint"]["browseId"].as_str().filter(|b| b.starts_with("UC")).map(|b| Some(("channel", b.to_string()))).ok_or_else(|| anyhow!("that channel isn't there"))
}

// ------------------------------------------------------------------ streams

/// Kinds of client YouTube refused just now. They're left alone for a while: asking again and again only makes it worse.
static RESTING: Mutex<[Option<Since>; PLAYER_CLIENTS.len()]> = Mutex::new([None; PLAYER_CLIENTS.len()]);
fn rest(n: usize) { RESTING.lock()[n] = Some(Since::now()); }
fn resting(n: usize) -> bool { RESTING.lock()[n].is_some_and(|t| t.elapsed() < Duration::from_secs(600)) }
pub fn is_robot(e: &str) -> bool { let l = e.to_lowercase(); l.contains("not a bot") || l.contains("sign in to confirm") && !l.contains("age") }

/// Another network (Wi-Fi ↔ mobile data): links only work on the network that asked for them, and what was refused
/// there may be fine here.
pub fn new_network() {
    *RESTING.lock() = [None; PLAYER_CLIENTS.len()];
    STREAMS.lock().clear();
    device::forget_speed();
}

/// This video's links didn't work: look them up again next time.
pub fn forget(id: &str) { STREAMS.lock().retain(|x| x.0 != id); }

type Gate = std::sync::Arc<tokio::sync::Mutex<()>>;
/// One lookup per video at a time: opening one asks for it twice (once ahead, once by the player).
static LOOKING: std::sync::LazyLock<Mutex<std::collections::HashMap<(String, bool), Gate>>> = std::sync::LazyLock::new(Default::default);

fn known_stream(id: &str, audio_only: bool) -> Option<Value> {
    let mut c = STREAMS.lock();
    // (the small file is kept shortly: a better one may be possible again)
    c.retain(|x| x.2.elapsed() < Duration::from_secs(if x.3["whole"] == true { 900 } else { 4 * 3600 }));
    // ("Listen" on a video you were watching: its sound is known already)
    c.iter().find(|x| x.0 == id && x.1 == audio_only).or_else(|| c.iter().find(|x| audio_only && x.0 == id && x.3["audio"].is_string())).map(|x| x.3.clone())
}

/// Direct links for the player: video (≤ your preferred quality) + audio, or audio only. Kept for a few hours.
/// Asks YouTube as one kind of client; if that takes long or doesn't work, the next kind is asked too and the first
/// working link wins, so one that's refused doesn't hold things up.
pub async fn stream(app: &App, id: &str, audio_only: bool) -> Result<Value> {
    if let Some(v) = known_stream(id, audio_only) { return Ok(v); }
    let gate = LOOKING.lock().entry((id.to_string(), audio_only)).or_default().clone();
    let _one = gate.lock().await;
    if let Some(v) = known_stream(id, audio_only) { return Ok(v); }
    // It just failed for whoever was before us in the queue: no need to ask YouTube the same again.
    static FAILED: Mutex<Vec<(String, Instant, String)>> = Mutex::new(Vec::new());
    { let mut f = FAILED.lock(); f.retain(|x| x.1.elapsed() < Duration::from_secs(1)); if let Some(x) = f.iter().find(|x| x.0 == id) { bail!("{}", x.2); } }
    let r = find_stream(app, id, audio_only).await;
    LOOKING.lock().remove(&(id.to_string(), audio_only));
    if let Ok(v) = &r { STREAMS.lock().push((id.to_string(), audio_only, Since::now(), v.clone())); }
    if let Err(e) = &r { FAILED.lock().push((id.to_string(), Instant::now(), e.to_string())); }
    r
}

async fn find_stream(app: &App, id: &str, audio_only: bool) -> Result<Value> {
    const NEXT_AFTER: Duration = Duration::from_millis(1500);
    // (sound only = music, or "Listen" on a video: the music account, if that's another one)
    let account = has_account(app, audio_only);
    let can = |n: usize| (!PLAYER_CLIENTS[n].account || account) && (PLAYER_CLIENTS[n].js.is_none() || ytjs::possible(app));
    let mut order: std::collections::VecDeque<usize> = (0..PLAYER_CLIENTS.len()).filter(|n| can(*n) && !resting(*n)).collect();
    if order.is_empty() { order = (0..PLAYER_CLIENTS.len()).filter(|n| can(*n)).collect(); }
    let mut running = tokio::task::JoinSet::new();
    let mut errors: Vec<(usize, String)> = vec![];
    // Links that only open after a while (YouTube makes them wait as long as its ad would take).
    let mut later: Vec<(Instant, usize, Value)> = vec![];
    // The small file with picture and sound in one, and until when something better may still come in.
    let mut small: Option<(Instant, Value)> = None;
    loop {
        if small.as_ref().is_some_and(|s| running.is_empty() || Instant::now() >= s.0) { break; }
        if let (Some(n), None) = (order.front().copied(), &small) {
            order.pop_front();
            let (app, id) = (app.clone(), id.to_string());
            running.spawn(async move { (n, ask(&app, n, &id, audio_only).await) });
        } else if running.is_empty() { break; }
        // Wait for an answer, but not long before asking the next kind as well.
        let wait = match &small { Some(s) => s.0.saturating_duration_since(Instant::now()), None if order.is_empty() => Duration::from_secs(30), None => NEXT_AFTER };
        let Ok(Some(Ok((n, r)))) = tokio::time::timeout(wait, running.join_next()).await else { continue };
        match r {
            Ok(Answer::Works(v)) if v["whole"] == true => { RESTING.lock()[n] = None; small = Some((Instant::now() + Duration::from_secs(2), v)); }
            Ok(Answer::Works(v)) => { RESTING.lock()[n] = None; return Ok(v); }
            Ok(Answer::Later(at, v)) => { errors.push((n, "the link isn't open yet".into())); later.push((at, n, v)); }
            Err(e) => {
                let e = e.to_string();
                if is_robot(&e) || e.starts_with("link refused") { rest(n); }
                errors.push((n, e));
            }
        }
    }
    if let Some((_, v)) = small { return Ok(v); }
    later.sort_by_key(|l| l.0);
    for (at, n, v) in later {
        tokio::time::sleep_until(at.into()).await;
        for _ in 0..3 {
            if opens(app, &v, PLAYER_CLIENTS[n].ua).await.is_ok() { return Ok(v); }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
    errors.sort_by_key(|e| e.0);
    // For a screenshot: what each kind of client was told, short.
    let told = errors.iter().map(|(n, e)| format!("{}: {}", PLAYER_CLIENTS[*n].shown, if is_robot(e) { "robot check" } else { e.trim_start_matches("link refused ") })).collect::<Vec<_>>().join(" · ");
    eprintln!("  YouTube {id}: {told}");
    if crate::jobs::NO_NET.load(std::sync::atomic::Ordering::Relaxed) { bail!("there's no internet"); }
    if errors.iter().any(|e| e.1.starts_with("(no answer")) && errors.iter().all(|e| e.1.starts_with("(no answer") || e.1.starts_with("(not signed in")) { bail!("YouTube doesn't answer. Is your internet slow or gone?"); }
    // Not everyone got an answer: then it isn't sure that signing in would help.
    if errors.iter().any(|e| e.1.starts_with("(no answer") || e.1 == "link refused no answer") { bail!("The connection to YouTube keeps breaking off. Try again in a moment.\n({told})"); }
    let refused = errors.iter().any(|e| is_robot(&e.1) || e.1.starts_with("link refused"));
    // The plainest reason, if it's about the video itself (e.g. "Video unavailable").
    if let Some((_, e)) = errors.iter().find(|e| !e.1.starts_with("link refused") && !is_robot(&e.1) && !e.1.starts_with("(") && (!refused || PLAYER_CLIENTS[e.0].name == "VISIONOS")) { bail!("{e}"); }
    if !account { bail!("YouTube wants to know who's watching on this internet connection. Sign in with your account to play it.\n({told})"); }
    bail!("YouTube refused to hand this over, also with your account. Try again in a minute, or switch between Wi-Fi and mobile data.\n({told})")
}

/// Does this message mean that signing in would help?
pub fn wants_sign_in(e: &str) -> bool { e.contains("Sign in with your account") }

enum Answer { Works(Value), Later(Instant, Value) }

/// Does the link really give the video or song? (Some clients' links are refused, or stop after the first bit.)
/// Err = why not, short ("403", "no answer"…).
async fn opens(app: &App, v: &Value, ua: &str) -> std::result::Result<(), String> {
    let live = v["live"] == true;
    let Some(u) = (if live { v["video"].as_str() } else { v["audio"].as_str() }) else { return Err("no link".into()) };
    let get = |from: u64, to: u64| crate::again::AsItIs::as_it_is(app.http.get(u)).header("User-Agent", ua).header("Range", format!("bytes={from}-{to}")).timeout(Duration::from_secs(6)).again();
    let start = async {
        let mut r = get(0, 16383).await.map_err(|_| "no answer".to_string())?;
        if !r.status().is_success() { return Err(r.status().as_u16().to_string()); }
        let mut b = vec![];
        while b.len() < 1024 { match r.chunk().await { Ok(Some(c)) => b.extend_from_slice(&c), _ => break } }
        if live && b.starts_with(b"#EXTM3U") || !live && is_media(&b) { Ok(()) } else { Err("not a video".into()) }
    };
    let middle = async {
        let len: u64 = param(u, "clen").and_then(|c| c.parse().ok()).unwrap_or(0);
        if live || len < 1 << 20 { return Ok(()); }
        let r = get(len / 2, len / 2 + 1023).await.map_err(|_| "no answer".to_string())?;
        if r.status() != reqwest::StatusCode::PARTIAL_CONTENT { return Err(format!("{} halfway", r.status().as_u16())); }
        if r.bytes().await.is_ok_and(|b| b.len() == 1024) { Ok(()) } else { Err("stops halfway".into()) }
    };
    let (a, b) = tokio::join!(start, middle);
    a.and(b)
}

/// The start of an MP4/M4A or a WebM.
fn is_media(b: &[u8]) -> bool { b.get(4..8) == Some(b"ftyp") || b.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) }

/// Asks YouTube for a video as one kind of client.
async fn ask(app: &App, n: usize, id: &str, audio_only: bool) -> Result<Answer> {
    let c = &PLAYER_CLIENTS[n];
    let mut extra = (c.extra)();
    extra["userAgent"] = json!(c.ua);
    let origin = "https://www.youtube.com";
    let who = if c.account { Some(signed_in(app, audio_only, origin).ok_or_else(|| anyhow!("(not signed in)"))?) } else { None };
    // The player script this kind of client needs to open its links.
    let script = match c.js { Some(e) => Some(ytjs::player(app, e).await.map_err(|e| anyhow!("({e})"))?), None => None };
    let visitor = if who.is_none() { visitor(app).await } else { None };
    if let Some(v) = &visitor { extra["visitorData"] = json!(v); }
    let body = json!({
        "context": context(c.name, c.version, extra),
        "videoId": id, "contentCheckOk": true, "racyCheckOk": true,
        // Asking for playback without ads: otherwise YouTube can hold the video back for as long as its ad would take
        // ("fake buffering"). It's what uBlock Origin's filters do too.
        "playbackContext": { "contentPlaybackContext": { "html5Preference": "HTML5_PREF_WANTS", "isInlinePlaybackNoAd": true } },
    });
    let mut body = body;
    if let Some(p) = &script { body["playbackContext"]["contentPlaybackContext"]["signatureTimestamp"] = json!(p.sts); }
    let asked = Instant::now();
    let mut r = app.http.post(format!("{}/youtubei/v1/player?prettyPrint=false", api_base("https://www.youtube.com")))
        .header("User-Agent", c.ua).header("X-Youtube-Client-Name", c.id).header("X-Youtube-Client-Version", c.version)
        .header("Origin", "https://www.youtube.com").timeout(Duration::from_secs(10)).json(&body);
    if let Some(v) = &visitor { r = r.header("X-Goog-Visitor-Id", v); }
    if let Some((headers, _)) = &who { for (k, v) in headers { r = r.header(*k, v); } }
    let r = r.again().await.map_err(|e| anyhow!("(no answer: {})", e.without_url()))?;
    if !r.status().is_success() { bail!("(YouTube answered {})", r.status().as_u16()); }
    if let Some((_, Some(id))) = &who { ytaccount::keep(app, id, r.headers()); }
    let mut v: Value = r.json().await?;
    let status = v["playabilityStatus"]["status"].as_str().unwrap_or("");
    if status != "OK" {
        let reason = txt(&v["playabilityStatus"]["reason"]);
        bail!("{}", if reason.is_empty() { format!("YouTube says {status}") } else { reason });
    }
    if let Some(p) = &script { ytjs::unlock(app, p, &mut v).await.map_err(|e| anyhow!("link refused ({e})"))?; }
    let v = v;
    let sd = &v["streamingData"];
    let details = &v["videoDetails"];
    let live = details["isLive"] == true || details["isLiveContent"] == true && sd["hlsManifestUrl"].is_string() && sd["adaptiveFormats"].as_array().is_none_or(|a| a.is_empty());
    let fmts: Vec<&Value> = sd["adaptiveFormats"].as_array().into_iter().flatten().filter(|f| f["url"].is_string()).collect();
    let mime = |f: &Value, m: &str| f["mimeType"].as_str().unwrap_or("").contains(m);
    let rate = |f: &Value| f["averageBitrate"].as_u64().or(f["bitrate"].as_u64()).unwrap_or(0);
    let sound = fmts.iter().filter(|f| mime(f, "audio/"))
        // the original language track, not a dub
        .filter(|f| f["audioTrack"].is_null() || f["audioTrack"]["audioIsDefault"] == true)
        .max_by_key(|f| f["bitrate"].as_u64().unwrap_or(0));
    let audio = sound.map(|f| f["url"].as_str().unwrap_or("").to_string());
    // All kinds of it, best first (for downloads: an MP4 wants AAC).
    let mut sounds: Vec<&&Value> = fmts.iter().filter(|f| mime(f, "audio/") && (f["audioTrack"].is_null() || f["audioTrack"]["audioIsDefault"] == true) && f["isDrc"] != true).collect();
    sounds.sort_by_key(|f| std::cmp::Reverse(rate(f)));
    let sounds: Vec<Value> = sounds.into_iter().map(|f| json!({ "url": f["url"], "rate": rate(f), "aac": mime(f, "mp4a") })).collect();
    // The best file of each size this device plays well, biggest first (`choose` picks one when it's played).
    let mut videos: Vec<Value> = vec![];
    if !audio_only {
        let mut v: Vec<&&Value> = fmts.iter().filter(|f| mime(f, "video/") && side(f) > 0 && (!mime(f, "av01") || device::decodes("av1"))).collect();
        // At the same size: smooth motion, then H.264 (every phone decodes it in hardware), then the higher bitrate.
        v.sort_by_key(|f| std::cmp::Reverse((side(f), f["fps"].as_u64().unwrap_or(30).min(60), mime(f, "avc1") as u8, !mime(f, "av01") as u8, rate(f))));
        for f in v { if videos.last().is_none_or(|l| l["h"] != side(f)) { videos.push(json!({ "h": side(f), "fps": f["fps"], "rate": rate(f), "url": f["url"] })); } }
    }
    let hls = sd["hlsManifestUrl"].as_str().map(String::from);
    // One file with picture and sound (360p).
    let whole = sd["formats"].as_array().into_iter().flatten().filter(|f| f["url"].is_string() && mime(f, "video/")).max_by_key(|f| (f["itag"] == 18, side(f)));
    let apart = live || audio.is_some() && (audio_only || !videos.is_empty());
    if !apart && whole.is_none() { bail!("link refused no links"); }
    if live && hls.is_none() { bail!("This live video can't be played yet"); }
    let out = json!({
        "id": id, "client": c.name, "ua": c.ua, "live": live,
        "video": if live { hls } else { None }, "videos": videos, "sounds": sounds, "audio_rate": sound.map(|f| rate(f)),
        "audio": if live { None } else { audio },
        "title": details["title"], "channel": details["author"], "channel_id": details["channelId"],
        "duration": details["lengthSeconds"].as_str().and_then(|s| s.parse::<f64>().ok()),
        "thumb": format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
        "captions": captions_in(&v),
        "sheets": crate::ytmore::sheets(&v, details["lengthSeconds"].as_str().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0)),
    });
    let small = whole.filter(|_| !live).map(|f| {
        let mut o = out.clone();
        o["whole"] = json!(true);
        o["audio"] = f["url"].clone();
        o["audio_rate"] = json!(0);
        o["videos"] = json!([{ "h": side(f), "fps": f["fps"], "rate": rate(f), "url": f["url"] }]);
        o
    });
    let none = || Err::<(), String>("no links".into());
    let (a, b) = tokio::join!(async { if apart { opens(app, &out, c.ua).await } else { none() } }, async { match &small { Some(s) => opens(app, s, c.ua).await, None => none() } });
    if a.is_ok() { return Ok(Answer::Works(out)); }
    if let (Ok(()), Some(s)) = (&b, small) { return Ok(Answer::Works(s)); }
    let ad = if apart { ad_seconds(&v) } else { 0.0 };
    if ad > 0.0 && ad < 40.0 { return Ok(Answer::Later(asked + Duration::from_secs_f64(ad), out)); }
    bail!("link refused {}", a.err().unwrap_or_default())
}

/// The subtitles that come with a video: the maker's own first, then the ones YouTube made by listening.
fn captions_in(v: &Value) -> Vec<Value> {
    let mut l: Vec<Value> = v["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"].as_array().into_iter().flatten().filter_map(|c| {
        Some(json!({ "url": c["baseUrl"].as_str().filter(|u| !u.is_empty())?, "lang": c["languageCode"].as_str()?, "name": txt(&c["name"]), "auto": c["kind"] == "asr", "tr": c["isTranslatable"] != false }))
    }).collect();
    l.sort_by_key(|c| c["auto"] == true);
    l
}
/// The same for the player: without the links.
pub fn captions(app: &App, st: &Value) -> Value {
    let base = |s: &str| s.split(['-', '_']).next().unwrap_or("").to_lowercase();
    let have = st["captions"].as_array().cloned().unwrap_or_default();
    let row = |n: usize, c: &Value, to: &str| json!({ "key": if to.is_empty() { n.to_string() } else { format!("{n}.{to}") }, "lang": if to.is_empty() { c["lang"].clone() } else { json!(to) }, "from": if to.is_empty() { Value::Null } else { c["lang"].clone() }, "name": c["name"], "auto": c["auto"] });
    let mut out: Vec<Value> = have.iter().enumerate().map(|(n, c)| row(n, c, "")).collect();
    // Your languages that aren't there: YouTube translates (from the maker's own, or else from what it heard).
    let mut want: Vec<String> = app.settings().sub_langs.split(',').map(|l| base(l.trim().trim_end_matches(".*"))).filter(|l| l.len() == 2).collect();
    want.push("en".into());
    let mut done: Vec<String> = vec![];
    for l in want {
        if done.contains(&l) || have.iter().any(|c| base(c["lang"].as_str().unwrap_or("")) == l) { continue; }
        if let Some((n, c)) = have.iter().enumerate().find(|c| c.1["tr"] == true) { out.push(row(n, c, &l)); }
        done.push(l);
    }
    Value::Array(out)
}
/// Gets one of them (`key`: "0", or "0.en" for the first one translated into English) as a file for the player.
pub async fn caption(app: &App, id: &str, key: &str) -> Result<std::path::PathBuf> {
    if video_id(&format!("https://youtu.be/{id}")).as_deref() != Some(id) { bail!("Not a video"); }
    let (n, to) = key.split_once('.').unwrap_or((key, ""));
    let n: usize = n.parse().map_err(|_| anyhow!("Not a subtitle"))?;
    if !to.chars().all(|c| c.is_ascii_alphabetic() || c == '-') { bail!("Not a language"); }
    let st = match known_stream(id, false).or_else(|| known_stream(id, true)) { Some(s) => s, None => stream(app, id, false).await? };
    let c = st["captions"].get(n).cloned().ok_or_else(|| anyhow!("This video doesn't have that subtitle any more"))?;
    let dir = app.data.join("subs");
    let file = dir.join(format!("yt-{id}-{}{}{}.vtt", c["lang"].as_str().unwrap_or("").replace(|x: char| !x.is_ascii_alphanumeric(), ""), if c["auto"] == true { "a" } else { "" }, if to.is_empty() { String::new() } else { format!("-{to}") }));
    if file.metadata().is_ok_and(|m| m.len() > 20) { return Ok(file); }
    let link = c["url"].as_str().unwrap_or("");
    let link = if link.starts_with('/') { format!("https://www.youtube.com{link}") } else { link.to_string() };
    let base = api_base("https://www.youtube.com");
    let mut u = reqwest::Url::parse(&link)?;
    if reqwest::Url::parse(&base).map(|b| (b.host_str().map(String::from), b.port()) != (u.host_str().map(String::from), u.port())).unwrap_or(true) { bail!("Not a YouTube link"); }
    let keep: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| k != "fmt" && k != "tlang").map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    { let mut q = u.query_pairs_mut(); q.clear().extend_pairs(keep).append_pair("fmt", "vtt"); if !to.is_empty() { q.append_pair("tlang", to); } }
    let mut said = String::new();
    for wait in [0, 1500, 4000] {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let r = app.http.get(u.clone()).header("User-Agent", st["ua"].as_str().unwrap_or("")).timeout(Duration::from_secs(15)).again().await.map_err(|e| anyhow!("{}", e.without_url()))?;
        let code = r.status().as_u16();
        let body = r.text().await.unwrap_or_default();
        if code == 200 && body.contains("-->") {
            let text = if c["auto"] == true { crate::media::clean_youtube_vtt(&body) } else { body };
            std::fs::create_dir_all(&dir)?;
            crate::write_whole(&file, text)?;
            return Ok(file);
        }
        said = if code == 429 { "YouTube wants a pause. Try again in a few minutes".into() } else if code == 200 { "YouTube sent an empty subtitle".into() } else { format!("YouTube answered {code}") };
        if code != 429 && code < 500 { break; }
    }
    bail!("{said}")
}

/// The size people know a video by: its short side (a tall video of 1080×1920 is "1080p" too).
fn side(f: &Value) -> u64 {
    let (w, h) = (f["width"].as_u64().unwrap_or(0), f["height"].as_u64().unwrap_or(0));
    if w > 0 { w.min(h) } else { h }
}

/// Which size to play. `want`: picked by you (the biggest up to that). Otherwise by itself: up to your preferred
/// quality, not more than the screen can show, and what the connection and the phone have shown they can keep up with.
pub fn choose(app: &App, st: &Value, want: Option<u64>, limit: Option<u64>) -> Option<Value> {
    let pref = app.settings().lines().map_or(4320, |l| l as u64).min(limit.unwrap_or(4320));
    pick(st["videos"].as_array()?, st["audio_rate"].as_u64().unwrap_or(0), want, pref, device::screen(), device::smooth(), device::speed()).cloned()
}

fn pick(videos: &[Value], sound: u64, want: Option<u64>, pref: u64, screen: u64, smooth: u64, speed: u64) -> Option<&Value> {
    let h = |v: &Value| v["h"].as_u64().unwrap_or(0);
    let limit = |max: u64| videos.iter().find(|v| h(v) <= max).or(videos.last()); // (biggest first)
    if let Some(w) = want { return limit(w); }
    // A screen of 720 lines still gets 720p, one of 1080 gets 1080p; 1220 lines (many phones) gets 1440p at most.
    let screen = [480, 720, 1080, 1440, 2160].into_iter().find(|s| screen > 0 && *s >= screen).unwrap_or(4320);
    let max = pref.min(screen).min(if smooth > 0 { smooth } else { 4320 });
    let best = limit(max)?;
    if speed == 0 { return Some(best); }
    // Leave some room: a connection isn't always as fast as it was. Never below 360p by itself unless there's no such size.
    videos.iter().filter(|v| h(v) <= h(best)).find(|v| (v["rate"].as_u64().unwrap_or(0) + sound) as f64 * 1.35 <= speed as f64)
        .filter(|v| h(v) >= 360)
        .or_else(|| videos.iter().rev().find(|v| h(v) >= 360 && h(v) <= h(best)))
        .or(Some(best))
}

/// What this device can do. The phone app fills it in; everything is "don't know" (0) until then.
pub mod device {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use parking_lot::{Mutex, RwLock};
    use std::time::{Duration, Instant};
    static SCREEN: AtomicU64 = AtomicU64::new(0);
    static SMOOTH: AtomicU64 = AtomicU64::new(0);
    static SPEED: AtomicU64 = AtomicU64::new(0);
    static CODECS: RwLock<String> = RwLock::new(String::new());
    /// The screen's short side in pixels.
    pub fn set_screen(px: u64) { SCREEN.store(px, Relaxed); }
    pub fn screen() -> u64 { SCREEN.load(Relaxed) }
    /// The biggest size that plays without stuttering, once something bigger did stutter.
    pub fn set_smooth(h: u64) { SMOOTH.store(h, Relaxed); }
    pub fn smooth() -> u64 { SMOOTH.load(Relaxed) }
    /// Kinds of video the phone's own chip decodes, e.g. "h264 hevc vp9".
    pub fn set_codecs(list: &str) { *CODECS.write() = list.to_string(); }
    pub fn decodes(codec: &str) -> bool { CODECS.read().split(' ').any(|c| c == codec) }
    /// The list is known, and this kind isn't in it (it would be decoded by the processor: slow and hot).
    pub fn lacks(codec: &str) -> bool { !CODECS.read().is_empty() && !decodes(codec) }

    /// How fast the connection is (bits per second), measured while videos come in.
    pub fn speed() -> u64 { SPEED.load(Relaxed) }
    /// Another network: measure again.
    pub fn forget_speed() { SPEED.store(0, Relaxed); }
    struct Meter { waiting: u32, since: Option<Instant>, busy: Duration, bytes: u64 }
    static METER: Mutex<Meter> = Mutex::new(Meter { waiting: 0, since: None, busy: Duration::ZERO, bytes: 0 });
    /// Someone waits for data from the internet, until this is dropped. Only that time counts: when the player has
    /// enough, nothing is asked for and the connection isn't slow. Picture and sound come at the same time: counted together.
    pub struct Waiting;
    impl Waiting {
        pub fn start() -> Self { let mut m = METER.lock(); if m.waiting == 0 { m.since = Some(Instant::now()); } m.waiting += 1; Waiting }
        pub fn got(self, bytes: usize) {
            let back = gone();
            let mut m = METER.lock();
            if back { (m.busy, m.bytes, m.since) = (Duration::ZERO, 0, Some(Instant::now())); } // the time without a connection says nothing about its speed
            m.bytes += bytes as u64;
            *LAST.lock() = Some(Instant::now());
        }
    }
    /// Asked for a part, no answer yet. How long that takes says something about the way to YouTube, not about how much comes
    /// through: a fast connection that has to wait a second for its first answer isn't a slow one.
    pub struct Asking;
    static ASKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    impl Asking { pub fn start() -> Self { ASKED.fetch_add(1, Relaxed); Asking } }
    impl Drop for Asking { fn drop(&mut self) { ASKED.fetch_sub(1, Relaxed); } }
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    /// Nothing came in for a few seconds: the connection isn't slow, it's gone.
    pub fn gone() -> bool { (METER.lock().waiting > 0 || ASKED.load(Relaxed) > 0) && LAST.lock().is_some_and(|t| t.elapsed() > Duration::from_secs(3)) }
    /// Something from YouTube is playing and coming in right now: a download leaves it the room.
    pub fn watching() -> bool { LAST.lock().is_some_and(|t| t.elapsed() < Duration::from_secs(5)) }
    impl Drop for Waiting {
        fn drop(&mut self) {
            let gone = gone();
            let mut m = METER.lock();
            m.waiting = m.waiting.saturating_sub(1);
            if gone { (m.busy, m.bytes, m.since) = (Duration::ZERO, 0, (m.waiting > 0).then(Instant::now)); return; }
            if m.waiting == 0 { if let Some(t) = m.since.take() { m.busy += t.elapsed(); } }
            let busy = m.busy + m.since.map(|t| t.elapsed()).unwrap_or_default();
            // Enough to say something: a second of waiting with a good piece in it, a few seconds with anything, or a lot in less.
            if (busy.as_millis() >= 1000 && m.bytes >= 96 << 10) || (busy.as_millis() >= 3000 && m.bytes > 0) || m.bytes >= 2 << 20 {
                let now = (m.bytes as f64 * 8.0 / busy.as_secs_f64().max(0.02)) as u64;
                let old = SPEED.load(Relaxed);
                // The harmonic mean: one slow second counts at once, one fast second not too much.
                SPEED.store(if old == 0 { now.max(1) } else { (2.0 / (1.0 / old as f64 + 1.0 / now.max(1) as f64)) as u64 }.max(1), Relaxed);
                m.busy = Duration::ZERO; m.bytes = 0;
                if m.since.is_some() { m.since = Some(Instant::now()); }
            }
        }
    }
}

/// How long YouTube's ad before this video would take (until it can be skipped). Its links don't open before that.
fn ad_seconds(v: &Value) -> f64 {
    let mut ads = vec![];
    for p in v["adPlacements"].as_array().into_iter().flatten().filter(|p| p["adPlacementRenderer"]["config"]["adPlacementConfig"]["kind"] == "AD_PLACEMENT_KIND_START") { find_all(p, "instreamVideoAdRenderer", &mut ads); }
    for s in v["adSlots"].as_array().into_iter().flatten().filter(|s| s["adSlotRenderer"]["adSlotMetadata"]["triggerEvent"] == "SLOT_TRIGGER_EVENT_BEFORE_CONTENT") { find_all(s, "instreamVideoAdRenderer", &mut ads); }
    ads.iter().map(|a| {
        let num = |x: &Value| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok()));
        num(&a["skipOffsetMilliseconds"]).map(|ms| ms / 1000.0)
            .or_else(|| a["playerVars"].as_str()?.split('&').find_map(|kv| kv.strip_prefix("length_seconds=")).and_then(|s| s.parse().ok()))
            .unwrap_or(0.0)
    }).sum()
}

/// Settings → YouTube → "Test playing": what each kind of client gets for a video, and how long it takes.
pub async fn test_play(app: &App, id: &str) -> Vec<Value> {
    let mut out = vec![];
    for (n, c) in PLAYER_CLIENTS.iter().enumerate() {
        if c.account && !has_account(app, false) { out.push(json!({ "name": "Your account", "result": "not signed in", "secs": 0.0 })); continue; }
        if c.js.is_some() && !ytjs::possible(app) { continue; }
        let t = Instant::now();
        let r = match ask(app, n, id, false).await {
            Ok(Answer::Works(v)) => format!("works, {}p{}", v["videos"][0]["h"], if v["whole"] == true { " (one small file)" } else { "" }),
            Ok(Answer::Later(at, _)) => format!("must wait {} s", at.saturating_duration_since(Instant::now()).as_secs()),
            Err(e) => e.to_string(),
        };
        out.push(json!({ "name": format!("As {}", c.shown), "result": r, "secs": t.elapsed().as_secs_f64() }));
    }
    let t = Instant::now();
    let r = match app.http.get("https://sponsor.ajay.app/api/skipSegments/a1b2").timeout(Duration::from_secs(8)).send().await { Ok(r) => format!("answers ({})", r.status().as_u16()), Err(_) => "no answer".into() };
    out.push(json!({ "name": "SponsorBlock", "result": r, "secs": t.elapsed().as_secs_f64() }));
    out
}

// ------------------------------------------------------------------ SponsorBlock

/// Parts to skip, as [{start, end, category}]. Uses the private hash-prefix lookup.
pub async fn sponsor_segments(app: &App, id: &str) -> Value {
    let s = app.settings();
    if !s.sponsorblock { return json!([]); }
    {
        let mut c = SPONSOR.lock();
        c.retain(|x| x.1.elapsed() < Duration::from_secs(3600));
        if let Some(x) = c.iter().find(|x| x.0 == id) { return x.2.clone(); }
    }
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(id.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let cats: Vec<String> = s.sb_categories.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    let cats_json = serde_json::to_string(&cats).unwrap_or_else(|_| "[]".into());
    // (LUMEN_SB_API: a pretend service for tests)
    let at = std::env::var("LUMEN_SB_API").unwrap_or_else(|_| "https://sponsor.ajay.app".into());
    let url = format!("{at}/api/skipSegments/{}?categories={}&actionTypes=%5B%22skip%22%5D", &hash[..4], crate::jobs::urlenc(&cats_json));
    let got: Value = match app.http.get(url).header("User-Agent", "Lumen").timeout(Duration::from_secs(5)).again().await {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or(json!([])),
        _ => json!([]),
    };
    let segs: Vec<Value> = got.as_array().into_iter().flatten().filter(|v| v["videoID"] == id)
        .flat_map(|v| v["segments"].as_array().cloned().unwrap_or_default())
        .filter_map(|s| Some(json!({ "start": s["segment"][0].as_f64()?, "end": s["segment"][1].as_f64()?, "category": s["category"], "of": s["videoDuration"] })))
        .collect();
    let out = Value::Array(segs);
    SPONSOR.lock().push((id.to_string(), Since::now(), out.clone()));
    out
}

// ------------------------------------------------------------------ subscriptions & history (kept in Lumen)

pub fn subs_list(app: &App) -> Vec<Value> {
    app.db.kv("yt_subs").and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok()).unwrap_or_default()
}
/// The channels you're subscribed to: here on the phone, and those of your account.
pub async fn subs(app: &App) -> Value {
    let mut l: Vec<Value> = subs_list(app).iter().map(|s| json!({ "kind": "channel", "id": s["id"], "title": s["title"], "thumb": s["avatar"] })).collect();
    if has_account(app, false) {
        if let Ok(v) = call(app, false, "browse", json!({ "browseId": "FEchannels" })).await {
            for c in page(&v)["items"].as_array().into_iter().flatten().filter(|c| c["kind"] == "channel") { if !l.iter().any(|x| x["id"] == c["id"]) { l.push(c.clone()); } }
        }
    }
    Value::Array(l)
}
pub fn is_subscribed(app: &App, channel_id: &str) -> bool { subs_list(app).iter().any(|s| s["id"] == channel_id) }
pub fn subscribe(app: &App, id: &str, title: &str, avatar: &str, on: bool) {
    let mut l = subs_list(app);
    l.retain(|s| s["id"] != id);
    if on { l.insert(0, json!({ "id": id, "title": title, "avatar": avatar })); }
    app.db.set_kv("yt_subs", &serde_json::to_string(&l).unwrap_or_default());
}

/// The hidden library source that holds what you watched on YouTube (for history and resume).
pub fn history_source(app: &App) -> Result<i64> {
    let sid = app.db.upsert_source("lumen:youtube", "YouTube", "playlist", "")?;
    let _ = app.db.conn().execute("UPDATE sources SET section='yt' WHERE id=?1 AND section!='yt'", rusqlite::params![sid]);
    Ok(sid)
}

/// The library item for a YouTube video (made on first play), so resume and history work.
pub fn item_for(app: &App, v: &Value) -> Result<i64> {
    let id = v["id"].as_str().ok_or_else(|| anyhow!("no video id"))?;
    // songs (YouTube Music) and videos keep separate histories
    let audio = v["audio"] == true;
    let url = if audio { format!("https://music.youtube.com/watch?v={id}") } else { format!("https://www.youtube.com/watch?v={id}") };
    let sid = history_source(app)?;
    let e = crate::db::Entry {
        url: url.clone(), title: v["title"].as_str().unwrap_or("").to_string(), uploader: v["channel"].as_str().unwrap_or("").to_string(),
        duration: v["duration"].as_f64().or_else(|| parse_duration(v["duration"].as_str().unwrap_or(""))),
        thumb: v["thumb"].as_str().unwrap_or("").to_string(), audio: v["audio"] == true, ..Default::default()
    };
    // an existing item (downloaded earlier, from a channel you follow…) is reused as it is
    if let Some(found) = app.db.item_by_url(&url) { return Ok(found); }
    // already in your music library or downloaded under the other address
    let other = if audio { format!("https://www.youtube.com/watch?v={id}") } else { format!("https://music.youtube.com/watch?v={id}") };
    if let Some(found) = app.db.item_by_url(&other).filter(|i| app.db.item(*i).is_some_and(|it| it.status == "done")) { return Ok(found); }
    let (item, _) = app.db.insert_item(sid, &e)?;
    let _ = app.db.conn().execute("UPDATE items SET section='yt', artist=?2, album=?3 WHERE id=?1", rusqlite::params![item, v["artist"].as_str().unwrap_or(""), v["album"].as_str().unwrap_or("")]);
    Ok(item)
}

fn parse_duration(s: &str) -> Option<f64> {
    let p: Vec<f64> = s.split(':').filter_map(|x| x.trim().parse().ok()).collect();
    if p.is_empty() { return None; }
    Some(p.iter().fold(0.0, |a, x| a * 60.0 + x))
}

/// Video ids you watched, newest first.
pub fn history_ids(app: &App, n: usize) -> Vec<String> {
    history(app, n).iter().filter_map(|v| v["id"].as_str().map(String::from)).collect()
}
pub fn history(app: &App, n: usize) -> Vec<Value> { history_of(app, n, "https://www.youtube.com/watch?v=%") }

/// Videos that are on the phone, newest download first (what YouTube shows without internet).
pub fn on_phone(app: &App) -> Vec<Value> {
    let l = app.db.items(&crate::db::ItemQuery { section: Some("*".into()), status: Some("done".into()), sort: Some("added".into()), ..Default::default() }).unwrap_or_default();
    l.iter().filter(|i| !i.is_audio).filter_map(|i| {
        let id = video_id(&i.url)?;
        let d = i.duration.unwrap_or(0.0);
        let t = d as u64;
        Some(json!({ "kind": "video", "id": id, "title": i.title, "channel": if i.uploader.is_empty() { &i.source_title } else { &i.uploader }, "thumb": format!("/api/cover/i/{}?v=done", i.id),
            "duration": crate::measure::time(t as f64), "progress": if d > 0.0 && !i.watched { i.position / d } else { 0.0 }, "views": "On this phone", "published": "" }))
    }).collect()
}

/// Can this song be taken out of the Songs list? Only one you streamed or saved on its own: not one with a file, or from an album.
pub fn can_forget(app: &App, it: &crate::db::Item) -> bool {
    it.status != "done" && it.url.starts_with("http")
        && (it.section == "yt" || it.section == "music" && it.source_id.and_then(|s| app.db.source(s)).is_some_and(|s| s.url == "lumen:songs"))
}

/// Takes it out of the Songs list and "Recently played". It stays in your playlists; no file is touched.
pub fn forget_song(app: &App, id: i64) -> Result<()> {
    let it = app.db.item(id).filter(|i| can_forget(app, i)).ok_or_else(|| anyhow!("Only songs you streamed can be taken out here"))?;
    let sid = history_source(app)?;
    app.db.conn().execute("UPDATE items SET last_played=0, section='yt', source_id=?2 WHERE id=?1", rusqlite::params![it.id, sid])?;
    // the same song played from YouTube Music would show up in its place
    if let Some(v) = video_id(&it.url) {
        app.db.conn().execute("UPDATE items SET last_played=0 WHERE section='yt' AND status!='done' AND url=?1", rusqlite::params![format!("https://music.youtube.com/watch?v={v}")])?;
    }
    Ok(())
}

/// Songs you played from YouTube Music, newest first.
pub fn music_recent(app: &App, n: usize) -> Vec<Value> {
    history_of(app, n, "https://music.youtube.com/watch?v=%").into_iter().map(|mut v| { v["kind"] = json!("song"); v["artist"] = v["channel"].clone(); v }).collect()
}

/// "Listen again": what you played last, from YouTube Music or of your own, every song once (the same one can be there as
/// a file, as a video and as a song).
pub fn listen_again(app: &App, n: usize) -> Vec<Value> {
    let mut l: Vec<(i64, Value)> = music_recent(app, n * 4).into_iter().filter_map(|v| { let t = app.db.item(v["item"].as_i64()?)?.last_played; Some((t, v)) }).collect();
    let own = app.db.items(&crate::db::ItemQuery { section: Some("music".into()), status: Some("played".into()), sort: Some("played".into()), limit: Some(n as i64 * 4), ..Default::default() }).unwrap_or_default();
    l.extend(own.into_iter().filter(|i| !i.url.starts_with("https://music.youtube.com/watch?v=")).map(|i| {
        let by = if i.artist.is_empty() { &i.uploader } else { &i.artist };
        (i.last_played, json!({ "kind": "song", "id": "", "item": i.id, "title": i.title, "artist": by, "album": i.album, "thumb": format!("/api/cover/i/{}", i.id) }))
    }));
    l.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut seen = HashSet::new();
    l.into_iter().map(|x| x.1).filter(|v| seen.insert(format!("{}|{}", v["title"].as_str().unwrap_or("").trim().to_lowercase(), crate::taste::first_artist(v["artist"].as_str().unwrap_or(""))))).take(n).collect()
}

/// Once: videos that were listened to counted as songs in Lumen before 24 Dec 2026. A song has its cover from YouTube
/// Music; these have a video's picture, and were opened as a video first.
pub fn videos_out_of_music(app: &App) {
    if app.db.kv("videos_out_of_music").is_some() { return; }
    let _ = app.db.conn().execute(
        "UPDATE items SET last_played=0 WHERE last_played>0 AND status!='done' AND url LIKE 'https://music.youtube.com/watch?v=%' AND album='' AND thumb LIKE '%i.ytimg.com%'
           AND EXISTS(SELECT 1 FROM items v WHERE v.url='https://www.youtube.com/watch?v=' || substr(items.url, 35) AND v.added_at<=items.added_at)", []);
    app.db.set_kv("videos_out_of_music", "1");
}

fn history_of(app: &App, n: usize, pattern: &str) -> Vec<Value> {
    let c = app.db.conn();
    let Ok(mut st) = c.prepare("SELECT id, url, title, CASE WHEN artist!='' THEN artist ELSE uploader END, duration, thumb, position, watched, album, last_played FROM items WHERE url LIKE ?2 AND last_played>0 ORDER BY last_played DESC LIMIT ?1") else { return vec![] };
    st.query_map(rusqlite::params![n as i64, pattern], |r| {
        let url: String = r.get(1)?;
        let vid = url.split("v=").nth(1).unwrap_or("").split('&').next().unwrap_or("").to_string();
        let dur: Option<f64> = r.get(4)?;
        let pos: f64 = r.get(6)?;
        Ok(json!({
            "kind": "video", "id": vid, "item": r.get::<_, i64>(0)?, "title": r.get::<_, String>(2)?, "channel": r.get::<_, String>(3)?, "channel_id": "",
            "album": r.get::<_, String>(8)?, "thumb": r.get::<_, String>(5)?, "duration": dur.map(crate::measure::time).unwrap_or_default(), "views": "", "published": crate::clock::recent(r.get(9)?),
            "progress": dur.filter(|d| *d > 0.0).map(|d| (pos / d).min(1.0)).unwrap_or(0.0), "watched": r.get::<_, i64>(7)? == 1,
        }))
    }).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
}

/// The video id in a YouTube / YouTube Music link.
pub fn video_id(url: &str) -> Option<String> {
    let u = url.trim();
    let id = if let Some(rest) = u.split("v=").nth(1).filter(|_| u.contains("youtube.com/watch")) { rest.split(['&', '#']).next()?.to_string() }
        else if let Some(rest) = u.split("youtu.be/").nth(1) { rest.split(['?', '&', '#', '/']).next()?.to_string() }
        else { ["/shorts/", "/live/", "/embed/"].iter().filter(|_| u.contains("youtube.com")).find_map(|p| u.split(p).nth(1))?.split(['?', '&', '#', '/']).next()?.to_string() };
    (id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(id)
}

// ------------------------------------------------------------------ YouTube Music

fn music_item(r: &Value) -> Option<Value> {
    // songs in lists
    if let Some(cols) = r["flexColumns"].as_array() {
        static NULL: Value = Value::Null;
        let col = |i: usize| -> &Value { cols.get(i).map(|c| &c["musicResponsiveListItemFlexColumnRenderer"]["text"]).unwrap_or(&NULL) };
        let title = txt(col(0));
        let vid = r["playlistItemData"]["videoId"].as_str().map(String::from).or_else(|| find(r, "watchEndpoint").and_then(|w| w["videoId"].as_str()).map(String::from));
        let browse = find(&r["navigationEndpoint"], "browseId").and_then(|b| b.as_str()).map(String::from);
        let runs = col(1)["runs"].as_array().cloned().unwrap_or_default();
        let parts: Vec<String> = runs.iter().filter_map(|x| x["text"].as_str()).map(String::from).collect::<Vec<_>>().join("").split(" • ").map(String::from).collect();
        let artist_id = runs.iter().find_map(|x| x["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().filter(|b| b.starts_with("UC")).map(String::from)).unwrap_or_default();
        let album = runs.iter().find(|x| x["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().is_some_and(|b| b.starts_with("MPRE"))).map(txt).unwrap_or_default();
        let dur = cols.iter().skip(2).map(|c| txt(&c["musicResponsiveListItemFlexColumnRenderer"]["text"])).find(|t| t.contains(':')).or_else(|| r["fixedColumns"].as_array().and_then(|f| f.first()).map(|f| txt(&f["musicResponsiveListItemFixedColumnRenderer"]["text"])))
            .or_else(|| parts.iter().find(|p| p.contains(':') && p.len() <= 8).cloned()).unwrap_or_default();
        let thumb = best_thumb(find(&r["thumbnail"], "thumbnail").unwrap_or(&Value::Null));
        return match (vid, browse) {
            (Some(v), _) => Some(json!({ "kind": "song", "id": v, "title": title, "artist": parts.first().cloned().unwrap_or_default(), "artist_id": artist_id, "album": album, "duration": dur, "thumb": thumb })),
            (None, Some(b)) => Some(json!({ "kind": if b.starts_with("UC") { "artist" } else if b.starts_with("MPRE") { "album" } else { "playlist" }, "id": b, "title": title, "artist": parts.join(" · "), "thumb": thumb })),
            _ => None,
        };
    }
    // cards in shelves
    let title = txt(&r["title"]);
    let sub = txt(&r["subtitle"]);
    let thumb = best_thumb(find(&r["thumbnailRenderer"], "thumbnail").unwrap_or(&Value::Null));
    let nav = &r["navigationEndpoint"];
    if let Some(v) = nav["watchEndpoint"]["videoId"].as_str() {
        return Some(json!({ "kind": "song", "id": v, "title": title, "artist": sub.split(" • ").find(|p| !matches!(*p, "Song" | "Video" | "Single")).unwrap_or("").to_string(), "album": "", "duration": "", "thumb": thumb }));
    }
    let b = nav["browseEndpoint"]["browseId"].as_str()?;
    Some(json!({ "kind": if b.starts_with("UC") { "artist" } else if b.starts_with("MPRE") { "album" } else { "playlist" }, "id": b, "title": title, "artist": sub, "thumb": thumb }))
}

fn music_items(v: &Value) -> Vec<Value> {
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut rs = vec![];
    find_all(v, "musicResponsiveListItemRenderer", &mut rs);
    find_all(v, "musicTwoRowItemRenderer", &mut rs);
    for r in rs { if let Some(x) = music_item(r) { if seen.insert(x["id"].to_string()) { out.push(x); } } }
    out
}

/// Every shelf on a YouTube Music page: carousels, grids (new releases) and lists (charts).
fn music_shelves(v: &Value, out: &mut Vec<Value>) {
    let mut add = |title: String, list: Vec<Value>| {
        let title = if title.is_empty() { "More music".to_string() } else { title };
        if list.len() >= 2 && !out.iter().any(|x: &Value| x["title"] == title.as_str()) { out.push(json!({ "title": title, "items": list })); }
    };
    let mut cs = vec![];
    find_all(v, "musicCarouselShelfRenderer", &mut cs);
    for s in cs { add(txt(&s["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]), music_items(&s["contents"])); }
    let mut gs = vec![];
    find_all(v, "gridRenderer", &mut gs);
    for g in gs { add(txt(&g["header"]["gridHeaderRenderer"]["title"]), music_items(&g["items"])); }
    let mut ls = vec![];
    find_all(v, "musicShelfRenderer", &mut ls);
    for l in ls { add(txt(&l["title"]), music_items(&l["contents"])); }
}

/// YouTube Music home: its own shelves, a mix from what was played last, then the Explore page
/// (new releases, trending, music videos) and the charts. YouTube's home page only gives a couple
/// of shelves to a phone that isn't signed in and ignores its "next page" tokens, so the rest is
/// read from those pages, all at the same time.
pub async fn music_home(app: &App, cont: Option<&str>) -> Result<Value> {
    if cont.is_some() { return Ok(json!({ "shelves": [], "next": null })); }
    let recent = music_recent(app, 1);
    let seed = recent.first().and_then(|r| Some((r["id"].as_str()?.to_string(), r["title"].as_str().unwrap_or("").to_string())));
    let (home, explore, charts, radio) = tokio::join!(
        call(app, true, "browse", json!({ "browseId": "FEmusic_home" })),
        call(app, true, "browse", json!({ "browseId": "FEmusic_explore" })),
        call(app, true, "browse", json!({ "browseId": "FEmusic_charts" })),
        async { match &seed { Some((id, _)) if !id.is_empty() => music_radio(app, id).await.ok(), _ => None } },
    );
    let mut shelves = vec![];
    let mut first_err = None;
    match home { Ok(v) => music_shelves(&v, &mut shelves), Err(e) => first_err = Some(e) }
    if let (Some(list), Some((id, title))) = (radio, &seed) {
        let list: Vec<Value> = list.into_iter().filter(|x| x["id"] != id.as_str()).collect();
        if list.len() >= 2 { shelves.insert(shelves.len().min(1), json!({ "title": format!("Because you played {title}"), "items": list })); }
    }
    if let Ok(v) = explore { music_shelves(&v, &mut shelves); }
    if let Ok(v) = charts { music_shelves(&v, &mut shelves); }
    if shelves.is_empty() { if let Some(e) = first_err { return Err(e); } }
    Ok(json!({ "shelves": shelves, "next": null }))
}

/// An album, playlist or artist on YouTube Music, whole.
pub async fn music_browse(app: &App, id: &str) -> Result<Value> {
    let mut v = music_part(app, id).await?;
    while let Some(next) = v["next"].as_str().map(String::from) {
        let Ok(m) = music_more(app, &next).await else { break };
        let l = v["songs"].as_array_mut().ok_or_else(|| anyhow!("no songs"))?;
        let before = l.len();
        for s in m["songs"].as_array().into_iter().flatten() { if !l.iter().any(|x| x["id"] == s["id"]) { l.push(s.clone()); } }
        if l.len() == before || before > 5000 { break; }
        v["next"] = m["next"].clone();
    }
    Ok(v)
}
/// The next hundred songs of a long playlist.
pub async fn music_more(app: &App, token: &str) -> Result<Value> {
    let v = call(app, true, "browse", json!({ "continuation": token })).await?;
    let songs: Vec<Value> = music_items(&v).into_iter().filter(|x| x["kind"] == "song").collect();
    let next = if songs.is_empty() { None } else { token_in(&v) };
    Ok(json!({ "songs": songs, "next": next }))
}
/// Its header and the first hundred songs (or shelves, for an artist).
pub async fn music_part(app: &App, id: &str) -> Result<Value> {
    let bid = if id.starts_with("PL") || id.starts_with("RD") || id.starts_with("OLAK") { format!("VL{id}") } else { id.to_string() };
    let v = call(app, true, "browse", json!({ "browseId": bid })).await?;
    let header = find(&v, "musicResponsiveHeaderRenderer").or_else(|| find(&v, "musicDetailHeaderRenderer")).or_else(|| find(&v, "musicImmersiveHeaderRenderer")).or_else(|| find(&v, "musicVisualHeaderRenderer")).cloned().unwrap_or(Value::Null);
    let thumb = best_thumb(find(&header["thumbnail"], "thumbnail").or_else(|| find(&header, "thumbnail")).unwrap_or(&Value::Null));
    let songs: Vec<Value> = music_items(&v).into_iter().filter(|x| x["kind"] == "song").collect();
    let mut shelves = vec![];
    let mut cs = vec![];
    find_all(&v, "musicCarouselShelfRenderer", &mut cs);
    for s in cs { let l = music_items(&s["contents"]); if !l.is_empty() { shelves.push(json!({ "title": txt(&s["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]), "items": l })); } }
    // album songs often carry no picture of their own
    let songs: Vec<Value> = songs.into_iter().map(|mut s| { if s["thumb"].as_str().unwrap_or("").is_empty() { s["thumb"] = json!(thumb); } s }).collect();
    let subtitle = [txt(&header["straplineTextOne"]), txt(&header["subtitle"])].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    Ok(json!({ "id": id, "title": txt(&header["title"]), "subtitle": subtitle, "thumb": thumb, "songs": songs, "shelves": shelves, "next": more_songs(&v) }))
}

fn token_in(v: &Value) -> Option<String> { find(v, "continuationCommand").and_then(|c| c["token"].as_str()).map(String::from) }
/// Where the rest of a playlist's songs are (not the suggestions under it).
fn more_songs(v: &Value) -> Option<String> { find(v, "musicPlaylistShelfRenderer").and_then(token_in) }

/// Moods and genres: {"title", "params", "group"}.
pub async fn music_moods(app: &App) -> Result<Vec<Value>> {
    let v = call(app, true, "browse", json!({ "browseId": "FEmusic_moods_and_genres" })).await?;
    let mut gs = vec![];
    find_all(&v, "gridRenderer", &mut gs);
    let mut out = vec![];
    for (n, g) in gs.into_iter().enumerate() {
        let mut bs = vec![];
        find_all(&g["items"], "musicNavigationButtonRenderer", &mut bs);
        for b in bs {
            let (title, params) = (txt(&b["buttonText"]), find(&b["clickCommand"], "params").and_then(|p| p.as_str()).unwrap_or(""));
            // On top is "For you", the same ones again.
            if !title.is_empty() && !params.is_empty() && !out.iter().any(|x: &Value| x["title"] == title.as_str()) { out.push(json!({ "title": title, "params": params, "group": n })); }
        }
    }
    Ok(out)
}

/// The playlists of a mood or genre.
pub async fn music_mood(app: &App, params: &str) -> Result<Value> {
    let v = call(app, true, "browse", json!({ "browseId": "FEmusic_moods_and_genres_category", "params": params })).await?;
    let mut shelves = vec![];
    music_shelves(&v, &mut shelves);
    if shelves.is_empty() { let l = music_items(&v); if !l.is_empty() { shelves.push(json!({ "title": "Playlists", "items": l })); } }
    Ok(json!({ "shelves": shelves }))
}

/// What the signed-in account keeps on YouTube Music, and the shelves YouTube Music makes for it.
pub async fn music_account(app: &App) -> Result<Value> {
    if !has_account(app, true) { return Ok(json!({ "signed_in": false })); }
    // The lists come 25 at a time.
    let list = |id: &'static str| async move {
        let Ok(mut v) = call(app, true, "browse", json!({ "browseId": id })).await else { return vec![] };
        let mut all = music_items(&v);
        for _ in 0..7 {
            let Some(t) = find(&v, "nextContinuationData").and_then(|c| c["continuation"].as_str()).map(String::from) else { break };
            let Ok(n) = call_q(app, true, "browse", &format!("&ctoken={t}&continuation={t}&type=next"), json!({})).await else { break };
            let l: Vec<Value> = music_items(&n).into_iter().filter(|x| !all.iter().any(|a| a["id"] == x["id"])).collect();
            if l.is_empty() { break; }
            all.extend(l);
            v = n;
        }
        all
    };
    let (playlists, albums, artists, home) = tokio::join!(
        list("FEmusic_liked_playlists"), list("FEmusic_liked_albums"), list("FEmusic_library_corpus_track_artists"),
        call(app, true, "browse", json!({ "browseId": "FEmusic_home" })),
    );
    let mut shelves = vec![];
    if let Ok(h) = home { music_shelves(&h, &mut shelves); }
    let kind = |l: Vec<Value>, k: &str| l.into_iter().filter(|x| x["kind"] == k).collect::<Vec<_>>();
    Ok(json!({ "signed_in": true, "playlists": kind(playlists, "playlist"), "albums": kind(albums, "album"), "artists": kind(artists, "artist"), "shelves": shelves }))
}

/// "Up next" for a song: YouTube Music's radio mix, so music keeps playing like in the app.
pub async fn music_radio(app: &App, video_id: &str) -> Result<Vec<Value>> {
    let v = call(app, true, "next", json!({ "videoId": video_id, "playlistId": format!("RDAMVM{video_id}"), "isAudioOnly": true, "enablePersistentPlaylistPanel": true })).await?;
    let mut rs = vec![];
    find_all(&v, "playlistPanelVideoRenderer", &mut rs);
    Ok(rs.into_iter().filter_map(|r| {
        let id = r["videoId"].as_str()?;
        let runs = r["longBylineText"]["runs"].as_array().cloned().unwrap_or_default();
        let parts: Vec<String> = runs.iter().filter_map(|x| x["text"].as_str()).collect::<Vec<_>>().join("").split(" • ").map(String::from).collect();
        Some(json!({ "kind": "song", "id": id, "title": txt(&r["title"]), "artist": parts.first().cloned().unwrap_or_else(|| txt(&r["shortBylineText"])), "album": parts.get(1).cloned().unwrap_or_default(), "duration": txt(&r["lengthText"]), "thumb": best_thumb(&r["thumbnail"]) }))
    }).collect())
}

pub async fn music_search(app: &App, q: &str, filter: &str) -> Result<Vec<Value>> {
    let params = match filter { "albums" => "EgWKAQIYAWoKEAoQAxAEEAkQBQ==", "artists" => "EgWKAQIgAWoKEAoQAxAEEAkQBQ==", "playlists" => "EgWKAQIoAWoKEAoQAxAEEAkQBQ==", "videos" => "EgWKAQIQAWoKEAoQAxAEEAkQBQ==", _ => "EgWKAQIIAWoKEAoQAxAEEAkQBQ==" };
    let v = call(app, true, "search", json!({ "query": q, "params": params })).await?;
    Ok(music_items(&v))
}

#[allow(dead_code)]
fn _keep(_: Map<String, Value>) {}

#[cfg(test)]
mod tests {
    #[test]
    fn search_filters() {
        assert_eq!(super::search_params("videos", "", "", ""), "EgIQAQ==");
        assert_eq!(super::search_params("channels", "", "", ""), "EgIQAg==");
        assert_eq!(super::search_params("", "", "", ""), "");
        // newest first, this week, over 20 minutes, videos: the same as on youtube.com
        assert_eq!(super::search_params("videos", "new", "week", "long"), "CAISBggDEAEYAg==");
    }
    #[tokio::test]
    async fn subtitles() {
        let d = std::env::temp_dir().join(format!("lumen-caps-{}", std::process::id()));
        let app = crate::boot(d.clone(), 0).await.unwrap().0;
        let v = serde_json::json!({ "captions": { "playerCaptionsTracklistRenderer": { "captionTracks": [
            { "baseUrl": "https://www.youtube.com/api/timedtext?v=a&lang=ja&kind=asr", "languageCode": "ja", "kind": "asr", "name": { "simpleText": "Japanese (auto-generated)" }, "isTranslatable": true },
            { "baseUrl": "https://www.youtube.com/api/timedtext?v=a&lang=fr", "languageCode": "fr", "name": { "runs": [{ "text": "French" }] }, "isTranslatable": true } ] } } });
        let st = serde_json::json!({ "captions": super::captions_in(&v) });
        let l = super::captions(&app, &st);
        let l: Vec<(&str, &str, bool)> = l.as_array().unwrap().iter().map(|c| (c["key"].as_str().unwrap(), c["lang"].as_str().unwrap(), c["from"].is_string())).collect();
        assert_eq!(l, vec![("0", "fr", false), ("1", "ja", false), ("0.en", "en", true)], "the maker's own first, English translated from it");
        assert!(super::caption(&app, "../../etc/pa", "0").await.is_err());
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn listening_to_a_video_is_not_music() {
        let app = crate::test_app();
        let add = |v: Value| { let i = item_for(&app, &v).unwrap(); app.db.touch_played(i); i };
        add(json!({ "id": "vid00000001", "title": "A talk", "channel": "C", "thumb": "https://i.ytimg.com/vi/vid00000001/hq.jpg" }));
        add(json!({ "id": "vid00000001", "title": "A talk", "channel": "C", "thumb": "https://i.ytimg.com/vi/vid00000001/hq.jpg", "audio": true }));
        add(json!({ "id": "song0000001", "title": "A song", "artist": "S", "album": "", "thumb": "https://lh3.googleusercontent.com/x", "audio": true }));
        add(json!({ "id": "song0000002", "title": "A music video", "artist": "S", "thumb": "https://i.ytimg.com/vi/song0000002/hq.jpg", "audio": true }));
        videos_out_of_music(&app);
        let mut l: Vec<String> = music_recent(&app, 10).iter().map(|v| v["title"].as_str().unwrap().to_string()).collect();
        l.sort();
        assert_eq!(l, ["A music video", "A song"]);
        assert_eq!(history(&app, 10).len(), 1, "it stays in YouTube's history");
    }

    #[test]
    fn listen_again_has_every_song_once() {
        let app = crate::test_app();
        let sid = app.db.upsert_source("lumen:songs", "Songs", "music", "").unwrap();
        let (own, _) = app.db.insert_item(sid, &crate::db::Entry { url: "file:/m/a.mp3".into(), title: "Copper".into(), uploader: "The Low Tide".into(), ..Default::default() }).unwrap();
        app.db.conn().execute("UPDATE items SET section='music', last_played=50 WHERE id=?1", [own]).unwrap();
        for (id, t, at) in [("song0000001", "Copper", 60), ("song0000002", "copper ", 40), ("song0000003", "Saltwater", 30)] {
            let i = item_for(&app, &json!({ "id": id, "title": t, "artist": "The Low Tide & Friends", "thumb": "https://lh3.googleusercontent.com/x", "audio": true })).unwrap();
            app.db.conn().execute("UPDATE items SET last_played=?2 WHERE id=?1", [i, at]).unwrap();
        }
        let (alone, _) = app.db.insert_item(sid, &crate::db::Entry { url: "file:/m/b.mp3".into(), title: "Mine".into(), ..Default::default() }).unwrap();
        app.db.conn().execute("UPDATE items SET section='music', last_played=35 WHERE id=?1", [alone]).unwrap();
        let l: Vec<String> = listen_again(&app, 12).iter().map(|v| v["title"].as_str().unwrap().to_string()).collect();
        assert_eq!(l, ["Copper", "Mine", "Saltwater"]);
    }

    #[test]
    fn picks_a_size_that_fits() {
        let v: Vec<serde_json::Value> = [(2160, 12_000_000u64), (1080, 3_000_000), (720, 1_500_000), (480, 700_000), (360, 400_000), (144, 80_000)].iter().map(|(h, r)| serde_json::json!({ "h": h, "rate": r })).collect();
        let p = |want, pref, screen, smooth, speed| super::pick(&v, 130_000, want, pref, screen, smooth, speed).unwrap()["h"].as_u64().unwrap();
        assert_eq!(p(None, 1080, 0, 0, 0), 1080, "nothing known: what you prefer");
        assert_eq!(p(None, 2160, 1080, 0, 0), 1080, "no more than the screen shows");
        assert_eq!(p(None, 1080, 720, 0, 50_000_000), 720);
        assert_eq!(p(None, 1080, 1080, 0, 2_500_000), 720, "a slower connection");
        assert_eq!(p(None, 1080, 1080, 0, 300_000), 360, "very slow: still something you can watch");
        assert_eq!(p(None, 1080, 1080, 480, 50_000_000), 480, "the phone couldn't keep up with more");
        assert_eq!(p(Some(2160), 1080, 720, 480, 300_000), 2160, "picked by you");
        assert_eq!(p(Some(100), 1080, 0, 0, 0), 144);
    }

    use super::*;

    #[tokio::test]
    async fn songs_list_has_what_you_played() {
        let dir = std::env::temp_dir().join(format!("lumen-songs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = crate::boot(dir.clone(), 0).await.unwrap().0;
        let song = |id: &str| json!({ "id": id, "title": id, "artist": "A", "audio": true });
        let (played, looked) = (item_for(&app, &song("aaaaaaaaaa1")).unwrap(), item_for(&app, &song("aaaaaaaaaa2")).unwrap());
        let video = item_for(&app, &json!({ "id": "bbbbbbbbbb1", "title": "video" })).unwrap();
        app.db.touch_played(played);
        app.db.touch_played(video);
        let ids = |app: &App| app.db.music_items("", 50).iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(&app), vec![played], "not the video, nor a song that was only looked at ({looked})");
        // Saved in the library as well: shown once, and removing it removes both.
        let src = app.db.upsert_source("lumen:songs", "Songs", "playlist", "").unwrap();
        let (saved, _) = app.db.insert_item(src, &crate::db::Entry { url: "https://www.youtube.com/watch?v=aaaaaaaaaa1".into(), title: "x".into(), audio: true, ..Default::default() }).unwrap();
        app.db.conn().execute("UPDATE items SET section='music' WHERE id=?1", rusqlite::params![saved]).unwrap();
        assert_eq!(ids(&app), vec![saved]);
        forget_song(&app, saved).unwrap();
        assert!(ids(&app).is_empty());
        assert!(app.db.item(saved).is_some(), "it stays in playlists");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ids_from_links() {
        assert_eq!(video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id("https://youtu.be/dQw4w9WgXcQ?si=x").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id("https://youtube.com/shorts/dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id("https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RD").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id("https://www.youtube.com/live/dQw4w9WgXcQ?feature=share").as_deref(), Some("dQw4w9WgXcQ"));
        assert!(video_id("https://example.com/watch?v=dQw4w9WgXcQ").is_none());
    }

    #[test]
    fn reads_renderers_and_skips_ads() {
        let v = json!({ "contents": [
            { "adSlotRenderer": { "videoRenderer": { "videoId": "AAAAAAAAAAA", "title": { "runs": [{ "text": "an ad" }] } } } },
            { "videoRenderer": { "videoId": "dQw4w9WgXcQ", "title": { "runs": [{ "text": "Song" }] }, "lengthText": { "simpleText": "3:33" },
                "longBylineText": { "runs": [{ "text": "Rick", "navigationEndpoint": { "browseEndpoint": { "browseId": "UCabc" } } }] },
                "shortViewCountText": { "simpleText": "1.6B views" }, "publishedTimeText": { "simpleText": "15 years ago" } } },
            { "lockupViewModel": { "contentId": "BBBBBBBBBBB", "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                "metadata": { "lockupMetadataViewModel": { "title": { "content": "Next" }, "metadata": { "contentMetadataViewModel": { "metadataRows": [
                    { "metadataParts": [{ "text": { "content": "Chan" } }] }, { "metadataParts": [{ "text": { "content": "2K views" } }, { "text": { "content": "1 day ago" } }] }] } } } },
                "contentImage": { "thumbnailViewModel": { "image": { "sources": [{ "url": "https://i.ytimg.com/vi/BBBBBBBBBBB/hqdefault.jpg", "width": 480 }] },
                    "overlays": [{ "thumbnailOverlayBadgeViewModel": { "thumbnailBadges": [{ "thumbnailBadgeViewModel": { "text": "10:00" } }] } }] } } } },
            { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "TOKEN" } } } },
        ]});
        let p = page(&v);
        let it = p["items"].as_array().unwrap();
        assert_eq!(it.len(), 2, "{it:?}");
        assert_eq!(it[0]["id"], "dQw4w9WgXcQ");
        assert_eq!(it[0]["channel_id"], "UCabc");
        assert_eq!(it[0]["duration"], "3:33");
        assert_eq!(it[1]["title"], "Next");
        assert_eq!(it[1]["duration"], "10:00");
        assert_eq!(it[1]["views"], "2K views");
        assert_eq!(p["next"], "TOKEN");
    }

    #[test]
    fn waits_as_long_as_the_ad() {
        let ad = |x: Value| json!({ "instreamVideoAdRenderer": x });
        let v = json!({ "adPlacements": [
            { "adPlacementRenderer": { "config": { "adPlacementConfig": { "kind": "AD_PLACEMENT_KIND_START" } }, "renderer": { "linearAdSequenceRenderer": { "linearAds": [ad(json!({ "skipOffsetMilliseconds": 5000 })), ad(json!({ "playerVars": "a=1&length_seconds=6&b=2" }))] } } } },
            { "adPlacementRenderer": { "config": { "adPlacementConfig": { "kind": "AD_PLACEMENT_KIND_MILLISECONDS" } }, "renderer": ad(json!({ "skipOffsetMilliseconds": 9000 })) } }] });
        assert_eq!(ad_seconds(&v), 11.0);
        assert_eq!(ad_seconds(&json!({})), 0.0);
    }

    #[test]
    fn feed_dates() {
    }

    /// The relay serves any byte range, fetching from the host in small pieces.
    #[tokio::test]
    async fn relay_serves_ranges_in_pieces() {
        use axum::http::{header, HeaderMap, StatusCode};
        use axum::response::IntoResponse;
        // a fake video host that answers Range requests (and nothing else)
        let data: std::sync::Arc<Vec<u8>> = std::sync::Arc::new((0..9_500_000u32).map(|i| (i % 251) as u8).collect());
        let d2 = data.clone();
        let host = axum::Router::new().route("/v", axum::routing::get(move |h: HeaderMap| {
            let d = d2.clone();
            async move {
                let Some(r) = h.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|r| r.strip_prefix("bytes=")) else { return StatusCode::FORBIDDEN.into_response() };
                let (a, b) = r.split_once('-').unwrap();
                let a: usize = a.parse().unwrap();
                let b: usize = b.parse::<usize>().unwrap_or(d.len() - 1).min(d.len() - 1);
                assert!(b - a < 4 << 20, "pieces stay small");
                let mut resp = d[a..=b].to_vec().into_response();
                *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
                resp.headers_mut().insert(header::CONTENT_RANGE, format!("bytes {a}-{b}/{}", d.len()).parse().unwrap());
                resp
            }
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(l, host).await.unwrap() });
        let dir = std::env::temp_dir().join(format!("lumen-relay-{}", std::process::id()));
        let (app, _) = crate::boot(dir, 0).await.expect("engine");
        let tok = "t".repeat(32);
        PROXY.lock().insert(tok.clone(), Proxied { url: format!("http://127.0.0.1:{port}/v?clen={}&mime=video%2Fmp4", data.len()), ua: "x".into(), made: Since::now(), of: None });
        async fn body(r: axum::response::Response) -> Vec<u8> { axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap().to_vec() }
        let whole = proxy_serve(&app, &tok, None).await;
        assert_eq!(whole.status(), StatusCode::OK);
        assert_eq!(whole.headers()[header::CONTENT_TYPE], "video/mp4");
        assert_eq!(body(whole).await, *data);
        let part = proxy_serve(&app, &tok, Some("bytes=5000000-")).await;
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.headers()[header::CONTENT_RANGE], format!("bytes 5000000-{}/{}", data.len() - 1, data.len()).as_str());
        assert_eq!(body(part).await, data[5_000_000..]);
        let mid = proxy_serve(&app, &tok, Some("bytes=10-19")).await;
        assert_eq!(body(mid).await, data[10..20]);
        assert_eq!(proxy_serve(&app, &tok, Some("bytes=99999999-")).await.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(proxy_serve(&app, "nope", None).await.status(), StatusCode::NOT_FOUND);
        // A refused link is an error for the player, not an empty file.
        let no = "n".repeat(32);
        PROXY.lock().insert(no.clone(), Proxied { url: format!("http://127.0.0.1:{port}/gone?clen=5000"), ua: "x".into(), made: Since::now(), of: None });
        assert_eq!(proxy_serve(&app, &no, Some("bytes=0-")).await.status(), StatusCode::BAD_GATEWAY);
        // A link counts as working when it gives a real file, from the start and from the middle.
        let link = |u: String| json!({ "audio": u, "live": false });
        assert_eq!(opens(&app, &link(format!("http://127.0.0.1:{port}/v?clen={}", data.len())), "x").await, Err("not a video".into()));
        assert!(opens(&app, &link(format!("http://127.0.0.1:{port}/gone?clen=5000")), "x").await.is_err());
    }

    #[test]
    fn refusals() {
        assert!(is_robot("Sign in to confirm you’re not a bot"));
        assert!(!is_robot("Sign in to confirm your age"));
        assert!(!is_robot("Video unavailable"));
        assert!(is_media(b"\0\0\0\x18ftypdash\0") && is_media(&[0x1a, 0x45, 0xdf, 0xa3, 1]) && !is_media(b"<html>") && !is_media(b""));
    }

    /// Talks to the real YouTube; run with LUMEN_LIVE_YT=1 (the CI does, on GitHub's machines).
    #[tokio::test]
    async fn live_youtube() {
        if std::env::var("LUMEN_LIVE_YT").is_err() { return; }
        let dir = std::env::temp_dir().join(format!("lumen-yt-{}", std::process::id()));
        let (app, _) = crate::boot(dir, 0).await.expect("engine");
        let report = |name: &str, r: &Result<Value>, f: &dyn Fn(&Value) -> String| match r {
            Ok(v) => println!("YT-LIVE {name}: OK {}", f(v)),
            Err(e) => println!("YT-LIVE {name}: FAIL {e:#}"),
        };
        let n = |v: &Value| v["items"].as_array().map(|a| a.len()).unwrap_or(0);
        // Music: moods, one mood's playlists, a long playlist, an artist's albums.
        let moods = music_moods(&app).await;
        println!("YT-LIVE music moods: {}", match &moods { Ok(l) => format!("OK {} ({})", l.len(), l.iter().take(40).map(|m| format!("{}:{}", m["group"], m["title"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(", ")), Err(e) => format!("FAIL {e:#}") });
        if let Some(m) = moods.ok().and_then(|l| l.into_iter().find(|m| m["title"] == "Chill").or(None)) {
            let r = music_mood(&app, m["params"].as_str().unwrap_or("")).await;
            report("music mood", &r, &|v| v["shelves"].as_array().into_iter().flatten().map(|s| format!("{} ({})", s["title"].as_str().unwrap_or(""), s["items"].as_array().map(|a| a.len()).unwrap_or(0))).collect::<Vec<_>>().join(", "));
            if let Some(id) = r.ok().and_then(|v| v["shelves"][0]["items"][0]["id"].as_str().map(String::from)) { report("music mood playlist", &music_browse(&app, &id).await, &|v| format!("{} songs in {}", v["songs"].as_array().map(|a| a.len()).unwrap_or(0), v["title"])); }
        }
        crate::taste::change(&app, "like", "Daft Punk");
        let a = crate::collection::artists(&app).await;
        println!("YT-LIVE music artists: {}", json!(a).to_string().chars().take(300).collect::<String>());
        report("music albums", &crate::collection::albums(&app, true).await.map(|l| json!(l)), &|v| v.as_array().into_iter().flatten().take(8).map(|x| format!("{} [{}]", x["title"].as_str().unwrap_or(""), x["artist"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(", "));
        // The clients whose links have a puzzle, with YouTube's script of today: is each edition there, does it still have
        // both functions, and do the links open? (The account's edition can only be tried without its links here.)
        for e in [Edition::Tv, Edition::Tcl] {
            let made = async {
                let p = ytjs::player(&app, e).await?;
                let mut a = json!({ "streamingData": { "adaptiveFormats": [{ "signatureCipher": "s=AOq0QJ8wRgIhAKtest1234567890abcdefghijklmnopqrstuvwxyzABCDEFGH&sp=sig&url=https%3A%2F%2Fx.googlevideo.com%2Fvideoplayback%3Fn%3DZdZIqFPQK-Ty8wId" }] } });
                ytjs::unlock(&app, &p, &mut a).await?;
                anyhow::Ok((p.sts, a["streamingData"]["adaptiveFormats"][0]["url"].as_str().unwrap_or("not solved").to_string()))
            }.await;
            match made { Ok((sts, u)) => println!("YT-LIVE script {e:?}: OK, version {sts}, {u}"), Err(x) => println!("YT-LIVE script {e:?}: FAIL {x:#}") }
        }
        let tv = PLAYER_CLIENTS.iter().position(|c| c.js.is_some() && !c.account).unwrap();
        for id in ["dQw4w9WgXcQ", "jNQXAC9IVRw"] {
            match ask(&app, tv, id, false).await {
                Ok(Answer::Works(v)) => println!("YT-LIVE as TV {id}: OK sizes {:?}", v["videos"].as_array().map(|a| a.iter().map(|x| x["h"].as_u64().unwrap_or(0)).collect::<Vec<_>>())),
                Ok(Answer::Later(at, _)) => println!("YT-LIVE as TV {id}: opens in {} s", at.saturating_duration_since(Instant::now()).as_secs()),
                Err(e) => println!("YT-LIVE as TV {id}: FAIL {e:#}"),
            }
        }
        let s = search(&app, "lofi hip hop", "videos", Default::default(), None).await;
        report("search", &s, &|v| format!("{} items, first {:?}, next {}", n(v), v["items"][0]["title"], v["next"].is_string()));
        if let Ok(v) = &s { if let Some(t) = v["next"].as_str() { let m = search(&app, "lofi hip hop", "videos", Default::default(), Some(t)).await; report("search page 2", &m, &|v| format!("{} items", n(v))); } }
        let w = watch_next(&app, "dQw4w9WgXcQ").await;
        report("watch page", &w, &|v| format!("title {:?} channel {:?} views {:?} related {}", v["title"], v["channel"], v["views"], v["related"].as_array().map(|a| a.len()).unwrap_or(0)));
        // comments, search in an order, subtitles (also translated), the small pictures, and the lists made by viewers
        let ct = w.as_ref().ok().and_then(|v| v["comments"].as_str().map(String::from));
        match ct { None => println!("YT-LIVE comments: FAIL no way to ask"), Some(t) => {
            let c = crate::ytmore::comments(&app, &t).await;
            report("comments", &c, &|v| format!("{} of {:?}, first {:?} by {:?}, {} answers, next {}, newest {}", n(v), v["count"], v["items"][0]["text"].as_str().map(|t| t.chars().take(40).collect::<String>()), v["items"][0]["by"], v["items"][0]["answers"], v["next"].is_string(), v["newest"].is_string()));
            if let Some(m) = c.ok().and_then(|v| v["items"].as_array()?.iter().find_map(|x| x["more"].as_str().map(String::from))) { report("answers", &crate::ytmore::comments(&app, &m).await, &|v| format!("{} answers", n(v))); }
        } }
        report("search new, this week, long", &search(&app, "lofi hip hop", "videos", ("new", "week", "long"), None).await, &|v| format!("{} items: {}", n(v), v["items"].as_array().into_iter().flatten().take(5).map(|x| format!("{} {}", x["published"], x["duration"])).collect::<Vec<_>>().join(", ")));
        if let Ok(st) = stream(&app, "dQw4w9WgXcQ", false).await {
            let l = captions(&app, &st);
            println!("YT-LIVE subtitles: {} of them; sheets {}", l.as_array().map_or(0, |a| a.len()), st["sheets"].to_string().chars().take(160).collect::<String>());
            for k in ["0", "0.nl"] { match caption(&app, "dQw4w9WgXcQ", k).await { Ok(p) => println!("YT-LIVE subtitle {k}: OK {} bytes", std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)), Err(e) => println!("YT-LIVE subtitle {k}: FAIL {e:#}") } }
        }
        println!("YT-LIVE calm: {} dislikes {:?}", crate::ytmore::calm(&app, "dQw4w9WgXcQ", "Rick Astley - Never Gonna Give You Up").await, crate::ytmore::dislikes(&app, "dQw4w9WgXcQ").await);
        crate::skip::live(&app).await;
        crate::reading::live(&app).await;
        crate::story::live(&app).await;
        let c = channel(&app, "UCuAXFkgsw1L7xaCfnd5JJOw", "videos", None).await;
        report("channel", &c, &|v| format!("{:?} {} items subs {:?}", v["title"], n(v), v["subs"]));
        let f = channel_feed(&app, "UCuAXFkgsw1L7xaCfnd5JJOw").await.map(|l| json!({ "items": l }));
        report("channel feed", &f, &|v| format!("{} items", n(v)));
        let p = playlist(&app, "PLFgquLnL59alCl_2TQvOiD5Vgm1hCaGSI", None).await;
        report("playlist", &p, &|v| format!("{:?} {} items", v["title"], n(v)));
        let t0 = Instant::now();
        let st = stream(&app, "dQw4w9WgXcQ", false).await;
        report("stream", &st, &|v| format!("client {} sizes {:?} audio {} in {:?}", v["client"], v["videos"].as_array().map(|a| a.iter().map(|x| x["h"].as_u64().unwrap_or(0)).collect::<Vec<_>>()), v["audio"].is_string(), t0.elapsed()));
        let t0 = Instant::now();
        let st = stream(&app, "dQw4w9WgXcQ", true).await;
        report("stream audio", &st, &|v| format!("client {} audio {} in {:?}", v["client"], v["audio"].is_string(), t0.elapsed()));
        for c in test_play(&app, "jNQXAC9IVRw").await { println!("YT-LIVE client {}: {} in {:.1} s", c["name"], c["result"], c["secs"].as_f64().unwrap_or(0.0)); }
        // a video that has skips: any id under a common hash prefix
        let raw: Value = match app.http.get("https://sponsor.ajay.app/api/skipSegments/a1b2?categories=%5B%22sponsor%22%2C%22selfpromo%22%2C%22interaction%22%5D").timeout(Duration::from_secs(8)).send().await {
            Ok(r) => r.json().await.unwrap_or(Value::Null), Err(e) => { println!("YT-LIVE sponsorblock: FAIL {e}"); Value::Null }
        };
        if let Some(vid) = raw.as_array().and_then(|a| a.first()).and_then(|v| v["videoID"].as_str()) {
            let sb = sponsor_segments(&app, vid).await;
            println!("YT-LIVE sponsorblock {vid}: {} segments: {}", sb.as_array().map(|a| a.len()).unwrap_or(0), sb.to_string().chars().take(200).collect::<String>());
        } else { println!("YT-LIVE sponsorblock: no sample ({})", raw.to_string().chars().take(100).collect::<String>()); }
        let h = home(&app, None).await;
        report("home (signed out)", &h, &|v| format!("{} items", n(v)));
        if let Ok(st) = stream(&app, "dQw4w9WgXcQ", true).await {
            let link = proxied(&app, st["audio"].as_str().unwrap_or(""), st["ua"].as_str().unwrap_or(""), None);
            let tok = link.rsplit('/').next().unwrap_or("").to_string();
            let t0 = std::time::Instant::now();
            let r = proxy_serve(&app, &tok, Some("bytes=0-")).await;
            let status = r.status();
            let n = axum::body::to_bytes(r.into_body(), usize::MAX).await.map(|b| b.len()).unwrap_or(0);
            println!("YT-LIVE relay: status {status} {n} bytes in {:?}", t0.elapsed());
        }
        let mh = music_home(&app, None).await;
        report("music home", &mh, &|v| format!("{} shelves: {:?}", v["shelves"].as_array().map(|a| a.len()).unwrap_or(0), v["shelves"].as_array().map(|a| a.iter().map(|s| s["title"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>())));
        if let Ok(m) = &mh {
            if let Some(a) = m["shelves"].as_array().into_iter().flatten().flat_map(|s| s["items"].as_array().cloned().unwrap_or_default()).find(|x| x["kind"] == "album" || x["kind"] == "playlist") {
                let b = music_browse(&app, a["id"].as_str().unwrap_or("")).await;
                report("music album/playlist", &b, &|v| format!("{:?} {} songs", v["title"], v["songs"].as_array().map(|a| a.len()).unwrap_or(0)));
            }
        }
        let r = music_radio(&app, "dQw4w9WgXcQ").await.map(|l| json!({ "items": l }));
        report("music radio", &r, &|v| format!("{} songs, first {:?}", n(v), v["items"][0]["title"]));
        let ms = music_search(&app, "daft punk", "songs").await.map(|l| json!({ "items": l }));
        report("music search", &ms, &|v| format!("{} items, first {:?} by {:?}", n(v), v["items"][0]["title"], v["items"][0]["artist"]));
        let sg = suggestions(&app, "minecr").await.map(|l| json!({ "items": l }));
        report("suggestions", &sg, &|v| format!("{:?}", v["items"]));
    }
}

// ------------------------------------------------------------------ playback through the engine
//
// The player doesn't open YouTube's addresses itself: on some phones and networks those requests
// are refused (the link is tied to the network address that asked for it, and a phone can reach
// YouTube both by IPv4 and IPv6), and YouTube slows down one long request. The engine asked for
// the link, so it fetches the file in pieces and hands it to the player over the phone's own
// loopback address. Only links the engine made are served: each gets a random token.

struct Proxied {
    url: String, ua: String, made: Since,
    /// The video, and whether it was looked up for sound only and is its sound: to get a new link when this one is
    /// refused (links only work on the network that asked for them, e.g. not after going from Wi-Fi to mobile data).
    of: Option<(String, bool, bool)>,
}

/// A new link to exactly the same file, if YouTube has one.
pub(crate) async fn renew(app: &App, old: &str, of: &Option<(String, bool, bool)>) -> Option<(String, String)> {
    let (id, audio_only, sound) = of.as_ref()?;
    forget(id);
    let v = stream(app, id, *audio_only).await.ok()?;
    let links: Vec<&str> = if *sound { v["audio"].as_str().into_iter().chain(v["sounds"].as_array().into_iter().flatten().filter_map(|x| x["url"].as_str())).collect() } else { v["videos"].as_array().into_iter().flatten().filter_map(|x| x["url"].as_str()).collect() };
    let url = links.into_iter().find(|url| ["itag", "clen"].iter().all(|k| param(url, k) == param(old, k)))?;
    Some((url.to_string(), v["ua"].as_str().unwrap_or("").to_string()))
}

static PROXY: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<String, Proxied>>> = std::sync::LazyLock::new(Default::default);

/// A loopback address for a YouTube stream link, for the player.
pub fn proxied(app: &App, url: &str, ua: &str, of: Option<(String, bool, bool)>) -> String {
    let ours = url.starts_with("https://") || url.starts_with(&api_base("https://")); // (or the pretend YouTube of a test)
    if url.is_empty() || !ours || url.contains(".m3u8") || url.contains("/manifest/") { return url.to_string(); }
    let token = token();
    let mut m = PROXY.lock();
    m.retain(|_, p| p.made.elapsed() < Duration::from_secs(6 * 3600));
    m.insert(token.clone(), Proxied { url: url.to_string(), ua: ua.to_string(), made: Since::now(), of });
    app.here(&format!("/stream/yt/{token}"))
}

/// A name nobody can guess.
pub(crate) fn token() -> String { let mut seed = [0u8; 16]; getrandom_fill(&mut seed); seed.iter().map(|b| format!("{b:02x}")).collect() }
fn getrandom_fill(buf: &mut [u8]) {
    use std::io::Read;
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(buf)).is_ok() { return; }
    // fallback (Windows): hash of time + address
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let h = sha1_smol_like(&format!("{t}{:p}", buf));
    for (i, b) in buf.iter_mut().enumerate() { *b = h[i % h.len()]; }
}

fn sha1_smol_like(s: &str) -> Vec<u8> {
    use sha1::Digest;
    sha1::Sha1::digest(s.as_bytes()).to_vec()
}

pub(crate) fn param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let q = url.split_once('?')?.1;
    q.split('&').find_map(|kv| kv.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
}

/// A link that's being read, and how to get a new one when YouTube refuses it.
struct Link { app: App, token: String, url: String, ua: String, of: Option<(String, bool, bool)>, renewed: u8 }
impl Link {
    /// Asks for a part (a few times if needed). There's no limit on the time for the whole part: a slow connection may
    /// need minutes for it, and a paused video doesn't read.
    async fn get(&mut self, from: u64, to: u64) -> std::result::Result<reqwest::Response, String> {
        let mut tries = 0;
        loop {
            let w = device::Asking::start();
            let ask = crate::again::AsItIs::as_it_is(self.app.http.get(&self.url)).header("User-Agent", &self.ua).header("Range", format!("bytes={from}-{to}")).timeout(Duration::from_secs(6 * 3600)).send();
            let resp = tokio::time::timeout(Duration::from_secs(20), ask).await;
            drop(w);
            let why = match resp {
                Ok(Ok(r)) if r.status().is_success() => return Ok(r),
                Ok(Ok(r)) => {
                    let status = r.status();
                    if status.is_client_error() && self.renewed < 2 {
                        self.renewed += 1;
                        if let Some((url, ua)) = renew(&self.app, &self.url, &self.of).await {
                            if let Some(p) = PROXY.lock().get_mut(&self.token) { p.url = url.clone(); p.ua = ua.clone(); }
                            (self.url, self.ua) = (url, ua);
                            continue;
                        }
                    }
                    format!("YouTube refused it ({})", status.as_u16())
                }
                Ok(Err(e)) => e.without_url().to_string(),
                Err(_) => "YouTube didn't answer".into(),
            };
            tries += 1;
            if tries > 2 { return Err(why); }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }
}

/// Serves a proxied stream with Range support, fetching from YouTube in 4 MB pieces.
pub async fn proxy_serve(app: &App, token: &str, range: Option<&str>) -> axum::response::Response {
    use axum::http::{header, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    let Some((url, ua, of)) = PROXY.lock().get(token).map(|p| (p.url.clone(), p.ua.clone(), p.of.clone())) else { return StatusCode::NOT_FOUND.into_response() };
    // total size: from the link (clen) or by asking for one byte
    let mut total: Option<u64> = param(&url, "clen").and_then(|c| c.parse().ok());
    if total.is_none() {
        if let Ok(r) = crate::again::AsItIs::as_it_is(app.http.get(&url)).header("User-Agent", &ua).header("Range", "bytes=0-0").timeout(Duration::from_secs(15)).send().await {
            total = r.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit('/').next()).and_then(|t| t.parse().ok());
        }
    }
    let Some(total) = total.filter(|t| *t > 0) else { return (StatusCode::BAD_GATEWAY, "YouTube didn't say how big this is").into_response() };
    let (start, end) = match range.and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.split(',').next()) {
        Some(r) => {
            let (a, b) = r.split_once('-').unwrap_or((r, ""));
            match (a.trim().parse::<u64>().ok(), b.trim().parse::<u64>().ok()) {
                (Some(a), Some(b)) => (a, b.min(total - 1)),
                (Some(a), None) => (a, total - 1),
                (None, Some(n)) => (total.saturating_sub(n), total - 1), // the last n bytes
                _ => (0, total - 1),
            }
        }
        None => (0, total - 1),
    };
    if start >= total || start > end {
        let mut r = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        if let Ok(v) = HeaderValue::from_str(&format!("bytes */{total}")) { r.headers_mut().insert(header::CONTENT_RANGE, v); }
        return r;
    }
    let mime = param(&url, "mime").map(|m| m.replace("%2F", "/")).unwrap_or_else(|| "application/octet-stream".into());
    const PIECE: u64 = 4 << 20;
    let mut link = Link { app: app.clone(), token: token.to_string(), url, ua, of, renewed: 0 };
    // The first part comes in before the player gets an answer: when YouTube refuses, the player hears that, instead of
    // getting an empty file.
    let mut first = match link.get(start, (start + PIECE - 1).min(end)).await {
        Ok(r) => Some(r),
        Err(e) => return (StatusCode::BAD_GATEWAY, e).into_response(),
    };
    let (mut tx, rx) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        let mut pos = start;
        'pieces: while pos <= end {
            let last = (pos + PIECE - 1).min(end);
            let mut tries = 0;
            loop {
                let mut resp = match first.take() { Some(r) => r, None => match link.get(pos, last).await { Ok(r) => r, Err(_) => break 'pieces } };
                let mut got = 0u64;
                let mut broke = false;
                loop {
                    let w = device::Waiting::start();
                    let part = tokio::time::timeout(Duration::from_secs(20), resp.chunk()).await;
                    if let Ok(Ok(Some(b))) = &part { w.got(b.len()); } else { drop(w); }
                    match part.map_err(|_| ()).and_then(|r| r.map_err(|_| ())) {
                        Ok(Some(b)) => {
                            if tx.write_all(&b).await.is_err() { break 'pieces; } // the player stopped reading
                            got += b.len() as u64;
                        }
                        Ok(None) => break,
                        Err(_) => { broke = true; break; }
                    }
                }
                pos += got;
                if pos > last || (!broke && got > 0) { break; }
                // Something came in: the connection is slow or shaky, not gone.
                if got > 0 { tries = 0; } else { tries += 1; }
                if tries > 2 { break 'pieces; }
            }
        }
        let _ = tx.shutdown().await;
    });
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::with_capacity(rx, 256 * 1024));
    let mut r = axum::response::Response::new(body);
    *r.status_mut() = if range.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&mime) { h.insert(header::CONTENT_TYPE, v); }
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&(end - start + 1).to_string()) { h.insert(header::CONTENT_LENGTH, v); }
    if range.is_some() { if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) { h.insert(header::CONTENT_RANGE, v); } }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

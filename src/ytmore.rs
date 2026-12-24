//! More for YouTube videos: comments, Watch later (kept in Lumen), calmer titles and pictures (DeArrow), an estimate of
//! the dislikes (Return YouTube Dislike), and the small pictures you see while dragging through a video.
use crate::yt::{call, find, find_all, txt};
use crate::{api::R, App};
use anyhow::{anyhow, Result};
use axum::{extract::{Path, Query, State}, routing::get, Json, Router};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::{collections::HashMap, time::{Duration, Instant}};

// ---------------------------------------------------------------- comments

/// How to ask for the comments of a video, from its watch page.
pub fn comments_token(v: &Value) -> Option<String> {
    let mut s = vec![];
    find_all(v, "itemSectionRenderer", &mut s);
    let sec = s.into_iter().find(|s| s["sectionIdentifier"] == "comment-item-section" || s["targetId"] == "comments-section")?;
    find(&sec["contents"], "continuationCommand").and_then(|c| c["token"].as_str()).map(String::from)
}

fn token(v: &Value) -> Option<String> { find(v, "continuationCommand").and_then(|c| c["token"].as_str()).map(String::from) }

/// One page of comments or answers, in YouTube's order.
fn comments_in(v: &Value) -> Value {
    // What's in them comes apart from their order.
    let mut texts: HashMap<String, &Value> = HashMap::new();
    let mut ent = vec![]; find_all(v, "commentEntityPayload", &mut ent);
    for e in ent { if let Some(k) = e["key"].as_str() { texts.insert(k.into(), e); } if let Some(i) = e["properties"]["commentId"].as_str() { texts.insert(i.into(), e); } }
    let mut list: Vec<&Value> = vec![];
    let mut head = Value::Null;
    for ep in v["onResponseReceivedEndpoints"].as_array().into_iter().flatten() {
        for k in ["reloadContinuationItemsCommand", "appendContinuationItemsAction"] {
            for i in ep[k]["continuationItems"].as_array().into_iter().flatten() {
                if i["commentsHeaderRenderer"].is_object() { head = i["commentsHeaderRenderer"].clone(); } else { list.push(i); }
            }
        }
    }
    let (mut out, mut next) = (vec![], None);
    for i in list {
        if i["continuationItemRenderer"].is_object() { next = token(&i["continuationItemRenderer"]); continue; }
        let thread = &i["commentThreadRenderer"];
        let vm = if thread.is_object() { &thread["commentViewModel"] } else { &i["commentViewModel"] };
        let vm = if vm["commentViewModel"].is_object() { &vm["commentViewModel"] } else { vm };
        let Some(e) = ["commentKey", "commentId"].iter().find_map(|k| texts.get(vm[*k].as_str()?)) else { continue };
        let (p, a, t) = (&e["properties"], &e["author"], &e["toolbar"]);
        out.push(json!({
            "id": p["commentId"], "text": txt(&p["content"]), "when": p["publishedTime"],
            "by": a["displayName"], "photo": a["avatarThumbnailUrl"], "maker": a["isCreator"] == true,
            "likes": t["likeCountNotliked"].as_str().unwrap_or("").trim(), "answers": t["replyCount"].as_str().unwrap_or("").trim(),
            "pinned": !txt(&vm["pinnedText"]).is_empty(),
            "more": if thread["replies"].is_object() { token(&thread["replies"]) } else { None },
        }));
    }
    let sort: Vec<Option<String>> = head["sortMenu"]["sortFilterSubMenuRenderer"]["subMenuItems"].as_array().into_iter().flatten().map(token).collect();
    json!({ "items": out, "next": next, "count": txt(&head["countText"]), "top": sort.first(), "newest": sort.get(1) })
}

pub async fn comments(app: &App, next: &str) -> Result<Value> {
    let v = call(app, false, "next", json!({ "continuation": next })).await?;
    Ok(comments_in(&v))
}

// ---------------------------------------------------------------- Watch later

pub fn later(app: &App) -> Vec<Value> { app.db.kv("yt_later").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default() }
/// Newest first. `on`: added or taken off.
pub fn set_later(app: &App, v: &Value, on: bool) {
    let mut l = later(app);
    l.retain(|x| x["id"] != v["id"]);
    if on {
        let mut keep = json!({});
        for k in ["id", "kind", "title", "channel", "channel_id", "thumb", "duration", "views", "published"] { if !v[k].is_null() { keep[k] = v[k].clone(); } }
        if keep["kind"].is_null() { keep["kind"] = json!("video"); }
        l.insert(v["at"].as_u64().unwrap_or(0).min(l.len() as u64) as usize, keep);
        l.truncate(2000);
    }
    app.db.set_kv("yt_later", &serde_json::to_string(&l).unwrap_or_default());
}

// ---------------------------------------------------------------- calmer titles and pictures

fn hash4(id: &str) -> String { use sha2::{Digest, Sha256}; Sha256::digest(id.as_bytes()).iter().take(2).map(|b| format!("{b:02x}")).collect() }

/// "THIS IS INSANE!!!" → "This is insane!". Short words in capitals (NASA, PC) stay when the rest is written normally.
pub fn calm_words(t: &str) -> String {
    let words: Vec<&str> = t.split_whitespace().collect();
    let shouts = |w: &str| { let l: Vec<char> = w.chars().filter(|c| c.is_alphabetic()).collect(); l.len() >= 2 && l.iter().all(|c| c.is_uppercase()) };
    let long = words.iter().filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2).count();
    let loud = words.iter().filter(|w| shouts(w)).count();
    let all = long >= 2 && loud * 10 >= long * 7;
    let mut first = true;
    let out: Vec<String> = words.iter().map(|w| {
        let n = w.chars().filter(|c| c.is_alphabetic()).count();
        let keep = !shouts(w) || !(all || n >= 5) || w.chars().any(|c| c.is_ascii_digit());
        let r = if keep { w.to_string() } else {
            let low = w.to_lowercase();
            if first || !all || low == "i" || low.starts_with("i'") { let mut c = low.chars(); let mut up = false; let mut s = String::new(); for ch in c.by_ref() { if !up && ch.is_alphabetic() { s.extend(ch.to_uppercase()); up = true; } else { s.push(ch); } } s } else { low }
        };
        first = r.ends_with(['.', '!', '?', ':', '|', '-', '–', '—']);
        r
    }).collect();
    let mut s = out.join(" ");
    for (a, b) in [("!!", "!"), ("??", "?")] { while s.contains(a) { s = s.replace(a, b); } }
    s
}

/// The first one counts, unless people voted it down.
fn good(l: &Value) -> Option<&Value> { l.as_array()?.first().filter(|x| x["locked"] == true || x["votes"].as_i64().unwrap_or(0) >= 0) }

fn calm_from(b: &Value, id: &str, title: &str) -> Value {
    let t = good(&b["titles"]);
    let new = match t {
        Some(t) if t["original"] == true => title.to_string(),
        // (">" marks words whose capitals are meant)
        Some(t) => t["title"].as_str().unwrap_or("").replace('>', "").split_whitespace().collect::<Vec<_>>().join(" "),
        None => calm_words(title),
    };
    let pic = good(&b["thumbnails"]).filter(|p| p["original"] != true).and_then(|p| p["timestamp"].as_f64());
    json!({
        "title": if new.is_empty() || new == title { Value::Null } else { json!(new) },
        "thumb": pic.map(|t| format!("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID={id}&time={t}")),
    })
}

pub async fn calm(app: &App, id: &str, title: &str) -> Value {
    if !app.settings().calm_titles || crate::yt::video_id(&format!("https://youtu.be/{id}")).is_none() { return json!({}); }
    // Asked by the start of a scrambled number, so the service can't see which video it's about.
    static KNOWN: Mutex<Vec<(String, Instant, Value)>> = Mutex::new(Vec::new());
    let h = hash4(id);
    let had = { let mut k = KNOWN.lock(); k.retain(|x| x.1.elapsed() < Duration::from_secs(3600)); k.iter().find(|x| x.0 == h).map(|x| x.2.clone()) };
    let all = match had {
        Some(v) => v,
        None => {
            let url = format!("{}/api/branding/{h}", std::env::var("LUMEN_CALM_API").unwrap_or_else(|_| "https://sponsor.ajay.app".into()));
            // (404: nobody wrote one for any of these)
            let (v, sure) = match app.http.get(url).header("User-Agent", "Lumen").timeout(Duration::from_secs(5)).send().await {
                Ok(r) if r.status().is_success() => (r.json::<Value>().await.unwrap_or(json!({})), true),
                Ok(r) => (json!({}), r.status().as_u16() == 404),
                Err(_) => (json!({}), false),
            };
            if sure { let mut k = KNOWN.lock(); if k.len() > 500 { k.remove(0); } k.push((h, Instant::now(), v.clone())); }
            v
        }
    };
    calm_from(&all[id], id, title)
}

// ---------------------------------------------------------------- dislikes

pub fn short_count(n: u64) -> String {
    let f = |x: f64, s: &str| if x < 10.0 { format!("{x:.1}{s}").replace(".0", "") } else { format!("{x:.0}{s}") };
    if n >= 1_000_000 { f(n as f64 / 1e6, "M") } else if n >= 1000 { f(n as f64 / 1e3, "K") } else { n.to_string() }
}
pub async fn dislikes(app: &App, id: &str) -> Option<String> {
    if !app.settings().show_dislikes { return None; }
    let url = format!("{}/votes?videoId={id}", std::env::var("LUMEN_VOTES_API").unwrap_or_else(|_| "https://returnyoutubedislikeapi.com".into()));
    let v: Value = app.http.get(url).header("User-Agent", "Lumen").timeout(Duration::from_secs(6)).send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    v["dislikes"].as_u64().map(short_count)
}

// ---------------------------------------------------------------- pictures while dragging

/// YouTube's own small pictures of a video, many on one sheet: {url with "$M" for the sheet's number, w, h, cols, rows,
/// every (seconds), count}. The best size up to 180 wide.
pub fn sheets(v: &Value, dur: f64) -> Value {
    let s = &v["storyboards"];
    let Some(spec) = s["playerStoryboardSpecRenderer"]["spec"].as_str() else { return Value::Null };
    let mut p = spec.split('|');
    let Some(base) = p.next().filter(|b| b.starts_with("https://") || std::env::var("LUMEN_YT_API").is_ok_and(|m| b.starts_with(&m))) else { return Value::Null };
    let mut best = Value::Null;
    for (level, l) in p.enumerate() {
        let f: Vec<&str> = l.split('#').collect();
        if f.len() < 8 { continue; }
        let n = |i: usize| f[i].parse::<f64>().unwrap_or(0.0);
        let (w, h, count, cols, rows, ms) = (n(0), n(1), n(2), n(3), n(4), n(5));
        if w <= 0.0 || h <= 0.0 || count < 1.0 || cols < 1.0 || rows < 1.0 || w > 180.0 { continue; }
        let every = if ms > 0.0 { ms / 1000.0 } else if dur > 0.0 { dur / count } else { continue };
        let url = base.replace("$L", &level.to_string()).replace("$N", f[6]);
        best = json!({ "url": format!("{url}{}sigh={}", if url.contains('?') { "&" } else { "?" }, f[7]), "w": w, "h": h, "cols": cols, "rows": rows, "every": every, "count": count });
    }
    best
}

/// One picture of a video on this phone, near `t`: made once, kept small.
pub async fn frame(app: &App, id: i64, t: f64) -> Result<std::path::PathBuf> {
    let it = app.db.item(id).filter(|i| i.status == "done" && !i.file.is_empty()).ok_or_else(|| anyhow!("Not on this phone"))?;
    let t = (t.max(0.0) / 5.0).floor() * 5.0;
    let dir = app.data.join("peek");
    let f = dir.join(format!("{id}-{}.jpg", t as u64));
    if f.exists() { return Ok(f); }
    std::fs::create_dir_all(&dir)?;
    // Only the last few videos' pictures stay.
    static LAST: Mutex<i64> = Mutex::new(0);
    if std::mem::replace(&mut *LAST.lock(), id) != id { for x in std::fs::read_dir(&dir).into_iter().flatten().flatten() { if !x.file_name().to_string_lossy().starts_with(&format!("{id}-")) { let _ = std::fs::remove_file(x.path()); } } }
    let part = dir.join(format!("{id}-{}.part.jpg", t as u64));
    let mut c = crate::tools::cmd(&crate::media::tool(app, "ffmpeg"));
    c.args(["-v", "error", "-y", "-skip_frame", "nokey", "-ss", &format!("{t}"), "-i", &it.file, "-frames:v", "1", "-an", "-sn", "-vf", "scale=320:-2", "-q:v", "6"]).arg(&part);
    let o = tokio::time::timeout(Duration::from_secs(8), c.output()).await.map_err(|_| anyhow!("too slow"))??;
    if !o.status.success() || !part.exists() { return Err(anyhow!("no picture there")); }
    std::fs::rename(&part, &f)?;
    Ok(f)
}

pub fn routes() -> Router<App> {
    let q = |q: &HashMap<String, String>, k: &str| q.get(k).cloned().unwrap_or_default();
    Router::new()
        .route("/api/yt/comments", get(move |State(app): State<App>, Query(m): Query<HashMap<String, String>>| async move { let v: R = Ok(Json(comments(&app, &q(&m, "next")).await?)); v }))
        .route("/api/yt/later", get(|State(app): State<App>| async move { Json(json!({ "items": later(&app), "next": null })) }).post(|State(app): State<App>, Json(b): Json<Value>| async move { set_later(&app, &b["video"], b["on"] != false); Json(json!({ "ok": true })) }))
        .route("/api/yt/calm/{id}", get(move |State(app): State<App>, Path(id): Path<String>, Query(m): Query<HashMap<String, String>>| async move { Json(calm(&app, &id, &q(&m, "title")).await) }))
        .route("/api/yt/dislikes/{id}", get(|State(app): State<App>, Path(id): Path<String>| async move { Json(json!({ "dislikes": dislikes(&app, &id).await })) }))
        .route("/api/items/{id}/frame", get(|State(app): State<App>, Path(id): Path<i64>, Query(m): Query<HashMap<String, String>>| async move {
            use axum::response::IntoResponse;
            match frame(&app, id, m.get("t").and_then(|t| t.parse().ok()).unwrap_or(0.0)).await.and_then(|p| Ok(std::fs::read(p)?)) {
                Ok(b) => ([(axum::http::header::CONTENT_TYPE, "image/jpeg")], b).into_response(),
                Err(e) => (axum::http::StatusCode::NOT_FOUND, e.to_string()).into_response(),
            }
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calmer() {
        assert_eq!(calm_words("THIS IS INSANE!!!"), "This is insane!");
        assert_eq!(calm_words("I tried NASA food for 30 days"), "I tried NASA food for 30 days");
        assert_eq!(calm_words("He LITERALLY did it"), "He Literally did it");
        assert_eq!(calm_words("Quiet title"), "Quiet title");
        let b = json!({ "titles": [{ "title": "How >NASA makes food", "original": false, "votes": 0, "locked": false }], "thumbnails": [{ "timestamp": 12.5, "original": false, "votes": 1 }] });
        let c = calm_from(&b, "abcdefghijk", "YOU WON'T BELIEVE THIS");
        assert_eq!((c["title"].as_str(), c["thumb"].as_str()), (Some("How NASA makes food"), Some("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=abcdefghijk&time=12.5")));
        let down = json!({ "titles": [{ "title": "Nonsense", "original": false, "votes": -1, "locked": false }] });
        assert!(calm_from(&down, "abcdefghijk", "Fine as it is")["title"].is_null());
        assert_eq!((short_count(999), short_count(1234), short_count(45_600), short_count(2_000_000)), ("999".into(), "1.2K".into(), "46K".into(), "2M".into()));
    }
    #[test]
    fn small_pictures() {
        let v = json!({ "storyboards": { "playerStoryboardSpecRenderer": { "spec": "https://i.ytimg.com/sb/x/storyboard3_L$L/$N.jpg?sqp=abc|48#27#100#10#10#0#default#rsA|80#45#61#10#10#2000#M$M#rsB|160#90#61#5#5#2000#M$M#rsC|320#180#61#3#3#2000#M$M#rsD" } } });
        let s = sheets(&v, 120.0);
        assert_eq!(s["url"], "https://i.ytimg.com/sb/x/storyboard3_L2/M$M.jpg?sqp=abc&sigh=rsC");
        assert_eq!((s["w"].as_f64(), s["cols"].as_f64(), s["every"].as_f64()), (Some(160.0), Some(5.0), Some(2.0)));
        assert!(sheets(&json!({}), 1.0).is_null());
    }
    #[test]
    fn comments_page() {
        let v = json!({
            "onResponseReceivedEndpoints": [
                { "reloadContinuationItemsCommand": { "continuationItems": [{ "commentsHeaderRenderer": { "countText": { "runs": [{ "text": "12" }, { "text": " Comments" }] }, "sortMenu": { "sortFilterSubMenuRenderer": { "subMenuItems": [
                    { "serviceEndpoint": { "continuationCommand": { "token": "TOP" } } }, { "serviceEndpoint": { "continuationCommand": { "token": "NEW" } } }] } } } }] } },
                { "reloadContinuationItemsCommand": { "continuationItems": [
                    { "commentThreadRenderer": { "commentViewModel": { "commentViewModel": { "commentKey": "k2", "commentId": "c2", "pinnedText": "Pinned by x" } }, "replies": { "commentRepliesRenderer": { "contents": [{ "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "R2" } } } }] } } } },
                    { "commentThreadRenderer": { "commentViewModel": { "commentViewModel": { "commentKey": "k1", "commentId": "c1" } } } },
                    { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "MORE" } } } }] } }],
            "frameworkUpdates": { "entityBatchUpdate": { "mutations": [
                { "payload": { "commentEntityPayload": { "key": "k1", "properties": { "commentId": "c1", "content": { "content": "First" }, "publishedTime": "1 day ago" }, "author": { "displayName": "@a" }, "toolbar": { "likeCountNotliked": "3", "replyCount": "" } } } },
                { "payload": { "commentEntityPayload": { "key": "k2", "properties": { "commentId": "c2", "content": { "content": "Hello" }, "publishedTime": "2 days ago" }, "author": { "displayName": "@maker", "isCreator": true }, "toolbar": { "likeCountNotliked": "1.2K", "replyCount": "4" } } } }] } }
        });
        let c = comments_in(&v);
        assert_eq!((c["count"].as_str(), c["next"].as_str(), c["newest"].as_str()), (Some("12 Comments"), Some("MORE"), Some("NEW")));
        let l = c["items"].as_array().unwrap();
        assert_eq!((l[0]["text"].as_str(), l[0]["pinned"].as_bool(), l[0]["more"].as_str(), l[0]["maker"].as_bool()), (Some("Hello"), Some(true), Some("R2"), Some(true)));
        assert_eq!((l[1]["text"].as_str(), l[1]["likes"].as_str(), l[1]["more"].is_null()), (Some("First"), Some("3"), true));
    }
}

//! Where a series' intro, recap and ending are, so they can be skipped: from free lists made by viewers. They're asked by
//! the number of the title only: AniSkip for anime, SkipDB and TheIntroDB for the rest. Nothing is ever sent in.
use crate::again::Again;
use crate::{addons::split_video_id, api::R, App};
use axum::{extract::{Path, Query, State}, routing::get, Json, Router};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Part { pub start: f64, pub end: f64, pub kind: &'static str }

fn kind_of(s: &str) -> Option<&'static str> {
    Some(match s { "intro" | "op" | "mixed-op" => "intro", "recap" => "recap", "credits" | "outro" | "ed" | "mixed-ed" => "ending", "preview" => "preview", _ => return None })
}

/// Keeps what can be true for a video of `dur` seconds (0 = not known).
fn sane(mut l: Vec<Part>, dur: f64) -> Vec<Part> {
    l.retain_mut(|p| {
        if dur > 0.0 { p.end = p.end.min(dur); }
        let long = p.end - p.start;
        p.start >= 0.0 && long >= 5.0 && (dur <= 0.0 || long < dur * 0.4) && !(p.kind == "intro" && dur > 0.0 && p.start > dur * 0.6)
    });
    l.sort_by(|a, b| a.start.total_cmp(&b.start));
    l.dedup_by(|b, a| b.start < a.end - 2.0);
    l
}

/// {"intro": {"start_ms", "end_ms"} or a list of those, …}, at the top or in "segments".
fn segments(v: &Value, dur: f64) -> Vec<Part> {
    let at = if v["segments"].is_object() { &v["segments"] } else { v };
    let mut out = vec![];
    for (k, x) in at.as_object().into_iter().flatten() {
        let Some(kind) = kind_of(k) else { continue };
        let l: Vec<&Value> = match x { Value::Array(a) => a.iter().collect(), Value::Object(_) => vec![x], _ => vec![] };
        for s in l {
            // (made for a cut of another length: the times would be wrong here)
            if s["match"] == "out-of-range" { continue; }
            let (a, b) = (s["start_ms"].as_f64().unwrap_or(0.0) / 1000.0, s["end_ms"].as_f64().map(|e| e / 1000.0).or((dur > 0.0).then_some(dur)));
            if let Some(b) = b { out.push(Part { start: a, end: b, kind }); }
        }
    }
    sane(out, dur)
}
fn aniskip(v: &Value, dur: f64) -> Vec<Part> {
    sane(v["results"].as_array().into_iter().flatten().filter_map(|r| {
        // The same episode from another release starts earlier or later.
        let off = r["episodeLength"].as_f64().filter(|l| *l > 0.0 && dur > 0.0).map(|l| dur - l).unwrap_or(0.0);
        if off.abs() > 40.0 { return None; }
        Some(Part { start: r["interval"]["startTime"].as_f64()?, end: r["interval"]["endTime"].as_f64()?, kind: kind_of(r["skipType"].as_str()?)? })
    }).collect(), dur)
}

fn base(name: &str, real: &str) -> String { std::env::var("LUMEN_SKIP_API").map(|b| format!("{b}/{name}")).unwrap_or_else(|_| real.into()) }
async fn read(app: &App, url: String) -> Value {
    let r = app.http.get(url).header("User-Agent", "Lumen").timeout(Duration::from_secs(8)).again().await;
    match r { Ok(r) if r.status().is_success() => r.json().await.unwrap_or(Value::Null), _ => Value::Null }
}

/// The anime's number on MyAnimeList (AniSkip goes by that one).
pub async fn mal_id(app: &App, id: &str) -> Option<u64> {
    if let Some(n) = id.strip_prefix("mal:") { return n.parse().ok(); }
    let n: u64 = id.strip_prefix("kitsu:")?.parse().ok()?;
    let key = format!("mal-of:{n}");
    if let Some(k) = app.db.kv(&key) { return k.parse().ok(); }
    let v = read(app, format!("{}/anime/{n}/mappings", base("kitsu", "https://kitsu.app/api/edge"))).await;
    let mal = v["data"].as_array()?.iter().map(|d| &d["attributes"]).find(|a| a["externalSite"] == "myanimelist/anime").and_then(|a| a["externalId"].as_str()?.parse().ok())?;
    app.db.set_kv(&key, &u64::to_string(&mal));
    Some(mal)
}

pub async fn parts(app: &App, id: i64, dur: f64) -> Vec<Part> {
    let Some(it) = app.db.item(id) else { return vec![] };
    let Some(video) = it.meta_id.filter(|m| !m.is_empty()) else { return vec![] };
    let (title, season, episode) = split_video_id(&video);
    // Asked before, for this episode at this length.
    static KNOWN: parking_lot::Mutex<Vec<(String, i64, Vec<Part>)>> = parking_lot::Mutex::new(Vec::new());
    if let Some(k) = KNOWN.lock().iter().find(|k| k.0 == video && k.1 == dur as i64) { return k.2.clone(); }
    let found = if title.starts_with("tt") {
        let num = match (season, episode) { (Some(s), Some(e)) => format!("&season={s}&episode={e}"), _ => String::new() };
        let (a, b) = tokio::join!(
            async { segments(&read(app, format!("{}/segments?imdb_id={title}{num}&duration={}", base("skipdb", "https://api.skipdb.tv/api"), dur as i64)).await, dur) },
            async { segments(&read(app, format!("{}/media?imdb_id={title}{num}&duration_ms={}", base("introdb", "https://api.theintrodb.org/v2"), (dur * 1000.0) as i64)).await, dur) });
        // The one that knows more; missing kinds from the other.
        let (mut l, more) = if b.len() > a.len() { (b, a) } else { (a, b) };
        for p in more { if !l.iter().any(|x| x.kind == p.kind) { l.push(p); } }
        sane(l, dur)
    } else if let (Some(mal), Some(e)) = (mal_id(app, &title).await, episode) {
        aniskip(&read(app, format!("{}/skip-times/{mal}/{e}?types[]=op&types[]=ed&types[]=mixed-op&types[]=mixed-ed&types[]=recap&episodeLength={}", base("aniskip", "https://api.aniskip.com/v2"), if dur > 0.0 { format!("{dur:.3}") } else { "0".into() })).await, dur)
    } else { vec![] };
    let mut k = KNOWN.lock();
    if k.len() > 60 { k.remove(0); }
    k.push((video, dur as i64, found.clone()));
    found
}

/// What the services really answer (the live check in the build).
#[cfg(test)]
pub async fn live(app: &App) {
    for (name, url) in [
        ("skipdb", "https://api.skipdb.tv/api/segments?imdb_id=tt0903747&season=1&episode=1&duration=3480"),
        ("theintrodb", "https://api.theintrodb.org/v2/media?imdb_id=tt0903747&season=1&episode=1"),
        ("aniskip", "https://api.aniskip.com/v2/skip-times/40028/1?types[]=op&types[]=ed&types[]=mixed-op&types[]=mixed-ed&types[]=recap&episodeLength=0"),
    ] {
        let said = match app.http.get(url).header("User-Agent", "Lumen").timeout(Duration::from_secs(8)).again().await { Ok(r) => { let s = r.status().as_u16(); (s, r.text().await.unwrap_or_default()) } Err(e) => (0, e.to_string()) };
        let v: Value = serde_json::from_str(&said.1).unwrap_or(Value::Null);
        println!("YT-LIVE {name}: {} {:?} from {}", said.0, if name == "aniskip" { aniskip(&v, 0.0) } else { segments(&v, 0.0) }, said.1.chars().take(260).collect::<String>().replace('\n', " "));
    }
    println!("YT-LIVE kitsu to mal: {:?} (40028 is right)", mal_id(app, "kitsu:42422").await);
}

pub fn routes() -> Router<App> {
    Router::new().route("/api/items/{id}/parts", get(|State(app): State<App>, Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>| async move {
        let v: R = Ok(Json(json!(parts(&app, id, q.get("dur").and_then(|d| d.parse().ok()).unwrap_or(0.0)).await))); v
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_lists() {
        let v = json!({ "imdb_id": "tt1", "segments": { "intro": { "start_ms": 61000, "end_ms": 91000, "match": "exact" }, "recap": null, "outro": { "start_ms": 2760000, "end_ms": 2820000 }, "preview": { "start_ms": 1, "end_ms": 90000, "match": "out-of-range" } } });
        assert_eq!(segments(&v, 2820.0), vec![Part { start: 61.0, end: 91.0, kind: "intro" }, Part { start: 2760.0, end: 2820.0, kind: "ending" }]);
        let v = json!({ "tmdb_id": 1, "intro": [{ "start_ms": null, "end_ms": 40000 }], "credits": [{ "start_ms": 1300000, "end_ms": null }] });
        assert_eq!(segments(&v, 1400.0), vec![Part { start: 0.0, end: 40.0, kind: "intro" }, Part { start: 1300.0, end: 1400.0, kind: "ending" }]);
        let v = json!({ "found": true, "results": [{ "interval": { "startTime": 1321.01, "endTime": 1401.16 }, "skipType": "ed", "episodeLength": 1417.16 }, { "interval": { "startTime": 10.0, "endTime": 100.0 }, "skipType": "op", "episodeLength": 900.0 }] });
        assert_eq!(aniskip(&v, 1420.0), vec![Part { start: 1321.01, end: 1401.16, kind: "ending" }], "one of another length is left out");
        assert!(segments(&Value::Null, 100.0).is_empty());
        // nonsense: an "intro" that takes half the episode
        assert!(segments(&json!({ "intro": { "start_ms": 0, "end_ms": 900000 } }), 1400.0).is_empty());
    }
}

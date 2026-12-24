//! "Same story": an anime's manga, light novel and opening songs; a film's book and its music. From open lists: AniList and
//! AnimeThemes for anime, Wikidata for what a film is based on, YouTube Music for soundtracks.
use crate::{addons, api::ApiErr, App};
use anyhow::Result;
use axum::{extract::{Path, Query, State}, Json};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};

fn base(name: &str, real: &str) -> String { std::env::var("LUMEN_STORY_API").map(|b| format!("{b}/{name}")).unwrap_or_else(|_| real.into()) }
const UA: &str = "Lumen (https://github.com/FugaRuy/lumen)";
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }
/// Letters and numbers only, for comparing titles.
fn bare(t: &str) -> String { t.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect() }

async fn json_of(r: reqwest::RequestBuilder) -> Result<Value> { Ok(r.header("User-Agent", UA).header("Accept", "application/json").timeout(Duration::from_secs(12)).send().await?.error_for_status()?.json().await?) }

/// The anime on AniList, by MyAnimeList number or by name and year.
async fn anime(app: &App, mal: Option<u64>, name: &str, year: i64) -> Option<Value> {
    const Q: &str = "query($m:Int,$s:String){Media(idMal:$m,search:$s,type:ANIME){idMal format startDate{year} title{romaji english native} relations{edges{relationType node{type format title{romaji english} coverImage{large} startDate{year} staff(sort:[RELEVANCE,ID],perPage:6){edges{role node{name{full}}}}}}}}}";
    let vars = match mal { Some(m) => json!({ "m": m }), None => json!({ "s": name }) };
    let v = json_of(app.http.post(base("anilist", "https://graphql.anilist.co")).json(&json!({ "query": Q, "variables": vars }))).await.ok()?;
    let m = v["data"]["Media"].clone();
    if !m.is_object() { return None; }
    if mal.is_none() {
        // A search always finds something: only the same title counts, from about the same year.
        let names: Vec<String> = ["romaji", "english", "native"].iter().map(|k| bare(s(&m["title"], k))).filter(|x| !x.is_empty()).collect();
        let want = bare(name);
        if !names.iter().any(|n| *n == want || want.len() > 6 && (n.starts_with(&want) || want.starts_with(n.as_str()) && n.len() > 6)) { return None; }
        let y = m["startDate"]["year"].as_i64().unwrap_or(0);
        if year > 0 && y > 0 && (y - year).abs() > 1 { return None; }
    }
    Some(m)
}
/// Who made it up: the list also has assistants, translators and whoever drew the covers.
fn author(staff: &Value) -> String {
    let of = |w: &[&str]| staff["edges"].as_array().into_iter().flatten().find(|e| { let r = s(e, "role").to_lowercase(); w.iter().any(|w| r.starts_with(w)) }).map(|e| s(&e["node"]["name"], "full").to_string());
    of(&["story"]).or_else(|| of(&["original creator", "original story"])).unwrap_or_default()
}
/// Its manga and novels.
fn printed(m: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for e in m["relations"]["edges"].as_array().into_iter().flatten() {
        if !matches!(s(e, "relationType"), "SOURCE" | "ADAPTATION" | "ALTERNATIVE") || e["node"]["type"] != "MANGA" { continue; }
        let n = &e["node"];
        let novel = n["format"] == "NOVEL";
        let title = [s(&n["title"], "english"), s(&n["title"], "romaji")].into_iter().find(|t| !t.is_empty()).unwrap_or("");
        if title.is_empty() || out.iter().any(|o| o["title"] == title && (o["kind"] == "novel") == novel) { continue; }
        let by = author(&n["staff"]);
        let what = if novel { "Light novel" } else { "Manga" };
        out.push(json!({ "kind": if novel { "novel" } else { "manga" }, "title": title, "also": s(&n["title"], "romaji"), "sub": if by.is_empty() { what.into() } else { format!("{what} by {by}") }, "cover": n["coverImage"]["large"], "first": e["relationType"] == "SOURCE" }));
    }
    out.sort_by_key(|o| o["first"] != true);
    out.truncate(4);
    out
}
/// Its opening and ending songs.
fn songs(v: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for t in v["anime"][0]["animethemes"].as_array().into_iter().flatten() {
        let (kind, song) = (s(t, "type"), &t["song"]);
        let title = s(song, "title");
        if title.is_empty() || !matches!(kind, "OP" | "ED") { continue; }
        let by = song["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join(", ");
        let n = t["sequence"].as_i64().unwrap_or(1).max(1);
        out.push(json!({ "kind": "song", "title": title, "artist": by, "sub": format!("{}{}{}", if kind == "OP" { "Opening" } else { "Ending" }, if n > 1 { format!(" {n}") } else { String::new() }, if by.is_empty() { String::new() } else { format!(" by {by}") }), "cover": "", "op": kind == "OP" }));
    }
    out.sort_by_key(|o| o["op"] != true);
    out.truncate(4);
    out
}
/// The same from MyAnimeList, for when AnimeThemes doesn't answer: `1: "Guren no Yumiya (…)" by Linked Horizon (eps 1-13)`.
fn songs_mal(v: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for (key, name) in [("openings", "Opening"), ("endings", "Ending")] {
        let l = v["data"][key].as_array().cloned().unwrap_or_default();
        for (i, t) in l.iter().filter_map(|t| t.as_str()).enumerate() {
            let Some((title, rest)) = t.split_once('"').and_then(|x| x.1.split_once('"')) else { continue };
            let title = title.split(" (").next().unwrap_or(title).trim();
            let by = rest.trim().strip_prefix("by ").unwrap_or("").split(" (").next().unwrap_or("").trim();
            if title.is_empty() { continue; }
            out.push(json!({ "kind": "song", "title": title, "artist": by, "sub": format!("{name}{}{}", if i > 0 { format!(" {}", i + 1) } else { String::new() }, if by.is_empty() { String::new() } else { format!(" by {by}") }), "cover": "", "op": key == "openings" }));
        }
    }
    out.truncate(4);
    out
}
async fn songs_of(app: &App, mal: i64) -> Result<Vec<Value>> {
    let url = format!("{}/anime?filter[has]=resources&filter[site]=MyAnimeList&filter[external_id]={mal}&include=animethemes.song.artists&fields[anime]=name&fields[animetheme]=type,sequence&fields[song]=title&fields[artist]=name", base("animethemes", "https://api.animethemes.moe"));
    match json_of(app.http.get(url)).await {
        Ok(v) => Ok(songs(&v)),
        Err(_) => Ok(songs_mal(&json_of(app.http.get(format!("{}/v4/anime/{mal}/themes", base("jikan", "https://api.jikan.moe")))).await?)),
    }
}
/// The book a film or series was made from.
fn books(v: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for r in v["results"]["bindings"].as_array().into_iter().flatten() {
        let g = |k: &str| r[k]["value"].as_str().unwrap_or("").to_string();
        let (title, by, what) = (g("bLabel"), g("aLabel"), g("kLabel"));
        // (no name in English: only its number)
        if title.is_empty() || title.starts_with('Q') && title[1..].chars().all(|c| c.is_ascii_digit()) || out.iter().any(|o| o["title"] == title.as_str()) { continue; }
        let kind = what.to_lowercase();
        let k = if kind.contains("manga") { "manga" } else if ["book", "novel", "literary", "short story", "written", "play", "fairy tale", "poem", "epic", "comic", "biography", "trilogy", "series of"].iter().any(|w| kind.contains(w)) { "book" } else { continue };
        let what = if k == "manga" { "Manga".to_string() } else if kind.contains("comic") { "Comic".into() } else { "The book".into() };
        out.push(json!({ "kind": k, "title": title, "sub": if by.is_empty() || by.starts_with('Q') { what } else { format!("{what} by {by}") }, "cover": "" }));
    }
    out.truncate(3);
    out
}

pub async fn find(app: &App, typ: &str, id: &str) -> Vec<Value> {
    let id = addons::split_video_id(id).0;
    let key = format!("story2:{typ}:{id}");
    let old: Value = app.db.kv(&key).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    if crate::db::now() - old["at"].as_i64().unwrap_or(0) < 14 * 86400 { return old["l"].as_array().cloned().unwrap_or_default(); }
    let meta = addons::meta(app, typ, &id).await.unwrap_or(Value::Null);
    let name = s(&meta, "name").to_string();
    let year = meta["releaseInfo"].as_str().or(meta["year"].as_str()).unwrap_or("").chars().take(4).collect::<String>().parse().unwrap_or(0);
    let drawn = !id.starts_with("tt") || typ == "anime" || meta["genres"].as_array().into_iter().flatten().any(|g| matches!(g.as_str(), Some("Animation" | "Anime")));
    let mal = crate::skip::mal_id(app, &id).await;
    let mut out = vec![];
    let mut asked = true;
    if drawn && (mal.is_some() || !name.is_empty()) {
        if let Some(m) = anime(app, mal, &name, year).await {
            out.extend(printed(&m));
            if let Some(n) = m["idMal"].as_i64() {
                match songs_of(app, n).await { Ok(l) => out.extend(l), Err(_) => asked = false }
            }
        }
    }
    if out.is_empty() && id.starts_with("tt") && id[2..].chars().all(|c| c.is_ascii_digit()) {
        let q = format!("SELECT ?bLabel ?aLabel ?kLabel WHERE {{ ?f wdt:P345 \"{id}\"; wdt:P144 ?b. OPTIONAL {{ ?b wdt:P50 ?a. }} OPTIONAL {{ ?b wdt:P31 ?k. }} SERVICE wikibase:label {{ bd:serviceParam wikibase:language \"en,mul\". }} }} LIMIT 20");
        match json_of(app.http.get(base("wikidata", "https://query.wikidata.org/sparql")).query(&[("format", "json"), ("query", q.as_str())])).await { Ok(v) => out.extend(books(&v)), Err(_) => asked = false }
    }
    if !name.is_empty() {
        match crate::yt::music_search(app, &format!("{name} soundtrack"), "albums").await {
            Ok(l) => if let Some(a) = l.into_iter().find(|a| { let t = s(a, "title").to_lowercase(); bare(&t).contains(&bare(&name)) && ["soundtrack", "score", "ost", "music from"].iter().any(|w| t.contains(w)) }) { out.push(json!({ "kind": "album", "title": a["title"], "sub": "Soundtrack", "cover": a["thumb"], "v": a })); },
            Err(_) => asked = false,
        }
    }
    // (without internet it's asked again next time; when only one list didn't answer, tomorrow)
    if asked || !out.is_empty() { app.db.set_kv(&key, &json!({ "at": crate::db::now() - if asked { 0 } else { 13 * 86400 }, "l": out }).to_string()); }
    out
}
pub async fn get(State(app): State<App>, Path((typ, id)): Path<(String, String)>) -> std::result::Result<Json<Value>, ApiErr> { Ok(Json(json!(find(&app, &typ, &id).await))) }
/// The same for something in the library.
pub async fn of_source(State(app): State<App>, Path(id): Path<i64>, Query(_): Query<HashMap<String, String>>) -> std::result::Result<Json<Value>, ApiErr> {
    let m: Option<(String, String)> = { let c = app.db.conn(); c.query_row("SELECT meta_type, meta_id FROM items WHERE source_id=?1 AND meta_id!='' LIMIT 1", [id], |r| Ok((r.get(0)?, r.get(1)?))).ok() };
    Ok(Json(match m { Some((t, i)) => json!(find(&app, if t == "episode" { "series" } else { &t }, &i).await), None => json!([]) }))
}

/// What the lists really answer (the live check in the build).
#[cfg(test)]
pub async fn live(app: &App) {
    let show = |v: Vec<Value>| v.iter().map(|x| format!("{}: {} ({})", s(x, "kind"), s(x, "title"), s(x, "sub"))).collect::<Vec<_>>().join(" | ");
    match anime(app, Some(40028), "", 0).await { Some(m) => println!("YT-LIVE story manga: {}", show(printed(&m))), None => println!("YT-LIVE story manga: nothing") }
    println!("YT-LIVE story by name: {}", anime(app, None, "Attack on Titan", 2013).await.map(|m| m["idMal"].to_string()).unwrap_or("nothing".into()));
    // (which of its two doors answers, and with what)
    let get = |r: reqwest::RequestBuilder| async move { match r.header("User-Agent", UA).header("Accept", "application/json").timeout(Duration::from_secs(20)).send().await { Ok(r) => { let s = r.status(); format!("{s} {}", r.text().await.unwrap_or_default().chars().take(700).collect::<String>().replace('\n', " ")) } Err(e) => format!("{e:?}") } };
    println!("YT-LIVE animethemes list: {}", get(app.http.get("https://api.animethemes.moe/anime?filter[has]=resources&filter[site]=MyAnimeList&filter[external_id]=16498&include=animethemes.song.artists")).await);
    println!("YT-LIVE animethemes plain: {}", get(app.http.get("https://api.animethemes.moe/anime/shingeki_no_kyojin?include=animethemes.song.artists")).await);
    println!("YT-LIVE animethemes graphql: {}", get(app.http.post("https://graphql.animethemes.moe").json(&json!({ "query": "{ __type(name:\"Query\") { fields { name args { name type { name kind ofType { name } } } } } }" }))).await);
    println!("YT-LIVE animethemes by number: {}", get(app.http.post("https://graphql.animethemes.moe").json(&json!({ "query": "{ findAnimeByExternalSite(site: MAL, id: [16498]) { name animethemes { type sequence song { title performances { artist { ... on Artist { name } } } } } } }" }))).await);
    match songs_of(app, 16498).await { Ok(v) => println!("YT-LIVE story songs: {}", show(v)), Err(e) => println!("YT-LIVE story songs: {e}") }
    match json_of(app.http.get("https://api.jikan.moe/v4/anime/16498/themes")).await { Ok(v) => println!("YT-LIVE story songs (MyAnimeList): {}", show(songs_mal(&v))), Err(e) => println!("YT-LIVE story songs (MyAnimeList): {e}") }
    let q = "SELECT ?bLabel ?aLabel ?kLabel WHERE { ?f wdt:P345 \"tt0111161\"; wdt:P144 ?b. OPTIONAL { ?b wdt:P50 ?a. } OPTIONAL { ?b wdt:P31 ?k. } SERVICE wikibase:label { bd:serviceParam wikibase:language \"en,mul\". } } LIMIT 20";
    match json_of(app.http.get("https://query.wikidata.org/sparql").query(&[("format", "json"), ("query", q)])).await { Ok(v) => println!("YT-LIVE story book: {} from {}", show(books(&v)), v["results"]["bindings"].to_string().chars().take(300).collect::<String>()), Err(e) => println!("YT-LIVE story book: {e}") }
    match crate::yt::music_search(app, "Interstellar soundtrack", "albums").await { Ok(l) => println!("YT-LIVE story music: {:?}", l.iter().take(3).map(|a| s(a, "title").to_string()).collect::<Vec<_>>()), Err(e) => println!("YT-LIVE story music: {e}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_the_lists() {
        let m = json!({ "relations": { "edges": [
            { "relationType": "SEQUEL", "node": { "type": "ANIME", "title": { "romaji": "X2" } } },
            { "relationType": "ADAPTATION", "node": { "type": "MANGA", "format": "MANGA", "title": { "romaji": "Y", "english": "Why" }, "staff": { "edges": [{ "role": "Assistant", "node": { "name": { "full": "C D" } } }, { "role": "Story & Art", "node": { "name": { "full": "A B" } } }] } } },
            { "relationType": "SOURCE", "node": { "type": "MANGA", "format": "NOVEL", "title": { "romaji": "Z" }, "staff": { "edges": [] } } }] } });
        let p = printed(&m);
        assert_eq!((p.len(), p[0]["kind"].as_str(), p[0]["sub"].as_str(), p[1]["title"].as_str(), p[1]["sub"].as_str()), (2, Some("novel"), Some("Light novel"), Some("Why"), Some("Manga by A B")));
        let j = json!({ "data": { "openings": ["1: \"Red (赤)\" by Band (eps 1-13)", "2: \"Blue\" by Other"], "endings": ["\"Slow\""] } });
        assert_eq!(songs_mal(&j).iter().map(|x| format!("{}/{}", s(x, "title"), s(x, "sub"))).collect::<Vec<_>>(), ["Red/Opening by Band", "Blue/Opening 2 by Other", "Slow/Ending"]);
        let t = json!({ "anime": [{ "animethemes": [{ "type": "ED", "sequence": null, "song": { "title": "Slow", "artists": [] } }, { "type": "OP", "sequence": 2, "song": { "title": "Fast", "artists": [{ "name": "Band" }] } }] }] });
        assert_eq!((songs(&t)[0]["sub"].as_str(), songs(&t)[1]["sub"].as_str()), (Some("Opening 2 by Band"), Some("Ending")));
        let b = |t: &str, k: &str| json!({ "bLabel": { "value": t }, "aLabel": { "value": "Some One" }, "kLabel": { "value": k } });
        let w = json!({ "results": { "bindings": [b("The Novel", "literary work"), b("The Novel", "novella"), b("Q123", "novel"), b("Old Film", "film")] } });
        assert_eq!(books(&w).iter().map(|x| s(x, "sub").to_string()).collect::<Vec<_>>(), ["The book by Some One"]);
    }
}

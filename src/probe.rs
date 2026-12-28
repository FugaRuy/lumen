//! The sources tester: asks every source you added for the things it's there for, one after the other, the way the app does.
//! A manga source has to show its list, open a manga with chapters, and hand over a page. An add-on has to answer for a film
//! that may be shared freely. A catalog has to open and have a book that can be fetched. What goes wrong is said in plain
//! words, with what you can do about it.
use crate::{api::R, auth::Local, db::now, ext, manga, msrc, App};
use anyhow::{anyhow, bail, Result};
use axum::{extract::State, routing::get, Extension, Json, Router};
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

/// "Night of the Living Dead" (1968): its makers never registered the copyright, so anybody may show and share it.
const FILM: (&str, &str) = ("tt0063350", "Night of the Living Dead (1968)");
/// One step may take this long before it counts as no answer.
const STEP: Duration = Duration::from_secs(30);
/// Above this a step feels slow.
const SLOW: f64 = 6.0;

/// What happened, step by step.
#[derive(Default)]
struct Log { steps: Vec<Value>, slowest: f64, total: f64 }
impl Log {
    /// Runs one step and writes down how long it took and what came out.
    async fn step<T>(&mut self, what: &str, f: impl std::future::Future<Output = Result<(T, String)>>) -> Result<T> {
        let t = Instant::now();
        let r = tokio::time::timeout(STEP, f).await.unwrap_or_else(|_| Err(anyhow!("No answer within {} seconds", STEP.as_secs())));
        let secs = t.elapsed().as_secs_f64();
        self.total += secs;
        match r {
            Ok((v, says)) => { self.slowest = self.slowest.max(secs); self.steps.push(json!({ "what": what, "ok": true, "secs": secs, "says": says })); Ok(v) }
            Err(e) => { self.steps.push(json!({ "what": what, "ok": false, "secs": secs, "says": plain(&e.to_string()) })); Err(e) }
        }
    }
}


/// An error of a site or a source, in words that say what to do.
pub fn plain(e: &str) -> String {
    let e = e.split(" [check:").next().unwrap_or(e).trim();
    let l = e.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|x| l.contains(x));
    let code = crate::re!(r"(?i)(?:http error|error|answered|status|returned)\D{0,20}\b([45]\d\d)\b").captures(e).and_then(|c| c[1].parse::<u16>().ok());
    if has(&["unable to resolve host", "dns error", "failed to lookup address", "no address associated", "failed to resolve", "name or service not known", "nodename nor servname", "getaddrinfo"]) { return "The site can't be found. It may have moved or closed, or your internet provider blocks it".into(); }
    if has(&["timeout", "timed out", "took too long", "no answer within"]) { return "No answer. The site is down or very slow".into(); }
    if has(&["connection refused", "failed to connect", "no connection", "connection reset", "couldn't reach", "unexpected end of stream"]) { return "The site can't be reached right now".into(); }
    if has(&["a network error has occurred", "broke off", "incompleteread", "connection broken", "end of file before", "reading response body"]) { return "The connection broke off. Try again".into(); }
    if let Some(r) = crate::again::reason(&l) { return r.into(); }
    if has(&["certificate", "ssl", "handshake"]) { return "The site's secure connection is broken".into(); }
    match code {
        Some(401) => return "It wants you to sign in (401)".into(),
        Some(403) => return "The site refuses (403). It may block apps, or want to see a person first".into(),
        Some(404 | 410) => return format!("The page isn't there any more ({}). The link or the source is out of date", code.unwrap()),
        Some(429) => return "Too many questions at once (429). Try again in a few minutes".into(),
        Some(c) if c >= 500 => return format!("The site has a problem of its own ({c}). Try again later"),
        _ => {}
    }
    if has(&["expected ", "serialization", "jsondecoding", "nullpointer", "no value for", "is null", "index 0 out of bounds", "list is empty", "unexpected json"]) { return "The site answers in another way than the source expects. The source needs an update".into(); }
    e.chars().take(240).collect()
}

// ======================= what there is to test =======================

fn known(app: &App) -> Map<String, Value> { app.db.kv("probe").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default() }

/// Every source you added, with how the last test went.
pub fn list(app: &App) -> Vec<Value> {
    let last = known(app);
    let mut v = vec![json!({ "key": "yt", "kind": "youtube", "name": "YouTube and YouTube Music", "tab": 1, "about": "Built in", "icon": "" })];
    for a in app.db.addons() {
        let m = &a.manifest;
        let gives: Vec<&str> = m["resources"].as_array().into_iter().flatten().filter_map(|r| r.as_str().or(r["name"].as_str())).map(|r| match r { "stream" => "places to watch", "catalog" => "titles to browse", "meta" => "descriptions", "subtitles" => "subtitles", x => x }).collect();
        v.push(json!({ "key": format!("addon:{}", a.id), "kind": "addon", "name": m["name"], "tab": 2, "about": format!("Add-on: {}", gives.join(", ")), "icon": m["logo"].as_str().unwrap_or("") }));
    }
    let off = manga::switched_off(app);
    for s in manga::all_sources(app) {
        let lang = if s.lang.is_empty() || s.lang == "all" { String::new() } else { format!(", {}", s.lang) };
        v.push(json!({ "key": format!("manga:{}", s.id), "kind": "manga", "name": s.name, "tab": 3, "about": format!("Manga{lang}{}", if ext::is(&s) { ", made for Mihon" } else { "" }), "icon": s.icon, "off": off.contains(&s.id), "site": if s.base.is_empty() { s.def["home"].clone() } else { json!(s.base) }, "settings": s.def["settings"] == true, "apk": ext::is(&s), "pkg": if ext::is(&s) { s.origin.as_str() } else { "" } }));
    }
    for c in app.db.catalogs() {
        v.push(json!({ "key": format!("catalog:{}", c.id), "kind": "catalog", "name": c.title, "tab": 3, "about": if c.builtin { "Books, built in" } else { "Books" }, "icon": "", "site": c.url, "builtin": c.builtin }));
    }
    for x in &mut v { let k = x["key"].as_str().unwrap_or("").to_string(); if let Some(l) = last.get(&k) { x["last"] = l.clone(); } }
    v
}

// ======================= testing one =======================

/// Tests one source and remembers how it went.
/// `state`: good, slow, empty (answers, but has nothing), check (wants to see a person), setup (something to fill in), bad.
pub async fn test(app: &App, key: &str) -> Result<Value> {
    let mut log = Log::default();
    let (kind, id) = key.split_once(':').unwrap_or((key, ""));
    let r = match kind {
        "yt" => youtube(app, &mut log).await,
        "addon" => addon(app, id.parse().unwrap_or(0), &mut log).await,
        "manga" => comics(app, id, &mut log).await,
        "catalog" => catalog(app, id.parse().unwrap_or(0), &mut log).await,
        _ => bail!("Unknown source"),
    };
    let (state, why, check) = match r {
        Ok(None) if log.slowest > SLOW => ("slow".to_string(), format!("Works, but the slowest step took {:.0} seconds", log.slowest), String::new()),
        Ok(None) => ("good".into(), String::new(), String::new()),
        Ok(Some((s, why))) => (s.to_string(), why, String::new()),
        Err(e) => {
            let t = e.to_string();
            let url = t.split("[check:").nth(1).and_then(|x| x.split(']').next()).unwrap_or("").to_string();
            if !url.is_empty() { ("check".into(), format!("{} wants to check that you're a person", msrc::host_of(&url)), url) }
            else if t.starts_with("setup:") { ("setup".into(), t[6..].trim().to_string(), String::new()) }
            else { ("bad".into(), plain(&t), String::new()) }
        }
    };
    let update = kind == "manga" && state != "good" && ext::has_update(app, id);
    let v = json!({ "state": state, "why": why, "check": check, "secs": log.total, "slowest": log.slowest, "steps": log.steps, "at": now(), "update": update });
    let mut all = known(app);
    all.insert(key.into(), v.clone());
    // (only what's still there)
    let keys: Vec<String> = list(app).iter().filter_map(|x| x["key"].as_str().map(String::from)).collect();
    all.retain(|k, _| keys.contains(k));
    app.db.set_kv("probe", &json!(all).to_string());
    Ok(v)
}

type Out = Result<Option<(&'static str, String)>>;

async fn youtube(app: &App, log: &mut Log) -> Out {
    log.step("Search", async {
        let v = crate::yt::search(app, "big buck bunny", "", Default::default(), None).await?;
        let n = v["items"].as_array().or(v.as_array()).map_or(0, |a| a.len());
        if n == 0 { bail!("YouTube found nothing") }
        Ok(((), crate::words::some(n, "result", "results")))
    }).await?;
    // The first video ever put on YouTube.
    log.step("Play a video", async {
        let v = crate::yt::stream(app, "jNQXAC9IVRw", false).await?;
        Ok(((), format!("Up to {}p", v["videos"][0]["h"].as_u64().unwrap_or(0))))
    }).await?;
    log.step("Search for music", async {
        let l = crate::yt::music_search(app, "beethoven", "songs").await?;
        if l.is_empty() { bail!("YouTube Music found nothing") }
        Ok(((), crate::words::some(l.len(), "song", "songs")))
    }).await?;
    Ok(None)
}

async fn addon(app: &App, id: i64, log: &mut Log) -> Out {
    let a = app.db.addons().into_iter().find(|a| a.id == id).ok_or_else(|| anyhow!("It isn't in Lumen any more"))?;
    let m = log.step("Answers", async {
        let m = crate::addons::fresh(app, &a.url).await?;
        if m["resources"].as_array().is_none_or(|r| r.is_empty()) { bail!("It sends something, but not an add-on") }
        let v = m["version"].as_str().unwrap_or("").to_string();
        Ok((m, if v.is_empty() { "It's there".into() } else { format!("Version {v}") }))
    }).await?;
    if m["behaviorHints"]["configurationRequired"] == true { bail!("setup: It has to be set up on its own page first. Open that in your browser, make your choices, and add the link it gives you"); }
    let (mut useful, mut looked) = (0, 0);
    let t = |c: &Value, k: &str| c[k].as_str().unwrap_or("").to_string();
    // Titles to browse: the first list that needs nothing filled in.
    let cat = m["catalogs"].as_array().into_iter().flatten().find(|c| !c["extra"].as_array().into_iter().flatten().any(|e| e["isRequired"] == true) && c["extraRequired"].as_array().is_none_or(|r| r.is_empty())).cloned();
    if let Some(c) = cat {
        looked += 1;
        let n = log.step("Titles to browse", async {
            let v = crate::addons::fresh(app, &crate::addons::at(&a.base, &format!("catalog/{}/{}.json", crate::words::enc(&t(&c, "type")), crate::words::enc(&t(&c, "id"))))).await?;
            let l = v["metas"].as_array().cloned().unwrap_or_default();
            let names: Vec<&str> = l.iter().filter_map(|x| x["name"].as_str()).take(2).collect();
            Ok((l.len(), if l.is_empty() { "None in the first list".into() } else { format!("{}: {}", crate::words::some(l.len(), "title", "titles"), names.join(", ")) }))
        }).await?;
        useful += (n > 0) as usize;
    }
    for (what, res, key, one, many) in [("Places to watch", "stream", "streams", "place", "places"), ("Subtitles", "subtitles", "subtitles", "subtitle", "subtitles"), ("Description", "meta", "meta", "", "")] {
        if !crate::addons::supports(&m, res, "movie", Some(FILM.0)) { continue; }
        looked += 1;
        let n = log.step(what, async {
            let v = crate::addons::fresh(app, &crate::addons::at(&a.base, &format!("{res}/movie/{}.json", FILM.0))).await?;
            if res == "meta" { let n = v["meta"]["name"].as_str().unwrap_or("").to_string(); return Ok((!n.is_empty() as usize, if n.is_empty() { "Nothing for the test film".into() } else { n })); }
            let n = v[key].as_array().map_or(0, |l| l.len());
            Ok((n, if n == 0 { format!("None for the test film, {}", FILM.1) } else { format!("{} for the test film", crate::words::some(n, one, many)) }))
        }).await?;
        useful += (n > 0) as usize;
    }
    if looked == 0 { return Ok(Some(("empty", "It answers. Lumen has no test for what it gives, so try a title it should have".into()))); }
    if useful == 0 { return Ok(Some(("empty", format!("It answers, but has nothing for the test film ({}). It may still have other titles", FILM.1)))); }
    Ok(None)
}

async fn comics(app: &App, id: &str, log: &mut Log) -> Out {
    let src = manga::get_source(app, id)?;
    let apk = ext::is(&src);
    // A server of your own (Komga, Kavita…) has no address until you fill it in.
    let unset = |e: &anyhow::Error| apk && src.def["settings"] == true && { let t = e.to_string().to_lowercase(); src.base.is_empty() || ["url scheme", "no scheme", "invalid url", "expected url", "no host", "base url", "server address"].iter().any(|w| t.contains(w)) };
    let mode = if src.has_popular { "popular" } else { "latest" };
    let cards = log.step("Its list", async {
        let (c, _) = if apk { ext::browse(app, &src, mode, "", 1, &Value::Null).await? } else { msrc::browse(&src, mode, "", 1).await? };
        if c.is_empty() { bail!("The list is empty. The site changed, or the source needs an update") }
        let s = crate::words::some(c.len(), "title", "titles");
        Ok((c, s))
    }).await.map_err(|e| if unset(&e) { anyhow!("setup: It has no server address yet. Fill it in in its settings") } else { e })?;
    // The first ones may have no chapters yet: up to three tries.
    let mut last = None;
    let mut found = None;
    for c in cards.iter().take(3) {
        let r = log.step("A title's chapters", async {
            let m = manga::Manga { id: 0, msrc: src.id.clone(), url: c.url.clone(), title: c.title.clone(), thumb: c.cover.clone(), author: String::new(), in_library: false, follow: false, fetched_at: 0, status: String::new() };
            let l = if apk { ext::update(app, &src, &m, false, true).await?.1 } else { msrc::chapters(&src, &c.url).await? };
            if l.is_empty() { bail!("“{}” has no chapters", c.title) }
            let s = format!("{} in “{}”", crate::words::some(l.len(), "chapter", "chapters"), c.title);
            Ok((l, s))
        }).await;
        match r { Ok(l) => { found = Some(l); break; } Err(e) => { let check = e.to_string().contains("[check:"); last = Some(e); if check { break; } } }
    }
    let Some(chapters) = found else { return Err(last.unwrap_or_else(|| anyhow!("No chapters"))) };
    // A chapter anybody can read: not one that's marked as locked. The first ones are usually free.
    let ch = chapters.iter().find(|c| !c.name.contains("locked")).or(chapters.first()).cloned().ok_or_else(|| anyhow!("No chapters"))?;
    let pages = log.step("Opening a chapter", async {
        let l = if apk { ext::pages(app, &src, &ch.url).await? } else { msrc::pages(&src, &ch.url).await? };
        if l.is_empty() { bail!("The chapter has no pages. It may be locked on the site") }
        let s = format!("{} in {}", crate::words::some(l.len(), "page", "pages"), ch.name);
        Ok((l, s))
    }).await?;
    log.step("Loading a page", async {
        let (b, _) = if apk { ext::picture(&src, &pages[0]).await? } else { msrc::fetch_image(&msrc::image_headers(&src, &ch.url), &pages[0]).await? };
        if msrc::sniff_mime(&b).is_none() { bail!("The site sent something that isn't a picture") }
        Ok(((), crate::measure::size(b.len() as u64)))
    }).await?;
    if src.has_search {
        let word = cards[0].title.split_whitespace().max_by_key(|w| w.chars().count()).unwrap_or("a").to_string();
        let n = log.step("Search", async {
            let (c, _) = if apk { ext::browse(app, &src, "search", &word, 1, &Value::Null).await? } else { msrc::browse(&src, "search", &word, 1).await? };
            Ok((c.len(), format!("{} for “{word}”", crate::words::some(c.len(), "title", "titles"))))
        }).await?;
        if n == 0 { return Ok(Some(("empty", format!("Reading works, but its search finds nothing for “{word}”, which is in its own list")))); }
    }
    Ok(None)
}

async fn catalog(app: &App, id: i64, log: &mut Log) -> Out {
    let c = app.db.catalogs().into_iter().find(|c| c.id == id).ok_or_else(|| anyhow!("It isn't in Lumen any more"))?;
    let count = |f: &Value| { let e = f["entries"].as_array().cloned().unwrap_or_default(); let b = e.iter().filter(|x| x["url"].is_string()).count(); (b, e.iter().filter(|x| x["nav"].is_string() && x["url"].is_null()).count()) };
    let words = |(b, n): (usize, usize)| match (b, n) { (0, n) => crate::words::some(n, "section", "sections"), (b, 0) => crate::words::some(b, "book", "books"), (b, n) => format!("{} and {}", crate::words::some(n, "section", "sections"), crate::words::some(b, "book", "books")) };
    let mut feed = log.step("Opens", async {
        let f = crate::books::opds_open(app, &c.url).await?;
        let n = count(&f);
        if n == (0, 0) { bail!("The catalog is empty") }
        Ok((f, words(n)))
    }).await?;
    // Down the first sections until there are books.
    for _ in 0..4 {
        if count(&feed).0 > 0 { break; }
        let Some(e) = feed["entries"].as_array().into_iter().flatten().find(|x| x["nav"].is_string()).cloned() else { break };
        feed = log.step("A section", async {
            let f = crate::books::opds_open(app, e["nav"].as_str().unwrap_or("")).await?;
            let n = count(&f);
            Ok((f, format!("“{}”: {}", e["title"].as_str().unwrap_or(""), words(n))))
        }).await?;
    }
    let Some(b) = feed["entries"].as_array().into_iter().flatten().find(|x| x["url"].is_string()).cloned() else { return Ok(Some(("empty", "It opens, but there are no books in its first sections".into()))) };
    log.step("Fetching a book", async {
        let mut r = app.http.get(b["url"].as_str().unwrap_or("")).header("Range", "bytes=0-2047").header("User-Agent", "Mozilla/5.0 (Linux; Android 14) Lumen").timeout(Duration::from_secs(20));
        if !c.username.is_empty() { r = r.basic_auth(&c.username, Some(&c.password)); }
        let r = r.send().await?;
        if !r.status().is_success() { bail!("error {}", r.status().as_u16()) }
        let html = r.headers().get("content-type").and_then(|t| t.to_str().ok()).is_some_and(|t| t.contains("html"));
        if html { bail!("“{}” gives a web page instead of a book", b["title"].as_str().unwrap_or("")) }
        Ok(((), format!("“{}”, {}", b["title"].as_str().unwrap_or(""), b["format"].as_str().unwrap_or("").to_uppercase())))
    }).await?;
    Ok(None)
}

// ======================= for the screens =======================

pub fn routes() -> Router<App> { Router::new().route("/api/tester", get(list_h).post(test_h)) }
async fn list_h(State(app): State<App>) -> R { Ok(Json(json!(list(&app)))) }
async fn test_h(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R { crate::api::pc_only(local)?; Ok(Json(test(&app, b["key"].as_str().unwrap_or("")).await?)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_it_plainly() {
        for (e, w) in [
            ("java.net.UnknownHostException: Unable to resolve host \"x.example\": No address associated with hostname", "can't be found"),
            ("HTTP error 403", "refuses (403)"), ("x.example answered with an error (503 Service Unavailable)", "problem of its own (503)"), ("HTTP error 404", "out of date"),
            ("java.net.SocketTimeoutException: timeout", "down or very slow"), ("Couldn't reach x.example: no connection", "can't be reached"),
            ("kotlinx.serialization.json.internal.JsonDecodingException: Unexpected JSON token at offset 0", "needs an update"), ("Something of its own", "Something of its own"),
            ("It wants a person [check:https://x/]", "It wants a person"),
        ] { assert!(plain(e).contains(w), "{e} → {}", plain(e)); }
    }

    #[tokio::test]
    async fn every_kind() {
        ext::tests::phone();
        let app = crate::test_app();
        let mut f = ext::tests::old_store("p.lantern", 3, ext::tests::KEY, "5001");
        let opds = |inner: &str| format!(r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><title>Shelf</title>{inner}</feed>"#).into_bytes();
        f.insert("/opds".into(), opds(r#"<entry><title>Fiction</title><link rel="subsection" type="application/atom+xml;profile=opds-catalog" href="/opds/f"/></entry>"#));
        f.insert("/opds/f".into(), opds(r#"<entry><title>A Book</title><link rel="http://opds-spec.org/acquisition" type="application/epub+zip" href="/a.epub"/></entry>"#));
        f.insert("/a.epub".into(), b"PK book".to_vec());
        f.insert("/addon/manifest.json".into(), br#"{"id":"x","version":"1.2.0","name":"Seeds","types":["movie"],"resources":["stream","catalog"],"idPrefixes":["tt"],"catalogs":[{"type":"movie","id":"top"}]}"#.to_vec());
        f.insert("/addon/catalog/movie/top.json".into(), br#"{"metas":[{"id":"tt1","name":"A Film"}]}"#.to_vec());
        f.insert("/addon/stream/movie/tt0063350.json".into(), br#"{"streams":[{"url":"https://x/a.mp4"},{"url":"https://x/b.mp4"}]}"#.to_vec());
        let (base, files) = ext::tests::serve(f).await;
        crate::addons::add(&app, &format!("{base}/addon/manifest.json")).await.unwrap();
        app.db.catalog_add(&format!("{base}/opds"), "Shelf", "", "", false).unwrap();
        ext::store_save(&app, &format!("{base}/s/index.min.json")).await.unwrap();
        ext::install_named(&app, "p.lantern").await.unwrap();
        let l = list(&app);
        let key = |k: &str| l.iter().filter_map(|x| x["key"].as_str()).find(|x| x.starts_with(k)).unwrap().to_string();
        assert!(l[0]["key"] == "yt" && l.iter().any(|x| x["name"] == "Seeds" && x["about"] == "Add-on: places to watch, titles to browse"));

        let v = test(&app, &key("addon:")).await.unwrap();
        assert_eq!((v["state"].as_str(), v["steps"].as_array().unwrap().len(), v["steps"][2]["says"].as_str()), (Some("good"), 3, Some("2 places for the test film")), "{v}");
        let shelf = l.iter().find(|x| x["name"] == "Shelf").unwrap()["key"].as_str().unwrap().to_string();
        let v = test(&app, &shelf).await.unwrap();
        assert_eq!((v["state"].as_str(), v["steps"][1]["says"].as_str(), v["steps"][2]["says"].as_str()), (Some("good"), Some("“Fiction”: 1 book"), Some("“A Book”, EPUB")), "{v}");
        let v = test(&app, "manga:x5001").await.unwrap();
        assert_eq!(v["steps"].as_array().unwrap().iter().map(|s| s["what"].as_str().unwrap()).collect::<Vec<_>>(), ["Its list", "A title's chapters", "Opening a chapter", "Loading a page", "Search"], "{v}");
        assert_eq!(list(&app).iter().find(|x| x["key"] == "manga:x5001").unwrap()["last"]["state"], v["state"]);

        // and when they don't
        files.lock().insert("/addon/stream/movie/tt0063350.json".into(), br#"{"streams":[]}"#.to_vec());
        files.lock().insert("/addon/catalog/movie/top.json".into(), br#"{"metas":[]}"#.to_vec());
        assert_eq!(test(&app, &key("addon:")).await.unwrap()["state"], "empty");
        files.lock().remove("/addon/manifest.json");
        let v = test(&app, &key("addon:")).await.unwrap();
        assert!(v["state"] == "bad" && v["why"].as_str().unwrap().contains("404"), "{v}");
        files.lock().remove("/a.epub");
        assert_eq!(test(&app, &shelf).await.unwrap()["state"], "bad");
    }
}

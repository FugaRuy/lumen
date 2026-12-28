//! Stremio addon support: add any addon by its manifest.json URL, browse catalogs, search,
//! open titles (seasons/episodes) and get streams. Torrent streams go through Lumen's own
//! torrent engine, so the kill switch, risky-file blocking and virus scanning still apply.
use crate::again::Again;
use crate::{db::{now, Entry}, jobs, protect, torrent, App};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use parking_lot::Mutex;
use std::{collections::HashMap, time::Duration};
#[allow(unused_imports)]
use crate::db::Settings;

#[derive(Default)]
pub struct Addons {
    cache: Mutex<HashMap<String, (Value, crate::clock::Since)>>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Accept "stremio://…" and plain URLs; return (manifest URL, base URL).
pub fn normalize(url: &str) -> Result<(String, String)> {
    let mut u = url.trim().to_string();
    // Copied from Stremio's own page about it ("…/#/addons?addon=https%3A%2F%2F…").
    if let Some(x) = u.split_once("addon=").filter(|x| x.0.contains("strem")).map(|x| x.1.split('&').next().unwrap_or("").to_string()) {
        let x = percent(&x);
        if x.contains("://") { u = x; }
    }
    if let Some(rest) = u.strip_prefix("stremio://") {
        let own = ["localhost", "127.", "192.168.", "10."].iter().any(|h| rest.starts_with(h));
        u = format!("{}://{rest}", if own { "http" } else { "https" });
    }
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        bail!("Paste the link of the add-on. It ends in manifest.json");
    }
    // What's behind the "?" belongs to every question, not to the name of the file (see `at`).
    u = u.split('#').next().unwrap_or("").to_string();
    let (path, extra) = u.split_once('?').map(|(a, b)| (a.to_string(), format!("?{b}"))).unwrap_or((u, String::new()));
    let path = path.trim_end_matches('/');
    // (the page where you set it up: its choices are in the address already)
    let path = path.trim_end_matches("/manifest.json").trim_end_matches("/configure").trim_end_matches('/');
    Ok((format!("{path}/manifest.json{extra}"), format!("{path}{extra}")))
}
/// The address of a question to an add-on: its base, the path, and what was behind the "?" in its link.
pub fn at(base: &str, path: &str) -> String {
    match base.split_once('?') { Some((b, extra)) => format!("{b}/{path}?{extra}"), None => format!("{base}/{path}") }
}
fn percent(x: &str) -> String {
    let (b, mut out, mut i) = (x.as_bytes(), vec![], 0);
    while i < b.len() {
        match (b[i], x.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) { (b'%', Some(c)) => { out.push(c); i += 3; } (c, _) => { out.push(c); i += 1; } }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub const CINEMETA: &str = "https://v3-cinemeta.strem.io/manifest.json";
/// Stremio's official subtitle addon (what Stremio itself ships with).
pub const OPENSUBTITLES: &str = "https://opensubtitles-v3.strem.io/manifest.json";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36 Lumen";

fn has_catalogs(m: &Value) -> bool {
    m["catalogs"].as_array().is_some_and(|c| !c.is_empty())
}

/// Like Stremio: make sure there's always a catalog (Cinemeta) so stream-only addons
/// that only have streams have titles to work with. Called at startup and after adding an addon.
pub async fn ensure_catalog(app: &App) -> Option<String> {
    let addons = app.db.addons();
    let has_subs = addons.iter().any(|a| a.manifest["resources"].as_array().into_iter().flatten()
        .any(|r| r.as_str() == Some("subtitles") || r["name"] == "subtitles"));
    if !has_subs && !app.settings().opensubs_removed {
        if let Err(e) = add(app, OPENSUBTITLES).await { eprintln!("  couldn't add OpenSubtitles: {e}"); }
    }
    if addons.iter().any(|a| has_catalogs(&a.manifest)) || app.settings().cinemeta_removed {
        return None;
    }
    match add(app, CINEMETA).await {
        Ok(m) => Some(s(&m, "name")),
        Err(e) => { eprintln!("  couldn't add Cinemeta: {e}"); None }
    }
}

/// Without internet the first time: again when there is, or searching for movies wouldn't work until Lumen is started anew.
pub async fn ensure_catalog_later(app: App) {
    let there = |app: &App| app.settings().cinemeta_removed || app.db.addons().iter().any(|a| has_catalogs(&a.manifest));
    let mut waits = 15;
    while !there(&app) {
        tokio::time::sleep(Duration::from_secs(waits)).await;
        if crate::jobs::NO_NET.load(std::sync::atomic::Ordering::Relaxed) { continue; }
        ensure_catalog(&app).await;
        waits = (waits * 2).min(900);
    }
}

/// Remembered for an hour.
pub async fn cached(app: &App, url: &str) -> Result<Value> { get_json(app, url, Duration::from_secs(3600)).await }
/// Straight from the add-on, nothing remembered (the sources tester).
pub async fn fresh(app: &App, url: &str) -> Result<Value> { get_json(app, url, Duration::ZERO).await }

/// How long the slow ones get once a quick one has answered.
const PATIENCE: Duration = Duration::from_millis(2500);
type Asked<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send>>;
/// Asks all of them at the same time; the answers in the order they were asked. `quick`: doesn't wait for one that takes half
/// a minute when others have something (`good`) already. True: some are still busy. They go on, and are remembered when they come.
async fn all_of<T: Send + 'static>(list: Vec<Asked<T>>, quick: bool, good: fn(&T) -> bool) -> (Vec<T>, bool) {
    let n = list.len();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    for (i, f) in list.into_iter().enumerate() { let tx = tx.clone(); tokio::spawn(async move { let _ = tx.send((i, f.await)); }); }
    drop(tx);
    let mut got: Vec<Option<T>> = (0..n).map(|_| None).collect();
    let (mut until, mut have) = (None, 0);
    loop {
        let next = match until { Some(t) => tokio::time::timeout_at(t, rx.recv()).await, None => Ok(rx.recv().await) };
        match next {
            Ok(Some((i, v))) => { have += 1; if quick && until.is_none() && good(&v) { until = Some(tokio::time::Instant::now() + PATIENCE); } got[i] = Some(v); }
            Ok(None) | Err(_) => break,
        }
    }
    (got.into_iter().flatten().collect(), have < n)
}

async fn get_json(app: &App, url: &str, ttl: Duration) -> Result<Value> {
    let known = || app.addons.cache.lock().get(url).filter(|x| x.1.elapsed() < ttl).map(|x| x.0.clone());
    if let Some(v) = known() { return Ok(v); }
    // Already being asked: that answer is for this one too (or what went wrong).
    type Wrong = std::sync::Arc<tokio::sync::Mutex<Option<String>>>;
    static BUSY: parking_lot::Mutex<Vec<(String, Wrong)>> = parking_lot::Mutex::new(Vec::new());
    let one = {
        let mut b = BUSY.lock();
        b.retain(|x| std::sync::Arc::strong_count(&x.1) > 1);
        match b.iter().find(|x| x.0 == url) { Some(x) => x.1.clone(), None => { let m = Wrong::default(); b.push((url.to_string(), m.clone())); m } }
    };
    let mut wrong = one.lock().await;
    if let Some(v) = known() { return Ok(v); }
    if let Some(e) = wrong.as_ref() { bail!("{e}"); }
    let r = ask_json(app, url).await;
    if let Err(e) = &r { *wrong = Some(e.to_string()); }
    r
}
async fn ask_json(app: &App, url: &str) -> Result<Value> {
    let r = app.http.get(url).header(reqwest::header::USER_AGENT, UA).timeout(Duration::from_secs(25)).again().await
        .map_err(|e| anyhow!("Couldn't reach {}: {e}", url.split('/').nth(2).unwrap_or(url)))?;
    if !r.status().is_success() {
        let host = url.split('/').nth(2).unwrap_or(url);
        bail!("{}", match r.status().as_u16() {
            401 | 403 => format!("{host} refuses ({}). Its link may have to be made again on its own page", r.status().as_u16()),
            404 => format!("{host} doesn't have that (404)"),
            429 => format!("{host} got too many questions at once (429). Try again in a few minutes"),
            c if c >= 500 => format!("{host} has a problem of its own ({c}). Try again later"),
            c => format!("{host} answered with number {c}"),
        });
    }
    let v: Value = crate::again::UpTo::json_up_to(r, 40 << 20).await.map_err(|_| anyhow!("The add-on sent something Lumen can't read"))?;
    let mut c = app.addons.cache.lock();
    c.insert(url.to_string(), (v.clone(), crate::clock::Since::now()));
    // (a list of a thousand episodes is a lot to remember: the oldest ones go)
    if c.len() > 80 { let mut t: Vec<crate::clock::Since> = c.values().map(|x| x.1).collect(); t.sort(); let cut = t[20]; c.retain(|_, x| x.1 > cut); }
    Ok(v)
}
/// The links found for this a moment ago don't work (any more): next time the add-ons are asked again.
pub fn forget_streams(app: &App, id: &str) { let end = format!("/{}.json", crate::words::enc(id)); app.addons.cache.lock().retain(|u, _| !(u.contains("/stream/") && u.ends_with(&end))); }

pub async fn add(app: &App, url: &str) -> Result<Value> {
    let (manifest_url, base) = normalize(url)?;
    let m = get_json(app, &manifest_url, Duration::from_secs(0)).await
        .map_err(|e| anyhow!("Couldn't load that add-on: {e}"))?;
    if s(&m, "id").is_empty() || m.get("resources").is_none() {
        bail!("That link isn't an add-on for Stremio");
    }
    app.db.addon_add(&manifest_url, &base, &m)?;
    protect::log(app, "info", &format!("Addon added: {}", s(&m, "name")));
    Ok(m)
}

/// Does this addon offer `resource` for this type and id?
/// Is there an add-on that says where to play things from? (Without one there are only titles.)
pub fn can_play(app: &App) -> bool {
    app.db.addons().iter().any(|a| a.manifest["resources"].as_array().into_iter().flatten().any(|r| r == "stream" || r["name"] == "stream"))
}
pub(crate) fn supports(m: &Value, resource: &str, typ: &str, id: Option<&str>) -> bool {
    let top_types: Vec<String> = m["types"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let top_prefixes = m.get("idPrefixes").and_then(Value::as_array).cloned();
    for r in m["resources"].as_array().into_iter().flatten() {
        let (name, types, prefixes) = match r {
            Value::String(n) => (n.clone(), top_types.clone(), top_prefixes.clone()),
            o => (
                s(o, "name"),
                o.get("types").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or(top_types.clone()),
                o.get("idPrefixes").and_then(Value::as_array).cloned().or(top_prefixes.clone()),
            ),
        };
        if name != resource || !types.iter().any(|t| t == typ) {
            continue;
        }
        match (id, prefixes) {
            (Some(id), Some(p)) if !p.is_empty() => {
                if p.iter().filter_map(Value::as_str).any(|pre| id.starts_with(pre)) { return true; }
            }
            _ => return true,
        }
    }
    false
}

fn compact_meta(m: &Value) -> Value {
    json!({
        "id": m["id"], "type": m["type"], "name": m["name"], "poster": m["poster"],
        "year": m.get("releaseInfo").or(m.get("year")), "rating": m.get("imdbRating"),
    })
}

/// The lists of your add-ons that can be looked through, and the genres each can be narrowed down to (for some, like "new", those
/// are years). `needs`: it wants one. No addresses: those can have a key of yours in them.
pub fn lists(app: &App) -> Vec<Value> {
    let mut out = vec![];
    for a in app.db.addons() {
        for c in a.manifest["catalogs"].as_array().into_iter().flatten() {
            let extra: Vec<&Value> = c["extra"].as_array().into_iter().flatten().collect();
            let old = |k: &str, n: &str| c[k].as_array().into_iter().flatten().any(|x| x.as_str() == Some(n));
            let wants = |n: &str| extra.iter().any(|e| s(e, "name") == n && e["isRequired"] == true) || old("extraRequired", n);
            if extra.iter().any(|e| e["isRequired"] == true && s(e, "name") != "genre") || c["extraRequired"].as_array().into_iter().flatten().any(|x| x.as_str() != Some("genre")) { continue; }
            let genres: Vec<&str> = extra.iter().find(|e| s(e, "name") == "genre").and_then(|e| e["options"].as_array()).or(c["genres"].as_array()).into_iter().flatten().filter_map(Value::as_str).filter(|g| !g.trim().is_empty()).take(200).collect();
            if wants("genre") && genres.is_empty() || s(c, "id").is_empty() { continue; }
            out.push(json!({ "key": format!("{}|{}|{}", a.id, s(c, "type"), s(c, "id")), "type": s(c, "type"), "name": s(c, "name"), "addon": s(&a.manifest, "name"),
                "genres": genres, "needs": wants("genre"), "skip": extra.iter().any(|e| s(e, "name") == "skip") || old("extraSupported", "skip") }));
        }
    }
    out
}
/// A page of one of them. `next`: from where it goes on, if it does.
pub async fn list_page(app: &App, key: &str, genre: &str, from: usize) -> Result<Value> {
    let l = lists(app).into_iter().find(|l| l["key"] == key).ok_or_else(|| anyhow!("That list isn't there any more"))?;
    let v = raw_page(app, key, genre, from).await?;
    let metas: Vec<Value> = v["metas"].as_array().into_iter().flatten().filter(|m| m["id"].is_string()).map(compact_meta).collect();
    Ok(json!({ "next": (l["skip"] == true && metas.len() >= 10).then_some(from + metas.len()), "metas": metas }))
}
/// The same as the add-on gives it (with how long a movie takes, for instance).
pub async fn raw_page(app: &App, key: &str, genre: &str, from: usize) -> Result<Value> {
    let mut p = key.splitn(3, '|');
    let (id, typ, cat) = (p.next().and_then(|i| i.parse::<i64>().ok()), p.next().unwrap_or(""), p.next().unwrap_or(""));
    let a = app.db.addons().into_iter().find(|a| Some(a.id) == id).ok_or_else(|| anyhow!("That add-on isn't there any more"))?;
    let mut x = vec![];
    if !genre.is_empty() { x.push(format!("genre={}", crate::words::enc(genre))); }
    if from > 0 { x.push(format!("skip={from}")); }
    let path = format!("catalog/{}/{}", crate::words::enc(typ), crate::words::enc(cat));
    get_json(app, &at(&a.base, &if x.is_empty() { format!("{path}.json") } else { format!("{path}/{}.json", x.join("&")) }), Duration::from_secs(1800)).await
}

/// All browsable catalogs (those that don't require extra input), with their first page.
/// The lists of every add-on. `quick`: see `all_of`; the second value says whether there's more to come.
pub async fn discover(app: &App, quick: bool) -> (Value, bool) {
    let mut tasks: Vec<Asked<Option<Value>>> = vec![];
    for a in app.db.addons() {
        let all = a.manifest["catalogs"].as_array().cloned().unwrap_or_default();
        let required = |c: &Value| c["extra"].as_array().into_iter().flatten().any(|e| e["isRequired"] == true) || c["extraRequired"].as_array().is_some_and(|r| !r.is_empty());
        // An add-on whose lists all want a genre first: its first few, each with the first of its genres.
        let only_genres = all.iter().all(required);
        for c in all.into_iter().filter(|c| only_genres || !required(c)).take(if only_genres { 4 } else { usize::MAX }) {
            let mut more = String::new();
            if only_genres {
                let need: Vec<&Value> = c["extra"].as_array().into_iter().flatten().filter(|e| e["isRequired"] == true).collect();
                let [e] = need.as_slice() else { continue };
                let Some(first) = e["options"].as_array().and_then(|o| o.first()).and_then(|o| o.as_str()) else { continue };
                more = format!("/{}={}", crate::words::enc(&s(e, "name")), crate::words::enc(first));
            }
            let url = at(&a.base, &format!("catalog/{}/{}{more}.json", crate::words::enc(&s(&c, "type")), crate::words::enc(&s(&c, "id"))));
            let (app, name, addon) = (app.clone(), s(&c, "name"), s(&a.manifest, "name"));
            let typ = s(&c, "type");
            let key = format!("{}|{typ}|{}", a.id, s(&c, "id"));
            tasks.push(Box::pin(async move {
                let v = get_json(&app, &url, Duration::from_secs(1800)).await.ok()?;
                let metas: Vec<Value> = v["metas"].as_array()?.iter().take(40).map(compact_meta).collect();
                (!metas.is_empty()).then(|| json!({ "addon": addon, "name": name, "type": typ, "key": key, "metas": metas }))
            }));
        }
    }
    let (rows, late) = all_of(tasks, quick, Option::is_some).await;
    (Value::Array(rows.into_iter().flatten().collect()), late)
}

pub async fn search(app: &App, q: &str, quick: bool) -> (Value, bool) {
    let mut tasks: Vec<Asked<Option<Value>>> = vec![];
    for a in app.db.addons() {
        for c in a.manifest["catalogs"].as_array().cloned().unwrap_or_default() {
            let searchable = c["extra"].as_array().into_iter().flatten().any(|e| s(e, "name") == "search")
                || c["extraSupported"].as_array().into_iter().flatten().any(|e| e.as_str() == Some("search"));
            if !searchable { continue; }
            let url = at(&a.base, &format!("catalog/{}/{}/search={}.json", crate::words::enc(&s(&c, "type")), crate::words::enc(&s(&c, "id")), crate::words::enc(q)));
            let (app, name, typ) = (app.clone(), s(&c, "name"), s(&c, "type"));
            let addon = s(&a.manifest, "name");
            tasks.push(Box::pin(async move {
                let v = get_json(&app, &url, Duration::from_secs(600)).await.ok()?;
                let metas: Vec<Value> = v["metas"].as_array()?.iter().take(40).map(compact_meta).collect();
                (!metas.is_empty()).then(|| json!({ "addon": addon, "name": format!("{name} — results"), "type": typ, "metas": metas }))
            }));
        }
    }
    let (rows, late) = all_of(tasks, quick, Option::is_some).await;
    (Value::Array(rows.into_iter().flatten().collect()), late)
}

/// What an add-on says about a title, as words to read: no pieces of a web page, no line breaks in a name.
fn tidy(m: &mut Value) {
    if let Some(n) = m["name"].as_str() { m["name"] = json!(crate::links::one_line(n)); }
    if let Some(d) = m["description"].as_str().filter(|d| d.contains(['<', '&']) || d.len() > 3000) { m["description"] = json!(crate::links::words(d, 3000)); }
    for v in m["videos"].as_array_mut().into_iter().flatten() { for k in ["name", "title"] { if let Some(t) = v[k].as_str() { let c = crate::links::one_line(t); if c != t { v[k] = json!(c); } } } }
}

/// Addons don't all number episodes the same way: some use "number", some leave out the season
/// (anime), some send numbers as text. Make every episode have a season and episode number.
pub fn normalize_videos(m: &mut Value) {
    let Some(vs) = m["videos"].as_array_mut() else { return };
    let num = |v: &Value| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
    for v in vs.iter_mut() {
        let mut ep = num(&v["episode"]).or_else(|| num(&v["number"]));
        let mut se = num(&v["season"]);
        // fall back to the id: show:season:episode
        if let Some(id) = v["id"].as_str() {
            let (_, s2, e2) = split_video_id(id);
            if se.is_none() { se = s2; }
            if ep.is_none() { ep = e2; }
        }
        if se.is_none() && ep.is_some() { se = Some(1); }
        if let Some(s) = se { v["season"] = json!(s); }
        if let Some(e) = ep { v["episode"] = json!(e); }
    }
}

pub async fn meta(app: &App, typ: &str, id: &str) -> Result<Value> { meta_newer(app, typ, id, 3600).await }
/// `secs`: how old remembered details may be.
async fn meta_newer(app: &App, typ: &str, id: &str, secs: u64) -> Result<Value> {
    let list: Vec<String> = app.db.addons().iter().filter(|a| supports(&a.manifest, "meta", typ, Some(id))).map(|a| at(&a.base, &format!("meta/{}/{}.json", crate::words::enc(typ), crate::words::enc(id)))).collect();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    // The first of your add-ons that knows it. One that's slow, or has nothing, doesn't hold up the next.
    let (mut next, mut busy) = (0, 0);
    let mut wrong = None; // (one that didn't answer isn't one that doesn't know it)
    loop {
        if let Some(url) = list.get(next) {
            let (app, url, tx) = (app.clone(), url.clone(), tx.clone());
            tokio::spawn(async move { let _ = tx.send(get_json(&app, &url, Duration::from_secs(secs)).await.map(|v| Some(v["meta"].clone()).filter(Value::is_object))); });
            next += 1;
            busy += 1;
        } else if busy == 0 { break; }
        match tokio::time::timeout(if next < list.len() { PATIENCE } else { Duration::from_secs(60) }, rx.recv()).await {
            Ok(Some(Ok(Some(mut m)))) => { normalize_videos(&mut m); tidy(&mut m); return Ok(m); }
            Ok(Some(r)) => { busy -= 1; if let Err(e) = r { if !e.to_string().contains("(404)") { wrong = Some(e); } } }
            Ok(None) => break,
            Err(_) => if next >= list.len() { break },
        }
    }
    if let Some(e) = wrong { return Err(e); }
    bail!("None of your add-ons knows this title. Add one with descriptions, like Cinemeta, in Settings → Add-ons")
}

pub async fn streams(app: &App, typ: &str, id: &str) -> Value { streams_quick(app, typ, id, false).await }
/// `quick`: without waiting for the slow add-ons ("late" in the answer says whether there are any).
pub async fn streams_quick(app: &App, typ: &str, id: &str, quick: bool) -> Value {
    let mut tasks: Vec<Asked<(String, Result<Value>)>> = vec![];
    for a in app.db.addons() {
        if !supports(&a.manifest, "stream", typ, Some(id)) { continue; }
        let url = at(&a.base, &format!("stream/{}/{}.json", crate::words::enc(typ), crate::words::enc(id)));
        let (app, addon) = (app.clone(), s(&a.manifest, "name"));
        tasks.push(Box::pin(async move {
            let v = get_json(&app, &url, Duration::from_secs(600)).await;
            (addon, v)
        }));
    }
    let mut out = vec![];
    let mut errors = vec![];
    let (got, late) = all_of(tasks, quick, |x: &(String, Result<Value>)| x.1.as_ref().is_ok_and(|v| v["streams"].as_array().is_some_and(|l| !l.is_empty()))).await;
    for (addon, v) in got {
        match v {
            Ok(v) => {
                for st in v["streams"].as_array().cloned().unwrap_or_default() {
                    // (by what's filled in: some send every field, most of them empty)
                    let has = |k: &str| st[k].as_str().is_some_and(|x| !x.trim().is_empty());
                    let kind = if has("infoHash") { "torrent" } else if has("ytId") { "youtube" }
                        else if has("url") { "direct" } else if has("externalUrl") { "external" } else { continue };
                    let mut st = st;
                    st["addon"] = json!(addon);
                    st["kind"] = json!(kind);
                    let at = attrs(&st);
                    st["score"] = json!(score(&at, &app.settings()));
                    st["attrs"] = at;
                    out.push(st);
                }
            }
            Err(e) => errors.push(json!({ "addon": addon, "error": e.to_string() })),
        }
    }
    out.sort_by(|a, b| b["score"].as_f64().unwrap_or(0.0).total_cmp(&a["score"].as_f64().unwrap_or(0.0)));
    json!({ "streams": out, "errors": errors, "late": late })
}

/// Subtitles for a title from every subtitle addon (OpenSubtitles by default), as they order them. `said`: what's known about
/// the file ("filename", "videoSize", "videoHash"), so the ones that were made for it come first.
pub async fn all_subtitles(app: &App, typ: &str, id: &str, said: &[(&str, String)]) -> Result<Vec<Value>> {
    let (mut out, mut asked, mut wrong): (Vec<Value>, usize, Option<anyhow::Error>) = (vec![], 0, None);
    let more = said.iter().filter(|x| !x.1.is_empty()).map(|(k, v)| format!("{k}={}", crate::words::enc(v))).collect::<Vec<_>>().join("&");
    for a in app.db.addons() {
        if !supports(&a.manifest, "subtitles", typ, Some(id)) { continue; }
        asked += 1;
        let plain = format!("subtitles/{}/{}", crate::words::enc(typ), crate::words::enc(id));
        let list = |r: &Result<Value>| r.as_ref().ok().and_then(|v| v["subtitles"].as_array().cloned()).filter(|l| !l.is_empty());
        let mut r = if more.is_empty() { Err(anyhow!("-")) } else { get_json(app, &at(&a.base, &format!("{plain}/{more}.json")), Duration::from_secs(6 * 3600)).await };
        // (one that is only files on a server knows nothing about file names)
        if list(&r).is_none() { r = get_json(app, &at(&a.base, &format!("{plain}.json")), Duration::from_secs(6 * 3600)).await; }
        let name = s(&a.manifest, "name");
        match list(&r) { Some(l) => out.extend(l.into_iter().map(|mut x| { x["by"] = json!(name); x })), None => if let Err(e) = r { wrong = Some(e); } }
    }
    if asked == 0 { bail!("None of your sources has subtitles for this. Add one in Settings → Sources, like OpenSubtitles."); }
    if let (true, Some(e)) = (out.is_empty(), wrong) { return Err(e); }
    let mut seen = std::collections::HashSet::new();
    out.retain(|x| x["url"].as_str().is_some_and(|u| u.starts_with("http") && seen.insert(u.to_string())));
    Ok(out)
}
/// A few of them, for a short menu.
pub async fn subtitles(app: &App, typ: &str, id: &str) -> Vec<Value> {
    let mut out = all_subtitles(app, typ, id, &[]).await.unwrap_or_default();
    // English first, then keep at most a few per language so the menu stays short.
    out.sort_by_key(|x| !crate::media::is_english(x["lang"].as_str().unwrap_or(""), ""));
    let mut per: HashMap<String, usize> = HashMap::new();
    out.retain(|x| { let n = per.entry(s(x, "lang")).or_default(); *n += 1; *n <= 3 });
    out
}

/// What a stream's name/description says about it (as add-ons for torrents write it).
pub fn attrs(st: &Value) -> Value {
    let text = format!("{} {} {}", s(st, "name"), s(st, "title"), s(st, "description"));
    let low = text.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    let res = if has("2160p") || has("4k") || has("uhd") { 2160 } else if has("1440p") { 1440 } else if has("1080p") { 1080 }
        else if has("720p") { 720 } else if has("480p") || has("576p") || has("sd") || has("dvdrip") { 480 } else { 0 };
    let num_after = |marker: &str| -> Option<String> {
        let i = text.find(marker)? + marker.len();
        Some(text[i..].trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect::<String>().replace(',', ""))
    };
    let seeders = num_after("👤").and_then(|n| n.parse::<i64>().ok());
    let size_gb = num_after("💾").and_then(|n| n.parse::<f64>().ok()).map(|n| {
        let after = &text[text.find("💾").unwrap()..];
        if after.chars().take(16).collect::<String>().to_uppercase().contains("MB") { n / 1024.0 } else { n }
    }).or_else(|| st["behaviorHints"]["videoSize"].as_f64().map(|b| b / 1_073_741_824.0));
    let flags = text.matches(|c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)).count() / 2;
    let english_flag = text.contains("🇬🇧") || text.contains("🇺🇸");
    let dual = low.contains("dual audio") || low.contains("dual-audio") || has("dual") || low.contains("multi audio") || has("multi")
        || (english_flag && flags >= 2);
    let eng_dub = low.contains("eng dub") || low.contains("english dub") || has("dubbed") || has("dub") || (dual && english_flag);
    let source = ["bluray", "web", "webrip", "hdtv", "dvdrip"].iter().find(|w| has(w)).copied().unwrap_or("");
    json!({
        "res": res, "seeders": seeders, "size_gb": size_gb,
        "hevc": has("x265") || has("hevc") || has("h265"), "av1": has("av1"), "hdr": has("hdr") || has("dv") || low.contains("dolby vision"),
        "cam": has("cam") || has("hdcam") || has("telesync") || has("ts") || has("scr") || has("hdts"),
        "dual": dual, "eng_dub": eng_dub, "remux": has("remux"),
        "source": source,
    })
}

/// Higher is better: your quality first, then dual audio / English dub, then healthy torrents.
pub fn score(a: &Value, set: &crate::db::Settings) -> f64 {
    let want = match set.lines() { Some(1440) | None => 1080, Some(l) => l }; // (films hardly come in 1440 lines: that's for YouTube)
    let res = a["res"].as_i64().unwrap_or(0);
    let mut sc = match res {
        0 => 5.0,
        r if r == want => 40.0,
        r if r > want => 28.0 - ((r - want) as f64 / 400.0),
        r => 22.0 - ((want - r) as f64 / 120.0),
    };
    if a["cam"] == true { sc -= 120.0; }
    if set.prefer_dual && a["dual"] == true { sc += 30.0; }
    if a["eng_dub"] == true { sc += if set.prefer_dub { 25.0 } else { 8.0 }; }
    if let Some(sd) = a["seeders"].as_i64() {
        sc += ((sd.max(0) as f64) + 1.0).log10() * 9.0;
        if sd == 0 { sc -= 25.0; }
    }
    if let (Some(gb), true) = (a["size_gb"].as_f64(), set.max_size_gb > 0.0) {
        if gb > set.max_size_gb { sc -= 60.0; }
    }
    // The phone's chip can't decode it: the processor would, slowly.
    if ["av1", "hevc"].iter().any(|c| a[*c] == true && crate::yt::device::lacks(c)) { sc -= 45.0; }
    if a["remux"] == true { sc -= 4.0; } // enormous files for little visible gain
    sc
}

fn magnet_for(st: &Value, title: &str) -> Option<String> {
    let hash = s(st, "infoHash");
    if hash.len() != 40 { return None; }
    let mut m = format!("magnet:?xt=urn:btih:{hash}&dn={}", crate::words::enc(title));
    for src in st["sources"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some(tr) = src.strip_prefix("tracker:") {
            m.push_str(&format!("&tr={}", crate::words::enc(tr)));
        }
    }
    Some(m)
}

/// Turn a chosen stream into a library item (and start it). Returns the item to play.
pub async fn take(app: &App, st: &Value, title: &str, download: bool, meta: Option<(&str, &str)>) -> Result<Value> {
    let direct = matches!(s(st, "kind").as_str(), "direct" | "youtube");
    let mut res = take_inner(app, st, title, download && !direct).await?;
    if let (Some((t, id)), Some(item)) = (meta, res["item"].as_i64()) {
        app.db.set_meta(item, t, id);
        same_place(app, item, id);
        if let Ok(src) = group_under_title(app, item, t, id).await { res["source"] = json!(src); }
    }
    // (only now that it's known to be a movie or an episode: those may have to wait for the night)
    if let (true, Some(item)) = (download && direct, res["item"].as_i64()) { jobs::enqueue_download(app, item, ""); }
    Ok(res)
}

/// Another source for what you were watching: it goes on where you were, and a link that was only a link is forgotten.
fn same_place(app: &App, item: i64, vid: &str) {
    let mut old: Vec<_> = app.db.items_with_meta(vid).into_iter().filter(|i| i.id != item).collect();
    old.sort_by_key(|i| std::cmp::Reverse(i.last_played));
    if let (Some(me), Some(was)) = (app.db.item(item), old.first()) {
        if me.position < 10.0 && was.position > 10.0 && !was.watched && !me.watched { app.db.set_progress(item, was.position, was.duration); }
        if was.watched && !me.watched { app.db.set_watched(&[item], true); }
    }
    for o in old { if o.status != "done" && direct(app, o.id).is_some() && !app.jobs.active_for(o.id) { app.db.delete_item(o.id); } }
}

/// "tt0944947:2:5" → ("tt0944947", Some(2), Some(5)); "kitsu:1376:12" → ("kitsu:1376", Some(1), Some(12)).
pub fn split_video_id(id: &str) -> (String, Option<i64>, Option<i64>) {
    let parts: Vec<&str> = id.split(':').collect();
    let num = |s: &str| s.parse::<i64>().ok();
    match parts.as_slice() {
        [base] => (base.to_string(), None, None),
        // (a name of a site has no numbers in it, an id has: "zz12:1:2" is a show, "mal:20:3" the third episode of number 20)
        [base, s, e] if base.contains(|c: char| c.is_ascii_digit()) => (base.to_string(), num(s), num(e)),
        [prefix, base, e] => (format!("{prefix}:{base}"), Some(1), num(e)),
        [prefix, base, s, e] => (format!("{prefix}:{base}"), num(s), num(e)),
        [base, e] => (base.to_string(), Some(1), num(e)),
        _ => (id.to_string(), None, None),
    }
}

/// Everything you pick in Discover lives under one entry per show (with seasons) or movie,
/// instead of one entry per torrent.
pub async fn group_under_title(app: &App, item: i64, typ: &str, video_id: &str) -> Result<i64> {
    let (base, season, episode) = split_video_id(video_id);
    let m = meta(app, typ, &base).await.unwrap_or(Value::Null);
    let name = m["name"].as_str().map(String::from).unwrap_or_else(|| app.db.item(item).map(|i| i.title).unwrap_or_default());
    let poster = s(&m, "poster");
    let is_show = typ == "series" || typ == "anime" || season.is_some() || episode.is_some();
    let src = app.db.upsert_source(&format!("{}:{typ}:{base}", if is_show { "show" } else { "movie" }), &name, if is_show { "show" } else { "movie" }, &poster)?;
    let (mut title, mut thumb) = (String::new(), String::new());
    if is_show {
        let v = m["videos"].as_array().and_then(|vs| vs.iter().find(|v| v["id"].as_str() == Some(video_id)).cloned()).unwrap_or(Value::Null);
        let ep_name = v["title"].as_str().or(v["name"].as_str()).unwrap_or("").to_string();
        title = match (season, episode) {
            (Some(s), Some(e)) => format!("S{s:02}E{e:02}{}", if ep_name.is_empty() { String::new() } else { format!(" · {ep_name}") }),
            (_, Some(e)) => format!("Episode {e}{}", if ep_name.is_empty() { String::new() } else { format!(" · {ep_name}") }),
            _ => ep_name,
        };
        thumb = s(&v, "thumbnail");
    } else if !name.is_empty() {
        title = name.clone();
        thumb = poster.clone();
    }
    app.db.move_item(item, src, if is_show { season } else { None }, episode, &title, &thumb);
    Ok(src)
}

/// One-time tidy-up for libraries from older versions: put Discover picks under their show.
pub async fn regroup_old(app: &App) {
    for it in app.db.ungrouped_meta_items() {
        if let (Some(t), Some(id)) = (it.meta_type.as_deref(), it.meta_id.as_deref()) {
            let _ = group_under_title(app, it.id, t, id).await;
        }
    }
    app.db.no_empty_sources();
}

/// Can this source start? For a torrent: does anyone answer and hand over its details? Nothing is added yet.
pub async fn ready(app: &App, st: &Value, title: &str) -> Result<()> {
    if s(st, "kind") == "direct" {
        // (many of these work for a few hours only)
        let n = needs(st);
        let mut r = app.http.get(s(st, "url")).header("range", "bytes=0-1").timeout(Duration::from_secs(8));
        for (k, v) in n["headers"].as_object().into_iter().flatten() { if let Some(v) = v.as_str() { r = r.header(k.as_str(), v); } }
        if let Ok(a) = r.send().await { if matches!(a.status().as_u16(), 401 | 403 | 404 | 410) { bail!("This link doesn't work any more"); } }
        return Ok(());
    }
    if s(st, "kind") != "torrent" { return Ok(()); }
    let magnet = magnet_for(st, title).ok_or_else(|| anyhow!("This link from the source is broken. Take another one from the list"))?;
    let info = torrent::inspect(app, Some(magnet), None).await?;
    if !info["files"].as_array().is_some_and(|f| f.iter().any(|f| f["kind"] == "video" || f["kind"] == "audio")) { bail!("There's no video in this torrent. Take another one from the list"); }
    Ok(())
}

/// A film or episode whose link has run out: another link for the same one, best first, that does answer. It takes its place.
pub async fn new_link(app: &App, it: &crate::db::Item) -> Option<crate::db::Item> {
    let (typ, id) = (it.meta_type.as_deref().filter(|t| !t.is_empty())?, it.meta_id.as_deref().filter(|t| !t.is_empty())?);
    forget_streams(app, id);
    let found = streams(app, typ, id).await;
    let mut tried = 0;
    for st in found["streams"].as_array().into_iter().flatten().filter(|x| s(x, "kind") == "direct" && x["attrs"]["cam"] != true && s(x, "url") != it.url) {
        tried += 1;
        if tried > 5 { break; }
        if ready(app, st, &it.title).await.is_err() || !app.db.set_url(it.id, &s(st, "url")) { continue; }
        app.db.set_kv(&format!("direct:{}", it.id), &needs(st).to_string());
        eprintln!("  a new link for {}", it.id);
        return app.db.item(it.id);
    }
    None
}

/// What a link from an add-on needs to work: what its site wants to be told, and the subtitles that came with it.
fn needs(st: &Value) -> Value {
    let headers: serde_json::Map<String, Value> = st["behaviorHints"]["proxyHeaders"]["request"].as_object().into_iter().flatten()
        .filter(|(k, v)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && v.as_str().is_some_and(|v| !v.contains(['\n', '\r']))).map(|(k, v)| (k.clone(), v.clone())).collect();
    let subs: Vec<Value> = st["subtitles"].as_array().into_iter().flatten().filter(|x| x["url"].as_str().is_some_and(|u| u.starts_with("http"))).map(|x| json!({ "path": x["url"], "lang": x["lang"] })).collect();
    let h = &st["behaviorHints"];
    json!({ "headers": headers, "subs": subs, "at": now(), "filename": h["filename"], "videoHash": h["videoHash"], "videoSize": h["videoSize"].as_u64().map(|n| n.to_string()) })
}
/// The same for a library item, if it's such a link (it's played as it is; nothing has to be looked up).
pub fn direct(app: &App, item: i64) -> Option<Value> { app.db.kv(&format!("direct:{item}")).and_then(|v| serde_json::from_str(&v).ok()) }

async fn take_inner(app: &App, st: &Value, title: &str, download: bool) -> Result<Value> {
    match s(st, "kind").as_str() {
        "torrent" => {
            let magnet = magnet_for(st, title).ok_or_else(|| anyhow!("This link from the source is broken. Take another one from the list"))?;
            let turn = torrent::turn(&s(st, "infoHash"));
            let _one = turn.lock().await;
            let info = torrent::inspect(app, Some(magnet), None).await?;
            let files = info["files"].as_array().cloned().unwrap_or_default();
            let want = st.get("fileIdx").and_then(Value::as_u64).map(|i| i as usize).filter(|i| files.iter().any(|f| f["idx"] == *i))
                .or_else(|| {
                    files.iter().filter(|f| f["kind"] == "video" || f["kind"] == "audio")
                        .max_by_key(|f| f["len"].as_u64().unwrap_or(0))
                        .and_then(|f| f["idx"].as_u64()).map(|i| i as usize)
                })
                .ok_or_else(|| anyhow!("There's no video in this torrent. Take another one from the list"))?;
            let locked = files.iter().any(|f| f["idx"] == want && f["locked"] == true);
            if locked { bail!("That's a program, not a video, so Lumen doesn't open it. Take another one from the list"); }
            // Bring along the subtitles that belong to the chosen file.
            let mut pick = vec![want];
            let at = |i: usize| files.get(i).and_then(|f| f["idx"].as_u64()).map(|i| i as usize);
            let paths: Vec<String> = files.iter().map(|f| s(f, "path").replace('\\', "/")).collect();
            if let Some(v) = files.iter().position(|f| f["idx"] == want) { pick.extend(crate::subs::belongs(&paths[v], &paths).into_iter().filter_map(|x| at(x.0))); }
            let hash = info["hash"].as_str().unwrap_or("").to_string();
            let r = torrent::add(app, &hash, pick, !download).await?;
            if let Some(m) = magnet_for(st, title) { app.db.set_kv(&format!("magnet:{hash}"), &m); } // to find it again (torrent::again)
            if let Some(w) = r["paused_by_killswitch"].as_str() { bail!("{w}"); }
            // Play exactly the file the addon pointed at (not just the first one in the torrent).
            let item = app.db.item_id_by_url(&format!("torrent:{hash}/{want}")).map(Value::from).unwrap_or(r["first"].clone());
            Ok(json!({ "item": item, "source": r["source"], "warnings": info["warnings"] }))
        }
        "direct" | "youtube" => {
            let url = if s(st, "kind") == "youtube" { format!("https://www.youtube.com/watch?v={}", s(st, "ytId")) } else { s(st, "url") };
            let src = app.db.upsert_source(&format!("addon:{}", title), title, "playlist", "")?;
            let lower = url.to_lowercase();
            let audio = protect::AUDIO_EXT.iter().any(|e| lower.split('?').next().unwrap_or("").ends_with(&format!(".{e}")));
            let e = Entry { url, title: title.to_string(), uploader: s(st, "addon"), idx: now(), audio, ..Default::default() };
            let (id, _) = app.db.insert_item(src, &e)?;
            if s(st, "kind") == "direct" { app.db.set_kv(&format!("direct:{id}"), &needs(st).to_string()); }
            if download { jobs::enqueue_download(app, id, ""); }
            Ok(json!({ "item": id, "source": src }))
        }
        "external" => Ok(json!({ "external": s(st, "externalUrl") })),
        _ => bail!("Lumen can't play this kind of link. Take another one from the list"),
    }
}

// ---------------- one-click & bulk downloads ----------------

#[derive(serde::Deserialize, Default, Clone)]
pub struct Filters {
    /// Exact resolution to require (e.g. 1080); None = use your quality preference for ranking only.
    #[serde(default)] pub res: Option<i64>,
    #[serde(default)] pub dual_only: bool,
    #[serde(default)] pub max_gb: Option<f64>,
}

fn passes(st: &Value, f: &Filters, set: &crate::db::Settings) -> bool {
    let a = &st["attrs"];
    if a["cam"] == true { return false; }
    if let Some(r) = f.res { if a["res"].as_i64() != Some(r) { return false; } }
    if f.dual_only && a["dual"] != true && a["eng_dub"] != true { return false; }
    let cap = f.max_gb.or((set.max_size_gb > 0.0).then_some(set.max_size_gb));
    if let (Some(cap), Some(gb)) = (cap, a["size_gb"].as_f64()) { if gb > cap { return false; } }
    if a["seeders"].as_i64() == Some(0) { return false; }
    st["kind"] == "torrent" || st["kind"] == "direct" || st["kind"] == "youtube"
}

/// Pick the best stream for one movie/episode under the filters and start downloading it.
pub async fn grab(app: &App, typ: &str, vid: &str, title: &str, f: &Filters) -> Result<Value> {
    let set = app.settings();
    let pick = |l: &Value| l["streams"].as_array().into_iter().flatten().find(|st| passes(st, f, &set)).cloned();
    // One add-on can take half a minute to answer. When the others have it in the quality you want, that isn't waited for.
    let quick = streams_quick(app, typ, vid, true).await;
    let good = pick(&quick).filter(|b| quick["late"] != true || b["attrs"]["res"].as_i64() == Some(f.res.or(set.lines()).unwrap_or(2160)));
    let best = match good { Some(b) => Some(b), None => pick(&streams(app, typ, vid).await) }
        .ok_or_else(|| anyhow!("None of the sources has it in the quality or size you want. Pick one yourself from the list, or change it in Settings → Quality"))?;
    take(app, &best, title, true, Some((typ, vid))).await
}

/// The same, but nobody asked for it: it waits for Wi-Fi.
async fn grab_by_itself(app: &App, typ: &str, vid: &str, title: &str) -> Result<()> {
    let v = grab(app, typ, vid, title, &Filters::default()).await?;
    if let Some(i) = v["item"].as_i64() { jobs::by_itself(app, i); crate::card::quiet(i); }
    Ok(())
}

fn ep_title(name: &str, v: &Value) -> String {
    let (se, ep) = (v["season"].as_i64().unwrap_or(0), v["episode"].as_i64().unwrap_or(0));
    let t = v["title"].as_str().or(v["name"].as_str()).unwrap_or("");
    if t.is_empty() { format!("{name} S{se:02}E{ep:02}") } else { format!("{name} S{se:02}E{ep:02} — {t}") }
}

/// Is an episode out? With `since`: only what came out from that moment on (then a date is needed).
pub fn aired(v: &Value, since: Option<i64>) -> bool {
    let rel = v["released"].as_str().or(v["firstAired"].as_str()).unwrap_or("");
    let Some(t) = crate::clock::read(rel) else { return since.is_none() };
    crate::clock::out(rel) == Some(true) && since.is_none_or(|s| t >= s)
}

/// One click: a movie, a season, or a whole show. Runs in the background as one job.
pub fn bulk(app: &App, typ: String, id: String, season: Option<i64>, episodes: Vec<String>, f: Filters) -> u64 {
    let job = app.jobs.add_running(jobs::Job { kind: "bulk".into(), title: "Finding the best streams…".into(), ..Default::default() });
    let app = app.clone();
    tokio::spawn(async move {
        let res: Result<(usize, usize, usize)> = async {
            let m = meta(&app, &typ, &id).await?;
            let name = s(&m, "name");
            app.jobs.update(job, |j| j.title = if !episodes.is_empty() { format!("{name} — {} episodes", episodes.len()) } else { match season { Some(se) => format!("{name} — season {se}"), None if typ == "movie" => name.clone(), None => format!("{name} — all episodes") } });
            let mut targets: Vec<(String, String)> = if !episodes.is_empty() {
                let vids = m["videos"].as_array().cloned().unwrap_or_default();
                episodes.iter().map(|e| {
                    let title = vids.iter().find(|v| v["id"].as_str() == Some(e.as_str())).map(|v| ep_title(&name, v)).unwrap_or_else(|| format!("{name} {e}"));
                    (e.clone(), title)
                }).collect()
            } else if typ == "movie" || m["videos"].as_array().is_none_or(|v| v.is_empty()) {
                vec![(s(&m, "id").chars().next().map(|_| s(&m, "id")).unwrap_or(id.clone()), name.clone())]
            } else {
                let mut eps: Vec<Value> = m["videos"].as_array().cloned().unwrap_or_default().into_iter()
                    .filter(|v| season.map_or(v["season"].as_i64().unwrap_or(0) > 0, |se| v["season"].as_i64() == Some(se)))
                    .filter(|v| aired(v, None)).collect();
                eps.sort_by_key(|v| (v["season"].as_i64().unwrap_or(0), v["episode"].as_i64().unwrap_or(0)));
                eps.iter().map(|v| (s(v, "id"), ep_title(&name, v))).collect()
            };
            targets.retain(|(vid, _)| !vid.is_empty());
            let total = targets.len();
            let (mut ok, mut skipped, mut failed) = (0, 0, 0);
            let mut why = String::new();
            for (n, (vid, title)) in targets.iter().enumerate() {
                if app.jobs.get(job).is_some_and(|j| j.status == "cancelled") { break; }
                app.jobs.update(job, |j| { j.stage = if total == 1 { "Looking for the best source".into() } else { format!("{} of {total} · {title}", n + 1) }; j.progress = n as f32 / total.max(1) as f32 * 100.0; });
                if app.db.saved_meta(vid) { skipped += 1; continue; }
                match grab(&app, &typ, vid, title, &f).await {
                    Ok(_) => ok += 1,
                    Err(e) => { failed += 1; if total == 1 { why = e.to_string(); } protect::log(&app, "info", &format!("{title}: {e}")); }
                }
            }
            if !why.is_empty() { bail!("{why}"); }
            Ok((ok, skipped, failed))
        }.await;
        app.jobs.update(job, |j| {
            j.finished = now();
            j.progress = 100.0;
            match res {
                Ok((ok, skipped, failed)) => {
                    j.status = if ok == 0 && failed > 0 { "error".into() } else { "done".into() };
                    let l: Vec<String> = [(ok, "started"), (skipped, "you already have"), (failed, "not found in the quality or size you want")].into_iter().filter(|x| x.0 > 0).map(|(n, w)| format!("{n} {w}")).collect();
                    j.stage = if l.is_empty() { "Nothing to download".into() } else { l.join(" · ") };
                    if ok == 0 && failed > 0 { j.error = j.stage.clone(); }
                }
                Err(e) => { j.status = "error".into(); j.error = e.to_string(); }
            }
        });
    });
    job
}

/// While you watch an episode, fetch the next one in advance.
pub async fn get_next_ahead(app: &App, typ: &str, vid: &str) -> Result<Option<String>> {
    let m = meta(app, typ, &split_video_id(vid).0).await?;
    let mut eps: Vec<Value> = m["videos"].as_array().cloned().unwrap_or_default().into_iter()
        .filter(|v| v["season"].as_i64().unwrap_or(0) > 0 && aired(v, None)).collect();
    eps.sort_by_key(|v| (v["season"].as_i64().unwrap_or(0), v["episode"].as_i64().unwrap_or(0)));
    let Some(pos) = eps.iter().position(|v| v["id"].as_str() == Some(vid)) else { return Ok(None) };
    let Some(next) = eps.get(pos + 1) else { return Ok(None) };
    let nid = s(next, "id");
    if app.db.saved_meta(&nid) { return Ok(None); }
    let title = ep_title(&s(&m, "name"), next);
    grab_by_itself(app, typ, &nid, &title).await?;
    Ok(Some(title))
}

/// Followed shows: tells about newly aired episodes, and downloads them (Settings → Notifications).
pub async fn check_follows(app: &App, hours: i64, how: crate::news::How) {
    for (typ, id, name, poster, added_at, last_check) in app.db.follows() {
        if typ == "movie" || crate::clock::ago(last_check) < hours * 3600 { continue; } // (a movie in your list is just that)
        let download = app.settings().follow_download;
        // While Lumen is closed nothing can download, so it looks again at the next start.
        if !(how.light && download) { app.db.follow_checked(&id); }
        // (nobody answered: once more in half an hour)
        let Ok(m) = meta_newer(app, &typ, &id, 60).await else { app.db.follow_again(&id, now() - hours * 3600 + 1800); continue };
        // Only episodes that air on or after the day you followed the show.
        let since = added_at.min(now()).div_euclid(86_400) * 86_400;
        let seen: std::collections::HashSet<String> = app.db.seen(&id).into_iter().collect();
        let mut eps: Vec<Value> = m["videos"].as_array().cloned().unwrap_or_default().into_iter()
            .filter(|v| v["season"].as_i64().unwrap_or(0) > 0 && aired(v, Some(since))).collect();
        eps.sort_by_key(|v| (v["season"].as_i64().unwrap_or(0), v["episode"].as_i64().unwrap_or(0)));
        for v in eps {
            let vid = s(&v, "id");
            // (one you've seen already isn't news)
            if vid.is_empty() || app.db.have_meta(&vid) || seen.contains(&vid) { continue; }
            let title = ep_title(&name, &v);
            if aired(&v, Some(now() - 7 * 86_400)) {
                let text = title.strip_prefix(&name).unwrap_or(&title).trim();
                let open = json!({ "to": "show", "type": typ, "id": id, "name": name, "poster": poster });
                crate::news::add(app, crate::news::News { kind: "shows", key: &format!("ep:{vid}"), title: &name, text, open }, how);
            }
            // (not again and again what you removed a month ago)
            if how.light || !download || !aired(&v, Some(now() - 21 * 86_400)) { continue; }
            match grab_by_itself(app, &typ, &vid, &title).await {
                Ok(_) => protect::log(app, "info", &format!("New episode downloading: {title}")),
                Err(e) => protect::log(app, "info", &format!("{title}: {e}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lists_to_look_through() {
        let app = crate::test_app();
        let m = json!({ "id": "x", "name": "Films", "catalogs": [
            { "type": "movie", "id": "top", "name": "Popular", "extra": [{ "name": "genre", "options": ["Action", "Drama"] }, { "name": "skip" }] },
            { "type": "movie", "id": "year", "extra": [{ "name": "genre", "isRequired": true, "options": ["2026", "2025"] }] },
            { "type": "movie", "id": "find", "extra": [{ "name": "search", "isRequired": true }] },
            { "type": "series", "id": "old", "name": "Old way", "genres": ["War"], "extraSupported": ["genre", "skip"], "extraRequired": [] },
            { "type": "series", "id": "odd", "extra": [{ "name": "genre", "isRequired": true }] },
            { "type": "series", "id": "a|b", "name": "Bars" }] });
        app.db.addon_add("https://a.example/secret-key/manifest.json", "https://a.example/secret-key", &m).unwrap();
        let l = lists(&app);
        let ids: Vec<String> = l.iter().map(|x| x["key"].as_str().unwrap().split_once('|').unwrap().1.to_string()).collect();
        assert_eq!(ids, ["movie|top", "movie|year", "series|old", "series|a|b"]);
        assert_eq!((l[0]["skip"].clone(), l[1]["skip"].clone(), l[2]["skip"].clone(), l[1]["needs"].clone(), l[2]["genres"][0].clone()), (json!(true), json!(false), json!(true), json!(true), json!("War")));
        assert!(!serde_json::to_string(&l).unwrap().contains("secret-key"), "an add-on's address can have a key in it");
    }
    /// The list came only when the slowest add-on had answered (25 s, with one that hung).
    #[tokio::test]
    async fn slow_ones_dont_hold_up_the_quick() {
        let ask = |secs: u64, v: i32| -> Asked<i32> { Box::pin(async move { tokio::time::sleep(Duration::from_millis(secs * 200)).await; v }) };
        let t = tokio::time::Instant::now();
        assert_eq!(all_of(vec![ask(25, 1), ask(1, 2), ask(2, 3)], true, |v| *v > 0).await, (vec![2, 3], true));
        assert!(t.elapsed() < Duration::from_secs(4) && PATIENCE < Duration::from_secs(3));
        // (nothing good yet: then it does wait)
        assert_eq!(all_of(vec![ask(9, 1), ask(1, 0)], true, |v| *v > 0).await, (vec![1, 0], false));
        assert_eq!(all_of(vec![ask(9, 1), ask(1, 2)], false, |v| *v > 0).await, (vec![1, 2], false));
        assert_eq!(all_of(vec![], true, |v: &i32| *v > 0).await, (vec![], false));
    }

    #[test]
    fn normalize_eps() {
        let mut m = json!({"videos": [
            {"id": "kitsu:1:3", "number": 3, "title": "a"},
            {"id": "tt1:2:5", "season": "2", "episode": 5},
            {"id": "x", "title": "trailer"}
        ]});
        normalize_videos(&mut m);
        assert_eq!(m["videos"][0]["season"], 1);
        assert_eq!(m["videos"][0]["episode"], 3);
        assert_eq!(m["videos"][1]["season"], 2);
        assert!(m["videos"][2]["season"].is_null());
    }

    #[tokio::test]
    async fn links_with_needs() {
        let app = crate::test_app();
        let st = json!({ "kind": "direct", "url": "https://x.example/play/1", "behaviorHints": { "proxyHeaders": { "request": { "Referer": "https://x.example/", "Bad\r\nOne": "x", "X": "a\r\nb" } } }, "subtitles": [{ "url": "https://x.example/1.srt", "lang": "eng" }, { "url": "/etc/passwd" }] });
        let item = take_inner(&app, &st, "A film", false).await.unwrap()["item"].as_i64().unwrap();
        let d = direct(&app, item).unwrap();
        assert_eq!(d["headers"], json!({ "Referer": "https://x.example/" }));
        assert_eq!(d["subs"], json!([{ "path": "https://x.example/1.srt", "lang": "eng" }]));
        assert!(direct(&app, item + 1).is_none());
    }

    #[test]
    fn video_ids() {
        assert_eq!(split_video_id("tt0944947:2:5"), ("tt0944947".into(), Some(2), Some(5)));
        assert_eq!(split_video_id("tt0111161"), ("tt0111161".into(), None, None));
        assert_eq!(split_video_id("kitsu:1376:12"), ("kitsu:1376".into(), Some(1), Some(12)));
        assert_eq!(split_video_id("mal:20:3"), ("mal:20".into(), Some(1), Some(3)));
        assert_eq!(split_video_id("tmdb:123:2:4"), ("tmdb:123".into(), Some(2), Some(4)));
        assert_eq!(split_video_id("zz12:1:2"), ("zz12".into(), Some(1), Some(2)));
    }

    #[test]
    fn manifest_urls() {
        assert_eq!(normalize("stremio://x.example/abc/manifest.json").unwrap().1, "https://x.example/abc");
        assert_eq!(normalize("https://x.example/cfg=1").unwrap().0, "https://x.example/cfg=1/manifest.json");
        assert!(normalize("ftp://nope").is_err());
        // the page it's set up on, a key behind the "?", and Stremio's own page
        assert_eq!(normalize("https://x.example/q=1/configure").unwrap().0, "https://x.example/q=1/manifest.json");
        let (m, b) = normalize("https://x.example/manifest.json?key=a").unwrap();
        assert_eq!((m.as_str(), at(&b, "stream/movie/tt1.json").as_str()), ("https://x.example/manifest.json?key=a", "https://x.example/stream/movie/tt1.json?key=a"));
        assert_eq!(normalize("https://web.stremio.com/#/addons?addon=https%3A%2F%2Fx.example%2Fmanifest.json").unwrap().1, "https://x.example");
    }

    #[test]
    fn resource_matching() {
        let m = json!({ "types": ["movie", "series"], "idPrefixes": ["tt"], "resources": ["stream"] });
        assert!(supports(&m, "stream", "movie", Some("tt0111161")));
        assert!(!supports(&m, "stream", "movie", Some("kitsu:1")));
        assert!(!supports(&m, "meta", "movie", Some("tt0111161")));
        let m2 = json!({ "types": ["movie"], "resources": [{ "name": "meta", "types": ["series"], "idPrefixes": ["yt"] }] });
        assert!(supports(&m2, "meta", "series", Some("yt:abc")));
    }

    #[test]
    fn stream_attrs_and_ranking() {
        let set = crate::db::Settings::default();
        let a = attrs(&json!({ "name": "Streams\n1080p", "title": "Show.S01E01.1080p.WEB.x265 Dual Audio\n👤 250 💾 1.4 GB ⚙️ Site\n🇯🇵 / 🇬🇧" }));
        assert_eq!(a["res"], 1080); assert_eq!(a["seeders"], 250); assert_eq!(a["dual"], true); assert_eq!(a["eng_dub"], true);
        assert!((a["size_gb"].as_f64().unwrap() - 1.4).abs() < 0.01);
        let b = attrs(&json!({ "name": "Streams\n2160p", "title": "Show.S01E01.2160p.WEB\n👤 900 💾 9 GB" }));
        let c = attrs(&json!({ "name": "Streams\n1080p", "title": "Movie.2024.HDCAM\n👤 5000 💾 800 MB" }));
        assert_eq!(c["cam"], true); assert!((c["size_gb"].as_f64().unwrap() - 0.78).abs() < 0.01);
        assert!(score(&a, &set) > score(&b, &set), "1080p dual audio beats 4K for a 1080p preference");
        assert!(score(&b, &set) > score(&c, &set), "cam is last");
    }

    #[test]
    fn dates() {
        assert!(aired(&json!({ "released": "2000-01-01T00:00:00.000Z" }), None));
        assert!(!aired(&json!({ "released": "2999-01-01T00:00:00.000Z" }), None));
        assert!(!aired(&json!({ "released": "2020-01-01T00:00:00.000Z" }), Some(1_609_459_200)));
    }

    #[test]
    fn magnets() {
        let st = json!({ "infoHash": "0123456789abcdef0123456789abcdef01234567", "sources": ["tracker:udp://t.example:80/announce", "dht:x"] });
        let m = magnet_for(&st, "My Title").unwrap();
        assert!(m.starts_with("magnet:?xt=urn:btih:0123456789abcdef"));
        assert!(m.contains("&tr=udp%3A%2F%2Ft.example%3A80%2Fannounce"));
        assert!(m.contains("dn=My%20Title"));
    }
}

//! Stremio addon support: add any addon by its manifest.json URL, browse catalogs, search,
//! open titles (seasons/episodes) and get streams. Torrent streams go through Lumen's own
//! torrent engine, so the kill switch, risky-file blocking and virus scanning still apply.
use crate::{db::{now, Entry}, jobs, protect, torrent, App};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Mutex, time::{Duration, Instant}};

#[derive(Default)]
pub struct Addons {
    cache: Mutex<HashMap<String, (Value, Instant)>>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Accept "stremio://…" and plain URLs; return (manifest URL, base URL).
pub fn normalize(url: &str) -> Result<(String, String)> {
    let mut u = url.trim().to_string();
    if let Some(rest) = u.strip_prefix("stremio://") {
        u = format!("https://{rest}");
    }
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        bail!("Paste the addon's manifest.json link");
    }
    if !u.ends_with("/manifest.json") {
        u = format!("{}/manifest.json", u.trim_end_matches('/'));
    }
    let base = u.trim_end_matches("/manifest.json").to_string();
    Ok((u, base))
}

pub const CINEMETA: &str = "https://v3-cinemeta.strem.io/manifest.json";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36 Lumen";

fn has_catalogs(m: &Value) -> bool {
    m["catalogs"].as_array().is_some_and(|c| !c.is_empty())
}

/// Like Stremio: make sure there's always a catalog (Cinemeta) so stream-only addons
/// such as Torrentio have titles to work with. Called at startup and after adding an addon.
pub async fn ensure_catalog(app: &App) -> Option<String> {
    let addons = app.db.addons();
    if addons.iter().any(|a| has_catalogs(&a.manifest)) || app.settings().cinemeta_removed {
        return None;
    }
    match add(app, CINEMETA).await {
        Ok(m) => Some(s(&m, "name")),
        Err(e) => { eprintln!("  couldn't add Cinemeta: {e}"); None }
    }
}

async fn get_json(app: &App, url: &str, ttl: Duration) -> Result<Value> {
    if let Some((v, t)) = app.addons.cache.lock().unwrap().get(url) {
        if t.elapsed() < ttl {
            return Ok(v.clone());
        }
    }
    let r = app.http.get(url).header(reqwest::header::USER_AGENT, UA).timeout(Duration::from_secs(25)).send().await
        .map_err(|e| anyhow!("Couldn't reach {}: {e}", url.split('/').nth(2).unwrap_or(url)))?;
    if !r.status().is_success() {
        bail!("Addon answered {}", r.status());
    }
    let v: Value = r.json().await.map_err(|_| anyhow!("The addon sent something that isn't addon data"))?;
    app.addons.cache.lock().unwrap().insert(url.to_string(), (v.clone(), Instant::now()));
    Ok(v)
}

pub async fn add(app: &App, url: &str) -> Result<Value> {
    let (manifest_url, base) = normalize(url)?;
    let m = get_json(app, &manifest_url, Duration::from_secs(0)).await
        .map_err(|e| anyhow!("Couldn't load that addon: {e}"))?;
    if s(&m, "id").is_empty() || m.get("resources").is_none() {
        bail!("That link isn't a Stremio addon manifest");
    }
    app.db.addon_add(&manifest_url, &base, &m)?;
    protect::log(app, "info", &format!("Addon added: {}", s(&m, "name")));
    Ok(m)
}

/// Does this addon offer `resource` for this type and id?
fn supports(m: &Value, resource: &str, typ: &str, id: Option<&str>) -> bool {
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

fn enc(x: &str) -> String {
    x.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

fn compact_meta(m: &Value) -> Value {
    json!({
        "id": m["id"], "type": m["type"], "name": m["name"], "poster": m["poster"],
        "year": m.get("releaseInfo").or(m.get("year")), "rating": m.get("imdbRating"),
    })
}

/// All browsable catalogs (those that don't require extra input), with their first page.
pub async fn discover(app: &App) -> Value {
    let mut tasks = vec![];
    for a in app.db.addons() {
        for c in a.manifest["catalogs"].as_array().cloned().unwrap_or_default() {
            let required = c["extra"].as_array().into_iter().flatten()
                .any(|e| e["isRequired"].as_bool().unwrap_or(false))
                || c["extraRequired"].as_array().is_some_and(|r| !r.is_empty());
            if required { continue; }
            let url = format!("{}/catalog/{}/{}.json", a.base, enc(&s(&c, "type")), enc(&s(&c, "id")));
            let (app, name, addon) = (app.clone(), s(&c, "name"), s(&a.manifest, "name"));
            let typ = s(&c, "type");
            tasks.push(tokio::spawn(async move {
                let v = get_json(&app, &url, Duration::from_secs(1800)).await.ok()?;
                let metas: Vec<Value> = v["metas"].as_array()?.iter().take(40).map(compact_meta).collect();
                (!metas.is_empty()).then(|| json!({ "addon": addon, "name": name, "type": typ, "metas": metas }))
            }));
        }
    }
    let mut rows = vec![];
    for t in tasks {
        if let Ok(Some(r)) = t.await { rows.push(r); }
    }
    Value::Array(rows)
}

pub async fn search(app: &App, q: &str) -> Value {
    let mut tasks = vec![];
    for a in app.db.addons() {
        for c in a.manifest["catalogs"].as_array().cloned().unwrap_or_default() {
            let searchable = c["extra"].as_array().into_iter().flatten().any(|e| s(e, "name") == "search")
                || c["extraSupported"].as_array().into_iter().flatten().any(|e| e.as_str() == Some("search"));
            if !searchable { continue; }
            let url = format!("{}/catalog/{}/{}/search={}.json", a.base, enc(&s(&c, "type")), enc(&s(&c, "id")), enc(q));
            let (app, name, typ) = (app.clone(), s(&c, "name"), s(&c, "type"));
            let addon = s(&a.manifest, "name");
            tasks.push(tokio::spawn(async move {
                let v = get_json(&app, &url, Duration::from_secs(600)).await.ok()?;
                let metas: Vec<Value> = v["metas"].as_array()?.iter().take(40).map(compact_meta).collect();
                (!metas.is_empty()).then(|| json!({ "addon": addon, "name": format!("{name} — results"), "type": typ, "metas": metas }))
            }));
        }
    }
    let mut rows = vec![];
    for t in tasks {
        if let Ok(Some(r)) = t.await { rows.push(r); }
    }
    Value::Array(rows)
}

pub async fn meta(app: &App, typ: &str, id: &str) -> Result<Value> {
    for a in app.db.addons() {
        if !supports(&a.manifest, "meta", typ, Some(id)) { continue; }
        let url = format!("{}/meta/{}/{}.json", a.base, enc(typ), enc(id));
        if let Ok(v) = get_json(app, &url, Duration::from_secs(3600)).await {
            if v["meta"].is_object() {
                return Ok(v["meta"].clone());
            }
        }
    }
    bail!("None of your addons has details for this title. Add a catalog addon (like Cinemeta) in Discover → Addons.")
}

pub async fn streams(app: &App, typ: &str, id: &str) -> Value {
    let mut tasks = vec![];
    for a in app.db.addons() {
        if !supports(&a.manifest, "stream", typ, Some(id)) { continue; }
        let url = format!("{}/stream/{}/{}.json", a.base, enc(typ), enc(id));
        let (app, addon) = (app.clone(), s(&a.manifest, "name"));
        tasks.push(tokio::spawn(async move {
            let v = get_json(&app, &url, Duration::from_secs(600)).await;
            (addon, v)
        }));
    }
    let mut out = vec![];
    let mut errors = vec![];
    for t in tasks {
        let Ok((addon, v)) = t.await else { continue };
        match v {
            Ok(v) => {
                for st in v["streams"].as_array().cloned().unwrap_or_default() {
                    let kind = if st.get("infoHash").is_some() { "torrent" } else if st.get("ytId").is_some() { "youtube" }
                        else if st.get("url").is_some() { "direct" } else if st.get("externalUrl").is_some() { "external" } else { continue };
                    let mut st = st;
                    st["addon"] = json!(addon);
                    st["kind"] = json!(kind);
                    out.push(st);
                }
            }
            Err(e) => errors.push(json!({ "addon": addon, "error": e.to_string() })),
        }
    }
    json!({ "streams": out, "errors": errors })
}

fn magnet_for(st: &Value, title: &str) -> Option<String> {
    let hash = s(st, "infoHash");
    if hash.len() != 40 { return None; }
    let mut m = format!("magnet:?xt=urn:btih:{hash}&dn={}", enc(title));
    for src in st["sources"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some(tr) = src.strip_prefix("tracker:") {
            m.push_str(&format!("&tr={}", enc(tr)));
        }
    }
    Some(m)
}

/// Turn a chosen stream into a library item (and start it). Returns the item to play.
pub async fn take(app: &App, st: &Value, title: &str, download: bool) -> Result<Value> {
    match s(st, "kind").as_str() {
        "torrent" => {
            let magnet = magnet_for(st, title).ok_or_else(|| anyhow!("Broken torrent stream"))?;
            let info = torrent::inspect(app, Some(magnet), None).await?;
            let files = info["files"].as_array().cloned().unwrap_or_default();
            let want = st.get("fileIdx").and_then(Value::as_u64).map(|i| i as usize).filter(|i| files.iter().any(|f| f["idx"] == *i))
                .or_else(|| {
                    files.iter().filter(|f| f["kind"] == "video" || f["kind"] == "audio")
                        .max_by_key(|f| f["len"].as_u64().unwrap_or(0))
                        .and_then(|f| f["idx"].as_u64()).map(|i| i as usize)
                })
                .ok_or_else(|| anyhow!("No playable file in this torrent"))?;
            let locked = files.iter().any(|f| f["idx"] == want && f["locked"] == true);
            if locked { bail!("Blocked: that file is a program or script, not a video"); }
            // Bring along subtitles that sit next to the chosen file.
            let mut pick = vec![want];
            for f in &files {
                if f["kind"] == "subtitle" { if let Some(i) = f["idx"].as_u64() { pick.push(i as usize); } }
            }
            let hash = info["hash"].as_str().unwrap_or("").to_string();
            let r = torrent::add(app, &hash, pick).await?;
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
            if download { jobs::enqueue_download(app, id, ""); }
            Ok(json!({ "item": id, "source": src }))
        }
        "external" => Ok(json!({ "external": s(st, "externalUrl") })),
        _ => bail!("Unsupported stream"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_urls() {
        assert_eq!(normalize("stremio://x.example/abc/manifest.json").unwrap().1, "https://x.example/abc");
        assert_eq!(normalize("https://x.example/cfg=1").unwrap().0, "https://x.example/cfg=1/manifest.json");
        assert!(normalize("ftp://nope").is_err());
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
    fn magnets() {
        let st = json!({ "infoHash": "0123456789abcdef0123456789abcdef01234567", "sources": ["tracker:udp://t.example:80/announce", "dht:x"] });
        let m = magnet_for(&st, "My Title").unwrap();
        assert!(m.starts_with("magnet:?xt=urn:btih:0123456789abcdef"));
        assert!(m.contains("&tr=udp%3A%2F%2Ft.example%3A80%2Fannounce"));
        assert!(m.contains("dn=My%20Title"));
    }
}

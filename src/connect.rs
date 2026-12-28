//! "Add a source": one box for every kind. You give a link; Lumen finds out what it is by asking it, tries it, and says
//! what it found before anything is added. What it can't use, it says why.
use crate::again::Again;
use crate::{api::R, auth::Local, manga::one, msrc, App};
use anyhow::{anyhow, bail, Result};
use axum::{extract::State, routing::post, Extension, Json, Router};
use serde_json::{json, Value};
use std::time::Duration;

const MAX: usize = 12 << 20;

struct Got { url: String, status: u16, kind: String, body: Vec<u8>, check: bool }
impl Got {
    fn text(&self) -> String { String::from_utf8_lossy(&self.body).trim_start_matches('\u{feff}').trim_start().to_string() }
    fn first(&self) -> u8 { self.body.iter().find(|c| !c.is_ascii_whitespace() && **c != 0xEF && **c != 0xBB && **c != 0xBF).copied().unwrap_or(0) }
}

async fn get(url: &str, login: Option<(&str, &str)>) -> Result<Got> {
    let c = reqwest::Client::builder().user_agent(msrc::UA).connect_timeout(Duration::from_secs(12)).timeout(Duration::from_secs(40)).build()?;
    let mut r = c.get(url).header("Accept", "application/atom+xml, application/json, application/rss+xml, text/html;q=0.9, */*;q=0.8");
    if let Some((u, p)) = login { r = r.basic_auth(u, Some(p)); }
    let host = msrc::host_of(url);
    let mut r = r.again().await.map_err(|e| if e.is_timeout() { anyhow!("{host} took too long to answer") } else { anyhow!("Couldn't reach {host}. Check the address and your internet") })?;
    let h = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    let (kind, check, status, last) = (h("content-type"), h("cf-mitigated") == "challenge", r.status().as_u16(), r.url().to_string());
    let mut body = vec![];
    while let Some(b) = r.chunk().await.map_err(|_| anyhow!("{host} stopped in the middle of its answer. Try again"))? { body.extend_from_slice(&b); if body.len() > MAX { break; } }
    Ok(Got { url: last, status, kind, body, check })
}

/// Which tab it belongs to (the app's numbers: 1 YouTube, 2 Watch, 3 Read).
fn found(kind: &str, tab: i32, name: &str, about: String, url: &str) -> Value { json!({ "kind": kind, "tab": tab, "name": name, "about": about, "url": url }) }

/// A site that answers with a number instead of a page.
fn refused(host: &str, status: u16) -> String {
    match status {
        404 | 410 => format!("{host} has nothing at that address ({status}). Is the whole link there?"),
        401 | 403 => format!("{host} refuses ({status}). Maybe you have to sign in there, or it doesn't let apps in"),
        429 => format!("{host} wants a pause (429). Try again in a few minutes"),
        500.. => format!("{host} has a problem of its own ({status}). Try again later"),
        _ => format!("{host} answered with error {status}. Check the address"),
    }
}

/// What a link is. Nothing is added yet.
pub async fn look(app: &App, link: &str) -> Result<Value> {
    let mut link = link.trim().to_string();
    if link.is_empty() { bail!("Paste a link first"); }
    if link.starts_with("stremio://") { link = crate::addons::normalize(&link)?.0; }
    if link.starts_with("magnet:") { return Ok(found("link", 2, "A torrent", "Opens in Add a link, where you choose the files".into(), &link)); }
    if crate::ext::looks_like_store(&link) { return store(app, &link).await; }
    if !link.contains("://") {
        if !link.contains('.') || link.contains(' ') { bail!("That isn't a link. Links look like https://example.org"); }
        link = format!("https://{link}");
    }
    let u = reqwest::Url::parse(&link).map_err(|_| anyhow!("That doesn't look like a web address"))?;
    if !["http", "https"].contains(&u.scheme()) { bail!("Lumen can't open {}:// links", u.scheme()); }
    match crate::books::link_kind(&link) {
        "search" => return Ok(found("gutenberg", 3, "Project Gutenberg", "Already built in. Lumen opens its search: type a title or an author".into(), &link)),
        "book" => return Ok(found("book", 3, "A book", "Lumen saves it in Read → Books".into(), &link)),
        _ => {}
    }
    let host = u.host_str().unwrap_or("").trim_start_matches("www.").to_string();
    // Things you follow or play, not sources: the Add a link screen knows what to do with them.
    if ["youtube.com", "m.youtube.com", "music.youtube.com", "youtu.be", "vimeo.com", "soundcloud.com", "twitch.tv"].contains(&host.as_str()) && crate::music::spotify_ref(&link).is_none() && !(host == "music.youtube.com" && link.contains("list=")) { return Ok(found("link", 1, "A video or channel", "Opens in Add a link, where you can follow or download it".into(), &link)); }
    if crate::music::spotify_ref(&link).is_some() || host == "music.youtube.com" { return Ok(found("link", 0, "Music", "Opens in Music. A playlist becomes one of your own".into(), &link)); }
    if host == "github.com" { if let Ok(v) = store(app, &link).await { return Ok(v); } }
    let g = get(&link, None).await?;
    understand(app, &link, g, 0).await
}

async fn store(app: &App, link: &str) -> Result<Value> {
    let s = crate::ext::read_store(link).await?;
    let adult = s.list.iter().filter(|e| e["adult"] == 2).count();
    let mut v = found("store", 3, &s.name, format!("A store with {} for manga, made for Mihon", crate::words::some(s.list.len(), "source", "sources")), &s.url);
    v["count"] = json!(s.list.len());
    v["adult"] = json!(adult);
    v["exists"] = json!(one::<i64>(app, "SELECT COUNT(*) FROM xstores WHERE url=?1 OR key=?2", &[&s.url, &s.key]).unwrap_or(0) > 0);
    if !crate::ext::supported() { bail!("Stores with sources for Mihon only work in Lumen on a phone"); }
    Ok(v)
}

fn understand<'a>(app: &'a App, link: &'a str, g: Got, depth: u8) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value>> + Send + 'a>> {
    Box::pin(async move {
        let host = msrc::host_of(&g.url);
        if g.check { return Err(crate::ext::NeedsCheck { url: g.url.clone(), why: format!("{host} wants to check that you're a person first") }.into()); }
        if g.status == 401 { let mut v = found("catalog", 3, &host, "A private catalog: it asks for your name and password".into(), link); v["login"] = json!(true); return Ok(v); }
        let xml = g.kind.contains("xml") || g.text().starts_with("<?xml") || g.text().starts_with("<feed") || g.text().starts_with("<rss");
        let html = !xml && (g.kind.contains("html") || g.first() == b'<');
        if g.status >= 400 && !html { bail!(refused(&host, g.status)); }
        if g.first() == b'{' || g.first() == b'[' { if let Ok(j) = serde_json::from_slice::<Value>(g.text().as_bytes()) { return json_source(app, link, &g, j).await; } }
        if xml { return feed(app, link, &g).await; }
        if html { return page(app, link, &g, depth).await; }
        // Not text: the new form of a store's list, whatever it's called.
        if let Ok(v) = store(app, link).await { return Ok(v); }
        bail!("{host} sent a file Lumen doesn't know. Links that work: an add-on (manifest.json), a store (index.pb), a catalog (OPDS), a feed, or the page of a site");
    })
}

async fn json_source(app: &App, link: &str, g: &Got, j: Value) -> Result<Value> {
    let t = |v: &Value, k: &str| v[k].as_str().unwrap_or("").trim().to_string();
    let host = msrc::host_of(&g.url);
    // Stremio add-ons
    if j["id"].is_string() && j["resources"].is_array() {
        let res: Vec<String> = j["resources"].as_array().unwrap().iter().filter_map(|r| r.as_str().or(r["name"].as_str()).map(String::from)).collect();
        let types: Vec<String> = j["types"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(|x| match x { "movie" => "movies".into(), "series" => "shows".into(), "tv" => "live TV".into(), x => x.to_string() }).collect();
        let mut can = vec![];
        if res.iter().any(|r| r == "stream") { can.push("places to watch from"); }
        if res.iter().any(|r| r == "catalog") && j["catalogs"].as_array().is_some_and(|c| !c.is_empty()) { can.push("titles to browse"); }
        if res.iter().any(|r| r == "subtitles") { can.push("subtitles"); }
        if res.iter().any(|r| r == "meta") && can.is_empty() { can.push("descriptions"); }
        if j["behaviorHints"]["configurationRequired"] == true { bail!("“{}” has to be set up first. Open {} in your browser, make your choices, and copy the link it gives you at the end", t(&j, "name"), link.split('?').next().unwrap_or("").replace("/manifest.json", "/configure")); }
        let mut v = found("stremio", 2, &t(&j, "name"), format!("An add-on{}{}", if types.is_empty() { String::new() } else { format!(" for {}", types.join(" and ")) }, if can.is_empty() { String::new() } else { format!(": {}", can.join(", ")) }), link);
        v["exists"] = json!(app.db.addons().iter().any(|a| crate::addons::normalize(link).is_ok_and(|n| n.0 == a.url)));
        return Ok(v);
    }
    // Stores for Mihon, in any of their forms
    let list = j.as_array().cloned().unwrap_or_default();
    if list.iter().any(|e| e["pkg"].as_str().is_some_and(|p| p.contains("animeextension"))) { bail!("That's a store for Aniyomi (anime). Lumen can run Mihon's manga sources, but not the ones for anime yet"); }
    if list.iter().any(|e| e["pkg"].is_string() && e["apk"].is_string()) || j["meta"]["signingKeyFingerprint"].is_string() || j["signingKey"].is_string() || j["index_v2"].is_string() { return store(app, link).await; }
    // Programs for other apps
    if list.iter().any(|e| e["url"].as_str().is_some_and(|u| u.ends_with(".js")) && e["site"].is_string()) { bail!("That's a list of LNReader plugins ({} for novels). Lumen can't run those yet; it's next on the list", list.len()); }
    if j["pluginLists"].is_array() || list.iter().any(|e| e["url"].as_str().is_some_and(|u| u.ends_with(".cs3"))) { bail!("That's a CloudStream repository. Lumen can't run CloudStream plugins yet"); }
    // Lumen's own
    if j.get("pages").is_some() && j.get("base").is_some() {
        msrc::check(&j)?;
        let s = msrc::build(&j, link)?;
        let mut v = site(app, &s, j.clone(), "rules", link).await?;
        v["about"] = json!(format!("A source file for {}. {}", msrc::host_of(&s.base), v["about"].as_str().unwrap_or("")));
        return Ok(v);
    }
    if j["sources"].is_array() { return Ok(found("list", 3, &Some(t(&j, "name")).filter(|n| !n.is_empty()).unwrap_or(host), format!("A list with {} for Lumen", crate::words::some(j["sources"].as_array().unwrap().len(), "source", "sources")), link)); }
    if j["metadata"].is_object() && (j["navigation"].is_array() || j["publications"].is_array()) { bail!("{host} has a catalog in the newer form (OPDS 2). Lumen reads the usual one (OPDS 1): look for a link that ends in /opds or .xml"); }
    bail!("{host} sent data, but not a source Lumen knows");
}

async fn feed(app: &App, link: &str, g: &Got) -> Result<Value> {
    let x = g.text();
    let host = msrc::host_of(&g.url);
    if let Ok(f) = crate::books::parse_opds(&x, &g.url) {
        let e = f["entries"].as_array().cloned().unwrap_or_default();
        let books = e.iter().filter(|b| b["url"].is_string()).count();
        let folders = e.iter().filter(|b| b["nav"].is_string() && b["url"].is_null()).count();
        if books + folders == 0 {
            if x.contains("<enclosure") || x.contains("rel=\"enclosure\"") { return Ok(found("link", 2, &title(&f, &host), "A podcast: opens in Add a link, where you can follow it".into(), link)); }
            bail!("{host} has a news feed there, without books or episodes in it");
        }
        let about = match (books, folders) { (0, n) => format!("A catalog with {}", crate::words::some(n, "section", "sections")), (n, 0) => format!("A catalog with {} on its first page", crate::words::some(n, "book", "books")), (b, n) => format!("A catalog with {} and {} on its first page", crate::words::some(n, "section", "sections"), crate::words::some(b, "book", "books")) };
        let mut v = found("catalog", 3, &title(&f, &host), about, &g.url);
        v["exists"] = json!(app.db.catalogs().iter().any(|c| c.url == g.url || c.url == link));
        v["sample"] = json!(e.iter().filter_map(|b| b["title"].as_str()).filter(|t| !t.is_empty()).take(4).collect::<Vec<_>>());
        return Ok(v);
    }
    if x.contains("<rss") || x.contains("<channel") {
        if let Some((h, l)) = crate::news::rss(&x).filter(|f| f.1.iter().any(|e| e.url.starts_with(crate::news::TORRENT))) {
            return Ok(found("link", 2, if h.title.is_empty() { &host } else { &h.title }, format!("A feed with {}. Opens in Add a link, where you can follow it", crate::words::some(l.len(), "torrent", "torrents")), link));
        }
        if x.contains("<enclosure") { 
            let name = crate::re!(r"(?s)<title>\s*(?:<!\[CDATA\[)?(.*?)(?:\]\]>)?\s*</title>").captures(&x).map(|c| c[1].trim().replace("&amp;", "&").replace("&#39;", "'")).filter(|t| !t.is_empty()).unwrap_or("A podcast".into());
            return Ok(found("link", 2, &name, "A podcast. Opens in Add a link, where you can follow it and pick episodes".into(), link)); }
        bail!("{host} has a news feed there, without episodes in it");
    }
    bail!("{host} sent a file Lumen can't read as a catalog or a podcast")
}
fn title(f: &Value, host: &str) -> String { f["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(host).to_string() }

/// A site that's built in a way Lumen knows: tries it, so it doesn't turn out empty later.
async fn site(app: &App, s: &msrc::Src, def: Value, kind: &str, link: &str) -> Result<Value> {
    let mut trouble = String::new();
    for mode in ["popular", "latest"] {
        match msrc::browse(s, mode, "", 1).await {
            Ok((c, _)) if !c.is_empty() => {
                let mut v = found(kind, 3, &s.name, format!("Manga site. Lumen found {} on its first page", crate::words::some(c.len(), "title", "titles")), link);
                v["def"] = def;
                v["sample"] = json!(c.iter().take(4).map(|c| &c.title).collect::<Vec<_>>());
                v["exists"] = json!(crate::manga::all_sources(app).iter().any(|x| x.id == s.id));
                return Ok(v);
            }
            Ok(_) => {}
            Err(e) => trouble = e.to_string(),
        }
    }
    if trouble.contains("[check:") { bail!("{trouble}"); }
    bail!("{} is built like sites Lumen knows, but no manga came out of it{}. It wasn't added, because it would stay empty", s.name, if trouble.is_empty() { String::new() } else { format!(" ({trouble})") })
}

async fn page(app: &App, link: &str, g: &Got, depth: u8) -> Result<Value> {
    let html = g.text();
    let host = msrc::host_of(&g.url);
    let (alt, name, novel) = {
        let doc = scraper::Html::parse_document(&html);
        let sel = |s: &str| scraper::Selector::parse(s).unwrap();
        // A page can say where its catalog or podcast feed is.
        let alt: Vec<(String, String)> = doc.select(&sel("link[href][type]")).filter_map(|l| {
            let (t, h, r) = (l.value().attr("type")?.to_lowercase(), l.value().attr("href")?, l.value().attr("rel").unwrap_or("").to_lowercase());
            (t.contains("opds") || t.contains("rss+xml") && r.contains("alternate")).then(|| (t, msrc::absolute(&g.url, h)))
        }).collect();
        let name = doc.select(&sel("title")).next().map(|t| t.text().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        (alt, name, if g.status < 400 { Some(crate::webnovel::index(&html, &g.url)) } else { None })
    };
    let at = reqwest::Url::parse(&g.url).ok();
    if g.status < 400 {
        if let Ok(Some(d)) = msrc::recognise(&html, &reqwest::Url::parse(&g.url).map(|u| u.origin().ascii_serialization()).unwrap_or_default()) {
            let def = msrc::site_def(&d);
            let s = msrc::build(&def, "site")?;
            return site(app, &s, def, "site", link).await;
        }
        if depth == 0 {
            for (t, u) in alt.iter().filter(|a| a.0.contains("opds")).chain(alt.iter().filter(|a| !a.0.contains("opds"))) {
                let Ok(x) = get(u, None).await else { continue };
                if t.contains("opds") && x.status == 401 { return understand(app, u, x, 1).await; }
                if x.status < 400 { if let Ok(v) = feed(app, u, &x).await { return Ok(v); } }
            }
        }
        if let Some(n) = novel.filter(|n| n.chapters.len() >= 5) {
            let n = crate::webnovel::Index { chapters: crate::webnovel::in_order(n.chapters), ..n };
            // (a list in pages: how many there are is seen when it's added)
            let many = if n.next.is_some() { "many chapters".to_string() } else { crate::words::some(n.chapters.len(), "chapter", "chapters") };
            let mut v = found("novel", 3, &n.title, format!("A novel with {many}. Lumen adds it to Read → Novels"), link);
            v["sample"] = json!(n.chapters.iter().take(3).map(|c| &c.1).collect::<Vec<_>>());
            return Ok(v);
        }
        // One chapter: the others are found by its "Next chapter" link.
        let c = crate::webnovel::chapter(&html, &g.url);
        if c.next.is_some() && c.long > 1500 && (crate::webnovel::is_chapter_text(&c.title) || g.url.to_lowercase().contains("chapter")) {
            return Ok(found("novel", 3, &c.title, "A chapter of a novel. Lumen adds it to Read → Novels, and finds the chapters after it".into(), link));
        }
    }
    // An add-on's home or set-up page: the add-on itself is one step further.
    if depth == 0 && at.as_ref().is_none_or(|u| u.path().len() < 2 || link.contains("configure") || link.contains("addon=") || u.path().contains('=')) {
        if let Ok((m, _)) = crate::addons::normalize(link) {
            if let Ok(Ok(x)) = tokio::time::timeout(Duration::from_secs(8), get(&m, None)).await {
                if x.status < 400 && x.first() == b'{' { if let Ok(j) = serde_json::from_slice::<Value>(x.text().as_bytes()) { if j["id"].is_string() && j["resources"].is_array() { return json_source(app, &m, &x, j).await; } } }
            }
        }
    }
    // Your own server (Calibre, Komga, Suwayomi…) usually has its catalog in one of these places.
    // (Not for a page deep inside a site on the internet: that's about that page.)
    let home = ["127.", "10.", "192.168.", "172.", "localhost"].iter().any(|p| host.starts_with(p)) || host.ends_with(".local") || !host.contains('.');
    if depth == 0 && (home || at.as_ref().is_none_or(|u| u.path().trim_matches('/').is_empty())) {
        if name.to_lowercase().contains("kavita") { bail!("That's a Kavita server. It gives everybody a link of their own: in Kavita, open User settings → 3rd party clients, and copy the OPDS link from there"); }
        let root = reqwest::Url::parse(&g.url).map(|u| u.origin().ascii_serialization()).unwrap_or_default();
        for p in ["/opds", "/opds/v1.2/catalog", "/api/opds/v1.2", "/feed.php"] {
            let u = format!("{root}{p}");
            let Ok(Ok(x)) = tokio::time::timeout(Duration::from_secs(8), get(&u, None)).await else { continue };
            if x.status == 401 && !x.check { return understand(app, &u, x, 1).await; }
            if x.status < 400 && x.text().contains("<feed") { if let Ok(v) = feed(app, &u, &x).await { return Ok(v); } }
        }
    }
    if g.status >= 400 { bail!(refused(&host, g.status)); }
    bail!("{host} is an ordinary website: it has no catalog, feed or add-on for apps, and it isn't built like the manga sites Lumen knows. If somebody made a source for it (for Mihon, or an add-on for Stremio), paste the link of that instead")
}

/// Adds what `look` found. Answers with a sentence that says where to find it.
pub async fn add(app: &App, f: &Value, user: &str, pass: &str) -> Result<Value> {
    let (kind, url) = (f["kind"].as_str().unwrap_or(""), f["url"].as_str().unwrap_or(""));
    let say = |name: &str, place: &str| json!({ "name": name, "said": format!("{name} added. {place}") });
    Ok(match kind {
        "stremio" => { let m = crate::addons::add(app, url).await?; crate::addons::ensure_catalog(app).await; say(m["name"].as_str().unwrap_or("The add-on"), "Movies and shows in Watch use it from now on") }
        "store" => { let v = crate::ext::store_save(app, url).await?; let mut o = say(v["name"].as_str().unwrap_or("The store"), "Choose the sources you want from it"); o["store"] = v["url"].clone(); o }
        "catalog" => { let v = crate::api::catalog_save(app, url, "", user, pass).await?; let mut o = say(v["title"].as_str().unwrap_or("The catalog"), "You find it in Read → Books → Browse"); o["catalog"] = json!(url); o }
        "site" | "rules" => { let s = crate::manga::install(app, &f["def"], if kind == "site" { "site" } else { url })?; say(&s.name, "You find it in Read → Manga → Browse") }
        "list" => { crate::manga::repo_save(app, url).await?; say(f["name"].as_str().unwrap_or("The list"), "Choose the sources you want from it in Settings → Manga → Manga sources") }
        _ => bail!("There's nothing to add"),
    })
}

pub fn routes() -> Router<App> { Router::new().route("/api/connect/look", post(look_h)).route("/api/connect/add", post(add_h)) }
async fn look_h(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R { crate::api::pc_only(local)?; Ok(Json(look(&app, b["url"].as_str().unwrap_or("")).await?)) }
async fn add_h(State(app): State<App>, Extension(Local(local)): Extension<Local>, Json(b): Json<Value>) -> R {
    crate::api::pc_only(local)?;
    Ok(Json(add(&app, &b["found"], b["username"].as_str().unwrap_or("").trim(), b["password"].as_str().unwrap_or("")).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const CHAPTER: &str = include_str!("connect-chapter.html");

    #[tokio::test]
    async fn every_kind() {
        crate::ext::tests::phone();
        let app = crate::test_app();
        let opds = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><title>My shelf</title><entry><title>Fiction</title><link rel="subsection" type="application/atom+xml;profile=opds-catalog" href="/opds/f"/></entry>
            <entry><title>A Book</title><link rel="http://opds-spec.org/acquisition" type="application/epub+zip" href="/a.epub"/></entry></feed>"#;
        let mut f: HashMap<String, Vec<u8>> = crate::ext::tests::old_store("a.lantern", 3, crate::ext::tests::KEY, "4001");
        for (p, t) in [
            ("/addon/manifest.json", r#"{"id":"x","name":"Seeds","types":["movie","series"],"resources":["stream",{"name":"subtitles"}],"catalogs":[]}"#),
            ("/setup/manifest.json", r#"{"id":"x","name":"Seeds","types":["movie"],"resources":["stream"],"behaviorHints":{"configurationRequired":true}}"#),
            ("/anime.json", r#"[{"pkg":"eu.kanade.tachiyomi.animeextension.en.x","apk":"x.apk"}]"#),
            ("/plugins.min.json", r#"[{"id":"a","name":"A","site":"https://a","lang":"en","url":"https://x/a.js"}]"#),
            ("/repo.json2", r#"{"name":"x","pluginLists":["https://x/plugins.json"]}"#),
            ("/server/", "<!doctype html><title>Books at home</title>"), ("/opds", opds), ("/shelf.xml", opds),
            ("/linked.html", r#"<!doctype html><head><link rel="alternate" type="application/atom+xml;profile=opds-catalog" href="/shelf.xml"></head>"#),
            ("/pod.xml", r#"<?xml version="1.0"?><rss><channel><title>P</title><item><enclosure url="x.mp3"/></item></channel></rss>"#),
            ("/n/3", CHAPTER),
            ("/news.xml", r#"<?xml version="1.0"?><rss><channel><title>P</title><item><title>x</title></item></channel></rss>"#),
            ("/other.json", r#"{"hello":1}"#),
        ] { f.insert(p.to_string(), t.as_bytes().to_vec()); }
        let mut novel = String::from("<!doctype html><h1>The Long Road</h1>");
        for i in 1..9 { novel += &format!("<a href=\"/n/{i}\">Chapter {i}</a>"); }
        f.insert("/novel".into(), novel.into_bytes());
        let (base, files) = crate::ext::tests::serve(f).await;
        let l = |p: &str| { let (app, u) = (app.clone(), format!("{base}{p}")); async move { look(&app, &u).await } };
        let ok = |v: &Value| (v["kind"].as_str().unwrap_or("").to_string(), v["tab"].as_i64().unwrap_or(0), v["name"].as_str().unwrap_or("").to_string());
        let v = l("/addon/manifest.json").await.unwrap();
        assert_eq!((ok(&v), v["about"].as_str().unwrap()), (("stremio".into(), 2, "Seeds".into()), "An add-on for movies and shows: places to watch from, subtitles"));
        assert!(l("/setup/manifest.json").await.unwrap_err().to_string().contains("/setup/configure"));
        assert_eq!(ok(&l("/s/index.min.json").await.unwrap()), ("store".into(), 3, "Lantern Store".into()));
        assert!(l("/anime.json").await.unwrap_err().to_string().contains("Aniyomi"));
        assert!(l("/plugins.min.json").await.unwrap_err().to_string().contains("LNReader"));
        assert!(l("/repo.json2").await.unwrap_err().to_string().contains("CloudStream"));
        for p in ["/shelf.xml", "/linked.html", "/server/"] { let v = l(p).await.unwrap(); assert_eq!(ok(&v), ("catalog".into(), 3, "My shelf".into()), "{p}"); assert_eq!(v["about"], "A catalog with 1 section and 1 book on its first page"); }
        assert_eq!(l("/pod.xml").await.unwrap()["kind"], "link");
        assert!(l("/news.xml").await.unwrap_err().to_string().contains("news feed") && l("/other.json").await.is_err());
        let v = l("/novel").await.unwrap();
        assert_eq!((v["kind"].as_str(), v["name"].as_str(), v["about"].as_str().unwrap().contains("8 chapters")), (Some("novel"), Some("The Long Road"), true));
        files.lock().remove("/opds");
        assert!(l("/server/").await.unwrap_err().to_string().contains("ordinary website"));
        assert!(l("/gone").await.unwrap_err().to_string().contains("404") && look(&app, "hello").await.is_err());
        assert_eq!(look(&app, "gutenberg.org").await.unwrap()["kind"], "gutenberg");
        // and adding
        let v = l("/shelf.xml").await.unwrap();
        assert!(add(&app, &v, "", "").await.unwrap()["said"].as_str().unwrap().contains("Books → Browse"));
        assert_eq!(l("/shelf.xml").await.unwrap()["exists"], true);
        let v = l("/s/index.min.json").await.unwrap();
        add(&app, &v, "", "").await.unwrap();
        assert_eq!(l("/s/index.min.json").await.unwrap()["exists"], true);
    }
}

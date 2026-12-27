//! Finding and saving things to read or listen to: books (Project Gutenberg, Open Library's
//! free books, Standard Ebooks' open feed, any OPDS catalog you add), audiobooks (LibriVox),
//! comics & manga from links you paste (via gallery-dl) or your own comic server (OPDS),
//! web novels (a generic chapter saver) and your own files.
use crate::again::Again;
use crate::{
    db::{now, Entry},
    jobs::{self, Job},
    reader,
    tools::{cmd, safe_name},
    App,
};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::oneshot;

pub const SECTIONS: [&str; 4] = ["book", "manga", "novel", "audiobook"];
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";
pub const GUTENBERG_OPDS: &str = "https://www.gutenberg.org/ebooks.opds/";
/// Removed from the built-ins (it needs a Patrons Circle login now); kept to clean up older setups.
pub const SE_NEW_OPDS: &str = "https://standardebooks.org/feeds/opds/new-releases";

fn enc(s: &str) -> String {
    jobs::urlenc(s)
}

pub fn section_ok(s: &str) -> Result<&str> {
    SECTIONS.iter().find(|x| **x == s).copied().ok_or_else(|| anyhow!("Unknown section"))
}

async fn get_text(app: &App, url: &str, auth: Option<(&str, &str)>) -> Result<String> {
    let mut r = app.http.get(url).header("User-Agent", UA).timeout(Duration::from_secs(30));
    if let Some((u, p)) = auth { r = r.basic_auth(u, Some(p)); }
    let res = r.again().await.map_err(|e| anyhow!("{}", crate::words::clear(&format!("Couldn't reach {}: {e}", host_of(url)))))?;
    if res.status() == reqwest::StatusCode::UNAUTHORIZED { bail!("{} wants your name and password. Remove it in Read → Books → Browse and add it again with them", host_of(url)); }
    let res = res.error_for_status().map_err(|e| anyhow!("{}", crate::words::clear(&format!("{}: {e}", host_of(url)))))?;
    Ok(res.text().await?)
}

async fn get_json(app: &App, url: &str) -> Result<Value> {
    serde_json::from_str(&get_text(app, url, None).await?).context("Unexpected answer")
}

pub fn host_of(url: &str) -> String {
    reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_else(|| url.to_string())
}

fn join_url(base: &str, href: &str) -> String {
    reqwest::Url::parse(base).and_then(|b| b.join(href)).map(|u| u.to_string()).unwrap_or_else(|_| href.to_string())
}

// ======================= search =======================

/// One search box per section. Books: Project Gutenberg + Open Library (free) + your catalogs.
/// Audiobooks: LibriVox. Manga & comics: your catalogs (paste links for everything else).
pub async fn search(app: &App, section: &str, q: &str) -> Result<Value> {
    let q = q.trim();
    // (nothing typed: the free audiobooks people listen to most)
    if q.is_empty() && section != "audiobook" { return Ok(json!({ "results": [], "errors": [] })); }
    let mut out: Vec<Value> = vec![];
    let mut errors: Vec<String> = vec![];
    match section {
        "book" | "novel" => {
            let (g, o) = tokio::join!(gutenberg_search(app, q), openlibrary_search(app, q));
            match g { Ok(v) => out.extend(v), Err(e) => errors.push(format!("Project Gutenberg: {e}")) }
            match o { Ok(v) => out.extend(v), Err(e) => errors.push(format!("Open Library: {e}")) }
        }
        "audiobook" => match librivox_search(app, q).await { Ok(v) => out.extend(v), Err(e) => errors.push(format!("LibriVox: {e}")) },
        _ => {}
    }
    // All of your own at once: one that doesn't answer holds nothing up.
    let own: Vec<_> = app.db.catalogs().into_iter().filter(|c| !c.builtin && !q.is_empty()).collect();
    let found = futures::future::join_all(own.iter().map(|c| async move { tokio::time::timeout(Duration::from_secs(20), opds_search(app, c, q)).await.unwrap_or_else(|_| Err(anyhow!("it doesn't answer"))) })).await;
    for (c, r) in own.into_iter().zip(found) {
        match r {
            Ok(feed) => out.extend(feed["entries"].as_array().cloned().unwrap_or_default().into_iter().map(|mut e| { e["from"] = json!(c.title); e })),
            Err(e) => errors.push(format!("{}: {e}", c.title)),
        }
    }
    Ok(json!({ "results": out, "errors": errors }))
}

/// Free books by a word.
pub async fn gutenberg(app: &App, q: &str) -> Result<Vec<Value>> { gutenberg_search(app, q).await }
async fn gutenberg_search(app: &App, q: &str) -> Result<Vec<Value>> {
    let xml = get_text(app, &format!("https://www.gutenberg.org/ebooks/search.opds/?query={}", enc(q)), None).await?;
    Ok(parse_gutenberg(&xml))
}

pub fn parse_gutenberg(xml: &str) -> Vec<Value> {
    let Ok(doc) = reader::parse_xml(xml) else { return vec![] };
    let mut out = vec![];
    for e in doc.descendants().filter(|n| n.tag_name().name() == "entry") {
        let href = e.children().filter(|n| n.tag_name().name() == "link").filter_map(|l| l.attribute("href"))
            .find(|h| h.contains("/ebooks/") && h.trim_end_matches(".opds").rsplit('/').next().is_some_and(|x| x.chars().all(|c| c.is_ascii_digit()) && !x.is_empty()));
        let Some(href) = href else { continue };
        let num: String = href.trim_end_matches(".opds").rsplit('/').next().unwrap_or("").to_string();
        let child = |tag: &str| e.children().find(|n| n.tag_name().name() == tag).map(|n| n.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect::<String>().trim().to_string()).unwrap_or_default();
        let title = child("title");
        let author = { let a = e.descendants().find(|n| n.tag_name().name() == "name").and_then(|n| n.text()).unwrap_or("").to_string(); if a.is_empty() { child("content") } else { a } };
        out.push(json!({
            "title": title, "author": author, "from": "Project Gutenberg", "kind": "book",
            "thumb": format!("https://www.gutenberg.org/cache/epub/{num}/pg{num}.cover.medium.jpg"),
            "url": format!("https://www.gutenberg.org/ebooks/{num}.epub3.images"), "format": "epub",
            "page": format!("https://www.gutenberg.org/ebooks/{num}"),
        }));
    }
    out
}

async fn openlibrary_search(app: &App, q: &str) -> Result<Vec<Value>> {
    let v = get_json(app, &format!("https://openlibrary.org/search.json?q={}&ebook_access=public&has_fulltext=true&fields=key,title,author_name,cover_i,ia,first_publish_year&limit=20", enc(q))).await?;
    Ok(v["docs"].as_array().cloned().unwrap_or_default().iter().filter_map(|d| {
        let ia = d["ia"].as_array()?.first()?.as_str()?.to_string();
        Some(json!({
            "title": d["title"], "author": d["author_name"][0].as_str().unwrap_or(""), "year": d["first_publish_year"],
            "from": "Open Library", "kind": "book", "url": format!("openlibrary:{ia}"),
            "thumb": d["cover_i"].as_i64().map(|c| format!("https://covers.openlibrary.org/b/id/{c}-M.jpg")).unwrap_or_else(|| format!("https://archive.org/services/img/{ia}")),
            "page": format!("https://openlibrary.org{}", d["key"].as_str().unwrap_or("")),
        }))
    }).collect())
}

/// Open Library / Internet Archive: pick the best free file of an item.
async fn ia_file(app: &App, ia: &str) -> Result<(String, String)> {
    let m = get_json(app, &format!("https://archive.org/metadata/{ia}")).await?;
    let files = m["files"].as_array().cloned().unwrap_or_default();
    let names: Vec<String> = files.iter().filter_map(|f| f["name"].as_str().map(String::from)).collect();
    let pick = names.iter().find(|n| n.ends_with(".epub") && !n.contains("_encrypted"))
        .or_else(|| names.iter().find(|n| n.ends_with(".pdf") && !n.contains("_encrypted") && !n.ends_with("_bw.pdf")))
        .or_else(|| names.iter().find(|n| n.ends_with("_djvu.txt")))
        .ok_or_else(|| anyhow!("This book has no free download (it may be borrow-only)"))?;
    let ext = if pick.ends_with("_djvu.txt") { "txt" } else { pick.rsplit('.').next().unwrap_or("pdf") };
    Ok((format!("https://archive.org/download/{ia}/{}", pick.split('/').map(enc).collect::<Vec<_>>().join("/").replace('+', "%20")), ext.to_string()))
}

/// LibriVox's own API can only match titles from the first word, so search its recordings on
/// the Internet Archive (where LibriVox keeps them) by any words in the title or author.
async fn librivox_search(app: &App, q: &str) -> Result<Vec<Value>> {
    let query = if q.is_empty() { "collection:(librivoxaudio)".to_string() } else { format!("collection:(librivoxaudio) AND ({})", q.replace(['(', ')', ':', '"'], " ")) };
    let url = format!("https://archive.org/advancedsearch.php?q={}&fl[]=identifier&fl[]=title&fl[]=creator&fl[]=runtime&sort[]=downloads+desc&rows=24&output=json", enc(&query));
    let v = get_json(app, &url).await?;
    Ok(v["response"]["docs"].as_array().cloned().unwrap_or_default().iter().filter_map(|d| {
        let id = d["identifier"].as_str()?;
        let creator = d["creator"].as_str().map(String::from).or_else(|| d["creator"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))).unwrap_or_default();
        Some(json!({
            "title": d["title"], "author": creator, "from": "LibriVox", "kind": "audiobook", "url": format!("librivox-ia:{id}"),
            "thumb": format!("https://archive.org/services/img/{id}"), "length": d["runtime"], "page": format!("https://archive.org/details/{id}"),
        }))
    }).collect())
}

/// The chapters (MP3s) of a LibriVox recording on the Internet Archive.
async fn librivox_ia(app: &App, id: &str) -> Result<(Value, Vec<(String, String, Option<f64>)>)> {
    let m = get_json(app, &format!("https://archive.org/metadata/{id}")).await?;
    let mut files: Vec<&Value> = m["files"].as_array().map(|a| a.iter().filter(|f| f["format"].as_str() == Some("64Kbps MP3")).collect()).unwrap_or_default();
    if files.is_empty() { files = m["files"].as_array().map(|a| a.iter().filter(|f| f["name"].as_str().is_some_and(|n| n.ends_with(".mp3"))).collect()).unwrap_or_default(); }
    files.sort_by(|a, b| reader::natural_cmp(a["name"].as_str().unwrap_or(""), b["name"].as_str().unwrap_or("")));
    let chapters = files.iter().filter_map(|f| {
        let name = f["name"].as_str()?;
        let title = f["title"].as_str().map(String::from).unwrap_or_else(|| file_title(name));
        let secs = f["length"].as_str().map(|l| {
            let p: Vec<f64> = l.split(':').filter_map(|x| x.parse().ok()).collect();
            p.iter().fold(0.0, |a, x| a * 60.0 + x)
        });
        Some((format!("https://archive.org/download/{id}/{}", name.split('/').map(enc).collect::<Vec<_>>().join("/").replace('+', "%20")), title, secs))
    }).collect();
    Ok((m["metadata"].clone(), chapters))
}

fn librivox_result(bk: &Value, id: &str) -> Value {
    let author = bk["authors"].as_array().map(|a| a.iter().map(|x| format!("{} {}", x["first_name"].as_str().unwrap_or(""), x["last_name"].as_str().unwrap_or("")).trim().to_string()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let ia = bk["url_iarchive"].as_str().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
    json!({
        "title": bk["title"], "author": author, "from": "LibriVox", "kind": "audiobook", "url": format!("librivox:{id}"),
        "thumb": if ia.is_empty() { String::new() } else { format!("https://archive.org/services/img/{ia}") },
        "length": bk["totaltime"], "page": bk["url_librivox"], "summary": strip_tags(bk["description"].as_str().unwrap_or("")),
    })
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c { '<' => inside = true, '>' => inside = false, _ if !inside => out.push(c), _ => {} }
    }
    crate::links::unescape(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

// ======================= OPDS catalogs =======================

pub fn ensure_catalogs(app: &App) {
    // Standard Ebooks' feeds now need a Patrons Circle login, so it's no longer built in.
    for c in app.db.catalogs().into_iter().filter(|c| c.builtin && c.url == SE_NEW_OPDS) { app.db.catalog_remove(c.id); }
    if !app.db.catalogs().iter().any(|c| c.url == GUTENBERG_OPDS) {
        let _ = app.db.catalog_add(GUTENBERG_OPDS, "Project Gutenberg", "", "", true);
    }
}

fn catalog_for(app: &App, url: &str) -> Option<crate::db::Catalog> {
    let h = host_of(url);
    app.db.catalogs().into_iter().find(|c| host_of(&c.url) == h && !c.username.is_empty())
}

pub async fn opds_open(app: &App, url: &str) -> Result<Value> {
    let cat = catalog_for(app, url);
    let auth = cat.as_ref().map(|c| (c.username.as_str(), c.password.as_str()));
    let xml = get_text(app, url, auth).await?;
    let mut feed = parse_opds(&xml, url)?;
    // OpenSearch description → a ready-to-fill template
    if let Some(osd) = feed["search_osd"].as_str().map(String::from) {
        if let Ok(t) = get_text(app, &osd, auth).await {
            if let Ok(d) = reader::parse_xml(&t) {
                let tpl = d.descendants().filter(|n| n.tag_name().name() == "Url").filter_map(|n| n.attribute("template"))
                    .find(|t| t.contains("{searchTerms}"));
                if let Some(tpl) = tpl { feed["search"] = json!(join_url(&osd, tpl).replace("%7BsearchTerms%7D", "{searchTerms}")); }
            }
        }
    }
    if feed["search"].is_null() && host_of(url).ends_with("gutenberg.org") {
        feed["search"] = json!("https://www.gutenberg.org/ebooks/search.opds/?query={searchTerms}");
    }
    Ok(feed)
}

async fn opds_search(app: &App, c: &crate::db::Catalog, q: &str) -> Result<Value> {
    let root = opds_open(app, &c.url).await?;
    let tpl = root["search"].as_str().ok_or_else(|| anyhow!("it can't be searched"))?;
    opds_open(app, &fill(tpl, q)).await
}

/// The words in a catalog's search address. Its other blanks ("{startPage?}") stay empty.
pub fn fill(tpl: &str, q: &str) -> String {
    let q = enc(q).replace('+', "%20"); // (the words can be a part of the path, where "+" is a plus)
    let t = tpl.replace("{searchTerms}", &q).replace("{?query}", &format!("?query={q}"));
    crate::re!(r"\{[^{}]*\}").replace_all(&t, "").into_owned()
}

/// An OPDS 1.x (Atom) feed: navigation links, books with their download links, next page, search.
pub fn parse_opds(xml: &str, base: &str) -> Result<Value> {
    let doc = reader::parse_xml(xml).context("That address isn't an OPDS catalog")?;
    let root = doc.root_element();
    if root.tag_name().name() != "feed" { bail!("That address isn't an OPDS catalog (no Atom feed)"); }
    let text = |n: roxmltree::Node, tag: &str| n.children().find(|c| c.tag_name().name() == tag)
        .map(|c| c.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let mut next = None;
    let mut search = None;
    let mut search_osd = None;
    for l in root.children().filter(|n| n.tag_name().name() == "link") {
        let (rel, href, ty) = (l.attribute("rel").unwrap_or(""), l.attribute("href").unwrap_or(""), l.attribute("type").unwrap_or(""));
        if rel == "next" { next = Some(join_url(base, href)); }
        if rel == "search" {
            if ty.contains("opensearchdescription") { search_osd = Some(join_url(base, href)); }
            else if href.contains("{searchTerms}") || href.contains("{?query}") {
                let h = href.replace("{?query}", "?query={searchTerms}");
                search = Some(join_url(base, &h).replace("%7BsearchTerms%7D", "{searchTerms}"));
            }
        }
    }
    let mut entries = vec![];
    for e in root.children().filter(|n| n.tag_name().name() == "entry") {
        let title = text(e, "title");
        let author = e.children().filter(|n| n.tag_name().name() == "author").map(|a| text(a, "name")).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
        let summary = { let s = text(e, "summary"); if s.is_empty() { strip_tags(&text(e, "content")) } else { s } };
        let mut thumb = String::new();
        let mut nav = None;
        let mut acq: Vec<Value> = vec![];
        for l in e.children().filter(|n| n.tag_name().name() == "link") {
            let (rel, href, ty) = (l.attribute("rel").unwrap_or(""), l.attribute("href").unwrap_or(""), l.attribute("type").unwrap_or(""));
            let abs = join_url(base, href);
            if rel.contains("opds-spec.org/image") { if thumb.is_empty() || rel.ends_with("thumbnail") { thumb = abs; } }
            else if rel.contains("opds-spec.org/acquisition") && !rel.contains("borrow") && !rel.contains("buy") && !rel.contains("sample") {
                acq.push(json!({ "url": abs, "type": ty, "format": format_of(ty, &abs) }));
            } else if (ty.contains("opds-catalog") || ty.contains("atom+xml") || rel == "subsection" || rel.contains("collection"))
                && nav.is_none() { nav = Some(abs); }
        }
        // best format first
        let rank = |f: &str| ["epub", "cbz", "cbr", "cb7", "mobi", "pdf", "txt", "html"].iter().position(|x| *x == f).unwrap_or(9);
        acq.sort_by_key(|a| rank(a["format"].as_str().unwrap_or("")));
        let kind = if acq.is_empty() { "folder" } else if ["cbz", "cbr", "cb7"].iter().any(|f| acq[0]["format"] == *f) { "comic" } else { "book" };
        entries.push(json!({
            "title": title, "author": author, "summary": summary.chars().take(500).collect::<String>(), "thumb": thumb,
            "nav": nav, "files": acq, "kind": kind,
            "url": acq.first().map(|a| a["url"].clone()).unwrap_or(Value::Null), "format": acq.first().map(|a| a["format"].clone()).unwrap_or(Value::Null),
        }));
    }
    // Project Gutenberg's catalog search, in case its feed doesn't announce it.
    if search.is_none() && search_osd.is_none() && host_of(base).ends_with("gutenberg.org") {
        search = Some("https://www.gutenberg.org/ebooks/search.opds/?query={searchTerms}".into());
    }
    Ok(json!({ "title": text(root, "title"), "entries": entries, "next": next, "search": search, "search_osd": search_osd }))
}

/// The kind of book or comic a file is, by how it begins.
fn sniff(p: &Path) -> Option<&'static str> {
    let mut b = [0u8; 80];
    let n = std::io::Read::read(&mut std::fs::File::open(p).ok()?, &mut b).ok()?;
    let b = &b[..n];
    if b.starts_with(b"%PDF") { Some("pdf") } else if b.starts_with(b"Rar!") { Some("cbr") } else if b.starts_with(b"7z\xBC\xAF") { Some("cb7") }
    else if b.get(60..68) == Some(b"BOOKMOBI") { Some("mobi") }
    else if b.starts_with(b"PK\x03\x04") { Some(if b.get(30..).is_some_and(|r| r.starts_with(b"mimetypeapplication/epub")) || reader::epub_info(p).is_ok() { "epub" } else { "cbz" }) }
    else { None }
}

fn format_of(mime: &str, url: &str) -> &'static str {
    let m = mime.to_lowercase();
    let u = url.to_lowercase();
    let u = u.split('?').next().unwrap_or("");
    if m.contains("epub") || u.ends_with(".epub") || u.contains(".epub3") || u.contains(".epub.") { "epub" }
    else if m.contains("cbr") || m.contains("comicbook-rar") || u.ends_with(".cbr") { "cbr" }
    else if m.contains("cb7") || u.ends_with(".cb7") { "cb7" }
    else if m.contains("cbz") || m.contains("comicbook") || u.ends_with(".cbz") { "cbz" }
    else if m.contains("pdf") || u.ends_with(".pdf") { "pdf" }
    else if m.contains("text/plain") || u.ends_with(".txt") { "txt" }
    else if m.contains("html") { "html" }
    else if m.contains("mobi") || m.contains("kindle") || u.ends_with(".mobi") || u.ends_with(".azw3") { "mobi" }
    else if m.contains("audio") || u.ends_with(".mp3") || u.ends_with(".m4b") { "audio" }
    else { "file" }
}

// ======================= adding things =======================

/// The book number in a Project Gutenberg link: its page, its reader page or one of its files.
pub fn gutenberg_number(url: &str) -> Option<u64> {
    if !is_gutenberg(url) { return None; }
    let u = reqwest::Url::parse(url).ok()?;
    let parts: Vec<&str> = u.path_segments()?.filter(|p| !p.is_empty()).collect();
    let digits = |s: &str| s.split('.').next().and_then(|d| d.parse::<u64>().ok()).filter(|n| *n > 0);
    match parts.as_slice() {
        ["ebooks" | "files", n, ..] | ["cache", "epub", n, ..] => digits(n),
        _ => None,
    }
}

/// gutenberg.org and its mobile and www addresses.
pub fn is_gutenberg(url: &str) -> bool {
    let h = host_of(url).to_lowercase();
    h == "gutenberg.org" || h.ends_with(".gutenberg.org")
}

/// "Dracula by Bram Stoker | Project Gutenberg" → ("Dracula", "Bram Stoker")
fn gutenberg_title(html: &str) -> Option<(String, String)> {
    let low = html.to_ascii_lowercase();
    let a = low.find("<title>")? + 7;
    let t = strip_tags(html.get(a..a + low.get(a..)?.find("</title>")?)?);
    let t = t.split(" | Project Gutenberg").next()?.split(" - Free Ebook").next()?.trim().to_string();
    if t.is_empty() || t == "Project Gutenberg" { return None; }
    Some(match t.rsplit_once(" by ") { Some((a, b)) => (a.trim().to_string(), b.trim().to_string()), None => (t, String::new()) })
}

/// What a pasted link is, for the Read tab: "search" (Project Gutenberg itself), "book" (one book or a book file) or "".
pub fn link_kind(url: &str) -> &'static str {
    if is_gutenberg(url) { return if gutenberg_number(url).is_some() { "book" } else { "search" }; }
    let path = url.split(['?', '#']).next().unwrap_or("").to_lowercase();
    if url.starts_with("http") && [".epub", ".pdf", ".mobi", ".azw3", ".cbz", ".cbr", ".cb7"].iter().any(|e| path.ends_with(e)) { "book" } else { "" }
}

pub struct Hint {
    pub title: String,
    pub author: String,
    pub thumb: String,
    pub format: String,
}

fn hint_from(v: &Value) -> Hint {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Hint { title: s("title"), author: s("author"), thumb: s("thumb"), format: s("format") }
}

pub struct Added {
    pub source_id: i64,
    pub title: String,
    pub items: Vec<i64>,
    pub queued: usize,
}

fn single_shelf(section: &str) -> (&'static str, &'static str) {
    match section {
        "manga" => ("lumen:comics", "Comics"),
        "novel" => ("lumen:novels", "Novels"),
        "audiobook" => ("lumen:audiobooks", "Audiobooks"),
        _ => ("lumen:books", "Books"),
    }
}

/// Add a search result or a pasted link to a section of the library.
pub async fn add(app: &App, section: &str, url: &str, hint: Option<&Value>, download: bool) -> Result<Added> {
    let section = section_ok(section)?;
    let url = url.trim();
    let mut h = hint.map(hint_from).unwrap_or(Hint { title: String::new(), author: String::new(), thumb: String::new(), format: String::new() });
    // A pasted Project Gutenberg page: the book's own EPUB, with its real title.
    let gutenberg;
    let url = match gutenberg_number(url).filter(|_| h.title.is_empty()) {
        Some(n) => {
            let page = get_text(app, &format!("https://www.gutenberg.org/ebooks/{n}"), None).await?;
            let (t, a) = gutenberg_title(&page).unwrap_or((format!("Project Gutenberg book {n}"), String::new()));
            h = Hint { title: t, author: a, thumb: format!("https://www.gutenberg.org/cache/epub/{n}/pg{n}.cover.medium.jpg"), format: "epub".into() };
            gutenberg = format!("https://www.gutenberg.org/ebooks/{n}.epub3.images");
            gutenberg.as_str()
        }
        None => url,
    };

    // LibriVox (from the Internet Archive): one shelf entry per book, one item per chapter.
    if let Some(id) = url.strip_prefix("librivox-ia:") {
        let (meta, chapters) = librivox_ia(app, id).await?;
        if chapters.is_empty() { bail!("No audio files found for that audiobook"); }
        let s = |k: &str| meta[k].as_str().map(String::from).or_else(|| meta[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))).unwrap_or_default();
        let title = if h.title.is_empty() { s("title") } else { h.title.clone() };
        let author = if h.author.is_empty() { s("creator") } else { h.author.clone() };
        let thumb = format!("https://archive.org/services/img/{id}");
        let sid = app.db.upsert_section_source("audiobook", &format!("https://archive.org/details/{id}"), &title, "audiobook", &thumb, &author, &strip_tags(&s("description")).chars().take(600).collect::<String>())?;
        let mut items = vec![];
        for (i, (u, t, secs)) in chapters.into_iter().enumerate() {
            let e = Entry { url: u, title: t, uploader: author.clone(), duration: secs, thumb: thumb.clone(), idx: i as i64, audio: true, ..Default::default() };
            items.push(app.db.insert_reading(sid, "audiobook", &e, "file")?.0);
        }
        return finish(app, sid, &title, items, download);
    }
    // LibriVox audiobook: one shelf entry per book, one item per chapter.
    if let Some(id) = url.strip_prefix("librivox:") {
        let v = get_json(app, &format!("https://librivox.org/api/feed/audiobooks/?id={}&format=json&extended=1", enc(id))).await?;
        let bk = v["books"][0].clone();
        if bk.is_null() { bail!("LibriVox didn't find that book"); }
        let r = librivox_result(&bk, id);
        let sid = app.db.upsert_section_source("audiobook", &format!("https://librivox.org/{id}"), r["title"].as_str().unwrap_or("Audiobook"), "audiobook",
            r["thumb"].as_str().unwrap_or(""), r["author"].as_str().unwrap_or(""), r["summary"].as_str().unwrap_or(""))?;
        let mut items = vec![];
        for (i, s) in bk["sections"].as_array().cloned().unwrap_or_default().iter().enumerate() {
            let Some(u) = s["listen_url"].as_str() else { continue };
            let secs = s["playtime"].as_str().and_then(|x| x.parse::<f64>().ok()).or(s["playtime"].as_f64());
            let e = Entry { url: u.to_string(), title: s["title"].as_str().unwrap_or("Chapter").to_string(), uploader: r["author"].as_str().unwrap_or("").to_string(),
                duration: secs, thumb: r["thumb"].as_str().unwrap_or("").to_string(), idx: i as i64, audio: true, ..Default::default() };
            let (id, _) = app.db.insert_reading(sid, "audiobook", &e, "file")?;
            items.push(id);
        }
        return finish(app, sid, r["title"].as_str().unwrap_or(""), items, download);
    }

    // Open Library: find the actual free file now.
    let (url, fmt) = if let Some(ia) = url.strip_prefix("openlibrary:") {
        let (u, ext) = ia_file(app, ia).await?;
        (u, ext)
    } else {
        (url.to_string(), if h.format.is_empty() { format_of("", url).to_string() } else { h.format.clone() })
    };

    // A downloadable file (book, comic archive, audio file).
    let direct = ["epub", "pdf", "txt", "cbz", "cbr", "cb7", "audio", "mobi"].contains(&fmt.as_str()) || url.contains("gutenberg.org/ebooks/") || url.contains("archive.org/download/");
    if direct {
        let (shelf_url, shelf_title) = single_shelf(section);
        let sid = app.db.upsert_section_source(section, shelf_url, shelf_title, "shelf", "", "", "")?;
        let title = if h.title.is_empty() { file_title(&url) } else { h.title.clone() };
        let e = Entry { url: url.clone(), title: title.clone(), uploader: h.author.clone(), thumb: h.thumb.clone(), idx: now(), audio: fmt == "audio", ..Default::default() };
        let (id, _) = app.db.insert_reading(sid, section, &e, "file")?;
        if !h.author.is_empty() { app.db.set_item_meta(id, &h.author, ""); }
        return finish(app, sid, &title, vec![id], download);
    }

    match section {
        "novel" => {
            let p = webnovel_probe(app, &url).await?;
            let sid = app.db.upsert_section_source("novel", &p.url, &p.title, if p.crawl { "crawl" } else { "toc" }, &p.cover, &p.author, &p.summary)?;
            let mut items = vec![];
            for (i, (cu, ct)) in p.chapters.iter().enumerate() {
                let e = Entry { url: cu.clone(), title: ct.clone(), uploader: p.author.clone(), idx: i as i64, ..Default::default() };
                items.push(app.db.insert_reading(sid, "novel", &e, "webnovel")?.0);
            }
            finish(app, sid, &p.title, items, download)
        }
        "audiobook" => {
            // YouTube, podcasts hosting audiobooks, anything else yt-dlp can read
            let p = crate::links::probe(app, &url, Some(2000)).await?;
            let sid = app.db.upsert_section_source("audiobook", &p.source_url, &p.title, "audiobook", &p.thumb, &p.uploader, "")?;
            let mut items = vec![];
            for (i, e) in p.entries.iter().enumerate() {
                let e = Entry { idx: i as i64, audio: true, ..e.clone() };
                items.push(app.db.insert_reading(sid, "audiobook", &e, "audio")?.0);
            }
            finish(app, sid, &p.title, items, download)
        }
        _ => {
            // Comics / manga (and picture books): gallery-dl reads the link.
            let p = gallery_probe(app, &url).await?;
            let sid = app.db.upsert_section_source(section, &p.url, &p.title, "series", &p.cover, &p.author, "")?;
            let mut items = vec![];
            for (i, c) in p.chapters.iter().enumerate() {
                let e = Entry { url: c.0.clone(), title: c.1.clone(), uploader: p.author.clone(), idx: i as i64, ..Default::default() };
                items.push(app.db.insert_reading(sid, section, &e, "gallery")?.0);
            }
            finish(app, sid, &p.title, items, download)
        }
    }
}

fn finish(app: &App, sid: i64, title: &str, items: Vec<i64>, download: bool) -> Result<Added> {
    let mut queued = 0;
    if download {
        for id in &items {
            let preset = app.db.item(*id).map(|i| i.preset).unwrap_or_default();
            if jobs::enqueue_download(app, *id, &preset).is_some() { queued += 1; }
        }
    }
    Ok(Added { source_id: sid, title: title.to_string(), items, queued })
}

fn file_title(url: &str) -> String {
    let last = url.split('?').next().unwrap_or(url).trim_end_matches('/').rsplit('/').next().unwrap_or("Book");
    let t = reader::percent_decode(last);
    t.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(t).replace(['_', '-'], " ")
}

/// Look for new chapters of followed manga / web novels and download them.
pub async fn check_follows(app: &App, hours: i64, how: crate::news::How) {
    for src in app.db.reading_follows() {
        if now() - src.last_checked < hours * 3600 || src.url.starts_with("lumen:") { continue; }
        let section = app.db.source_section(src.id);
        // Manga in the library are kept up to date by library updates (manga.rs).
        if section == "manga" { continue; }
        // Comic and gallery sites need gallery-dl, which only runs while Lumen is open.
        if how.light && section != "novel" { continue; }
        app.db.touch_source(src.id);
        let found: Result<Vec<(String, String)>> = match (section.as_str(), src.kind.as_str()) {
            ("novel", "toc") => webnovel_probe(app, &src.url).await.map(|p| p.chapters),
            ("novel", _) => Ok(vec![]), // chained novels grow as chapters are downloaded
            ("manga", _) | ("book", "series") => gallery_probe(app, &src.url).await.map(|p| p.chapters),
            _ => Ok(vec![]),
        };
        let Ok(chs) = found else { continue };
        let base = app.db.items(&crate::db::ItemQuery { source: Some(src.id), limit: Some(100_000), ..Default::default() }).map(|v| v.len()).unwrap_or(0) as i64;
        let preset = if section == "novel" { "webnovel" } else { "gallery" };
        let download = app.settings().follow_download;
        let mut n = 0;
        for (cu, ct) in chs.iter().filter(|c| !app.db.has_url(&c.0)) {
            let e = Entry { url: cu.clone(), title: ct.clone(), idx: base + n, ..Default::default() };
            if let Ok((id, true)) = app.db.insert_reading(src.id, &section, &e, preset) {
                if download { jobs::enqueue_download(app, id, preset); }
                if base > 0 {
                    let open = json!({ "to": "page", "id": src.id });
                    crate::news::add(app, crate::news::News { kind: "chapters", key: &format!("item:{id}"), title: &src.title, text: ct, open }, how);
                }
                n += 1;
            }
        }
    }
}

// ======================= gallery-dl (comics & manga links) =======================

pub struct Series {
    pub url: String,
    pub title: String,
    pub author: String,
    pub cover: String,
    pub summary: String,
    pub chapters: Vec<(String, String)>,
    pub crawl: bool,
}

pub async fn gallery_probe(app: &App, url: &str) -> Result<Series> {
    let mut c = app.tools.gallerydl_cmd();
    c.args(["-j", "-o", "lang=en"]).arg("--").arg(url);
    let out = tokio::time::timeout(Duration::from_secs(120), c.output()).await.map_err(|_| anyhow!("Timed out reading that link"))??;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let v: Value = serde_json::from_str(text.trim()).map_err(|_| {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow!("{}", err.lines().filter(|l| l.contains("rror")).next_back().unwrap_or("gallery-dl couldn't read that link").trim())
    })?;
    Ok(parse_gallery_json(&v, url))
}

/// gallery-dl -j output: [[2, meta], [3, url, meta]…] for a chapter, [[6, url, meta]…] for a series.
pub fn parse_gallery_json(v: &Value, url: &str) -> Series {
    let msgs = v.as_array().cloned().unwrap_or_default();
    let s = |m: &Value, k: &str| m[k].as_str().map(String::from).or(m[k].as_i64().map(|x| x.to_string())).or(m[k].as_f64().map(|x| x.to_string())).unwrap_or_default();
    let mut chapters: Vec<(String, String, f64)> = vec![];
    let mut title = String::new();
    let mut author = String::new();
    let mut cover = String::new();
    let mut images = 0;
    for m in &msgs {
        let ty = m[0].as_i64().unwrap_or(0);
        let meta = if ty == 2 { &m[1] } else { &m[2] };
        if title.is_empty() {
            for k in ["manga", "series", "comic", "title", "gallery", "album"] { let t = s(meta, k); if !t.is_empty() { title = t; break; } }
        }
        if author.is_empty() {
            author = meta["author"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_else(|| s(meta, "author"));
        }
        if cover.is_empty() { cover = s(meta, "cover"); }
        match ty {
            6 => {
                let cu = m[1].as_str().unwrap_or("").to_string();
                if cu.is_empty() { continue; }
                let num = s(meta, "chapter");
                let minor = s(meta, "chapter_minor");
                let vol = s(meta, "volume");
                let ctitle = s(meta, "chapter_title");
                let ctitle = if ctitle.is_empty() { s(meta, "title") } else { ctitle };
                let mut name = String::new();
                if !vol.is_empty() && vol != "0" { name += &format!("Vol. {vol} "); }
                if !num.is_empty() { name += &format!("Ch. {num}{minor}"); }
                if !ctitle.is_empty() && ctitle != title { if !name.is_empty() { name += " — "; } name += &ctitle; }
                if name.is_empty() { name = format!("Part {}", chapters.len() + 1); }
                let order = format!("{num}{minor}").parse::<f64>().unwrap_or(f64::NAN);
                chapters.push((cu, name.trim().to_string(), order));
            }
            3 => images += 1,
            _ => {}
        }
    }
    let mut list: Vec<(String, String)>;
    if chapters.is_empty() {
        // A single chapter / gallery: the link itself is the one thing to save.
        list = if images > 0 || !msgs.is_empty() { vec![(url.to_string(), if title.is_empty() { "Chapter".into() } else { title.clone() })] } else { vec![] };
    } else {
        // Sites list newest first: put chapter 1 first.
        if chapters.iter().all(|c| !c.2.is_nan()) { chapters.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap()); }
        else if chapters.len() > 1 { chapters.reverse(); }
        let mut seen = std::collections::HashSet::new();
        list = chapters.into_iter().filter(|c| seen.insert(c.0.clone())).map(|c| (c.0, c.1)).collect();
    }
    if title.is_empty() { title = host_of(url); }
    list.dedup_by(|a, b| a.0 == b.0);
    Series { url: url.to_string(), title, author, cover, summary: String::new(), chapters: list, crawl: false }
}

// ======================= web novels =======================

fn sel(s: &str) -> scraper::Selector { scraper::Selector::parse(s).unwrap() }

fn clean(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

pub fn is_chapter_text(t: &str) -> bool {
    let l = t.to_lowercase();
    (l.contains("chapter") || l.starts_with("ch.") || l.starts_with("ch ") || l.contains("episode") || l.starts_with("prologue") || l.starts_with("epilogue")
        || l.split_whitespace().next().is_some_and(|w| w.trim_end_matches(['.', ':']).chars().all(|c| c.is_ascii_digit()) && !w.is_empty()))
        && t.len() < 160
}

/// A novel's front page (chapter list) or one chapter (then later chapters are found by
/// following "Next" links as you download).
pub async fn webnovel_probe(app: &App, url: &str) -> Result<Series> {
    let html = get_text(app, url, None).await?;
    let mut s = parse_webnovel_index(&html, url);
    if s.chapters.is_empty() {
        let ch = extract_chapter(&html, url);
        if ch.paras.len() < 3 { bail!("Couldn't find a chapter list or chapter text on that page"); }
        s.crawl = true;
        s.chapters = vec![(url.to_string(), ch.title.clone())];
        if s.title.is_empty() { s.title = ch.title; }
    }
    if s.title.is_empty() { s.title = host_of(url); }
    Ok(s)
}

pub fn parse_webnovel_index(html: &str, url: &str) -> Series {
    let doc = scraper::Html::parse_document(html);
    let meta = |prop: &str| doc.select(&sel(&format!("meta[property=\"{prop}\"], meta[name=\"{prop}\"]"))).next().and_then(|m| m.value().attr("content")).map(clean).unwrap_or_default();
    let h1 = doc.select(&sel("h1")).next().map(|e| clean(&e.text().collect::<String>())).unwrap_or_default();
    let title = if !h1.is_empty() { h1 } else { meta("og:title") };
    let host = host_of(url);
    let mut links: Vec<(String, String)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for a in doc.select(&sel("a[href]")) {
        let t = clean(&a.text().collect::<String>());
        let href = a.value().attr("href").unwrap_or("");
        if href.starts_with('#') || href.starts_with("javascript") || !is_chapter_text(&t) { continue; }
        let abs = join_url(url, href);
        if host_of(&abs) != host || abs.trim_end_matches('/') == url.trim_end_matches('/') { continue; }
        if seen.insert(abs.clone()) { links.push((abs, t)); }
    }
    // Need a real list, not a couple of "next/previous chapter" links.
    if links.len() < 5 { links.clear(); }
    // newest-first lists → reverse
    let num = |t: &str| t.split(|c: char| !c.is_ascii_digit()).find(|x| !x.is_empty()).and_then(|x| x.parse::<u64>().ok());
    if links.len() > 1 {
        if let (Some(a), Some(b)) = (num(&links[0].1), num(&links[links.len() - 1].1)) { if a > b { links.reverse(); } }
    }
    let author = meta("author").chars().take(80).collect();
    let cover = meta("og:image");
    let cover = if cover.is_empty() { cover } else { join_url(url, &cover) };
    Series { url: url.to_string(), title, author, cover, summary: meta("og:description").chars().take(500).collect(), chapters: links, crawl: false }
}

pub struct Chapter {
    pub title: String,
    pub paras: Vec<String>,
    pub next: Option<String>,
}

/// Pull the story text out of a chapter page: the block with the most paragraph text wins.
pub fn extract_chapter(html: &str, url: &str) -> Chapter {
    let doc = scraper::Html::parse_document(html);
    let title = doc.select(&sel("h1, h2, .chapter-title, title")).map(|e| clean(&e.text().collect::<String>())).find(|t| !t.is_empty()).unwrap_or_default();
    let junk = |t: &str| {
        let l = t.to_lowercase();
        t.len() < 40 && (l.contains("next chapter") || l.contains("previous chapter") || l.contains("table of contents") || l == "next" || l == "previous" || l.contains("index"))
    };
    let mut best: Option<(usize, Vec<String>)> = None;
    for el in doc.select(&sel("div, article, section, main, td")) {
        let mut paras = vec![];
        let mut score = 0;
        for child in el.children().filter_map(scraper::ElementRef::wrap) {
            if child.value().name() == "p" {
                let t = clean(&child.text().collect::<String>());
                if !t.is_empty() { score += t.len(); paras.push(t); }
            }
        }
        // Some sites use <br> lines instead of paragraphs.
        if paras.len() < 3 {
            let mut lines = vec![];
            let mut cur = String::new();
            for n in el.children() {
                match n.value() {
                    scraper::Node::Text(t) => cur.push_str(t),
                    scraper::Node::Element(e) if e.name() == "br" => { let c = clean(&cur); if !c.is_empty() { lines.push(c); } cur.clear(); }
                    scraper::Node::Element(e) if ["em", "i", "b", "strong", "span", "a"].contains(&e.name()) => {
                        if let Some(er) = scraper::ElementRef::wrap(n) { cur.push_str(&er.text().collect::<String>()); }
                    }
                    _ => {}
                }
            }
            let c = clean(&cur);
            if !c.is_empty() { lines.push(c); }
            let s2: usize = lines.iter().map(|l| l.len()).sum();
            if lines.len() >= 3 && s2 > score { score = s2; paras = lines; }
        }
        if best.as_ref().is_none_or(|b| score > b.0) && score > 0 { best = Some((score, paras)); }
    }
    let paras: Vec<String> = best.map(|b| b.1).unwrap_or_default().into_iter().filter(|p| !junk(p)).collect();
    // "Next chapter" link
    let mut next = None;
    if let Some(a) = doc.select(&sel("a[rel~=\"next\"], link[rel~=\"next\"]")).next() { next = a.value().attr("href").map(|h| join_url(url, h)); }
    if next.is_none() {
        for a in doc.select(&sel("a[href]")) {
            let t = clean(&a.text().collect::<String>()).to_lowercase();
            let cls = format!("{} {}", a.value().attr("class").unwrap_or(""), a.value().attr("id").unwrap_or("")).to_lowercase();
            let looks = t == "next" || t.starts_with("next chapter") || t.starts_with("next ›") || t.starts_with("next »") || t.starts_with("next >") || t == "›" || t == "»" || t == "→" || t.ends_with("next chapter")
                || (cls.contains("next") && !cls.contains("prev") && t.len() < 30);
            if looks {
                let h = a.value().attr("href").unwrap_or("");
                if !h.starts_with('#') && !h.starts_with("javascript") { next = Some(join_url(url, h)); break; }
            }
        }
    }
    let next = next.filter(|n| n.trim_end_matches('/') != url.trim_end_matches('/') && host_of(n) == host_of(url));
    Chapter { title, paras, next }
}

// ======================= downloading =======================

fn dest_dir(app: &App, section: &str, shelf: &str) -> PathBuf {
    let base = PathBuf::from(app.settings().media_dir);
    let top = match section { "manga" => "Manga & comics", "novel" => "Novels", "audiobook" => "Audiobooks", _ => "Books" };
    let p = base.join(top);
    if shelf.is_empty() || shelf.starts_with("lumen:") { p } else { p.join(safe_name(shelf)) }
}

/// The reading side of the download queue. Called by the job runner for items whose preset is
/// file | gallery | webnovel.
pub async fn download(app: &App, job: &Job, cancel: oneshot::Receiver<()>) -> Result<()> {
    let item_id = job.item_id.ok_or_else(|| anyhow!("missing item"))?;
    let it = app.db.item(item_id).ok_or_else(|| anyhow!("Item was removed"))?;
    if it.status == "done" && Path::new(&it.file).exists() { return Ok(()); } // (stopped at the very end, and wanted after all)
    let section = if it.section.is_empty() { "book".to_string() } else { it.section.clone() };
    let src = it.source_id.and_then(|x| app.db.source(x));
    let shelf = src.as_ref().filter(|s| !s.url.starts_with("lumen:")).map(|s| s.title.clone()).unwrap_or_default();
    let dir = dest_dir(app, &section, &shelf);
    std::fs::create_dir_all(&dir).ok();
    app.db.set_status(item_id, "downloading", None, "");
    let file = match job.preset.as_str() {
        _ if crate::fetch::made_already(app, item_id).is_some() => crate::fetch::made_already(app, item_id).unwrap_or_default(),
        "gallery" => gallery_chapter(app, job, &it, &dir, cancel).await?,
        "webnovel" | "webnovel-chain" => novel_chapter(app, job, &it, &dir, cancel).await?,
        "msrc" => crate::manga::download_chapter(app, job, &it, &dir, cancel).await?,
        _ => direct_file(app, job, &it, &dir, cancel).await?,
    };
    if let Err(msg) = crate::protect::check_file(app, &file, false).await { crate::fetch::clean(app, item_id); bail!("{msg}"); }
    app.db.set_done(item_id, &file.to_string_lossy(), &json!([]), section == "audiobook");
    jobs::settled(app, item_id, &file)
}

fn numbered(it: &crate::db::Item, width: usize) -> String {
    let src_shelf = it.source_title.starts_with("Books") || it.source_title.is_empty();
    if src_shelf { return safe_name(&it.title); }
    // "01 - A Scandal in Bohemia" already carries its number.
    let t = it.title.trim();
    let has_num = t.chars().take_while(|c| c.is_ascii_digit()).count() > 0 && t.chars().skip_while(|c| c.is_ascii_digit()).next().is_some_and(|c| " -._:".contains(c));
    if has_num { safe_name(t) } else { format!("{:0width$} {}", it.idx + 1, safe_name(t), width = width) }
}

async fn direct_file(app: &App, job: &Job, it: &crate::db::Item, dir: &Path, mut cancel: oneshot::Receiver<()>) -> Result<PathBuf> {
    use tokio::io::AsyncWriteExt;
    let auth = catalog_for(app, &it.url);
    let mut req = app.http.get(&it.url).header("User-Agent", UA).timeout(Duration::from_secs(3600));
    if let Some(c) = &auth { req = req.basic_auth(&c.username, Some(&c.password)); }
    // Name: "Author - Title.ext" for books, "01 Chapter.mp3" for audiobook chapters.
    let guess_ext = |ct: &str| -> String {
        let f = format_of(ct, &it.url);
        match f { "audio" => it.url.split('?').next().unwrap_or("").rsplit('.').next().filter(|e| e.len() <= 4).unwrap_or("mp3").to_string(), "file" | "html" => "bin".into(), x => x.into() }
    };
    let base_name = if it.section == "audiobook" || it.section == "manga" && !it.source_title.is_empty() && it.source_title != "Comics" {
        numbered(it, 3)
    } else if !it.artist.is_empty() || !it.uploader.is_empty() {
        safe_name(&format!("{} - {}", if it.artist.is_empty() { &it.uploader } else { &it.artist }, it.title))
    } else { safe_name(&it.title) };
    // (by its number: the EPUB and the PDF of one book have the same name, and came in the same file)
    let part = crate::fetch::beside(app, it.id, dir, "part")?;
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let whole = req.try_clone();
    if have > 0 { req = req.header("Range", format!("bytes={have}-")); }
    let mut res = req.again().await.map_err(|e| anyhow!("Couldn't reach {}: {e}", host_of(&it.url)))?;
    // Nothing after what's here already: that part isn't of this file, or it was complete. From the start, then.
    if let (416, Some(r)) = (res.status().as_u16(), whole) { res = r.again().await?; }
    if res.status() == reqwest::StatusCode::UNAUTHORIZED { bail!("{} wants your name and password. Remove it in Read → Books → Browse and add it again with them", host_of(&it.url)); }
    let res = res.error_for_status()?;
    let ct = res.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    if ct.contains("text/html") && !it.url.contains(".htm") { bail!("That link opens a web page, not a file. It may need a login or the book isn't free"); }
    let resumed = res.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let total = res.content_length().map(|l| l + if resumed { have } else { 0 });
    let mut f = tokio::fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(&part).await?;
    let mut done = if resumed { have } else { 0 };
    let mut stream = res;
    let started = std::time::Instant::now();
    let mut last = std::time::Instant::now();
    loop {
        let chunk = tokio::select! {
            c = stream.chunk() => c?,
            _ = &mut cancel => { f.flush().await.ok(); bail!("Cancelled"); }
        };
        let Some(chunk) = chunk else { break };
        f.write_all(&chunk).await?;
        done += chunk.len() as u64;
        if last.elapsed() > Duration::from_millis(500) {
            last = std::time::Instant::now();
            let secs = started.elapsed().as_secs_f64().max(0.1);
            let speed = (done - if resumed { have } else { 0 }) as f64 / secs;
            app.jobs.update(job.id, |j| {
                j.progress = total.map(|t| (done as f64 / t.max(1) as f64 * 100.0) as f32).unwrap_or(50.0);
                j.speed = crate::measure::speed(speed);
                j.eta = total.filter(|_| speed > 0.0).map(|t| crate::measure::time((t.saturating_sub(done)) as f64 / speed)).unwrap_or_default();
                j.stage = "downloading".into();
            });
        }
    }
    f.flush().await?;
    drop(f);
    // What it is stands in the file itself; sites are often wrong or silent about it.
    let ext = sniff(&part).map(String::from).unwrap_or_else(|| guess_ext(&ct));
    let dest = unique(dir.join(format!("{base_name}.{ext}")));
    crate::fetch::about_to_be(app, it.id, &dest);
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}


fn unique(p: PathBuf) -> PathBuf {
    if !p.exists() { return p; }
    let stem = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    (2..).map(|n| p.with_file_name(format!("{stem} ({n}).{ext}"))).find(|q| !q.exists()).unwrap()
}

async fn gallery_chapter(app: &App, job: &Job, it: &crate::db::Item, dir: &Path, cancel: oneshot::Receiver<()>) -> Result<PathBuf> {
    let folder = dir.join(numbered(it, 4));
    std::fs::create_dir_all(&folder)?;
    let mut c = app.tools.gallerydl_cmd();
    c.args(["-o", "lang=en", "-D"]).arg(&folder).arg("--").arg(&it.url);
    let id = job.id;
    let mut count = 0;
    let (ok, errors) = jobs::run_tool_pub(c, cancel, |l| {
        let t = l.trim();
        if !t.is_empty() && (t.contains('/') || t.contains('\\')) {
            count += 1;
            app.jobs.update(id, |j| { j.stage = format!("{count} pages"); j.progress = 50.0; });
        }
    }).await?;
    let pages = reader::image_list(&folder).map(|v| v.len()).unwrap_or(0);
    if pages == 0 {
        bail!("{}", if ok { "No pages were found at that link".to_string() } else { errors.last().cloned().unwrap_or_else(|| "gallery-dl failed".into()) });
    }
    Ok(folder)
}

async fn novel_chapter(app: &App, job: &Job, it: &crate::db::Item, dir: &Path, cancel: oneshot::Receiver<()>) -> Result<PathBuf> {
    let html = tokio::select! {
        h = get_text(app, &it.url, None) => h?,
        _ = cancel => bail!("Cancelled"),
    };
    let ch = extract_chapter(&html, &it.url);
    if ch.paras.is_empty() { bail!("Couldn't find the chapter text on that page"); }
    let title = if it.title.is_empty() || it.title == "Next chapter" { ch.title.clone() } else { it.title.clone() };
    let path = dir.join(format!("{}.html", numbered(&crate::db::Item { title: title.clone(), ..it.clone() }, 4)));
    std::fs::write(&path, reader::chapter_html(&title, &ch.paras))?;
    if title != it.title { app.db.rename_item(it.id, &title); }
    // Chained novels: the next chapter appears as you go; keep going when downloading "all".
    if let Some(next) = ch.next {
        if it.source_id.and_then(|x| app.db.source(x)).is_some_and(|s| s.kind == "crawl") && !app.db.has_url(&next) {
            let e = Entry { url: next.clone(), title: "Next chapter".into(), uploader: it.uploader.clone(), idx: it.idx + 1, ..Default::default() };
            if let Ok((nid, true)) = app.db.insert_reading(it.source_id.unwrap_or(0), "novel", &e, "webnovel") {
                if job.preset == "webnovel-chain" || it.source_id.and_then(|x| app.db.source(x)).is_some_and(|s| s.follow) {
                    tokio::time::sleep(Duration::from_millis(800)).await; // be gentle with the site
                    jobs::enqueue_download(app, nid, "webnovel-chain");
                }
            }
        }
    }
    Ok(path)
}

// ======================= your own files =======================

/// Bring in books / comics / audiobooks you already have. Files stay where they are.
pub async fn import_folder(app: &App, section: &str, folder: &str) -> Result<Value> {
    let section = section_ok(section)?;
    let root = PathBuf::from(folder.trim());
    if !root.is_dir() { bail!("That folder doesn't exist"); }
    let mut added = 0;
    let mut shelves = std::collections::HashSet::new();
    let mut walk: std::collections::VecDeque<(PathBuf, u32)> = std::collections::VecDeque::from([(root.clone(), 0)]);
    while let Some((dir, depth)) = walk.pop_front() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)?.flatten().map(|e| e.path()).collect();
        entries.sort_by(|a, b| reader::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
        let images_here = entries.iter().filter(|p| p.is_file() && reader::is_image(&p.to_string_lossy())).count();
        // A folder of pictures is one comic chapter.
        if section == "manga" && images_here >= 2 && dir != root {
            let series = dir.parent().filter(|p| *p != root.parent().unwrap_or(&root)).map(|p| p.to_path_buf()).unwrap_or(root.clone());
            let sid = app.db.upsert_section_source("manga", &format!("local:{}", series.display()), &name_of(&series), "local", "", "", "")?;
            shelves.insert(sid);
            if local_item(app, sid, section, &dir, &name_of(&dir))? { added += 1; }
            continue;
        }
        for p in &entries {
            if p.is_dir() { if depth < 6 { walk.push_back((p.clone(), depth + 1)); } continue; }
            let kind = reader::kind_of(p);
            let ok = match section {
                "audiobook" => kind == "audio",
                "manga" => kind == "images" || kind == "pdf",
                _ => ["epub", "pdf", "text", "html", "images"].contains(&kind),
            };
            if !ok { continue; }
            let (url, title) = (format!("local:{}", dir.display()), name_of(&dir));
            // (a folder of pages is one novel; the way Lumen saves them itself)
            let grouped = section == "audiobook" || section == "manga" || section == "novel" && matches!(kind, "text" | "html");
            let sid = if grouped && dir != root {
                app.db.upsert_section_source(section, &url, &title, "local", "", "", "")?
            } else {
                let (u, t) = single_shelf(section);
                app.db.upsert_section_source(section, u, t, "shelf", "", "", "")?
            };
            shelves.insert(sid);
            // (one that's there already isn't opened again to read its title: adding a book to a shelf of five hundred took a minute)
            let known = app.db.item_by_url(&format!("file:{}", p.display())).and_then(|i| app.db.item(i));
            if known.as_ref().is_some_and(|i| i.status == "done" && Path::new(&i.file) == p) { continue; }
            let mut title = if section == "manga" { name_of(p) } else { nice_name(&name_of(p)) };
            if let Some(k) = known { title = k.title; } else if kind == "epub" {
                if let Ok(info) = reader::epub_info(p) {
                    let t = info["title"].as_str().unwrap_or("");
                    if !t.is_empty() { title = t.to_string(); }
                }
            }
            if local_item(app, sid, section, p, &title)? { added += 1; }
        }
    }
    Ok(json!({ "added": added, "shelves": shelves.len() }))
}

/// A file's name as a title: "0012 Chapter 12_ The Storm" is "Chapter 12: The Storm".
fn nice_name(n: &str) -> String {
    let t = crate::re!(r"(?i)^(?:0\d{2,}[ ._-]+(\D)|\d{3,}[ ._-]+(chapter|hoofdstuk|part|deel)\b)").replace(n, "$1$2").replace("_ ", ": ").replace('_', " ");
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { n.to_string() } else { t }
}

fn name_of(p: &Path) -> String {
    let n = p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    if p.is_file() { n.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(n) } else { n }
}

fn local_item(app: &App, sid: i64, section: &str, path: &Path, title: &str) -> Result<bool> {
    let e = Entry { url: format!("file:{}", path.display()), title: title.to_string(), idx: now(), audio: section == "audiobook", ..Default::default() };
    let (id, new) = app.db.insert_reading(sid, section, &e, "file")?;
    // keep folder order for chapters
    if new {
        let n = app.db.items(&crate::db::ItemQuery { source: Some(sid), limit: Some(100_000), ..Default::default() }).map(|v| v.len()).unwrap_or(1);
        app.db.set_idx(id, n as i64 - 1);
    }
    app.db.set_done(id, &path.to_string_lossy(), &json!([]), section == "audiobook");
    Ok(new)
}

// ======================= export =======================

/// Save a chapter, a whole series, or a book in a format you choose. Returns the file made.
pub async fn export(app: &App, ids: &[i64], format: &str, name: &str) -> Result<PathBuf> {
    let items: Vec<crate::db::Item> = ids.iter().filter_map(|i| app.db.item(*i)).filter(|i| i.status == "done" && !i.file.is_empty()).collect();
    if items.is_empty() { bail!("Download it first. There's nothing saved to export yet"); }
    let out_dir = PathBuf::from(app.settings().media_dir).join("Exports");
    std::fs::create_dir_all(&out_dir)?;
    let series = items[0].source_id.and_then(|x| app.db.source(x)).filter(|s| !s.url.starts_with("lumen:") && items.len() > 1).map(|s| s.title);
    let stem = safe_name(if !name.is_empty() { name } else if let Some(t) = &series { t } else { &items[0].title });
    match format {
        "cbz" | "pdf" => {
            let mut pages: Vec<(PathBuf, String)> = vec![];
            for it in &items {
                let p = PathBuf::from(&it.file);
                if reader::kind_of(&p) != "images" { bail!("“{}” isn't a picture chapter", it.title); }
                pages.extend(reader::image_list(&p)?.into_iter().map(|n| (p.clone(), n)));
            }
            if pages.is_empty() { bail!("No pages found"); }
            let dest = unique(out_dir.join(format!("{stem}.{format}")));
            if format == "cbz" {
                reader::write_cbz(&pages, &dest)?;
            } else {
                let mut jpegs = vec![];
                for (src, n) in &pages {
                    let data = reader::read_page(src, n)?;
                    jpegs.push(if data.starts_with(&[0xFF, 0xD8]) { data } else { to_jpeg(app, &data).await? });
                }
                let d = dest.clone();
                tokio::task::spawn_blocking(move || reader::write_pdf(&jpegs, &d)).await??;
            }
            Ok(dest)
        }
        "epub" => {
            let mut chapters = vec![];
            for it in &items {
                let p = PathBuf::from(&it.file);
                match reader::kind_of(&p) {
                    "html" => { let (t, paras) = reader::chapter_paras(&std::fs::read_to_string(&p)?); chapters.push(reader::EpubChapter { title: if t.is_empty() { it.title.clone() } else { t }, paras }); }
                    "text" => { let t = std::fs::read_to_string(&p)?; chapters.push(reader::EpubChapter { title: it.title.clone(), paras: t.split("\n\n").map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect() }); }
                    "epub" if items.len() == 1 => { let dest = unique(out_dir.join(format!("{stem}.epub"))); std::fs::copy(crate::reader::as_zip(&p)?, &dest)?; return Ok(dest); }
                    _ => bail!("“{}” can't go into an EPUB", it.title),
                }
            }
            let src = items[0].source_id.and_then(|x| app.db.source(x));
            let author = items[0].uploader.clone();
            let cover = match src.as_ref().map(|s| s.thumb.clone()).filter(|t| t.starts_with("http")) {
                Some(u) => app.http.get(&u).header("User-Agent", UA).again().await.ok().and_then(|r| r.error_for_status().ok()),
                None => None,
            };
            let cover = match cover { Some(r) => r.bytes().await.ok().map(|b| b.to_vec()), None => None };
            let cover = cover.and_then(|b| { let ext = if b.starts_with(&[0x89, b'P']) { "png" } else if b.starts_with(&[0xFF, 0xD8]) { "jpg" } else { return None }; Some((b, ext)) });
            let dest = unique(out_dir.join(format!("{stem}.epub")));
            let title = if name.is_empty() { src.map(|s| s.title).unwrap_or_else(|| items[0].title.clone()) } else { name.to_string() };
            reader::write_epub(&title, &author, &chapters, cover.as_ref().map(|(b, e)| (b.clone(), *e)), &dest)?;
            Ok(dest)
        }
        "original" => {
            if items.len() == 1 && PathBuf::from(&items[0].file).is_file() {
                return Ok(PathBuf::from(&items[0].file));
            }
            // several files / a picture folder → one zip
            let dest = unique(out_dir.join(format!("{stem}.zip")));
            let f = std::fs::File::create(&dest)?;
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            use std::io::Write;
            for it in &items {
                let p = PathBuf::from(&it.file);
                if p.is_dir() {
                    for n in reader::image_list(&p)? { z.start_file(format!("{}/{}", safe_name(&it.title), n), opts)?; z.write_all(&reader::read_page(&p, &n)?)?; }
                } else {
                    z.start_file(p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(), opts)?;
                    z.write_all(&std::fs::read(&p)?)?;
                }
            }
            z.finish()?;
            Ok(dest)
        }
        _ => bail!("Unknown format"),
    }
}

async fn to_jpeg(app: &App, data: &[u8]) -> Result<Vec<u8>> {
    let tmp = app.data.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    let src = tmp.join(format!("page-{}-{}.img", std::process::id(), now()));
    let dst = src.with_extension("jpg");
    std::fs::write(&src, data)?;
    let st = cmd(&crate::media::tool(app, "ffmpeg")).args(["-v", "error", "-y", "-i"]).arg(&src).args(["-q:v", "3"]).arg(&dst).status().await?;
    let _ = std::fs::remove_file(&src);
    if !st.success() { bail!("Couldn't convert a page to JPEG"); }
    let b = std::fs::read(&dst)?;
    let _ = std::fs::remove_file(&dst);
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_of_files() {
        assert_eq!(nice_name("0012 Chapter 12_ The Storm"), "Chapter 12: The Storm");
        assert_eq!((nice_name("1984"), nice_name("2001 A Space Odyssey"), nice_name("my_old_story")), ("1984".into(), "2001 A Space Odyssey".into(), "my old story".into()));
    }


    #[test]
    fn files_say_what_they_are() {
        let d = std::env::temp_dir().join(format!("lumen-sniff-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut kindle = vec![0u8; 60]; kindle.extend(b"BOOKMOBI........");
        for (n, b, want) in [("a", b"%PDF-1.7".to_vec(), Some("pdf")), ("b", b"Rar!\x1a\x07".to_vec(), Some("cbr")), ("c", b"7z\xBC\xAF\x27\x1C".to_vec(), Some("cb7")), ("d", kindle, Some("mobi")), ("e", b"PK\x03\x04 pictures".to_vec(), Some("cbz")), ("f", b"hello".to_vec(), None)] {
            std::fs::write(d.join(n), b).unwrap();
            assert_eq!(sniff(&d.join(n)), want, "{n}");
        }
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!((format_of("application/x-cbr", ""), format_of("application/vnd.comicbook-rar", ""), format_of("application/vnd.comicbook+zip", "")), ("cbr", "cbr", "cbz"));
        assert_eq!(fill("https://x.example/s?q={searchTerms}&page={startPage?}", "a b"), "https://x.example/s?q=a%20b&page=");
    }

    #[test]
    fn gutenberg_feed() {
        let xml = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><title>Search</title>
          <entry><title>Sort by popularity</title><link rel="subsection" href="/ebooks/search.opds/?sort=x"/></entry>
          <entry><title>Pride and Prejudice</title><content type="text">Jane Austen</content><link type="application/atom+xml;profile=opds-catalog" rel="subsection" href="/ebooks/1342.opds"/></entry></feed>"#;
        let r = parse_gutenberg(xml);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["author"], "Jane Austen");
        assert_eq!(r[0]["url"], "https://www.gutenberg.org/ebooks/1342.epub3.images");
    }

    #[test]
    fn gutenberg_links() {
        for u in ["https://www.gutenberg.org/ebooks/345", "https://gutenberg.org/ebooks/345.epub3.images", "https://www.gutenberg.org/files/345/345-h/345-h.htm",
                  "https://www.gutenberg.org/cache/epub/345/pg345-images.html", "https://m.gutenberg.org/ebooks/345?x=1"] {
            assert_eq!((gutenberg_number(u), link_kind(u)), (Some(345), "book"), "{u}");
        }
        for u in ["https://www.gutenberg.org/", "https://www.gutenberg.org/ebooks/search/?query=dracula", "https://www.gutenberg.org/ebooks/bookshelf/", "https://gutenberg.org"] {
            assert_eq!((gutenberg_number(u), link_kind(u)), (None, "search"), "{u}");
        }
        assert_eq!(link_kind("https://notgutenberg.org/ebooks/345"), "");
        assert_eq!(link_kind("https://example.org/a%20book.EPUB?dl=1"), "book");
        assert_eq!(link_kind("https://www.youtube.com/watch?v=x"), "");
        assert_eq!(gutenberg_title("<html><title>Dracula by Bram Stoker | Project Gutenberg</title>"), Some(("Dracula".into(), "Bram Stoker".into())));
        assert_eq!(gutenberg_title("<TITLE>Death by Water by A. Person - Free Ebook</TITLE>"), Some(("Death by Water".into(), "A. Person".into())));
        assert_eq!(gutenberg_title("<title>Project Gutenberg</title>"), None);
    }

    #[test]
    fn opds_feed() {
        let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>My comics</title>
          <link rel="search" type="application/opensearchdescription+xml" href="/opds/search.xml"/>
          <link rel="next" href="?page=2"/>
          <entry><title>Series A</title><link rel="subsection" type="application/atom+xml;profile=opds-catalog;kind=acquisition" href="/opds/series/1"/></entry>
          <entry><title>Issue 1</title><author><name>Someone</name></author>
            <link rel="http://opds-spec.org/image/thumbnail" href="/t/1.jpg"/>
            <link rel="http://opds-spec.org/acquisition" type="application/vnd.comicbook+zip" href="/dl/1.cbz"/>
            <link rel="http://opds-spec.org/acquisition" type="application/pdf" href="/dl/1.pdf"/></entry></feed>"#;
        let f = parse_opds(xml, "https://komga.local/opds/v1.2/catalog").unwrap();
        assert_eq!(f["search_osd"], "https://komga.local/opds/search.xml");
        assert_eq!(f["next"], "https://komga.local/opds/v1.2/catalog?page=2");
        assert_eq!(f["entries"][0]["kind"], "folder");
        assert_eq!(f["entries"][0]["nav"], "https://komga.local/opds/series/1");
        assert_eq!(f["entries"][1]["format"], "cbz");
        assert_eq!(f["entries"][1]["kind"], "comic");
        assert_eq!(f["entries"][1]["thumb"], "https://komga.local/t/1.jpg");
    }

    #[test]
    fn gallery_series() {
        let v = json!([
            [6, "https://site/ch/2", {"manga": "Hero", "chapter": 2, "chapter_minor": "", "title": "Second"}],
            [6, "https://site/ch/1", {"manga": "Hero", "chapter": 1, "chapter_minor": "", "title": "First"}],
            [6, "https://site/ch/1.5", {"manga": "Hero", "chapter": 1, "chapter_minor": ".5", "title": ""}]
        ]);
        let s = parse_gallery_json(&v, "https://site/series");
        assert_eq!(s.title, "Hero");
        assert_eq!(s.chapters.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), vec!["https://site/ch/1", "https://site/ch/1.5", "https://site/ch/2"]);
        assert_eq!(s.chapters[0].1, "Ch. 1 — First");
        let single = json!([[2, {"title": "One-shot"}], [3, "https://img/1.jpg", {}], [3, "https://img/2.jpg", {}]]);
        let s = parse_gallery_json(&single, "https://site/oneshot");
        assert_eq!(s.chapters, vec![("https://site/oneshot".to_string(), "One-shot".to_string())]);
    }

    #[test]
    fn novel_pages() {
        let index = r#"<html><head><meta property="og:title" content="X"></head><body><h1>The Wandering Inn</h1><ul>
            <li><a href="/ch/5">Chapter 5</a></li><li><a href="/ch/4">Chapter 4</a></li><li><a href="/ch/3">Chapter 3</a></li>
            <li><a href="/ch/2">Chapter 2</a></li><li><a href="/ch/1">Chapter 1: Start</a></li><li><a href="https://other.com/ch/9">Chapter 9</a></li></ul></body></html>"#;
        let s = parse_webnovel_index(index, "https://novel.site/book");
        assert_eq!(s.title, "The Wandering Inn");
        assert_eq!(s.chapters.len(), 5);
        assert_eq!(s.chapters[0].0, "https://novel.site/ch/1");
        let ch = r#"<html><body><h1>Chapter 1</h1><div class="nav"><a href="/ch/0">Previous Chapter</a><a class="btn next" href="/ch/2">Next Chapter</a></div>
            <div class="content"><p>It was a dark night.</p><p>The rain fell.</p><p>She ran.</p><p>Next Chapter</p></div><div class="footer"><p>Ads</p></div></body></html>"#;
        let c = extract_chapter(ch, "https://novel.site/ch/1");
        assert_eq!(c.paras, vec!["It was a dark night.", "The rain fell.", "She ran."]);
        assert_eq!(c.next.as_deref(), Some("https://novel.site/ch/2"));
        let br = r#"<html><body><div id="chr">Line one<br>Line <em>two</em><br>Line three<br></div></body></html>"#;
        assert_eq!(extract_chapter(br, "https://x/1").paras, vec!["Line one", "Line two", "Line three"]);
    }
}

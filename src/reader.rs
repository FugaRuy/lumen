//! Reading: what's inside a book or chapter (EPUB, PDF, CBZ, image folders, text, saved web
//! chapters), serving its pages to the reader, and exporting (CBZ, PDF, EPUB).
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const IMG_EXT: [&str; 7] = ["jpg", "jpeg", "png", "webp", "gif", "avif", "bmp"];
pub const AUDIO_EXT: [&str; 8] = ["mp3", "m4a", "m4b", "ogg", "opus", "flac", "aac", "wav"];

fn ext_of(p: &Path) -> String {
    p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase()
}
pub fn is_image(name: &str) -> bool {
    IMG_EXT.contains(&ext_of(Path::new(name)).as_str())
}

/// "Chapter 10" sorts after "Chapter 9".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| -> Vec<(String, u64)> {
        let mut out = vec![];
        let mut txt = String::new();
        let mut num = String::new();
        for c in s.to_lowercase().chars() {
            if c.is_ascii_digit() {
                num.push(c);
            } else {
                if !num.is_empty() { out.push((std::mem::take(&mut txt), num.parse().unwrap_or(0))); num.clear(); }
                txt.push(c);
            }
        }
        out.push((txt, num.parse().unwrap_or(u64::MAX)));
        out
    };
    key(a).cmp(&key(b))
}

/// Who draws the pages of a PDF. On the phone that's Android (app/src/jvm.rs), and a PDF is read like a comic: a stack of
/// pages. The PC leaves PDFs to the browser.
pub struct PdfPages { pub count: fn(&Path) -> Result<usize>, pub page: fn(&Path, usize, u32) -> Result<Vec<u8>> }
pub static PDF: std::sync::OnceLock<PdfPages> = std::sync::OnceLock::new();
/// How wide a PDF's page is drawn, unless somebody zooms in.
pub const PDF_WIDE: u32 = 1600;
/// Pictures Lumen can't read itself (AVIF, HEIC): Android turns them into a JPEG or PNG (app/src/jvm.rs).
pub static OTHER_PICTURES: std::sync::OnceLock<fn(&[u8]) -> Result<Vec<u8>>> = std::sync::OnceLock::new();
/// The same picture in a kind that can be read.
pub fn known_kind(b: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let odd = b.get(4..8) == Some(b"ftyp") && b.get(8..12).is_some_and(|k| matches!(k, b"avif" | b"avis" | b"heic" | b"heix" | b"mif1" | b"msf1"));
    match OTHER_PICTURES.get().filter(|_| odd).map(|f| f(b)) { Some(Ok(v)) => v.into(), Some(Err(e)) => { eprintln!("a picture couldn't be read: {e:#}"); b.into() } None => b.into() }
}

fn is_pdf(p: &Path) -> bool { ext_of(p) == "pdf" && p.is_file() }

/// Comics in one file. What's really in it is seen from its first bytes: many a "cbr" is a zip.
pub const COMIC_EXT: [&str; 8] = ["cbz", "zip", "cbr", "rar", "cb7", "7z", "cbt", "tar"];
fn packed(path: &Path) -> Option<&'static str> {
    let mut b = vec![];
    std::fs::File::open(path).ok()?.take(300).read_to_end(&mut b).ok()?;
    Some(if b.starts_with(b"PK") { "zip" } else if b.starts_with(b"Rar!") { "rar" } else if b.starts_with(b"7z\xBC\xAF") { "7z" } else if b.get(257..262) == Some(b"ustar") { "tar" } else { return None })
}

/// What kind of thing a file (or folder) is, for the reader.
pub fn kind_of(path: &Path) -> &'static str {
    if path.is_dir() { return "images"; }
    match ext_of(path).as_str() {
        "epub" | "mobi" | "azw" | "azw3" | "prc" => "epub",
        "pdf" => if PDF.get().is_some() { "images" } else { "pdf" },
        e if COMIC_EXT.contains(&e) => "images",
        "txt" | "md" => "text",
        "html" | "htm" | "xhtml" => "html",
        e if AUDIO_EXT.contains(&e) => "audio",
        e if IMG_EXT.contains(&e) => "image",
        _ => "unknown",
    }
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>> {
    let f = std::fs::File::open(as_zip(path)?).with_context(|| format!("Can't open {}", path.display()))?;
    zip::ZipArchive::new(f).context("This file is damaged, or isn't really a book or comic")
}

/// The most one page, picture or chapter in a book or comic can be.
const ONE_FILE: u64 = 150 << 20;
pub fn zip_read(path: &Path, name: &str) -> Result<Vec<u8>> {
    let mut z = open_zip(path)?;
    // Some books get the letter case of their own links wrong.
    let real = if z.index_for_name(name).is_some() { name.to_string() } else {
        let want = name.to_lowercase();
        z.file_names().find(|n| n.to_lowercase() == want).map(String::from).ok_or_else(|| anyhow!("Not in the book: {name}"))?
    };
    let f = z.by_name(&real)?;
    // (what it says about its size can be anything: a file of a few kilobytes can become more than a phone has)
    let mut buf = Vec::with_capacity((f.size() as usize).min(32 << 20));
    f.take(ONE_FILE + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > ONE_FILE { bail!("There's a page or picture in it that's far too big to be real"); }
    Ok(buf)
}

// ---------------- EPUB ----------------

fn join_href(base_dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let href = percent_decode(href);
    let mut parts: Vec<&str> = if base_dir.is_empty() { vec![] } else { base_dir.split('/').filter(|x| !x.is_empty()).collect() };
    for seg in href.split('/') {
        match seg {
            "" | "." => {}
            ".." => { parts.pop(); }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(a), Some(c)) = (hex(b[i + 1]), hex(b[i + 2])) { out.push((a * 16 + c) as u8); i += 3; continue; }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn dir_of(p: &str) -> String {
    p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default()
}

/// XML with DOCTYPEs allowed (most EPUB pages have one).
pub fn parse_xml(s: &str) -> std::result::Result<roxmltree::Document<'_>, roxmltree::Error> {
    roxmltree::Document::parse_with_options(s, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() })
}

/// Text of any age: UTF-8, or the way Windows used to write it.
pub fn text_of(b: &[u8]) -> String {
    if let Some((e, skip)) = encoding_rs::Encoding::for_bom(b) { return e.decode_without_bom_handling(&b[skip..]).0.into_owned(); }
    match std::str::from_utf8(b) {
        Ok(t) => t.to_string(),
        // (what the page says about itself, else Western European. One wrong letter in a UTF-8 book stays one wrong letter.)
        Err(e) => {
            let said = crate::re!(r#"(?i)(?:charset|encoding)\s*=\s*["']?\s*([a-z0-9_\-]+)"#).captures(&String::from_utf8_lossy(&b[..b.len().min(2048)])).and_then(|c| encoding_rs::Encoding::for_label(c[1].as_bytes()));
            if said == Some(encoding_rs::UTF_8) || said.is_none() && (e.valid_up_to() > 20_000 || e.error_len().is_none()) { return String::from_utf8_lossy(b).into_owned(); }
            said.unwrap_or(encoding_rs::WINDOWS_1252).decode(b).0.into_owned()
        }
    }
}

/// XML that can be read. Books made by hand often have a loose "&" or "&nbsp;", which XML doesn't allow; one of those made
/// the whole book impossible to open.
fn readable(s: String) -> String {
    if parse_xml(&s).is_ok() { return s; }
    let from = s.find('<').unwrap_or(0);
    let mut out = String::with_capacity(s.len());
    let mut rest = &s[from..];
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let name = rest.char_indices().take(12).find(|c| c.1 == ';').map(|c| &rest[..c.0]).filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '#'));
        match name {
            Some(n) if matches!(n, "amp" | "lt" | "gt" | "quot" | "apos") || n.starts_with('#') => out.push('&'),
            Some(n) if crate::links::unescape(&format!("&{n};")) != format!("&{n};") => { out.push_str(&crate::links::unescape(&format!("&{n};"))); rest = &rest[n.len() + 1..]; }
            _ => out.push_str("&amp;"),
        }
    }
    out.push_str(rest);
    out.retain(|c| c >= ' ' || matches!(c, '\n' | '\r' | '\t'));
    if parse_xml(&out).is_ok() { out } else { s }
}

fn xml_text(n: roxmltree::Node) -> String {
    n.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Title, author, chapters (spine), table of contents and cover of an EPUB.
pub const LOCKED: &str = "This book has a lock on it (DRM). Only the app of the shop it's from can open it";
/// What's in a book. Asked for again with each chapter you open, so the last few are remembered.
pub fn epub_info(path: &Path) -> Result<Value> {
    type Kept = (PathBuf, std::time::SystemTime, u64, Value);
    static LAST: parking_lot::Mutex<Vec<Kept>> = parking_lot::Mutex::new(vec![]);
    let m = std::fs::metadata(path)?;
    let when = m.modified().unwrap_or(std::time::UNIX_EPOCH);
    if let Some(k) = LAST.lock().iter().find(|k| k.0 == path && k.1 == when && k.2 == m.len()) { return Ok(k.3.clone()); }
    let v = epub_read(path)?;
    let mut l = LAST.lock();
    l.retain(|k| k.0 != path);
    l.push((path.to_path_buf(), when, m.len(), v.clone()));
    if l.len() > 4 { l.remove(0); }
    Ok(v)
}
fn epub_read(path: &Path) -> Result<Value> {
    let container = readable(text_of(&zip_read(path, "META-INF/container.xml")?));
    let cdoc = parse_xml(&container).context("This book is damaged (its container can't be read)")?;
    let opf_path = cdoc.descendants().find(|n| n.has_tag_name("rootfile")).and_then(|n| n.attribute("full-path"))
        .ok_or_else(|| anyhow!("This book is damaged (it doesn't say where its pages are)"))?.to_string();
    let opf = readable(text_of(&zip_read(path, &opf_path)?));
    let doc = parse_xml(&opf).context("This book is damaged (its list of pages can't be read)")?;
    let base = dir_of(&opf_path);
    let meta = |tag: &str| doc.descendants().find(|n| n.tag_name().name() == tag && n.tag_name().namespace().is_some_and(|ns| ns.contains("purl.org/dc"))).map(xml_text).unwrap_or_default();
    let title = meta("title");
    let author = meta("creator");
    let mut manifest = std::collections::HashMap::new();
    let mut cover = None;
    let mut nav = None;
    let cover_id = doc.descendants().find(|n| n.has_tag_name("meta") && n.attribute("name") == Some("cover")).and_then(|n| n.attribute("content")).map(String::from);
    for it in doc.descendants().filter(|n| n.tag_name().name() == "item") {
        let (Some(id), Some(href)) = (it.attribute("id"), it.attribute("href")) else { continue };
        let full = join_href(&base, href);
        let props = it.attribute("properties").unwrap_or("");
        if props.split_whitespace().any(|p| p == "cover-image") || cover_id.as_deref() == Some(id) { cover = Some(full.clone()); }
        if props.split_whitespace().any(|p| p == "nav") { nav = Some(full.clone()); }
        manifest.insert(id.to_string(), (full, it.attribute("media-type").unwrap_or("").to_string()));
    }
    let spine_node = doc.descendants().find(|n| n.tag_name().name() == "spine");
    let ncx = spine_node.and_then(|s| s.attribute("toc")).and_then(|id| manifest.get(id)).map(|x| x.0.clone());
    let spine: Vec<String> = spine_node.map(|s| s.children().filter(|n| n.tag_name().name() == "itemref")
        .filter(|n| n.attribute("linear") != Some("no"))
        .filter_map(|n| n.attribute("idref").and_then(|id| manifest.get(id)).map(|x| x.0.clone())).collect()).unwrap_or_default();
    if spine.is_empty() { bail!("This EPUB has no chapters"); }
    // Bought in a shop that locks its books: the pages are scrambled, and only the shop's own app has the key. (Letters that
    // are hidden, for a publisher's own typeface, are no lock.)
    if let Ok(b) = zip_read(path, "META-INF/encryption.xml") {
        let e = text_of(&b);
        if spine.iter().any(|f| e.contains(&format!("\"{f}\"")) || e.contains(&format!("\"{}\"", f.replace(' ', "%20")))) { bail!("{LOCKED}"); }
    }

    // Table of contents: EPUB 3 nav document, else the older NCX.
    // (title, file, the mark in it, how deep)
    let mut toc: Vec<(String, String, String, usize)> = vec![];
    let mark = |h: &str| h.split_once('#').map(|x| percent_decode(x.1)).unwrap_or_default();
    if let Some(nav_path) = &nav {
        if let Ok(b) = zip_read(path, nav_path) {
            let s = readable(text_of(&b));
            if let Ok(d) = parse_xml(&s) {
                let navs: Vec<_> = d.descendants().filter(|n| n.tag_name().name() == "nav").collect();
                let toc_nav = navs.iter().find(|n| n.attributes().any(|a| a.name() == "type" && a.value() == "toc")).or(navs.first());
                if let Some(tn) = toc_nav {
                    for a in tn.descendants().filter(|n| n.tag_name().name() == "a") {
                        if let Some(h) = a.attribute("href") { toc.push((xml_text(a), join_href(&dir_of(nav_path), h), mark(h), a.ancestors().filter(|n| n.tag_name().name() == "ol").count().saturating_sub(1))); }
                    }
                }
            }
        }
    }
    if toc.is_empty() {
        if let Some(ncx_path) = &ncx {
            if let Ok(b) = zip_read(path, ncx_path) {
                let s = readable(text_of(&b));
                if let Ok(d) = parse_xml(&s) {
                    for np in d.descendants().filter(|n| n.tag_name().name() == "navPoint") {
                        let label = np.children().find(|n| n.tag_name().name() == "navLabel").map(xml_text).unwrap_or_default();
                        let src = np.children().find(|n| n.tag_name().name() == "content").and_then(|n| n.attribute("src"));
                        if let Some(src) = src { toc.push((label, join_href(&dir_of(ncx_path), src), mark(src), np.ancestors().filter(|n| n.tag_name().name() == "navPoint").count().saturating_sub(1))); }
                    }
                }
            }
        }
    }
    let known: std::collections::HashSet<&String> = spine.iter().collect();
    let toc: Vec<(String, String, String, usize)> = toc.into_iter().filter(|t| !t.0.is_empty() && known.contains(&t.1)).collect();
    // (looked up once: opening the book for each of its fifteen hundred chapters took half a minute)
    let size: std::collections::HashMap<String, u64> = {
        let mut z = open_zip(path)?;
        (0..z.len()).filter_map(|i| { let f = z.by_index_raw(i).ok()?; Some((f.name().to_lowercase(), f.size())) }).collect()
    };
    let size = |f: &str| size.get(&f.to_lowercase()).copied().unwrap_or(1).max(1);
    let (spine, toc) = in_parts(spine, toc, |f| {
        if size(f) < LONG as u64 { return None; }
        Some(blocks(&text_of(&zip_read(path, f).ok()?), &dir_of(f), ""))
    });
    // Fallback cover: the first image in the book.
    let cover = cover.or_else(|| manifest.values().find(|(p, mt)| mt.starts_with("image/") && p.to_lowercase().contains("cover")).map(|x| x.0.clone()));
    // How long each part is, so you can be told how far you are in the whole book.
    let mut parts: std::collections::HashMap<&str, u64> = Default::default();
    for f in &spine { *parts.entry(part_of(f).0).or_default() += 1; }
    let sizes: Vec<u64> = spine.iter().map(|f| { let f = part_of(f).0; (size(f) / parts[f]).max(1) }).collect();
    Ok(json!({ "type": "epub", "title": title, "author": author, "lang": meta("language"), "spine": spine, "sizes": sizes, "toc": toc, "cover": cover }))
}

/// A chapter as the reader shows it.
#[derive(Default)]
pub struct Chapter {
    /// What it is (p, h, quote, img, hr) and its text or address.
    pub blocks: Vec<(&'static str, String)>,
    pub title: String,
    /// Marks the contents point at, and the block they stand before.
    pub anchors: Vec<(String, usize)>,
    /// The slanted and bold words and the links of each block.
    pub runs: Vec<Vec<Run>>,
}
/// Part of a paragraph (bytes) that looks different: 'i' slanted, 'b' bold, 'a' a link, with where it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Run { pub from: usize, pub to: usize, pub kind: char, pub href: String }
/// While a paragraph is put together, a sign that no book uses stands where such a part begins and ends.
/// (a link has a number: which one it is)
const SIGNS: [char; 3] = ['i', 'b', 'a'];
fn sign(kind: char, on: bool) -> char { char::from_u32(0xF0000 + SIGNS.iter().position(|k| *k == kind).unwrap_or(0) as u32 + if on { 0 } else { 0x10 }).unwrap_or(' ') }
fn link_sign(n: usize) -> char { char::from_u32(0xF1000 + n.min(0xE000) as u32).unwrap_or(' ') }
fn is_sign(c: char) -> bool { ('\u{F0000}'..='\u{FFFFD}').contains(&c) }
/// Takes those signs out again and says where they were.
fn unsigned(t: &str, links: &[String]) -> (String, Vec<Run>) {
    if !t.contains(is_sign) { return (t.to_string(), vec![]); }
    let (mut out, mut runs, mut open) = (String::with_capacity(t.len()), vec![], vec![]);
    for c in t.chars() {
        if !is_sign(c) { if c == ' ' && (out.ends_with([' ', '\n']) || out.is_empty()) { continue; } out.push(c); continue; }
        let n = c as u32 - 0xF0000;
        if n >= 0x1000 { open.push(('a', out.len(), links.get(n as usize - 0x1000).cloned().unwrap_or_default())); continue; }
        let kind = SIGNS[(n as usize & 0xF).min(2)];
        if n < 0x10 { open.push((kind, out.len(), String::new())); continue; }
        if let Some(i) = open.iter().rposition(|o: &(char, usize, String)| o.0 == kind) { let (kind, from, href) = open.remove(i); runs.push(Run { from, to: out.len(), kind, href }); }
    }
    let keep = out.trim_end().len();
    out.truncate(keep);
    // (a space at the edge of a link isn't part of it)
    for r in &mut runs { r.to = r.to.min(keep); while r.from < r.to && out.as_bytes()[r.from] == b' ' { r.from += 1; } while r.to > r.from && out.as_bytes()[r.to - 1] == b' ' { r.to -= 1; } }
    runs.retain(|r| r.from < r.to && (r.kind != 'a' || !r.href.is_empty()));
    runs.sort_by_key(|r| (r.from, std::cmp::Reverse(r.to)));
    (out, runs)
}
/// The other way round: a paragraph as HTML.
fn styled_html(t: &str, runs: &[Run]) -> String {
    let mut at: Vec<(usize, bool, usize)> = runs.iter().enumerate().flat_map(|(i, r)| [(r.from, true, i), (r.to, false, i)]).collect();
    at.sort_by_key(|x| (x.0, x.1, if x.1 { x.2 as i64 } else { -(x.2 as i64) }));
    let (mut o, mut last) = (String::new(), 0);
    for (pos, on, i) in at {
        o += &esc(&t[last..pos]); last = pos;
        o += &match (runs[i].kind, on) { ('i', true) => "<i>".into(), ('i', false) => "</i>".into(), ('b', true) => "<b>".into(), ('b', false) => "</b>".into(), (_, true) => format!("<a href=\"{}\">", esc(&runs[i].href)), _ => "</a>".to_string() };
    }
    (o + &esc(&t[last..])).replace('\n', "<br>")
}
/// A chapter longer than this (in letters) is read in parts. Books from plain text are often one chapter of a whole book,
/// and a phone needs seconds to lay out all of that at once.
const LONG: usize = 120_000;
/// Where the parts of a long chapter begin: at a heading when there is one, else between two paragraphs.
fn cuts(c: &Chapter) -> Vec<usize> {
    let mut at = vec![0];
    if c.blocks.iter().map(|b| b.1.len()).sum::<usize>() < LONG { return at; }
    let mut n = 0;
    for (i, (k, t)) in c.blocks.iter().enumerate() {
        // (a heading right after a heading, "Chapter 1" and its name, stays with it)
        if n > 60_000 || *k == "h" && n > 6_000 && c.blocks[i - 1].0 != "h" { at.push(i); n = 0; }
        n += t.len();
    }
    at
}
/// "book.xhtml~part2" → "book.xhtml" and 2.
fn part_of(name: &str) -> (&str, Option<usize>) { match name.rsplit_once("~part").and_then(|(f, n)| Some((f, n.parse().ok()?))) { Some((f, n)) => (f, Some(n)), None => (name, None) } }
/// The files of a book, the long ones in parts, and its contents pointing at the right part. A book without contents gets
/// its headings.
fn in_parts(spine: Vec<String>, toc: Vec<(String, String, String, usize)>, long: impl Fn(&str) -> Option<Chapter>) -> (Vec<String>, Vec<Value>) {
    let mut out = vec![];
    let mut first: std::collections::HashMap<String, (usize, Option<(Vec<usize>, Chapter)>)> = Default::default();
    let mut heads: Vec<Value> = vec![];
    for f in spine {
        let from = out.len();
        let c = long(&f).map(|c| (cuts(&c), c));
        if let Some((at, c)) = &c {
            for (i, (k, t)) in c.blocks.iter().enumerate() { if *k == "h" { if let Some(m) = c.anchors.iter().find(|a| a.1 == i).map(|a| a.0.clone()).or((at.len() > 1).then(|| format!("~h{i}"))) { heads.push(json!({ "title": t.replace('\n', " "), "index": from + at.partition_point(|x| *x <= i) - 1, "mark": m, "deep": 0 })); } } }
            if at.len() > 1 { out.extend((0..at.len()).map(|n| format!("{f}~part{}", n + 1))); } else { out.push(f.clone()); }
        } else { out.push(f.clone()); }
        first.entry(f).or_insert((from, c));
    }
    let toc: Vec<Value> = toc.into_iter().filter_map(|(t, f, m, deep)| {
        let (from, c) = first.get(&f)?;
        let on = c.as_ref().filter(|c| c.0.len() > 1).and_then(|(at, c)| { let b = c.anchors.iter().find(|a| a.0 == m)?.1; Some(at.partition_point(|x| *x <= b).saturating_sub(1)) }).unwrap_or(0);
        Some(json!({ "title": t, "index": from + on, "mark": m, "deep": deep.min(3) }))
    }).collect();
    let toc = if toc.len() < 2 && heads.len() > 2 { heads } else { toc };
    (out, toc)
}
/// One part of a long chapter, as a page of its own.
fn part_html(c: &Chapter, dir: &str, n: usize) -> String {
    let at = cuts(c);
    let (from, to) = (at.get(n.wrapping_sub(1)).copied().unwrap_or(c.blocks.len()), at.get(n).copied().unwrap_or(c.blocks.len()));
    let up = "../".repeat(dir.split('/').filter(|x| !x.is_empty()).count());
    let mut o = format!("<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title></head><body>", esc(&c.title));
    for (i, (k, t)) in c.blocks.iter().enumerate().take(to).skip(from) {
        for a in c.anchors.iter().filter(|a| a.1 == i) { o += &format!("<a id=\"{}\"></a>", esc(&a.0)); }
        let words = styled_html(t, c.runs.get(i).map(Vec::as_slice).unwrap_or_default());
        o += &match *k { "h" => format!("<h2 id=\"~h{i}\">{words}</h2>"), "quote" => format!("<blockquote>{words}</blockquote>"), "hr" => "<hr>".into(), "img" => format!("<img src=\"{}{}\">", if t.starts_with("http") { "" } else { &up }, esc(t)), _ => format!("<p>{words}</p>") };
        o.push('\n');
    }
    o + "</body></html>"
}
/// What's in a book or text to read: its chapters, and its contents.
pub fn book_info(path: &Path, title: &str) -> Result<Value> {
    if kind_of(path) == "epub" { return epub_info(path); }
    let (spine, toc) = in_parts(vec!["chapter".into()], vec![], |f| Some(blocks(&chapter(path, title, f).ok()?.1, "", "")));
    Ok(json!({ "type": "html", "spine": spine, "toc": toc }))
}
/// A chapter (or a picture, a style) out of a book: what kind of file it is, and its text.
pub fn chapter(path: &Path, title: &str, name: &str) -> Result<(&'static str, String)> {
    const PAGE: &str = "text/html; charset=utf-8";
    let (f, part) = part_of(name);
    let whole = match kind_of(path) {
        "epub" => (mime_of(f), { let t = text_of(&zip_read(path, f)?); if mime_of(f).contains("html") { with_look(path, f, t) } else { t } }),
        "text" => (PAGE, text_to_html(title, &text_of(&std::fs::read(path)?))),
        "html" => (PAGE, text_of(&std::fs::read(path)?)),
        _ => bail!("Not a book"),
    };
    let dir = if kind_of(path) == "epub" { dir_of(f) } else { String::new() };
    Ok(match part { Some(n) => (PAGE, part_html(&blocks(&whole.1, &dir, ""), &dir, n)), None => whole })
}

/// Many books say which words are slanted or bold in a style sheet ("calibre5"), not on the page. Which classes those are goes in
/// the page's head.
fn with_look(path: &Path, f: &str, html: String) -> String {
    let mut css = String::new();
    for m in crate::re!(r#"(?is)<link\b[^>]*>"#).find_iter(&html).take(6) {
        let Some(h) = crate::re!(r#"(?i)\bhref\s*=\s*["']([^"']+\.css)["']"#).captures(m.as_str()) else { continue };
        if let Ok(b) = zip_read(path, &join_href(&dir_of(f), &h[1])) { css += &text_of(&b); }
    }
    for m in crate::re!(r"(?is)<style\b[^>]*>(.*?)</style>").captures_iter(&html).take(4) { css += &m[1]; }
    let (slanted, bold) = classes(&css);
    if slanted.is_empty() && bold.is_empty() { return html; }
    let head = format!("<meta name=\"lumen-slanted\" content=\"{}\"/><meta name=\"lumen-bold\" content=\"{}\"/>", slanted.join(" "), bold.join(" "));
    match crate::re!(r"(?i)<head\b[^>]*>").find(&html) { Some(m) => format!("{}{head}{}", &html[..m.end()], &html[m.end()..]), None => html }
}
/// The classes a style sheet makes slanted, and bold.
fn classes(css: &str) -> (Vec<String>, Vec<String>) {
    let css = crate::re!(r"(?s)/\*.*?\*/").replace_all(css, "");
    let (mut slanted, mut bold) = (vec![], vec![]);
    for r in crate::re!(r"([^{}]+)\{([^{}]*)\}").captures_iter(&css) {
        let (i, b) = (crate::re!(r"(?i)font-style\s*:\s*(italic|oblique)").is_match(&r[2]), crate::re!(r"(?i)font-weight\s*:\s*(bold|[6-9]00)").is_match(&r[2]));
        if !i && !b { continue; }
        for one in r[1].split(',') {
            let Some(c) = crate::re!(r"\.([A-Za-z_][\w-]*)\s*$").captures(one) else { continue };
            if i { slanted.push(c[1].to_string()); }
            if b { bold.push(c[1].to_string()); }
        }
    }
    (slanted, bold)
}

/// Where a link in a book goes: the chapter (as `book_info` numbers the files, with the part of a long one), and the words that
/// stand there, for a footnote.
pub fn place(path: &Path, title: &str, spine: &[String], from: &str, href: &str) -> Option<(usize, String, String)> {
    let (file, mark) = match href.split_once('#') { Some((f, m)) => (f, m), None => (href, "") };
    let here = part_of(from).0;
    let file = if file.is_empty() { here.to_string() } else { join_href(&dir_of(here), file) };
    let mark = percent_decode(mark);
    let first = spine.iter().position(|s| part_of(s).0 == file)?;
    let whole = blocks(&chapter(path, title, &file).ok()?.1, "", "");
    let at = if mark.is_empty() { 0 } else { whole.anchors.iter().find(|a| a.0 == mark)?.1 };
    let cut = cuts(&whole);
    let n = if cut.len() > 1 { cut.partition_point(|x| *x <= at).saturating_sub(1) } else { 0 };
    // The note: up to the next one, or a page's worth.
    let mut words = String::new();
    for (i, (k, t)) in whole.blocks.iter().enumerate().skip(at).take(6) {
        if i > at && (*k == "h" || words.chars().filter(|c| c.is_alphabetic()).count() > 3 && whole.anchors.iter().any(|a| a.1 == i)) || matches!(*k, "img" | "hr") { break; }
        if !words.is_empty() { words.push('\n'); }
        words += t;
        if words.len() > 1200 { break; }
    }
    Some((first + n, mark, words))
}

/// Turns a chapter's HTML into paragraphs, headings, quotes, pictures and breaks.
pub fn blocks(html: &str, dir: &str, base: &str) -> Chapter {
    use scraper::{ElementRef, Html, Node, Selector};
    let doc = Html::parse_document(html);
    let mut out: Vec<(&'static str, String)> = vec![];
    let title = Selector::parse("title").ok().and_then(|s| doc.select(&s).next()).map(|t| t.text().collect::<String>().trim().to_string()).unwrap_or_default();
    let body = Selector::parse("body").ok().and_then(|s| doc.select(&s).next());
    let root = match body { Some(b) => b, None => doc.root_element() };

    fn resolve(dir: &str, base: &str, src: &str) -> String {
        if src.starts_with("http") || src.starts_with("/api/") { return src.to_string(); }
        // dir is ".../f/OEBPS/Text"; src like "../Images/a.jpg"
        // (a book whose pages aren't in a folder: its pictures were looked for in the wrong place)
        let rel = dir.strip_prefix(base).unwrap_or(if dir == base.trim_end_matches('/') { "" } else { dir });
        let mut parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
        for seg in src.split('/') {
            match seg { ".." => { parts.pop(); } "." | "" => {} s => parts.push(s) }
        }
        format!("{base}{}", parts.join("/"))
    }
    /// Small numbers above or below the line; anything else as it is.
    fn small(name: &str, t: &str) -> String {
        let of = if name == "sup" { "⁰¹²³⁴⁵⁶⁷⁸⁹" } else { "₀₁₂₃₄₅₆₇₈₉" };
        let s: Option<String> = t.trim().chars().map(|c| if is_sign(c) { Some(c) } else { of.chars().nth(c.to_digit(10)? as usize) }).collect();
        s.filter(|s| (1..4).contains(&s.chars().filter(|c| !is_sign(*c)).count())).unwrap_or_else(|| t.to_string())
    }
    /// Which words are slanted or bold: by their tag, or by a class the book's style sheet says that of (`chapter` puts those
    /// in the page's head).
    struct Look { slanted: Vec<String>, bold: Vec<String>, links: Vec<String> }
    impl Look {
        fn of(&self, e: &scraper::node::Element) -> (bool, bool) {
            let (n, style) = (e.name(), e.attr("style").unwrap_or(""));
            let has = |l: &[String]| !l.is_empty() && e.classes().any(|c| l.iter().any(|x| x == c));
            (matches!(n, "i" | "em" | "cite" | "dfn" | "var") || has(&self.slanted) || style.contains("italic"), matches!(n, "b" | "strong") || has(&self.bold) || style.contains("bold"))
        }
    }
    /// An element's words, with signs around them when they look different or are a link.
    fn inline(e: ElementRef, buf: &mut String, look: &mut Look) {
        let el = e.value();
        let (i, b) = look.of(el);
        let link = (el.name() == "a").then(|| el.attr("href")).flatten().filter(|h| !h.trim().is_empty()).map(String::from);
        let mut on = vec![];
        if let Some(h) = link { buf.push(link_sign(look.links.len())); look.links.push(h); on.push('a'); }
        if i { on.push('i'); buf.push(sign('i', true)); }
        if b { on.push('b'); buf.push(sign('b', true)); }
        inline_text(e, buf, look);
        for k in on.iter().rev() { buf.push(sign(*k, false)); }
    }
    fn inline_text(e: ElementRef, buf: &mut String, look: &mut Look) {
        for c in e.children() {
            match c.value() {
                Node::Text(t) => buf.push_str(&t.replace(['\n', '\r', '\t'], " ")),
                Node::Element(el) => {
                    let name = el.name();
                    if name == "br" { buf.push('\n'); continue; }
                    if matches!(name, "script" | "style") { continue; }
                    let Some(ce) = ElementRef::wrap(c) else { continue };
                    // x² and H₂O
                    // (how a Japanese word is said, in small letters above it: after it, in brackets)
                    if name == "rp" { continue; }
                    if name == "rt" { let mut t = String::new(); inline_text(ce, &mut t, look); if !t.trim().is_empty() { buf.push_str(&format!("（{}）", t.trim())); } continue; }
                    if matches!(name, "sup" | "sub") { let mut t = String::new(); inline_text(ce, &mut t, look); buf.push_str(&small(name, &t)); continue; }
                    inline(ce, buf, look);
                }
                _ => {}
            }
        }
    }
    fn push_text(out: &mut Vec<(&'static str, String)>, kind: &'static str, t: String) {
        let t = t.split('\n').map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n").trim().to_string();
        if !t.is_empty() { if t.chars().all(|c| is_sign(c) || c.is_whitespace()) { return; } out.push((kind, t)); }
    }
    fn note(e: &scraper::node::Element, at: usize, marks: &mut Vec<(String, usize)>) { if let Some(id) = e.attr("id").or(e.attr("name")) { marks.push((id.to_string(), at)); } }
    fn notes(e: ElementRef, at: usize, marks: &mut Vec<(String, usize)>) { for d in e.descendants() { if let Node::Element(x) = d.value() { note(x, at, marks); } } }
    fn walk(e: ElementRef, out: &mut Vec<(&'static str, String)>, marks: &mut Vec<(String, usize)>, dir: &str, base: &str, look: &mut Look) {
        let block = |n: &str| matches!(n, "p" | "div" | "section" | "article" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "ul" | "ol" | "li" | "table" | "tr" | "figure" | "figcaption" | "thead" | "tbody" | "tfoot" | "td" | "th" | "caption" | "pre" | "hr" | "img" | "image" | "svg" | "body" | "main" | "header" | "footer" | "aside" | "nav" | "dl" | "dt" | "dd");
        // (the whole paragraph, by its own class or that of what it's in)
        let all = std::iter::once(e).chain(e.ancestors().filter_map(ElementRef::wrap)).map(|x| look.of(x.value())).fold((false, false), |a, b| (a.0 || b.0, a.1 || b.1));
        let whole = |t: String| { let t = if all.0 { format!("{}{t}{}", sign('i', true), sign('i', false)) } else { t }; if all.1 { format!("{}{t}{}", sign('b', true), sign('b', false)) } else { t } };
        let mut buf = String::new();
        for c in e.children() {
            match c.value() {
                Node::Text(t) => buf.push_str(&t.replace(['\n', '\r', '\t'], " ")),
                Node::Element(el) => {
                    let name = el.name();
                    let Some(ce) = ElementRef::wrap(c) else { continue };
                    if matches!(name, "script" | "style" | "head") { continue; }
                    if name == "br" { buf.push('\n'); continue; }
                    if !block(name) {
                        notes(ce, out.len(), marks);
                        if name == "rp" { continue; }
                        if name == "rt" { let mut t = String::new(); inline_text(ce, &mut t, look); if !t.trim().is_empty() { buf.push_str(&format!("（{}）", t.trim())); } continue; }
                        if matches!(name, "sup" | "sub") { let mut t = String::new(); inline_text(ce, &mut t, look); buf.push_str(&small(name, &t)); continue; }
                        // an inline element that holds pictures still shows them
                        if ce.select(&scraper::Selector::parse("img").unwrap()).next().is_some() { push_text(out, "p", whole(std::mem::take(&mut buf))); walk(ce, out, marks, dir, base, look); } else { inline(ce, &mut buf, look); }
                        continue;
                    }
                    push_text(out, "p", whole(std::mem::take(&mut buf)));
                    if matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "li" | "pre") { notes(ce, out.len(), marks); } else { note(el, out.len(), marks); }
                    match name {
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => { let mut t = String::new(); inline_text(ce, &mut t, look); push_text(out, "h", t); }
                        "blockquote" => { let mut t = String::new(); inline_text(ce, &mut t, look); push_text(out, "quote", t); }
                        "hr" => out.push(("hr", String::new())),
                        "img" => { if let Some(src) = el.attr("src") { out.push(("img", resolve(dir, base, src))); } }
                        "image" => { if let Some(src) = el.attr("xlink:href").or(el.attr("href")) { out.push(("img", resolve(dir, base, src))); } }
                        // (a list in a list, or paragraphs in it: each on a line of its own)
                        "li" => {
                            let sign = if e.value().name() == "ol" { let n = ce.prev_siblings().filter(|x| matches!(x.value(), Node::Element(y) if y.name() == "li")).count() + 1 + e.value().attr("start").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1); format!("{n}.") } else { "•".into() };
                            let from = out.len();
                            walk(ce, out, marks, dir, base, look);
                            match out.get_mut(from) { Some(f) if f.0 == "p" => f.1 = format!("{sign} {}", f.1), _ => {} }
                        }
                        // A row of a table: its cells beside each other, as far as that goes on a phone.
                        "tr" => {
                            let cells: Vec<String> = ce.children().filter_map(ElementRef::wrap).map(|c| { let mut t = String::new(); inline_text(c, &mut t, look); t.split_whitespace().collect::<Vec<_>>().join(" ") }).filter(|t| !t.is_empty()).collect();
                            if ce.select(&Selector::parse("img, table, p + p").unwrap()).next().is_some() { walk(ce, out, marks, dir, base, look); } else { notes(ce, out.len(), marks); push_text(out, "p", cells.join("  ·  ")); }
                        }
                        "pre" => { let t: String = ce.text().collect(); if !t.trim().is_empty() { out.push(("p", t)); } }
                        _ => walk(ce, out, marks, dir, base, look),
                    }
                }
                _ => {}
            }
        }
        push_text(out, "p", whole(buf));
    }
    let mut marks = vec![];
    let head = |n: &str| Selector::parse(&format!("meta[name={n}]")).ok().and_then(|x| doc.select(&x).next()).and_then(|m| m.value().attr("content")).map(|c| c.split_whitespace().map(String::from).collect()).unwrap_or_default();
    let mut look = Look { slanted: head("lumen-slanted"), bold: head("lumen-bold"), links: vec![] };
    walk(root, &mut out, &mut marks, dir, base, &mut look);
    let (blocks, runs) = out.into_iter().map(|(k, t)| { let (t, r) = if k == "img" { (t, vec![]) } else { unsigned(&t, &look.links) }; ((k, t), r) }).unzip();
    Chapter { blocks, title, anchors: marks, runs }
}

// ---------------- images (CBZ / folders) ----------------

/// Where RAR / 7z comics are turned into CBZ copies (set once at start-up).
pub static CONVERTED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// RAR (.cbr) and 7z (.cb7) comics: read once into a CBZ copy kept in Lumen's data folder,
/// then read like any CBZ. Kindle books the same way, into an EPUB copy. Your own file is never changed.
pub fn as_zip(path: &Path) -> Result<PathBuf> {
    let e = ext_of(path);
    let kindle = crate::kindle::EXT.contains(&e.as_str());
    let kind = if COMIC_EXT.contains(&e.as_str()) { packed(path).unwrap_or("zip") } else { "zip" };
    if !kindle && kind == "zip" { return Ok(path.to_path_buf()); }
    let meta = std::fs::metadata(path).with_context(|| format!("Can't open {}", path.display()))?;
    let stamp = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    use sha2::Digest;
    let key = crate::auth::hex(&sha2::Sha256::digest(format!("{}|{}|{stamp}", path.display(), meta.len()).as_bytes()))[..24].to_string();
    let dir = CONVERTED.get().cloned().unwrap_or_else(std::env::temp_dir);
    let out = dir.join(format!("{key}.{}", if kindle { "epub" } else { "cbz" }));
    if out.exists() { return Ok(out); }
    static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _g = LOCK.lock();
    if out.exists() { return Ok(out); }
    std::fs::create_dir_all(&dir)?;
    if kindle { let part = out.with_extension("part"); crate::kindle::to_epub(path, &part)?; std::fs::rename(&part, &out)?; return Ok(out); }
    let part = out.with_extension("part");
    let r = repack(path, kind, &part);
    if r.is_err() { let _ = std::fs::remove_file(&part); }
    r?;
    std::fs::rename(&part, &out)?;
    Ok(out)
}

/// The pictures of a RAR, 7z or tar comic, one after the other into a zip. (Never all of them at once: a volume of half a
/// gigabyte is more than a phone lets an app have.)
fn repack(path: &Path, kind: &str, to: &Path) -> Result<()> {
    let mut z = zip::ZipWriter::new(std::fs::File::create(to)?);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut n = 0;
    let wanted = |name: &str| is_image(name) || name.to_lowercase().ends_with("comicinfo.xml");
    let mut put = |name: &str, b: &[u8]| -> Result<()> {
        // (the same name twice can't be in one zip)
        if z.start_file(name, opts).is_ok() { z.write_all(b)?; if is_image(name) { n += 1; } }
        Ok(())
    };
    match kind {
        "rar" => {
            let mut a = unrar::Archive::new(path).open_for_processing().map_err(|x| if x.to_string().to_lowercase().contains("password") { anyhow!("This comic is locked with a password") } else { anyhow!("This RAR comic can't be read: {x}") })?;
            while let Some(h) = a.read_header().map_err(|x| anyhow!("This RAR comic is damaged: {x}"))? {
                let name = h.entry().filename.to_string_lossy().replace('\\', "/");
                if h.entry().is_file() && h.entry().is_encrypted() { bail!("This comic is locked with a password"); }
                a = if h.entry().is_file() && wanted(&name) {
                    let (data, rest) = h.read().map_err(|x| anyhow!("This RAR comic is damaged: {x}"))?;
                    put(&name, &data)?;
                    rest
                } else { h.skip().map_err(|x| anyhow!("This RAR comic is damaged: {x}"))? };
            }
        }
        "7z" => {
            let locked = |x: &dyn std::fmt::Display| { let t = x.to_string(); if t.to_lowercase().contains("password") { anyhow!("This comic is locked with a password") } else { anyhow!("This 7z comic can't be read: {t}") } };
            let mut r = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty()).map_err(|x| locked(&x))?;
            let mut wrong = None;
            r.for_each_entries(|en, rd| {
                let name = en.name().replace('\\', "/");
                if !en.is_directory() && wanted(&name) {
                    let mut b = vec![];
                    std::io::Read::read_to_end(&mut std::io::Read::take(rd, ONE_FILE), &mut b)?;
                    if let Err(e) = put(&name, &b) { wrong = Some(e); return Ok(false); }
                }
                Ok(true)
            }).map_err(|x| locked(&x))?;
            if let Some(e) = wrong { return Err(e); }
        }
        _ => {
            use std::io::{Seek, SeekFrom};
            let mut f = std::io::BufReader::new(std::fs::File::open(path)?);
            let text = |b: &[u8]| String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(b)).trim().to_string();
            let (mut head, mut long) = ([0u8; 512], None::<String>);
            while f.read_exact(&mut head).is_ok() && head[0] != 0 {
                let size = u64::from_str_radix(&text(&head[124..136]), 8).map_err(|_| anyhow!("This comic is damaged"))?;
                let name = long.take().unwrap_or_else(|| { let (n, p) = (text(&head[..100]), text(&head[345..500])); if p.is_empty() { n } else { format!("{p}/{n}") } }).replace('\\', "/");
                let after = (512 - size % 512) % 512;
                match head[156] {
                    // (a name that's too long for the header comes before the file itself)
                    b'L' | b'x' if size < 1 << 16 => {
                        let mut b = vec![0; size as usize];
                        f.read_exact(&mut b)?;
                        long = if head[156] == b'L' { Some(text(&b)) } else { String::from_utf8_lossy(&b).lines().find_map(|l| l.split_once(" path=").map(|x| x.1.to_string())) };
                    }
                    0 | b'0' if wanted(&name) && size < 1 << 29 => { let mut b = vec![0; size as usize]; f.read_exact(&mut b).map_err(|_| anyhow!("This comic is damaged"))?; put(&name, &b)?; }
                    _ => { f.seek(SeekFrom::Current(size as i64))?; }
                }
                f.seek(SeekFrom::Current(after as i64))?;
            }
        }
    }
    if n == 0 { bail!("There are no pictures in this file"); }
    z.finish()?;
    Ok(())
}

pub fn image_list(path: &Path) -> Result<Vec<String>> {
    if let Some(p) = PDF.get().filter(|_| is_pdf(path)) { return Ok((0..(p.count)(path)?).map(|n| format!("{n}.jpg")).collect()); }
    let conv = as_zip(path)?;
    let path = conv.as_path();
    let mut names: Vec<String> = if path.is_dir() {
        let mut v = vec![];
        for e in std::fs::read_dir(path)?.flatten() {
            let p = e.path();
            if p.is_dir() {
                // one level of sub-folders (some chapters come split in parts)
                for e2 in std::fs::read_dir(&p).into_iter().flatten().flatten() {
                    let n = format!("{}/{}", e.file_name().to_string_lossy(), e2.file_name().to_string_lossy());
                    if is_image(&n) { v.push(n); }
                }
            } else {
                let n = e.file_name().to_string_lossy().to_string();
                if is_image(&n) { v.push(n); }
            }
        }
        v
    } else {
        let z = open_zip(path)?;
        z.file_names().filter(|n| is_image(n) && !n.starts_with("__MACOSX")).map(String::from).collect()
    };
    names.sort_by(|a, b| natural_cmp(a, b));
    Ok(names)
}

pub fn read_page(path: &Path, name: &str) -> Result<Vec<u8>> { read_page_wide(path, name, PDF_WIDE) }
/// `wide`: how many dots a PDF's page gets across (other pictures are what they are).
pub fn read_page_wide(path: &Path, name: &str, wide: u32) -> Result<Vec<u8>> {
    if name.split(['/', '\\']).any(|s| s == "..") { bail!("bad page"); }
    if let Some(p) = PDF.get().filter(|_| is_pdf(path)) { return (p.page)(path, name.trim_end_matches(".jpg").parse()?, wide); }
    if path.is_dir() { Ok(std::fs::read(path.join(name))?) } else { zip_read(&as_zip(path)?, name) }
}

/// What kind of picture these bytes are (jpeg, png, webp).
pub fn image_kind(b: &[u8]) -> Option<&'static str> { if b.starts_with(&[0xff, 0xd8, 0xff]) { Some("jpeg") } else if b.starts_with(b"\x89PNG") { Some("png") } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") { Some("webp") } else { None } }
pub fn mime_of(name: &str) -> &'static str {
    match ext_of(Path::new(name)).as_str() {
        "xhtml" | "xht" => "application/xhtml+xml",
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

// ---------------- text ----------------

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Plain text → a simple page of paragraphs.
pub fn text_to_html(title: &str, text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    // (lines cut off at 70 letters, the way typewriters and Project Gutenberg do it, run on; a poem's lines don't)
    let cut = { let l: Vec<usize> = text.lines().map(|l| l.trim_end().chars().count()).filter(|n| *n > 0).collect(); let long = l.iter().filter(|n| (55..=85).contains(*n)).count(); l.len() > 20 && long * 10 > l.len() * 6 };
    let head = |p: &str| p.chars().count() < 70 && !p.contains('\n') && crate::re!(r"(?i)^(chapter|part|book|hoofdstuk|deel|chapitre|kapitel|cap[ií]tulo)\s+([0-9]+|[ivxlc]+)\b|^(prologue|epilogue|proloog|epiloog)$").is_match(p);
    let paras: Vec<String> = text.split("\n\n").map(|p| p.trim_matches('\n').trim_end()).filter(|p| !p.trim().is_empty()).enumerate()
        .map(|(i, p)| if head(p.trim()) { format!("<h2 id=\"h{i}\">{}</h2>", esc(p.trim())) } else if cut && p.lines().all(|l| l.chars().count() <= 90) && !p.starts_with("  ") { format!("<p>{}</p>", esc(&p.lines().map(str::trim).collect::<Vec<_>>().join(" "))) } else { format!("<p>{}</p>", esc(p.trim()).replace('\n', "<br>")) }).collect();
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title></head><body>{}</body></html>", esc(title), paras.join("\n"))
}

/// A saved web-novel chapter, as a complete page. `body` is the XHTML that `webnovel::chapter` makes.
pub fn chapter_html(title: &str, body: &str) -> String {
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"generator\" content=\"Lumen\"><title>{t}</title></head><body><h2>{t}</h2>\n{body}\n</body></html>", t = esc(title))
}
/// Where the drawings of a saved chapter are ("pictures/1.jpg" in its text).
pub fn pictures_of(chapter: &Path) -> PathBuf { chapter.with_extension("pictures") }

/// The name and the text of a saved chapter (for building an EPUB).
pub fn chapter_body(html: &str) -> (String, String) {
    if html.contains("content=\"Lumen\"") {
        if let Some((t, b)) = html.split_once("<body><h2>").and_then(|x| x.1.split_once("</h2>")) {
            return (percent_free(t), b.rsplit_once("</body>").map_or(b, |x| x.0).trim().to_string());
        }
    }
    let (t, p) = chapter_paras(html);
    (t, p.iter().map(|p| format!("<p>{}</p>\n", esc(p))).collect())
}
fn percent_free(t: &str) -> String { t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&") }

/// Paragraph texts back out of a chapter we saved (for building an EPUB).
pub fn chapter_paras(html: &str) -> (String, Vec<String>) {
    let doc = scraper::Html::parse_document(html);
    let h = scraper::Selector::parse("h2, h1, title").unwrap();
    let p = scraper::Selector::parse("p").unwrap();
    let title = doc.select(&h).next().map(|e| e.text().collect::<String>()).unwrap_or_default();
    (title.trim().to_string(), doc.select(&p).map(|e| e.text().collect::<String>()).collect())
}

// ---------------- export ----------------

/// Pack images (a folder or a chapter) into a CBZ.
pub fn write_cbz(sources: &[(PathBuf, String)], dest: &Path) -> Result<usize> {
    let f = std::fs::File::create(dest)?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut n = 0;
    for (i, (src, name)) in sources.iter().enumerate() {
        let data = read_page(src, name)?;
        let ext = ext_of(Path::new(name));
        z.start_file(format!("{:05}.{ext}", i + 1), opts)?;
        z.write_all(&data)?;
        n += 1;
    }
    z.finish()?;
    Ok(n)
}

/// Width and height of a JPEG.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 { return None; }
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF { i += 1; continue; }
        let m = b[i + 1];
        if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return Some((w, h));
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        i += 2 + len;
    }
    None
}

/// A PDF with one picture per page. Pictures must be JPEGs (convert others first).
pub fn write_pdf(jpegs: &[Vec<u8>], dest: &Path) -> Result<usize> {
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets: Vec<usize> = vec![];
    let n = jpegs.len();
    // objects: 1 catalog, 2 pages, then per page: page, image, contents
    let page_obj = |k: usize| 3 + k * 3;
    let obj = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut out, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..n).map(|k| format!("{} 0 R", page_obj(k))).collect();
    obj(&mut out, &mut offsets, format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).as_bytes());
    for (k, img) in jpegs.iter().enumerate() {
        let (w, h) = jpeg_size(img).ok_or_else(|| anyhow!("Page {} isn't a readable JPEG", k + 1))?;
        let (pw, ph) = (w as f64 * 0.75, h as f64 * 0.75);
        obj(&mut out, &mut offsets, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im{k} {} 0 R >> >> /Contents {} 0 R >>", page_obj(k) + 1, page_obj(k) + 2).as_bytes());
        let mut body = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", img.len()).into_bytes();
        body.extend_from_slice(img);
        body.extend_from_slice(b"\nendstream");
        obj(&mut out, &mut offsets, &body);
        let content = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im{k} Do Q");
        obj(&mut out, &mut offsets, format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for o in &offsets { out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes()); }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes());
    std::fs::write(dest, out)?;
    Ok(n)
}

pub struct EpubChapter {
    pub title: String,
    /// XHTML: <p>…</p> and so on.
    pub body: String,
    /// The folder with its drawings, which it calls "pictures/…".
    pub pictures: Option<PathBuf>,
}

/// Build a simple, valid EPUB 3 from chapters of plain paragraphs (web novels).
pub fn write_epub(title: &str, author: &str, chapters: &[EpubChapter], cover: Option<(Vec<u8>, &str)>, dest: &Path) -> Result<()> {
    let f = std::fs::File::create(dest)?;
    let mut z = zip::ZipWriter::new(f);
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("mimetype", stored)?;
    z.write_all(b"application/epub+zip")?;
    z.start_file("META-INF/container.xml", deflated)?;
    z.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
    let mut manifest = String::new();
    let mut spine = String::new();
    let mut nav = String::new();
    for (i, ch) in chapters.iter().enumerate() {
        let name = format!("c{:05}.xhtml", i + 1);
        let mut body = ch.body.clone();
        let mut drawn = vec![];
        for f in ch.pictures.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|e| e.path()) {
            let Some(n) = f.file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| is_image(n) && body.contains(&format!("\"pictures/{n}\""))) else { continue };
            let to = format!("pictures/{}-{n}", i + 1);
            body = body.replace(&format!("\"pictures/{n}\""), &format!("\"{to}\""));
            manifest += &format!("<item id=\"p{i}-{}\" href=\"{to}\" media-type=\"{}\"/>", drawn.len(), mime_of(&n));
            drawn.push((to, f));
        }
        for (to, f) in drawn { z.start_file(format!("OEBPS/{to}"), stored)?; z.write_all(&std::fs::read(f)?)?; }
        // (one that couldn't be fetched would be a hole in the book)
        let body = crate::re!(r#"<img src="http[^>]*/>"#).replace_all(&body, "");
        z.start_file(format!("OEBPS/{name}"), deflated)?;
        z.write_all(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{t}</title><link rel=\"stylesheet\" href=\"style.css\"/></head><body><h2>{t}</h2>\n{body}</body></html>", t = esc(&ch.title)).as_bytes())?;
        manifest += &format!("<item id=\"c{i}\" href=\"{name}\" media-type=\"application/xhtml+xml\"/>");
        spine += &format!("<itemref idref=\"c{i}\"/>");
        nav += &format!("<li><a href=\"{name}\">{}</a></li>", esc(&ch.title));
    }
    z.start_file("OEBPS/style.css", deflated)?;
    z.write_all(b"body{font-family:serif;line-height:1.5;margin:0 5%}h2{text-align:center;margin:2em 0 1em}p{text-indent:1.2em;margin:0 0 .5em}img{max-width:100%}blockquote{margin:1em 1.5em}td{padding:0 .8em .3em 0}")?;
    z.start_file("OEBPS/nav.xhtml", deflated)?;
    z.write_all(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>{t}</title></head><body><nav epub:type=\"toc\"><h1>{t}</h1><ol>{nav}</ol></nav></body></html>", t = esc(title)).as_bytes())?;
    let mut cover_item = String::new();
    let mut cover_meta = String::new();
    if let Some((bytes, ext)) = cover {
        let mt = mime_of(&format!("x.{ext}"));
        z.start_file(format!("OEBPS/cover.{ext}"), stored)?;
        z.write_all(&bytes)?;
        cover_item = format!("<item id=\"cover\" href=\"cover.{ext}\" media-type=\"{mt}\" properties=\"cover-image\"/>");
        cover_meta = "<meta name=\"cover\" content=\"cover\"/>".into();
    }
    let uid = format!("lumen-{:x}", crate::db::now());
    let modified = right_now();
    z.start_file("OEBPS/content.opf", deflated)?;
    z.write_all(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"uid\">{uid}</dc:identifier><dc:title>{t}</dc:title><dc:creator>{a}</dc:creator><dc:language>en</dc:language><meta property=\"dcterms:modified\">{modified}</meta>{cover_meta}</metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>{cover_item}{manifest}</manifest><spine>{spine}</spine></package>",
        t = esc(title), a = esc(author)).as_bytes())?;
    z.finish()?;
    Ok(())
}

/// "2026-12-24T18:05:31Z".
fn right_now() -> String {
    let w = crate::clock::utc(crate::db::now());
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", w.year, w.month, w.day, w.hour, w.minute, w.second)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A web novel has thousands of chapters: its list has to come at once.
    #[test]
    fn a_book_with_two_thousand_chapters() {
        use std::io::Write;
        let p = std::env::temp_dir().join(format!("lumen-many-{}.epub", std::process::id()));
        let o = zip::write::SimpleFileOptions::default();
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        let mut put = |n: &str, t: String| { z.start_file(n, o).unwrap(); z.write_all(t.as_bytes()).unwrap(); };
        put("META-INF/container.xml", r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#.into());
        let n = 2000;
        let items: String = (0..n).map(|i| format!(r#"<item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>"#)).collect();
        let refs: String = (0..n).map(|i| format!(r#"<itemref idref="c{i}"/>"#)).collect();
        put("c.opf", format!(r#"<package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Many</dc:title></metadata><manifest>{items}<item id="ncx" href="t.ncx"/></manifest><spine toc="ncx">{refs}</spine></package>"#));
        put("t.ncx", format!("<ncx><navMap>{}</navMap></ncx>", (0..n).map(|i| format!(r#"<navPoint><navLabel><text>Chapter {i}</text></navLabel><content src="c{i}.xhtml"/></navPoint>"#)).collect::<String>()));
        for i in 0..n { put(&format!("c{i}.xhtml"), "<html><body><p>Short.</p></body></html>".into()); }
        z.finish().unwrap();
        let t = std::time::Instant::now();
        let v = epub_info(&p).unwrap();
        assert_eq!((v["spine"].as_array().unwrap().len(), v["toc"].as_array().unwrap().len()), (n, n));
        assert!(t.elapsed().as_secs() < 8, "{:?} (in a test build)", t.elapsed());
        let t = std::time::Instant::now();
        epub_info(&p).unwrap();
        assert!(t.elapsed().as_millis() < 200, "again: {:?}", t.elapsed());
        eprintln!("2000 chapters: ok");
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn text_of_any_age() {
        assert_eq!(text_of("Café".as_bytes()), "Café");
        assert_eq!(text_of(b"Caf\xe9 \x93na\xefve\x94"), "Café “naïve”");
        assert_eq!(text_of(b"\xff\xfeA\0b\0"), "Ab");
        assert_eq!(text_of(b"<?xml version=\"1.0\" encoding=\"iso-8859-2\"?>\xb1"), "<?xml version=\"1.0\" encoding=\"iso-8859-2\"?>ą");
    }
    #[test]
    fn sloppy_xml() {
        let s = readable("\u{1}junk<a><b>Rich & Long&nbsp;Book &amp; more &#233;</b></a>".into());
        assert_eq!(xml_text(parse_xml(&s).unwrap().root_element()), "Rich & Long Book & more é");
        assert_eq!(readable("<a>fine</a>".into()), "<a>fine</a>");
    }
    #[test]
    fn lists_tables_and_small_numbers() {
        assert_eq!(blocks("<p><ruby>灯台<rp>(</rp><rt>とうだい</rt><rp>)</rp></ruby>の光</p>", "", "").blocks[0].1, "灯台（とうだい）の光");
        let c = blocks("<body><p>x<sup>2</sup>, H<sub>2</sub>O, 4<sup>th</sup></p><ol start='3'><li>Three</li><li><p>Four</p><p>more</p></li></ol><ul><li>One <b>bold</b><ul><li>In it</li></ul></li></ul><table><thead><tr><th>Name</th><th>Age</th></tr></thead><tr><td>Ada</td><td>31</td></tr></table></body>", "", "");
        let t: Vec<&str> = c.blocks.iter().map(|b| b.1.as_str()).collect();
        assert_eq!(t, ["x², H₂O, 4th", "3. Three", "4. Four", "more", "• One bold", "• In it", "Name · Age", "Ada · 31"]);
    }
    /// A whole book in one file is read in parts, and its headings are its contents.
    #[test]
    fn a_very_long_chapter() {
        let d = std::env::temp_dir().join(format!("lumen-long-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let para = "The keeper walked over the bridge with a lamp in his hand and said nothing at all. ".repeat(6);
        let text: String = (1..=30).map(|c| format!("CHAPTER {c}\n\n{}", format!("{para}\n\n").repeat(20))).collect();
        let p = d.join("Long.txt");
        std::fs::write(&p, &text).unwrap();
        let i = book_info(&p, "Long").unwrap();
        assert_eq!((i["spine"].as_array().unwrap().len(), i["toc"].as_array().unwrap().len()), (30, 30));
        assert_eq!((i["toc"][29]["title"].as_str(), i["toc"][29]["index"].as_u64()), (Some("CHAPTER 30"), Some(29)));
        // every word is there once, and a line of the contents leads to its heading
        let all: Vec<Chapter> = i["spine"].as_array().unwrap().iter().map(|f| blocks(&chapter(&p, "Long", f.as_str().unwrap()).unwrap().1, "", "")).collect();
        assert_eq!(all.iter().map(|c| c.blocks.len()).sum::<usize>(), 30 * 21);
        let m = i["toc"][7]["mark"].as_str().unwrap();
        assert_eq!(all[7].blocks[all[7].anchors.iter().find(|a| a.0 == m).unwrap().1].1, "CHAPTER 8");
        // no headings at all: still in parts
        std::fs::write(&p, format!("{para}\n\n").repeat(600)).unwrap();
        assert_eq!(book_info(&p, "Long").unwrap()["spine"].as_array().unwrap().len(), 5);
        // a short text stays one, and pictures keep their place
        std::fs::write(&p, "Just this.").unwrap();
        assert_eq!(book_info(&p, "Long").unwrap()["spine"], serde_json::json!(["chapter"]));
        let c = Chapter { blocks: vec![("img", "OEBPS/images/a.png".into()), ("p", "x".into())], ..Default::default() };
        assert_eq!(blocks(&part_html(&c, "OEBPS/text", 1), "OEBPS/text", "").blocks[0].1, "OEBPS/images/a.png");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn plain_text_books() {
        let line = "the harbour lamp was lit again and nobody on the road could say why";
        let t = format!("CHAPTER II.\r\n\r\n{}\r\n\r\n  A poem\r\n  of two lines\r\n", vec![line; 30].join("\r\n"));
        let h = text_to_html("T", &t);
        assert!(h.contains("<h2 id=\"h0\">CHAPTER II.</h2>") && h.contains(&format!("{line} {line}")) && h.contains("A poem<br>"), "{h}");
        assert!(text_to_html("T", "Roses are red\nViolets are blue").contains("red<br>Violets"));
    }

    fn crc32(b: &[u8]) -> u32 {
        let mut c = !0u32;
        for x in b { c ^= *x as u32; for _ in 0..8 { c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 }; } }
        !c
    }
    /// A RAR (v4) archive with the files stored, like many .cbr comics.
    fn rar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut o = vec![0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x00];
        let head = |o: &mut Vec<u8>, body: Vec<u8>| { let c = (crc32(&body) & 0xffff) as u16; o.extend_from_slice(&c.to_le_bytes()); o.extend(body); };
        let mut main = vec![0x73]; main.extend_from_slice(&0u16.to_le_bytes()); main.extend_from_slice(&13u16.to_le_bytes()); main.extend_from_slice(&[0; 6]);
        head(&mut o, main);
        for (name, data) in files {
            let mut h = vec![0x74]; h.extend_from_slice(&0x8000u16.to_le_bytes()); h.extend_from_slice(&((32 + name.len()) as u16).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes()); h.extend_from_slice(&(data.len() as u32).to_le_bytes()); h.push(2);
            h.extend_from_slice(&crc32(data).to_le_bytes()); h.extend_from_slice(&0x5A21_0000u32.to_le_bytes()); h.push(20); h.push(0x30);
            h.extend_from_slice(&(name.len() as u16).to_le_bytes()); h.extend_from_slice(&0x20u32.to_le_bytes()); h.extend_from_slice(name.as_bytes());
            head(&mut o, h);
            o.extend_from_slice(data);
        }
        let mut end = vec![0x7b]; end.extend_from_slice(&0x4000u16.to_le_bytes()); end.extend_from_slice(&7u16.to_le_bytes());
        head(&mut o, end);
        o
    }

    #[test]
    fn rar_and_7z_comics() {
        let dir = std::env::temp_dir().join(format!("lumen-arch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = CONVERTED.set(dir.join("conv"));
        let png1 = b"\x89PNG\r\n\x1a\nfirst page".to_vec();
        let png2 = b"\x89PNG\r\n\x1a\nsecond page".to_vec();
        let cbr = dir.join("Chapter 1.cbr");
        std::fs::write(&cbr, rar(&[("p10.png", &png2), ("p2.png", &png1), ("notes.txt", b"hi")])).unwrap();
        assert_eq!(kind_of(&cbr), "images");
        assert_eq!(image_list(&cbr).unwrap(), vec!["p2.png", "p10.png"]);
        assert_eq!(read_page(&cbr, "p10.png").unwrap(), png2);
        let cb7 = dir.join("Chapter 2.cb7");
        {
            let mut w = sevenz_rust2::ArchiveWriter::create(&cb7).unwrap();
            w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("a/01.png"), Some(&png1[..])).unwrap();
            w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("a/02.png"), Some(&png2[..])).unwrap();
            w.finish().unwrap();
        }
        assert_eq!(image_list(&cb7).unwrap().len(), 2);
        assert_eq!(read_page(&cb7, "a/01.png").unwrap(), png1);
        // What's in it counts, not what it's called.
        let wrong = dir.join("Really a rar.cbz");
        std::fs::copy(&cbr, &wrong).unwrap();
        assert_eq!(image_list(&wrong).unwrap(), vec!["p2.png", "p10.png"]);
        let zip = dir.join("Really a zip.cbr");
        { let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap()); z.start_file("1.png", zip::write::SimpleFileOptions::default()).unwrap(); z.write_all(&png1).unwrap(); z.finish().unwrap(); }
        assert_eq!(read_page(&zip, "1.png").unwrap(), png1);
        // A tar, with a name that's too long for its header.
        let long = format!("{}/01.png", "a long folder name ".repeat(8).trim());
        let mut t = vec![];
        for (name, kind, b) in [("././@LongLink", b'L', long.as_bytes()), (&long[..90], b'0', &png1[..]), ("notes.txt", b'0', b"hi"), ("x/02.png", b'0', &png2[..])] {
            let mut h = [0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            h[124..135].copy_from_slice(format!("{:011o}", b.len()).as_bytes());
            h[156] = kind;
            h[257..262].copy_from_slice(b"ustar");
            t.extend(h); t.extend(b); t.extend(vec![0; (512 - b.len() % 512) % 512]);
        }
        t.extend([0; 1024]);
        let cbt = dir.join("Chapter 3.cbt");
        std::fs::write(&cbt, t).unwrap();
        assert_eq!((kind_of(&cbt), image_list(&cbt).unwrap()), ("images", vec![long.clone(), "x/02.png".into()]));
        assert_eq!(read_page(&cbt, &long).unwrap(), png1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["Chapter 10", "Chapter 2", "chapter 1", "Chapter 1.5"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["chapter 1", "Chapter 1.5", "Chapter 2", "Chapter 10"]);
        let mut p = vec!["p10.jpg", "p9.jpg", "p100.jpg"];
        p.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(p, vec!["p9.jpg", "p10.jpg", "p100.jpg"]);
    }

    /// Pictures of a page that isn't in a folder, and of one that is.
    #[test]
    fn pictures_of_a_page() {
        let img = |dir: &str| blocks("<html><body><p>x</p><img src=\"pics/a.png\"><img src=\"../b.png\"></body></html>", dir, "/api/read/item/7/f/").blocks.into_iter().filter(|b| b.0 == "img").map(|b| b.1).collect::<Vec<_>>();
        assert_eq!(img("/api/read/item/7/f"), ["/api/read/item/7/f/pics/a.png", "/api/read/item/7/f/b.png"]);
        assert_eq!(img("/api/read/item/7/f/OEBPS/Text"), ["/api/read/item/7/f/OEBPS/Text/pics/a.png", "/api/read/item/7/f/OEBPS/b.png"]);
    }

    #[test]
    fn hrefs() {
        assert_eq!(join_href("OEBPS/text", "../images/a%20b.jpg#x"), "OEBPS/images/a b.jpg");
        assert_eq!(join_href("", "ch1.xhtml"), "ch1.xhtml");
    }

    #[test]
    fn epub_roundtrip_and_cbz_pdf() {
        let dir = std::env::temp_dir().join(format!("lumen-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ep = dir.join("t.epub");
        let chs = vec![
            EpubChapter { title: "One & Two".into(), body: "<p>Hello &lt;world&gt;</p><p>Second</p>".into(), pictures: None },
            EpubChapter { title: "Three".into(), body: "<p>End</p>".into(), pictures: None },
        ];
        write_epub("My Novel", "Me", &chs, None, &ep).unwrap();
        let info = epub_info(&ep).unwrap();
        assert_eq!(info["title"], "My Novel");
        assert_eq!(info["author"], "Me");
        assert_eq!(info["spine"].as_array().unwrap().len(), 2);
        assert!(info["sizes"].as_array().is_some_and(|s| s.len() == 2 && s.iter().all(|x| x.as_u64() > Some(20))), "{}", info["sizes"]);
        assert_eq!(info["toc"][0]["title"], "One & Two");
        let page = String::from_utf8(zip_read(&ep, info["spine"][0].as_str().unwrap()).unwrap()).unwrap();
        assert!(page.contains("Hello &lt;world&gt;"));
        // images → cbz → list
        let imgs = dir.join("imgs");
        std::fs::create_dir_all(&imgs).unwrap();
        // 1x1 JPEG
        let jpg: Vec<u8> = vec![0xFF,0xD8,0xFF,0xE0,0,16,b'J',b'F',b'I',b'F',0,1,1,0,0,1,0,1,0,0,0xFF,0xC0,0,11,8,0,2,0,3,1,1,0x11,0,0xFF,0xD9];
        for n in ["10.jpg", "2.jpg", "1.jpg"] { std::fs::write(imgs.join(n), &jpg).unwrap(); }
        assert_eq!(image_list(&imgs).unwrap(), vec!["1.jpg", "2.jpg", "10.jpg"]);
        let list: Vec<(PathBuf, String)> = image_list(&imgs).unwrap().into_iter().map(|n| (imgs.clone(), n)).collect();
        let cbz = dir.join("c.cbz");
        assert_eq!(write_cbz(&list, &cbz).unwrap(), 3);
        assert_eq!(image_list(&cbz).unwrap().len(), 3);
        assert_eq!(jpeg_size(&jpg), Some((3, 2)));
        let pdf = dir.join("c.pdf");
        write_pdf(&[jpg.clone(), jpg], &pdf).unwrap();
        let b = std::fs::read(&pdf).unwrap();
        assert!(b.starts_with(b"%PDF-1.4") && b.ends_with(b"%%EOF\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn slanted_bold_and_links() {
        let html = r##"<html><head><meta name="lumen-slanted" content="calibre5 it"/></head><body>
            <p>She <i>was</i> <b>very </b>sure<a href="notes.xhtml#n1"><sup>12</sup></a>, <span class="calibre5">really <em>so</em></span>.</p>
            <a href="x"></a><p>Plain &amp; simple</p><p class="it">All of it</p><div class="it"><p>And this</p></div>
            <ul><li>One <a href="#two">two</a></li></ul><p><a id="n1"/><a href="#back">1</a> The note.</p><p>More of it.</p></body></html>"##;
        let c = blocks(html, "", "");
        let t: Vec<&str> = c.blocks.iter().map(|b| b.1.as_str()).collect();
        assert_eq!(t, ["She was very sure¹², really so.", "Plain & simple", "All of it", "And this", "• One two", "1 The note.", "More of it."]);
        let r = |i: usize| c.runs[i].iter().map(|r| (r.kind, &t[i][r.from..r.to], r.href.as_str())).collect::<Vec<_>>();
        assert_eq!(r(0), [('i', "was", ""), ('b', "very", ""), ('a', "¹²", "notes.xhtml#n1"), ('i', "really so", ""), ('i', "so", "")]);
        assert_eq!((r(1), r(2), r(3)), (vec![], vec![('i', "All of it", "")], vec![('i', "And this", "")]));
        assert_eq!(r(4), [('a', "two", "#two")]);
        assert_eq!(r(5), [('a', "1", "#back")]);
        // … and there and back again, for a long chapter in parts
        assert_eq!(blocks(&format!("<body><p>{}</p></body>", styled_html(t[0], &c.runs[0])), "", "").runs[0], c.runs[0]);
        assert_eq!(classes(".a, p.b { font-style: italic } /* .x{font-style:italic} */ h1 .c{font-weight:700;color:red} .d{font-style:normal}"), (vec!["a".into(), "b".into()], vec!["c".to_string()]));
    }

    #[test]
    fn dates() {
    }
}

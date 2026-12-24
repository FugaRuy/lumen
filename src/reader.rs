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
pub struct PdfPages { pub count: fn(&Path) -> Result<usize>, pub page: fn(&Path, usize) -> Result<Vec<u8>> }
pub static PDF: std::sync::OnceLock<PdfPages> = std::sync::OnceLock::new();

fn is_pdf(p: &Path) -> bool { ext_of(p) == "pdf" && p.is_file() }

/// What kind of thing a file (or folder) is, for the reader.
pub fn kind_of(path: &Path) -> &'static str {
    if path.is_dir() { return "images"; }
    match ext_of(path).as_str() {
        "epub" | "mobi" | "azw" | "azw3" | "prc" => "epub",
        "pdf" => if PDF.get().is_some() { "images" } else { "pdf" },
        "cbz" | "zip" | "cbr" | "rar" | "cb7" | "7z" => "images",
        "txt" | "md" => "text",
        "html" | "htm" | "xhtml" => "html",
        e if AUDIO_EXT.contains(&e) => "audio",
        e if IMG_EXT.contains(&e) => "image",
        _ => "unknown",
    }
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>> {
    let f = std::fs::File::open(as_zip(path)?).with_context(|| format!("Can't open {}", path.display()))?;
    Ok(zip::ZipArchive::new(f).context("This file is damaged or isn't a zip/EPUB")?)
}

pub fn zip_read(path: &Path, name: &str) -> Result<Vec<u8>> {
    let mut z = open_zip(path)?;
    // Some books get the letter case of their own links wrong.
    let real = if z.index_for_name(name).is_some() { name.to_string() } else {
        let want = name.to_lowercase();
        z.file_names().find(|n| n.to_lowercase() == want).map(String::from).ok_or_else(|| anyhow!("Not in the book: {name}"))?
    };
    let mut f = z.by_name(&real)?;
    let mut buf = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut buf)?;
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

fn xml_text(n: roxmltree::Node) -> String {
    n.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Title, author, chapters (spine), table of contents and cover of an EPUB.
pub fn epub_info(path: &Path) -> Result<Value> {
    let container = String::from_utf8_lossy(&zip_read(path, "META-INF/container.xml")?).to_string();
    let cdoc = parse_xml(&container).context("Broken EPUB (container)")?;
    let opf_path = cdoc.descendants().find(|n| n.has_tag_name("rootfile")).and_then(|n| n.attribute("full-path"))
        .ok_or_else(|| anyhow!("Broken EPUB (no package file)"))?.to_string();
    let opf = String::from_utf8_lossy(&zip_read(path, &opf_path)?).to_string();
    let doc = parse_xml(&opf).context("Broken EPUB (package file)")?;
    let base = dir_of(&opf_path);
    let meta = |tag: &str| doc.descendants().find(|n| n.tag_name().name() == tag && n.tag_name().namespace().map_or(false, |ns| ns.contains("purl.org/dc"))).map(xml_text).unwrap_or_default();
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

    // Table of contents: EPUB 3 nav document, else the older NCX.
    // (title, file, the mark in it, how deep)
    let mut toc: Vec<(String, String, String, usize)> = vec![];
    let mark = |h: &str| h.split_once('#').map(|x| percent_decode(x.1)).unwrap_or_default();
    if let Some(nav_path) = &nav {
        if let Ok(b) = zip_read(path, nav_path) {
            let s = String::from_utf8_lossy(&b).to_string();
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
                let s = String::from_utf8_lossy(&b).to_string();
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
    let toc: Vec<Value> = toc.into_iter().filter(|t| !t.0.is_empty())
        .filter_map(|(t, h, m, deep)| spine.iter().position(|s| *s == h).map(|i| json!({ "title": t, "index": i, "mark": m, "deep": deep.min(3) }))).collect();
    // Fallback cover: the first image in the book.
    let cover = cover.or_else(|| manifest.values().find(|(p, mt)| mt.starts_with("image/") && p.to_lowercase().contains("cover")).map(|x| x.0.clone()));
    Ok(json!({ "type": "epub", "title": title, "author": author, "lang": meta("language"), "spine": spine, "toc": toc, "cover": cover }))
}

/// A chapter as the reader shows it.
#[derive(Default)]
pub struct Chapter {
    /// What it is (p, h, quote, img, hr) and its text or address.
    pub blocks: Vec<(&'static str, String)>,
    pub title: String,
    /// Marks the contents point at, and the block they stand before.
    pub anchors: Vec<(String, usize)>,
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
        let rel = dir.strip_prefix(base).unwrap_or(dir);
        let mut parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
        for seg in src.split('/') {
            match seg { ".." => { parts.pop(); } "." | "" => {} s => parts.push(s) }
        }
        format!("{base}{}", parts.join("/"))
    }
    fn inline_text(e: ElementRef, buf: &mut String) {
        for c in e.children() {
            match c.value() {
                Node::Text(t) => buf.push_str(&t.replace(['\n', '\r', '\t'], " ")),
                Node::Element(el) => {
                    let name = el.name();
                    if name == "br" { buf.push('\n'); continue; }
                    if matches!(name, "script" | "style") { continue; }
                    if let Some(ce) = ElementRef::wrap(c) { inline_text(ce, buf); }
                }
                _ => {}
            }
        }
    }
    fn push_text(out: &mut Vec<(&'static str, String)>, kind: &'static str, t: String) {
        let t = t.split('\n').map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n").trim().to_string();
        if !t.is_empty() { out.push((kind, t)); }
    }
    fn note(e: &scraper::node::Element, at: usize, marks: &mut Vec<(String, usize)>) { if let Some(id) = e.attr("id").or(e.attr("name")) { marks.push((id.to_string(), at)); } }
    fn notes(e: ElementRef, at: usize, marks: &mut Vec<(String, usize)>) { for d in e.descendants() { if let Node::Element(x) = d.value() { note(x, at, marks); } } }
    fn walk(e: ElementRef, out: &mut Vec<(&'static str, String)>, marks: &mut Vec<(String, usize)>, dir: &str, base: &str) {
        let block = |n: &str| matches!(n, "p" | "div" | "section" | "article" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "ul" | "ol" | "li" | "table" | "tr" | "figure" | "figcaption" | "pre" | "hr" | "img" | "image" | "svg" | "body" | "main" | "header" | "footer" | "aside" | "nav" | "dl" | "dt" | "dd");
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
                        // an inline element that holds pictures still shows them
                        if ce.select(&scraper::Selector::parse("img").unwrap()).next().is_some() { push_text(out, "p", std::mem::take(&mut buf)); walk(ce, out, marks, dir, base); } else { inline_text(ce, &mut buf); }
                        continue;
                    }
                    push_text(out, "p", std::mem::take(&mut buf));
                    if matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "li" | "pre") { notes(ce, out.len(), marks); } else { note(el, out.len(), marks); }
                    match name {
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => { let mut t = String::new(); inline_text(ce, &mut t); push_text(out, "h", t); }
                        "blockquote" => { let mut t = String::new(); inline_text(ce, &mut t); push_text(out, "quote", t); }
                        "hr" => out.push(("hr", String::new())),
                        "img" => { if let Some(src) = el.attr("src") { out.push(("img", resolve(dir, base, src))); } }
                        "image" => { if let Some(src) = el.attr("xlink:href").or(el.attr("href")) { out.push(("img", resolve(dir, base, src))); } }
                        "li" => { let mut t = String::new(); inline_text(ce, &mut t); push_text(out, "p", format!("• {}", t.trim())); }
                        "pre" => { let t: String = ce.text().collect(); if !t.trim().is_empty() { out.push(("p", t)); } }
                        _ => walk(ce, out, marks, dir, base),
                    }
                }
                _ => {}
            }
        }
        push_text(out, "p", buf);
    }
    let mut marks = vec![];
    walk(root, &mut out, &mut marks, dir, base);
    Chapter { blocks: out, title, anchors: marks }
}

// ---------------- images (CBZ / folders) ----------------

/// Where RAR / 7z comics are turned into CBZ copies (set once at start-up).
pub static CONVERTED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// RAR (.cbr) and 7z (.cb7) comics: read once into a CBZ copy kept in Lumen's data folder,
/// then read like any CBZ. Kindle books the same way, into an EPUB copy. Your own file is never changed.
pub fn as_zip(path: &Path) -> Result<PathBuf> {
    let e = ext_of(path);
    let kindle = crate::kindle::EXT.contains(&e.as_str());
    if !kindle && !matches!(e.as_str(), "cbr" | "rar" | "cb7" | "7z") { return Ok(path.to_path_buf()); }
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
    let mut pages: Vec<(String, Vec<u8>)> = vec![];
    if e == "cbr" || e == "rar" {
        let mut a = unrar::Archive::new(path).open_for_processing().map_err(|x| anyhow::anyhow!("This RAR comic can't be read: {x}"))?;
        while let Some(h) = a.read_header().map_err(|x| anyhow::anyhow!("This RAR comic is damaged: {x}"))? {
            let name = h.entry().filename.to_string_lossy().replace('\\', "/");
            a = if h.entry().is_file() && (is_image(&name) || name.to_lowercase().ends_with("comicinfo.xml")) {
                let (data, rest) = h.read().map_err(|x| anyhow::anyhow!("This RAR comic is damaged: {x}"))?;
                pages.push((name, data));
                rest
            } else { h.skip().map_err(|x| anyhow::anyhow!("This RAR comic is damaged: {x}"))? };
        }
    } else {
        let mut r = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty()).map_err(|x| anyhow::anyhow!("This 7z comic can't be read: {x}"))?;
        r.for_each_entries(|en, rd| {
            let name = en.name().replace('\\', "/");
            if !en.is_directory() && (is_image(&name) || name.to_lowercase().ends_with("comicinfo.xml")) {
                let mut b = vec![];
                std::io::Read::read_to_end(rd, &mut b)?;
                pages.push((name, b));
            }
            Ok(true)
        }).map_err(|x| anyhow::anyhow!("This 7z comic is damaged: {x}"))?;
    }
    if !pages.iter().any(|p| is_image(&p.0)) { bail!("No pictures in this comic file"); }
    let part = out.with_extension("part");
    {
        let f = std::fs::File::create(&part)?;
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        use std::io::Write;
        for (n, b) in &pages { z.start_file(n.as_str(), opts)?; z.write_all(b)?; }
        z.finish()?;
    }
    std::fs::rename(&part, &out)?;
    Ok(out)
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

pub fn read_page(path: &Path, name: &str) -> Result<Vec<u8>> {
    if name.split(['/', '\\']).any(|s| s == "..") { bail!("bad page"); }
    if let Some(p) = PDF.get().filter(|_| is_pdf(path)) { return (p.page)(path, name.trim_end_matches(".jpg").parse()?); }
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
    let text = text.replace("\r\n", "\n");
    let paras: Vec<String> = text.split("\n\n").map(|p| p.trim()).filter(|p| !p.is_empty())
        .map(|p| format!("<p>{}</p>", esc(p).replace('\n', "<br>"))).collect();
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title></head><body>{}</body></html>", esc(title), paras.join("\n"))
}

/// A saved web-novel chapter, as a complete page and as EPUB-safe XHTML.
pub fn chapter_html(title: &str, paras: &[String]) -> String {
    let body: String = paras.iter().map(|p| format!("<p>{}</p>\n", esc(p))).collect();
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><title>{t}</title></head><body><h2>{t}</h2>\n{body}</body></html>", t = esc(title))
}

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
    pub paras: Vec<String>,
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
        let body: String = ch.paras.iter().map(|p| format!("<p>{}</p>\n", esc(p))).collect();
        z.start_file(format!("OEBPS/{name}"), deflated)?;
        z.write_all(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{t}</title><link rel=\"stylesheet\" href=\"style.css\"/></head><body><h2>{t}</h2>\n{body}</body></html>", t = esc(&ch.title)).as_bytes())?;
        manifest += &format!("<item id=\"c{i}\" href=\"{name}\" media-type=\"application/xhtml+xml\"/>");
        spine += &format!("<itemref idref=\"c{i}\"/>");
        nav += &format!("<li><a href=\"{name}\">{}</a></li>", esc(&ch.title));
    }
    z.start_file("OEBPS/style.css", deflated)?;
    z.write_all(b"body{font-family:serif;line-height:1.5;margin:0 5%}h2{text-align:center;margin:2em 0 1em}p{text-indent:1.2em;margin:0 0 .5em}")?;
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
    let modified = chrono_now();
    z.start_file("OEBPS/content.opf", deflated)?;
    z.write_all(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"uid\">{uid}</dc:identifier><dc:title>{t}</dc:title><dc:creator>{a}</dc:creator><dc:language>en</dc:language><meta property=\"dcterms:modified\">{modified}</meta>{cover_meta}</metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>{cover_item}{manifest}</manifest><spine>{spine}</spine></package>",
        t = esc(title), a = esc(author)).as_bytes())?;
    z.finish()?;
    Ok(())
}

fn chrono_now() -> String {
    // UTC "YYYY-MM-DDThh:mm:ssZ" without pulling in a date library.
    let t = crate::db::now();
    let (days, rem) = (t.div_euclid(86400), t.rem_euclid(86400));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            EpubChapter { title: "One & Two".into(), paras: vec!["Hello <world>".into(), "Second".into()] },
            EpubChapter { title: "Three".into(), paras: vec!["End".into()] },
        ];
        write_epub("My Novel", "Me", &chs, None, &ep).unwrap();
        let info = epub_info(&ep).unwrap();
        assert_eq!(info["title"], "My Novel");
        assert_eq!(info["author"], "Me");
        assert_eq!(info["spine"].as_array().unwrap().len(), 2);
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
    fn dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20807), (2026, 12, 20));
    }
}

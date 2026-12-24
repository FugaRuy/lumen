//! Kindle books (.mobi, .azw, .azw3, .prc) without a lock: read once into an EPUB copy, then read like any EPUB.
//! Both kinds: the older MOBI and the newer KF8. Books bought from Amazon are locked to its own apps; those aren't opened.

use anyhow::{bail, Result};
use std::io::Write;
use std::path::Path;

pub const EXT: &[&str] = &["mobi", "azw", "azw3", "prc"];

fn u16b(b: &[u8], at: usize) -> usize { b.get(at..at + 2).map_or(0, |x| u16::from_be_bytes([x[0], x[1]]) as usize) }
fn u32b(b: &[u8], at: usize) -> usize { b.get(at..at + 4).map_or(0, |x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize) }
fn damaged() -> anyhow::Error { anyhow::anyhow!("This Kindle book is damaged") }
const NONE: usize = 0xffff_ffff;

pub struct Book {
    pub title: String,
    pub author: String,
    /// The book in pieces, as HTML with pictures as "images/N.jpg".
    pub parts: Vec<String>,
    /// Name, piece, and the mark in it ("" = its beginning).
    pub toc: Vec<(String, usize, String)>,
    pub images: Vec<(String, Vec<u8>)>,
    pub cover: Option<String>,
}

struct Records<'a> { b: &'a [u8], at: Vec<usize> }
impl<'a> Records<'a> {
    fn new(b: &'a [u8]) -> Result<Self> {
        let n = u16b(b, 76);
        let mut at: Vec<usize> = (0..n).map(|i| u32b(b, 78 + i * 8)).collect();
        at.push(b.len());
        if n == 0 || at.windows(2).any(|w| w[0] > w[1]) { return Err(damaged()); }
        Ok(Records { b, at })
    }
    fn get(&self, i: usize) -> &'a [u8] { if i + 1 < self.at.len() { &self.b[self.at[i]..self.at[i + 1]] } else { &[] } }
    fn len(&self) -> usize { self.at.len() - 1 }
}

// ---------------------------------------------------------------- packed text

fn unpack_palm(b: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(4096);
    let mut i = 0;
    while i < b.len() {
        let c = b[i]; i += 1;
        match c {
            1..=8 => { let e = (i + c as usize).min(b.len()); o.extend_from_slice(&b[i..e]); i = e; }
            0 | 9..=0x7f => o.push(c),
            0xc0..=0xff => { o.push(b' '); o.push(c ^ 0x80); }
            _ => {
                let Some(d) = b.get(i) else { break }; i += 1;
                let v = ((c as usize) << 8 | *d as usize) & 0x3fff;
                let (dist, n) = (v >> 3, (v & 7) + 3);
                if dist == 0 || dist > o.len() { continue; }
                for _ in 0..n { o.push(o[o.len() - dist]); }
            }
        }
    }
    o
}

#[derive(Default)]
struct Huff { first: Vec<(u32, bool, u64)>, min: Vec<u64>, max: Vec<u64>, words: Vec<(Vec<u8>, bool)> }
impl Huff {
    fn new(huff: &[u8], cdics: &[&[u8]]) -> Result<Huff> {
        if !huff.starts_with(b"HUFF") { return Err(damaged()); }
        let (a, b) = (u32b(huff, 8), u32b(huff, 12));
        let mut h = Huff { min: vec![0; 33], max: vec![0; 33], ..Default::default() };
        for i in 0..256 {
            let v = u32b(huff, a + i * 4) as u64;
            let len = (v & 0x1f) as u32;
            h.first.push((len, v & 0x80 != 0, if len == 0 { 0 } else { (((v >> 8) + 1) << (32 - len)) - 1 }));
        }
        for len in 1..=32usize {
            h.min[len] = (u32b(huff, b + (len - 1) * 8) as u64) << (32 - len);
            h.max[len] = ((u32b(huff, b + (len - 1) * 8 + 4) as u64 + 1) << (32 - len)) - 1;
        }
        for c in cdics {
            if !c.starts_with(b"CDIC") { return Err(damaged()); }
            let (all, bits) = (u32b(c, 8), u32b(c, 12).min(16));
            for i in 0..(1usize << bits).min(all.saturating_sub(h.words.len())) {
                let off = 16 + u16b(c, 16 + i * 2);
                let n = u16b(c, off);
                h.words.push((c.get(off + 2..off + 2 + (n & 0x7fff)).unwrap_or(&[]).to_vec(), n & 0x8000 != 0));
            }
        }
        Ok(h)
    }
    fn unpack(&mut self, b: &[u8], depth: u32) -> Vec<u8> {
        let mut o = vec![];
        if depth > 32 { return o; }
        let get = |p: usize| (0..8).fold(0u64, |a, k| a << 8 | b.get(p + k).copied().unwrap_or(0) as u64);
        let (mut left, mut pos, mut n) = (b.len() as i64 * 8, 0usize, 32i32);
        let mut x = get(0);
        loop {
            if n <= 0 { pos += 4; x = get(pos); n += 32; }
            let code = (x >> n) & 0xffff_ffff;
            let (mut len, term, mut max) = self.first[(code >> 24) as usize];
            if !term { while (len as usize) < 32 && code < self.min[len as usize] { len += 1; } max = self.max[len as usize]; }
            if len == 0 { break; }
            n -= len as i32; left -= len as i64;
            if left < 0 { break; }
            let r = (max.wrapping_sub(code) >> (32 - len)) as usize;
            let Some(w) = self.words.get(r) else { break };
            if !w.1 { let raw = w.0.clone(); self.words[r].1 = true; let done = self.unpack(&raw, depth + 1); self.words[r].0 = done; }
            o.extend_from_slice(&self.words[r].0);
        }
        o
    }
}

/// How many bytes at the end of a text record aren't text.
fn tail(b: &[u8], flags: usize) -> usize {
    let mut cut = 0;
    let mut f = flags >> 1;
    while f != 0 {
        if f & 1 != 0 {
            let e = &b[..b.len().saturating_sub(cut)];
            let (mut n, mut shift) = (0usize, 0);
            for c in e.iter().rev().take(4) { n |= ((c & 0x7f) as usize) << shift; shift += 7; if c & 0x80 != 0 { break; } }
            cut += n;
        }
        f >>= 1;
    }
    if flags & 1 != 0 { if let Some(c) = b.len().checked_sub(cut + 1).and_then(|i| b.get(i)) { cut += (c & 3) as usize + 1; } }
    cut.min(b.len())
}

// ---------------------------------------------------------------- the index lists in a book (its contents, its pieces)

fn varint(b: &[u8], at: &mut usize) -> usize {
    let mut v = 0;
    for _ in 0..5 { let Some(c) = b.get(*at) else { break }; *at += 1; v = v << 7 | (c & 0x7f) as usize; if c & 0x80 != 0 { break; } }
    v
}
type Row = (Vec<u8>, std::collections::HashMap<u8, Vec<usize>>);
/// Rows of an index, and the records with its words.
fn index<'a>(r: &Records<'a>, i: usize) -> Option<(Vec<Row>, Vec<&'a [u8]>)> {
    let h = r.get(i);
    if !h.starts_with(b"INDX") { return None; }
    let (n, words) = (u32b(h, 24), u32b(h, 52));
    let t = h.get(u32b(h, 4)..)?;
    if !t.starts_with(b"TAGX") { return None; }
    let controls = u32b(t, 8);
    let tags: Vec<[u8; 4]> = t.get(12..u32b(t, 4))?.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
    let mut rows = vec![];
    for k in 1..=n.min(5000) {
        let d = r.get(i + k);
        if !d.starts_with(b"INDX") { return None; }
        let (table, count) = (u32b(d, 20), u32b(d, 24));
        for e in 0..count {
            let from = u16b(d, table + 4 + e * 2);
            let to = if e + 1 < count { u16b(d, table + 6 + e * 2) } else { table };
            let Some(x) = d.get(from..to) else { continue };
            let Some(len) = x.first().map(|l| *l as usize) else { continue };
            let Some(name) = x.get(1..1 + len) else { continue };
            let mut at = 1 + len + controls;
            let mut ctl = 1 + len;
            let mut todo = vec![];
            for [tag, per, mask, end] in &tags {
                if *end == 1 { ctl += 1; continue; }
                let v = x.get(ctl).copied().unwrap_or(0) & mask;
                if v == 0 { continue; }
                if v == *mask && mask.count_ones() > 1 { let bytes = varint(x, &mut at); todo.push((*tag, *per as usize, None, bytes)); }
                else { todo.push((*tag, *per as usize, Some((v >> mask.trailing_zeros()) as usize), 0)); }
            }
            let mut m = std::collections::HashMap::new();
            for (tag, per, count, bytes) in todo {
                let mut v = vec![];
                match count { Some(c) => for _ in 0..c * per { v.push(varint(x, &mut at)); }, None => { let end = at + bytes; while at < end && at < x.len() { v.push(varint(x, &mut at)); } } }
                m.insert(tag, v);
            }
            rows.push((name.to_vec(), m));
        }
    }
    Some((rows, (0..words).map(|k| r.get(i + 1 + n + k)).collect()))
}
fn word(words: &[&[u8]], at: usize, utf8: bool) -> String {
    let Some(b) = words.get(at / 0x10000) else { return String::new() };
    let mut p = at % 0x10000;
    let n = varint(b, &mut p);
    text(b.get(p..p + n).unwrap_or(&[]), utf8)
}

/// Windows' own letters (1252) or UTF-8.
fn text(b: &[u8], utf8: bool) -> String {
    if utf8 { return String::from_utf8_lossy(b).into_owned(); }
    const HIGH: [char; 32] = ['€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ'];
    b.iter().map(|c| if (0x80..0xa0).contains(c) { HIGH[*c as usize - 0x80] } else { *c as char }).collect()
}

fn picture(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xff, 0xd8]) { Some("jpg") } else if b.starts_with(b"\x89PNG") { Some("png") } else if b.starts_with(b"GIF8") { Some("gif") } else if b.starts_with(b"BM") { Some("bmp") } else { None }
}

// ---------------------------------------------------------------- the book

pub fn read(b: &[u8]) -> Result<Book> {
    let kind = b.get(60..68).unwrap_or(&[]);
    if kind != b"BOOKMOBI" && kind != b"TEXtREAd" { bail!("This isn't a Kindle book Lumen can open"); }
    let r = Records::new(b)?;
    let h = r.get(0);
    if u16b(h, 12) != 0 { bail!("This Kindle book is locked to Amazon's own apps, so Lumen can't open it"); }
    let mobi = h.get(16..20) == Some(b"MOBI");
    let hlen = if mobi { u32b(h, 20) } else { 0 };
    let field = |at: usize| if mobi && at + 4 <= 16 + hlen { u32b(h, at) } else { NONE };
    let utf8 = field(28) == 65001;
    let newer = field(36) == 8;

    // the text
    let flags = if mobi && hlen >= 0xe4 { u16b(h, 0xf2) } else { 0 };
    let mut huff = match u16b(h, 0) {
        1 | 2 => None,
        17480 => { let (at, n) = (field(0x70), field(0x74)); if n < 2 || at + n > r.len() { return Err(damaged()); } Some(Huff::new(r.get(at), &(1..n).map(|k| r.get(at + k)).collect::<Vec<_>>())?) }
        _ => bail!("Lumen doesn't know this kind of Kindle book"),
    };
    let mut raw: Vec<u8> = vec![];
    for i in 1..=u16b(h, 8) {
        let x = r.get(i);
        let x = &x[..x.len() - tail(x, flags)];
        match &mut huff { Some(u) => raw.extend(u.unpack(x, 0)), None if u16b(h, 0) == 2 => raw.extend(unpack_palm(x)), None => raw.extend_from_slice(x) }
        if raw.len() > 200_000_000 { return Err(damaged()); }
    }
    raw.truncate(u32b(h, 4).max(1));
    // (KF8: looks and drawings come after the words)
    if newer { let f = r.get(field(0xc0)); if f.starts_with(b"FDST") && u32b(f, 8) > 0 { raw.truncate(u32b(f, 16).max(1)); } }
    if raw.is_empty() { return Err(damaged()); }

    // who and what
    let (mut title, mut author, mut cover_at) = (String::new(), String::new(), NONE);
    if mobi {
        title = text(h.get(u32b(h, 84)..u32b(h, 84) + u32b(h, 88)).unwrap_or(&[]), utf8);
        if field(0x80) != NONE && field(0x80) & 0x40 != 0 {
            let e = h.get(16 + hlen..).unwrap_or(&[]);
            let mut at = 12;
            for _ in 0..if e.starts_with(b"EXTH") { u32b(e, 8).min(1000) } else { 0 } {
                let (t, n) = (u32b(e, at), u32b(e, at + 4));
                if n < 8 { break; }
                let d = e.get(at + 8..at + n).unwrap_or(&[]);
                match t {
                    100 => { if !author.is_empty() { author += ", "; } author += &text(d, utf8); }
                    503 => title = text(d, utf8),
                    201 => cover_at = u32b(d, 0),
                    _ => {}
                }
                at += n;
            }
        }
    }
    if title.trim().is_empty() { title = text(b[..32].split(|c| *c == 0).next().unwrap_or(&[]), false).replace('_', " "); }

    // pictures: numbered from the first one
    let first = field(0x6c);
    let mut names = vec![];
    let mut images = vec![];
    if first != NONE {
        for i in first..r.len() {
            let x = r.get(i);
            if x.starts_with(b"BOUNDARY") { break; }
            names.push(picture(x).map(|e| { let n = format!("images/{}.{e}", i - first + 1); images.push((n.clone(), x.to_vec())); n }));
        }
    }
    let cover = names.get(cover_at).cloned().flatten();

    // the pieces: where each begins
    let mut cuts = vec![0usize];
    let find = |what: &[u8], from: usize| raw[from..].windows(what.len()).position(|w| w.eq_ignore_ascii_case(what)).map(|p| p + from);
    if newer {
        let mut at = 0;
        while let Some(p) = find(b"<html", at) {
            // the file's first lines go with it
            let head = raw[at..p].windows(5).rposition(|w| w == b"<?xml").map(|x| x + at).unwrap_or(p);
            cuts.push(head); at = p + 5;
        }
    } else {
        let mut at = 0;
        while let Some(p) = find(b"<mbp:pagebreak", at) { cuts.push(p); at = p + 14; }
    }
    // Anything still very long is cut before a heading, or else before a paragraph.
    let mut more = vec![];
    for (k, c) in cuts.iter().enumerate() {
        let end = cuts.get(k + 1).copied().unwrap_or(raw.len());
        let mut from = *c;
        while end - from > 120_000 {
            let near = [&b"<h1"[..], b"<h2", b"<h3"].iter().filter_map(|t| find(t, from + 20_000)).min().filter(|p| *p < from + 120_000).or_else(|| find(b"<p", from + 60_000)).filter(|p| *p < end);
            let Some(p) = near else { break };
            more.push(p); from = p;
        }
    }
    cuts.extend(more);
    cuts.sort(); cuts.dedup();

    // the contents
    let mut toc: Vec<(String, usize, String)> = vec![];
    let mut marks: Vec<(usize, String)> = vec![];
    if let Some((rows, words)) = index(&r, field(0xf4)).filter(|_| field(0xf4) != NONE) {
        // (KF8 points at a fragment; the list of those says where in the text it goes)
        let spots: Vec<usize> = if newer { index(&r, field(0xf8)).map(|f| f.0.iter().map(|x| String::from_utf8_lossy(&x.0).trim().parse().unwrap_or(NONE)).collect()).unwrap_or_default() } else { vec![] };
        for (_, t) in rows {
            let name = t.get(&3).and_then(|v| v.first()).map(|o| word(&words, *o, utf8)).unwrap_or_default();
            let at = match t.get(&6) { Some(v) if v.len() > 1 => spots.get(v[0]).copied(), _ => t.get(&1).and_then(|v| v.first()).copied() };
            let Some(at) = at.filter(|a| *a != NONE) else { continue };
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty() { continue; }
            let k = cuts.partition_point(|c| *c <= at).saturating_sub(1);
            let mark = if at > cuts[k] && raw.get(at) == Some(&b'<') { marks.push((at, format!("lumen-{at}"))); format!("lumen-{at}") } else { String::new() };
            toc.push((name, k, mark));
        }
    }

    marks.sort(); marks.dedup();
    let embed = |n: usize| n.checked_sub(1).and_then(|i| names.get(i)).cloned().flatten().unwrap_or_default();
    let old = regex::Regex::new(r#"(?i)\b(?:hi|lo)?recindex\s*=\s*["']?0*(\d+)["']?"#)?;
    let new = regex::Regex::new(r#"kindle:embed:([0-9A-Va-v]+)(?:\?[^"']*)?"#)?;
    let mut parts = vec![];
    for (k, c) in cuts.iter().enumerate() {
        let end = cuts.get(k + 1).copied().unwrap_or(raw.len());
        let mut s = String::new();
        let mut from = *c;
        for (at, m) in marks.iter().filter(|m| m.0 > *c && m.0 < end) { s += &text(&raw[from..*at], utf8); s += &format!("<a id=\"{m}\"></a>"); from = *at; }
        s += &text(&raw[from..end], utf8);
        let s = if newer { new.replace_all(&s, |m: &regex::Captures| embed(usize::from_str_radix(&m[1], 32).unwrap_or(0))).into_owned() } else { old.replace_all(&s, |m: &regex::Captures| format!("src=\"{}\"", embed(m[1].parse().unwrap_or(0)))).into_owned() };
        // (plain text without any marks: its lines are the paragraphs)
        parts.push(if !mobi && !s.contains('<') { crate::reader::text_to_html(&title, &s) } else { s });
    }
    // Pieces with nothing in them go, and the contents follow.
    let tags = regex::Regex::new(r"(?s)<head.*?</head>|<[^>]*>")?;
    let full: Vec<bool> = parts.iter().map(|p| p.to_lowercase().contains("<img") || p.to_lowercase().contains("<image") || !tags.replace_all(p, "").trim().is_empty()).collect();
    let to: Vec<usize> = (0..parts.len()).map(|i| full[..i].iter().filter(|f| **f).count()).collect();
    let mut i = 0; parts.retain(|_| { i += 1; full[i - 1] });
    if parts.is_empty() { return Err(damaged()); }
    for t in &mut toc { t.1 = to[t.1.min(to.len() - 1)].min(parts.len() - 1); }
    // No contents of its own: the headings.
    if toc.len() < 2 {
        let head = regex::Regex::new(r"(?is)<h[1-3][^>]*>(.*?)</h[1-3]>")?;
        let found: Vec<(String, usize, String)> = parts.iter().enumerate().filter_map(|(i, p)| { let t = tags.replace_all(&head.captures(p)?[1], " ").split_whitespace().collect::<Vec<_>>().join(" "); (!t.is_empty() && t.len() < 200).then_some((t, i, String::new())) }).collect();
        if found.len() > toc.len() { toc = found; }
    }
    Ok(Book { title, author, parts, toc, images, cover })
}

/// The same piece as tidy XHTML, the way an EPUB has it, so other apps can read the exported copy too.
fn tidy(html: &str) -> String {
    use scraper::{ElementRef, Html, Node};
    fn go(n: ElementRef, o: &mut String) {
        for c in n.children() {
            match c.value() {
                Node::Text(t) => o.push_str(&crate::reader::esc(&t.replace('\u{0}', ""))),
                Node::Element(e) => {
                    let (name, Some(c)) = (e.name(), ElementRef::wrap(c)) else { continue };
                    if matches!(name, "script" | "style" | "head" | "guide") { continue; }
                    let known = matches!(name, "p" | "div" | "span" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "b" | "i" | "u" | "em" | "strong" | "a" | "br" | "hr" | "img" | "ul" | "ol" | "li" | "blockquote" | "table" | "tr" | "td" | "th" | "tbody" | "thead" | "sup" | "sub" | "pre" | "code" | "small" | "section" | "figure" | "figcaption" | "svg" | "image");
                    if !known { go(c, o); continue; }
                    let (tag, src) = match name { "image" => ("img", e.attr("xlink:href").or(e.attr("href"))), "svg" => ("div", None), n => (n, e.attr("src")) };
                    o.push('<'); o.push_str(tag);
                    if let Some(id) = e.attr("id").or(e.attr("name")).filter(|i| !i.is_empty()) { o.push_str(&format!(" id=\"{}\"", crate::reader::esc(id))); }
                    if tag == "img" { o.push_str(&format!(" src=\"{}\" alt=\"\"", crate::reader::esc(src.unwrap_or_default()))); }
                    if matches!(tag, "br" | "hr" | "img") { o.push_str("/>"); continue; }
                    o.push('>'); go(c, o); o.push_str(&format!("</{tag}>"));
                }
                _ => {}
            }
        }
    }
    let d = Html::parse_document(html);
    let mut o = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title></title></head><body>");
    go(d.root_element(), &mut o);
    o.push_str("</body></html>");
    o
}

/// The EPUB copy (only for Lumen's own reader and for exporting).
pub fn to_epub(from: &Path, dest: &Path) -> Result<()> {
    let b = read(&std::fs::read(from)?)?;
    let esc = crate::reader::esc;
    let mut z = zip::ZipWriter::new(std::fs::File::create(dest)?);
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let packed = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("mimetype", stored)?;
    z.write_all(b"application/epub+zip")?;
    z.start_file("META-INF/container.xml", packed)?;
    z.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
    let (mut items, mut spine) = (String::new(), String::new());
    for (i, p) in b.parts.iter().enumerate() {
        z.start_file(format!("OEBPS/p{:04}.html", i + 1), packed)?;
        z.write_all(tidy(p).as_bytes())?;
        items += &format!("<item id=\"p{i}\" href=\"p{:04}.html\" media-type=\"application/xhtml+xml\"/>", i + 1);
        spine += &format!("<itemref idref=\"p{i}\"/>");
    }
    for (i, (n, d)) in b.images.iter().enumerate() {
        z.start_file(format!("OEBPS/{n}"), stored)?;
        z.write_all(d)?;
        let c = if b.cover.as_ref() == Some(n) { " properties=\"cover-image\"" } else { "" };
        items += &format!("<item id=\"i{i}\" href=\"{n}\" media-type=\"{}\"{c}/>", crate::reader::mime_of(n));
    }
    let nav: String = b.toc.iter().map(|(t, i, m)| format!("<li><a href=\"p{:04}.html{}\">{}</a></li>", i + 1, if m.is_empty() { String::new() } else { format!("#{m}") }, esc(t))).collect();
    z.start_file("OEBPS/nav.xhtml", packed)?;
    z.write_all(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>{t}</title></head><body><nav epub:type=\"toc\"><ol>{nav}</ol></nav></body></html>", t = esc(&b.title)).as_bytes())?;
    z.start_file("OEBPS/content.opf", packed)?;
    z.write_all(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"uid\">lumen-kindle</dc:identifier><dc:title>{}</dc:title><dc:creator>{}</dc:creator><dc:language>en</dc:language></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>{items}</manifest><spine>{spine}</spine></package>", esc(&b.title), esc(&b.author)).as_bytes())?;
    z.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    /// LUMEN_KINDLE=folder: opens every Kindle file in it and says what's inside.
    #[test]
    fn samples() {
        let Ok(d) = std::env::var("LUMEN_KINDLE") else { return };
        for f in std::fs::read_dir(d).unwrap().flatten().map(|f| f.path()) {
            match std::fs::read(&f).map_err(anyhow::Error::from).and_then(|b| super::read(&b)) {
                Ok(b) => { println!("{}: “{}” by {}, {} pieces, {} letters, {} pictures, cover {:?}, contents {:?}", f.file_name().unwrap().to_string_lossy(), b.title, b.author, b.parts.len(), b.parts.iter().map(|p| p.len()).sum::<usize>(), b.images.len(), b.cover, &b.toc[..b.toc.len().min(6)]);
                    if let Ok(o) = std::env::var("LUMEN_KINDLE_OUT") { super::to_epub(&f, &std::path::Path::new(&o).join(format!("{}.epub", f.file_stem().unwrap().to_string_lossy()))).unwrap(); } }
                Err(e) => println!("{}: {e}", f.file_name().unwrap().to_string_lossy()),
            }
        }
    }
    /// Damaged files say so; they never stop the app.
    #[test]
    fn damaged() {
        let mut b = vec![0u8; 400]; b[60..68].copy_from_slice(b"BOOKMOBI");
        assert!(super::read(&b).is_err());
        b[77] = 2; b[81] = 94; b[89] = 200; assert!(super::read(&b).is_err());
        assert!(super::read(b"nothing").is_err());
        assert_eq!(super::unpack_palm(&[b'a', b'b', b'c', 0x80, 0x18 | 1, 0xe1]), b"abcabca a".to_vec());
    }
}

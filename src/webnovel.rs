//! Web novels: the chapters on a novel's page, and the story on a chapter's page, from any site that has them as plain pages.
//! What isn't the story (menus, comments, sentences hidden between the lines) stays out; slanted and bold words, scene breaks,
//! lists, tables and drawings stay in.
use crate::books::host_of;
use anyhow::{bail, Result};
use scraper::{ElementRef, Html, Node, Selector};
use std::collections::{HashMap, HashSet};

fn sel(s: &str) -> Selector { Selector::parse(s).unwrap() }
fn clean(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }
fn text(e: ElementRef) -> String { clean(&e.text().collect::<String>()) }
fn join(base: &str, href: &str) -> String { reqwest::Url::parse(base).and_then(|b| b.join(href)).map(|u| u.to_string()).unwrap_or_else(|_| href.to_string()) }
/// A page of a novel site, politely, and with the cookies of a check you passed there.
pub async fn page(url: &str) -> Result<(String, String)> { crate::msrc::page(url).await }

const WORDS: &str = r"chapter|chap|ch|episode|ep|hoofdstuk|chapitre|kapitel|cap[ií]tulo|capitolo|глава|rozdzia[lł]|bölüm|bab|chương";
/// Is this what a chapter is called?
pub fn is_chapter_text(t: &str) -> bool {
    let t = t.trim();
    t.chars().count() < 160 && !t.is_empty() && !is_time(t) && (crate::re!(&format!(r"(?i)^(?:\W*(?:{WORDS})\b|.*\b(?:{WORDS})\b[\s.:#-]*\d|(?:prologue|epilogue|proloog|epiloog|interlude|afterword|foreword|side story)\b|.*第\s*[0-9０-９一二三四五六七八九十百千零〇]+\s*[章話话回])")).is_match(t)
        || crate::re!(r"(?i)\bchapter\b").is_match(t) || crate::re!(r"^#?\d+(?:\.\d+)?\s*(?:$|[.:)\-–—]|\s\S)").is_match(t))
}
/// "3 days ago", "May 4, 2024": when it came out, not what it's called.
fn is_time(t: &str) -> bool { crate::re!(r"(?i)^(?:\W*(?:about |over )?(?:\d+|an?)\s*(?:sec(?:ond)?|min(?:ute)?|hour|hr|day|week|month|year)s?\b.*|\d{1,4}[-/.]\d{1,2}[-/.]\d{1,4}.*|(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.? \d{1,2},? \d{4})$").is_match(t.trim()) }
/// The number of a chapter: "Vol. 2 Chapter 12.5: 3 days" is 12.5.
fn number(t: &str) -> Option<f64> {
    let n = crate::re!(&format!(r"(?i)\b(?:{WORDS})\b[\s.:#-]*(\d+(?:\.\d+)?)")).captures(t).or_else(|| crate::re!(r"第\s*(\d+)\s*[章話话回]").captures(t)).or_else(|| crate::re!(r"^\D{0,3}(\d+(?:\.\d+)?)").captures(t))?;
    n[1].parse().ok()
}

// ------------------------------------------------------------------ the novel's page

#[derive(Default, Debug)]
pub struct Index { pub title: String, pub author: String, pub cover: String, pub summary: String, pub chapters: Vec<(String, String)>, pub next: Option<String> }

/// What's on a novel's page. The chapters as they stand there; `in_order` puts them right.
pub fn index(html: &str, url: &str) -> Index {
    let doc = Html::parse_document(html);
    let meta = |k: &str| doc.select(&sel(&format!("meta[property=\"{k}\"], meta[name=\"{k}\"]"))).filter_map(|m| m.value().attr("content")).map(clean).find(|c| !c.is_empty()).unwrap_or_default();
    let host = host_of(url);
    let here = url.trim_end_matches('/');
    let tidy_url = |href: &str| { let u = join(url, href.trim()); u.split('#').next().unwrap_or("").to_string() };
    let good = |href: &str| !(href.is_empty() || href.starts_with('#') || href.to_lowercase().starts_with("javascript"));
    let mut links: Vec<(String, String)> = doc.select(&sel("a[href]")).filter_map(|a| {
        let (t, href) = (text(a), a.value().attr("href").unwrap_or(""));
        let t = if t.is_empty() { clean(a.value().attr("title").unwrap_or("")) } else { t };
        // (the numbers under a list that comes in pages)
        let to_page = t.chars().all(|c| c.is_ascii_digit()) && (crate::re!(r"(?i)[?&/]p(?:g|age)?[=/-]?\d+/?$").is_match(href) || a.ancestors().filter_map(ElementRef::wrap).take(4).any(|e| named(e).contains("pag")));
        (good(href) && !to_page && is_chapter_text(&t)).then(|| (tidy_url(href), t)).filter(|(u, _)| host_of(u) == host && u.trim_end_matches('/') != here)
    }).collect();
    // A list that says it's one, whose chapters have names of their own ("The Beginning").
    for list in doc.select(&sel("ul, ol, table, div, section, dl")) {
        let named = format!("{} {}", list.value().attr("class").unwrap_or(""), list.value().attr("id").unwrap_or("")).to_lowercase();
        if !crate::re!(r"chapter|chap-|toc\b|episode|table-of-contents").is_match(&named) || crate::re!(r"comment|recent|latest|related|nav").is_match(&named) { continue; }
        let l: Vec<(String, String)> = list.select(&sel("a[href]")).filter_map(|a| {
            let (t, href) = (text(a), a.value().attr("href").unwrap_or(""));
            (good(href) && !t.is_empty() && !is_time(&t) && t.chars().count() < 160 && !crate::re!(r"(?i)^(?:\d+|next|prev(?:ious)?|last|first|[«»‹›<>]+)$").is_match(&t)).then(|| (tidy_url(href), t)).filter(|(u, _)| host_of(u) == host && u.trim_end_matches('/') != here)
        }).collect();
        if l.len() >= 5 && l.len() > links.len() * 5 / 4 { links = l; }
    }
    // The next part of a list that comes in pages.
    let base_path = reqwest::Url::parse(url).map(|u| u.path().trim_end_matches('/').to_string()).unwrap_or_default();
    let base_path = crate::re!(r"/(?:page[/-])?\d{1,4}$").replace(&base_path, "").to_string();
    let next = doc.select(&sel("a[href], link[rel=\"next\"][href]")).find_map(|a| {
        let href = a.value().attr("href").unwrap_or("");
        let t = text(a).to_lowercase();
        let up = a.parent().and_then(ElementRef::wrap).and_then(|p| p.value().attr("class")).unwrap_or("").to_lowercase();
        let off = up.contains("disabled") || a.value().attr("class").unwrap_or("").contains("disabled");
        let says = a.value().attr("rel").is_some_and(|r| r.split_whitespace().any(|x| x == "next")) || matches!(t.as_str(), "next" | "next page" | "›" | "»" | ">" | "→" | "next »" | "next ›" | "volgende") || t.is_empty() && up.split_whitespace().any(|c| c == "next");
        if off || !says || !good(href) { return None; }
        let u = tidy_url(href);
        let p = reqwest::Url::parse(&u).ok()?;
        (host_of(&u) == host && u.trim_end_matches('/') != here && p.path().starts_with(&base_path) && (p.query().is_some_and(|q| crate::re!(r"(?i)(?:page|p|pg)=\d").is_match(q)) || crate::re!(r"/(?:page[/-])?\d{1,4}/?$").is_match(p.path()))).then_some(u)
    });
    if links.len() < 5 && next.is_none() { links.clear(); } // (a couple of "next chapter" links aren't a list)
    // The novel's name: the heading that's also in the page's own title, not the name of the site.
    let (og, page_title, site) = (meta("og:title"), doc.select(&sel("title")).next().map(text).unwrap_or_default(), meta("og:site_name"));
    let heads: Vec<String> = doc.select(&sel("h1, h2, h3.title, .novel-title, .book-title, .entry-title")).map(text).filter(|t| !t.is_empty() && *t != site && !is_chapter_text(t) && t.chars().count() < 200).collect();
    // (the site's own name is at the end of it: "The Quay - Novel Site")
    let within = |t: &str| [&og, &page_title].iter().filter_map(|p| p.to_lowercase().find(&t.to_lowercase())).min();
    let title = heads.iter().filter(|t| t.chars().count() > 1).filter_map(|t| Some((within(t)?, t))).min_by_key(|x| x.0).map(|x| x.1).or(heads.first().filter(|_| og.is_empty())).cloned().unwrap_or_else(|| short_title(if og.is_empty() { &page_title } else { &og }, &site));
    let author = [meta("author"), meta("book:author"), meta("og:novel:author"), doc.select(&sel("[itemprop=author], [property=author], a[href*=\"/author/\"], a[href*=\"/profile/\"], .author a, .author")).map(text).find(|t| !t.is_empty()).unwrap_or_default()].into_iter().find(|a| !a.is_empty() && *a != site).unwrap_or_default();
    let author = crate::re!(r"(?i)^(?:by|author|door)\s*:?\s+").replace(&author, "").chars().take(80).collect();
    let cover = meta("og:image");
    let summary = doc.select(&sel("[itemprop=description], .summary__content, .description .hidden-content, #editdescription, .desc-text")).map(text).find(|t| t.len() > 40).unwrap_or_else(|| meta("og:description"));
    Index { title, author, cover: if cover.is_empty() { cover } else { join(url, &cover) }, summary: summary.chars().take(1500).collect(), chapters: links, next }
}
/// "The Lamp | Novel Site" without the site.
fn short_title(t: &str, site: &str) -> String {
    let t = t.replace(site, "");
    let t = t.split(" | ").next().unwrap_or("").split(" - ").next().unwrap_or("").trim();
    crate::re!(r"(?i)^(?:read)\s+|\s+(?:novel|online|free)(?:\s+(?:online|free|read))*$").replace_all(t, "").trim().to_string()
}

/// From the first chapter to the last, each once. Sites put the newest five on top, turn the list around, or both.
pub fn in_order(found: Vec<(String, String)>) -> Vec<(String, String)> {
    // (one that's there twice: the place further down is the one in the list)
    let mut at: HashMap<String, usize> = HashMap::new();
    for (i, x) in found.iter().enumerate() { at.insert(x.0.trim_end_matches('/').to_string(), i); }
    let mut l: Vec<(String, String)> = found.into_iter().enumerate().filter(|(i, x)| at.get(x.0.trim_end_matches('/')) == Some(i)).map(|x| x.1).collect();
    let nums: Vec<Option<f64>> = l.iter().map(|x| number(&x.1)).collect();
    let known: Vec<f64> = nums.iter().flatten().copied().collect();
    let once = known.iter().map(|n| n.to_bits()).collect::<HashSet<_>>().len();
    if known.len() < 2 { return l; }
    let (up, down) = known.windows(2).fold((0, 0), |(u, d), w| if w[1] > w[0] { (u + 1, d) } else if w[1] < w[0] { (u, d + 1) } else { (u, d) });
    if down > up { l.reverse(); }
    // (numbers that are all different say it best; with volumes that each start at 1, the list itself does)
    if once * 20 >= l.len() * 19 {
        let mut last = f64::MIN;
        let mut k: Vec<(f64, (String, String))> = l.into_iter().map(|x| { if let Some(n) = number(&x.1) { last = n; } (last, x) }).collect();
        k.sort_by(|a, b| a.0.total_cmp(&b.0));
        l = k.into_iter().map(|x| x.1).collect();
    }
    l
}

/// The whole list, all its pages. `all`: also when the first page has nothing that `known` doesn't know.
pub async fn read_index(url: &str, known: impl Fn(&str) -> bool, all: bool) -> Result<(Index, String)> {
    let (at, html) = page(url).await?;
    let mut ix = { let html = html.clone(); let u = at.clone(); tokio::task::spawn_blocking(move || index(&html, &u)).await? };
    let mut seen: HashSet<String> = HashSet::from([url.to_string(), at]);
    let mut have: HashSet<String> = ix.chapters.iter().map(|c| c.0.clone()).collect();
    if all || ix.chapters.iter().any(|c| !known(&c.0)) {
        while let Some(n) = ix.next.take().filter(|n| seen.len() < 150 && seen.insert(n.clone())) {
            let Ok((u, h)) = page(&n).await else { break };
            let more = tokio::task::spawn_blocking(move || index(&h, &u)).await?;
            let new = more.chapters.iter().filter(|c| have.insert(c.0.clone())).count();
            ix.chapters.extend(more.chapters);
            if new == 0 { break; }
            ix.next = more.next;
        }
    }
    ix.chapters = in_order(std::mem::take(&mut ix.chapters));
    if ix.chapters.len() < 2 { ix.chapters.clear(); }
    Ok((ix, html))
}

// ------------------------------------------------------------------ a chapter

#[derive(Default, Debug)]
pub struct Chapter {
    pub title: String,
    /// The story as simple, valid XHTML: <p>, <em>, <hr/>, <img src="https…"/> and a few more.
    pub body: String,
    /// How many letters it has.
    pub long: usize,
    pub paras: usize,
    pub next: Option<String>,
}

fn named(e: ElementRef) -> String { format!("{} {}", e.value().attr("class").unwrap_or(""), e.value().attr("id").unwrap_or("")).to_lowercase() }
/// Parts of a page that are never the story.
fn beside(e: ElementRef) -> bool {
    matches!(e.value().name(), "script" | "style" | "noscript" | "iframe" | "nav" | "footer" | "header" | "aside" | "form" | "button" | "select" | "textarea" | "input" | "ins" | "svg" | "object" | "video" | "audio" | "template" | "head")
        || crate::re!(r"(?:^|[\s_-])(?:comments?|disqus|sidebar|menu|navigation|nav|navbar|pagination|breadcrumbs?|related|recommend\w*|ratings?|share|sharing|social|sharedaddy|jp-\w+|ads?|advert\w*|adsense|adsbygoogle|banner|footer|cookie\w*|popup|modal|donat\w*|chapter-nav|nav-buttons|post-meta|entry-meta|author-note-portlet-hidden|screen-reader-text)(?:$|[\s_-])").is_match(&named(e))
}
struct Seen { hidden: HashSet<String>, url: String }
impl Seen {
    /// Not on the screen in a browser either. (Sites put sentences there against copying: "this story was stolen…".)
    fn hidden(&self, e: ElementRef) -> bool {
        let v = e.value();
        v.attr("hidden").is_some() || v.attr("style").is_some_and(|s| crate::re!(r"(?i)display\s*:\s*none|visibility\s*:\s*hidden|font-size\s*:\s*0(?:px|em|;|$)|opacity\s*:\s*0(?:;|$)").is_match(s))
            || v.attr("class").is_some_and(|c| c.split_whitespace().any(|c| self.hidden.contains(c)))
    }
}
fn is_block(n: &str) -> bool { matches!(n, "html" | "body" | "p" | "div" | "section" | "article" | "main" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "ul" | "ol" | "li" | "table" | "tbody" | "thead" | "tr" | "td" | "th" | "pre" | "hr" | "figure" | "center" | "details" | "dl" | "dt" | "dd") }

/// Which part of the page is the story: every paragraph counts for what it's in, and half for what that is in.
fn story<'a>(doc: &'a Html, seen: &Seen) -> Option<ElementRef<'a>> {
    let mut points: HashMap<usize, f64> = HashMap::new();
    let key = |e: ElementRef| e.value() as *const _ as usize;
    let mut order = vec![];
    fn walk<'a>(e: ElementRef<'a>, seen: &Seen, points: &mut HashMap<usize, f64>, order: &mut Vec<ElementRef<'a>>) {
        if beside(e) || seen.hidden(e) { return; }
        order.push(e);
        let mut own = 0usize;
        for c in e.children() {
            match c.value() {
                Node::Text(t) => own += clean(t).len(),
                Node::Element(x) if !is_block(x.name()) => if let Some(i) = ElementRef::wrap(c).filter(|i| !beside(*i) && !seen.hidden(*i)) { if x.name() != "a" { own += text(i).len(); } },
                _ => if let Some(i) = ElementRef::wrap(c) { walk(i, seen, points, order); },
            }
        }
        if own < 2 { return; }
        // (a paragraph counts for what it's in, loose lines for the thing itself)
        let mut at = if matches!(e.value().name(), "p" | "li" | "blockquote" | "td" | "pre" | "h1" | "h2" | "h3" | "h4") { e.parent().and_then(ElementRef::wrap) } else { Some(e) };
        let mut part = own as f64;
        for _ in 0..3 { let Some(x) = at else { break }; *points.entry(x.value() as *const _ as usize).or_default() += part; part *= 0.55; at = x.parent().and_then(ElementRef::wrap); }
    }
    walk(doc.root_element(), seen, &mut points, &mut order);
    let best = order.iter().filter(|e| !matches!(e.value().name(), "html" | "body")).map(|e| (points.get(&key(*e)).copied().unwrap_or(0.0), *e)).fold(None::<(f64, ElementRef)>, |b, x| if b.is_none_or(|b| x.0 > b.0) { Some(x) } else { b })?;
    if best.0 > 0.0 { Some(best.1) } else { doc.select(&sel("body")).next() }
}

struct Out { html: String, line: String, long: usize, paras: usize }
impl Out {
    /// Ends the paragraph that was being filled.
    fn end(&mut self, tag: &str) {
        let l = std::mem::take(&mut self.line);
        let t = crate::re!(r"\s+").replace_all(l.trim(), " ").to_string();
        let words = crate::re!(r"<[^>]*>").replace_all(&t, "").trim().to_string();
        if words.is_empty() { if t.contains("<img") { self.html += &format!("{t}\n"); } return; }
        // A row of signs between two scenes.
        if words.chars().count() < 12 && words.chars().all(|c| "*~-–—_=#◇◆○●☆★•·. ".contains(c)) { self.html += "<hr/>\n"; return; }
        let low = words.to_lowercase();
        if words.len() < 40 && crate::re!(r"^(?:next|previous|prev|index|table of contents|toc|«|»|‹|›|<<|>>|\||\s|chapter|→|←)+$").is_match(&low) { return; }
        self.long += words.len();
        self.paras += 1;
        self.html += &format!("<{tag}>{t}</{tag}>\n");
    }
}
fn inline(e: ElementRef, seen: &Seen, out: &mut Out, tag: &str) {
    use crate::reader::esc;
    for c in e.children() {
        match c.value() {
            Node::Text(t) => out.line += &esc(&t.replace('\u{200b}', "")),
            Node::Element(x) => {
                let Some(i) = ElementRef::wrap(c) else { continue };
                if beside(i) || seen.hidden(i) { continue; }
                match x.name() {
                    "br" => out.end(tag),
                    n if is_block(n) => { out.end(tag); block(i, seen, out); }
                    "img" => {
                        let src = ["data-src", "data-lazy-src", "data-original", "src"].iter().filter_map(|k| x.attr(k)).map(str::trim).find(|s| !s.is_empty() && !s.starts_with("data:")).unwrap_or("");
                        let small = |k: &str| x.attr(k).and_then(|v| v.trim_end_matches("px").parse::<f64>().ok()).is_some_and(|v| v < 60.0);
                        let u = join(&seen.url, src);
                        if src.is_empty() || !u.starts_with("http") || small("width") || small("height") || crate::re!(r"(?i)emoji|avatar|pixel|spacer|logo|gravatar|/ads?/").is_match(&u) { continue; }
                        out.end(tag);
                        out.html += &format!("<img src=\"{}\" alt=\"{}\"/>\n", esc(&u), esc(&clean(x.attr("alt").unwrap_or(""))));
                    }
                    n => {
                        let style = x.attr("style").unwrap_or("").to_lowercase().replace(' ', "");
                        let as_tag = match n { "em" | "i" | "cite" => "em", "strong" | "b" => "strong", "sup" => "sup", "sub" => "sub", "s" | "strike" | "del" => "s", "u" => "u", _ if style.contains("font-style:italic") => "em", _ if style.contains("font-weight:bold") || style.contains("font-weight:700") => "strong", _ => "" };
                        // (one that holds paragraphs, or line ends, can't be one word in a line)
                        let whole = !i.descendants().skip(1).any(|d| matches!(d.value(), Node::Element(x) if x.name() == "br" || x.name() == "img" || is_block(x.name())));
                        if as_tag.is_empty() || !whole { inline(i, seen, out, tag); continue; }
                        let before = std::mem::take(&mut out.line);
                        inline(i, seen, out, tag);
                        let mine = std::mem::replace(&mut out.line, before);
                        if mine.trim().is_empty() { out.line += &mine; } else { out.line += &format!("<{as_tag}>{mine}</{as_tag}>"); }
                    }
                }
            }
            _ => {}
        }
    }
}
fn block(e: ElementRef, seen: &Seen, out: &mut Out) {
    if beside(e) || seen.hidden(e) { return; }
    match e.value().name() {
        "hr" => { out.end("p"); if !out.html.ends_with("<hr/>\n") && !out.html.is_empty() { out.html += "<hr/>\n"; } }
        n @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => { let _ = n; inline(e, seen, out, "h3"); out.end("h3"); }
        // (in these the whole of it is one thing, however it's built inside)
        n @ ("blockquote" | "ul" | "ol") => {
            out.end("p");
            let before = std::mem::take(&mut out.html);
            if n == "blockquote" { inline(e, seen, out, "p"); out.end("p"); } else {
                for li in e.children().filter_map(ElementRef::wrap).filter(|c| c.value().name() == "li" && !seen.hidden(*c)) { let was = std::mem::take(&mut out.html); inline(li, seen, out, "p"); out.end("p"); let it = std::mem::replace(&mut out.html, was); if !it.is_empty() { out.html += &format!("<li>{it}</li>\n"); } }
            }
            let mine = std::mem::replace(&mut out.html, before);
            if !mine.is_empty() { out.html += &format!("<{n}>{mine}</{n}>\n"); }
        }
        "table" => {
            out.end("p");
            let before = std::mem::take(&mut out.html);
            for tr in e.select(&sel("tr")) {
                let was = std::mem::take(&mut out.html);
                for td in tr.children().filter_map(ElementRef::wrap).filter(|c| matches!(c.value().name(), "td" | "th")) { let w = std::mem::take(&mut out.html); inline(td, seen, out, "p"); out.end("p"); let it = std::mem::replace(&mut out.html, w); out.html += &format!("<td>{it}</td>"); }
                let mine = std::mem::replace(&mut out.html, was);
                if mine.contains("<p>") { out.html += &format!("<tr>{mine}</tr>\n"); }
            }
            let mine = std::mem::replace(&mut out.html, before);
            if !mine.is_empty() { out.html += &format!("<table>{mine}</table>\n"); }
        }
        _ => { inline(e, seen, out, "p"); out.end("p"); }
    }
}

/// The story on a chapter's page.
pub fn chapter(html: &str, url: &str) -> Chapter {
    let doc = Html::parse_document(html);
    let css: String = doc.select(&sel("style")).map(|s| s.text().collect::<String>()).collect();
    let hidden = crate::re!(r"([^{}]+)\{([^{}]*)\}").captures_iter(&css).filter(|c| crate::re!(r"(?i)display\s*:\s*none|font-size\s*:\s*0\b|(?:^|;|\s)opacity\s*:\s*0\s*(?:;|$)|speak\s*:\s*never").is_match(&c[2]))
        .flat_map(|c| c[1].split(',').filter_map(|s| crate::re!(r"^\s*(?:p|span|div)?\.([\w-]+)\s*$").captures(s).map(|m| m[1].to_string())).collect::<Vec<_>>()).collect();
    let seen = Seen { hidden, url: url.to_string() };
    let mut out = Out { html: String::new(), line: String::new(), long: 0, paras: 0 };
    if let Some(e) = story(&doc, &seen) { inline(e, &seen, &mut out, "p"); out.end("p"); }
    // The name of the chapter.
    let page_title = doc.select(&sel("title")).next().map(text).unwrap_or_default();
    let heads: Vec<String> = doc.select(&sel(".chapter-title, .chr-title, .chr-text, .cha-tit, .entry-title, h1, h2, h3")).filter(|e| !e.ancestors().filter_map(ElementRef::wrap).any(|a| beside(a) && a.value().name() != "header")).map(text).filter(|t| !t.is_empty() && t.chars().count() < 200).collect();
    let title = heads.iter().find(|t| is_chapter_text(t)).cloned().or_else(|| page_title.split([' ', '|']).next().and_then(|_| page_title.split(" | ").flat_map(|p| p.split(" - ")).map(str::trim).find(|p| is_chapter_text(p)).map(String::from)))
        .or_else(|| heads.iter().find(|h| page_title.contains(h.as_str())).or(heads.first()).cloned()).unwrap_or(page_title);
    // (it's put above the text already)
    let first = out.html.lines().next().unwrap_or("").to_string();
    if !title.is_empty() && clean(&crate::re!(r"<[^>]*>").replace_all(&first, "")) == crate::reader::esc(&title) { out.html = out.html[first.len()..].trim_start().to_string(); }
    while let Some(r) = out.html.trim_end().strip_suffix("<hr/>") { out.html = r.trim_end().to_string(); }
    while let Some(r) = out.html.trim_start().strip_prefix("<hr/>") { out.html = r.trim_start().to_string(); }
    Chapter { title, long: out.long, paras: out.paras, next: next_of(&doc, url), body: out.html.trim_end().to_string() }
}

/// The link to the chapter after this one.
fn next_of(doc: &Html, url: &str) -> Option<String> {
    let good = |h: &str| { let l = h.trim().to_lowercase(); !(l.is_empty() || l.starts_with('#') || l.starts_with("javascript")) };
    let fits = |h: &str| Some(join(url, h.trim())).map(|u| u.split('#').next().unwrap_or("").to_string()).filter(|n| n.trim_end_matches('/') != url.trim_end_matches('/') && host_of(n) == host_of(url));
    let off = |a: ElementRef| a.value().attr("disabled").is_some() || named(a).contains("disabled");
    let by_rel = || doc.select(&sel("a[rel~=\"next\"], link[rel~=\"next\"]")).filter(|a| !off(*a)).find_map(|a| a.value().attr("href").filter(|h| good(h)).and_then(fits));
    let mut by_words = None;
    for a in doc.select(&sel("a[href]")).filter(|a| !off(*a)) {
        let t = text(a).to_lowercase();
        let t = t.trim_matches(|c: char| "›»→>[]() ".contains(c)).trim().to_string();
        let sure = t == "next chapter" || t.starts_with("next chapter") || t.ends_with("next chapter") || t == "next part" || t == "next episode" || t == "volgend hoofdstuk" || t == "下一章" || t == "次へ" || t == "次の話";
        let n = named(a);
        let maybe = t == "next" || (n.contains("next") && !n.contains("prev") && t.chars().count() < 30) || t.is_empty() && matches!(text(a).as_str(), "›" | "»" | "→" | ">");
        if !sure && !maybe { continue; }
        let Some(u) = a.value().attr("href").filter(|h| good(h)).and_then(fits) else { continue };
        if sure { return Some(u); }
        by_words.get_or_insert(u);
    }
    // (on a blog, rel="next" can be the next post of anything: words win, and else it has to look like this one, "/rain-7" after "/rain-6")
    let shape = |u: &str| crate::re!(r"\d+").replace_all(u.trim_end_matches('/'), "#").to_string();
    by_words.or_else(|| by_rel().filter(|u| shape(u) == shape(url) || is_chapter_text(&u.trim_end_matches('/').rsplit('/').next().unwrap_or("").replace(['-', '_'], " "))))
}

/// Enough story to call it a chapter?
pub fn is_story(c: &Chapter) -> bool { c.paras >= 3 && c.long > 200 || c.long > 1200 || c.body.matches("<img").count() > 2 }

pub async fn get(url: &str) -> Result<Chapter> {
    let (at, html) = page(url).await?;
    let c = tokio::task::spawn_blocking(move || chapter(&html, &at)).await?;
    if c.paras == 0 && !c.body.contains("<img") { bail!("Couldn't find the chapter's text on that page. It may only be there after signing in, or be for paying readers"); }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    const U: &str = "https://novel.site/book/1";
    fn names(l: &[(String, String)]) -> Vec<&str> { l.iter().map(|x| x.1.as_str()).collect() }

    #[test]
    fn what_a_chapter_is_called() {
        for t in ["Chapter 5", "Ch. 12: Rain", "12", "12. The door", "Vol 2 Chapter 3", "Prologue", "Episode 9", "第12章 雨", "Hoofdstuk 3", "#7 The lamp", "The Harbour - Chapter 1"] { assert!(is_chapter_text(t), "{t}"); }
        for t in ["Home", "3 days ago", "May 4, 2024", "2024-05-04", "Sign in", "About the author", "Read more", "Next", "Discord", "Chocolate", "2024 Awards winners are here and everybody can come to the show in the park on the first day of the month of May, when the weather is as nice as it has ever been before in this town"] { assert!(!is_chapter_text(t), "{t}"); }
        assert_eq!((number("Vol. 2 Chapter 12.5: 3 days"), number("7 - The 3 lamps"), number("Prologue"), number("第31章")), (Some(12.5), Some(7.0), None, Some(31.0)));
    }

    #[test]
    fn lists_in_every_order() {
        let a = |n: usize| format!("<li><a href=\"/c/{n}\">Chapter {n}</a></li>");
        // the newest three on top, then the first page of the whole list
        let html = format!("<html><head><title>The Lamp | Novel Site</title><meta property=\"og:site_name\" content=\"Novel Site\"></head><body><h1>Novel Site</h1><h2>The Lamp</h2><a href=\"/c/1\">Read Chapter 1</a><ul>{}</ul><ul>{}</ul><ul class=\"pagination\"><li class=\"active\"><a href=\"?page=1\">1</a></li><li class=\"next\"><a href=\"?page=2\">Next</a></li></ul></body></html>",
            [60, 59, 58].map(a).concat(), (1..=20).map(a).collect::<String>());
        let ix = index(&html, U);
        assert_eq!((ix.title.as_str(), ix.next.as_deref()), ("The Lamp", Some("https://novel.site/book/1?page=2")));
        let l = in_order(ix.chapters);
        assert_eq!((l.len(), l[0].1.as_str(), l[19].1.as_str(), l[22].1.as_str()), (23, "Chapter 1", "Chapter 20", "Chapter 60"));
        // (a table with the name and the day, both a link; and the site's name in the biggest letters)
        let rows: String = (1..=6).map(|n| format!("<tr><td><a href=\"/c/{n}\">{n}. Night {n}</a></td><td><a href=\"/c/{n}\">{n} days ago</a></td></tr>")).collect();
        let ix = index(&format!("<html><head><title>Read The Quay novel online - NovelFuller</title></head><body><h1>NovelFuller</h1><h3 class=\"title\">The Quay</h3><table id=\"chapters\">{rows}</table></body></html>"), U);
        assert_eq!((ix.title.as_str(), names(&in_order(ix.chapters))[5]), ("The Quay", "6. Night 6"));
        // newest first
        assert_eq!(names(&in_order((1..=6).rev().map(|n| (format!("u{n}"), format!("Chapter {n}"))).collect()))[..2], ["Chapter 1", "Chapter 2"]);
        // a prologue, and volumes that start at 1 again, stay where they are
        let vols = ["Prologue", "Chapter 1", "Chapter 2", "Chapter 3", "Interlude", "Chapter 1", "Chapter 2", "Chapter 3"];
        assert_eq!(names(&in_order(vols.iter().enumerate().map(|(i, t)| (format!("u{i}"), t.to_string())).collect())), vols);
        let l = in_order(["Epilogue", "Chapter 3", "Interlude", "Chapter 2", "Chapter 1", "Prologue"].iter().enumerate().map(|(i, t)| (format!("u{i}"), t.to_string())).collect());
        assert_eq!(names(&l), ["Prologue", "Chapter 1", "Chapter 2", "Interlude", "Chapter 3", "Epilogue"]);
        // names of their own
        let html = format!("<html><body><h1>Tales</h1><div class=\"chapter-list\">{}</div></body></html>", ["The Beginning", "Rain", "A lamp", "The quay", "Home"].iter().enumerate().map(|(i, t)| format!("<a href=\"/t/{i}\">{t}</a>")).collect::<String>());
        assert_eq!(names(&index(&html, U).chapters), ["The Beginning", "Rain", "A lamp", "The quay", "Home"]);
    }

    #[test]
    fn the_story_and_nothing_else() {
        let ch = r#"<html><head><title>Chapter 3: Rain - The Lamp | Novel Site</title><style>.cnQ1{display:none;speak:never} .x{color:red}</style></head><body><h1>The Lamp</h1><h2>Chapter 3: Rain</h2>
            <div class="nav-buttons"><a href="/c/2">Previous Chapter</a><a href="/c/4">Next <br>Chapter</a></div>
            <div class="chapter-inner"><h3>Chapter 3: Rain</h3><div><p>It was <em>dark</em>, and <span style="font-weight: bold">nobody</span> had lit the lamp in the harbour.</p>
            <p class="cnQ1">This story was stolen from another site.</p><p>She ran &amp; ran.<br>And ran.</p></div><p>* * *</p><div class="ads"><p>Buy this now, it is really very cheap and very good</p></div>
            <p><img data-src="/pic/map.jpg" src="data:image/gif;base64,x" alt="A map"></p><blockquote>A letter<br>of two lines</blockquote><table><tr><td>Name</td><td>Mara</td></tr><tr><td>Level</td><td>4</td></tr></table>
            <ul><li>One</li><li>Two</li></ul><p>The end of it, for now, she thought, and closed the door.</p><hr></div>
            <div class="comments"><p>First! This is a very long comment about the chapter that nobody will ever read, because it is as long as the chapter itself, or even longer than that.</p><p>And another one that goes on and on and on about nothing at all, for hours, until everybody has left the room.</p></div></body></html>"#;
        let c = chapter(ch, "https://novel.site/c/3");
        assert_eq!((c.title.as_str(), c.next.as_deref()), ("Chapter 3: Rain", Some("https://novel.site/c/4")));
        assert_eq!(c.body, "<p>It was <em>dark</em>, and <strong>nobody</strong> had lit the lamp in the harbour.</p>\n<p>She ran &amp; ran.</p>\n<p>And ran.</p>\n<hr/>\n<img src=\"https://novel.site/pic/map.jpg\" alt=\"A map\"/>\n<blockquote><p>A letter</p>\n<p>of two lines</p>\n</blockquote>\n<table><tr><td><p>Name</p>\n</td><td><p>Mara</p>\n</td></tr>\n<tr><td><p>Level</p>\n</td><td><p>4</p>\n</td></tr>\n</table>\n<ul><li><p>One</p>\n</li>\n<li><p>Two</p>\n</li>\n</ul>\n<p>The end of it, for now, she thought, and closed the door.</p>");
        // Lines instead of paragraphs, and a site that cuts the text in parts.
        let br = r#"<html><body><div id="menu">Home<br>List<br>More</div><div id="chr">Line one of the story<br><br>Line <em>two</em><br/>Line three<br></div></body></html>"#;
        assert_eq!(chapter(br, "https://x/1").body, "<p>Line one of the story</p>\n<p>Line <em>two</em></p>\n<p>Line three</p>");
        let parts = format!("<html><body><div class=\"wrap\"><div id=\"content\">{}</div><div><p>Copyright of the site, all rights kept.</p></div></div></body></html>", (0..4).map(|i| format!("<div class=\"part\"><p>Part {i} starts here with a sentence.</p><p>And it goes on with another one.</p></div>")).collect::<String>());
        assert_eq!(chapter(&parts, "https://x/1").paras, 8);
        assert!(!is_story(&chapter("<html><body><p>Hello</p></body></html>", "https://x/1")));
    }

    #[test]
    fn the_next_chapter() {
        let n = |b: &str| chapter(&format!("<html><body>{b}<p>Some text here</p></body></html>"), "https://x.y/c/3").next;
        assert_eq!(n(r##"<a href="/c/2">Prev</a><a class="btn" href="/c/4">Next</a>"##).as_deref(), Some("https://x.y/c/4"));
        assert_eq!(n(r##"<link rel="next" href="/blog/other"><a href="/c/4">Next Chapter »</a>"##).as_deref(), Some("https://x.y/c/4"));
        assert_eq!(n(r##"<a id="next_chap" href="/c/4"><i class="i"></i></a>"##).as_deref(), Some("https://x.y/c/4"));
        assert_eq!(n(r##"<link rel="next" href="/c/4">"##).as_deref(), Some("https://x.y/c/4"));
        for none in [r##"<link rel="next" href="/blog/other-news">"##, r##"<a class="next disabled" href="/c/4">Next</a>"##, r##"<a href="#">Next</a>"##, r##"<a href="/c/3">Next</a>"##, r##"<a href="https://other.com/c/4">Next chapter</a>"##] { assert_eq!(n(none), None, "{none}"); }
    }
}

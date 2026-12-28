//! Reading a book or novel: finding the word under a finger, marking sentences, bookmarks and notes, contents, and
//! finding words. (Opening things, pages and progress: reader.rs. What is kept: src/reading.rs of the engine.)

use crate::model;
use crate::{engine, reader::with};
use lumen::reader::Run;
use crate::{AppWindow, Block, HitRow, Meaning, ReaderState, Spot, TocRow};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, StyledText};
use std::cell::RefCell;

/// What belongs to the open book.
#[derive(Default)]
pub struct Book {
    pub blocks: Vec<(&'static str, String)>,
    pub anchors: Vec<(String, usize)>,
    /// Slanted and bold words, and links, of each block.
    pub runs: Vec<Vec<Run>>,
    /// Where you were before you followed a link: Back goes there.
    trail: Vec<(usize, usize)>,
    /// Where the footnote on the screen stands.
    foot: Option<(usize, Goto)>,
    pub toc: Vec<Value>,
    pub lang: String,
    marks: Vec<Value>,
    /// Where to go once a chapter is on the screen.
    pub goto: Option<Goto>,
    /// Where every block begins (from the top of the text), until something changes.
    tops: Option<Vec<f32>>,
    /// How far down the text the top of the screen is.
    pub y: f32,
    held: Option<Held>,
    found: Option<(usize, usize, usize)>,
    hits: Vec<Value>,
    rows: Vec<Value>,
}
#[derive(Clone)]
pub enum Goto { Mark(String), Block(usize) }
#[derive(Clone, Copy)]
struct Held { block: usize, word: (usize, usize), from: usize, to: usize, id: i64 }

thread_local! { static B: RefCell<Book> = RefCell::new(Book::default()); }
pub fn book<R>(f: impl FnOnce(&mut Book) -> R) -> R { B.with(|b| f(&mut b.borrow_mut())) }
fn state(ui: &AppWindow) -> ReaderState<'_> { ui.global::<ReaderState>() }
fn chapter() -> usize { with(|o| if o.pages.is_empty() { o.chapter } else { 0 }) }
fn is_text(ui: &AppWindow) -> bool { state(ui).get_kind() == "text" }

/// A new book: nothing of the last one stays. Its marks are read.
pub fn open(ui: &AppWindow, item: i64, info: &Value) {
    let marks = engine().map(|e| lumen::reading::marks(&e.app, item)).unwrap_or_default();
    book(|b| *b = Book { marks, toc: info["toc"].as_array().cloned().unwrap_or_default(), lang: info["lang"].as_str().unwrap_or("").into(), ..Default::default() });
    let rs = state(ui);
    rs.set_panel("".into()); rs.set_marked(false); rs.set_auto(false);
    rs.set_find_text("".into()); rs.set_find_note("".into()); rs.set_hits(ModelRc::default()); rs.set_finding(false);
}

// ---------------------------------------------------------------- where every word is on the screen

/// Pieces of a text that stay on one line: words with their commas. (Chinese and Japanese: every sign.)
fn pieces(t: &str) -> Vec<(usize, usize)> {
    let wide = |c: char| matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff00..=0xff60);
    let mut out: Vec<(usize, usize)> = vec![];
    let mut from: Option<usize> = None;
    for (i, c) in t.char_indices() {
        let end = i + c.len_utf8();
        if c.is_whitespace() { if let Some(f) = from.take() { out.push((f, i)); } continue; }
        if wide(c) { if let Some(f) = from.take() { out.push((f, i)); } out.push((i, end)); continue; }
        let f = *from.get_or_insert(i);
        if matches!(c, '-' | '–' | '—') { out.push((f, end)); from = None; }
    }
    if let Some(f) = from { out.push((f, t.len())); }
    out
}
/// A paragraph (or bytes `from` to `to` of it) as Slint's styled text.
fn styled(t: &str, runs: &[Run], from: usize, to: usize) -> StyledText {
    let o = marked(t, runs, from, to);
    StyledText::from_markdown(&o).unwrap_or_else(|e| { eprintln!("reader: {e}"); StyledText::from_plain_text(&t[from..to]) })
}
/// The same as Markdown: every piece that looks the same in its own marks. Marks only count beside some letters: an invisible
/// one (a "word joiner") helps where they wouldn't, and keeps two marks and empty lines apart.
fn marked(t: &str, runs: &[Run], from: usize, to: usize) -> String {
    const JOIN: char = '\u{2060}';
    let mut cuts: Vec<usize> = runs.iter().flat_map(|r| [r.from, r.to]).chain(t[from..to].match_indices('\n').flat_map(|(i, _)| [from + i, from + i + 1])).filter(|p| (from..to).contains(p)).chain([from, to]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut o = String::with_capacity((to - from) * 5 / 4 + 16);
    for c in cuts.windows(2) {
        let bit = &t[c[0]..c[1]];
        if bit == "\n" { if o.is_empty() || o.ends_with('\n') { o.push(JOIN); } o.push('\n'); continue; }
        let on = |k: char| runs.iter().any(|r| r.kind == k && r.from <= c[0] && r.to >= c[1]);
        let stars = if bit.trim().is_empty() { "" } else { match (on('i'), on('b')) { (true, true) => "***", (false, true) => "**", (true, false) => "*", _ => "" } };
        let link = on('a');
        if o.ends_with(['*', '>']) && !(stars.is_empty() && !link) { o.push(JOIN); }
        if link { o += "<u>"; }
        o += stars;
        if !stars.is_empty() && !bit.starts_with(char::is_alphanumeric) { o.push(JOIN); }
        o += &plain(bit);
        if !stars.is_empty() && !bit.ends_with(char::is_alphanumeric) { o.push(JOIN); }
        o += stars;
        if link { o += "</u>"; }
    }
    o
}
struct Lines<'a> { ui: &'a AppWindow, text: &'a str, runs: &'a [Run], h: bool, q: bool, w: f32, p: Vec<(usize, usize)>, known: std::cell::RefCell<std::collections::HashMap<usize, f32>> }
impl<'a> Lines<'a> {
    fn new(ui: &'a AppWindow, kind: &str, text: &'a str, runs: &'a [Run], w: f32) -> Self { Lines { ui, text, runs: if kind == "p" { runs } else { &[] }, h: kind == "h", q: kind == "quote", w, p: pieces(text), known: Default::default() } }
    /// The bottom of the line that piece `i` is on.
    fn bottom(&self, i: usize) -> f32 { *self.known.borrow_mut().entry(i).or_insert_with(|| if self.runs.is_empty() { self.ui.invoke_measure(self.text[..self.p[i].1].into(), self.h, self.q, self.w) } else { self.ui.invoke_measure_styled(styled(self.text, self.runs, 0, self.p[i].1), self.w) }) }
    fn wide(&self, from: usize, to: usize) -> f32 { if from >= to { 0.0 } else if !self.runs.is_empty() { self.ui.invoke_measure_styled_wide(styled(self.text, self.runs, from, to)) } else { self.ui.invoke_measure_wide(self.text[from..to].into(), self.h, self.q) } }
    fn first(&self, y: f32) -> usize { let (mut a, mut b) = (0, self.p.len()); while a < b { let m = (a + b) / 2; if self.bottom(m) > y + 0.5 { b = m } else { a = m + 1 } } a }
    /// The word at a place.
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        let s = self.first(y);
        if s >= self.p.len() { return None; }
        let (line, mut k) = (self.bottom(s), s);
        while k + 1 < self.p.len() && self.wide(self.p[s].0, self.p[k].1) < x && (self.bottom(k + 1) - line).abs() < 0.5 { k += 1; }
        Some(k)
    }
    /// Boxes behind a part of the text, one for each line.
    fn boxes(&self, from: usize, to: usize) -> Vec<(f32, f32, f32, f32)> {
        let mut out = vec![];
        let mut i = self.p.partition_point(|p| p.1 <= from);
        while i < self.p.len() && self.p[i].0 < to {
            let bottom = self.bottom(i);
            let s = self.first(bottom - 1.0);                       // the line's first word…
            let e = self.first(bottom).max(i + 1);                  // …and the one after its last
            let (a, b) = (self.p[s].0.max(from), self.p[e - 1].1.min(to));
            let top = if s == 0 { 0.0 } else { self.bottom(s - 1) };
            let x = self.wide(self.p[s].0, b) - self.wide(a, b);
            out.push((x, top, self.wide(a, b), bottom - top));
            i = e;
        }
        out
    }
}
fn side(ui: &AppWindow) -> f32 { let w = ui.window().size().width as f32 / ui.window().scale_factor(); ((w - 680.0) / 2.0).max(24.0) }
fn text_width(ui: &AppWindow) -> f32 { ui.window().size().width as f32 / ui.window().scale_factor() - 2.0 * side(ui) }

/// A word without its quotes and commas, with its other half ("well-known", "don't").
fn trim(t: &str, (mut a, mut b): (usize, usize)) -> (usize, usize) {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’' | '-');
    while let Some(c) = t[..a].chars().next_back().filter(|c| part(*c)) { a -= c.len_utf8(); }
    while let Some(c) = t[b..].chars().next().filter(|c| part(*c)) { b += c.len_utf8(); }
    while let Some(c) = t[a..b].chars().next().filter(|c| !c.is_alphanumeric()) { a += c.len_utf8(); }
    while let Some(c) = t[a..b].chars().next_back().filter(|c| !c.is_alphanumeric()) { b -= c.len_utf8(); }
    (a, b)
}
/// The sentence around a place.
pub fn sentence(t: &str, at: usize) -> (usize, usize) {
    const SHORT: [&str; 14] = ["mr", "mrs", "ms", "dr", "st", "prof", "sr", "jr", "vs", "etc", "no", "e.g", "i.e", "capt"];
    let c: Vec<(usize, char)> = t.char_indices().collect();
    let mut ends = vec![];
    for i in 0..c.len() {
        if !matches!(c[i].1, '.' | '!' | '?' | '…' | '。' | '！' | '？') { continue; }
        let mut k = i + 1;
        while k < c.len() && matches!(c[k].1, '.' | '!' | '?' | '…' | '"' | '”' | '’' | '\'' | ')' | '»' | '」' | '』') { k += 1; }
        let far = matches!(c[i].1, '。' | '！' | '？');
        if k < c.len() && !far {
            if !c[k].1.is_whitespace() { continue; }
            // "Mr. Hyde", "J. R. R. Tolkien", and "What?" he said: the sentence goes on
            let next = c[k..].iter().map(|x| x.1).find(|x| !x.is_whitespace());
            if next.is_some_and(|n| n.is_lowercase()) { continue; }
            if c[i].1 == '.' { let w = t[..c[i].0].rsplit(|x: char| x.is_whitespace() || matches!(x, '(' | '“' | '"')).next().unwrap_or("").to_lowercase(); if SHORT.contains(&w.as_str()) && (w != "no" || next.is_some_and(|n| n.is_ascii_digit())) || w.chars().count() == 1 && w != "i" { continue; } }
        }
        ends.push(c.get(k).map(|x| x.0).unwrap_or(t.len()));
    }
    let to = ends.iter().copied().find(|e| *e > at).unwrap_or(t.len());
    let from = ends.iter().copied().filter(|e| *e <= at).max().unwrap_or(0);
    let from = from + (t[from..].len() - t[from..].trim_start().len());
    (from.min(to), from.max(to).min(t.trim_end().len()).max(from))
}

/// Draws the colours behind the words again: marks, the held word, a found word.
pub fn paint(ui: &AppWindow) {
    if !is_text(ui) { return; }
    let (ch, w) = (chapter(), text_width(ui));
    let m = state(ui).get_blocks();
    let want: Vec<Vec<(usize, usize, i32)>> = book(|b| {
        let mut v = vec![vec![]; b.blocks.len()];
        let mut put = |block: usize, from: usize, to: usize, c: i32| if let (Some(x), Some(t)) = (v.get_mut(block), b.blocks.get(block)) { if from < to && t.1.is_char_boundary(from) && t.1.is_char_boundary(to) { x.push((from, to, c)); } };
        for k in b.marks.iter().filter(|k| k["kind"] == "mark" && k["ch"].as_u64() == Some(ch as u64)) { let n = |f: &str| k[f].as_u64().unwrap_or(0) as usize; put(n("block"), n("from"), n("to"), k["color"].as_i64().unwrap_or(0) as i32); }
        if let Some((block, from, to)) = b.found { put(block, from, to, 5); }
        if let Some(h) = b.held.filter(|h| h.id == 0) { put(h.block, h.from, h.to, 4); }
        v
    });
    for (i, l) in want.into_iter().enumerate() {
        let Some(mut r) = m.row_data(i) else { continue };
        if l.is_empty() && r.spots.row_count() == 0 { continue; }
        let ((kind, text), runs) = book(|b| (b.blocks[i].clone(), b.runs.get(i).cloned().unwrap_or_default()));
        let lines = Lines::new(ui, kind, &text, &runs, w);
        let spots: Vec<Spot> = l.into_iter().flat_map(|(a, z, color)| lines.boxes(a, z).into_iter().map(move |(x, y, w, h)| Spot { x, y, w, h, color })).collect();
        r.spots = model(spots);
        m.set_row_data(i, r);
    }
}

/// Where the blocks begin. Remembered until the text looks different.
fn tops(ui: &AppWindow) -> Vec<f32> {
    if let Some(t) = book(|b| b.tops.clone()) { return t; }
    let w = text_width(ui);
    let rows = state(ui).get_blocks();
    let gap = state(ui).get_font_size() * 0.8;
    let mut y = ui.invoke_top_inset() + 24.0;
    let mut out = vec![];
    let runs = book(|b| b.runs.clone());
    for (i, (kind, text)) in book(|b| b.blocks.clone()).iter().enumerate() {
        out.push(y);
        y += gap + match *kind { "img" => w * rows.row_data(i).map(|r| r.ratio).unwrap_or(0.6), "hr" => 24.0, "p" if runs.get(i).is_some_and(|r| !r.is_empty()) => ui.invoke_measure_styled(styled(text, &runs[i], 0, text.len()), w), k => ui.invoke_measure(text.as_str().into(), k == "h", k == "quote", w) };
    }
    book(|b| b.tops = Some(out.clone()));
    out
}
pub fn changed_shape() { book(|b| b.tops = None); }
/// The first block you can read on the screen.
fn top_block(ui: &AppWindow) -> usize {
    let y = book(|b| b.y) + ui.invoke_top_inset() + 8.0;
    tops(ui).partition_point(|t| *t <= y).saturating_sub(1)
}
fn scroll_to(ui: &AppWindow, y: f32) {
    let rs = state(ui);
    rs.set_restore_frac(-1.0);
    let y = y.max(0.0);
    rs.set_jumping(true);
    thread_local! { static LET_GO: slint::Timer = slint::Timer::default(); }
    let w = ui.as_weak();
    LET_GO.with(|t| t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(500), move || { if let Some(ui) = w.upgrade() { state(&ui).set_jumping(false); } }));
    rs.set_text_y(if (rs.get_text_y() - y).abs() < 0.005 { y + 0.01 } else { y });      // always a change, so it scrolls
}

/// A chapter is on the screen: colours, and the place that was asked for.
pub fn shown(ui: &AppWindow) {
    changed_shape();
    book(|b| b.y = 0.0);
    paint(ui);
    if let Some(g) = book(|b| b.goto.take()) { go(ui, g); } else { state(ui).set_marked(false); }
    name_part(ui);
}
fn go(ui: &AppWindow, g: Goto) {
    let t = tops(ui);
    let (at, down) = match g {
        Goto::Mark(m) => (book(|b| b.anchors.iter().find(|a| a.0 == m).map(|a| a.1)).unwrap_or(0), 0.0),
        Goto::Block(i) => (i, ui.window().size().height as f32 / ui.window().scale_factor() * 0.22),
    };
    let y = if at == 0 { 0.0 } else { t.get(at).copied().unwrap_or(0.0) - ui.invoke_top_inset() - 16.0 - down };
    scroll_to(ui, y);
}
/// To a chapter and a place in it.
fn travel(ui: &AppWindow, ch: usize, g: Goto) {
    if !is_text(ui) { if let Goto::Block(p) = g { state(ui).invoke_go(p as i32); } return; }
    if ch == chapter() { go(ui, g); paint(ui); return; }
    book(|b| b.goto = Some(g));
    with(|o| { o.chapter = ch.min(o.spine.len().saturating_sub(1)); o.restore = 0.0; });
    crate::reader::load_chapter(ui);
}

/// Scrolled: is there a bookmark on the screen, and which part of the book is this?
pub fn moved(ui: &AppWindow) {
    if is_text(ui) && state(ui).get_controls() && book(|b| !b.toc.is_empty()) { name_part(ui); }
    if !book(|b| b.marks.iter().any(|m| m["kind"] == "bookmark")) { state(ui).set_marked(false); return; }
    let on = here(ui).is_some();
    if state(ui).get_marked() != on { state(ui).set_marked(on); }
}
/// The chapter's name at the top, as the contents have it.
pub fn name_part(ui: &AppWindow) {
    if let Some(t) = current(chapter(), top_block(ui)).and_then(|i| book(|b| b.toc[i]["title"].as_str().map(String::from))) { if state(ui).get_chapter() != t.as_str() { state(ui).set_chapter(t.into()); } }
}
fn here(ui: &AppWindow) -> Option<i64> {
    let ch = chapter() as u64;
    let (a, b) = if is_text(ui) {
        let (first, t, h) = (top_block(ui), tops(ui), ui.window().size().height as f32 / ui.window().scale_factor());
        let y = book(|b| b.y);
        (first, t.partition_point(|x| *x < y + h * 0.8).max(first + 1))
    } else { let p = state(ui).get_page() as usize; (p, p + 1) };
    book(|k| k.marks.iter().find(|m| m["kind"] == "bookmark" && m["ch"].as_u64() == Some(ch) && m["block"].as_u64().is_some_and(|x| x as usize >= a && (x as usize) < b)).and_then(|m| m["id"].as_i64()))
}

// ---------------------------------------------------------------- keeping marks

fn save(m: Value) -> Value {
    let Some(e) = engine() else { return m };
    let item = with(|o| o.item);
    let new = lumen::reading::set_mark(&e.app, item, &m);
    book(|b| b.marks = lumen::reading::marks(&e.app, item));
    new
}
fn forget(id: i64) {
    let Some(e) = engine() else { return };
    let item = with(|o| o.item);
    lumen::reading::drop_mark(&e.app, item, id);
    book(|b| b.marks.retain(|m| m["id"] != id));
}
/// The name of the part of the book you're in.
fn part(ui: &AppWindow, ch: usize, block: usize) -> String {
    let i = current(ch, block);
    i.and_then(|i| book(|b| b.toc[i]["title"].as_str().map(String::from))).unwrap_or_else(|| if is_text(ui) { let c = state(ui).get_chapter().to_string(); if c.is_empty() { format!("Part {}", ch + 1) } else { c } } else { String::new() })
}
/// Which line of the contents a place belongs to.
fn current(ch: usize, block: usize) -> Option<usize> {
    book(|b| {
        let at = |t: &Value| -> Option<(usize, usize)> { let i = t["index"].as_u64()? as usize; let m = t["mark"].as_str().unwrap_or(""); Some((i, if i == ch && !m.is_empty() { b.anchors.iter().find(|a| a.0 == m).map(|a| a.1).unwrap_or(0) } else { 0 })) };
        b.toc.iter().enumerate().filter_map(|(i, t)| Some((at(t)?, i))).filter(|(p, _)| *p <= (ch, block)).max_by_key(|(p, i)| (*p, *i)).map(|x| x.1)
    })
}

// ---------------------------------------------------------------- what's on the screen

fn show_rows(ui: &AppWindow, tab: i32) {
    let rs = state(ui);
    rs.set_panel_tab(tab);
    let text = is_text(ui);
    let at = if text { current(chapter(), top_block(ui)) } else { None };
    let rows: Vec<Value> = book(|b| match tab { 0 => b.toc.clone(), 1 => b.marks.iter().filter(|m| m["kind"] == "bookmark").cloned().collect(), _ => b.marks.iter().filter(|m| m["kind"] == "mark").cloned().collect() });
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let short = |t: String, n: usize| if t.chars().count() > n { format!("{}…", t.chars().take(n).collect::<String>().trim_end()) } else { t };
    rs.set_row_here(at.unwrap_or(0) as i32);
    let out: Vec<TocRow> = rows.iter().enumerate().map(|(i, r)| match tab {
        0 => TocRow { title: s(r, "title").into(), sub: "".into(), deep: r["deep"].as_i64().unwrap_or(0) as i32, here: at == Some(i), color: -1 },
        1 if !text => TocRow { title: format!("Page {}", r["block"].as_i64().unwrap_or(0) + 1).into(), sub: "".into(), deep: 0, here: r["block"].as_i64() == Some(rs.get_page() as i64), color: -1 },
        1 => TocRow { title: s(r, "chapter").into(), sub: short(s(r, "text"), 110).into(), deep: 0, here: false, color: -1 },
        _ => { let (t, n) = (s(r, "text"), s(r, "note")); TocRow { title: if n.is_empty() { t.clone() } else { n.clone() }.into(), sub: if n.is_empty() { s(r, "chapter") } else { format!("“{}”", short(t, 160)) }.into(), deep: 0, here: false, color: r["color"].as_i64().unwrap_or(0) as i32 } }
    }).collect();
    book(|b| b.rows = rows);
    rs.set_rows(model(out));
}

/// The held words changed: their text, their mark, and the colour behind them.
fn show_held(ui: &AppWindow) {
    let rs = state(ui);
    let Some(h) = book(|b| b.held) else { return };
    let ch = chapter() as u64;
    let (text, mark) = book(|b| (b.blocks.get(h.block).map(|t| t.1[h.from..h.to].to_string()).unwrap_or_default(),
        b.marks.iter().find(|m| if h.id > 0 { m["id"] == h.id } else { m["kind"] == "mark" && m["ch"].as_u64() == Some(ch) && m["block"].as_u64() == Some(h.block as u64) && m["from"].as_u64() == Some(h.from as u64) && m["to"].as_u64() == Some(h.to as u64) }).cloned()));
    book(|b| if let Some(x) = &mut b.held { x.id = mark.as_ref().and_then(|m| m["id"].as_i64()).unwrap_or(0); });
    rs.set_w_text(text.into());
    rs.set_w_color(mark.as_ref().map(|m| m["color"].as_i64().unwrap_or(0) as i32).unwrap_or(-1));
    rs.set_w_note(mark.as_ref().and_then(|m| m["note"].as_str()).unwrap_or("").into());
    paint(ui);
}
fn look_up(ui: &AppWindow) {
    let rs = state(ui);
    let word = rs.get_w_text().to_string();
    rs.set_w_means(ModelRc::default());
    rs.set_w_none("".into());
    rs.set_w_busy(true);
    let Some(e) = engine() else { return };
    let lang = book(|b| if b.lang.is_empty() { "en".into() } else { b.lang.clone() });
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = lumen::reading::word(&e.app, &word, &lang).await;
        let _ = w.upgrade_in_event_loop(move |ui| {
            let rs = state(&ui);
            if rs.get_w_text() != word.as_str() || rs.get_panel() != "word" { return; }
            rs.set_w_busy(false);
            match r {
                Ok(l) if l.is_empty() => rs.set_w_none(format!("The dictionary doesn't know “{word}”.").into()),
                Ok(l) => {
                    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
                    let many = l.iter().any(|m| m["code"] != l[0]["code"]);
                    let rows: Vec<Meaning> = l.iter().map(|m| {
                        let means: Vec<&str> = m["means"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
                        Meaning { head: format!("{} · {}{}", s(m, "word"), s(m, "kind").to_lowercase(), if many { format!(" · {}", s(m, "lang")) } else { String::new() }).into(),
                            lines: if means.len() == 1 { means[0].to_string() } else { means.iter().enumerate().map(|(i, x)| format!("{}. {x}", i + 1)).collect::<Vec<_>>().join("\n") }.into() }
                    }).collect();
                    rs.set_w_means(model(rows));
                }
                Err(e) => rs.set_w_none(e.to_string().into()),
            }
        });
    });
}
/// Marks what's held, in a colour.
fn mark(ui: &AppWindow, color: i32, note: Option<String>) {
    let Some(h) = book(|b| b.held) else { return };
    let rs = state(ui);
    let ch = chapter();
    let m = save(json!({ "id": h.id, "kind": "mark", "ch": ch, "block": h.block, "from": h.from, "to": h.to, "text": rs.get_w_text().as_str(), "note": note.unwrap_or_else(|| rs.get_w_note().to_string()), "color": color, "chapter": part(ui, ch, h.block) }));
    book(|b| if let Some(x) = &mut b.held { x.id = m["id"].as_i64().unwrap_or(0); });
    show_held(ui);
}

pub fn close_panel(ui: &AppWindow) {
    let rs = state(ui);
    let was = rs.get_panel();
    // (typed, and left with Back: it's kept)
    if was == "note" && rs.get_w_draft() != rs.get_w_note() { let t = rs.get_w_draft().trim().to_string(); mark(ui, rs.get_w_color().max(0), Some(t)); crate::toast(ui.as_weak(), "Note saved".into()); }
    rs.set_panel(if was == "note" { "word" } else { "" }.into());
    if was != "note" { book(|b| b.held = None); paint(ui); }
    ui.invoke_focus_keys();
}
/// Back: is something of this open? Or did you follow a link: then back to where you were.
pub fn back(ui: &AppWindow) -> bool {
    if !state(ui).get_panel().is_empty() { close_panel(ui); return true; }
    let Some((ch, block)) = book(|b| b.trail.pop()) else { return false };
    travel(ui, ch, Goto::Block(block));
    true
}

// ---------------------------------------------------------------- links and footnotes

/// The link under a finger. A footnote's number is tiny, so near it counts too.
fn link_at(ui: &AppWindow, kind: &str, text: &str, runs: &[Run], x: f32, y: f32) -> Option<Run> {
    if !runs.iter().any(|r| r.kind == 'a') { return None; }
    let l = Lines::new(ui, kind, text, runs, text_width(ui));
    runs.iter().filter(|r| r.kind == 'a').filter_map(|r| {
        let far = l.boxes(r.from, r.to).into_iter().map(|(bx, by, bw, bh)| ((bx - x).max(x - bx - bw).max(0.0), (by - y).max(y - by - bh).max(0.0))).map(|(dx, dy)| dx.hypot(dy)).fold(f32::MAX, f32::min);
        (far <= if r.to - r.from < 12 { 16.0 } else { 3.0 }).then(|| (far, r.clone()))
    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
}
fn follow(ui: &AppWindow, r: &Run, text: &str) {
    let href = r.href.clone();
    if href.starts_with("http://") || href.starts_with("https://") {
        let host = href.split('/').nth(2).unwrap_or("").trim_start_matches("www.").to_string();
        return crate::toast_with(ui.as_weak(), format!("A link to {host}"), "Open", move |_| crate::jvm::open_url(&href));
    }
    if href.contains(':') { return; }
    let Some(e) = engine() else { return };
    let words = text[r.from..r.to].to_string();
    // "12", "[3]", "*", "¹²": a footnote, shown over the page. (At the start of a line it's the way back from one.)
    let bare: String = words.chars().filter(|c| !matches!(c, '[' | ']' | '(' | ')' | '.' | ' ')).collect();
    let foot = r.from > 0 && bare.chars().count() <= 4 && bare.chars().all(|c| c.is_ascii_digit() || matches!(c, '*' | '†' | '‡' | '§' | 'ⁿ' | '⁰'..='⁹' | '¹' | '²' | '³') || bare.chars().count() == 1 && c.is_ascii_lowercase());
    let (item, gen, ch, spine) = with(|o| (o.item, o.gen, o.chapter, o.spine.clone()));
    let w = ui.as_weak();
    crate::rt().spawn_blocking(move || {
        let to = e.app.db.item(item).and_then(|i| lumen::reader::place(std::path::Path::new(&i.file), &i.title, &spine, spine.get(ch)?, &href));
        let _ = w.upgrade_in_event_loop(move |ui| {
            if with(|o| o.gen) != gen { return; }
            let Some((to, mark, note)) = to else { return crate::toast(ui.as_weak(), "That link goes nowhere in this book".into()) };
            let goto = if mark.is_empty() { Goto::Block(0) } else { Goto::Mark(mark) };
            if foot && !note.is_empty() {
                book(|b| b.foot = Some((to, goto)));
                let rs = state(&ui);
                rs.set_controls(false);
                rs.set_foot(note.as_str().into());
                rs.set_panel("footnote".into());
                return;
            }
            jump(&ui, to, goto);
        });
    });
}
/// To where a link goes; Back brings you to where you are now.
fn jump(ui: &AppWindow, ch: usize, g: Goto) {
    let now = (chapter(), top_block(ui));
    book(|b| { if b.trail.last().is_some_and(|t| t.0 == ch && ch != now.0) { b.trail.pop(); } else { b.trail.push(now); if b.trail.len() > 30 { b.trail.remove(0); } } });
    travel(ui, ch, g);
}

/// "a*b" as it is, whatever it means to a markup.
/// As Markdown that means just these letters.
pub fn plain(t: &str) -> String { t.chars().flat_map(|c| if c.is_ascii_punctuation() { vec!['\\', c] } else { vec![c] }).collect() }

fn find(ui: &AppWindow, what: String) {
    let what = what.trim().to_string();
    let rs = state(ui);
    if what.is_empty() { return; }
    let Some(e) = engine() else { return };
    ui.invoke_focus_keys();
    rs.set_finding(true); rs.set_find_note("".into()); rs.set_hits(ModelRc::default());
    let (item, gen) = with(|o| (o.item, o.gen));
    let ink = { let c = ui.global::<crate::Theme>().get_primary(); format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue()) };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let q: String = what.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        let r = e.call("GET", &format!("/api/read/item/{item}/find?q={q}"), None).await;
        let _ = w.upgrade_in_event_loop(move |ui| {
            if with(|o| o.gen) != gen { return; }
            let rs = state(&ui);
            rs.set_finding(false);
            let l = match r { Ok(v) => v.as_array().cloned().unwrap_or_default(), Err(e) => { rs.set_find_note(format!("Couldn't look: {}", crate::manga::plain(&e.to_string())).into()); return; } };
            rs.set_find_note(match l.len() { 0 => format!("“{what}” isn't in this book."), 1 => "Once".into(), 300 => "The first 300 places".into(), n => format!("{n} times") }.into());
            let s = |v: &Value, k: &str| plain(v[k].as_str().unwrap_or(""));
            let rows: Vec<HitRow> = l.iter().map(|h| HitRow {
                chapter: h["chapter"].as_str().unwrap_or("").into(),
                text: slint::StyledText::from_markdown(&format!("{}<font color=\"{ink}\">{}</font>{}", s(h, "before"), s(h, "hit"), s(h, "after"))).unwrap_or_else(|_| slint::StyledText::from_plain_text(h["hit"].as_str().unwrap_or(""))),
            }).collect();
            book(|b| b.hits = l);
            rs.set_hits(model(rows));
        });
    });
}

pub fn wire(ui: &AppWindow) {
    let rs = ui.global::<ReaderState>();
    macro_rules! on { ($f:ident, |$u:ident $(, $a:ident)*| $b:expr) => { { let w = ui.as_weak(); rs.$f(move |$($a),*| { if let Some(ui) = w.upgrade() { let $u = &ui; $b } }); } } }
    on!(on_held, |ui, i, x, y| {
        let i = i.max(0) as usize;
        let Some((kind, text)) = book(|b| b.blocks.get(i).cloned()) else { return };
        let runs = book(|b| b.runs.get(i).cloned().unwrap_or_default());
        let word = { let l = Lines::new(ui, kind, &text, &runs, text_width(ui)); let Some(k) = l.at(x, y) else { return }; trim(&text, l.p[k]) };
        if word.0 >= word.1 { return; }
        book(|b| { b.held = Some(Held { block: i, word, from: word.0, to: word.1, id: 0 }); b.found = None; });
        let rs = state(ui);
        rs.set_controls(false);
        rs.set_w_range(0);
        rs.set_panel("word".into());
        show_held(ui);
        // The word would be under the sheet: the page goes up a little.
        let (screen, y0) = (ui.window().size().height as f32 / ui.window().scale_factor(), book(|b| b.y));
        let at = tops(ui).get(i).copied().unwrap_or(0.0) + y - y0;
        if at > screen * 0.34 { scroll_to(ui, y0 + at - screen * 0.28); }
        look_up(ui);
    });
    on!(on_tapped, |ui, i, x, y| {
        let rs = state(ui);
        // On a marked sentence: that one. Else the menus.
        if let Some((kind, text)) = usize::try_from(i).ok().and_then(|i| book(|b| b.blocks.get(i).cloned())) {
            let runs = book(|b| b.runs.get(i as usize).cloned().unwrap_or_default());
            if let Some(r) = link_at(ui, kind, &text, &runs, x, y) { return follow(ui, &r, &text); }
            let ch = chapter() as u64;
            let mine: Vec<Value> = book(|b| b.marks.iter().filter(|m| m["kind"] == "mark" && m["ch"].as_u64() == Some(ch) && m["block"].as_i64() == Some(i as i64)).cloned().collect());
            if !mine.is_empty() {
                let l = Lines::new(ui, kind, &text, &runs, text_width(ui));
                let n = |m: &Value, k: &str| m[k].as_u64().unwrap_or(0) as usize;
                if let Some(m) = mine.iter().find(|m| n(m, "to") <= text.len() && l.boxes(n(m, "from"), n(m, "to")).iter().any(|r| x >= r.0 - 4.0 && x <= r.0 + r.2 + 4.0 && y >= r.1 && y <= r.1 + r.3)) {
                    let (from, to) = (n(m, "from"), n(m, "to"));
                    let range = if from == 0 && to == text.len() { 2 } else if text[from..to].contains(' ') { 1 } else { 0 };
                    book(|b| b.held = Some(Held { block: i as usize, word: trim(&text, (from, text[from..].find(' ').map(|p| p + from).unwrap_or(to).min(to))), from, to, id: m["id"].as_i64().unwrap_or(0) }));
                    rs.set_w_range(range);
                    rs.set_panel("word".into());
                    show_held(ui);
                    if range == 0 { look_up(ui); }
                    return;
                }
            }
        }
        rs.set_controls(!rs.get_controls());
        if rs.get_controls() && is_text(ui) { name_part(ui); }
    });
    on!(on_pick_range, |ui, r| {
        let Some(h) = book(|b| b.held) else { return };
        let Some(text) = book(|b| b.blocks.get(h.block).map(|t| t.1.clone())) else { return };
        let (from, to) = match r { 0 => h.word, 1 => sentence(&text, h.word.0), _ => (0, text.len()) };
        // A mark that is there already gets longer or shorter with it.
        book(|b| if let Some(x) = &mut b.held { x.from = from; x.to = to; });
        state(ui).set_w_range(r);
        if h.id > 0 { let (c, n) = (state(ui).get_w_color(), state(ui).get_w_note().to_string()); state(ui).set_w_text(text[from..to].into()); mark(ui, c.max(0), Some(n)); } else { show_held(ui); }
        if r == 0 { look_up(ui); }
    });
    on!(on_pick_color, |ui, c| {
        let Some(h) = book(|b| b.held) else { return };
        if c < 0 || c == state(ui).get_w_color() { if h.id > 0 { forget(h.id); } book(|b| if let Some(x) = &mut b.held { x.id = 0; }); show_held(ui); return; }
        mark(ui, c, None);
    });
    on!(on_save_note, |ui, t| {
        let c = state(ui).get_w_color().max(0);
        mark(ui, c, Some(t.trim().to_string()));
        let note = state(ui).get_w_note();
        state(ui).set_w_draft(note);
        close_panel(ui);
    });
    on!(on_copy_it, |ui| { crate::jvm::set_clipboard(&state(ui).get_w_text()); crate::toast(ui.as_weak(), "Copied".into()); close_panel(ui); });
    on!(on_find_it, |ui| { let t = state(ui).get_w_text(); book(|b| b.held = None); paint(ui); state(ui).set_find_text(t.clone()); state(ui).set_panel("find".into()); find(ui, t.to_string()); });
    on!(on_close_panel, |ui| close_panel(ui));
    on!(on_go_foot, |ui| { let Some((ch, g)) = book(|b| b.foot.take()) else { return }; close_panel(ui); jump(ui, ch, g); });
    on!(on_show_panel, |ui, p| {
        let rs = state(ui);
        if p == "contents" { let text = is_text(ui); let tab = if !text { 1 } else if rs.get_panel_tab() == 0 && book(|b| b.toc.is_empty()) { 0 } else { rs.get_panel_tab() }; show_rows(ui, tab); }
        rs.set_panel(p);
    });
    on!(on_show_tab, |ui, t| show_rows(ui, t));
    on!(on_open_row, |ui, i| {
        let (tab, Some(r)) = (state(ui).get_panel_tab(), book(|b| b.rows.get(i as usize).cloned())) else { return };
        let n = |k: &str| r[k].as_u64().unwrap_or(0) as usize;
        close_panel(ui);
        state(ui).set_controls(false);
        match tab {
            0 => { let m = r["mark"].as_str().unwrap_or("").to_string(); travel(ui, n("index"), if m.is_empty() { Goto::Block(0) } else { Goto::Mark(m) }); }
            _ => travel(ui, n("ch"), Goto::Block(n("block"))),
        }
    });
    on!(on_remove_row, |ui, i| {
        let (tab, Some(r)) = (state(ui).get_panel_tab(), book(|b| b.rows.get(i as usize).cloned())) else { return };
        forget(r["id"].as_i64().unwrap_or(0));
        show_rows(ui, tab); paint(ui); moved(ui);
        crate::toast_with(ui.as_weak(), if tab == 1 { "Bookmark removed" } else { "Mark removed" }.into(), "Undo", move |ui| { save(r); show_rows(ui, tab); paint(ui); moved(ui); });
    });
    on!(on_toggle_bookmark, |ui| {
        if let Some(id) = here(ui) { forget(id); state(ui).set_marked(false); return; }
        let ch = chapter();
        let block = if is_text(ui) { top_block(ui) } else { state(ui).get_page() as usize };
        let text: String = if is_text(ui) { book(|b| b.blocks.iter().skip(block).find(|t| !t.1.is_empty() && !matches!(t.0, "img" | "hr")).map(|t| t.1.chars().take(200).collect()).unwrap_or_default()) } else { String::new() };
        save(json!({ "kind": "bookmark", "ch": ch, "block": block, "text": text, "chapter": part(ui, ch, block) }));
        state(ui).set_marked(true);
    });
    on!(on_share_notes, |ui| {
        let mut t = format!("{}\n", state(ui).get_title());
        let mut last = String::new();
        for m in book(|b| b.rows.clone()) {
            let s = |k: &str| m[k].as_str().unwrap_or("").to_string();
            if s("chapter") != last { last = s("chapter"); t += &format!("\n{last}\n"); }
            t += &format!("\n“{}”\n", s("text"));
            if !s("note").is_empty() { t += &format!("{}\n", s("note")); }
        }
        if !crate::jvm::share_text(&t) { crate::jvm::set_clipboard(&t); crate::toast(ui.as_weak(), "Copied your notes".into()); }
    });
    on!(on_find, |ui, t| find(ui, t.to_string()));
    on!(on_open_hit, |ui, i| {
        let Some(h) = book(|b| b.hits.get(i as usize).cloned()) else { return };
        let n = |k: &str| h[k].as_u64().unwrap_or(0) as usize;
        close_panel(ui);
        state(ui).set_controls(false);
        book(|b| b.found = Some((n("block"), n("from"), n("to"))));
        travel(ui, n("ch"), Goto::Block(n("block")));
    });
    on!(on_seek, |ui, f| {
        let rs = state(ui);
        if rs.get_kind() == "text" { let view = ui.window().size().height as f32 / ui.window().scale_factor(); let h = with(|o| o.height); scroll_to(ui, f * (h - view).max(0.0)); }
        else if rs.get_mode() == "webtoon" { crate::reader::strip_to(ui, f); }
        else { let n = rs.get_pages().row_count(); crate::reader::jump_to(ui, (f * n.saturating_sub(1) as f32).round() as usize); }
    });
}

/// Empty rows for a chapter's blocks.
pub fn row(kind: &str, text: &str, runs: &[Run]) -> Block { let has_style = kind == "p" && !runs.is_empty(); Block { has_style, styled: if has_style { styled(text, runs, 0, text.len()) } else { Default::default() }, kind: kind.into(), text: if kind == "img" { "".into() } else { text.into() }, image: Default::default(), has_image: false, ratio: 0.6, spots: ModelRc::default() } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slanted_words_as_markdown() {
        let r = |kind, from, to| Run { kind, from, to, href: String::new() };
        let m = |t: &str, runs: &[Run]| marked(t, runs, 0, t.len()).replace('\u{2060}', "~");
        assert_eq!(m("She was so*", &[r('i', 4, 7)]), "She *was* so\\*");
        assert_eq!(m("all of it", &[r('i', 0, 9), r('i', 4, 6), r('b', 7, 9)]), "*all ~*~*of* ***it***");
        assert_eq!(m("“Go,” x\n\ny", &[r('i', 0, 9), r('a', 10, 11)]), "*~“Go\\,”~* <u>x</u>\n~\ny");
        assert!(StyledText::from_markdown(&marked("“Go,” he [said]\n\n<and>", &[r('i', 0, 9), r('a', 12, 18)], 0, 24)).is_ok());
    }
    #[test]
    fn words_and_sentences() {
        let t = "“Mr. Hyde,” she said. “Is it well-known? I don’t think so…” He left";
        let s = |at: &str| { let (a, b) = sentence(t, t.find(at).unwrap()); &t[a..b] };
        assert_eq!(s("Hyde"), "“Mr. Hyde,” she said.");
        assert_eq!(s("known"), "“Is it well-known?");
        assert_eq!(s("think"), "I don’t think so…”");
        assert_eq!(s("left"), "He left");
        let w = |at: &str| { let i = t.find(at).unwrap(); let p = pieces(t).into_iter().find(|p| p.0 <= i && i < p.1).unwrap(); let (a, b) = trim(t, p); &t[a..b] };
        assert_eq!((w("Hyde"), w("known"), w("don"), w("so…")), ("Hyde", "well-known", "don’t", "so"));
        assert_eq!(pieces("一二 three—four"), vec![(0, 3), (3, 6), (7, 15), (15, 19)]);
    }
}

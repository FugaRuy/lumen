//! The reader: manga chapters and comics (pages from the engine, online or downloaded), EPUB books,
//! web novels and text. Pages load just ahead of where you are and are dropped behind you, so long
//! chapters don't fill the phone's memory. Progress is saved as you read.

use crate::{AppWindow, Block, PageImg, ReaderState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// What's open.
#[derive(Default, Clone)]
struct Open {
    item: i64,
    manga: i64,          // series (manga source id) for reading mode, 0 for books
    pages: Vec<String>,  // image paths (engine) for images
    prev: Option<i64>,
    next: Option<i64>,
    // text
    base: String,        // "/api/read/item/{id}/f/"
    spine: Vec<String>,
    chapter: usize,
    restore: f64,        // fraction to scroll to after load
    // loaded page images (index → loaded)
    loaded: Vec<bool>,
    width_px: u32,
    gen: u64,
    last_saved: f64,
}

thread_local! {
    static O: RefCell<Open> = RefCell::new(Open::default());
}

fn engine() -> Option<Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn with<R>(f: impl FnOnce(&mut Open) -> R) -> R { O.with(|o| f(&mut o.borrow_mut())) }

/// Opens a library item to read (manga chapter, comic, book, novel).
pub fn open(ui: &AppWindow, item: i64) {
    let Some(engine) = engine() else { return };
    let Some(it) = engine.app.db.item(item) else { return };
    let rs = ui.global::<ReaderState>();
    let gen = with(|o| { o.gen += 1; o.gen });
    CURRENT.store(gen, std::sync::atomic::Ordering::Relaxed);
    let width_px = (ui.window().size().width.max(720)).min(1600);
    with(|o| { *o = Open { item, gen, width_px, manga: it.source_id.unwrap_or(0), ..Default::default() }; });
    rs.set_open(true);
    rs.set_loading(true);
    rs.set_error("".into());
    rs.set_check("".into());
    rs.set_controls(false);
    rs.set_settings_open(false);
    rs.set_pages(ModelRc::default());
    rs.set_blocks(ModelRc::default());
    rs.set_page(0);
    rs.set_zoom(1.0);
    rs.set_scroll(0.0);
    rs.set_restore_frac(-1.0);
    // A book on its own: its shelf ("Books") says nothing.
    let alone = it.section != "manga" && it.source_id.and_then(|s| engine.app.db.source(s)).is_none_or(|s| s.url.starts_with("lumen:"));
    rs.set_chapter(if alone { "".into() } else { it.title.as_str().into() });
    rs.set_title(if alone { it.title.as_str() } else { it.source_title.as_str() }.into());
    let look = crate::settings::local();
    rs.set_font_size(look["reader_font"].as_f64().unwrap_or(18.0) as f32);
    rs.set_theme(look["reader_theme"].as_i64().unwrap_or(0) as i32);
    crate::jvm::immersive(true);
    crate::jvm::keep_screen_on(true);
    let w = ui.as_weak();
    let saved = it.section == "manga" || it.status == "done";
    rs.set_waiting(if saved { "".into() } else { format!("Getting “{}”…", it.title).into() });
    crate::rt().spawn(async move {
        // A book or a novel's chapter that isn't on the phone yet: it's saved first, and opens by itself.
        if !saved {
            if let Err(why) = fetch(&engine, item, gen).await {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    if with(|o| o.gen) != gen { return; }
                    let rs = ui.global::<ReaderState>();
                    let (words, check) = crate::check::split(&why);
                    rs.set_loading(false); rs.set_waiting("".into()); rs.set_error(words.into()); rs.set_check(check.unwrap_or_default().into());
                });
                return;
            }
        }
        let r = if it.section == "manga" {
            engine.call("GET", &format!("/api/manga/chapter/{item}/pages"), None).await
        } else {
            engine.call("GET", &format!("/api/read/item/{item}/info"), None).await
        };
        let mode = if it.section == "manga" {
            engine.call("GET", &format!("/api/manga/m/{}", it.source_id.unwrap_or(0)), None).await.ok()
                .and_then(|m| m["reader"]["mode"].as_str().map(String::from))
        } else { None };
        if it.section == "manga" { let _ = engine.call("POST", &format!("/api/manga/chapter/{item}/opened"), None).await; }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            if with(|o| o.gen) != gen { return; }
            let rs = ui.global::<ReaderState>();
            rs.set_waiting("".into());
            let v = match r {
                Ok(v) => v,
                Err(e) => { rs.set_loading(false); let (words, check) = crate::check::split(&e.to_string()); rs.set_error(words.into()); rs.set_check(check.unwrap_or_default().into()); return; }
            };
            if let Some(t) = v["manga"]["title"].as_str() { rs.set_title(t.into()); }
            let prev = v["prev"]["id"].as_i64();
            let next = v["next"]["id"].as_i64();
            with(|o| { o.prev = prev; o.next = next; });
            rs.set_has_prev(prev.is_some());
            rs.set_has_next(next.is_some());
            match v["type"].as_str().unwrap_or("") {
                "images" => {
                    let pages: Vec<String> = if let Some(p) = v["pages"].as_array() {
                        p.iter().filter_map(|x| x.as_str().map(String::from)).collect()
                    } else {
                        let n = v["pages"].as_array().map(|a| a.len()).unwrap_or(0);
                        (0..n).map(|i| format!("/api/read/item/{item}/page/{i}")).collect()
                    };
                    // comics from the book side list page names; their images come from /page/n
                    let pages: Vec<String> = if it.section != "manga" { (0..pages.len()).map(|i| format!("/api/read/item/{item}/page/{i}")).collect() } else { pages };
                    if pages.is_empty() { rs.set_loading(false); rs.set_error("This chapter has no pages".into()); return; }
                    let n = pages.len();
                    let start = if it.watched { 0 } else { (it.position as usize).min(n - 1) };
                    with(|o| { o.pages = pages; o.loaded = vec![false; n]; });
                    rs.set_kind("images".into());
                    let m = mode.unwrap_or_else(|| guess_mode(&it.source_title));
                    rs.set_mode(m.as_str().into());
                    rs.set_pages(ModelRc::from(Rc::new(VecModel::from(vec![PageImg { image: Default::default(), has_image: false, ratio: 1.45, failed: false }; n]))));
                    rs.set_page(start as i32);
                    rs.set_jump_y(0.0);
                    rs.set_loading(false);
                    if m == "webtoon" && start > 0 { jump_to(&ui, start); }
                    load_around(&ui, start);
                }
                "epub" | "html" => {
                    let spine: Vec<String> = v["spine"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
                    if spine.is_empty() { rs.set_loading(false); rs.set_error("This book has no chapters".into()); return; }
                    let (ch, frac) = if it.watched { (0, 0.0) } else { (it.position.floor() as usize, it.position.fract()) };
                    with(|o| { o.spine = spine.clone(); o.base = format!("/api/read/item/{item}/f/"); o.chapter = ch.min(spine.len() - 1); o.restore = frac; });
                    rs.set_kind("text".into());
                    load_chapter(&ui);
                }
                "pdf" => { rs.set_loading(false); rs.set_error("This PDF can't be shown here. Open it with a PDF app.".into()); }
                "audio" => { rs.set_open(false); crate::music::play_ids(&ui, vec![item], 0, false); }
                t => { rs.set_loading(false); rs.set_error(format!("Lumen can't open this ({t})").into()); }
            }
        });
    });
}

/// Which opening is the current one, for tasks that wait outside the window's thread.
static CURRENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Saves one book or chapter on the phone and waits until it's there. Goes on in Downloads when you leave.
async fn fetch(engine: &lumen::Embedded, item: i64, gen: u64) -> Result<(), String> {
    engine.call("POST", "/api/read/download", Some(json!({ "ids": [item], "now": true }))).await.map_err(|e| e.to_string())?;
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        if CURRENT.load(std::sync::atomic::Ordering::Relaxed) != gen { return Err(String::new()); }
        match engine.app.db.item(item) {
            Some(i) if i.status == "done" => return Ok(()),
            Some(i) if i.status == "error" => return Err(if i.error.is_empty() { "It couldn't be downloaded".into() } else { i.error }),
            Some(i) if i.status == "paused" => return Err("Its download is paused. Go on with it in Downloads".into()),
            Some(_) => {}
            None => return Err("It isn't in your library any more".into()),
        }
    }
}

/// Webtoon: scroll so page `p` is at the top.
fn jump_to(ui: &AppWindow, p: usize) {
    let rs = ui.global::<ReaderState>();
    let width = ui.window().size().width as f32 / ui.window().scale_factor();
    let m = rs.get_pages();
    let y: f32 = (0..p.min(m.row_count())).map(|i| width * m.row_data(i).map(|x| x.ratio).unwrap_or(1.45)).sum();
    rs.set_jump_y(y + 0.01 * (p as f32 % 2.0)); // always a change, so it scrolls
}

/// Webtoon for Korean/Chinese-looking titles is a guess the user can change; default left-to-right.
fn guess_mode(_title: &str) -> String { "ltr".into() }

/// Loads pages near `at` and drops far ones.
fn load_around(ui: &AppWindow, at: usize) {
    let Some(engine) = engine() else { return };
    let (pages, gen, width, webtoon) = with(|o| (o.pages.clone(), o.gen, o.width_px, false));
    let _ = webtoon;
    let n = pages.len();
    let want: Vec<usize> = (at.saturating_sub(2)..(at + 6).min(n)).collect();
    let rs = ui.global::<ReaderState>();
    let model = rs.get_pages();
    // drop far pages
    for i in 0..n {
        if (i + 4 < at || i > at + 8) && with(|o| o.loaded.get(i).copied().unwrap_or(false)) {
            if let Some(mut p) = model.row_data(i) { p.image = Default::default(); p.has_image = false; model.set_row_data(i, p); }
            with(|o| o.loaded[i] = false);
        }
    }
    let todo: Vec<usize> = want.into_iter().filter(|i| !with(|o| o.loaded.get(*i).copied().unwrap_or(true))).collect();
    for i in &todo { with(|o| o.loaded[*i] = true); }
    // nearest first
    let mut todo = todo;
    todo.sort_by_key(|i| (*i as i64 - at as i64).abs());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        for i in todo {
            let path = pages[i].clone();
            let px = match engine.bytes(&path).await {
                Ok(b) => tokio::task::spawn_blocking(move || decode_page(&b, width)).await.ok().flatten(),
                Err(_) => None,
            };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if with(|o| o.gen) != gen { return; }
                let m = ui.global::<ReaderState>().get_pages();
                let Some(mut p) = m.row_data(i) else { return };
                match px {
                    Some((pix, ratio)) => { p.image = pix.to_image(); p.has_image = true; p.ratio = ratio; p.failed = false; }
                    None => { p.failed = true; with(|o| o.loaded[i] = false); }
                }
                m.set_row_data(i, p);
            });
        }
    });
}

/// Decodes a page at the screen's width (keeping its shape); very tall strips are capped.
fn decode_page(b: &[u8], width: u32) -> Option<(crate::images::Pixels, f32)> {
    let img = image::load_from_memory(b).ok()?;
    let (w0, h0) = (img.width().max(1), img.height().max(1));
    let ratio = h0 as f32 / w0 as f32;
    let tw = w0.min(width);
    let th = ((tw as f32 * ratio) as u32).clamp(1, 8192); // what the graphics chip of a simple phone still shows
    let img = if tw != w0 { img.resize_exact(tw, th, image::imageops::FilterType::Triangle) } else { img };
    let rgba = img.to_rgba8();
    Some((crate::images::Pixels { w: rgba.width(), h: rgba.height(), rgba: Arc::new(rgba.into_raw()) }, ratio))
}

fn save_progress(position: f64, duration: f64, watched: bool) {
    let Some(engine) = engine() else { return };
    let item = with(|o| o.item);
    crate::rt().spawn(async move {
        let _ = engine.call("POST", &format!("/api/items/{item}/progress"), Some(json!({ "position": position, "duration": duration, "watched": if watched { Some(true) } else { None } }))).await;
    });
}

// ---------------------------------------------------------------- text

fn load_chapter(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let (path, gen, ch, n, base, width) = with(|o| (format!("{}{}", o.base, o.spine[o.chapter]), o.gen, o.chapter, o.spine.len(), o.base.clone(), o.width_px));
    let rs = ui.global::<ReaderState>();
    rs.set_loading(true);
    rs.set_has_prev(ch > 0 || with(|o| o.prev.is_some()));
    rs.set_has_next(ch + 1 < n || with(|o| o.next.is_some()));
    let w = ui.as_weak();
    let chapter_dir = path.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
    crate::rt().spawn(async move {
        let html = engine.bytes(&path).await.map(|b| String::from_utf8_lossy(&b).to_string());
        let (blocks, title) = match &html { Ok(h) => html_blocks(h, &chapter_dir, &base), Err(_) => (vec![], String::new()) };
        let imgs: Vec<(usize, String)> = blocks.iter().enumerate().filter(|(_, b)| b.0 == "img").map(|(i, b)| (i, b.1.clone())).collect();
        let err = html.as_ref().err().map(|e| e.to_string());
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            if with(|o| o.gen) != gen { return; }
            let rs = ui.global::<ReaderState>();
            rs.set_loading(false);
            if let Some(e) = err { rs.set_error(format!("Couldn't open this chapter: {}", crate::manga::plain(&e)).into()); return; }
            if !title.is_empty() && n > 1 { rs.set_chapter(title.as_str().into()); }
            let restore = with(|o| std::mem::take(&mut o.restore));
            rs.set_blocks(ModelRc::from(Rc::new(VecModel::from(blocks.into_iter().map(|(k, t)| Block {
                kind: k.into(), text: if t.is_empty() { SharedString::new() } else { t.into() }, image: Default::default(), has_image: false, ratio: 0.6,
            }).map(|mut b| { if b.kind == "img" { b.text = "".into(); } b }).collect::<Vec<_>>()))));
            rs.set_where_label(if n > 1 { format!("Chapter {} of {}", ch + 1, n) } else { String::new() }.into());
            // scroll to the saved place (or the top) once the text is laid out, then let go
            rs.set_restore_frac(restore as f32);
            let w3 = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(900), move || {
                if let Some(ui) = w3.upgrade() { ui.global::<ReaderState>().set_restore_frac(-1.0); }
            });
        });
        // pictures in the chapter
        for (i, src) in imgs {
            let Ok(b) = engine.bytes(&src).await else { continue };
            let Some((px, ratio)) = tokio::task::spawn_blocking(move || decode_page(&b, width.min(1000))).await.ok().flatten() else { continue };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if with(|o| o.gen) != gen { return; }
                let m = ui.global::<ReaderState>().get_blocks();
                if let Some(mut b) = m.row_data(i) { b.image = px.to_image(); b.has_image = true; b.ratio = ratio; m.set_row_data(i, b); }
            });
        }
    });
}

/// Turns a chapter's HTML into paragraphs, headings, quotes, pictures and breaks.
fn html_blocks(html: &str, dir: &str, base: &str) -> (Vec<(&'static str, String)>, String) {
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
    fn walk(e: ElementRef, out: &mut Vec<(&'static str, String)>, dir: &str, base: &str) {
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
                        // an inline element that holds pictures still shows them
                        if ce.select(&scraper::Selector::parse("img").unwrap()).next().is_some() { push_text(out, "p", std::mem::take(&mut buf)); walk(ce, out, dir, base); } else { inline_text(ce, &mut buf); }
                        continue;
                    }
                    push_text(out, "p", std::mem::take(&mut buf));
                    match name {
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => { let mut t = String::new(); inline_text(ce, &mut t); push_text(out, "h", t); }
                        "blockquote" => { let mut t = String::new(); inline_text(ce, &mut t); push_text(out, "quote", t); }
                        "hr" => out.push(("hr", String::new())),
                        "img" => { if let Some(src) = el.attr("src") { out.push(("img", resolve(dir, base, src))); } }
                        "image" => { if let Some(src) = el.attr("xlink:href").or(el.attr("href")) { out.push(("img", resolve(dir, base, src))); } }
                        "li" => { let mut t = String::new(); inline_text(ce, &mut t); push_text(out, "p", format!("• {}", t.trim())); }
                        "pre" => { let t: String = ce.text().collect(); if !t.trim().is_empty() { out.push(("p", t)); } }
                        _ => walk(ce, out, dir, base),
                    }
                }
                _ => {}
            }
        }
        push_text(out, "p", buf);
    }
    walk(root, &mut out, dir, base);
    (out, title)
}

// ---------------------------------------------------------------- wiring

pub fn wire(ui: &AppWindow) {
    let rs = ui.global::<ReaderState>();
    let w = ui.as_weak();
    rs.on_close(move || { if let Some(ui) = w.upgrade() { close(&ui); } });
    let again = |ui: &AppWindow| if ui.global::<ReaderState>().get_open() { open(ui, with(|o| o.item)); };
    let w = ui.as_weak();
    rs.on_try_again(move || { if let Some(ui) = w.upgrade() { again(&ui); } });
    let w = ui.as_weak();
    rs.on_open_site(move || { if let Some(ui) = w.upgrade() { crate::check::open(&ui, ui.global::<ReaderState>().get_check().to_string(), again); } });
    let w = ui.as_weak();
    rs.on_go(move |p| {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        let n = rs.get_pages().row_count() as i32;
        if p >= n {
            // past the last page: next chapter
            if with(|o| o.next.is_some()) { rs.invoke_chapter_step(1); } else { rs.set_controls(true); }
            return;
        }
        if p < 0 { if with(|o| o.prev.is_some()) { rs.invoke_chapter_step(-1); } return; }
        rs.set_page(p);
        rs.set_zoom(1.0);
        load_around(&ui, p as usize);
        save_progress(p as f64, n as f64, p == n - 1);
    });
    let w = ui.as_weak();
    rs.on_scrolled(move |y, h| {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        let view = ui.window().size().height as f32 / ui.window().scale_factor();
        let max = (h - view).max(1.0);
        let frac = (-y / max).clamp(0.0, 1.0);
        rs.set_scroll(frac);
        if rs.get_kind() == "images" {
            // which page is at the top of the screen
            let width = ui.window().size().width as f32 / ui.window().scale_factor();
            let m = rs.get_pages();
            let mut acc = 0.0;
            let mut at = 0usize;
            for i in 0..m.row_count() {
                let r = m.row_data(i).map(|p| p.ratio).unwrap_or(1.45);
                if acc + width * r > -y + view / 3.0 { at = i; break; }
                acc += width * r;
                at = i;
            }
            if at as i32 != rs.get_page() {
                rs.set_page(at as i32);
                load_around(&ui, at);
                let n = m.row_count();
                save_progress(at as f64, n as f64, at + 1 >= n && frac > 0.98);
            }
        } else {
            let (ch, n) = with(|o| (o.chapter, o.spine.len()));
            let pc = (frac * 100.0).round();
            rs.set_where_label(if n > 1 { format!("Chapter {} of {} · {pc}%", ch + 1, n) } else { format!("{pc}%") }.into());
            let pos = ch as f64 + (frac as f64).min(0.999);
            let changed = with(|o| { let d = (pos - o.last_saved).abs() > 0.02; if d { o.last_saved = pos; } d });
            if changed { save_progress(pos, n as f64, ch + 1 == n && frac > 0.98 && with(|o| o.next.is_none())); }
        }
    });
    let w = ui.as_weak();
    rs.on_chapter_step(move |d| {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        if rs.get_kind() == "text" {
            let (ch, n) = with(|o| (o.chapter as i32, o.spine.len() as i32));
            let to = ch + d;
            if to >= 0 && to < n { with(|o| { o.chapter = to as usize; o.restore = 0.0; }); load_chapter(&ui); return; }
        }
        // another library item (next / previous chapter)
        let target = with(|o| if d > 0 { o.next } else { o.prev });
        if let Some(t) = target {
            if d > 0 { let n = rs.get_pages().row_count(); if rs.get_kind() == "images" { save_progress(n as f64, n as f64, true); } }
            open(&ui, t);
        }
    });
    let w = ui.as_weak();
    rs.on_set_mode(move |m| {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        rs.set_zoom(1.0);
        if m == "webtoon" { jump_to(&ui, rs.get_page() as usize); }
        rs.set_mode(m.clone());
        let manga = with(|o| o.manga);
        if let Some(engine) = engine() {
            crate::rt().spawn(async move { let _ = engine.call("POST", &format!("/api/manga/m/{manga}/set"), Some(json!({ "reader": { "mode": m.as_str() } }))).await; });
        }
    });
    let w = ui.as_weak();
    rs.on_setting_changed(move || {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        let mut l = crate::settings::local();
        l["reader_font"] = json!(rs.get_font_size());
        l["reader_theme"] = json!(rs.get_theme());
        crate::settings::save_local_pub(&l);
    });
}

pub fn close(ui: &AppWindow) {
    let rs = ui.global::<ReaderState>();
    rs.set_open(false);
    rs.set_pages(ModelRc::default());
    rs.set_blocks(ModelRc::default());
    CURRENT.store(with(|o| { o.gen += 1; o.gen }), std::sync::atomic::Ordering::Relaxed);
    rs.set_waiting("".into());
    crate::jvm::immersive(false);
    crate::jvm::keep_screen_on(false);
    crate::read::after_reading(ui);
}

pub fn back(ui: &AppWindow) -> bool {
    let rs = ui.global::<ReaderState>();
    if !rs.get_open() { return false; }
    if rs.get_settings_open() { rs.set_settings_open(false); return true; }
    close(ui);
    true
}

#[allow(dead_code)]
fn _unused(_: Value) {}

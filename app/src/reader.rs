//! The reader: manga chapters and comics (pages from the engine, online or downloaded), EPUB books,
//! web novels and text. Pages load just ahead of where you are and are dropped behind you, so long
//! chapters don't fill the phone's memory. Progress is saved as you read.

use crate::{book, AppWindow, PageImg, ReaderState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// What's open.
#[derive(Default, Clone)]
pub struct Open {
    pub item: i64,
    pub manga: i64,          // series (manga source id) for reading mode, 0 for books
    pub pages: Vec<String>,  // image paths (engine) for images
    pub prev: Option<i64>,
    pub next: Option<i64>,
    // text
    pub base: String,        // "/api/read/item/{id}/f/"
    pub spine: Vec<String>,
    pub chapter: usize,
    pub restore: f64,        // fraction to scroll to after load
    // loaded page images (index → loaded)
    pub loaded: Vec<bool>,
    pub width_px: u32,
    pub gen: u64,
    pub last_saved: f64,
    pub height: f32,     // of the text or strip, as scrolled last
    // in English (translate.rs): where you are, which pages are done, and whether one is being done
    pub at: usize,
    pub english: Vec<bool>,
    pub translating: bool,
}

thread_local! {
    static O: RefCell<Open> = RefCell::new(Open::default());
}

pub fn engine() -> Option<Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
pub fn with<R>(f: impl FnOnce(&mut Open) -> R) -> R { O.with(|o| f(&mut o.borrow_mut())) }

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
    rs.set_line(look["reader_line"].as_f64().unwrap_or(1.15) as f32);
    rs.set_serif(look["reader_serif"] == true);
    rs.set_speed(look["reader_speed"].as_i64().unwrap_or(4) as i32);
    rs.set_two(look["reader_two"] != false);
    rs.set_cut(look["reader_cut"] != false);
    rs.set_second(-1);
    let rolling = rs.get_auto();
    book::open(ui, item, &Value::Null);
    rs.set_auto(rolling && it.section == "manga");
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
            let rolling = rs.get_auto();
            book::open(&ui, item, &v);
            rs.set_auto(rolling);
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
                    with(|o| { o.pages = pages; o.loaded = vec![false; n]; o.english = vec![false; n]; });
                    crate::translate::opened(&ui);
                    rs.set_kind("images".into());
                    let m = mode.unwrap_or_else(|| guess_mode(&it.source_title));
                    rs.set_mode(m.as_str().into());
                    rs.set_pages(ModelRc::from(Rc::new(VecModel::from(vec![PageImg { image: Default::default(), has_image: false, ratio: 1.45, failed: false }; n]))));
                    rs.set_page(start as i32);
                    pair(&ui);
                    book::moved(&ui);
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
pub fn jump_to(ui: &AppWindow, p: usize) {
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
    with(|o| o.at = at);
    crate::translate::go_on(ui);
    let (pages, gen, width) = with(|o| (o.pages.clone(), o.gen, o.width_px));
    let cut = ui.global::<ReaderState>().get_cut() && ui.global::<ReaderState>().get_mode() != "webtoon";
    let n = pages.len();
    let want: Vec<usize> = (at.saturating_sub(2)..(at + 6).min(n)).collect();
    let rs = ui.global::<ReaderState>();
    let model = rs.get_pages();
    // drop far pages
    for i in 0..n {
        if (i + 4 < at || i > at + 8) && with(|o| o.loaded.get(i).copied().unwrap_or(false)) {
            if let Some(mut p) = model.row_data(i) { p.image = Default::default(); p.has_image = false; model.set_row_data(i, p); }
            with(|o| { o.loaded[i] = false; if let Some(x) = o.english.get_mut(i) { *x = false; } });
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
                Ok(b) => tokio::task::spawn_blocking(move || decode_page(&b, width, cut)).await.ok().flatten(),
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
                with(|o| if let Some(x) = o.english.get_mut(i) { *x = false; });
                pair(&ui);
                crate::translate::go_on(&ui);
            });
        }
    });
}

/// Every page again as it came.
pub fn again(ui: &AppWindow) { with(|o| { o.loaded.iter_mut().for_each(|x| *x = false); o.english.iter_mut().for_each(|x| *x = false); }); load_around(ui, with(|o| o.at)); }

/// The phone is sideways: the page next to this one is shown with it. The cover and wide drawings stay alone.
fn pair(ui: &AppWindow) {
    let rs = ui.global::<ReaderState>();
    let (size, p, m) = (ui.window().size(), rs.get_page().max(0) as usize, rs.get_pages());
    let tall = |i: usize| m.row_data(i).is_some_and(|x| x.ratio > 1.05);
    let two = rs.get_two() && rs.get_kind() == "images" && rs.get_mode() != "webtoon" && size.width > size.height && p > 0 && tall(p) && tall(p + 1);
    let to = if two { p as i32 + 1 } else { -1 };
    if rs.get_second() != to { rs.set_second(to); }
}

/// Cuts the empty edges off a page: all one light or dark shade, at most a quarter of each side.
fn without_borders(img: image::DynamicImage) -> image::DynamicImage {
    let g = img.to_luma8();
    let (w, h) = (g.width() as usize, g.height() as usize);
    if w < 200 || h < 200 { return img; }
    let b = g.as_raw();
    let mut c = [b[w + 1], b[2 * w - 2], b[(h - 2) * w + 1], b[(h - 1) * w - 2]];
    c.sort();
    let bg = c[1] as i32;
    if (25..230).contains(&bg) { return img; }
    let empty = |it: &mut dyn Iterator<Item = u8>, n: usize| it.filter(|v| (*v as i32 - bg).abs() > 22).count() * 250 < n;
    let row = |y: usize| empty(&mut b[y * w..(y + 1) * w].iter().copied(), w);
    let col = |x: usize| empty(&mut (0..h).step_by(2).map(|y| b[y * w + x]), h / 2);
    let top = (0..h / 4).take_while(|y| row(*y)).count();
    let bottom = (0..h / 4).take_while(|y| row(h - 1 - y)).count();
    let left = (0..w / 4).take_while(|x| col(*x)).count();
    let right = (0..w / 4).take_while(|x| col(w - 1 - x)).count();
    // (a little air stays, and a sliver isn't worth it)
    let air = w / 90;
    let k = |v: usize| v.saturating_sub(air) as u32;
    if (k(left) + k(right)) as usize * 40 < w && (k(top) + k(bottom)) as usize * 40 < h { return img; }
    img.crop_imm(k(left), k(top), w as u32 - k(left) - k(right), h as u32 - k(top) - k(bottom))
}

/// Decodes a page at the screen's width (keeping its shape); very tall strips are capped.
pub fn decode_page(b: &[u8], width: u32, cut: bool) -> Option<(crate::images::Pixels, f32)> {
    let img = image::load_from_memory(b).ok()?;
    let img = if cut { without_borders(img) } else { img };
    let (w0, h0) = (img.width().max(1), img.height().max(1));
    let ratio = h0 as f32 / w0 as f32;
    let tw = w0.min(width);
    let th = ((tw as f32 * ratio) as u32).clamp(1, 8192); // what the graphics chip of a simple phone still shows
    let img = if tw != w0 { img.resize_exact(tw, th, image::imageops::FilterType::Triangle) } else { img };
    let rgba = img.to_rgba8();
    Some((crate::images::Pixels::new(rgba.width(), rgba.height(), &rgba), ratio))
}

fn save_progress(position: f64, duration: f64, watched: bool) {
    let Some(engine) = engine() else { return };
    let item = with(|o| o.item);
    crate::rt().spawn(async move {
        let _ = engine.call("POST", &format!("/api/items/{item}/progress"), Some(json!({ "position": position, "duration": duration, "watched": if watched { Some(true) } else { None } }))).await;
    });
}

// ---------------------------------------------------------------- text

pub fn load_chapter(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let (path, gen, ch, n, base, width) = with(|o| (format!("{}{}", o.base, o.spine[o.chapter]), o.gen, o.chapter, o.spine.len(), o.base.clone(), o.width_px));
    let rs = ui.global::<ReaderState>();
    rs.set_loading(true);
    rs.set_has_prev(ch > 0 || with(|o| o.prev.is_some()));
    rs.set_has_next(ch + 1 < n || with(|o| o.next.is_some()));
    let w = ui.as_weak();
    let chapter_dir = path.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
    crate::rt().spawn(async move {
        let html = engine.bytes(&path).await.map(|b| lumen::reader::text_of(&b));
        let lumen::reader::Chapter { blocks, title, anchors } = match &html { Ok(h) => lumen::reader::blocks(h, &chapter_dir, &base), Err(_) => Default::default() };
        let imgs: Vec<(usize, String)> = blocks.iter().enumerate().filter(|(_, b)| b.0 == "img").map(|(i, b)| (i, b.1.clone())).collect();
        let err = html.as_ref().err().map(|e| e.to_string());
        let w2 = w.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w2.upgrade() else { return };
            if with(|o| o.gen) != gen { return; }
            let rs = ui.global::<ReaderState>();
            rs.set_loading(false);
            if let Some(e) = err { rs.set_error(format!("Couldn't open this chapter: {}", crate::manga::plain(&e)).into()); return; }
            // (a last chapter can be empty; a whole book that is, deserves a word)
            if blocks.is_empty() && n == 1 { rs.set_error("There's nothing in this file.".into()); return; }
            if !title.is_empty() && n > 1 { rs.set_chapter(title.as_str().into()); }
            let restore = with(|o| std::mem::take(&mut o.restore));
            rs.set_blocks(ModelRc::from(Rc::new(VecModel::from(blocks.iter().map(|(k, t)| book::row(k, t)).collect::<Vec<_>>()))));
            let asked = book::book(|b| { b.blocks = blocks; b.anchors = anchors; b.goto.is_some() });
            rs.set_where_label(if n > 1 { format!("Chapter {} of {}", ch + 1, n) } else { String::new() }.into());
            // scroll to the saved place (or the top) once the text is laid out, then let go
            if asked { rs.set_restore_frac(-1.0); } else { rs.set_text_y(rs.get_text_y() + 0.01); rs.set_restore_frac(restore as f32); }
            book::shown(&ui);
            let w3 = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(900), move || {
                if let Some(ui) = w3.upgrade() { ui.global::<ReaderState>().set_restore_frac(-1.0); }
            });
        });
        // pictures in the chapter
        for (i, src) in imgs {
            let Ok(b) = engine.bytes(&src).await else { continue };
            let Some((px, ratio)) = tokio::task::spawn_blocking(move || decode_page(&b, width.min(1000), false)).await.ok().flatten() else { continue };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if with(|o| o.gen) != gen { return; }
                let m = ui.global::<ReaderState>().get_blocks();
                if let Some(mut b) = m.row_data(i) { b.image = px.to_image(); b.has_image = true; b.ratio = ratio; m.set_row_data(i, b); book::changed_shape(); }
            });
        }
    });
}

// ---------------------------------------------------------------- wiring

pub fn wire(ui: &AppWindow) {
    let rs = ui.global::<ReaderState>();
    let w = ui.as_weak();
    rs.on_toggle_english(move || { if let Some(ui) = w.upgrade() { crate::translate::toggle(&ui); } });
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
        // Two pages on the screen: on by two, back to the two before.
        let (at, second) = (rs.get_page(), rs.get_second());
        let p = if p == at + 1 && second > at { at + 2 } else if p == at - 1 && p > 1 { rs.set_page(at - 2); pair(&ui); let two = rs.get_second() == at - 1; rs.set_page(at); if two { at - 2 } else { p } } else { p };
        if p >= n {
            // past the last page: next chapter
            if with(|o| o.next.is_some()) { rs.invoke_chapter_step(1); } else { rs.set_controls(true); }
            return;
        }
        if p < 0 { if with(|o| o.prev.is_some()) { rs.invoke_chapter_step(-1); } return; }
        rs.set_page(p);
        rs.set_zoom(1.0);
        pair(&ui);
        book::moved(&ui);
        load_around(&ui, p as usize);
        save_progress(p as f64, n as f64, p.max(rs.get_second()) == n - 1);
    });
    let w = ui.as_weak();
    rs.on_scrolled(move |y, h| {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        let view = ui.window().size().height as f32 / ui.window().scale_factor();
        let max = (h - view).max(1.0);
        let frac = (-y / max).clamp(0.0, 1.0) + 0.0;      // (never "-0%")
        rs.set_scroll(frac);
        with(|o| o.height = h);
        book::book(|b| b.y = -y);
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
                book::moved(&ui);
                load_around(&ui, at);
                let n = m.row_count();
                save_progress(at as f64, n as f64, at + 1 >= n && frac > 0.98);
            }
        } else {
            book::moved(&ui);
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
        l["reader_line"] = json!((rs.get_line() * 100.0).round() / 100.0);
        l["reader_serif"] = json!(rs.get_serif());
        l["reader_speed"] = json!(rs.get_speed());
        crate::settings::save_local_pub(&l);
        // Other letters: every word is somewhere else, but you stay where you were.
        if rs.get_kind() == "text" { let at = rs.get_scroll(); book::changed_shape(); book::paint(&ui); rs.set_restore_frac(at); let w = ui.as_weak(); slint::Timer::single_shot(std::time::Duration::from_millis(300), move || { if let Some(ui) = w.upgrade() { ui.global::<ReaderState>().set_restore_frac(-1.0); } }); }
    });
    let w = ui.as_weak();
    rs.on_paging_changed(move || {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        let mut l = crate::settings::local();
        let again = (l["reader_cut"] != false) != rs.get_cut();
        l["reader_two"] = json!(rs.get_two());
        l["reader_cut"] = json!(rs.get_cut());
        crate::settings::save_local_pub(&l);
        if again { with(|o| o.loaded.iter_mut().for_each(|x| *x = false)); load_around(&ui, rs.get_page() as usize); }
        pair(&ui);
    });
    let w = ui.as_weak();
    // (a moment later: the window itself learns its new size after what's in it)
    rs.on_resized(move || { let w = w.clone(); slint::Timer::single_shot(std::time::Duration::from_millis(60), move || { let Some(ui) = w.upgrade() else { return }; if !ui.global::<ReaderState>().get_open() { return; } book::changed_shape(); book::paint(&ui); pair(&ui); }); });
    let w = ui.as_weak();
    rs.on_set_auto(move |on| { let Some(ui) = w.upgrade() else { return }; let rs = ui.global::<ReaderState>(); rs.set_auto(on); if on { rs.set_controls(false); } });
    book::wire(ui);
}

pub fn close(ui: &AppWindow) {
    let rs = ui.global::<ReaderState>();
    rs.set_open(false);
    rs.set_pages(ModelRc::default());
    rs.set_blocks(ModelRc::default());
    rs.set_auto(false);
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
    if book::back(ui) { return true; }
    close(ui);
    true
}


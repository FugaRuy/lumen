//! The reader: manga chapters and comics (pages from the engine, online or downloaded), EPUB books,
//! web novels and text. Pages load just ahead of where you are and are dropped behind you, so long
//! chapters don't fill the phone's memory. Progress is saved as you read.

use crate::model;
use crate::{book, AppWindow, PageImg, ReaderState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc};
use std::cell::RefCell;
use std::sync::Arc;

/// What's open.
#[derive(Default, Clone)]
pub struct Open {
    pub item: i64,
    pub manga: i64,          // series (manga source id) for reading mode, 0 for books
    pub chosen: bool,        // how it's read is known (you chose it, or the source says so)
    pub pages: Vec<String>,  // image paths (engine) for images
    pub prev: Option<i64>,
    pub next: Option<i64>,
    // text
    pub base: String,        // "/api/read/item/{id}/f/"
    pub spine: Vec<String>,
    pub sizes: Vec<u64>,     // how long each part is (when it's known)
    pub letters: usize,      // … and the one on the screen, for how long you still need
    pub chapter: usize,
    pub restore: f64,        // fraction to scroll to after load
    // loaded page images (index → loaded)
    pub loaded: Vec<bool>,
    /// Pages that were made sharper because you zoomed in, and how wide.
    pub sharp: std::collections::HashMap<usize, u32>,
    pub width_px: u32,
    pub gen: u64,
    pub last_saved: f64,
    /// Where you are exactly: saved when you stop for a moment, and when you leave.
    pub now: Option<(f64, f64, bool)>,
    pub ended: bool,         // seen to the last bit
    pub anchor: Option<(usize, f32)>, // a place in a strip to go to, while the pages around it come in
    pub anchor_y: f32,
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
    keep_place();
    let gen = with(|o| { o.gen += 1; o.gen });
    CURRENT.store(gen, std::sync::atomic::Ordering::Relaxed);
    let width_px = (ui.window().size().width.max(720)).min(1600);
    with(|o| { *o = Open { item, gen, width_px, manga: it.source_id.unwrap_or(0), ..Default::default() }; });
    rs.set_open(true);
    rs.set_loading(true);
    rs.set_pictures(it.section == "manga" || ["cbz", "cbr", "cb7", "cbt", "zip", "pdf"].iter().any(|e| it.file.to_lowercase().ends_with(&format!(".{e}"))));
    rs.set_error("".into());
    rs.set_check("".into());
    rs.set_controls(false);
    rs.set_settings_open(false);
    rs.set_pages(ModelRc::default());
    rs.set_blocks(ModelRc::default());
    rs.set_page(0);
    rs.set_zoom(1.0);
    rs.set_scroll(0.0);
    rs.set_anchored(false);
    rs.set_where_label("".into());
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
            let got = if crate::net::off() { Err("No internet, and this one isn't on your phone yet".to_string()) } else { fetch(&engine, item, gen).await };
            if let Err(why) = got {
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
                .and_then(|m| m["reader"]["mode"].as_str().map(String::from).or_else(|| guess_mode(&m).map(String::from)))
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
                    if pages.is_empty() { rs.set_loading(false); rs.set_error(if it.section == "manga" { "This chapter has no pages" } else { "There are no pictures in this file" }.into()); return; }
                    let n = pages.len();
                    let start = if it.watched { 0 } else { (it.position as usize).min(n - 1) };
                    with(|o| { o.pages = pages; o.loaded = vec![false; n]; o.english = vec![false; n]; });
                    crate::translate::opened(&ui);
                    rs.set_kind("images".into());
                    rs.set_pictures(true);
                    with(|o| o.chosen = mode.is_some());
                    let m = mode.unwrap_or_else(|| "ltr".into());
                    let part = if it.watched { 0.0 } else { it.position.fract() };
                    with(|o| o.restore = part);
                    rs.set_mode(m.as_str().into());
                    rs.set_pages(model(vec![PageImg { ratio: 1.45, ..Default::default() }; n]));
                    rs.set_page(start as i32);
                    pair(&ui);
                    book::moved(&ui);
                    rs.set_jump_y(0.0);
                    rs.set_loading(false);
                    if m == "webtoon" { jump_in(&ui, start, part as f32); }
                    load_around(&ui, start);
                }
                "epub" | "html" => {
                    let spine: Vec<String> = v["spine"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
                    if spine.is_empty() { rs.set_loading(false); rs.set_error("This book has no chapters".into()); return; }
                    let (ch, frac) = if it.watched { (0, 0.0) } else { (it.position.floor() as usize, it.position.fract()) };
                    let sizes: Vec<u64> = v["sizes"].as_array().into_iter().flatten().filter_map(|x| x.as_u64()).collect();
                    with(|o| { o.sizes = sizes; o.spine = spine.clone(); o.base = format!("/api/read/item/{item}/f/"); o.chapter = ch.min(spine.len() - 1); o.restore = frac; });
                    rs.set_kind("text".into());
                    rs.set_pictures(false);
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

/// How much of a strip is on the screen (zoomed in: less of it).
fn view_height(ui: &AppWindow) -> f32 {
    let rs = ui.global::<ReaderState>();
    ui.window().size().height as f32 / ui.window().scale_factor() / if rs.get_kind() == "images" { rs.get_zoom().max(1.0) } else { 1.0 }
}
/// Webtoon: scroll so page `p` is at the top.
pub fn jump_to(ui: &AppWindow, p: usize) { jump_in(ui, p, 0.0); }
/// … or a part of it (0..1). Its height, and of those above it, is a guess until they're loaded: `settle` puts it right then.
fn jump_in(ui: &AppWindow, p: usize, part: f32) {
    let rs = ui.global::<ReaderState>();
    with(|o| o.anchor = Some((p, part)));
    rs.set_anchored(true);
    let view = view_height(&ui);
    let y = strip_y(ui, p, part).min(strip_y(ui, usize::MAX, 0.0) + 160.0 - view).max(0.0);
    with(|o| o.anchor_y = y);
    book::book(|b| b.y = y);
    rs.set_jump_y(if (rs.get_jump_y() - y).abs() < 0.005 { y + 0.01 } else { y }); // always a change, so it scrolls
}
fn strip_y(ui: &AppWindow, p: usize, part: f32) -> f32 {
    let width = ui.window().size().width as f32 / ui.window().scale_factor();
    let m = ui.global::<ReaderState>().get_pages();
    let h = |i: usize| width * m.row_data(i).map(|x| x.ratio).unwrap_or(1.45);
    (0..p.min(m.row_count())).map(h).sum::<f32>() + part * h(p)
}
/// The slider under a strip: a part of all of it, not a page.
pub fn strip_to(ui: &AppWindow, f: f32) {
    let view = view_height(&ui);
    let (at, part) = strip_at(ui, f * (strip_y(ui, usize::MAX, 0.0) - view).max(0.0));
    jump_in(ui, at, part);
}
/// Which page is at the top of the screen, and how much of it is gone above it.
fn strip_at(ui: &AppWindow, y: f32) -> (usize, f32) {
    let width = ui.window().size().width as f32 / ui.window().scale_factor();
    let m = ui.global::<ReaderState>().get_pages();
    let mut top = 0.0;
    for (i, p) in m.iter().enumerate() { let h = width * p.ratio; if y < top + h - 0.5 { return (i, ((y - top) / h).clamp(0.0, 0.999)); } top += h; }
    (m.row_count().saturating_sub(1), 0.999)
}

/// How this series is read, for its other chapters too.
fn keep_mode(manga: i64, m: String) {
    let Some(engine) = engine() else { return };
    crate::rt().spawn(async move { let _ = engine.call("POST", &format!("/api/manga/m/{manga}/set"), Some(json!({ "reader": { "mode": m } }))).await; });
}
/// A webtoon says so itself: it's read by scrolling, until you choose something else.
fn guess_mode(m: &Value) -> Option<&'static str> {
    let g = format!("{} {}", m["genres"].as_str().unwrap_or(""), m["reading"].as_str().unwrap_or("")).to_lowercase();
    ["manhwa", "manhua", "webtoon", "long strip", "webcomic"].iter().any(|w| g.contains(w)).then_some("webtoon")
}

/// Loads pages near `at` and drops far ones.
fn load_around(ui: &AppWindow, at: usize) {
    let Some(engine) = engine() else { return };
    with(|o| o.at = at);
    crate::translate::go_on(ui);
    let (pages, gen, width) = with(|o| (o.pages.clone(), o.gen, o.width_px));
    let cut = ui.global::<ReaderState>().get_cut() && ui.global::<ReaderState>().get_mode() != "webtoon";
    let n = pages.len();
    let rs = ui.global::<ReaderState>();
    let there = rs.get_pages();
    // (one long strip is as much as ten pages)
    let long = there.row_data(at).is_some_and(|p| p.has_image && p.ratio > 4.0);
    let (back, on) = if long { (1, 3) } else { (2, 6) };
    let want: Vec<usize> = (at.saturating_sub(back)..(at + on).min(n)).collect();
    // drop far pages
    for i in 0..n {
        if (i + back + 2 < at || i > at + on + 2) && with(|o| o.loaded.get(i).copied().unwrap_or(false)) {
            if let Some(mut p) = there.row_data(i) { p.image = Default::default(); p.parts = Default::default(); p.has_image = false; there.set_row_data(i, p); }
            with(|o| { o.loaded[i] = false; o.sharp.remove(&i); if let Some(x) = o.english.get_mut(i) { *x = false; } });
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
            // (once more after a moment: one lost connection shouldn't leave a hole in the chapter)
            let got = match engine.bytes(&path).await { Err(_) if CURRENT.load(std::sync::atomic::Ordering::Relaxed) == gen => { tokio::time::sleep(std::time::Duration::from_millis(1200)).await; engine.bytes(&path).await } r => r };
            let px = match got {
                Ok(b) => tokio::task::spawn_blocking(move || pieces(&b, width, cut)).await.ok().flatten(),
                Err(_) => None,
            };
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if with(|o| o.gen) != gen { return; }
                let m = ui.global::<ReaderState>().get_pages();
                let Some(mut p) = m.row_data(i) else { return };
                match px {
                    Some((pix, ratio)) => {
                        let rs = ui.global::<ReaderState>();
                        // Pages of a long strip, and nobody chose how to read this series: that's a webtoon.
                        if ratio > 2.2 && with(|o| !o.chosen && o.manga > 0) && rs.get_mode() != "webtoon" {
                            let (manga, part) = with(|o| { o.chosen = true; (o.manga, std::mem::take(&mut o.restore) as f32) });
                            rs.set_mode("webtoon".into());
                            jump_in(&ui, rs.get_page().max(0) as usize, part);
                            keep_mode(manga, "webtoon".into());
                        }
                        // (a page above the one you read turns out higher: what you're reading stays where it is)
                        if rs.get_mode() == "webtoon" && (ratio - p.ratio).abs() > 0.01 {
                            let (at, part) = with(|o| o.anchor).unwrap_or_else(|| strip_at(&ui, book::book(|b| b.y)));
                            p.ratio = ratio;
                            m.set_row_data(i, p.clone());
                            if i < at || i == at && part > 0.0 && with(|o| o.anchor.is_some()) { let keep = with(|o| o.anchor.is_some()); jump_in(&ui, at, part); if !keep { with(|o| o.anchor = None); rs.set_anchored(false); } }
                        }
                        if pix.len() == 1 { p.image = pix[0].to_image(); p.parts = Default::default(); } else { p.tall = pix.iter().map(|x| x.h as i32).sum(); p.parts = model(pix.iter().map(|x| x.to_image()).collect::<Vec<_>>()); }
                        p.has_image = true; p.ratio = ratio; p.failed = false;
                    }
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

/// Zoomed in: the pages on the screen once more, sharper. A PDF is drawn again, and a picture that was bigger than the screen
/// gets its own size. (Only those: such a page takes 50 MB.)
fn sharpen(ui: &AppWindow) {
    let Some(engine) = engine() else { return };
    let rs = ui.global::<ReaderState>();
    let zoom = rs.get_zoom();
    if zoom < 1.3 || rs.get_kind() != "images" { return; }
    let webtoon = rs.get_mode() == "webtoon";
    let (gen, base) = with(|o| (o.gen, o.width_px));
    let width = ((base as f32 * zoom) as u32).min(if webtoon { 2400 } else { 3200 });
    if width < base + base / 5 { return; }
    let cut = rs.get_cut() && !webtoon;
    let at = if webtoon { let (p, _) = strip_at(ui, book::book(|b| b.y)); vec![p, p + 1] } else { vec![rs.get_page().max(0) as usize, rs.get_second().max(0) as usize] };
    let l: Vec<(usize, String)> = with(|o| at.into_iter().filter(|i| o.loaded.get(*i) == Some(&true) && o.sharp.get(i).is_none_or(|w| *w < width) && o.english.get(*i) != Some(&true)).filter_map(|i| Some((i, o.pages.get(i)?.clone()))).collect());
    let mut l = l;
    l.dedup_by_key(|x| x.0);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        for (i, path) in l {
            let path = if path.starts_with("/api/read/item/") { format!("{path}?w={width}") } else { path };
            let Ok(b) = engine.bytes(&path).await else { continue };
            let Some((pix, ratio)) = tokio::task::spawn_blocking(move || pieces(&b, width, cut)).await.ok().flatten() else { continue };
            let _ = w.upgrade_in_event_loop(move |ui| {
                let rs = ui.global::<ReaderState>();
                if with(|o| o.gen != gen || o.loaded.get(i) != Some(&true)) || rs.get_zoom() < 1.3 { return; }
                let m = rs.get_pages();
                let Some(mut p) = m.row_data(i).filter(|p| p.has_image && (p.ratio - ratio).abs() < 0.03) else { return };
                if pix.len() == 1 { p.image = pix[0].to_image(); p.parts = Default::default(); }
                else { p.tall = pix.iter().map(|x| x.h as i32).sum(); p.parts = model(pix.iter().map(|x| x.to_image()).collect::<Vec<_>>()); }
                m.set_row_data(i, p);
                with(|o| { o.sharp.insert(i, width); });
            });
        }
    });
}
/// Zoomed out, or on to other pages: the ones that were sharpened get their normal size back.
fn unsharpen(ui: &AppWindow) {
    let l = with(|o| std::mem::take(&mut o.sharp));
    if l.is_empty() { return; }
    with(|o| for i in l.keys() { if let Some(x) = o.loaded.get_mut(*i) { *x = false; } });
    load_around(ui, with(|o| o.at));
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

/// A page for the screen; a long strip in pieces, so its letters stay sharp.
fn pieces(b: &[u8], width: u32, cut: bool) -> Option<(Vec<crate::images::Pixels>, f32)> {
    let b = &*lumen::reader::known_kind(b);
    const MOST: u32 = 4096;
    let (w0, h0) = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?.into_dimensions().ok()?;
    let tw = w0.min(width).max(1);
    if (tw as f32 * h0 as f32 / w0.max(1) as f32) < 8000.0 { let (p, r) = decode_page(b, width, cut)?; return Some((vec![p], r)); }
    let (img, _one) = crate::images::decode(b)?;
    let img = img.to_rgba8();
    let ((w0, h0), tw) = (img.dimensions(), tw.min(img.width()));
    // Each piece gets its own part of the strip, made as wide as the screen.
    let each = (MOST as u64 * w0 as u64 / tw as u64).max(1) as u32;
    let mut out = vec![];
    let mut y = 0;
    while y < h0 {
        let h = each.min(h0 - y);
        let part = image::imageops::crop_imm(&img, 0, y, w0, h).to_image();
        let th = ((h as u64 * tw as u64) / w0 as u64).max(1) as u32;
        let part = if tw == w0 { part } else { image::imageops::resize(&part, tw, th, image::imageops::FilterType::Triangle) };
        out.push(crate::images::Pixels::new(part.width(), part.height(), &part));
        y += h;
    }
    Some((out, h0 as f32 / w0 as f32))
}

/// Decodes a page at the screen's width (keeping its shape); very tall strips are capped.
pub fn decode_page(b: &[u8], width: u32, cut: bool) -> Option<(crate::images::Pixels, f32)> {
    let (img, _one) = crate::images::decode(b)?;
    let img = if cut { without_borders(img) } else { img };
    let (w0, h0) = (img.width().max(1), img.height().max(1));
    let ratio = h0 as f32 / w0 as f32;
    let tw = w0.min(width);
    let th = ((tw as f32 * ratio) as u32).clamp(1, 8192); // what the graphics chip of a simple phone still shows
    let img = if tw != w0 { img.resize_exact(tw, th, image::imageops::FilterType::Triangle) } else { img };
    let rgba = img.to_rgba8();
    Some((crate::images::Pixels::new(rgba.width(), rgba.height(), &rgba), ratio))
}

/// This is where you are now.
fn here(pos: f64, of: f64, end: bool) {
    thread_local! { static SOON: slint::Timer = slint::Timer::default(); }
    with(|o| o.now = Some((pos, of, end)));
    SOON.with(|t| t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(900), keep_place));
}
/// Saves it. (It was only kept to a tenth of a page: in a long strip that's three screens back.)
fn keep_place() {
    let Some((pos, of, end)) = with(|o| o.now.take()) else { return };
    if (with(|o| o.last_saved) - pos).abs() < 0.0005 { return; }
    with(|o| o.last_saved = pos);
    save_progress(pos, of, end);
}

fn save_progress(position: f64, duration: f64, watched: bool) {
    let Some(engine) = engine() else { return };
    let item = with(|o| o.item);
    crate::rt().spawn(async move {
        let _ = engine.call("POST", &format!("/api/items/{item}/progress"), Some(json!({ "position": position, "duration": duration, "watched": if watched { Some(true) } else { None } }))).await;
    });
}

// ---------------------------------------------------------------- text

/// "34% of the book · 6 min left in this chapter". (In a novel every chapter is a book of its own: "34% · 6 min left")
fn where_in_book(frac: f32) -> String {
    with(|o| {
        let (n, frac) = (o.spine.len(), frac.clamp(0.0, 1.0) as f64);
        let sizes: Vec<f64> = if o.sizes.len() == n { o.sizes.iter().map(|s| *s as f64).collect() } else { vec![1.0; n] };
        let whole = (sizes.iter().take(o.chapter).sum::<f64>() + sizes.get(o.chapter).copied().unwrap_or(1.0) * frac) / sizes.iter().sum::<f64>().max(1.0);
        // (about 230 words a minute, of 6 letters)
        let left = ((o.letters as f64 * (1.0 - frac)) / 1380.0).ceil() as usize;
        let left = if left == 0 || frac > 0.985 { String::new() } else { format!(" · {left} min left{}", if n > 1 { " in this chapter" } else { "" }) };
        format!("{}%{}{left}", (whole * 100.0).round(), if n > 1 { " of the book" } else { "" })
    })
}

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
        let lumen::reader::Chapter { blocks, title, anchors, runs } = match &html { Ok(h) => lumen::reader::blocks(h, &chapter_dir, &base), Err(_) => Default::default() };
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
            rs.set_blocks(model(blocks.iter().enumerate().map(|(i, (k, t))| book::row(k, t, runs.get(i).map(Vec::as_slice).unwrap_or_default())).collect::<Vec<_>>()));
            let asked = book::book(|b| { b.blocks = blocks; b.anchors = anchors; b.runs = runs; b.goto.is_some() });
            let letters = book::book(|b| b.blocks.iter().filter(|b| b.0 != "img").map(|b| b.1.chars().map(|c| if c as u32 > 0x2E80 { 3 } else { 1 }).sum::<usize>()).sum());
            with(|o| o.letters = letters);
            rs.set_where_label(where_in_book(restore as f32).into());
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
        // (the pages were put in a moment ago, and the strip doesn't have their height yet)
        if rs.get_kind() == "images" && ((h - 160.0 - strip_y(&ui, usize::MAX, 0.0)).abs() > 4.0 || with(|o| o.anchor.is_some() && (-y - o.anchor_y).abs() > 3.0)) { return; }
        let view = view_height(&ui);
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
            let n = m.row_count();
            rs.set_where_label(format!("{} / {n}", at + 1).into());
            let turned = at as i32 != rs.get_page();
            if turned { rs.set_page(at as i32); book::moved(&ui); load_around(&ui, at); }
            // Kept to a tenth of a page: one page of a strip can be fifteen screens high.
            let (top, part) = strip_at(&ui, -y);
            let pos = if top == at { top as f64 + (part as f64).min(0.99) } else { at as f64 };
            let end = at + 1 >= n && frac > 0.98 && m.row_data(at).is_some_and(|p| p.has_image);
            // (not while the pages above still come in and push it down)
            let sure = !with(|o| o.anchor.is_some() && !(0..=at).all(|i| m.row_data(i).is_some_and(|p| p.has_image || p.ratio != 1.45)));
            if sure { here(pos, n as f64, end); }
            let save = sure && with(|o| { let d = turned || (pos - o.last_saved).abs() > 0.1 || end && !o.ended; if d { o.last_saved = pos; } o.ended |= end; d });
            if save { save_progress(pos, n as f64, end); }
        } else {
            book::moved(&ui);
            let (ch, n) = with(|o| (o.chapter, o.spine.len()));
            let t = where_in_book(frac);
            if rs.get_where_label() != t.as_str() { rs.set_where_label(t.into()); }
            let pos = ch as f64 + (frac as f64).min(0.999);
            here(pos, n as f64, ch + 1 == n && frac > 0.98 && with(|o| o.next.is_none()));
            let changed = with(|o| { let d = (pos - o.last_saved).abs() > 0.02; if d { o.last_saved = pos; } d });
            if changed { save_progress(pos, n as f64, ch + 1 == n && frac > 0.98 && with(|o| o.next.is_none())); }
        }
    });
    let w = ui.as_weak();
    rs.on_let_go(move || { if let Some(ui) = w.upgrade() { if with(|o| o.anchor.take().is_some()) { ui.global::<ReaderState>().set_anchored(false); } } });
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
            if d > 0 { with(|o| o.now = None); let n = rs.get_pages().row_count(); if rs.get_kind() == "images" { save_progress(n as f64, n as f64, true); } }
            open(&ui, t);
        }
    });
    let w = ui.as_weak();
    rs.on_page_again(move || {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<ReaderState>().get_pages();
        for i in 0..m.row_count() { if let Some(mut p) = m.row_data(i).filter(|p| p.failed) { p.failed = false; m.set_row_data(i, p); with(|o| o.loaded[i] = false); } }
        load_around(&ui, ui.global::<ReaderState>().get_page().max(0) as usize);
    });
    let w = ui.as_weak();
    rs.on_zoomed(move || { if let Some(ui) = w.upgrade() { if ui.global::<ReaderState>().get_zoom() < 1.05 { unsharpen(&ui); } else { sharpen(&ui); } } });
    let w = ui.as_weak();
    rs.on_set_mode(move |m| {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        rs.set_zoom(1.0);
        if m == "webtoon" { jump_to(&ui, rs.get_page() as usize); }
        rs.set_mode(m.clone());
        let manga = with(|o| { o.chosen = true; o.manga });
        keep_mode(manga, m.to_string());
    });
    let w = ui.as_weak();
    rs.on_setting_changed(move || {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        crate::settings::keep_with(|l| {
            l["reader_font"] = json!(rs.get_font_size());
            l["reader_theme"] = json!(rs.get_theme());
            l["reader_line"] = json!((rs.get_line() * 100.0).round() / 100.0);
            l["reader_serif"] = json!(rs.get_serif());
            l["reader_speed"] = json!(rs.get_speed());
        });
        // Other letters: every word is somewhere else, but you stay where you were.
        if rs.get_kind() == "text" { let at = rs.get_scroll(); book::changed_shape(); book::paint(&ui); rs.set_restore_frac(at); let w = ui.as_weak(); slint::Timer::single_shot(std::time::Duration::from_millis(300), move || { if let Some(ui) = w.upgrade() { ui.global::<ReaderState>().set_restore_frac(-1.0); } }); }
    });
    let w = ui.as_weak();
    rs.on_paging_changed(move || {
        let Some(ui) = w.upgrade() else { return };
        let rs = ui.global::<ReaderState>();
        let again = (crate::settings::local()["reader_cut"] != false) != rs.get_cut();
        crate::settings::keep_with(|l| { l["reader_two"] = json!(rs.get_two()); l["reader_cut"] = json!(rs.get_cut()); });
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
    keep_place();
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


#[cfg(test)]
mod tests {
    use super::*;
    /// A strip of 13000 pixels comes in pieces that fit together; a normal page in one.
    #[test]
    fn long_strips() {
        let png = |w, h| { let mut b = std::io::Cursor::new(vec![]); image::DynamicImage::new_rgb8(w, h).write_to(&mut b, image::ImageFormat::Png).unwrap(); b.into_inner() };
        let (p, r) = pieces(&png(800, 13_000), 1440, true).unwrap();
        assert_eq!((p.iter().map(|x| (x.w, x.h)).collect::<Vec<_>>(), r), (vec![(800, 4096), (800, 4096), (800, 4096), (800, 712)], 16.25));
        let (p, _) = pieces(&png(1600, 26_000), 800, true).unwrap();
        assert_eq!(p.iter().map(|x| x.h).sum::<u32>(), 13_000);
        assert_eq!(pieces(&png(800, 1200), 1440, false).unwrap().0.len(), 1);
        assert_eq!(guess_mode(&json!({ "genres": "Action, Manhwa" })), Some("webtoon"));
        assert_eq!(guess_mode(&json!({ "genres": "Action" })), None);
    }
}

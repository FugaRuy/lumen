//! "English" in the manga reader: pages in Japanese turn into English, one after the other from where you are (the engine
//! does it, src/eyes.rs). Remembered per manga, so the next chapter is in English too.
use crate::{reader, AppWindow, ReaderState};
use serde_json::json;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How many pages ahead are done already while you read.
const AHEAD: usize = 4;

fn mangas() -> Vec<i64> { crate::settings::local()["english_manga"].as_array().into_iter().flatten().filter_map(|x| x.as_i64()).collect() }

/// A chapter was opened.
pub fn opened(ui: &AppWindow) {
    let id = reader::with(|o| o.manga);
    let on = id > 0 && mangas().contains(&id) && reader::engine().is_some_and(|e| lumen::eyes::ready(&e.app));
    ui.global::<ReaderState>().set_english(on);
    ui.global::<ReaderState>().set_english_note("".into());
}

pub fn toggle(ui: &AppWindow) {
    let rs = ui.global::<ReaderState>();
    if rs.get_english() { set(ui, false); return; }
    let Some(e) = reader::engine() else { return };
    if lumen::eyes::ready(&e.app) { set(ui, true); rs.set_controls(false); return; }
    if let Some(j) = lumen::eyes::job(&e.app) { crate::toast(ui.as_weak(), format!("Still getting what it needs: {:.0} %", j.progress)); return; }
    crate::backup::ask(ui, "eyes-get", "Japanese pages in English?", &format!("The phone reads the speech bubbles and writes English in them. The first time it gets {} MB; after that it works without internet, and no page leaves your phone. It isn't perfect.", lumen::eyes::size() / 1_000_000), "Get it");
}

fn set(ui: &AppWindow, on: bool) {
    let rs = ui.global::<ReaderState>();
    rs.set_english(on);
    rs.set_english_note("".into());
    let id = reader::with(|o| o.manga);
    let mut l = mangas();
    l.retain(|x| *x != id);
    if on && id > 0 { l.push(id); }
    let mut s = crate::settings::local();
    s["english_manga"] = json!(l);
    crate::settings::save_local_pub(&s);
    if on { go_on(ui); } else { reader::again(ui); }
}

pub fn act(ui: &AppWindow, key: &str) -> bool {
    match key {
        "eyes-get" => {
            let Some(e) = reader::engine() else { return true };
            let w = ui.as_weak();
            let id = match lumen::eyes::prepare(&e.app) { Ok(id) => id, Err(x) => { crate::toast(w, x.to_string()); return true; } };
            crate::toast(w.clone(), "Getting it. The pages turn English when it's there".into());
            crate::rt().spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let Some(j) = e.app.jobs.get(id) else { return };
                    match j.status.as_str() {
                        "done" => { let _ = w.upgrade_in_event_loop(|ui| { let rs = ui.global::<ReaderState>(); if rs.get_open() && rs.get_kind() == "images" { set(&ui, true); } }); return; }
                        "error" => return crate::toast(w, format!("That didn't work: {}", j.error.lines().next().unwrap_or(""))),
                        "cancelled" => return,
                        _ => {}
                    }
                }
            });
        }
        "eyes-delete" => { if let Some(e) = reader::engine() { let w = ui.as_weak(); crate::rt().spawn_blocking(move || { lumen::eyes::delete(&e.app); crate::settings::reload(w); }); } }
        _ => return false,
    }
    true
}

/// The next page to do: the one you're on, then the ones after it, then the one before.
fn next(ui: &AppWindow) -> Option<usize> {
    let rs = ui.global::<ReaderState>();
    let pages = rs.get_pages();
    let at = reader::with(|o| o.at);
    (at..at + AHEAD + 1).chain(at.checked_sub(1)).find(|i| pages.row_data(*i).is_some_and(|p| p.has_image) && reader::with(|o| o.english.get(*i) == Some(&false)))
}
fn note(ui: &AppWindow) {
    let rs = ui.global::<ReaderState>();
    let waiting = rs.get_english() && reader::with(|o| o.english.get(o.at) == Some(&false));
    let n = if waiting { "Translating this page…" } else { "" };
    if rs.get_english_note() != n { rs.set_english_note(n.into()); }
}

/// After a page was shown, turned to, or done.
pub fn go_on(ui: &AppWindow) {
    note(ui);
    let rs = ui.global::<ReaderState>();
    if !rs.get_open() || !rs.get_english() || reader::with(|o| o.translating) { return; }
    let (Some(i), Some(engine)) = (next(ui), reader::engine()) else { return };
    let (path, gen, width) = reader::with(|o| { o.translating = true; (o.pages[i].clone(), o.gen, o.width_px) });
    let cut = rs.get_cut() && rs.get_mode() != "webtoon";
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = async {
            let b = engine.bytes(&path).await?;
            let Some(en) = lumen::eyes::page(&engine.app, b).await? else { return anyhow::Ok(None) };
            Ok(tokio::task::spawn_blocking(move || reader::decode_page(&en, width, cut)).await?)
        }.await;
        let _ = w.upgrade_in_event_loop(move |ui| {
            if reader::with(|o| o.gen) != gen { return; }
            reader::with(|o| { o.translating = false; if let Some(x) = o.english.get_mut(i) { *x = true; } });
            let rs = ui.global::<ReaderState>();
            match r {
                Ok(Some((pix, ratio))) => if rs.get_english() { let m = rs.get_pages(); if let Some(mut p) = m.row_data(i) { p.image = pix.to_image(); p.parts = Default::default(); p.has_image = true; p.ratio = ratio; m.set_row_data(i, p); } },
                Ok(None) => {}
                // (the pages stay as they are; asking again for every page would only say the same)
                Err(e) => { rs.set_english(false); crate::toast(ui.as_weak(), format!("Couldn't translate: {e}")); }
            }
            go_on(&ui);
        });
    });
}

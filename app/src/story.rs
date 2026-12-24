//! "Same story" on a title's page: its manga, novel, book, opening and soundtrack (src/story.rs of the engine finds them).
use crate::{images, AppWindow, DetailState, StoryCard};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc};

thread_local! { static L: RefCell<(u64, Vec<Value>)> = const { RefCell::new((0, vec![])) }; }

/// `path`: /api/story/{type}/{id} or /api/story-of/{source}.
pub fn load(ui: &AppWindow, path: String) {
    let gen = L.with(|l| { let mut l = l.borrow_mut(); l.0 += 1; l.1.clear(); l.0 });
    ui.global::<DetailState>().set_story(ModelRc::default());
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let (w, px) = (ui.as_weak(), (48.0 * ui.window().scale_factor()) as u32);
    crate::rt().spawn(async move {
        let v = engine.call("GET", &path, None).await.unwrap_or(json!([]));
        let cards = v.as_array().cloned().unwrap_or_default();
        if cards.is_empty() { return; }
        let (c2, w2) = (cards.clone(), w.clone());
        let _ = w.upgrade_in_event_loop(move |ui| {
            if L.with(|l| l.borrow().0) != gen { return; }
            let s = |c: &Value, k: &str| c[k].as_str().unwrap_or("").to_string();
            ui.global::<DetailState>().set_story(ModelRc::from(Rc::new(VecModel::from(c2.iter().map(|c| StoryCard { title: s(c, "title").into(), sub: s(c, "sub").into(), kind: s(c, "kind").into(), image: Default::default(), has_image: false }).collect::<Vec<_>>()))));
            L.with(|l| l.borrow_mut().1 = c2);
        });
        for (i, c) in cards.iter().enumerate() {
            let Some(u) = c["cover"].as_str().filter(|u| !u.is_empty()) else { continue };
            let Some(img) = images::load(&engine, u, px, px, images::Slot::Square).await else { continue };
            let _ = w2.upgrade_in_event_loop(move |ui| {
                if L.with(|l| l.borrow().0) != gen { return; }
                let m = ui.global::<DetailState>().get_story();
                if let Some(mut c) = m.row_data(i) { c.image = img.to_image(); c.has_image = true; m.set_row_data(i, c); }
            });
        }
    });
}
pub fn open(ui: &AppWindow, i: usize) {
    let Some(c) = L.with(|l| l.borrow().1.get(i).cloned()) else { return };
    let title = c["title"].as_str().unwrap_or("").to_string();
    match c["kind"].as_str().unwrap_or("") {
        "manga" => crate::manga::find_for(ui, &title),
        "novel" => crate::read::find_book(ui, title, 2),
        "book" => crate::read::find_book(ui, title, 1),
        "album" => crate::music::open_yt(ui, c["v"].clone()),
        "song" => {
            let Some(engine) = crate::ENGINE.get().cloned() else { return };
            let w = ui.as_weak();
            let q = format!("{title} {}", c["artist"].as_str().unwrap_or("").split(',').next().unwrap_or(""));
            crate::toast(w.clone(), format!("Looking for “{title}”…"));
            crate::rt().spawn(async move {
                let r = lumen::yt::music_search(&engine.app, &q, "songs").await;
                let _ = w.upgrade_in_event_loop(move |ui| match r.ok().and_then(|l| l.into_iter().find(|v| v["kind"] == "song")) {
                    Some(v) => crate::music::open_yt(&ui, v),
                    None => crate::toast(ui.as_weak(), format!("Couldn't find “{title}” on YouTube Music")),
                });
            });
        }
        _ => {}
    }
}

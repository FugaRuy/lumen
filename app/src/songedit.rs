//! Changing a song's title, artist, album and cover (the song menu → Edit). What's kept: src/songs.rs of the engine.
use crate::{images, AppWindow, SongEdit};
use serde_json::{json, Value};
use slint::ComponentHandle;
use std::path::PathBuf;

fn show(ui: &AppWindow, v: &Value) {
    let e = ui.global::<SongEdit>();
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    e.set_title(s("title").into()); e.set_artist(s("artist").into()); e.set_album(s("album").into());
    e.set_edited(v["edited"] == true);
}
pub fn open(ui: &AppWindow, id: i64) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let e = ui.global::<SongEdit>();
    e.set_id(id as i32); e.set_picture("".into()); e.set_cover(Default::default()); e.set_has_cover(false); e.set_busy(false);
    let art = engine.app.db.item(id).map(|i| crate::music::art_path(&crate::music::q_of(&i))).unwrap_or_default();
    let (w, px) = (ui.as_weak(), (128.0 * ui.window().scale_factor()) as u32);
    crate::rt().spawn(async move {
        let v = engine.call("GET", &format!("/api/items/{id}/song"), None).await;
        let w2 = w.clone();
        let _ = w.upgrade_in_event_loop(move |ui| match v {
            Ok(v) => { show(&ui, &v); ui.global::<SongEdit>().set_open(true); }
            Err(e) => crate::toast(ui.as_weak(), crate::manga::plain(&e.to_string())),
        });
        if art.is_empty() { return; }
        if let Some(p) = images::load(&engine, &art, px, px, images::Slot::Square).await {
            let _ = w2.upgrade_in_event_loop(move |ui| { let e = ui.global::<SongEdit>(); if e.get_id() as i64 == id && e.get_picture().is_empty() { e.set_cover(p.to_image()); e.set_has_cover(true); } });
        }
    });
}
/// A picture came back from the phone's picker.
pub fn picked(ui: &AppWindow, f: PathBuf) {
    let (w, px) = (ui.as_weak(), (128.0 * ui.window().scale_factor()) as u32);
    crate::rt().spawn_blocking(move || {
        let p = std::fs::read(&f).ok().and_then(|b| images::prepare(&b, px, px, images::Slot::Square));
        let _ = w.upgrade_in_event_loop(move |ui| match p {
            Some(p) => { let e = ui.global::<SongEdit>(); e.set_cover(p.to_image()); e.set_has_cover(true); e.set_picture(f.to_string_lossy().as_ref().into()); }
            None => crate::toast(ui.as_weak(), "That file isn't a picture".into()),
        });
    });
}
fn send(ui: &AppWindow, body: Value, said: &'static str) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let e = ui.global::<SongEdit>();
    let id = e.get_id() as i64;
    e.set_busy(true);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("POST", &format!("/api/items/{id}/song"), Some(body)).await;
        let _ = w.upgrade_in_event_loop(move |ui| {
            let e = ui.global::<SongEdit>();
            e.set_busy(false);
            match r {
                Ok(_) => { e.set_open(false); ui.invoke_focus_keys(); crate::music::renamed(&ui, id); crate::toast(ui.as_weak(), said.into()); }
                Err(x) => crate::toast(ui.as_weak(), crate::manga::plain(&x.to_string())),
            }
        });
    });
}
pub fn wire(ui: &AppWindow) {
    let e = ui.global::<SongEdit>();
    let w = ui.as_weak();
    e.on_save(move || { if let Some(ui) = w.upgrade() { let e = ui.global::<SongEdit>(); let b = json!({ "title": e.get_title().as_str(), "artist": e.get_artist().as_str(), "album": e.get_album().as_str(), "cover": e.get_picture().as_str() }); send(&ui, b, "Saved"); } });
    let w = ui.as_weak();
    e.on_put_back(move || { if let Some(ui) = w.upgrade() { send(&ui, json!({ "reset": true }), "It's as it was again"); } });
    e.on_choose(|| crate::jvm::pick_files("songcover", false));
    let w = ui.as_weak();
    e.on_close(move || { if let Some(ui) = w.upgrade() { back(&ui); } });
}
pub fn back(ui: &AppWindow) -> bool { let e = ui.global::<SongEdit>(); if !e.get_open() { return false; } e.set_open(false); ui.invoke_focus_keys(); true }

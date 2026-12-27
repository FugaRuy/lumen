//! "Pick for me" (src/pick.rs of the engine draws the cards and which one it will be; the strip on the screen only shows it).
use crate::{images, AppWindow, PickCard, PickState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct St { cards: Vec<Value>, gen: u64, next: Option<Value>, used: bool }
thread_local! { static S: RefCell<St> = RefCell::default(); }
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { S.with(|s| f(&mut s.borrow_mut())) }
const KINDS: [&str; 3] = ["watch", "read", "listen"];

pub fn open(ui: &AppWindow, kind: i32) {
    let p = ui.global::<PickState>();
    p.set_kind(kind);
    p.set_open(true);
    load(ui);
}
fn ask(ui: &AppWindow, then: impl FnOnce(&AppWindow, Result<Value, String>) + Send + 'static) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let p = ui.global::<PickState>();
    let path = format!("/api/pick?kind={}&minutes={}", KINDS[p.get_kind().clamp(0, 2) as usize], p.get_minutes());
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = engine.call("GET", &path, None).await.map_err(|e| crate::manga::plain(&e.to_string()));
        let _ = w.upgrade_in_event_loop(move |ui| then(&ui, r));
    });
}
fn load(ui: &AppWindow) {
    let gen = with(|s| { s.gen += 1; s.next = None; s.gen });
    let p = ui.global::<PickState>();
    p.set_cards(ModelRc::default()); p.set_landed(false); p.set_spinning(false); p.set_note("".into()); p.set_loading(true);
    ask(ui, move |ui, r| {
        if with(|s| s.gen) != gen { return; }
        ui.global::<PickState>().set_loading(false);
        match r { Ok(v) => show(ui, v), Err(e) => ui.global::<PickState>().set_note(e.into()) }
    });
}
fn show(ui: &AppWindow, v: Value) {
    let p = ui.global::<PickState>();
    let cards = v["cards"].as_array().cloned().unwrap_or_default();
    if cards.is_empty() { p.set_note(match p.get_kind() { 0 => "Nothing to choose from yet. Watch something first, or go for more time.", 1 => "Nothing to choose from yet. Add a book, or a manga source in Settings.", _ => "Nothing to choose from yet. Play a few songs first." }.into()); }
    let s = |c: &Value, k: &str| c[k].as_str().unwrap_or("").to_string();
    p.set_pick(v["pick"].as_i64().unwrap_or(0) as i32);
    p.set_at(0); p.set_landed(false);
    p.set_cards(ModelRc::from(Rc::new(VecModel::from(cards.iter().map(|c| PickCard { title: s(c, "title").into(), sub: s(c, "sub").into(), because: s(c, "because").into(), why: s(c, "why").into(), image: Default::default(), has_image: false }).collect::<Vec<_>>()))));
    let gen = with(|x| { x.gen += 1; x.cards = cards.clone(); x.used = false; x.gen });
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let (w, f, square) = (ui.as_weak(), ui.window().scale_factor(), p.get_kind() == 2);
    let (pw, ph) = if square { ((190.0 * f) as u32, (190.0 * f) as u32) } else { ((166.0 * f) as u32, (249.0 * f) as u32) };
    for (i, c) in cards.into_iter().enumerate() {
        let (engine, w) = (engine.clone(), w.clone());
        crate::rt().spawn(async move {
            // Its own cover in the library first, else the poster from the list.
            for path in [c["open"]["cover"].as_str(), c["poster"].as_str()].into_iter().flatten().filter(|p| !p.is_empty()) {
                let Some(img) = images::load(&engine, path, pw, ph, if square { images::Slot::Square } else { images::Slot::Shaped }).await else { continue };
                let _ = w.upgrade_in_event_loop(move |ui| {
                    if with(|s| s.gen) != gen { return; }
                    let m = ui.global::<PickState>().get_cards();
                    if let Some(mut c) = m.row_data(i) { c.image = img.to_image(); c.has_image = true; m.set_row_data(i, c); }
                });
                return;
            }
        });
    }
}
fn spin(ui: &AppWindow) {
    let p = ui.global::<PickState>();
    // The second time: other cards, fetched while you looked at the first one.
    if with(|s| s.used) { match with(|s| s.next.take()) { Some(v) => show(ui, v), None => { load(ui); return; } } }
    let n = p.get_cards().row_count() as i32;
    if n == 0 { return; }
    with(|s| s.used = true);
    p.set_landed(false);
    p.set_still(crate::size::STILL.load(std::sync::atomic::Ordering::Relaxed));
    p.set_spinning(true);
    p.set_at(n * (40 / n).max(3) + p.get_pick());
}
fn go(ui: &AppWindow) {
    let p = ui.global::<PickState>();
    let Some(o) = with(|s| s.cards.get(p.get_pick() as usize).map(|c| c["open"].clone())) else { return };
    let s = |k: &str| o[k].as_str().unwrap_or("").to_string();
    let id = o["id"].as_i64();
    match o["to"].as_str().unwrap_or("") {
        "source" => if let Some(id) = id { crate::detail::open(ui, id) },
        "show" => crate::discover::open_show(ui, s("type"), s("id"), s("name"), s("poster")),
        "read" => if let Some(id) = id { crate::reader::open(ui, id) },
        "manga-new" => {
            if let Some(id) = id { crate::read::open_page(ui, true, id); return; }
            let Some(engine) = crate::ENGINE.get().cloned() else { return };
            let w = ui.as_weak();
            crate::rt().spawn(async move {
                let r = engine.call("POST", "/api/manga/open", Some(json!({ "src": o["src"], "url": o["url"], "title": o["title"], "cover": o["cover_src"] }))).await;
                let _ = w.upgrade_in_event_loop(move |ui| match r { Ok(v) => if let Some(id) = v["id"].as_i64() { crate::read::open_page(&ui, true, id) }, Err(e) => crate::toast(ui.as_weak(), crate::manga::plain(&e.to_string())) });
            });
        }
        "find-book" => crate::read::find_book(ui, s("q"), 1),
        "song" => crate::music::open_yt(ui, o["v"].clone()),
        _ => {}
    }
}
pub fn back(ui: &AppWindow) -> bool { let p = ui.global::<PickState>(); if !p.get_open() { return false; } p.set_open(false); p.set_spinning(false); with(|s| s.gen += 1); true }

pub fn wire(ui: &AppWindow) {
    let p = ui.global::<PickState>();
    macro_rules! on { ($f:ident, |$u:ident $(, $a:ident)*| $b:expr) => { { let w = ui.as_weak(); p.$f(move |$($a),*| { if let Some(ui) = w.upgrade() { let $u = &ui; $b } }); } } }
    on!(on_choose, |ui, k, m| { let p = ui.global::<PickState>(); if p.get_kind() == k && p.get_minutes() == m && !p.get_landed() && p.get_cards().row_count() > 0 { return; } p.set_kind(k); p.set_minutes(m); load(ui); });
    on!(on_spin, |ui| spin(ui));
    on!(on_go, |ui| go(ui));
    on!(on_back, |ui| { back(ui); });
    on!(on_landed_now, |ui| { let gen = with(|s| s.gen); ask(ui, move |_, r| if let Ok(v) = r { with(|s| if s.gen == gen { s.next = Some(v) }) }); });
}

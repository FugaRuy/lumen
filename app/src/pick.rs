//! "Pick for me" (src/pick.rs of the engine draws the cards and which one it will be; the strip on the screen only shows it).
use crate::model;
use crate::{images, AppWindow, PickCard, PickState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc};
use std::cell::RefCell;

#[derive(Default)]
struct St { cards: Vec<Value>, gen: u64, next: Option<Value>, used: bool, now: Value, past: Vec<Value> }
thread_local! { static S: RefCell<St> = RefCell::default(); }
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { S.with(|s| f(&mut s.borrow_mut())) }
const KINDS: [&str; 3] = ["watch", "read", "listen"];
const FROM: [&str; 3] = ["all", "mine", "new"];
const RATED: [&str; 4] = ["", "6", "7", "8"];
const YEARS: [&str; 4] = ["", "2020-2100", "2000-2019", "1870-1999"];
fn whats(kind: i32) -> [&'static str; 3] { if kind == 1 { ["", "manga", "book"] } else { ["", "movie", "series"] } }
fn kind(ui: &AppWindow) -> &'static str { KINDS[ui.global::<PickState>().get_kind().clamp(0, 2) as usize] }

pub fn open(ui: &AppWindow, kind: i32) {
    let p = ui.global::<PickState>();
    p.set_kind(kind);
    p.set_wanting(false);
    p.set_open(true);
    with(|s| s.past.clear());
    load(ui, false);
}
/// `first`: something to tell the engine before it makes a wheel. `want`: with what you chose in the sheet (else: as you left it).
fn ask(ui: &AppWindow, first: Option<Value>, want: bool, then: impl FnOnce(&AppWindow, Result<Value, String>) + Send + 'static) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let p = ui.global::<PickState>();
    let mut path = format!("/api/pick?kind={}&minutes={}", kind(ui), if p.get_kind() == 0 { p.get_minutes() } else { 0 });
    let at = |l: &[&'static str], i: i32| l.get(i.max(0) as usize).copied().unwrap_or("");
    if want { path += &format!("&from={}&what={}&genre={}&rating={}&years={}", at(&FROM, p.get_from()), at(&whats(p.get_kind()), p.get_what()), lumen::words::enc(&p.get_genre()), at(&RATED, p.get_rated()), at(&YEARS, p.get_age())); }
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        if let Some(b) = first { let _ = engine.call("POST", "/api/pick", Some(b)).await; }
        let r = engine.call("GET", &path, None).await.map_err(|e| crate::manga::plain(&e.to_string()));
        let _ = w.upgrade_in_event_loop(move |ui| then(&ui, r));
    });
}
fn tell(b: Value) { if let Some(engine) = crate::ENGINE.get().cloned() { crate::rt().spawn(async move { let _ = engine.call("POST", "/api/pick", Some(b)).await; }); } }
fn load(ui: &AppWindow, want: bool) {
    let gen = with(|s| { s.gen += 1; s.next = None; s.gen });
    let p = ui.global::<PickState>();
    p.set_cards(ModelRc::default()); p.set_landed(false); p.set_spinning(false); p.set_note("".into()); p.set_loading(true); p.set_lost(false); p.set_earlier(false);
    ask(ui, None, want, move |ui, r| {
        if with(|s| s.gen) != gen { return; }
        ui.global::<PickState>().set_loading(false);
        match r { Ok(v) => show(ui, v), Err(e) => ui.global::<PickState>().set_note(e.into()) }
    });
}
fn show(ui: &AppWindow, v: Value) {
    let p = ui.global::<PickState>();
    let cards = v["cards"].as_array().cloned().unwrap_or_default();
    let w = &v["want"];
    let at = |l: &[&str], k: &str| l.iter().position(|x| Some(*x) == w[k].as_str()).unwrap_or(0) as i32;
    p.set_from(at(&FROM, "from")); p.set_what(at(&whats(p.get_kind()), "what")); p.set_rated(at(&RATED, "rating")); p.set_age(at(&YEARS, "years")); p.set_genre(w["genre"].as_str().unwrap_or("").into());
    p.set_genres(model(v["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()).map(slint::SharedString::from).collect::<Vec<_>>()));
    p.set_past(v["past"].as_i64().unwrap_or(0) as i32); p.set_lost(v["lost"] == true); p.set_limits(limits(ui).into()); p.set_changed(false);
    if cards.is_empty() {
        p.set_note(if v["lost"] == true { "There's no internet, and nothing for this is on your phone." }
            else if !p.get_limits().is_empty() || (p.get_kind() == 0 && p.get_minutes() > 0) { "Nothing fits what you chose. Take something off, or go for more time." }
            else { match p.get_kind() { 0 => "Nothing to choose from yet. Add an add-on in Settings, or something to watch.", 1 => "Nothing to choose from yet. Add a book, or a manga source in Settings.", _ => "Nothing to choose from yet. Play a few songs first." } }.into());
        with(|x| { x.gen += 1; x.cards.clear(); });
        return;
    }
    let s = |c: &Value, k: &str| c[k].as_str().unwrap_or("").to_string();
    p.set_pick(v["pick"].as_i64().unwrap_or(0) as i32);
    p.set_at(0); p.set_landed(false);
    p.set_cards(model(cards.iter().map(|c| PickCard { title: s(c, "title").into(), sub: s(c, "sub").into(), because: s(c, "because").into(), why: s(c, "why").into(), image: Default::default(), has_image: false }).collect::<Vec<_>>()));
    let gen = with(|x| { x.gen += 1; x.cards = cards.clone(); x.used = false; x.now = v.clone(); x.gen });
    p.set_earlier(with(|x| !x.past.is_empty()));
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
/// "Only movies · Horror · rated 7 or more".
fn limits(ui: &AppWindow) -> String {
    let p = ui.global::<PickState>();
    let mut l: Vec<String> = vec![];
    match (p.get_kind(), p.get_what()) { (0, 1) => l.push("Only movies".into()), (0, 2) => l.push("Only shows".into()), (1, 1) => l.push("Only manga".into()), (1, 2) => l.push("Only books".into()), _ => {} }
    match p.get_from() { 1 => l.push("only yours".into()), 2 => l.push("only new to you".into()), _ => {} }
    if !p.get_genre().is_empty() { l.push(p.get_genre().to_lowercase()); }
    if p.get_rated() > 0 { l.push(format!("rated {} or more", RATED[p.get_rated().clamp(0, 3) as usize])); }
    match p.get_age() { 1 => l.push("since 2020".into()), 2 => l.push("2000–2019".into()), 3 => l.push("before 2000".into()), _ => {} }
    let t = l.join(" · ");
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
/// The one the wheel stopped at.
fn won(ui: &AppWindow) -> Option<Value> { let i = ui.global::<PickState>().get_pick(); with(|s| s.cards.get(i.max(0) as usize).cloned()) }
/// It stopped: tell the engine what came by, and get the next wheel ready while you look at this one.
fn stopped(ui: &AppWindow) {
    let (gen, shown) = with(|s| (s.gen, s.cards.iter().map(|c| c["key"].clone()).collect::<Vec<_>>()));
    let Some(c) = won(ui) else { return };
    let kind = kind(ui);
    ask(ui, Some(json!({ "kind": kind, "shown": shown, "landed": c["key"] })), false, move |ui, r| if let Ok(v) = r { if with(|s| s.gen) != gen { return; } ui.global::<PickState>().set_past(v["past"].as_i64().unwrap_or(0) as i32); with(|s| s.next = Some(v)); });
}
fn not_for_me(ui: &AppWindow) {
    let Some(c) = won(ui) else { return };
    let (kind, key) = (kind(ui), c["key"].clone());
    tell(json!({ "kind": kind, "landed": key, "never": true }));
    crate::toast_with(ui.as_weak(), format!("{} won't come up again", c["title"].as_str().unwrap_or("It")), "Undo", move |_| tell(json!({ "kind": kind, "landed": key, "undo": true })));
    spin(ui);
}
/// The one before this: tapped "Again" a moment too soon.
fn previous(ui: &AppWindow) {
    let Some(v) = with(|s| s.past.pop()) else { return };
    let next = with(|s| s.next.take());
    show(ui, v);
    with(|s| { s.used = true; s.next = next; });
    let p = ui.global::<PickState>();
    p.set_spinning(false); p.set_at(p.get_cards().row_count() as i32 + p.get_pick()); p.set_landed(true);
}
fn spin(ui: &AppWindow) {
    let p = ui.global::<PickState>();
    // The second time: other cards, fetched while you looked at the first one.
    if with(|s| s.used) {
        with(|s| { let v = s.now.clone(); s.past.push(v); if s.past.len() > 20 { s.past.remove(0); } });
        match with(|s| s.next.take()) { Some(v) => show(ui, v), None => { load(ui, false); return; } } }
    let n = p.get_cards().row_count() as i32;
    if n == 0 { return; }
    with(|s| s.used = true);
    p.set_landed(false);
    p.set_still(crate::size::STILL.load(std::sync::atomic::Ordering::Relaxed));
    p.set_spinning(true);
    p.set_at(n * (30 / n).max(2) + p.get_pick());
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
pub fn back(ui: &AppWindow) -> bool { let p = ui.global::<PickState>(); if !p.get_open() { return false; } if p.get_wanting() { done(ui); return true; } p.set_open(false); p.set_spinning(false); with(|s| s.gen += 1); true }

/// The sheet closes: other cards when something was changed.
fn done(ui: &AppWindow) { let p = ui.global::<PickState>(); p.set_wanting(false); if p.get_changed() { p.set_changed(false); load(ui, true); } }

pub fn wire(ui: &AppWindow) {
    let p = ui.global::<PickState>();
    macro_rules! on { ($f:ident, |$u:ident $(, $a:ident)*| $b:expr) => { { let w = ui.as_weak(); p.$f(move |$($a),*| { if let Some(ui) = w.upgrade() { let $u = &ui; $b } }); } } }
    on!(on_choose, |ui, k, m| { let p = ui.global::<PickState>(); if p.get_kind() == k && p.get_minutes() == m && !p.get_landed() && p.get_cards().row_count() > 0 { return; } if p.get_kind() != k { with(|s| s.past.clear()); } p.set_kind(k); p.set_minutes(m); load(ui, false); });
    on!(on_spin, |ui| spin(ui));
    on!(on_go, |ui| go(ui));
    on!(on_back, |ui| { back(ui); });
    on!(on_landed_now, |ui| stopped(ui));
    on!(on_done, |ui| done(ui));
    on!(on_clear, |ui| { let p = ui.global::<PickState>(); p.set_from(0); p.set_what(0); p.set_rated(0); p.set_age(0); p.set_genre("".into()); if !p.get_wanting() { p.set_minutes(0); } p.set_changed(true); });
    on!(on_forget, |ui| { let p = ui.global::<PickState>(); p.set_past(0); p.set_changed(true); tell(json!({ "kind": kind(ui), "forget": true })); crate::toast(ui.as_weak(), "Everything can come up again".into()); });
    on!(on_not_for_me, |ui| not_for_me(ui));
    on!(on_previous, |ui| previous(ui));
}

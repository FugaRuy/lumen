//! What the tabs are made of. A tab holds one or more apps: Lumen's own part, the ones that are inside Lumen as programs of
//! their own (android/music, android/aeri-in-lumen), and apps on your phone. You tick which (Settings, Apps in the tabs).
//! With one, the tab is that one. With more, it shows a panel for each (app/ui/hub.slint); the ones for YouTube Music share a panel.

use crate::images::{self, Slot};
use crate::{model, AppWindow, Door, HubState, Icons, Part, SetRow};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place { Own(i32), Inside, Phone }
#[derive(Clone, Debug)]
pub struct App { id: String, name: String, music: bool, place: Place }
pub struct Group { hub: i32, key: &'static str, name: &'static str, known: &'static [(&'static str, &'static str, bool, Place)] }

const GROUPS: [Group; 3] = [
    Group { hub: crate::HUB_YOUTUBE, key: "youtube", name: "YouTube", known: &[
        ("limusic", "Limusic", true, Place::Inside), ("aeri", "Aeri", true, Place::Inside), ("own-music", "Lumen's own", true, Place::Own(crate::TAB_MUSIC)),
        ("own-youtube", "YouTube", false, Place::Own(crate::TAB_YOUTUBE))] },
    Group { hub: crate::HUB_WATCH, key: "watch", name: "Watch", known: &[
        ("own-watch", "Movies and shows", false, Place::Own(crate::TAB_WATCH)), ("stremio", "Stremio", false, Place::Inside), (STREMIO_APP, "Stremio", false, Place::Phone), ("nuvio", "Nuvio", false, Place::Inside), (NUVIO_APP, "Nuvio", false, Place::Phone)] },
    Group { hub: crate::HUB_READ, key: "read", name: "Read", known: &[("own-read", "Manga and books", false, Place::Own(crate::TAB_READ))] },
];
/// Their own apps. Only offered when they're on the phone: both are in Lumen as well (stremio.rs, android/nuvio-in-lumen).
const STREMIO_APP: &str = "com.stremio.one";
const NUVIO_APP: &str = "com.nuvio.app";


/// How to keep what's in them: Lumen's backup hasn't got it (it holds their sign-ins too, and those never go in ours).
pub const KEEP: (&str, &str) = ("Limusic and Aeri keep their own backups", "Lumen's backup has Nuvio in it, but not your library in those two. Before you uninstall: in Limusic, Settings, Data, Backup. In Aeri, Settings, Backup, Save a backup.");
pub const MAKER: (&str, &str) = ("Made by others", "Limusic by SimoHypers, Aeri by grapedjuice and Nuvio by NuvioMedia, on github.com. Free software (GPL-3.0). What's different inside Lumen: github.com/FugaRuy/lumen, in the folder android. Stremio is its own website, web.stremio.com.");

/// A picture that's more see-through than a circle would be, such as a mark by itself: it gets something light behind it, or its own colours on the panel hide it.
fn loose(rgba: &[u8]) -> bool { let n = rgba.len() / 4; n > 0 && rgba.chunks_exact(4).filter(|p| p[3] > 128).count() * 100 / n < 68 }

/// Limusic and Aeri are in this Lumen. (Not in the preview, and not on Android 8.)
pub fn have() -> bool {
    static HAVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let look = || there("limusic");
    if cfg!(target_os = "android") { *HAVE.get_or_init(look) } else { look() }
}
fn there(id: &str) -> bool { !crate::jvm::present(&[id.to_string()]).is_empty() }

/// Everything that can be in a tab: what Lumen knows, and what you added from your phone.
fn all(g: &Group) -> Vec<App> {
    let mut l: Vec<App> = g.known.iter().filter(|k| match k.0 { "stremio" => cfg!(target_os = "android") || there("stremio"), "nuvio" | STREMIO_APP | NUVIO_APP => there(k.0), _ => k.3 != Place::Inside || have() }).map(|k| App { id: k.0.into(), name: k.1.into(), music: k.2, place: k.3 }).collect();
    for a in crate::settings::local()["hub_more"][g.key].as_array().into_iter().flatten() {
        let (id, name) = (a["id"].as_str().unwrap_or(""), a["name"].as_str().unwrap_or(""));
        if !id.is_empty() && !l.iter().any(|x| x.id == id) { l.push(App { id: id.into(), name: name.into(), music: a["music"] == true && g.hub == crate::HUB_YOUTUBE, place: Place::Phone }); }
    }
    // (two with the same name: the one inside Lumen, and its own app)
    let names: Vec<String> = l.iter().map(|a| a.name.clone()).collect();
    for (i, a) in l.iter_mut().enumerate() { if names[..i].contains(&a.name) { a.name += " (its own app)"; } }
    l
}
/// The ones you ticked. Never none: Lumen's own part is there then.
fn ticked(g: &Group) -> Vec<App> {
    let l = all(g);
    let on = crate::settings::local()["hub"][g.key].clone();
    // (their own apps only when you ask for them: the ones in Lumen are there)
    let Some(on) = on.as_array() else { return l.into_iter().filter(|a| a.id != STREMIO_APP && a.id != NUVIO_APP).collect() };
    // The first versions with tabs had only those. Not on the phone (any more): then it's the one in Lumen.
    let instead = |a: &App| [("stremio", STREMIO_APP), ("nuvio", NUVIO_APP)].iter().find(|x| x.0 == a.id && !l.iter().any(|a| a.id == x.1)).map(|x| x.1);
    let some: Vec<App> = l.iter().filter(|a| on.iter().any(|o| o.as_str() == Some(&a.id) || o.as_str().is_some() && o.as_str() == instead(a))).cloned().collect();
    if some.is_empty() { l.into_iter().filter(|a| matches!(a.place, Place::Own(_))).collect() } else { some }
}
/// Which of the ones for YouTube Music opens when you tap the panel itself: the one you had last.
fn pick(l: &[App]) -> Option<String> {
    let s = crate::settings::local();
    // (up to version 124 the Music button had one of its own)
    let last = s["music_pick"].as_str().map(String::from).or_else(|| s["music_app"]["id"].as_str().map(|i| if i == "own" { "own-music".into() } else { i.to_string() }));
    let music = || l.iter().filter(|a| a.music);
    music().find(|a| Some(&a.id) == last.as_ref()).or_else(|| music().next()).map(|a| a.id.clone())
}

/// Which button of the bar a tab belongs to.
pub fn button(tab: i32) -> usize { match tab { crate::TAB_MUSIC | crate::TAB_YOUTUBE | crate::HUB_YOUTUBE => 0, crate::TAB_WATCH | crate::HUB_WATCH => 1, crate::TAB_READ | crate::HUB_READ => 2, _ => 3 } }
/// Where a button goes when it doesn't open another app.
fn start_of(i: usize) -> i32 {
    let l = ticked(&GROUPS[i]);
    match l.as_slice() { [App { place: Place::Own(t), .. }] => *t, _ => GROUPS[i].hub }
}
/// The tab Lumen opens with, and where Back ends.
pub fn home() -> i32 { checks().unwrap_or_else(|| start_of(0)) }
/// For the checks of one part (tests/ui): Lumen opens there, and Back ends there.
fn checks() -> Option<i32> { if cfg!(target_os = "android") { return None; } std::env::var("LUMEN_HOME").ok()?.parse().ok() }
/// Back on a tab, when nothing on it is open: from Lumen's own part to the panels it's one of, then home, then out.
pub fn back(ui: &AppWindow) -> bool {
    let (t, b) = (ui.get_tab(), button(ui.get_tab()));
    let to = if b < 3 && start_of(b) != t && checks().is_none() { start_of(b) } else { home() };
    if to == t { return false; }
    crate::go(ui, to);
    true
}

/// A button of the bar.
fn press(ui: &AppWindow, i: usize) {
    let t = ui.get_tab();
    if i > 2 { if t == crate::TAB_SETTINGS { ui.invoke_tab_reselected(t) } else { crate::go(ui, crate::TAB_SETTINGS) } return; }
    let l = ticked(&GROUPS[i]);
    if let [a] = l.as_slice() {
        if a.place == Place::Own(t) { ui.invoke_tab_reselected(t) } else { open(ui, a) }
        return;
    }
    if t == GROUPS[i].hub { return; }
    // You're in one of its parts: first to the top of it, as in every app; from there to the panels.
    if button(t) == i && !ui.global::<crate::Tops>().get_at() { ui.invoke_tab_reselected(t); return; }
    crate::go(ui, GROUPS[i].hub);
}
/// Holding a button: straight to any of them.
fn held(ui: &AppWindow, i: usize) {
    use crate::menu::{row, row2};
    if i > 2 { return; }
    let ic = ui.global::<Icons>();
    let l = ticked(&GROUPS[i]);
    let mut rows: Vec<crate::MenuRow> = l.iter().map(|a| {
        let icon = match (a.place, a.music) { (_, true) => ic.get_music_note_fill(), (Place::Own(crate::TAB_READ), _) => ic.get_menu_book_fill(), (Place::Own(crate::TAB_YOUTUBE), _) => ic.get_smart_display_fill(), (Place::Own(_), _) => ic.get_movie_fill(), _ => ic.get_open_in_new() };
        row2(&a.id, icon, &a.name, match (a.place, a.music) { (Place::Phone, _) => "On your phone", (_, true) => "YouTube Music", (Place::Inside, _) => "Inside Lumen", _ => "Lumen" })
    }).collect();
    rows.push(row("choose", ic.get_tune(), "Choose the apps in this tab"));
    crate::menu::open(ui, GROUPS[i].name, "", rows, move |ui, k| match k {
        "choose" => crate::settings::open_page(ui, "apps"),
        k => if let Some(a) = l.iter().find(|a| a.id == k) { if a.music { crate::settings::keep("music_pick", json!(a.id)); } open(ui, a) },
    });
}

fn open(ui: &AppWindow, a: &App) {
    match a.place {
        Place::Own(t) => crate::go(ui, t),
        _ if crate::jvm::open_app(&a.id) => {}
        _ => crate::toast(ui.as_weak(), format!("{} isn't on your phone any more", a.name)),
    }
}

// ---------------------------------------------------------------- the panels

/// The colours of a panel: of Lumen's own parts their tab's, of another app its icon's.
fn paint(d: &mut Door, p: crate::look::Palette) { d.one = p.vivid.color(); d.two = p.glow.color(); d.ink = p.on_vivid.color(); d.on_ink = p.glow2.color(); }
fn doors(g: &Group) -> Vec<Door> {
    let l = ticked(g);
    let mut o: Vec<Door> = vec![];
    if let Some(id) = pick(&l) {
        let music: Vec<&App> = l.iter().filter(|a| a.music).collect();
        let mut d = Door { id: id.as_str().into(), name: "YouTube Music".into(), kind: "record".into(), ..Default::default() };
        // (one app, from your phone: that's the one it is)
        if let [a] = music.as_slice() { if a.place == Place::Phone { d.name = a.name.as_str().into(); d.kind = "app".into(); } }
        if music.len() > 1 { d.parts = model(music.iter().map(|a| Part { id: a.id.as_str().into(), name: a.name.as_str().into(), on: a.id == id }).collect::<Vec<_>>()); }
        let p = if d.kind == "app" { crate::look::named(&d.name) } else { crate::look::tab(crate::TAB_MUSIC as usize) };
        paint(&mut d, p);
        o.push(d);
    }
    for a in l.iter().filter(|a| !a.music) {
        let mut d = Door { id: a.id.as_str().into(), name: a.name.as_str().into(), ..Default::default() };
        d.kind = match a.place { Place::Own(crate::TAB_YOUTUBE) => "frames", Place::Own(crate::TAB_READ) => "books", Place::Own(_) => "posters", _ => "app" }.into();
        d.line = match a.place { Place::Own(crate::TAB_YOUTUBE) => "Videos without ads", Place::Own(crate::TAB_READ) => "Lumen's own reader", Place::Own(_) => "Lumen's own, with your add-ons and downloads", _ => "" }.into();
        paint(&mut d, match a.place { Place::Own(t) => crate::look::tab(t as usize), _ => crate::look::named(&a.name) });
        o.push(d);
    }
    o
}
thread_local! {
    static GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The panels as they were the last time, for each tab: with their pictures, so they're there at once.
    static KEPT: std::cell::RefCell<std::collections::HashMap<i32, Vec<Door>>> = std::cell::RefCell::new(Default::default());
}
/// Changes one panel that's still the same one.
fn change(ui: &AppWindow, gen: u64, i: usize, f: impl FnOnce(&mut Door)) {
    if GEN.get() != gen || !GROUPS.iter().any(|g| g.hub == ui.get_tab()) { return; }
    let m = ui.global::<HubState>().get_doors();
    if let Some(mut d) = m.row_data(i) { f(&mut d); m.set_row_data(i, d); }
    KEPT.with_borrow_mut(|k| k.insert(ui.get_tab(), m.iter().collect()));
}
/// What's on a panel: a line, how far you are, and the pictures (path, and what it is).
fn yours(e: &lumen::Embedded, kind: &str) -> (String, f32, Vec<String>) {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    match kind {
        "record" => {
            let mut l = e.app.db.music_items("", 100_000);
            l.sort_by_key(|i| std::cmp::Reverse(i.last_played));
            (String::new(), 0.0, l.iter().take(1).map(|i| format!("/api/cover/i/{}", i.id)).collect())
        }
        "frames" => {
            let mut l = lumen::yt::history(&e.app, 6);
            let on = l.first().filter(|v| v["watched"] != true && (0.02..0.95).contains(&v["progress"].as_f64().unwrap_or(0.0))).cloned();
            l.extend(lumen::yt::kept_home(&e.app).into_iter().filter(|v| v["kind"] == "video").take(4));
            (on.as_ref().map(|v| format!("Go on: {}", s(v, "title"))).unwrap_or_default(), on.map(|v| v["progress"].as_f64().unwrap_or(0.0) as f32).unwrap_or(0.0), l.iter().map(|v| s(v, "thumb")).filter(|t| !t.is_empty()).take(2).collect())
        }
        "posters" => {
            let going = lumen::watching::going(&e.app, 3).0;
            let line = going.first().and_then(|g| g.item.as_ref()).map(|i| format!("Go on: {}", if i.episode.is_some() && !i.source_title.is_empty() { &i.source_title } else { &i.title })).unwrap_or_default();
            let mut l: Vec<String> = going.iter().filter_map(|g| g.item.as_ref()).map(|i| i.source_id.map(|s| format!("/api/cover/s/{s}")).unwrap_or(format!("/api/cover/i/{}", i.id))).collect();
            l.extend(e.app.db.sources().unwrap_or_default().iter().filter(|s| s.kind != "feed").take(6).map(|s| format!("/api/cover/s/{}", s.id)));
            let mut seen = std::collections::HashSet::new();
            l.retain(|p| seen.insert(p.clone()));
            (line, 0.0, l.into_iter().take(3).collect())
        }
        "books" => {
            let mut l: Vec<Value> = ["manga", "book", "novel"].iter().flat_map(|k| e.app.db.shelves(k)).collect();
            l.sort_by_key(|v| std::cmp::Reverse(v["last_read"].as_i64().unwrap_or(0)));
            (l.first().filter(|v| v["last_read"].as_i64().unwrap_or(0) > 0).map(|v| format!("Go on: {}", s(v, "title"))).unwrap_or_default(), 0.0, l.iter().take(3).filter_map(|v| Some(format!("/api/cover/s/{}", v["id"].as_i64()?))).collect())
        }
        _ => Default::default(),
    }
}
/// The panels of a tab, and then what's on them.
pub fn show(ui: &AppWindow) {
    fill(ui);
    let hs = ui.global::<HubState>();
    hs.set_turn(hs.get_turn() + 1);     // (they come in)
}
/// Settings closed: what's underneath is what you ticked there.
pub fn settled(ui: &AppWindow) {
    let (t, b) = (ui.get_tab(), button(ui.get_tab()));
    if b > 2 { return; }
    let s = start_of(b);
    if t == s && t == GROUPS[b].hub { show(ui); }
    else if t == GROUPS[b].hub || !ticked(&GROUPS[b]).iter().any(|a| a.place == Place::Own(t)) { ui.set_tab(s); crate::show_tab(ui, s); }
}
/// Back in Lumen from another app: maybe one of them is on the phone now, or has gone.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn returned(ui: &AppWindow) { fill(ui); }
fn fill(ui: &AppWindow) {
    let t = ui.get_tab();
    let Some(g) = GROUPS.iter().find(|g| g.hub == t) else { return };
    let hs = ui.global::<HubState>();
    let l = doors(g);
    let gen = GEN.get() + 1;
    GEN.set(gen);
    hs.set_still(crate::size::STILL.load(std::sync::atomic::Ordering::Relaxed));
    hs.set_opening(-1);
    // What was on them the last time stays until there's something else.
    let old = KEPT.with_borrow(|k| k.get(&t).cloned()).unwrap_or_default();
    let l: Vec<Door> = l.into_iter().map(|d| match old.iter().find(|o| o.name == d.name && o.kind == d.kind) {
        Some(o) if d.kind == "app" => Door { id: d.id, parts: d.parts, ..o.clone() },
        Some(o) => Door { a: o.a.clone(), b: o.b.clone(), c: o.c.clone(), n: o.n, line: if o.line.is_empty() { d.line.clone() } else { o.line.clone() }, done: o.done, ..d },
        None => d,
    }).collect();
    let what: Vec<(String, String)> = l.iter().map(|d| (d.kind.to_string(), d.id.to_string())).collect();
    hs.set_doors(model(l));
    let f = ui.window().scale_factor();
    for (i, (kind, id)) in what.into_iter().enumerate() {
        let w = ui.as_weak();
        if kind == "app" {
            crate::rt().spawn_blocking(move || {
                let (there, inside) = (there(&id), id == "stremio" || id == "nuvio");
                let icon = there.then(|| crate::jvm::app_icon(&id)).flatten().and_then(|p| std::fs::read(p).ok()).and_then(|b| images::prepare(&b, 288, 288, Slot::Square));
                // (Stremio and Nuvio have colours of their own here: by their pictures both would be purple)
                let colours = icon.as_ref().filter(|_| !inside).and_then(|p| crate::look::cover(p.pixels()));
                let _ = w.upgrade_in_event_loop(move |ui| change(&ui, gen, i, |d| {
                    d.line = if id == "nuvio" { "Its own app, inside Lumen" } else if inside { "Your add-ons, account and library" } else if there { "On your phone" } else { "Not on your phone any more" }.into();
                    if let Some(p) = colours { paint(d, p); }
                    if let Some(p) = icon { d.n = if loose(p.pixels()) { 2 } else { 1 }; d.a = p.to_image(); } else { d.n = 0; }
                }));
            });
            continue;
        }
        let Some(engine) = crate::ENGINE.get().cloned() else { continue };
        crate::rt().spawn(async move {
            let (e, k) = (engine.clone(), kind.clone());
            let Ok((line, done, paths)) = tokio::task::spawn_blocking(move || yours(&e, &k)).await else { return };
            let _ = w.upgrade_in_event_loop(move |ui| change(&ui, gen, i, |d| { if !line.is_empty() { d.line = line.into(); } d.done = done; }));
            let (pw, ph, slot) = match kind.as_str() { "record" => (220.0, 220.0, Slot::Square), "frames" => (320.0, 180.0, Slot::Shaped), _ => (150.0, 225.0, Slot::Shaped) };
            // (only the ones that have a picture, so no empty one is in front)
            let mut n = 0;
            for p in paths {
                let Some(img) = images::load(&engine, &p, (pw * f) as u32, (ph * f) as u32, slot).await else { continue };
                n += 1;
                let _ = w.upgrade_in_event_loop(move |ui| change(&ui, gen, i, |d| { match n { 1 => d.a = img.to_image(), 2 => d.b = img.to_image(), _ => d.c = img.to_image() } d.n = d.n.max(n); }));
            }
        });
    }
}

// ---------------------------------------------------------------- Settings, Apps in the tabs

/// In a few words: "YouTube 4, Watch 3, Read 1".
pub fn short() -> String { GROUPS.iter().map(|g| format!("{} {}", g.name, ticked(g).len())).collect::<Vec<_>>().join(", ") }
pub fn rows() -> Vec<SetRow> {
    use crate::settings::{header, info, switch, action};
    let mut v = vec![info("What each tab opens", "Tick as many as you use. With one, the tab opens it straight away. With more, you choose on a panel.")];
    for g in &GROUPS {
        v.push(header(g.name));
        let on = ticked(g);
        for a in all(g) {
            let sub = match a.place { Place::Own(crate::TAB_MUSIC) => "Your songs and playlists in Lumen", Place::Own(crate::TAB_YOUTUBE) => "In Lumen, without ads", Place::Own(crate::TAB_WATCH) => "Lumen's own, with your add-ons and downloads", Place::Own(_) => "Lumen's own reader", Place::Inside if a.id == "nuvio" => "The whole app, inside Lumen", Place::Inside if a.id == "stremio" => "Its web version, inside Lumen, with Lumen's player", Place::Inside => "YouTube Music, inside Lumen", Place::Phone => "The app on your phone" };
            let name = if a.id == "own-music" { "Lumen's own music" } else { a.name.as_str() };
            v.push(switch(&format!("hub:{}:{}", g.key, a.id), name, sub, on.iter().any(|o| o.id == a.id)));
        }
        v.push(action(&format!("hub-add:{}", g.key), "Another app on your phone", "Any app you have can be in this tab", "Choose", false));
    }
    if have() { v.push(info(KEEP.0, KEEP.1)); v.push(info(MAKER.0, MAKER.1)); }
    v
}
/// A switch on that page. One is always on.
pub fn tick(ui: &AppWindow, key: &str, on: bool) {
    let mut k = key.splitn(3, ':').skip(1);
    let (Some(g), Some(id)) = (k.next().and_then(|k| GROUPS.iter().find(|g| g.key == k)), k.next()) else { return };
    let mut l: Vec<String> = ticked(g).into_iter().map(|a| a.id).collect();
    if on { if !l.iter().any(|x| x == id) { l.push(id.into()); } } else { l.retain(|x| x != id); }
    if l.is_empty() { crate::toast(ui.as_weak(), "One has to stay on: a tab can't be empty".into()); return; }
    let mut h = crate::settings::local()["hub"].clone();
    if !h.is_object() { h = json!({}); }
    h[g.key] = json!(l);
    crate::settings::keep("hub", h);
    // An app you added yourself and switched off is gone from the list.
    let mut m = crate::settings::local()["hub_more"].clone();
    if !on { if let Some(x) = m[g.key].as_array_mut() { let n = x.len(); x.retain(|a| a["id"].as_str() != Some(id)); if x.len() != n { crate::settings::keep("hub_more", m); } } }
}
/// "Another app on your phone": the list to choose from.
pub fn add(ui: &AppWindow, key: &str) {
    let Some(g) = key.split(':').nth(1).and_then(|k| GROUPS.iter().position(|g| g.key == k)) else { return };
    let w = ui.as_weak();
    crate::rt().spawn_blocking(move || {
        let mut l: Vec<(String, String, bool)> = crate::jvm::phone_apps().lines().filter_map(|l| { let mut p = l.split('\t'); Some((p.next()?.trim().to_string(), p.next()?.trim().to_string(), p.next() == Some("music"))) }).filter(|a| !a.0.is_empty() && !a.1.is_empty() && !matches!(a.0.as_str(), "limusic" | "aeri")).collect();
        l.sort_by_key(|a| a.1.to_lowercase());
        let _ = w.upgrade_in_event_loop(move |ui| {
            let have: Vec<String> = all(&GROUPS[g]).into_iter().map(|a| a.id).collect();
            l.retain(|a| !have.contains(&a.0));
            if l.is_empty() { crate::toast(ui.as_weak(), "Every app on your phone is in this list already".into()); return; }
            let ic = ui.global::<Icons>();
            let rows = l.iter().map(|a| crate::menu::row(&a.0, if a.2 { ic.get_music_note_fill() } else { ic.get_open_in_new() }, &a.1)).collect();
            crate::menu::open(&ui, &format!("In the {} tab", GROUPS[g].name), "", rows, move |ui, k| {
                let Some(a) = l.iter().find(|a| a.0 == k) else { return };
                let mut m = crate::settings::local()["hub_more"].clone();
                if !m.is_object() { m = json!({}); }
                let key = GROUPS[g].key;
                let mut x = m[key].as_array().cloned().unwrap_or_default();
                x.push(json!({ "id": a.0, "name": a.1, "music": a.2 }));
                m[key] = json!(x);
                crate::settings::keep("hub_more", m);
                tick(ui, &format!("hub:{key}:{}", a.0), true);
                crate::settings::reload(ui.as_weak());
            });
        });
    });
}

pub fn start(ui: &AppWindow) {
    if ui.get_tab() == crate::HUB_YOUTUBE { let h = home(); if h != crate::HUB_YOUTUBE { ui.set_tab(h); } else { show(ui); } }
}
pub fn wire(ui: &AppWindow) {
    let w = ui.as_weak();
    ui.on_button(move |i| { if let Some(ui) = w.upgrade() { press(&ui, i.max(0) as usize); } });
    let w = ui.as_weak();
    ui.on_button_held(move |i| { if let Some(ui) = w.upgrade() { held(&ui, i.max(0) as usize); } });
    let hs = ui.global::<HubState>();
    let find = |ui: &AppWindow, id: &str| GROUPS.iter().find(|g| g.hub == ui.get_tab()).and_then(|g| all(g).into_iter().find(|a| a.id == id));
    let w = ui.as_weak();
    hs.on_open(move |id| { if let Some(ui) = w.upgrade() { if let Some(a) = find(&ui, &id) { open(&ui, &a); } } });
    let w = ui.as_weak();
    hs.on_part(move |id| {
        let Some(ui) = w.upgrade() else { return };
        crate::settings::keep("music_pick", json!(id.as_str()));
        let gen = GEN.get();
        change(&ui, gen, 0, |d| { d.parts = model(d.parts.iter().map(|p| Part { on: p.id == id, ..p }).collect::<Vec<_>>()); d.id = id; });
    });
    let w = ui.as_weak();
    hs.on_choose(move || { if let Some(ui) = w.upgrade() { crate::settings::open_page(&ui, "apps"); } });
}

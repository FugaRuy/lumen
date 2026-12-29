//! The Music button opens Limusic or Aeri, which are in Lumen as programs of their own (android/music, android/aeri-in-lumen), or another
//! music app on the phone (Settings, Music). Holding the button shows them all, with Lumen's own music.
use crate::{AppWindow, Icons, MusicOut};
use serde_json::json;
use slint::ComponentHandle;

/// In Lumen itself: (what openApp calls it, its name). The first one is what the button opens when nothing was chosen.
const INSIDE: [(&str, &str); 2] = [("limusic", "Limusic"), ("aeri", "Aeri")];
fn inside(id: &str) -> bool { INSIDE.iter().any(|a| a.0 == id) }

/// The music apps on this phone: (what Android calls it, its name). The ones in Lumen first.
pub fn apps() -> Vec<(String, String)> {
    let all: Vec<(String, String)> = crate::jvm::music_apps().lines().filter_map(|l| l.split_once('\t')).map(|(p, n)| (p.trim().to_string(), n.trim().to_string())).filter(|a| !a.0.is_empty() && !a.1.is_empty()).collect();
    let (mut own, mut l): (Vec<_>, Vec<_>) = all.into_iter().partition(|a| inside(&a.0));
    l.sort_by_key(|a| a.1.to_lowercase());
    l.dedup_by(|a, b| a.0 == b.0);
    // (two with the same name: with what tells them apart)
    let names: Vec<String> = l.iter().map(|a| a.1.clone()).collect();
    for a in &mut l {
        if INSIDE.iter().any(|i| i.1 == a.1) { a.1 += " (its own app)"; }
        else if a.1 == OWN || names.iter().filter(|n| **n == a.1).count() > 1 { a.1 = format!("{} ({})", a.1, a.0); }
    }
    own.append(&mut l);
    own
}
pub const OWN: &str = "Lumen's own music";
/// How to keep what's in it: Lumen's backup hasn't got it (it holds its sign-in too, and those never go in ours).
pub const KEEP: (&str, &str) = ("Limusic and Aeri keep their own backups", "Lumen's backup doesn't have your library in those two. Before you uninstall: in Limusic, Settings, Data, Backup. In Aeri, Settings, Backup. Both can do it by themselves too.");
pub const MAKER: (&str, &str) = ("Made by others", "Limusic by SimoHypers and Aeri by grapedjuice, on github.com. Free software (GPL-3.0). What's different inside Lumen: github.com/FugaRuy/lumen, in the folder android.");
/// Limusic and Aeri are in this Lumen. (Not in the preview, and not on Android 8.)
pub fn have() -> bool {
    static HAVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let look = || crate::jvm::music_apps().lines().any(|l| inside(l.split('\t').next().unwrap_or("")));
    if cfg!(target_os = "android") { *HAVE.get_or_init(look) } else { look() }
}
/// The app that was chosen: (what Android calls it, its name).
pub fn chosen() -> Option<(String, String)> {
    let v = &crate::settings::local()["music_app"];
    match v["id"].as_str() {
        None | Some("") => have().then(|| (INSIDE[0].0.to_string(), INSIDE[0].1.to_string())),
        Some("own") => None,
        Some(id) => Some((id.to_string(), v["name"].as_str().unwrap_or("That app").to_string())),
    }
}
/// The tab Lumen opens with, and where Back ends: not Music when that's somewhere else.
pub fn home() -> i32 { if chosen().is_some() { crate::TAB_YOUTUBE } else { crate::TAB_MUSIC } }
/// From Settings, by its name.
pub fn choose(ui: &AppWindow, name: &str) {
    let app = apps().into_iter().find(|a| a.1 == name).filter(|_| name != OWN);
    crate::settings::keep("music_app", app.as_ref().map(|a| json!({ "id": a.0, "name": a.1 })).unwrap_or(json!({ "id": "own" })));
    apply(ui);
    crate::toast(ui.as_weak(), match app { Some(a) => format!("Music opens {}. Hold the button for the others", a.1), None => "Music is Lumen's own again".into() });
}
fn apply(ui: &AppWindow) { let m = ui.global::<MusicOut>(); m.set_on(chosen().is_some()); m.set_more(have() || chosen().is_some()); }
pub fn start(ui: &AppWindow) {
    apply(ui);
    if chosen().is_some() && ui.get_tab() == crate::TAB_MUSIC { ui.set_tab(home()); }
}
/// Opens one, and says so when it isn't on the phone any more.
fn launch(ui: &AppWindow, id: &str, name: &str) {
    if crate::jvm::open_app(id) { return; }
    let was = chosen().is_some_and(|c| c.0 == id);
    if was { crate::settings::keep("music_app", json!(null)); apply(ui); }
    crate::toast(ui.as_weak(), match (was, chosen()) {
        (true, Some(a)) => format!("{name} isn't on your phone any more. Music opens {} again", a.1),
        (true, None) => format!("{name} isn't on your phone any more. Music opens Lumen's own music again"),
        _ => format!("{name} isn't on your phone any more"),
    });
    if was && chosen().is_none() { crate::go(ui, crate::TAB_MUSIC); }
}
/// Holding the button: all there is to choose from.
fn all(ui: &AppWindow) {
    use crate::{menu::row2, MenuRow};
    let (ic, now) = (ui.global::<Icons>(), chosen());
    let id = now.as_ref().map(|a| a.0.as_str()).unwrap_or("own");
    let mut l: Vec<(String, String)> = apps();
    // (the other apps on the phone only when one of them was chosen: they're a tap away on the home screen)
    l.retain(|a| inside(&a.0) || a.0 == id);
    if l.is_empty() { crate::go(ui, crate::TAB_MUSIC); return; }
    let mut rows: Vec<MenuRow> = l.iter().map(|a| MenuRow { on: a.0 == id, ..row2(&a.0, ic.get_album(), &a.1, if inside(&a.0) { "YouTube Music, inside Lumen" } else { "On your phone" }) }).collect();
    rows.push(MenuRow { on: id == "own", ..row2("own", ic.get_music_note_fill(), OWN, "Your songs, playlists and downloads in Lumen") });
    rows.push(row2("set", ic.get_settings(), "What a tap opens", &format!("Now {}", now.as_ref().map(|a| a.1.as_str()).unwrap_or(OWN))));
    crate::menu::open(ui, "Music", "", rows, move |ui, k| match k {
        "own" => crate::go(ui, crate::TAB_MUSIC),
        "set" => crate::settings::open_page(ui, "music"),
        k => if let Some(a) = l.iter().find(|a| a.0 == k) { launch(ui, &a.0, &a.1); },
    });
}
pub fn wire(ui: &AppWindow) {
    let w = ui.as_weak();
    ui.global::<MusicOut>().on_open(move || { if let (Some(ui), Some((id, name))) = (w.upgrade(), chosen()) { launch(&ui, &id, &name); } });
    let w = ui.as_weak();
    ui.global::<MusicOut>().on_all(move || { if let Some(ui) = w.upgrade() { all(&ui); } });
}

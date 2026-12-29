//! The Music button opens Limusic, which is in Lumen as a program of its own (android/music), or another music app on the phone
//! (Settings, Music). Lumen's own music stays: holding the button goes there.
use crate::{AppWindow, MusicOut};
use serde_json::json;
use slint::ComponentHandle;

/// The music apps on this phone: (what Android calls it, its name).
pub fn apps() -> Vec<(String, String)> {
    let mut l: Vec<(String, String)> = crate::jvm::music_apps().lines().filter_map(|l| l.split_once('\t')).map(|(p, n)| (p.trim().to_string(), n.trim().to_string())).filter(|a| !a.0.is_empty() && !a.1.is_empty()).collect();
    l.sort_by_key(|a| a.1.to_lowercase());
    l.dedup_by(|a, b| a.0 == b.0);
    l.retain(|a| a.0 != BUILT_IN.0);
    // (two with the same name: with what tells them apart)
    let names: Vec<String> = l.iter().map(|a| a.1.clone()).collect();
    for a in &mut l { if a.1 == OWN || names.iter().filter(|n| **n == a.1).count() > 1 { a.1 = format!("{} ({})", a.1, a.0); } }
    // (and the one its maker gives out, next to the one in Lumen)
    if built_in() { for a in l.iter_mut().filter(|a| a.1 == BUILT_IN.1) { a.1 = format!("{} (its own app)", BUILT_IN.1); } }
    if built_in() { l.insert(0, (BUILT_IN.0.into(), BUILT_IN.1.into())); }
    l
}
const BUILT_IN: (&str, &str) = ("limusic", "Limusic");
/// Is it in this Lumen? (Preview: when the file LUMEN_APPS says so.)
fn built_in() -> bool { cfg!(target_os = "android") || crate::jvm::music_apps().lines().any(|l| l.split('\t').next() == Some(BUILT_IN.0)) }
pub const OWN: &str = "Lumen's own music";
/// How to keep what's in it: Lumen's backup hasn't got it (it holds its sign-in too, and those never go in ours).
pub const KEEP: (&str, &str) = ("Limusic keeps its own backup", "Lumen's backup doesn't have your library in Limusic. Before you uninstall, in Limusic: Settings, Data, Backup. Auto backup is there too: it saves in Downloads → Limusic.");
pub const MAKER: (&str, &str) = ("Limusic is made by SimoHypers", "Free software (GPL-3.0): github.com/SimoHypers/limusic-android. What's different inside Lumen: github.com/FugaRuy/lumen, android/music.");
/// The Music button opens the Limusic that's in Lumen.
pub fn limusic() -> bool { chosen().is_some_and(|a| a.0 == BUILT_IN.0) }
/// The app that was chosen: (what Android calls it, its name).
pub fn chosen() -> Option<(String, String)> {
    let v = &crate::settings::local()["music_app"];
    match v["id"].as_str() {
        None | Some("") => built_in().then(|| (BUILT_IN.0.to_string(), BUILT_IN.1.to_string())),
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
    crate::toast(ui.as_weak(), match app { Some(a) => format!("Music opens {}. Hold the button for Lumen's own music", a.1), None => "Music is Lumen's own again".into() });
}
fn apply(ui: &AppWindow) { ui.global::<MusicOut>().set_on(chosen().is_some()); }
pub fn start(ui: &AppWindow) {
    apply(ui);
    if chosen().is_some() && ui.get_tab() == crate::TAB_MUSIC { ui.set_tab(home()); }
}
pub fn wire(ui: &AppWindow) {
    let w = ui.as_weak();
    ui.global::<MusicOut>().on_open(move || {
        let (Some(ui), Some((id, name))) = (w.upgrade(), chosen()) else { return };
        if crate::jvm::open_app(&id) { return; }
        // It was removed from the phone.
        crate::settings::keep("music_app", json!(null));
        apply(&ui);
        crate::toast(ui.as_weak(), format!("{name} isn't on your phone any more. Music opens {} again", chosen().map(|a| a.1).unwrap_or("Lumen's own music".into())));
        if chosen().is_none() { crate::go(&ui, crate::TAB_MUSIC); }
    });
}

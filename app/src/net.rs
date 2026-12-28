//! No internet: every tab then shows what's on the phone, and goes on by itself when it's back.

use crate::{AppWindow, Net};
use slint::ComponentHandle;
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;

static OFF: AtomicBool = AtomicBool::new(false);
pub fn off() -> bool { OFF.load(Relaxed) }

/// Android says whether the network it's on really reaches the internet. Some networks and VPNs block the page it tries
/// for that, so then Lumen knocks on a door itself.
fn online() -> bool {
    match crate::jvm::online() {
        2 => true,
        0 => false,
        _ => ["1.1.1.1:443", "8.8.8.8:443"].iter().any(|a| a.parse::<SocketAddr>().is_ok_and(|a| TcpStream::connect_timeout(&a, Duration::from_millis(1500)).is_ok())),
    }
}

/// Every two seconds, on the network's thread. From Wi-Fi to mobile data there's a moment without any: that doesn't count.
pub fn look() {
    static MISSED: AtomicU32 = AtomicU32::new(2); // (none when Lumen starts: that's known at once)
    let on = online();
    let missed = if on { MISSED.store(0, Relaxed); 0 } else { MISSED.fetch_add(1, Relaxed) + 1 };
    let now = missed >= 3 || (OFF.load(Relaxed) && !on);
    lumen::jobs::NO_NET.store(now, Relaxed);
    if OFF.swap(now, Relaxed) != now { crate::in_window(changed); }
}

fn changed(ui: &AppWindow) {
    show(ui);
    if !off() {
        ui.global::<Net>().set_back(true);
        let w = ui.as_weak();
        slint::Timer::single_shot(Duration::from_secs(3), move || { if let Some(ui) = w.upgrade() { ui.global::<Net>().set_back(false); } });
    }
    crate::youtube::forget_feed(ui);
    crate::discover::popular_again(ui);
    if !off() { crate::detail::back_online(ui); again(ui); }
    // (not back to the start of the settings while you're on one of its pages)
    if ui.get_tab() == crate::TAB_SETTINGS { crate::settings::reload(ui.as_weak()); } else { crate::show_tab(ui, ui.get_tab()); }
}
/// A movie you started yourself is coming in over mobile data: says so, once for each, with a way to keep it for later.
pub fn mobile() {
    let (Some(e), Some(w)) = (crate::engine(), WINDOW.get()) else { return };
    if !crate::smooth::on_screen() { return; }
    let (l, size) = lumen::jobs::over_mobile(&e.app);
    if l.is_empty() { return; }
    crate::toast_with(w.clone(), format!("{} over your mobile data", if l.len() == 1 { format!("Getting {}", lumen::measure::size(size)) } else { format!("Getting {} downloads, {},", l.len(), lumen::measure::size(size)) }), "Wait for Wi-Fi", move |ui| {
        for i in l { lumen::jobs::by_itself(&e.app, i); }
        crate::toast(ui.as_weak(), "It waits for Wi-Fi. In Downloads you can still start it".into());
    });
}
static WINDOW: std::sync::OnceLock<slint::Weak<AppWindow>> = std::sync::OnceLock::new();

/// Do these words say that something didn't work, rather than that there's nothing?
fn failed(note: &str) -> bool { ["Couldn't", "No internet", "No answer", "Nothing found. No answer"].iter().any(|w| note.starts_with(w)) || note.contains("Couldn't reach") }

pub fn wire(ui: &AppWindow) {
    let _ = WINDOW.set(ui.as_weak());
    let n = ui.global::<Net>();
    n.on_failed(|t| failed(&t));
    let w = ui.as_weak();
    n.on_again(move || { if let Some(ui) = w.upgrade() { again(&ui); } });
}
/// "Try again", and by itself when the internet is back: what's on the screen and didn't work.
fn again(ui: &AppWindow) {
    let (m, y, s) = (ui.global::<crate::MusicSearchState>(), ui.global::<crate::YtPage>(), ui.global::<crate::SearchState>());
    if m.get_open() && failed(&m.get_note()) { m.invoke_search(m.get_query(), m.get_kind()); }
    if y.get_open() && failed(&y.get_note()) { crate::youtube::page_again(ui); }
    if s.get_open() && failed(&s.get_note()) { s.invoke_search(s.get_query()); }
    let (b, f, r) = (ui.global::<crate::BookSearchState>(), ui.global::<crate::FindState>(), ui.global::<crate::BrowseState>());
    if b.get_open() && failed(&b.get_note()) { b.invoke_search(b.get_query()); }
    if f.get_open() && !f.get_moving() && failed(&f.get_note()) { f.invoke_search(); }
    if ui.global::<crate::CatalogState>().get_open() && failed(&ui.global::<crate::CatalogState>().get_note()) { crate::catalogs::again(ui); }
    if ui.global::<crate::ExploreState>().get_open() && failed(&ui.global::<crate::ExploreState>().get_note()) { crate::explore::again(ui); }
    if r.get_open() && r.get_check().is_empty() && failed(&r.get_note()) { r.invoke_set_mode(r.get_mode()); }
    if ui.get_tab() == crate::TAB_YOUTUBE && failed(&ui.global::<crate::YtState>().get_note()) { crate::youtube::reselect(ui); }
}
pub fn show(ui: &AppWindow) { ui.global::<Net>().set_off(off()); if off() { ui.global::<Net>().set_back(false); } }

/// Something that needs the internet, while there is none: says so. True when it can't be done.
pub fn missing(ui: &AppWindow, what: &str) -> bool {
    if !off() { return false; }
    crate::toast(ui.as_weak(), format!("No internet. {what}"));
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_can_be_tried_again() {
        for t in ["Couldn't reach YouTube: no answer", "No internet", "Nothing found. No answer from Webtoons.", "Project Gutenberg: Couldn't reach www.gutenberg.org"] { assert!(super::failed(t), "{t}"); }
        for t in ["", "Nothing found for “rain”", "Nothing here", "Search YouTube"] { assert!(!super::failed(t), "{t}"); }
    }
}

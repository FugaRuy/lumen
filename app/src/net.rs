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
    static MISSED: AtomicU32 = AtomicU32::new(0);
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
    if !off() { crate::detail::back_online(ui); }
    crate::show_tab(ui, ui.get_tab());
}
pub fn show(ui: &AppWindow) { ui.global::<Net>().set_off(off()); if off() { ui.global::<Net>().set_back(false); } }

/// Something that needs the internet, while there is none: says so. True when it can't be done.
pub fn missing(ui: &AppWindow, what: &str) -> bool {
    if !off() { return false; }
    crate::toast(ui.as_weak(), format!("No internet. {what}"));
    true
}

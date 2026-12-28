//! Keeps downloads going while you use other apps. Android allows that only with a notification that stays (a
//! "foreground service", KeepAlive.java), and since Android 15 only 6 hours a day, so it's there only while
//! something is really being downloaded.

use parking_lot::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Shown { what: String, at: Option<Instant>, idle_since: Option<Instant>, refused: Option<Instant> }
static SHOWN: Mutex<Shown> = Mutex::new(Shown { what: String::new(), at: None, idle_since: None, refused: None });

/// Every 2 seconds (from the thread that watches the network).
pub fn tick() {
    let Some(e) = crate::ENGINE.get() else { return };
    let mut s = SHOWN.lock();
    let inside = crate::space::inside();
    let what = lumen::card::now(&e.app, inside);
    // Everything you asked for is there: you're told, unless you see it yourself. (Sharing, or looking for new chapters, can go on for long.)
    if inside || crate::smooth::on_screen() { lumen::card::seen(); }
    else if !what.contains("\"can\":\"pause\"") {
        if let Some(v) = lumen::card::ready(&e.app) {
            crate::jvm::downloaded(&v.to_string());
            // (not "97 %" next to "Ready to watch")
            if what.is_empty() && !s.what.is_empty() { crate::jvm::working(""); *s = Shown::default(); return; }
        }
    }
    if !what.is_empty() {
        s.idle_since = None;
        // The notification doesn't need to change more often than every 3 seconds. (Paused: at once, or the button seems broken.)
        if what == s.what || !what.contains("\"paused\"") && s.at.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) || s.refused.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) { return; }
        if crate::jvm::working(&what) { s.what = what; s.at = Some(Instant::now()); s.refused = None; } else { s.refused = Some(Instant::now()); }
        return;
    }
    if !s.what.is_empty() {
        // A little patience: the next one of a list may be about to start.
        let since = *s.idle_since.get_or_insert_with(Instant::now);
        if since.elapsed() > Duration::from_secs(15) { crate::jvm::working(""); *s = Shown::default(); }
    } else {
        // (Android may still have a job for what's done by now)
        static TOLD: std::sync::Once = std::sync::Once::new(); TOLD.call_once(|| { crate::jvm::working(""); });
    }
}

/// Its button. 0 = the engine isn't running, 1 = Lumen has its window, 2 = it runs without a screen (night.rs says how it goes).
pub fn press(what: &str) -> i32 {
    let Some(e) = crate::ENGINE.get() else { return 0 };
    crate::rt().block_on(lumen::card::press(&e.app, what));
    if !crate::night::OPEN.load(std::sync::atomic::Ordering::Relaxed) { return 2; }
    // It shows at once.
    { let mut s = SHOWN.lock(); s.at = None; if what == "stop" { s.idle_since = Instant::now().checked_sub(Duration::from_secs(60)); } }
    tick();
    1
}

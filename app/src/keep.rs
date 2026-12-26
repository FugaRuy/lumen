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
    match lumen::jobs::working(&e.app) {
        Some((pct, text)) => {
            s.idle_since = None;
            // Only on Wi-Fi: then Android may stop it when that's gone, and starts it again when it's back.
            let net = if lumen::jobs::wants_wifi(&e.app) { "wifi" } else { "any" };
            let what = format!("{pct}|{net}|{}", if crate::space::inside() { "Downloading".into() } else { text });
            // The notification doesn't need to change more often than every 3 seconds.
            if what == s.what || s.at.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) || s.refused.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) { return; }
            if crate::jvm::working(&what) { s.what = what; s.at = Some(Instant::now()); s.refused = None; } else { s.refused = Some(Instant::now()); }
        }
        // A little patience: the next one of a list may be about to start.
        None if !s.what.is_empty() => {
            let since = *s.idle_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_secs(15) { crate::jvm::working(""); *s = Shown::default(); }
        }
        // (Android may still have a job for what's done by now)
        None => { static TOLD: std::sync::Once = std::sync::Once::new(); TOLD.call_once(|| { crate::jvm::working(""); }); }
    }
}

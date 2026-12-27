//! How big everything in Lumen is: like the text on your phone, or as you choose (Settings → Colours and size). Buttons grow
//! along with the words, so nothing is cut off; what doesn't fit goes on the next line.

use crate::AppWindow;
use serde_json::Value;
use slint::ComponentHandle;
use std::cell::Cell;

/// What you can choose: how it's kept, how it's called, how much.
pub const SIZES: [(&str, &str, f32); 5] = [("", "Like your phone", 0.0), ("small", "Smaller", 0.9), ("normal", "Normal", 1.0), ("big", "Bigger", 1.12), ("biggest", "Biggest", 1.25)];
/// Narrower than this no page is drawn (in dp): a wider letter wouldn't make it easier to read.
const NARROWEST: f32 = 300.0;

/// Your phone doesn't want things to move ("Remove animations", or the battery saver). Slint leaves its animations out by
/// itself then; what Lumen moves (the record, the wave) stands still too.
pub static STILL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! { static NOW: Cell<f32> = const { Cell::new(1.0) }; }

/// The phone's own text size (1.0 is normal) as a size for everything.
fn like_text(text: f32) -> f32 { match text { t if t < 0.95 => 0.92, t if t < 1.1 => 1.0, t if t < 1.25 => 1.07, t if t < 1.4 => 1.13, _ => 1.2 } }

fn wanted(settings: &Value, text: f32, narrow: f32) -> f32 {
    let z = SIZES.iter().find(|s| s.0 == settings["size"].as_str().unwrap_or("")).map(|s| s.2).filter(|z| *z > 0.0).unwrap_or_else(|| like_text(text));
    z.min((narrow / NARROWEST).max(1.0)).max(0.85)
}
/// The phone's text size, and how wide its short side is (in dp).
fn phone() -> (f32, f32) {
    let s = crate::jvm::text_size();
    STILL.store(s.ends_with("|still"), std::sync::atomic::Ordering::Relaxed);
    let mut p = s.split('|').filter_map(|x| x.parse::<f32>().ok());
    (p.next().filter(|t| *t > 0.0).unwrap_or(1.0), p.next().filter(|w| *w > 0.0).unwrap_or(384.0))
}

/// Before the window is there: it's drawn in the right size from the first picture.
pub fn early(data: &std::path::Path) {
    let s = std::fs::read(data.join("app-settings.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
    let (text, narrow) = phone();
    let z = wanted(&s, text, narrow);
    NOW.set(z);
    #[cfg(target_os = "android")]
    i_slint_backend_android_activity::zoom::set(z);
}

/// You chose another size, or the phone's text changed while Lumen wasn't on the screen.
pub fn apply(ui: &AppWindow) {
    let (text, narrow) = phone();
    let z = wanted(&crate::settings::local(), text, narrow);
    let was = NOW.replace(z);
    if (was - z).abs() < 0.001 { return; }
    #[cfg(target_os = "android")]
    { let _ = ui; i_slint_backend_android_activity::zoom::set(z); let _ = slint::invoke_from_event_loop(|| {}); }
    #[cfg(not(target_os = "android"))]
    {
        let w = ui.window();
        let (scale_factor, px) = (w.scale_factor() / was * z, w.size());
        w.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor });
        w.dispatch_event(slint::platform::WindowEvent::Resized { size: px.to_logical(scale_factor) });
    }
}
/// The desktop preview starts in its own size.
#[cfg(not(target_os = "android"))]
pub fn first(ui: &AppWindow) { let z = NOW.replace(1.0); if z != 1.0 { apply(ui); } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes() {
        let s = |k: &str| serde_json::json!({ "size": k });
        assert_eq!([1.0, 1.15, 1.3, 1.5, 2.0, 0.85].map(|t| wanted(&Value::Null, t, 384.0)), [1.0, 1.07, 1.13, 1.2, 1.2, 0.92]);
        assert_eq!([wanted(&s("biggest"), 1.0, 384.0), wanted(&s("normal"), 2.0, 384.0), wanted(&s("small"), 1.0, 384.0)], [1.25, 1.0, 0.9]);
        assert!(wanted(&s("biggest"), 1.0, 320.0) < 1.07, "a narrow phone keeps its width");
        assert_eq!(wanted(&s("biggest"), 1.0, 280.0), 1.0);
    }
}

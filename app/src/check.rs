//! A site that wants to see a person first ("verify you're human"): Lumen shows the site's own page, you pass the check
//! there yourself, and the source goes on with what the site gave you.
use crate::AppWindow;
use slint::ComponentHandle;

/// "…words [check:https://site/page]" → the words, and the page to open.
pub fn split(e: &str) -> (String, Option<String>) {
    let e = crate::manga::no_number(e);
    match e.split_once("[check:") {
        Some((a, b)) => { let u = b.split(']').next().unwrap_or("").to_string(); (a.trim().trim_end_matches(['.', ' ']).to_string(), Some(u).filter(|u| u.starts_with("http"))) }
        None => (e, None),
    }
}

/// Opens the site's page. `then` runs once you're back (also when you closed it: trying again shows what's what).
pub fn open(ui: &AppWindow, url: String, then: impl Fn(&AppWindow) + Send + 'static) {
    if !crate::jvm::site_check(&url) { crate::toast(ui.as_weak(), "The site's page can't be shown here".into()); return; }
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        for _ in 0..1200 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if !crate::jvm::site_checked() { continue; }
            // Lumen's own sources (rule files) go on with the same cookies.
            if let Some(e) = crate::ENGINE.get() { let _ = e.call("POST", "/api/manga/checked", Some(serde_json::json!({ "url": url }))).await; }
            let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { then(&ui); } });
            return;
        }
    });
}

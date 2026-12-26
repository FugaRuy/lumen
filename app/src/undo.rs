//! "Removed. Undo": what you take away can come back for a while (src/undo.rs keeps it).

use crate::AppWindow;
use serde_json::Value;

/// One at a time: what's being removed is written down from start to end.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Asks the engine to remove something, says so with an "Undo" button, and calls `after` when it's gone, and again when
/// it's back. `ok` makes the message from the answer; an empty one says nothing.
pub async fn call(w: slint::Weak<AppWindow>, method: &str, path: &str, body: Option<Value>, ok: impl FnOnce(&Value) -> String, after: impl Fn(&AppWindow) + Clone + Send + 'static) -> bool {
    let Some(engine) = crate::ENGINE.get().cloned() else { return false };
    let _one = ONE.lock().await;
    lumen::undo::begin(&engine.app);
    let r = engine.call(method, path, body).await;
    let id = lumen::undo::end(&engine.app);
    match r {
        Ok(v) => { say(w.clone(), ok(&v), id, after.clone()); show(&w, after); true }
        Err(e) => { crate::toast(w.clone(), format!("Couldn't do that: {}", crate::manga::plain(&e.to_string()))); show(&w, after); false }
    }
}

/// The same for something the app does itself.
pub async fn around(w: slint::Weak<AppWindow>, f: impl FnOnce(&lumen::App) -> anyhow::Result<String> + Send + 'static, after: impl Fn(&AppWindow) + Clone + Send + 'static) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let _one = ONE.lock().await;
    lumen::undo::begin(&engine.app);
    let e = engine.clone();
    let r = tokio::task::spawn_blocking(move || f(&e.app)).await.unwrap_or_else(|_| Err(anyhow::anyhow!("something went wrong")));
    let id = lumen::undo::end(&engine.app);
    match r { Ok(m) => say(w.clone(), m, id, after.clone()), Err(e) => crate::toast(w.clone(), format!("Couldn't do that: {e}")) }
    show(&w, after);
}

fn show(w: &slint::Weak<AppWindow>, after: impl Fn(&AppWindow) + Send + 'static) {
    let w = w.clone();
    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { after(&ui); } });
}

/// The message; with "Undo" when there's something to take back.
fn say(w: slint::Weak<AppWindow>, msg: String, id: Option<u64>, after: impl Fn(&AppWindow) + Clone + Send + 'static) {
    if msg.is_empty() { return; }
    let Some(id) = id else { return crate::toast(w, msg) };
    crate::toast_with(w, msg, "Undo", move |ui| {
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        let w = ui.as_weak();
        crate::rt().spawn(async move {
            let r = tokio::task::spawn_blocking(move || lumen::undo::back(&engine.app, id)).await;
            crate::toast(w.clone(), match r { Ok(Ok(())) => "It's back".into(), Ok(Err(e)) => format!("{e}"), Err(_) => "That didn't work".into() });
            show(&w, after);
        });
    });
}
use slint::ComponentHandle;

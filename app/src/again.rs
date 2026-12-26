//! Android closes apps in the background when it needs the memory. Opening Lumen again then goes on where you were: the same
//! tab, the page or the book you had open. (Swiped away by yourself: a fresh start.) The music has its own (music.rs).

use crate::AppWindow;
use serde_json::{json, Value};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

thread_local! { static LAST: RefCell<Value> = const { RefCell::new(Value::Null) }; static READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
fn file() -> Option<PathBuf> { crate::ENGINE.get().map(|e| e.app.data.join("where.json")) }

fn spot(ui: &AppWindow) -> Value {
    let mut v = json!({ "tab": ui.get_tab() });
    let (ps, rs) = (ui.global::<crate::PageState>(), ui.global::<crate::ReaderState>());
    if ui.get_tab() == crate::TAB_READ { v["section"] = json!(ui.global::<crate::ReadState>().get_section()); }
    if ps.get_open() { v["page"] = json!([ps.get_manga(), ps.get_id()]); }
    if rs.get_open() { v["read"] = json!(crate::reader::with(|o| o.item)); }
    else if let Some(s) = crate::player::playing_id().filter(|_| ui.global::<crate::PlayerState>().get_open()).and_then(|i| crate::ENGINE.get()?.app.db.item(i)?.source_id).or_else(|| crate::detail::on_page(ui)) { v["source"] = json!(s); }
    v
}
/// Every second or two: written down when it changed.
pub fn note(ui: &AppWindow) {
    if !READY.get() { return; }
    let v = spot(ui);
    if LAST.with(|l| *l.borrow() == v) { return; }
    let Some(f) = file() else { return };
    let b = v.to_string();
    LAST.with(|l| *l.borrow_mut() = v);
    crate::rt().spawn_blocking(move || { let _ = std::fs::write(f, b); });
}
/// Once the engine is there.
pub fn start(ui: &AppWindow) {
    READY.set(true);
    let Some(f) = file().filter(|_| crate::jvm::came_back() && !crate::space::inside()) else { return };
    // (half a day later you're not in the middle of it any more)
    if !f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < Duration::from_secs(12 * 3600))) { return; }
    let Some(v) = std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
    if ui.global::<crate::WelcomeState>().get_open() { return; }
    let Some(e) = crate::ENGINE.get() else { return };
    let there = |id: i64| e.app.db.source(id).is_some();
    if let Some(t) = v["tab"].as_i64().filter(|t| (0..5).contains(t)) { ui.set_tab(t as i32); }
    if let Some(s) = v["section"].as_i64().filter(|s| (0..4).contains(s)) { let rs = ui.global::<crate::ReadState>(); if rs.get_section() != s as i32 { rs.set_section(s as i32); crate::read::refresh(ui); } }
    if let (Some(m), Some(id)) = (v["page"][0].as_bool(), v["page"][1].as_i64().filter(|i| there(*i))) { crate::read::open_page(ui, m, id); }
    if let Some(i) = v["read"].as_i64().filter(|i| e.app.db.item(*i).is_some_and(|i| i.status == "done" || i.section == "manga")) { crate::reader::open(ui, i); }
    else if let Some(s) = v["source"].as_i64().filter(|s| there(*s)) { crate::detail::open(ui, s); }
}

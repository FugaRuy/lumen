//! The filters of a source made for Mihon: what it offers, as rows; your choices go back with the search.
use crate::{AppWindow, FilterRow, FilterState};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

/// (source, its filters with the choices in them, the filters as they came, for each row where it is, open groups)
#[derive(Default)]
struct St { src: String, now: Value, first: Value, at: Vec<Vec<usize>>, open: Vec<usize>, used: bool }
thread_local! { static S: RefCell<St> = RefCell::default(); }
fn with<R>(f: impl FnOnce(&mut St) -> R) -> R { S.with(|s| f(&mut s.borrow_mut())) }

/// The choices for this source, when there are any.
pub fn chosen(src: &str) -> Value { with(|s| if s.src == src && s.used { s.now.clone() } else { Value::Null }) }
pub fn forget() { with(|s| *s = St::default()); }

pub fn open(ui: &AppWindow, src: &str) {
    let f = ui.global::<FilterState>();
    f.set_choosing(-1);
    f.set_open(true);
    if with(|s| s.src == src && s.now.is_array()) { rows(ui); return; }
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    with(|s| *s = St { src: src.to_string(), ..Default::default() });
    f.set_rows(ModelRc::default());
    f.set_busy(true);
    let (w, src) = (ui.as_weak(), src.to_string());
    crate::rt().spawn(async move {
        let r = engine.call("GET", &format!("/api/ext/src/{src}/filters"), None).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let f = ui.global::<FilterState>();
            f.set_busy(false);
            match r {
                Ok(v) if v["filters"].as_array().is_some_and(|a| !a.is_empty()) => { with(|s| if s.src == src { s.now = v["filters"].clone(); s.first = v["filters"].clone(); }); rows(&ui); }
                Ok(_) => { f.set_open(false); crate::toast(ui.as_weak(), "This source has no filters".into()); }
                Err(e) => { f.set_open(false); crate::toast(ui.as_weak(), crate::manga::plain(&e.to_string())); }
            }
        });
    });
}

fn row(f: &Value, inside: bool, open: bool) -> FilterRow {
    let kind = f["type"].as_str().unwrap_or("header");
    let state = match kind { "check" => (f["state"] == true) as i32, "group" => open as i32, _ => f["state"].as_i64().unwrap_or(0) as i32 };
    let options: Vec<SharedString> = f["options"].as_array().into_iter().flatten().map(|o| o.as_str().unwrap_or("").into()).collect();
    let state = if kind == "select" && options.is_empty() { -1 } else { state };
    FilterRow { kind: kind.into(), name: f["name"].as_str().unwrap_or("").into(), state, up: f["up"] == true, text: if kind == "text" { f["state"].as_str().unwrap_or("").into() } else { "".into() }, options: ModelRc::from(Rc::new(VecModel::from(options))), inside }
}
fn rows(ui: &AppWindow) {
    let l = with(|s| {
        let mut out = vec![];
        s.at.clear();
        for (i, f) in s.now.as_array().into_iter().flatten().enumerate() {
            let group = f["type"] == "group";
            let open = s.open.contains(&i);
            out.push(row(f, false, open));
            s.at.push(vec![i]);
            if group && open { for (k, g) in f["items"].as_array().into_iter().flatten().enumerate() { out.push(row(g, true, false)); s.at.push(vec![i, k]); } }
        }
        out
    });
    ui.global::<FilterState>().set_rows(ModelRc::from(Rc::new(VecModel::from(l))));
}
/// The filter behind a row.
fn at(s: &mut St, i: usize) -> Option<&mut Value> {
    let p = s.at.get(i)?.clone();
    let f = s.now.get_mut(p[0])?;
    if p.len() > 1 { f.get_mut("items")?.get_mut(p[1]) } else { Some(f) }
}
/// Only the row that changed is drawn again, so a text field keeps the keyboard.
fn again(ui: &AppWindow, i: usize) {
    let Some(r) = with(|s| { let inside = s.at.get(i).is_some_and(|p| p.len() > 1); at(s, i).map(|f| row(f, inside, false)) }) else { return };
    let m = ui.global::<FilterState>().get_rows();
    if i < m.row_count() { m.set_row_data(i, r); }
}

pub fn wire(ui: &AppWindow) {
    let f = ui.global::<FilterState>();
    let w = ui.as_weak();
    f.on_pick(move |i, k| {
        let (Some(ui), i) = (w.upgrade(), i as usize) else { return };
        let group = with(|s| {
            let Some(f) = at(s, i) else { return false };
            match f["type"].as_str().unwrap_or("") {
                "group" => { let g = s.at[i][0]; if s.open.contains(&g) { s.open.retain(|x| *x != g); } else { s.open.push(g); } return true; }
                "check" => f["state"] = json!(k == 1),
                // The same order again turns it around.
                "sort" => { let same = f["state"].as_i64() == Some(k as i64); f["up"] = json!(if same { f["up"] != true } else { f["up"] == true }); f["state"] = json!(k); }
                _ => f["state"] = json!(k),
            }
            false
        });
        if group { rows(&ui); } else { again(&ui, i); }
    });
    f.on_typed(move |i, t| with(|s| if let Some(f) = at(s, i as usize) { f["state"] = json!(t.as_str()); }));
    let w = ui.as_weak();
    f.on_reset(move || { if let Some(ui) = w.upgrade() { with(|s| { s.now = s.first.clone(); s.used = false; }); ui.global::<FilterState>().set_choosing(-1); rows(&ui); } });
    let w = ui.as_weak();
    f.on_close(move || { if let Some(ui) = w.upgrade() { ui.global::<FilterState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    f.on_show(move || { if let Some(ui) = w.upgrade() { with(|s| s.used = s.now != s.first); ui.global::<FilterState>().set_open(false); ui.invoke_focus_keys(); crate::read::filtered(&ui, with(|s| s.used)); } });
}

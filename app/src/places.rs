//! How far down you were in every part of every tab (`Places` in components.slint), for as long as Lumen is open.

use crate::{AppWindow, Places};
use slint::ComponentHandle;
use std::{cell::RefCell, collections::HashMap};

thread_local! { static AT: RefCell<HashMap<String, f32>> = RefCell::default(); }

pub fn wire(ui: &AppWindow) {
    let p = ui.global::<Places>();
    p.on_at(|k| AT.with(|a| a.borrow().get(k.as_str()).copied().unwrap_or(0.0)));
    p.on_keep(|k, y| if !k.is_empty() { AT.with(|a| { a.borrow_mut().insert(k.to_string(), y); }) });
}
/// What was there is something else now: it starts at its top.
pub fn forget(k: &str) { AT.with(|a| { a.borrow_mut().remove(k); }) }

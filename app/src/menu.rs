//! The sheet with things to do for what you held your finger on: an episode, a video, a manga.

use crate::{AppWindow, MenuRow, MenuState, Touch};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

type Pick = Box<dyn FnOnce(&AppWindow, &str)>;
thread_local! { static PICK: RefCell<Option<Pick>> = const { RefCell::new(None) }; }

pub fn row(key: &str, icon: Image, title: &str) -> MenuRow { MenuRow { key: key.into(), title: title.into(), sub: "".into(), icon, danger: false, on: false } }
pub fn row2(key: &str, icon: Image, title: &str, sub: &str) -> MenuRow { MenuRow { sub: sub.into(), ..row(key, icon, title) } }
/// One of a few to choose from; the chosen one has a check.
pub fn choice(key: &str, icon: Image, title: &str, on: bool) -> MenuRow { MenuRow { on, ..row(key, icon, title) } }
/// The name of the rows below it.
pub fn head(title: &str) -> MenuRow { row("", Image::default(), title) }
pub fn danger(key: &str, icon: Image, title: &str, sub: &str) -> MenuRow { MenuRow { danger: true, ..row2(key, icon, title, sub) } }

/// Shows the sheet; `pick` gets the key of the row that was tapped.
pub fn open(ui: &AppWindow, title: &str, sub: &str, rows: Vec<MenuRow>, pick: impl FnOnce(&AppWindow, &str) + 'static) { read(ui, title, sub, "", rows, pick) }
/// With something to read above what you can do.
pub fn read(ui: &AppWindow, title: &str, sub: &str, body: &str, rows: Vec<MenuRow>, pick: impl FnOnce(&AppWindow, &str) + 'static) {
    if rows.is_empty() && body.is_empty() { return; }
    let m = ui.global::<MenuState>();
    PICK.with(|p| *p.borrow_mut() = Some(Box::new(pick)));
    m.set_title(title.into());
    m.set_sub(sub.into());
    m.set_body(body.into());
    m.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
    m.set_open(true);
}
pub fn close(ui: &AppWindow) { ui.global::<MenuState>().set_open(false); PICK.with(|p| *p.borrow_mut() = None); }

pub fn wire(ui: &AppWindow) {
    let w = ui.as_weak();
    ui.global::<Touch>().on_tick(crate::jvm::felt);
    ui.global::<Touch>().on_felt(move || {
        crate::jvm::felt();
        // This touch did its thing: moving on with the same finger scrolls nothing behind what opened.
        let w = w.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || { if let Some(ui) = w.upgrade() { ui.window().dispatch_event(slint::platform::WindowEvent::PointerExited); } });
    });
    let m = ui.global::<MenuState>();
    let w = ui.as_weak();
    m.on_close(move || { if let Some(ui) = w.upgrade() { close(&ui); } });
    let w = ui.as_weak();
    m.on_pick(move |k| {
        let Some(ui) = w.upgrade() else { return };
        let f = PICK.with(|p| p.borrow_mut().take());
        close(&ui);
        if let Some(f) = f { f(&ui, &k); }
    });
}

//! The pictures of big grids (a manga library, "See all"): only those around what you see are kept.

use crate::images::{self, Slot};
use crate::{AppWindow, BrowseState, Card, GridState, ReadState};
use slint::{ComponentHandle, Model, ModelRc};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

thread_local! { static ALL: RefCell<HashMap<&'static str, Covers>> = RefCell::default(); }
fn with<R>(which: &'static str, f: impl FnOnce(&mut Covers) -> R) -> R { ALL.with(|a| f(a.borrow_mut().entry(which).or_default())) }
/// A new list, seen from its start.
pub fn top(which: &'static str) { with(which, |c| c.at = 0); }

/// The pictures of a grid of posters: only those around what you see are kept (a library of 500 manga would be half a
/// gigabyte of covers).
#[derive(Default)]
struct Covers { paths: Vec<String>, have: HashSet<usize>, asked: HashSet<usize>, gen: u64, at: usize, size: Option<(u32, u32, Slot)> }

impl Covers {
    /// How many are loaded before and after what you see. (Wide pictures are three times as big, and fewer fit.)
    fn around(&self) -> (usize, usize) { if self.size.is_some_and(|s| s.0 * s.1 > 250_000) { (6, 18) } else { (15, 42) } }
    fn close(&self, i: usize) -> bool { let (b, o) = self.around(); i + b * 3 >= self.at && i <= self.at + o * 2 }
}

fn grid_of(ui: &AppWindow, which: &str) -> ModelRc<Card> { match which { "library" => ui.global::<ReadState>().get_library(), "grid" => ui.global::<GridState>().get_cards(), _ => ui.global::<BrowseState>().get_results() } }
/// Pictures that were there stay when a list comes again (it blinked every time you closed a book).
pub fn carry(old: ModelRc<Card>, mut new: Vec<Card>) -> Vec<Card> {
    let had: HashMap<(bool, i32), slint::Image> = old.iter().filter(|c| c.has_image).map(|c| ((c.is_source, c.id), c.image.clone())).collect();
    for c in new.iter_mut() { if let Some(i) = had.get(&(c.is_source, c.id)) { c.image = i.clone(); c.has_image = true; } }
    new
}
/// The pictures of a new list, in its order.
pub fn covers(ui: &AppWindow, which: &'static str, paths: Vec<String>, more: bool) {
    let have = grid_of(ui, which).iter().enumerate().filter(|(_, c)| c.has_image).map(|(i, _)| i).collect();
    let at = with(which, |c| { c.paths = paths; c.have = have; if !more { c.gen += 1; c.asked.clear(); } c.at.min(c.paths.len()) });
    near(ui, which, at);
}
/// Loads the pictures around poster `at`, the nearest first, and lets go of those far away.
pub fn near(ui: &AppWindow, which: &'static str, at: usize) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let m = grid_of(ui, which);
    let (todo, far, gen) = with(which, |c| {
        c.at = at;
        let (back, on) = c.around();
        let mut todo: Vec<(usize, String)> = (at.saturating_sub(back)..(at + on).min(c.paths.len())).filter(|i| !c.have.contains(i) && !c.asked.contains(i) && !c.paths[*i].is_empty()).map(|i| (i, c.paths[i].clone())).collect();
        todo.sort_by_key(|(i, _)| if *i >= at { i - at } else { (at - i) * 3 });
        c.asked.extend(todo.iter().map(|t| t.0));
        let far: Vec<usize> = c.have.iter().copied().filter(|i| !c.close(*i)).collect();
        for i in &far { c.have.remove(i); }
        (todo, far, c.gen)
    });
    for i in far { if let Some(mut c) = m.row_data(i) { c.image = Default::default(); c.has_image = false; m.set_row_data(i, c); } }
    let w = ui.as_weak();
    let scale = ui.window().scale_factor();
    let (pw, ph, slot) = with(which, |c| c.size).unwrap_or(((110.0 * scale) as u32, (160.0 * scale) as u32, Slot::Shaped));
    let list = Arc::new(parking_lot::Mutex::new(todo.into_iter().collect::<std::collections::VecDeque<_>>()));
    for _ in 0..3 {
        let (engine, w, list) = (engine.clone(), w.clone(), list.clone());
        crate::rt().spawn(async move {
            loop {
                let Some((i, p)) = list.lock().pop_front() else { break };
                let img = images::load(&engine, &p, pw, ph, slot).await;
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    // (another list by now, or scrolled far past it)
                    let ok = with(which, |c| { if c.gen != gen { return false; } c.asked.remove(&i); if img.is_none() { c.paths[i].clear(); } let near = c.close(i); if near && img.is_some() { c.have.insert(i); } near });
                    let (true, Some(img)) = (ok, img) else { return };
                    let m = grid_of(&ui, which);
                    if let Some(mut c) = m.row_data(i) { c.image = img.to_image(); c.has_image = true; m.set_row_data(i, c); }
                });
            }
        });
    }
}

/// How big the pictures of this grid are.
pub fn size(which: &'static str, s: (u32, u32, Slot)) { with(which, |c| c.size = Some(s)); }

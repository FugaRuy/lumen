//! The pictures of long song lists (Songs, a playlist, what's up next): only of the rows that come into view, and only the
//! last few hundred are kept. A list of 8000 songs loaded all of its pictures, which is more than a gigabyte.

use crate::images::{self, Slot};
use crate::music::{model, art_path, Q};
use crate::{AppWindow, ListState, MusicState, NowState, Song};
use parking_lot::Mutex;
use serde_json::Value;
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

/// How many pictures stay: about ten screens of them.
const KEPT: usize = 240;

/// Where the picture of a row comes from.
#[derive(Clone, Default)]
pub struct Art { row: i32, item: i64, path: String, other: String }
impl Art {
    pub fn of(q: &Q) -> Self { Art { row: q.id as i32, item: q.id, path: art_path(q), other: if q.offline { q.thumb.clone() } else { String::new() } } }
    /// Row `i` of a list from YouTube Music.
    pub fn remote(i: usize, v: &Value) -> Self { Art { row: -1 - i as i32, item: 0, path: v["thumb"].as_str().unwrap_or("").into(), other: String::new() } }
}
#[derive(Default)]
struct List { turn: u64, of: Vec<Art>, shown: VecDeque<usize> }
/// A picture that's being waited for: which list, its turn, the row.
type Wish = (String, u64, usize, Art);

thread_local! {
    static LISTS: RefCell<HashMap<String, List>> = RefCell::default();
    /// Pictures by where they come from, the oldest first: another order or the next song doesn't make them blink.
    static HAVE: RefCell<(HashMap<String, (i64, Image)>, VecDeque<String>)> = RefCell::default();
}
/// The wishes, the last one goes first (you may be scrolling past the others), and how many are being fetched.
static WANTED: Mutex<(Vec<Wish>, usize)> = Mutex::new((Vec::new(), 0));

fn songs(ui: &AppWindow, which: &str) -> ModelRc<Song> {
    match which { "list" => ui.global::<ListState>().get_songs(), "queue" => ui.global::<NowState>().get_queue(), _ => ui.global::<MusicState>().get_songs() }
}

/// Another list: its rows, with the pictures that are already here.
pub fn set(ui: &AppWindow, which: &str, mut l: Vec<Song>, of: Vec<Art>) {
    let mut shown = VecDeque::new();
    HAVE.with(|h| {
        let h = h.borrow();
        for (n, (s, a)) in l.iter_mut().zip(&of).enumerate() {
            if let Some((_, i)) = h.0.get(&a.path).filter(|_| shown.len() < KEPT) { s.image = i.clone(); s.has_image = true; shown.push_back(n); }
        }
    });
    LISTS.with(|x| { let mut x = x.borrow_mut(); let turn = x.get(which).map_or(0, |l| l.turn) + 1; x.insert(which.into(), List { turn, of, shown }); });
    let m = model(l);
    match which { "list" => ui.global::<ListState>().set_songs(m), "queue" => ui.global::<NowState>().set_queue(m), _ => ui.global::<MusicState>().set_songs(m) }
    let ms = ui.global::<MusicState>();
    ms.set_anew(ms.get_anew() + 1); // (the rows on the screen ask again)
}
/// More of the same list, under it.
pub fn add(ui: &AppWindow, which: &str, l: Vec<Song>, of: Vec<Art>) {
    LISTS.with(|x| if let Some(x) = x.borrow_mut().get_mut(which) { x.of.extend(of); });
    if let Some(m) = songs(ui, which).as_any().downcast_ref::<VecModel<Song>>() { m.extend(l); }
}
/// A song in another place of the same list.
pub fn moved(ui: &AppWindow, which: &str, a: usize, b: usize) {
    if let Some(m) = songs(ui, which).as_any().downcast_ref::<VecModel<Song>>() { if a < m.row_count() && b < m.row_count() { let s = m.remove(a); m.insert(b, s); } }
    LISTS.with(|x| if let Some(l) = x.borrow_mut().get_mut(which) {
        if a < l.of.len() && b < l.of.len() { let s = l.of.remove(a); l.of.insert(b, s); }
        l.turn += 1; // (a picture on its way was for another row)
        for n in l.shown.iter_mut() { *n = if *n == a { b } else if a < *n && *n <= b { *n - 1 } else if b <= *n && *n < a { *n + 1 } else { *n }; }
    });
    let ms = ui.global::<MusicState>();
    ms.set_anew(ms.get_anew() + 1);
}
/// A song that's known better now: its name, its cover.
pub fn changed(ui: &AppWindow, which: &str, row: usize, s: Song, art: Art) {
    let m = songs(ui, which);
    let Some(old) = m.row_data(row).filter(|o| o.id == s.id) else { return };
    LISTS.with(|x| if let Some(a) = x.borrow_mut().get_mut(which).and_then(|l| l.of.get_mut(row)) { *a = art; });
    m.set_row_data(row, Song { status: old.status, pct: old.pct, image: old.image, has_image: old.has_image, current: old.current, ..s });
}
/// The rows on the screen ask for their pictures again.
pub fn ask(ui: &AppWindow) { let ms = ui.global::<MusicState>(); ms.set_anew(ms.get_anew() + 1); }
/// A song got another cover.
pub fn forget(item: i64) { HAVE.with(|h| h.borrow_mut().0.retain(|_, v| v.0 != item)); }

/// A row came into view.
pub fn seen(ui: &AppWindow, which: &str, row: usize) {
    let Some((turn, art)) = LISTS.with(|x| x.borrow().get(which).and_then(|l| Some((l.turn, l.of.get(row)?.clone())))) else { return };
    if art.path.is_empty() || songs(ui, which).row_data(row).is_none_or(|s| s.has_image) { return; }
    if let Some(i) = HAVE.with(|h| h.borrow().0.get(&art.path).map(|x| x.1.clone())) { return put(ui, which, row, &art, i); }
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    {
        let mut l = WANTED.lock();
        if l.0.iter().any(|x| x.0 == which && x.1 == turn && x.2 == row) { return; }
        l.0.push((which.into(), turn, row, art));
        if l.0.len() > 60 { l.0.remove(0); }
        if l.1 >= 3 { return; }
        l.1 += 1;
    }
    let w = ui.as_weak();
    let px = (50.0 * ui.window().scale_factor()) as u32;
    crate::rt().spawn(async move {
        loop {
            let (which, turn, row, art) = { let mut l = WANTED.lock(); match l.0.pop() { Some(x) => x, None => { l.1 -= 1; return; } } };
            let mut img = images::load(&engine, &art.path, px, px, Slot::Square).await;
            if img.is_none() && !art.other.is_empty() { img = images::load(&engine, &art.other, px, px, Slot::Square).await; }
            let Some(img) = img else { continue };
            let _ = w.upgrade_in_event_loop(move |ui| {
                let img = img.to_image();
                HAVE.with(|h| {
                    let mut h = h.borrow_mut();
                    if h.0.insert(art.path.clone(), (art.item, img.clone())).is_none() { h.1.push_back(art.path.clone()); }
                    while h.1.len() > KEPT { if let Some(old) = h.1.pop_front() { h.0.remove(&old); } }
                });
                if LISTS.with(|x| x.borrow().get(&which).is_some_and(|l| l.turn == turn)) { put(&ui, &which, row, &art, img); }
            });
        }
    });
}
fn put(ui: &AppWindow, which: &str, row: usize, art: &Art, img: Image) {
    let m = songs(ui, which);
    if let Some(mut s) = m.row_data(row).filter(|s| s.id == art.row) { s.image = img; s.has_image = true; m.set_row_data(row, s); }
    // The rows you passed long ago give theirs back.
    let old = LISTS.with(|x| x.borrow_mut().get_mut(which).and_then(|l| { l.shown.push_back(row); if l.shown.len() > KEPT { l.shown.pop_front() } else { None } }));
    if let Some(n) = old.filter(|n| n.abs_diff(row) > 40) { if let Some(mut s) = m.row_data(n) { s.image = Image::default(); s.has_image = false; m.set_row_data(n, s); } }
}

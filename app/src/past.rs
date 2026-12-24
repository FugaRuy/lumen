//! What you searched for before, for each search screen. Kept on the phone (app-settings.json), each one can go, and
//! Settings → Advanced can switch it off.

use crate::{AppWindow, Past};
use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::rc::Rc;

const KEEP: usize = 20;
const PLACES: [&str; 4] = ["watch", "youtube", "music", "read"];

fn list(l: &Value, of: &str) -> Vec<String> { l["past"][of].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect() }
pub fn on() -> bool { crate::settings::local()["remember_searches"] != false }

/// Puts a search at the start of its list (once, whatever the capitals).
fn put(mut l: Vec<String>, q: &str) -> Vec<String> {
    l.retain(|x| x.to_lowercase() != q.to_lowercase());
    l.insert(0, q.to_string());
    l.truncate(KEEP);
    l
}

fn change(ui: &AppWindow, of: &str, f: impl FnOnce(Vec<String>) -> Vec<String>) {
    let mut l = crate::settings::local();
    let new = f(list(&l, of));
    if !l["past"].is_object() { l["past"] = json!({}); }
    l["past"][of] = json!(new);
    crate::settings::save_local_pub(&l);
    load(ui);
}

/// You searched for this (a link isn't a search).
pub fn add(ui: &AppWindow, of: &str, q: &str) {
    let q = q.trim();
    if q.chars().count() < 2 || q.contains("://") || q.starts_with("magnet:") || !on() { return; }
    if list(&crate::settings::local(), of).first().map(String::as_str) == Some(q) { return; }
    change(ui, of, |l| put(l, q));
}

pub fn load(ui: &AppWindow) {
    let l = crate::settings::local();
    let m = |of: &str| ModelRc::from(Rc::new(VecModel::from(list(&l, of).into_iter().map(SharedString::from).collect::<Vec<_>>())));
    let p = ui.global::<Past>();
    p.set_watch(m("watch")); p.set_youtube(m("youtube")); p.set_music(m("music")); p.set_read(m("read"));
}

/// Settings: remember them or not. Not: what's there goes too.
pub fn switch(ui: &AppWindow, on: bool) {
    let mut l = crate::settings::local();
    l["remember_searches"] = json!(on);
    if !on { l["past"] = json!({}); }
    crate::settings::save_local_pub(&l);
    load(ui);
}

pub fn wire(ui: &AppWindow) {
    let p = ui.global::<Past>();
    let w = ui.as_weak();
    p.on_forget(move |of, i| { if let Some(ui) = w.upgrade() { change(&ui, &of, |mut l| { if (i as usize) < l.len() { l.remove(i as usize); } l }); } });
    let w = ui.as_weak();
    p.on_clear(move |of| {
        let Some(ui) = w.upgrade() else { return };
        if !PLACES.contains(&of.as_str()) { return; }
        let was = list(&crate::settings::local(), &of);
        change(&ui, &of, |_| vec![]);
        let of = of.to_string();
        crate::toast_with(ui.as_weak(), "Searches cleared".into(), "Undo", move |ui| change(ui, &of, |_| was));
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn newest_first_and_once() {
        let l = super::put(vec!["one".into(), "Two".into()], "two");
        assert_eq!(l, ["two", "one"]);
        let many = (0..40).fold(vec![], |l, i| super::put(l, &format!("q{i}")));
        assert_eq!((many.len(), many[0].as_str()), (super::KEEP, "q39"));
    }
}

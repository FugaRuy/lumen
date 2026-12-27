//! What you searched for before, for each search screen. Kept on the phone (app-settings.json), each one can go, and
//! Settings → Advanced can switch it off.

use crate::model;
use crate::{AppWindow, Past};
use serde_json::{json, Value};
use slint::{ComponentHandle, SharedString};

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
    crate::settings::keep_with(|l| {
        let new = f(list(l, of));
        if !l["past"].is_object() { l["past"] = json!({}); }
        l["past"][of] = json!(new);
    });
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
    let m = |of: &str| model(list(&l, of).into_iter().map(SharedString::from).collect::<Vec<_>>());
    let p = ui.global::<Past>();
    p.set_watch(m("watch")); p.set_youtube(m("youtube")); p.set_music(m("music")); p.set_read(m("read"));
}

/// Settings: remember them or not. Not: what's there goes too.
pub fn switch(ui: &AppWindow, on: bool) {
    crate::settings::keep_with(|l| { l["remember_searches"] = json!(on); if !on { l["past"] = json!({}); } });
    load(ui);
}

/// "Also in": the same words in another part of Lumen. The search you were in closes.
fn elsewhere(ui: &AppWindow, part: &str, q: &str) {
    let q = q.trim();
    if q.is_empty() { return; }
    ui.global::<crate::MusicSearchState>().set_open(false);
    ui.global::<crate::SearchState>().set_open(false);
    ui.global::<crate::FindState>().set_open(false);
    ui.global::<crate::BookSearchState>().set_open(false);
    if ui.global::<crate::YtPage>().get_kind() == "search" { ui.global::<crate::YtPage>().set_open(false); }
    let tab = |t: i32| if ui.get_tab() != t { ui.set_tab(t); ui.invoke_tab_changed(t); };
    match part {
        "music" => {
            tab(crate::TAB_MUSIC);
            let s = ui.global::<crate::MusicSearchState>();
            s.set_query(q.into()); s.set_kind(0); s.set_open(true);
            s.invoke_search(q.into(), 0);
        }
        "youtube" => { tab(crate::TAB_YOUTUBE); crate::youtube::find(ui, q); }
        "watch" => {
            tab(crate::TAB_WATCH);
            let s = ui.global::<crate::SearchState>();
            s.set_query(q.into()); s.set_open(true);
            s.invoke_search(q.into());
        }
        "manga" => { crate::read::show(ui, "manga"); crate::manga::find_for(ui, q); }
        _ => { crate::read::show(ui, "book"); crate::read::find_book(ui, q.into(), 1); }
    }
}

pub fn wire(ui: &AppWindow) {
    { let w = ui.as_weak(); ui.global::<crate::AlsoIn>().on_go(move |p, q| { if let Some(ui) = w.upgrade() { elsewhere(&ui, &p, &q); } }); }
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

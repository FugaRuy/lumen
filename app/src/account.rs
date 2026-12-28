//! Signing in to YouTube: the question on the Music and YouTube tabs, Google's page (SignIn.java shows it in a window of
//! its own; the cookies it leaves go straight to the engine, `lumen::ytaccount`), and who's used for what.

use crate::engine;
use crate::{Acc, AccountState, AppWindow};
use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::time::Duration;


thread_local! {
    /// "Not now": not again until the app is started again.
    static ASKED: Cell<bool> = const { Cell::new(false) };
    /// Signing in for this tab; its page is open.
    static WAITING: RefCell<Option<String>> = const { RefCell::new(None) };
    static PHOTOS: RefCell<std::collections::HashMap<String, slint::Image>> = RefCell::default();
}

pub fn wire(ui: &AppWindow) {
    let s = ui.global::<AccountState>();
    let w = ui.as_weak();
    lumen::ytaccount::when_ended(move || {
        let w = w.clone();
        // (what's on the screen first, then the question)
        let _ = slint::invoke_from_event_loop(move || slint::Timer::single_shot(Duration::from_millis(900), move || {
            let Some(ui) = w.upgrade() else { return };
            refresh(&ui);
            if ui.get_tab() == crate::TAB_SETTINGS { crate::settings::reload(ui.as_weak()); }
            let of = match ui.get_tab() { crate::TAB_MUSIC => "music", crate::TAB_YOUTUBE => "youtube", _ => return };
            if ui.global::<crate::PlayerState>().get_open() || ui.global::<crate::NowState>().get_full() || crate::space::inside() { return; }
            maybe_ask(&ui, of);
        }));
    });
    let w = ui.as_weak();
    s.on_show(move |of| { if let Some(ui) = w.upgrade() { refresh(&ui); open(&ui, &of); } });
    let w = ui.as_weak();
    s.on_sign_in(move |of| { if let Some(ui) = w.upgrade() { sign_in(&ui, &of); } });
    let w = ui.as_weak();
    s.on_later(move || {
        ASKED.with(|a| a.set(true));
        // (every time you open Lumen would be a nuisance; when YouTube refuses something, ask_now still asks)
        if ui_ended(&w) { crate::settings::keep("yt_again_after", json!(lumen::db::now() + 86400)); } else { crate::settings::keep("yt_ask_after", json!(lumen::db::now() + 7 * 86400)); }
        if let Some(ui) = w.upgrade() { ui.global::<AccountState>().set_ask("".into()); }
    });
    let w = ui.as_weak();
    s.on_never(move || {
        let Some(ui) = w.upgrade() else { return };
        ui.global::<AccountState>().set_ask("".into());
        crate::settings::keep("yt_no_ask", json!(true));
        crate::toast(ui.as_weak(), "You can always sign in with the round button at the top".into());
    });
    let w = ui.as_weak();
    s.on_choose(move |id| {
        let (Some(ui), Some(e)) = (w.upgrade(), engine()) else { return };
        let s = ui.global::<AccountState>();
        let what = if s.get_same() { "both".to_string() } else { s.get_open().to_string() };
        if let Err(e) = lumen::ytaccount::choose(&e.app, &what, &id) { crate::toast(ui.as_weak(), e.to_string()); }
        changed(&ui);
    });
    let w = ui.as_weak();
    s.on_set_same(move |on| {
        let (Some(ui), Some(e)) = (w.upgrade(), engine()) else { return };
        crate::settings::keep("yt_apart", json!(!on));
        let s = ui.global::<AccountState>();
        s.set_same(on);
        // One for both again: the one of the tab you're on.
        let mine = if s.get_open() == "music" { s.get_music() } else { s.get_youtube() };
        if on && s.get_music().id != s.get_youtube().id { let _ = lumen::ytaccount::choose(&e.app, "both", &mine.id); changed(&ui); } else { refresh(&ui); }
    });
    let w = ui.as_weak();
    s.on_sign_out(move |id| {
        let (Some(ui), Some(e)) = (w.upgrade(), engine()) else { return };
        match lumen::ytaccount::sign_out(&e.app, &id) { Ok(()) => crate::toast(ui.as_weak(), "Signed out".into()), Err(e) => crate::toast(ui.as_weak(), format!("Couldn't sign out: {e}")) }
        changed(&ui);
    });
}

/// The accounts, as the screens show them.
pub fn refresh(ui: &AppWindow) {
    let Some(e) = engine() else { return };
    let v = lumen::ytaccount::list(&e.app);
    let (yt, mu) = (v["youtube"].as_str().unwrap_or(""), v["music"].as_str().unwrap_or(""));
    let s = ui.global::<AccountState>();
    let here = if s.get_open() == "music" { mu } else { yt };
    let acc = |a: &Value| {
        let t = |k: &str| a[k].as_str().unwrap_or("").to_string();
        let id = t("id");
        let used = match (id == yt, id == mu) { (true, true) => "YouTube, Music", (true, _) => "YouTube", (_, true) => "Music", _ => "not used now" };
        let photo = PHOTOS.with(|p| p.borrow().get(&id).cloned());
        Acc {
            detail: if a["ended"] == true { "Signed out. Tap to sign in again".into() } else { [t("detail"), used.into()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ").into() },
            letter: t("name").chars().next().unwrap_or('?').to_uppercase().to_string().into(),
            name: t("name").into(), chosen: id == here && a["ended"] != true, ended: a["ended"] == true,
            has_photo: photo.is_some(), photo: photo.unwrap_or_default(), id: id.into(),
        }
    };
    let list: Vec<Value> = v["accounts"].as_array().cloned().unwrap_or_default();
    let who = |id: &str| list.iter().find(|a| !id.is_empty() && a["id"] == id && a["ended"] != true).map(acc).unwrap_or_default();
    s.set_youtube(who(yt));
    s.set_music(who(mu));
    // Who was used here and has to sign in again.
    let gone = |id: &str| list.iter().find(|a| !id.is_empty() && a["id"] == id && a["ended"] == true);
    s.set_ran_out(match (gone(yt), gone(mu)) { (Some(_), Some(_)) => "both", (Some(_), _) => "youtube", (_, Some(_)) => "music", _ => "" }.into());
    s.set_ran_out_name(gone(if s.get_open() == "music" || s.get_ask() == "music" { mu } else { yt }).or(gone(yt)).or(gone(mu)).and_then(|a| a["name"].as_str()).unwrap_or("").into());
    s.set_same(yt == mu && crate::settings::local()["yt_apart"] != true);
    s.set_accounts(ModelRc::new(VecModel::from(list.iter().map(acc).collect::<Vec<_>>())));
    for a in &list {
        let (id, url) = (a["id"].as_str().unwrap_or("").to_string(), a["photo"].as_str().unwrap_or("").to_string());
        if url.is_empty() || PHOTOS.with(|p| p.borrow().contains_key(&id)) { continue; }
        let (w, e) = (ui.as_weak(), e.clone());
        crate::rt().spawn(async move {
            let Some(px) = crate::images::load(&e, &url, 120, 120, crate::images::Slot::Square).await else { return };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if PHOTOS.with(|p| p.borrow_mut().insert(id, px.to_image())).is_none() { refresh(&ui); }
            });
        });
    }
}

fn open(ui: &AppWindow, of: &str) {
    let s = ui.global::<AccountState>();
    // Nobody yet: straight to the question, which says what it's for.
    if slint::Model::row_count(&s.get_accounts()) == 0 { s.set_ask(of.into()); return; }
    s.set_open(of.into());
    refresh(ui);
}
pub fn manage(ui: &AppWindow) { refresh(ui); open(ui, "youtube"); }

/// You went to the Music or YouTube tab: asks to sign in, if you aren't.
pub fn maybe_ask(ui: &AppWindow, of: &str) {
    refresh(ui);
    warm(of);
    if crate::space::inside() || crate::net::off() { return; }
    let s = ui.global::<AccountState>();
    let me = if of == "music" { s.get_music() } else { s.get_youtube() };
    // Signed out by YouTube, while it was used here: that's told, also to somebody who never wants to be asked.
    let (out, l) = (s.get_ran_out() == "both" || s.get_ran_out() == of, crate::settings::local());
    let wait = |k: &str| l[k].as_i64().is_some_and(|t| lumen::db::now() < t);
    if !me.id.is_empty() || ASKED.with(|a| a.get()) || WAITING.with(|w| w.borrow().is_some()) || crate::jvm::came_back() { return; }
    if if out { wait("yt_again_after") } else { l["yt_no_ask"] == true || wait("yt_ask_after") } { return; }
    if crate::jvm::test_switch("debug.lumen.ask").as_deref() == Some("no") { return; }
    // Someone who chose "No account" on purpose isn't asked.
    if slint::Model::row_count(&s.get_accounts()) > 0 && !out { return; }
    s.set_ask(of.into());
}
fn warm(of: &str) {
    let (Some(e), music) = (engine(), of == "music") else { return };
    crate::rt().spawn(async move { tokio::time::sleep(Duration::from_secs(2)).await; lumen::yt::warm(&e.app, music); });
}
/// YouTube refused something and an account would help: asks, also after "Not now".
pub fn ask_now(ui: &AppWindow, of: &str) { ui.global::<AccountState>().set_ask(of.into()); }

fn sign_in(ui: &AppWindow, of: &str) {
    let s = ui.global::<AccountState>();
    s.set_ask("".into());
    s.set_open("".into());
    let of = if of.is_empty() { "youtube" } else { of };
    WAITING.with(|w| *w.borrow_mut() = Some(of.to_string()));
    if !crate::jvm::sign_in() { WAITING.with(|w| *w.borrow_mut() = None); crate::toast(ui.as_weak(), "The sign-in page couldn't be opened".into()); return; }
    poll(ui.as_weak());
}

/// Google's page is open: waits for what comes of it.
fn poll(w: slint::Weak<AppWindow>) {
    slint::Timer::single_shot(Duration::from_millis(400), move || {
        let (Some(ui), Some(e)) = (w.upgrade(), engine()) else { return };
        let Some(got) = crate::jvm::signed_in() else { return poll(w) };
        let Some(of) = WAITING.with(|w| w.borrow_mut().take()) else { return };
        if got.is_empty() { ASKED.with(|a| a.set(true)); return; } // closed without signing in
        ui.global::<AccountState>().set_busy(true);
        crate::toast(ui.as_weak(), "Signing in…".into());
        // The first sign-in counts for both. Another account next to it is for the tab you're on (one switch makes it
        // both again).
        let others = lumen::ytaccount::list(&e.app)["accounts"].as_array().is_some_and(|a| a.iter().any(|x| x["ended"] != true));
        let what = if others { of } else { "both".to_string() };
        crate::rt().spawn(async move {
            let r = lumen::ytaccount::add(&e.app, &got, &what).await;
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                ui.global::<AccountState>().set_busy(false);
                match r {
                    Ok(v) => {
                        // (an earlier "Not now" says nothing about this one)
                        ASKED.with(|a| a.set(false));
                        crate::settings::keep("yt_again_after", json!(0));
                        let now = engine().map(|e| lumen::ytaccount::list(&e.app)).unwrap_or_default();
                        if now["same"] != true { crate::settings::keep("yt_apart", json!(true)); }
                        crate::toast(ui.as_weak(), format!("Signed in as {}", v["name"].as_str().unwrap_or("you"))); changed(&ui);
                        crate::player::try_again(&ui);
                    }
                    Err(e) => crate::toast(ui.as_weak(), format!("Couldn't sign in: {e}")),
                }
            });
        });
    });
}

/// Someone else (or nobody) is signed in now: everything personal is asked for again.
fn changed(ui: &AppWindow) {
    refresh(ui);
    warm("youtube");
    crate::youtube::reselect(ui);
    crate::music::new_account(ui);
}
fn ui_ended(w: &slint::Weak<AppWindow>) -> bool { w.upgrade().is_some_and(|ui| !ui.global::<AccountState>().get_ran_out().is_empty()) }

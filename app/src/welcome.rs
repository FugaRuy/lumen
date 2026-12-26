//! The first start after installing: your backup back, or fresh. After a backup was put back: what's here again and what
//! only you can do (sign in, download again). And: is there a newer Lumen?

use crate::settings::{action, header, info};
use crate::{AppWindow, BackRow, Icons, SetRow, WelcomeState};
use lumen::App;
use serde_json::Value;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

thread_local! {
    static NEWER: RefCell<Value> = const { RefCell::new(Value::Null) };
    static LOOKED: Cell<Option<Instant>> = const { Cell::new(None) };
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}
fn engine() -> Option<std::sync::Arc<lumen::Embedded>> { crate::ENGINE.get().cloned() }
fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> { ModelRc::from(Rc::new(VecModel::from(v))) }

fn count(app: &App, sql: &str) -> i64 { app.db.conn().query_row(sql, [], |r| r.get(0)).unwrap_or(0) }
fn empty(app: &App) -> bool { count(app, "SELECT (SELECT COUNT(*) FROM items) + (SELECT COUNT(*) FROM msources) + (SELECT COUNT(*) FROM xstores) + (SELECT COUNT(*) FROM playlists)") == 0 }

/// Once the engine is there.
pub fn start(ui: &AppWindow) {
    look(ui);
    let Some(e) = engine() else { return };
    let ws = ui.global::<WelcomeState>();
    if std::fs::remove_file(e.app.data.join("welcome-back")).is_ok() {
        ws.set_back(true);
        ws.set_summary(what(&e.app).into());
        ws.set_news(model(lumen::update::news().into_iter().map(SharedString::from).collect()));
        rows(ui);
        ws.set_open(true);
        // The sources come back one by one: the list follows them.
        let (t, w) = (slint::Timer::default(), ui.as_weak());
        t.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || { if let Some(ui) = w.upgrade() { if ui.global::<WelcomeState>().get_open() { rows(&ui); } } });
        TIMER.with(|x| *x.borrow_mut() = Some(t));
        return;
    }
    let l = crate::settings::local();
    if l["welcomed"] == true || std::env::var("LUMEN_NO_WELCOME").is_ok() { return; }
    if empty(&e.app) { ws.set_back(false); ws.set_open(true); } else { welcomed(); }
}
fn welcomed() { crate::settings::keep("welcomed", serde_json::json!(true)); }

/// "312 songs, 14 shows and films, 23 manga and 5 playlists are back."
fn what(app: &App) -> String {
    let n = |k: i64, one: &str, many: &str| (k > 0).then(|| if k == 1 { format!("1 {one}") } else { format!("{k} {many}") });
    let l: Vec<String> = [
        n(count(app, "SELECT COUNT(*) FROM items WHERE section='music'"), "song", "songs"),
        n(count(app, "SELECT COUNT(*) FROM sources WHERE kind IN ('show','movie')"), "show or film", "shows and films"),
        n(count(app, "SELECT COUNT(*) FROM sources WHERE section='manga' AND in_library=1"), "manga", "manga"),
        n(count(app, "SELECT COUNT(*) FROM sources WHERE section IN ('book','novel','audiobook')"), "book", "books"),
        n(count(app, "SELECT COUNT(*) FROM playlists"), "playlist", "playlists"),
        n(app.db.addons().len() as i64, "add-on", "add-ons"),
    ].into_iter().flatten().collect();
    match l.as_slice() { [] => "Your settings are back.".into(), [a] => format!("{a} and your settings are back."), [a @ .., z] => format!("{} and {z} are back, with your history and settings.", a.join(", ")) }
}

fn rows(ui: &AppWindow) {
    let Some(e) = engine() else { return };
    let ic = ui.global::<Icons>();
    let mut v = vec![];
    let all = count(&e.app, "SELECT COUNT(*) FROM xapks");
    if all > 0 {
        let gone = lumen::ext::missing(&e.app) as i64;
        v.push(BackRow { key: "".into(), title: "Your manga sources".into(), sub: if gone == 0 { format!("All {all} are installed again").into() } else if crate::net::off() { "They come back once there's internet".into() } else { format!("{} of {all} installed again, straight from their stores", all - gone).into() }, icon: ic.get_menu_book_fill(), button: "".into(), busy: gone > 0 && !crate::net::off(), done: gone == 0 });
    }
    let names: Vec<String> = lumen::ytaccount::list(&e.app)["accounts"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str().map(String::from)).collect();
    v.push(BackRow { key: "yt".into(), title: "YouTube".into(), sub: if names.is_empty() { "Sign-ins are never in a backup".into() } else { format!("Signed in: {}", names.join(", ")).into() }, icon: ic.get_smart_display_fill(), button: "Sign in".into(), busy: false, done: !names.is_empty() });
    // Folders of the phone: Android forgot that Lumen may look in them.
    for (kind, title) in [("video", "Your own videos"), ("music", "Your own music")] {
        let n = crate::own::folders(kind);
        if n == 0 { continue; }
        let ok = crate::own::seen(kind);
        v.push(BackRow { key: format!("own-scan:{kind}").into(), title: title.into(), sub: if ok { "They play again".into() } else { format!("In {n} {} on this phone. Android asks once more whether Lumen may see them", if n == 1 { "folder" } else { "folders" }).into() }, icon: ic.get_folder_fill(), button: "Allow".into(), busy: false, done: ok });
    }
    let n = lumen::backup::missing(&e.app).len();
    let going = GOT.get();
    if n > 0 || going > 0 { v.push(BackRow { key: "files".into(), title: "Your downloads".into(), sub: if going > 0 { format!("{going} are being downloaded again").into() } else { format!("{n} {} on the phone when you made the backup", if n == 1 { "file was" } else { "files were" }).into() }, icon: ic.get_download_fill(), button: "Get".into(), busy: false, done: going > 0 }); }
    let ws = ui.global::<WelcomeState>();
    let old = ws.get_rows();
    if !slint::Model::iter(&old).map(|r| (r.sub.clone(), r.done)).eq(v.iter().map(|r| (r.sub.clone(), r.done))) { ws.set_rows(model(v)); }
}
thread_local! { static GOT: Cell<usize> = const { Cell::new(0) }; }

/// A backup was chosen on the first start: no more questions, there's nothing to lose. False: ask as usual.
pub fn chosen(ui: &AppWindow, path: &std::path::Path) -> bool {
    let ws = ui.global::<WelcomeState>();
    if !ws.get_open() || ws.get_back() { return false; }
    match lumen::backup::about(path) {
        Ok(_) => { ws.set_note("".into()); ws.set_busy(true); crate::backup::take(path.to_path_buf()); crate::backup::restore(ui); }
        Err(e) => ws.set_note(format!("{e}. Choose the file that starts with “Lumen”.").into()),
    }
    true
}

// ---------------------------------------------------------------- a newer Lumen

/// Asks GitHub, at most every six hours.
pub fn look(ui: &AppWindow) {
    if crate::net::off() || LOOKED.get().is_some_and(|t| t.elapsed() < Duration::from_secs(6 * 3600)) { return; }
    LOOKED.set(Some(Instant::now()));
    let (Some(e), w) = (engine(), ui.as_weak()) else { return };
    crate::rt().spawn(async move {
        let Ok(v) = e.call("GET", "/api/update", None).await else { return };
        if v["newer"] != true { return; }
        let _ = slint::invoke_from_event_loop(move || { NEWER.with(|n| *n.borrow_mut() = v); if let Some(ui) = w.upgrade() { crate::settings::reload(ui.as_weak()); } });
    });
}
/// For the card in Settings.
pub fn newer() -> Option<String> {
    NEWER.with(|n| { let n = n.borrow(); (n["newer"] == true).then(|| { let k = n["news"].as_array().map_or(0, |l| l.len()); if k > 0 { format!("{k} new thing{}, {}", if k == 1 { "" } else { "s" }, crate::downloads::size(n["size"].as_u64().unwrap_or(0))) } else { crate::downloads::size(n["size"].as_u64().unwrap_or(0)) } }) })
}
pub fn update_rows(v: &mut Vec<SetRow>) {
    let n = NEWER.with(|n| n.borrow().clone());
    v.push(action("update-get", "Back up and download it", "Saves a backup in Downloads → Lumen, then opens the download in your browser", "Start", false));
    v.push(header("Then"));
    v.push(info("1. Uninstall this Lumen", "Android asks for that, because every version has a key of its own"));
    v.push(info("2. Open the file you downloaded", n["file"].as_str().unwrap_or("Lumen.apk")));
    v.push(info("3. Tap Get my backup back", "Lumen asks for it when it starts for the first time"));
    let l: Vec<&str> = n["news"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
    if !l.is_empty() { v.push(header("What's new")); for x in l { v.push(crate::settings::note(x)); } }
}
pub fn get_update(ui: &AppWindow) {
    let url = NEWER.with(|n| n.borrow()["url"].as_str().unwrap_or("").to_string());
    if !url.starts_with("https://github.com/FugaRuy/lumen/") { return; }
    crate::backup::before_update(ui, url);
}

pub fn wire(ui: &AppWindow) {
    let ws = ui.global::<WelcomeState>();
    ws.on_restore(crate::backup::choose);
    let w = ui.as_weak();
    ws.on_fresh(move || { if let Some(ui) = w.upgrade() { welcomed(); ui.global::<WelcomeState>().set_open(false); crate::show_tab(&ui, ui.get_tab()); } });
    let w = ui.as_weak();
    ws.on_done(move || { if let Some(ui) = w.upgrade() { welcomed(); ui.global::<WelcomeState>().set_open(false); TIMER.with(|t| *t.borrow_mut() = None); crate::show_tab(&ui, ui.get_tab()); } });
    let w = ui.as_weak();
    ws.on_act(move |k| {
        let Some(ui) = w.upgrade() else { return };
        match k.as_str() {
            "yt" => ui.global::<crate::AccountState>().invoke_sign_in("youtube".into()),
            "files" => { if let Some(e) = engine() { GOT.set(lumen::backup::missing(&e.app).len()); } crate::backup::redownload(&ui); rows(&ui); }
            k if k.starts_with("own-scan:") => crate::own::act(&ui, k),
            _ => {}
        }
    });
}

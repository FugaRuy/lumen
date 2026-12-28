//! The private space in the app: its code (or fingerprint), going in and out, locking when you've been away, and moving
//! titles in and out. What it is and how it's kept: src/space.rs of the engine. Going in or out starts Lumen again
//! with the other library, and every other start is the normal one.
use crate::settings::{action, info, switch};
use crate::{AppWindow, PlayerState, SetRow, SpaceState};
use lumen::space as sp;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// How long you can be away before the code is asked again.
const AWAY: Duration = Duration::from_secs(60);
const MARK: &str = "open-private";

static INSIDE: AtomicBool = AtomicBool::new(false);
static LEFT: parking_lot::Mutex<Option<lumen::clock::Since>> = parking_lot::Mutex::new(None);
thread_local! {
    static CODE: RefCell<String> = const { RefCell::new(String::new()) };
    /// The new code, typed once.
    static FIRST: RefCell<String> = const { RefCell::new(String::new()) };
    static FINGER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// Titles waiting for a yes to "Move …?".
    static MOVING: RefCell<(Vec<i64>, String)> = const { RefCell::new((Vec::new(), String::new())) };
}
pub fn inside() -> bool { INSIDE.load(Relaxed) }
fn data() -> Option<PathBuf> { crate::ENGINE.get().map(|e| e.app.data.clone()) }

/// Which library this start is about: the private one only right after its code was given.
pub fn pick(main: PathBuf) -> PathBuf {
    let go = std::fs::remove_file(main.join(MARK)).is_ok() && sp::exists(&main);
    INSIDE.store(go, Relaxed);
    if go { sp::dir_of(&main) } else { main }
}
/// Once the engine is there.
pub fn start(ui: &AppWindow) {
    let s = ui.global::<SpaceState>();
    s.set_inside(inside());
    s.set_exists(data().is_some_and(|d| sp::exists(&d)));
    if inside() { crate::jvm::hide_recents(true); }
}

fn ask(ui: &AppWindow, step: &str, note: &str) {
    let s = ui.global::<SpaceState>();
    let (title, text) = match step {
        "make" => ("Your private space", "A second Lumen inside Lumen, with its own library, history, searches and downloads. Nothing from it shows here. Choose a code of 4 numbers or more. Longer is safer."),
        "make-again" => ("The same code again", "Remember it well: without the code nobody can open it, not even you."),
        "change" => ("A new code", "4 numbers or more"),
        "change-again" => ("The new code again", ""),
        _ => ("Private space", ""),
    };
    // Only one of the two libraries is open at a time.
    let going = if inside() || step != "code" { 0 } else { crate::ENGINE.get().map(|e| e.app.jobs.snapshot().iter().filter(|j| j.finished == 0).count()).unwrap_or(0) };
    let waits = format!("{} until you're back in the normal Lumen", if going == 1 { "1 download waits".to_string() } else { format!("{going} downloads wait") });
    let text = if going > 0 { waits.as_str() } else { text };
    s.set_step(step.into());
    s.set_title(title.into());
    s.set_text(text.into());
    s.set_note(note.into());
    s.set_busy(false);
    s.set_dots(0);
    CODE.with(|c| c.borrow_mut().clear());
    let locked = inside() && step == "code";
    s.set_can_close(!locked);
    s.set_finger(step == "code" && data().is_some_and(|d| sp::finger(&d)) && crate::jvm::finger_works());
    s.set_open(true);
}
/// "Private space" in Settings, or the Settings tab held.
pub fn open(ui: &AppWindow) {
    if inside() { crate::settings::open_page(ui, "private"); return; }
    let Some(d) = data() else { return };
    if sp::exists(&d) { ask(ui, "code", ""); if ui.global::<SpaceState>().get_finger() { finger(ui); } } else { ask(ui, "make", ""); }
}
/// Back: gives up, but never opens what's locked. True = there was something to close.
pub fn back(ui: &AppWindow) -> Option<bool> {
    let s = ui.global::<SpaceState>();
    if !s.get_open() { return None; }
    if s.get_can_close() { s.invoke_close(); return Some(true); }
    Some(false) // (leaves Lumen, still locked)
}

fn go_in() {
    let Some(d) = data() else { return };
    if std::fs::write(d.join(MARK), "").is_ok() { crate::jvm::restart(); }
}
fn go_out() { crate::jvm::restart(); }

fn unlocked(ui: &AppWindow) {
    if inside() { ui.global::<SpaceState>().set_open(false); } else { ui.global::<SpaceState>().set_busy(true); go_in(); }
}
fn finger(ui: &AppWindow) {
    crate::jvm::finger_ask();
    let (t, w) = (slint::Timer::default(), ui.as_weak());
    t.start(slint::TimerMode::Repeated, Duration::from_millis(120), move || {
        let Some(ok) = crate::jvm::finger_answer() else { return };
        FINGER.with(|f| *f.borrow_mut() = None);
        if let Some(ui) = w.upgrade().filter(|ui| ok && ui.global::<SpaceState>().get_open()) { unlocked(&ui); }
    });
    FINGER.with(|f| *f.borrow_mut() = Some(t));
}

/// The code is complete.
fn done(ui: &AppWindow) {
    let s = ui.global::<SpaceState>();
    let code = CODE.with(|c| c.borrow().clone());
    if s.get_busy() { return; }
    if code.len() < 4 { s.set_note("At least 4 numbers".into()); return; }
    let step = s.get_step().to_string();
    match step.as_str() {
        "make" | "change" => { FIRST.with(|f| *f.borrow_mut() = code); ask(ui, &format!("{step}-again"), ""); return; }
        "make-again" | "change-again" if FIRST.with(|f| *f.borrow() != code) => { ask(ui, step.trim_end_matches("-again"), "Those weren't the same. Choose your code again"); return; }
        _ => {}
    }
    s.set_busy(true);
    let (Some(engine), w, along) = (crate::ENGINE.get().cloned(), ui.as_weak(), s.get_along()) else { return };
    // (working out the key takes a moment on purpose)
    crate::rt().spawn_blocking(move || {
        let d = &engine.app.data;
        let r = match step.as_str() { "make-again" => sp::create(&engine.app, &code, along), "change-again" => sp::change(d, &code), _ => sp::unlock(d, &code) };
        let _ = w.upgrade_in_event_loop(move |ui| match r {
            Ok(()) if step == "change-again" => { ui.global::<SpaceState>().set_open(false); crate::toast(ui.as_weak(), "Your code is changed".into()); }
            Ok(()) => unlocked(&ui),
            Err(e) => { let step = if step == "make-again" { "make" } else if step == "change-again" { "change" } else { "code" }; ask(&ui, step, &e.to_string()); }
        });
    });
}

// ---------------------------------------------------------------- away and back

/// Lumen left the screen (another app, the screen off): covered at once, so it's never seen for a moment.
pub fn left() {
    if !inside() { return; }
    let mut l = LEFT.lock();
    if l.is_none() { *l = Some(lumen::clock::Since::now()); }
    crate::in_window(|ui| { if !ui.global::<SpaceState>().get_open() { ask(ui, "code", ""); ui.global::<SpaceState>().set_covered(true); } });
}
pub fn returned() {
    if !inside() { return; }
    let long = LEFT.lock().take().is_some_and(|t| t.elapsed() >= AWAY);
    crate::in_window(move |ui| {
        let s = ui.global::<SpaceState>();
        if !s.get_open() || !s.get_covered() { return; }
        s.set_covered(false);
        if !long { s.set_open(false); return; }
        if (ui.global::<PlayerState>().get_open() || ui.global::<PlayerState>().get_small()) && !ui.global::<PlayerState>().get_paused() { ui.global::<PlayerState>().invoke_toggle_play(); }
        if s.get_finger() { finger(ui); }
    });
}

// ---------------------------------------------------------------- Settings

pub fn row(ic: &crate::Icons, v: &mut Vec<SetRow>) {
    let Some(d) = data() else { return };
    if !inside() && sp::lock(&d).is_some_and(|l| l.hidden) { return; }
    let sub = if inside() { "You're in it. Code, fingerprint, and out again" } else if sp::exists(&d) { "Opens with your code" } else { "A separate library behind a code" };
    v.push(SetRow { icon: ic.get_lock_fill(), ..crate::settings::big("space-open", "Private space", sub) });
}
/// "private": from inside only.
pub fn rows(v: &mut Vec<SetRow>) {
    let Some(l) = data().and_then(|d| sp::lock(&d)).filter(|_| inside()) else { return };
    v.push(action("space-leave", "Back to the normal Lumen", "Lumen always opens there. After a minute away this space asks for the code again.", "Leave", false));
    v.push(crate::settings::header("Opening it"));
    if crate::jvm::finger_works() { v.push(switch("space-finger", "With my fingerprint", "The code always works too", l.finger)); }
    v.push(switch("space-hidden", "Hide it from Settings", "Then you open it by holding your finger on the Settings tab", l.hidden));
    v.push(action("space-change", "Code", "", "Change", false));
    v.push(crate::settings::header("Good to know"));
    v.push(info("Notifications and the lock screen", "Never say what you watch, hear or download here. New episodes and chapters show inside only."));
    v.push(info("Backups", "This space goes along in the backup you make in the normal Lumen, locked with your code. Files you downloaded don't."));
    v.push(info("Accounts", "You're signed out here. If you do sign in to YouTube, what you watch goes to that account's history."));
    v.push(crate::settings::header(""));
    v.push(action("space-remove", "Delete the private space", "Everything in it, also downloads and books you added here", "Delete", true));
}
pub fn set(key: &str, on: bool) -> bool {
    let Some(d) = data().filter(|_| inside()) else { return false };
    match key { "space-finger" => { let _ = sp::set(&d, |l| l.finger = on); } "space-hidden" => { let _ = sp::set(&d, |l| l.hidden = on); } _ => return false }
    true
}
pub fn act(ui: &AppWindow, key: &str) -> bool {
    match key {
        "space-open" => open(ui),
        "space-leave" => go_out(),
        "space-change" if inside() => ask(ui, "change", ""),
        "space-remove" if inside() => crate::backup::ask(ui, "space-remove-yes", "Delete your private space?", "The library, history and every file in it go for good. The normal Lumen stays as it is.", "Delete"),
        "space-remove-yes" if inside() => { if let Some(d) = data() { if let Err(e) = sp::remove(&d) { crate::toast(ui.as_weak(), format!("Couldn't delete all of it: {e}")); return true; } } go_out(); }
        "space-move-yes" => moved(ui),
        _ => return false,
    }
    true
}

// ---------------------------------------------------------------- moving titles

/// "Move to my private space" (or out of it), for titles in the library.
pub fn move_ask(ui: &AppWindow, sources: Vec<i64>, name: &str) {
    let w = ui.as_weak();
    if sources.is_empty() { return crate::toast(w, "Play, follow or download it first, then it can move".into()); }
    let Some(engine) = crate::ENGINE.get() else { return };
    let busy = engine.app.jobs.snapshot().iter().any(|j| j.finished == 0 && j.item_id.and_then(|i| engine.app.db.item(i)).and_then(|i| i.source_id).is_some_and(|s| sources.contains(&s)));
    if busy { return crate::toast(w, "It's still downloading. Move it when that's done".into()); }
    MOVING.with(|m| *m.borrow_mut() = (sources, name.into()));
    let (title, body) = if inside() { ("Move it out?", format!("“{name}” goes to the normal Lumen, with where you were and what you downloaded.")) } else { ("Move it to your private space?", format!("“{name}” disappears here and goes there, with where you were and what you downloaded.")) };
    crate::backup::ask(ui, "space-move-yes", title, &body, "Move");
}
fn moved(ui: &AppWindow) {
    let (sources, name) = MOVING.with(|m| std::mem::take(&mut *m.borrow_mut()));
    let (Some(engine), w) = (crate::ENGINE.get().cloned(), ui.as_weak()) else { return };
    if sources.is_empty() { return; }
    let items: Vec<i64> = sources.iter().flat_map(|s| engine.app.db.items(&lumen::db::ItemQuery { source: Some(*s), section: Some("*".into()), limit: Some(100_000), ..Default::default() }).unwrap_or_default()).map(|i| i.id).collect();
    crate::music::stop_if(ui, &items);
    crate::detail::left_library(ui);
    crate::toast(w.clone(), format!("Moving “{name}”…"));
    crate::rt().spawn(async move {
        let (e2, s2) = (engine.clone(), sources.clone());
        let r = tokio::task::spawn_blocking(move || sp::carry(&e2.app, &s2)).await.map_err(anyhow::Error::from).and_then(|r| r);
        let yours = match r { Ok(l) => l, Err(e) => { crate::toast(w, e.to_string()); return; } };
        sp::forget(&engine.app, &sources);
        for s in &sources { if let Err(e) = engine.call("DELETE", &format!("/api/sources/{s}?files=true"), None).await { crate::toast(w.clone(), format!("It's there now, but couldn't be removed here: {e}")); return; } }
        for f in yours { let _ = std::fs::remove_file(f); } // (they were copied whole; this finishes the move)
        let e2 = engine.clone();
        let _ = tokio::task::spawn_blocking(move || sp::sweep(&e2.app)).await;
        crate::toast(w.clone(), if inside() { format!("“{name}” is in the normal Lumen now") } else { format!("“{name}” is in your private space now") });
        let _ = w.upgrade_in_event_loop(|ui| { crate::watch::refresh(ui.as_weak()); crate::show_tab(&ui, ui.get_tab()); });
    });
}

pub fn wire(ui: &AppWindow) {
    let s = ui.global::<SpaceState>();
    let w = ui.as_weak();
    s.on_digit(move |k| { let Some(ui) = w.upgrade() else { return }; let s = ui.global::<SpaceState>(); if s.get_busy() { return; } s.set_note("".into()); let n = CODE.with(|c| { let mut c = c.borrow_mut(); if c.len() < 12 { c.push_str(&k); } c.len() }); s.set_dots(n as i32); });
    let w = ui.as_weak();
    s.on_less(move || { let Some(ui) = w.upgrade() else { return }; let n = CODE.with(|c| { let mut c = c.borrow_mut(); c.pop(); c.len() }); ui.global::<SpaceState>().set_dots(n as i32); });
    let w = ui.as_weak();
    s.on_done(move || { if let Some(ui) = w.upgrade() { done(&ui); } });
    let w = ui.as_weak();
    s.on_ask_finger(move || { if let Some(ui) = w.upgrade() { finger(&ui); } });
    let w = ui.as_weak();
    s.on_close(move || { if let Some(ui) = w.upgrade() { ui.global::<SpaceState>().set_open(false); CODE.with(|c| c.borrow_mut().clear()); FIRST.with(|c| c.borrow_mut().clear()); FINGER.with(|f| *f.borrow_mut() = None); } });
    s.on_leave(go_out);
    let w = ui.as_weak();
    s.on_enter(move || { if let Some(ui) = w.upgrade() { open(&ui); } });
}

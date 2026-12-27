//! Playing on a TV or speaker, on the screen: the button and the list of what's on the Wi-Fi, the player and the music player as a remote
//! control, and the bar at the bottom while you do something else. The casting itself is the engine's (src/cast).
//!
//! Off until you switch it on in Settings → Playback: then there's no button for it anywhere.
use crate::{jvm, music, player, AppWindow, CastState, NowState, PlayerState, Track};
use lumen::cast::{self, Device, Do, Wish};
use parking_lot::Mutex;
use slint::ComponentHandle;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// It's a song, podcast or audiobook: the music player is the remote control.
static SOUND: AtomicBool = AtomicBool::new(false);
/// Once it's over there: go on here.
static HERE: AtomicBool = AtomicBool::new(false);
/// Stopped by you, so nothing has to be said about it.
static QUIET: AtomicBool = AtomicBool::new(false);
/// What the screen shows now, and whether its end was dealt with.
static SHOWN: AtomicI64 = AtomicI64::new(0);
static ENDED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Look { found: Vec<Device>, since: Option<Instant>, over: bool, note: String, task: Option<tokio::task::JoinHandle<()>> }
static LOOK: Mutex<Look> = Mutex::new(Look { found: Vec::new(), since: None, over: false, note: String::new(), task: None });
thread_local! { static TIMER: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) }; }

pub fn enabled() -> bool { crate::settings::local()["casting"] == true }
/// The buttons, there or not.
pub fn apply(ui: &AppWindow) {
    let on = enabled();
    ui.global::<PlayerState>().set_can_cast(on);
    ui.global::<CastState>().set_can(on);
    if !on && self::on() { stop(); }
}

pub fn on() -> bool { cast::on() }
pub fn video_on() -> bool { cast::on() && !SOUND.load(Relaxed) }
pub fn sound_on() -> bool { cast::on() && SOUND.load(Relaxed) }

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<CastState>();
    c.on_toggle(toggle);
    c.on_stop(stop);
    let w = ui.as_weak();
    c.on_open(move || if let (Some(ui), Some(n)) = (w.upgrade(), cast::now()) { if n.over || !crate::youtube::page_on_tv(&ui, n.item) { send(&ui, n.item, None); } else { picture(&ui, n.item); } });
    let w = ui.as_weak();
    c.on_pick(move || if let Some(ui) = w.upgrade() { player::menu::open_panel(&ui, "cast"); });
}

// ---------------------------------------------------------------- the list

pub fn look(ui: &AppWindow) {
    stop_looking();
    let Some(e) = crate::ENGINE.get().cloned() else { return };
    let w = ui.as_weak();
    { let mut l = LOOK.lock(); l.found.clear(); l.since = Some(Instant::now()); l.over = false; l.note.clear(); }
    let task = crate::rt().spawn(async move {
        let show = { let w = w.clone(); move || { let _ = w.upgrade_in_event_loop(|ui| if ui.global::<PlayerState>().get_sheet() == "cast" { player::menu::show(&ui); }); } };
        let r = cast::look(&e.app, Duration::from_secs(15), |d| {
            let mut l = LOOK.lock();
            match l.found.iter_mut().find(|x| x.id == d.id) { Some(x) => *x = d.clone(), None => l.found.push(d.clone()) }
            // (some TVs answer twice, as a Chromecast and as a TV: the first does more)
            let same: Vec<_> = l.found.iter().filter(|d| matches!(d.kind, cast::Kind::Cast)).map(|d| d.at.ip()).collect();
            l.found.retain(|d| matches!(d.kind, cast::Kind::Cast) || !same.contains(&d.at.ip()) || d.at.ip().is_loopback());
            drop(l);
            show();
        }).await;
        { let mut l = LOOK.lock(); l.over = true; if let Err(e) = r { l.note = e.to_string(); } }
        show();
    });
    LOOK.lock().task = Some(task);
}
pub fn stop_looking() { if let Some(t) = LOOK.lock().task.take() { t.abort(); } }

pub fn rows(ui: &AppWindow) -> Vec<Track> {
    let ic = ui.global::<crate::Icons>();
    let row = |kind: &str, id: i32, title: &str, detail: &str| Track { id, kind: kind.into(), title: title.into(), detail: detail.into(), ..Default::default() };
    let now = cast::now().filter(|n| !n.over);
    let l = LOOK.lock();
    let mut v = vec![Track { icon: ic.get_smartphone(), selected: now.is_none(), ..row("device", 0, "This phone", if now.is_some() { "Goes on here, from the same place" } else { "" }) }];
    if let Some(n) = now.as_ref().filter(|n| !l.found.iter().any(|d| d.id == n.device_id)) { v.push(Track { icon: ic.get_cast_connected(), selected: true, ..row("device", -1, &n.device, "") }); }
    let video = !(SOUND.load(Relaxed) && now.is_some()) && ui.global::<PlayerState>().get_open() && !ui.global::<PlayerState>().get_only_sound();
    for (i, d) in l.found.iter().enumerate().filter(|(_, d)| d.picture || !video) {
        let kind = match &d.kind { cast::Kind::Cast if !d.picture => "Speaker", cast::Kind::Cast => "Chromecast", _ => "TV" };
        let detail = if d.model.is_empty() || d.model.eq_ignore_ascii_case(kind) || d.model == d.name { kind.to_string() } else { d.model.clone() };
        v.push(Track { icon: if d.picture { ic.get_tv() } else { ic.get_speaker() }, selected: now.as_ref().is_some_and(|n| n.device_id == d.id), ..row("device", i as i32 + 1, &d.name, &detail) });
    }
    if !l.note.is_empty() { v.push(row("note", 0, &format!("{}.", l.note.trim_end_matches('.')), "")); }
    else if !l.over { v.push(row("note", 0, "Looking on your Wi-Fi…", "")); }
    else if l.found.is_empty() { v.push(row("note", 0, "Nothing found. The TV or speaker has to be on, and on the same Wi-Fi as your phone. With a VPN on, your phone often can't see it.", "")); }
    else { v.push(row("note", 0, "Not in the list? It has to be on, and on the same Wi-Fi as your phone.", "")); }
    // Room for two, so what's in the list doesn't move under your finger when another TV answers.
    let devices = v.iter().filter(|t| t.kind == "device").count() as i32 - 1;
    if !(l.over && devices == 0) { v.push(row("space", (2 - devices).max(0) * 62, "", "")); }
    v
}

pub fn pick(ui: &AppWindow, id: i32) {
    if id < 0 { return player::menu::shut(ui); }
    if id == 0 {
        player::menu::shut(ui);
        if on() { HERE.store(true, Relaxed); QUIET.store(true, Relaxed); cast::tell(Do::Stop); }
        return;
    }
    let (Some(e), Some(d)) = (crate::ENGINE.get().cloned(), LOOK.lock().found.get(id as usize - 1).cloned()) else { return };
    let now = cast::now().filter(|n| !n.over);
    if now.as_ref().is_some_and(|n| n.device_id == d.id) { return player::menu::shut(ui); }
    let ps = ui.global::<PlayerState>();
    // From one to another, from the player, or from the music.
    let wish = if let Some(n) = now {
        let label = |k: &str| n.subs.iter().find(|s| s.0 == k).map(|s| s.1.clone());
        Wish { item: n.item, from: Some(n.pos), subs: label(&n.sub_on).into_iter().collect(), sound: String::new(), only_sound: SOUND.load(Relaxed) }
    } else if let Some(item) = player::playing_id().filter(|_| ps.get_open()) {
        let (subs, sound) = player::languages();
        SOUND.store(false, Relaxed);
        Wish { item, from: Some(player::position()), subs, sound, only_sound: false }
    } else if let Some(item) = music::current_item() {
        SOUND.store(true, Relaxed);
        let ns = ui.global::<NowState>();
        Wish { item, from: Some(ns.get_position() as f64), subs: vec![], sound: String::new(), only_sound: true }
    } else { return player::menu::shut(ui) };
    let item = wish.item;
    HERE.store(false, Relaxed);
    QUIET.store(false, Relaxed);
    ENDED.store(false, Relaxed);
    SHOWN.store(item, Relaxed);
    let _in = crate::rt().enter();
    cast::start(&e.app, d, wish);
    if SOUND.load(Relaxed) { player::menu::shut(ui); music::to_tv(); } else { player::remote(ui, item); picture(ui, item); }
    watch(ui);
}

// ---------------------------------------------------------------- what the player asks

pub fn toggle() { if let Some(n) = cast::now() { cast::tell(if n.playing { Do::Pause } else { Do::Play }); } }
pub fn jump_to(t: f64) { cast::tell(Do::Seek(t.max(0.0))); }
pub fn jump_by(d: f64) { if let Some(n) = cast::now() { jump_to(n.pos + d); } }
pub fn volume() -> Option<f64> { cast::now().filter(|n| !n.over).and_then(|n| n.volume) }
pub fn set_volume(v: f64) {
    // (a finger moves faster than a TV answers: about eight times a second, and always where the finger ended)
    static NEXT: Mutex<(Option<f64>, bool)> = Mutex::new((None, false));
    let mut n = NEXT.lock();
    n.0 = Some(v);
    if std::mem::replace(&mut n.1, true) { return; }
    drop(n);
    crate::rt().spawn(async { loop {
        let v = { let mut n = NEXT.lock(); match n.0.take() { Some(v) => v, None => { n.1 = false; return; } } };
        cast::tell(Do::Volume(v));
        tokio::time::sleep(Duration::from_millis(120)).await;
    } });
}
pub fn stop() { QUIET.store(true, Relaxed); HERE.store(false, Relaxed); cast::tell(Do::Stop); }

/// A video was opened while a speaker plays: that has no screen, so the video plays here and the music stops there, like it always
/// does when you open a video.
pub fn makes_way() -> bool {
    if cast::now().is_none_or(|n| n.over || n.picture) { return false; }
    stop();
    true
}
/// It goes to the TV, with subtitles in your languages unless you switched them off there.
fn onto(n: &cast::Now, item: i64, from: Option<f64>) {
    let subs = if n.sub_on.is_empty() && !n.subs.is_empty() { vec![] } else { crate::ENGINE.get().map(|e| e.app.settings().sub_langs).unwrap_or_default().split(',').map(|l| l.trim().trim_end_matches(".*").to_string()).collect() };
    cast::tell(Do::Item(Wish { item, from, subs, sound: String::new(), only_sound: false }));
    ENDED.store(false, Relaxed);
    SHOWN.store(item, Relaxed);
}
/// The next one, while the player is closed here: only the bar at the bottom shows it.
pub fn send_quietly(ui: &AppWindow, item: i64) {
    let Some(n) = cast::now().filter(|n| !n.over) else { return };
    onto(&n, item, None);
    if ui.global::<PlayerState>().get_open() { player::remote(ui, item); }
    picture(ui, item);
}
/// Another video or episode was opened while a TV is playing: it goes there.
pub fn send(ui: &AppWindow, item: i64, from: Option<f64>) {
    let Some(n) = cast::now() else { return };
    let was_sound = SOUND.swap(false, Relaxed);
    if n.item != item || was_sound || n.ended || n.over { onto(&n, item, from); }
    player::remote(ui, item);
    picture(ui, item);
}
/// The same for a song.
pub fn song(item: i64, from: f64) {
    SOUND.store(true, Relaxed);
    ENDED.store(false, Relaxed);
    SHOWN.store(item, Relaxed);
    cast::tell(Do::Item(Wish { item, from: Some(from), subs: vec![], sound: String::new(), only_sound: true }));
}

/// A button on the lock screen, on headphones, or the volume keys.
pub fn press(ui: &AppWindow, what: &str) {
    match what {
        "play" => cast::tell(Do::Play),
        "pause" => cast::tell(Do::Pause),
        "stop" => stop(),
        "next" => if sound_on() { ui.global::<NowState>().invoke_next() } else { player::menu::go(ui, 1); },
        "previous" => if sound_on() { ui.global::<NowState>().invoke_previous() } else { player::menu::go(ui, -1); },
        _ => if let Some(d) = what.strip_prefix("skip:").and_then(|d| d.parse().ok()) { jump_by(d) }
            else if let Some(t) = what.strip_prefix("seek:").and_then(|t| t.parse::<f64>().ok()) { jump_to(t / 1000.0) }
            else if let Some(v) = what.strip_prefix("volume:").and_then(|t| t.parse::<f64>().ok()) { cast::tell(Do::Volume(v / 100.0)) },
    }
}

/// The languages, in the panel with subtitles and sound.
pub fn tracks(sound: bool) -> Vec<Track> {
    let n = cast::now().unwrap_or_default();
    let row = |kind: &str, id: i32, title: &str, on: bool| Track { id, kind: kind.into(), title: title.into(), selected: on, ..Default::default() };
    if sound { return n.sounds.iter().map(|(i, t)| row("tv-sound", *i as i32, t, *i == n.sound_on)).collect(); }
    let mut v = vec![row("tv-sub", 0, "Off", n.sub_on.is_empty())];
    v.extend(n.subs.iter().enumerate().map(|(i, s)| row("tv-sub", i as i32 + 1, &s.1, s.0 == n.sub_on)));
    v.push(row("note", 0, if n.subs.is_empty() { "None found for this one. Subtitles inside a movie only go along to a TV once it's downloaded." } else { "They start again from here when you change them." }, false));
    v
}
pub fn choose(kind: &str, id: i32) {
    let Some(n) = cast::now() else { return };
    if kind == "tv-sound" { cast::tell(Do::Sound(id as usize)); } else { cast::tell(Do::Subs(if id == 0 { String::new() } else { n.subs.get(id as usize - 1).map(|s| s.0.clone()).unwrap_or_default() })); }
}

// ---------------------------------------------------------------- four times a second

fn watch(ui: &AppWindow) {
    let t = slint::Timer::default();
    let w = ui.as_weak();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || if let Some(ui) = w.upgrade() { tick(&ui) });
    TIMER.with(|x| *x.borrow_mut() = Some(t));
}

fn tick(ui: &AppWindow) {
    let Some(n) = cast::now() else { TIMER.with(|x| x.borrow_mut().take()); return };
    let (ps, ns, cs) = (ui.global::<PlayerState>(), ui.global::<NowState>(), ui.global::<CastState>());
    let sound = SOUND.load(Relaxed);
    if n.over { return over(ui, n); }
    while let Some(p) = jvm::media_poll() { press(ui, &p); }
    cast::alone(sound || player::menu::last_one() || !player::menu::card());
    // The next episode started there by itself.
    if n.item != SHOWN.load(Relaxed) && !sound {
        SHOWN.store(n.item, Relaxed);
        ENDED.store(false, Relaxed);
        if ps.get_open() { player::remote(ui, n.item); }
        picture(ui, n.item);
    }
    let on_it = format!("On {}", n.device);
    cs.set_on(true);
    cs.set_sound(sound);
    cs.set_device(n.device.as_str().into());
    cs.set_title(n.title.as_str().into());
    cs.set_stage(n.stage.as_str().into());
    cs.set_playing(n.playing);
    cs.set_pct(if n.dur > 0.0 { (n.pos / n.dur) as f32 } else { 0.0 });
    let busy = !n.stage.is_empty();
    if sound {
        ns.set_loading(busy);
        ns.set_playing(n.playing || busy);
        ns.set_position(n.pos as f32);
        if n.dur > 0.0 { ns.set_duration(n.dur as f32); }
    } else {
        if ps.get_open() {
            ps.set_cast_name(n.device.as_str().into());
            if !n.title.is_empty() { ps.set_title(n.title.as_str().into()); ps.set_subtitle(n.sub.as_str().into()); }
            ps.set_loading(busy);
            ps.set_loading_text(n.stage.as_str().into());
            ps.set_paused(!n.playing);
            ps.set_ended(n.ended);
            if ps.get_seek_preview() < 0.0 { ps.set_position(n.pos as f32); }
            ps.set_duration(n.dur as f32);
            ps.set_buffered(0.0);
            if !ps.get_locked() { ps.set_controls(true); }
            player::around_the_edges(ui, 1.0, n.pos, n.dur);
            player::menu::tick(ui);
        }
        player::menu::nap_there(ui);
        // The card in the notifications and on the lock screen, with the buttons.
        static SAID: Mutex<(i64, bool, i64)> = Mutex::new((0, false, 0));
        let new = (n.item, n.playing, n.pos as i64 / 5);
        if !n.title.is_empty() && std::mem::replace(&mut *SAID.lock(), new) != new {
            let hide = crate::space::inside();
            let art = if hide { String::new() } else { ART.lock().1.clone() };
            jvm::media_update(if hide { "Lumen" } else { &n.title }, &on_it, "", &art, n.playing, (n.pos * 1000.0) as i64, (n.dur * 1000.0) as i64, true, 1.0, -1);
        }
    }
    // (the phone's volume keys)
    static LOUD: AtomicI64 = AtomicI64::new(-1);
    let v = (n.volume.unwrap_or(0.5) * 100.0).round() as i64;
    if LOUD.swap(v, Relaxed) != v || !TOLD.swap(true, Relaxed) { jvm::media_tv(Some(v as f64 / 100.0)); }
    if n.ended && !ENDED.swap(true, Relaxed) {
        if sound { music::song_ended(ui); }
        else if player::menu::goes_on(crate::youtube::active()) && (crate::youtube::active() && if ps.get_open() { crate::youtube::play_next(ui, false) } else { crate::youtube::next_on_tv(ui) } || player::menu::go(ui, 1)) { }
    }
}
static TOLD: AtomicBool = AtomicBool::new(false);

fn over(ui: &AppWindow, n: cast::Now) {
    TIMER.with(|x| x.borrow_mut().take());
    cast::forget();
    TOLD.store(false, Relaxed);
    let (here, quiet, sound) = (HERE.swap(false, Relaxed), QUIET.swap(false, Relaxed), SOUND.load(Relaxed));
    let (ps, cs) = (ui.global::<PlayerState>(), ui.global::<CastState>());
    cs.set_on(false);
    cs.set_device("".into());
    ps.set_cast_name("".into());
    ps.set_has_art(false);
    jvm::media_tv(None);
    if let Some(e) = &n.error { crate::toast(ui.as_weak(), e.clone()); } else if !quiet { crate::toast(ui.as_weak(), format!("Stopped on {}", n.device)); }
    if sound { music::from_tv(ui, n.pos, here); return; }
    jvm::media_stop();
    // The player that was its remote control has the video itself again: going on when you asked for that, else waiting at the same place.
    // (a YouTube video whose page is closed gets that back too)
    let page = here && !ps.get_open() && crate::youtube::page_on_tv(ui, n.item);
    if ps.get_open() || here { player::back_from_tv(ui, n.item, n.pos, here); if page { ps.set_as_page(true); } } else { crate::youtube::closed(); }
}

/// The cover behind the buttons, and for the card in the notifications (item, file).
static ART: Mutex<(i64, String)> = Mutex::new((0, String::new()));
fn picture(ui: &AppWindow, item: i64) {
    let Some(e) = crate::ENGINE.get().cloned() else { return };
    ui.global::<PlayerState>().set_has_art(false);
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let Some(it) = e.app.db.item(item) else { return };
        let mut path = it.thumb.clone();
        if let Some(s) = it.source_id.filter(|_| it.section != "yt").and_then(|s| e.app.db.source(s)).filter(|s| !s.thumb.is_empty()) { path = s.thumb; }
        if path.is_empty() { path = format!("/api/cover/i/{item}"); }
        let Ok(b) = crate::images::bytes(&e, &path, 1080).await else { return };
        let file = e.app.data.join("tmp").join(format!("on-tv-{item}.jpg"));
        let (f, bb) = (file.clone(), b.clone());
        let ok = tokio::task::spawn_blocking(move || crate::images::decode(&bb).and_then(|(i, _one)| { let _ = std::fs::create_dir_all(f.parent()?); i.thumbnail(512, 512).to_rgb8().save(&f).ok() }).is_some()).await.unwrap_or(false);
        let old = std::mem::replace(&mut *ART.lock(), (item, if ok { file.to_string_lossy().into() } else { String::new() }));
        if old.0 != item && !old.1.is_empty() { let _ = std::fs::remove_file(old.1); }
        let img = crate::images::load(&e, &path, 1080, 1080, crate::images::Slot::Shaped).await;
        let _ = w.upgrade_in_event_loop(move |ui| if let Some(i) = img.filter(|_| SHOWN.load(Relaxed) == item) { let ps = ui.global::<PlayerState>(); ps.set_art(i.to_image()); ps.set_has_art(true); });
    });
}

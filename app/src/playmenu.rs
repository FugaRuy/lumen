//! What's in the player's panels (app/ui/playpanel.slint) and what a tap in them does; and what comes before and after
//! this video. A part of player.rs: it uses everything in there.
use crate::model;
use super::*;
use crate::PanelState;
use serde_json::Value;
use slint::{Image, SharedString};

thread_local! {
    /// The panels you came through, the open one last.
    static PATH: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Pictures of episodes, for as long as the video is open.
    static PICTURES: RefCell<std::collections::HashMap<String, Option<Image>>> = RefCell::new(Default::default());
}

// ---------------------------------------------------------------- opening and closing

/// Opens a panel ("" = closes). From inside another one, that one is where Back goes.
pub fn open_panel(ui: &AppWindow, kind: &str) {
    if kind.is_empty() { return shut(ui); }
    let ps = ui.global::<PlayerState>();
    PATH.with_borrow_mut(|p| { if ps.get_sheet().is_empty() { p.clear(); } if p.last().is_none_or(|k| k != kind) { p.push(kind.into()); } });
    if kind == "cast" { crate::cast::look(ui); }
    // (on a TV there's only the sleep timer left of it)
    if kind == "more" && crate::cast::video_on() { PATH.with_borrow_mut(|p| { p.pop(); p.push("sleep".into()); }); }
    show(ui);
}
pub fn shut(ui: &AppWindow) {
    let was = PATH.with_borrow_mut(|p| std::mem::take(p));
    if was.last().is_some_and(|k| k == "cast") { crate::cast::stop_looking(); }
    ui.global::<PlayerState>().set_sheet("".into());
    layout(ui);
}
/// One back, or closed. false = there was none.
pub fn back(ui: &AppWindow) -> bool {
    if ui.global::<PlayerState>().get_sheet().is_empty() { return false; }
    let more = PATH.with_borrow_mut(|p| { p.pop(); !p.is_empty() });
    if more { show(ui); } else { shut(ui); }
    true
}
/// Fills the open panel (again).
pub fn show(ui: &AppWindow) {
    let Some(kind) = PATH.with_borrow(|p| p.last().cloned()) else { return };
    let (ps, s) = (ui.global::<PlayerState>(), ui.global::<PanelState>());
    let there = crate::cast::video_on();
    let (title, rows) = match kind.as_str() {
        "cast" => ("Play on", crate::cast::rows(ui)),
        "sub" | "audio" if there => (if kind == "sub" { "Subtitles" } else { "Sound" }, crate::cast::tracks(kind == "audio")),
        _ => { let Some(m) = mpv() else { return }; rows(ui, &m, &kind) }
    };
    let tabs: &[&str] = if matches!(kind.as_str(), "sub" | "audio") { &["Subtitles", "Sound"] } else { &[] };
    s.set_title(title.into());
    s.set_nested(PATH.with_borrow(|p| p.len() > 1));
    s.set_tabs(list(tabs));
    s.set_tab((kind == "audio") as i32);
    // (the same rows in place, so a list stays where you scrolled it)
    let old = s.get_rows();
    if ps.get_sheet() != kind.as_str() {
        // The one you're in, with two before it.
        let at = rows.iter().position(|t| t.selected && matches!(t.kind.as_str(), "episode" | "chapter"));
        s.set_start(at.map_or(0.0, |at| rows[..at.saturating_sub(2)].iter().map(high).sum()));
        s.set_put(s.get_put() + 1);
    }
    // (also when some come in or go: a new list would lose the tap that's under your finger)
    if ps.get_sheet() != kind.as_str() { s.set_rows(model(rows)); }
    else if let Some(m) = crate::downloads::update_rows(old, rows) { s.set_rows(m); }
    ps.set_sheet(kind.into());
    layout(ui);
}
/// From the player's timer: what counts down or comes in shows it.
pub fn tick(ui: &AppWindow) {
    let live = PATH.with_borrow(|p| p.last().is_some_and(|k| matches!(k.as_str(), "more" | "sleep" | "info" | "cast" | "sub" | "episodes" | "subfind")));
    if live && !ui.global::<PlayerState>().get_sheet().is_empty() { show(ui); }
}

fn list(l: &[&str]) -> ModelRc<SharedString> { model(l.iter().map(|x| SharedString::from(*x)).collect::<Vec<_>>()) }

// ---------------------------------------------------------------- the rows

fn row(kind: &str, id: i32, title: &str, detail: &str) -> Track { Track { id, kind: kind.into(), title: title.into(), detail: detail.into(), ..Default::default() } }
fn tile(id: i32, icon: Image, title: &str, detail: &str, on: bool) -> Track { Track { icon, selected: on, ..row("tile", id, title, detail) } }
fn chips(id: i32, title: &str, options: &[&str], chosen: usize, cols: i32) -> Track { Track { options: list(options), chosen: chosen as i32, cols, ..row("chips", id, title, "") } }

const SPEEDY: [&str; 8] = ["0.5×", "0.75×", "1×", "1.25×", "1.5×", "1.75×", "2×", "3×"];
const NAPS: [(&str, u64); 6] = [("Off", 0), ("15 min", 15), ("30 min", 30), ("45 min", 45), ("60 min", 60), ("90 min", 90)];
/// How loud, and what mpv calls that (it counts in thirds of the power).
const LOUD: [(&str, f64); 6] = [("100 %", 100.0), ("125 %", 107.7), ("150 %", 114.5), ("200 %", 126.0), ("250 %", 135.7), ("300 %", 144.2)];
const INKS: [(&str, &str); 4] = [("White", "#F5F5F5"), ("Yellow", "#FFE066"), ("Soft grey", "#C9C9C9"), ("Blue", "#9FD8FF")];
const BEHIND: [&str; 3] = ["Outline", "Shadow", "Dark box"];
const PLACES: [(&str, u8); 4] = [("Bottom", 0), ("A bit higher", 6), ("Higher", 14), ("Under the picture", 0)];

fn loud_now() -> usize { LOUDER.load(Relaxed) as usize % LOUD.len() }
fn look(key: &str) -> usize { crate::settings::local()[key].as_u64().unwrap_or(0) as usize }
fn save(key: &str, v: Value) { crate::settings::keep(key, v); }
/// How much higher than the bottom you want them.
pub fn raised() -> u8 { PLACES[look("sub_place").min(3)].1 }
/// In the black under the picture, with the phone upright.
pub fn under() -> bool { look("sub_place") == 3 }
static LOUDER: AtomicU8 = AtomicU8::new(0);
/// Brighter, more contrast, more colour: until Lumen closes.
static PICTURE: Mutex<[i32; 3]> = Mutex::new([0; 3]);
static REPEAT: AtomicBool = AtomicBool::new(false);

/// YouTube on one side, movies and shows on the other: how loud and the picture (brighter, more colour) are kept for each apart.
pub fn other_side(yt: bool) {
    static KEPT: Mutex<[(u8, [i32; 3]); 2]> = Mutex::new([(0, [0; 3]); 2]);
    let mut k = KEPT.lock();
    k[!yt as usize] = (LOUDER.load(Relaxed), *PICTURE.lock());
    let (loud, picture) = k[yt as usize];
    LOUDER.store(loud, Relaxed);
    *PICTURE.lock() = picture;
    REPEAT.store(false, Relaxed);
}

/// What you settled in here, for a player that just started or another video.
pub fn settle(m: &Mpv) {
    let _ = m.set("sub-color", INKS[look("sub_ink").min(3)].1);
    let (style, back, shadow) = match look("sub_behind") { 1 => ("outline-and-shadow", "#A0000000", "3"), 2 => ("background-box", "#B0000000", "0"), _ => ("outline-and-shadow", "#00000000", "0") };
    let _ = m.set("sub-border-style", style); // (an older mpv makes a box by itself when there's something behind)
    let _ = m.set("sub-back-color", back);
    let _ = m.set("sub-shadow-offset", shadow);
    let _ = m.set("volume-max", "200");
    let _ = m.set("volume", &LOUD[loud_now()].1.to_string());
    for (k, v) in ["brightness", "contrast", "saturation"].iter().zip(*PICTURE.lock()) { let _ = m.set(k, &v.to_string()); }
    let _ = m.set("loop-file", "no");
    REPEAT.store(false, Relaxed);
}

fn rows(ui: &AppWindow, m: &Mpv, kind: &str) -> (&'static str, Vec<Track>) {
    let ic = ui.global::<crate::Icons>();
    let speed = m.get_f64("speed").unwrap_or(1.0);
    match kind {
        "more" => {
            let p = *PICTURE.lock();
            let nap = nap_left();
            let page = ui.global::<PlayerState>().get_page();
            let mut v = vec![
                tile(1, ic.get_bedtime(), "Sleep timer", &match nap { Some(t) => t, None => "Off".into() }, NAP.lock().is_some() || LAST_ONE.load(Relaxed)),
                tile(4, ic.get_repeat(), "Repeat", if REPEAT.load(Relaxed) { "This one" } else { "Off" }, REPEAT.load(Relaxed)),
                tile(2, ic.get_photo_camera(), "Screenshot", "To Downloads", false),
                tile(3, ic.get_content_cut(), "Make a clip", "Video, GIF, sound", false),
                tile(5, ic.get_contrast(), "Picture", if p == [0; 3] { "As it came" } else { "Changed" }, p != [0; 3]),
                tile(7, ic.get_volume_up(), "Louder", LOUD[loud_now()].0, loud_now() > 0),
                tile(6, ic.get_graphic_eq(), "Night sound", if night_sound() { "On" } else { "Off" }, night_sound()),
                tile(8, ic.get_text_fields(), "Subtitle look", &format!("{:.0} %", m.get_f64("sub-scale").unwrap_or(1.0) * 100.0), false),
                tile(9, ic.get_info(), "Video info", "How it's doing", false),
            ];
            // (the small player has no buttons of its own for these)
            if page {
                v.insert(0, tile(10, ic.get_speed(), "Speed", &format!("{}×", short(speed)), (speed - 1.0).abs() > 0.01));
                v.insert(1, tile(11, ic.get_toc(), "Chapters", if ui.global::<PlayerState>().get_has_chapters() { "On the bar too" } else { "None here" }, false));
                v.insert(2, tile(12, ic.get_pip(), "Small window", "Over other apps", false));
            }
            ("Player", v)
        }
        "sleep" => {
            let on = NAP.lock().map(|n| n.1);
            let at = if LAST_ONE.load(Relaxed) { 99 } else { NAPS.iter().position(|n| n.1 == on.unwrap_or(0)).unwrap_or(99) };
            let mut v = vec![chips(20, "", &NAPS.map(|n| n.0), at, 3), chips(21, "", &["When this one ends"], if LAST_ONE.load(Relaxed) { 0 } else { 99 }, 1)];
            if on.is_some() { v.push(chips(22, "", &["10 minutes more"], 99, 1)); }
            v.push(row("note", 0, &match nap_left() { Some(t) if NAP.lock().is_some() => format!("{t}. The sound fades out, the video pauses and the screen can go off."), Some(_) => "It pauses at the end and doesn't go on to the next one.".into(), None => "The sound fades out, the video pauses and the screen can go off.".into() }, ""));
            ("Sleep timer", v)
        }
        "speed" => ("Speed", vec![
            chips(23, "", &SPEEDY, SPEEDS.iter().position(|s| (s - speed).abs() < 0.001).unwrap_or(99), 4),
            row("step", 24, "A little faster or slower", &format!("{}×", short(speed))),
            row("note", 0, "Holding your finger on the video plays it at double speed for as long as you hold.", ""),
        ]),
        "picture" => {
            let p = *PICTURE.lock();
            let say = |n: i32| if n == 0 { "As it came".to_string() } else { format!("{}{n}", if n > 0 { "+" } else { "−" }).replace("−-", "−") };
            let mut v = vec![row("step", 30, "Brightness", &say(p[0])), row("step", 31, "Contrast", &say(p[1])), row("step", 32, "Colour", &say(p[2]))];
            v.push(chips(33, "", &["As it came"], if p == [0; 3] { 0 } else { 99 }, 1)); // (always there: the rows moved up under your finger when it came)
            v.push(row("note", 0, "For dark scenes, a little more brightness helps. It stays for everything you watch until Lumen closes.", ""));
            ("Picture", v)
        }
        "louder" => ("Louder", vec![
            chips(25, "", &LOUD.map(|l| l.0), loud_now(), 3),
            row("note", 0, "For videos that are too quiet with your phone at its loudest. Loud parts can crackle above 150 %. It stays until Lumen closes.", ""),
        ]),
        "look" => ("Subtitle look", vec![
            row("step", 0, "Size", &format!("{:.0} %", m.get_f64("sub-scale").unwrap_or(1.0) * 100.0)),
            chips(26, "Colour", &INKS.map(|i| i.0), look("sub_ink"), 2),
            chips(27, "Behind the letters", &BEHIND, look("sub_behind"), 3),
            chips(28, "Where", &PLACES.map(|p| p.0), look("sub_place"), 2),
            row("note", 0, "Subtitles with a look of their own, as many anime have, keep it.", ""),
        ]),
        "episodes" => (if WHOLE.lock().show { "Episodes" } else { "In this list" }, episode_rows(ui)),
        "chapters" => {
            let pos = m.get_f64("time-pos").unwrap_or(0.0);
            let l = NOW.lock().as_ref().map(|n| n.chapters.clone()).unwrap_or_default();
            let now = l.iter().rposition(|c| c.0 <= pos + 0.05);
            ("Chapters", l.iter().enumerate().map(|(i, c)| Track { selected: now == Some(i), ..row("chapter", i as i32, &if c.1.is_empty() { format!("Chapter {}", i + 1) } else { c.1.clone() }, &if c.0 < 1.0 { "0:00".into() } else { crate::fmt_duration(c.0) }) }).collect())
        }
        "quality" => ("Quality", qualities()),
        k if k == "subfind" || k.starts_with("sublang:") => (if k == "subfind" { "Find subtitles" } else { "Subtitles" }, subs::page(k.strip_prefix("sublang:").unwrap_or("")).into_iter().map(|r| match r {
            subs::Row::Own => Track { icon: ic.get_folder_open(), ..row("open", 15, "A file on your phone", "srt, ass, vtt, or a zip with one in it") },
            subs::Row::Get(i, t, d, on) => Track { selected: on, ..row("webget", i as i32, &t, &d) },
            subs::Row::Lang(l, n) => Track { icon: ic.get_subtitles_fill(), ..row("open", 16, &l, &format!("{n} found")) },
            subs::Row::Note(t) => row("note", 0, &t, ""),
        }).collect()),
        "info" => ("Video info", info(m)),
        "sub" => {
            let mut v = tracks(m, "sub");
            for t in v.iter_mut().filter(|t| t.kind == "ears") { t.icon = ic.get_closed_caption(); }
            // (YouTube's videos have their own)
            if NOW.lock().as_ref().is_some_and(|n| !n.youtube && !n.sound) { v.push(Track { icon: ic.get_search(), ..row("open", 14, "Find more", "On the internet, or a file on your phone") }); }
            v.push(Track { icon: ic.get_text_fields(), ..row("open", 8, "How they look", "Size, colour and place") });
            v.push(Track { icon: ic.get_timer(), ..row("open", 13, "Too early or too late?", "Put them right with two taps") });
            ("Subtitles", v)
        }
        _ => {
            let late = m.get_f64("audio-delay").unwrap_or(0.0);
            let mut v = tracks(m, "audio");
            v.push(Track { selected: night_sound(), ..row("switch", 6, "Night sound", "Voices louder, bangs softer") });
            v.push(row("step", 4, "Lips don't match?", &if late.abs() < 0.05 { "Sound and picture together".to_string() } else { format!("Sound {:.1} s {}", late.abs(), if late < 0.0 { "earlier" } else { "later" }) }));
            v.push(Track { icon: ic.get_volume_up(), ..row("open", 7, "Louder than your phone goes", LOUD[loud_now()].0) });
            ("Sound", v)
        }
    }
}
fn short(s: f64) -> String { let t = format!("{s:.2}"); t.trim_end_matches('0').trim_end_matches('.').to_string() }

fn qualities() -> Vec<Track> {
    let Some(n) = NOW.lock().clone() else { return vec![] };
    let picked = PICKED.load(Relaxed);
    let one = |id: u64, title: String, detail: String, selected: bool| Track { selected, ..row("quality", id as i32, &title, &detail) };
    let mut v = vec![one(0, "Automatic".into(), format!("Fits your connection and phone{}", if picked == 0 { format!(" · now {}p", n.size) } else { String::new() }), picked == 0)];
    // Data for an hour, so you can choose with a data limit in mind (with the sound, about 58 MB).
    v.extend(n.sizes.iter().map(|s| one(s.0, format!("{}p{}", s.0, if s.1 > 30 { s.1.to_string() } else { String::new() }), if s.2 > 0 { let mb = s.2 as f64 * 3600.0 / 8e6 + 58.0; if mb >= 1000.0 { format!("about {:.1} GB an hour", mb / 1000.0) } else { format!("about {:.0} MB an hour", mb) } } else { String::new() }, picked == s.0)));
    v
}

/// The sound or the subtitles there are.
fn tracks(m: &Mpv, want: &str) -> Vec<Track> {
    let list: Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut out: Vec<Track> = Vec::new();
    if want == "sub" {
        let none = !list.as_array().into_iter().flatten().any(|t| t["type"] == "sub" && t["selected"] == true);
        out.push(Track { selected: none, ..row("sub", 0, "Off", "") });
    }
    // YouTube's: gotten when you choose one.
    let (caps, cap) = NOW.lock().as_ref().map(|n| (n.caps.clone(), n.cap.clone())).unwrap_or_default();
    if want == "sub" && !caps.is_empty() {
        if !cap.is_empty() { if let Some(o) = out.first_mut() { o.selected = false; } }
        out.extend(caps.iter().enumerate().map(|(i, c)| Track { selected: cap == c.0, ..row("caption", i as i32, &cap_title(c), &cap_detail(c)) }));
        if !caps.iter().any(|c| c.1.starts_with("en")) { out.extend(crate::ears::row(&list)); }
        return out;
    }
    for t in list.as_array().into_iter().flatten().filter(|t| t["type"] == want) {
        let (id, on) = (t["id"].as_i64().unwrap_or(0) as i32, t["selected"] == true);
        // (a file without a name of its own gets its file name from mpv: that says nothing)
        let file = t["external-filename"].as_str().unwrap_or("");
        let title = t["title"].as_str().filter(|x| file.is_empty() || !file.ends_with(*x)).unwrap_or("");
        if title == crate::ears::NAME { out.push(Track { selected: on, ..row(want, id, "English", "Written by your phone, so not perfect") }); continue; }
        let l = lang_name(t["lang"].as_str().unwrap_or(""));
        let name = if title.is_empty() { if l.is_empty() { format!("Track {}", t["id"]) } else { l } } else if !l.is_empty() && !title.to_lowercase().contains(&l.to_lowercase()) { format!("{l}, {title}") } else { title.to_string() };
        let mut detail: Vec<String> = Vec::new();
        if let Some(ch) = t["demux-channel-count"].as_i64() { detail.push(match ch { 1 => "mono".into(), 2 => "stereo".into(), 6 => "5.1".into(), 8 => "7.1".into(), n => format!("{n} channels") }); }
        if let Some(c) = t["codec"].as_str() { detail.push(match c {
            "subrip" | "mov_text" | "webvtt" | "text" => "text".into(), "ass" | "ssa" => "styled".into(), "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub" => "pictures".into(),
            "ac3" => "Dolby Digital".into(), "eac3" => "Dolby Digital Plus".into(), "truehd" => "Dolby TrueHD".into(), "opus" => "Opus".into(), "vorbis" => "Vorbis".into(), c if c.starts_with("pcm") => "PCM".into(),
            c => c.to_uppercase()
        }); }
        if t["external"] == true { detail.push(if want != "sub" { "separate file" } else if file.contains("/subs/kept-") { "gotten for this video" } else { "next to the video" }.into()); }
        if t["forced"] == true { detail.push("only foreign lines".into()); }
        let mut detail = detail.join(" · ");
        if let Some(c) = detail.get(..1) { detail = c.to_uppercase() + &detail[1..]; }
        out.push(Track { selected: on, ..row(want, id, &name, &detail) });
    }
    if want == "sub" { out.extend(crate::ears::row(&list)); }
    out
}

// ---------------------------------------------------------------- what a tap does

pub fn wire(ui: &AppWindow) {
    let s = ui.global::<PanelState>();
    let on = |f: fn(&AppWindow)| { let w = ui.as_weak(); move || if let Some(ui) = w.upgrade() { f(&ui); activity(&ui); } };
    s.on_close(on(shut));
    s.on_back(on(|ui| { back(ui); }));
    let w = ui.as_weak();
    s.on_to_tab(move |i| if let Some(ui) = w.upgrade() { PATH.with_borrow_mut(|p| { p.pop(); p.push(if i == 1 { "audio" } else { "sub" }.into()); }); show(&ui); activity(&ui); });
    let w = ui.as_weak();
    s.on_pick(move |t| {
        let Some(ui) = w.upgrade() else { return };
        if t.kind == "device" { crate::cast::pick(&ui, t.id); return; } // (from the music there's no video player yet)
        if let Some(m) = mpv() { pick(&ui, &m, t); activity(&ui); }
    });
    let w = ui.as_weak();
    s.on_step(move |t, more| if let (Some(ui), Some(m)) = (w.upgrade(), mpv()) { step(&ui, &m, t.id, more); show(&ui); activity(&ui); });
    let w = ui.as_weak();
    s.on_choose(move |t, i| if let (Some(ui), Some(m)) = (w.upgrade(), mpv()) { choose(&ui, &m, t.id, i as usize); show(&ui); activity(&ui); });
    let ps = ui.global::<PlayerState>();
    let w = ui.as_weak();
    ps.on_prev(move || if let Some(ui) = w.upgrade() { go(&ui, -1); });
    let w = ui.as_weak();
    ps.on_stay(move || if let Some(ui) = w.upgrade() { STAY.store(true, Relaxed); ui.global::<PlayerState>().set_show_next_card(false); });
}

fn pick(ui: &AppWindow, m: &Mpv, t: Track) {
    let ps = ui.global::<PlayerState>();
    match t.kind.as_str() {
        "audio" => { let _ = m.set("aid", &t.id.to_string()); CHOSEN.lock().audio = track_lang(m, "audio", t.id); shut(ui); }
        "chapter" => {
            let Some(at) = NOW.lock().as_ref().and_then(|n| n.chapters.get(t.id as usize).map(|c| c.0)) else { return };
            jumped();
            jump_to(at);
            shut(ui);
        }
        "ears" => { shut(ui); crate::ears::tap(ui); }
        "caption" => {
            let Some(c) = NOW.lock().as_ref().and_then(|n| n.caps.get(t.id as usize).cloned()) else { return };
            let _ = m.set("sid", "no");
            remember_caption(&c.1);
            caption(ui.as_weak(), c.0, false);
            shut(ui);
        }
        "sub" if NOW.lock().as_mut().is_some_and(|n| { n.cap.clear(); !n.caps.is_empty() }) => { let _ = m.set("sid", "no"); remember_caption(""); shut(ui); }
        "sub" => {
            let _ = m.set("sid", &if t.id == 0 { "no".into() } else { t.id.to_string() });
            CHOSEN.lock().sub = track_lang(m, "sub", t.id);
            save("subs_off", (t.id == 0).into());
            subs::remember(Some(&track_file(m, t.id)));
            shut(ui);
        }
        "quality" => {
            PICKED.store(t.id as u64, Relaxed);
            *LIMIT.lock() = None;
            shut(ui);
            let now = NOW.lock().as_ref().map(|n| (n.id, n.size));
            if let Some((id, size)) = now { if t.id as u64 != size { open_as(ui.as_weak(), id, Some(m.get_f64("time-pos").unwrap_or(0.0)), &if t.id == 0 { "Automatic…".to_string() } else { format!("{}p…", t.id) }); } }
        }
        "episode" => { shut(ui); play_nth(ui, t.id as usize); }
        "webget" => subs::take(ui, t.id as usize),
        "tv-sub" | "tv-sound" => { shut(ui); crate::cast::choose(&t.kind, t.id); }
        "tile" | "open" | "switch" => match t.id {
            1 => open_panel(ui, "sleep"),
            2 => { shut(ui); ps.set_controls(false); crate::video::SHOOT.store(true, Relaxed); ui.window().request_redraw(); }
            3 => { shut(ui); crate::clip::open(ui); }
            4 => { let on = !REPEAT.load(Relaxed); REPEAT.store(on, Relaxed); let _ = m.set("loop-file", if on { "inf" } else { "no" }); if on && ps.get_ended() { super::toggle(ui, m); } show(ui); } // (over already: once more, then)
            5 => open_panel(ui, "picture"),
            6 => {
                let on = !night_sound();
                save("night_sound", on.into());
                if !set_night(m, on) { crate::toast(ui.as_weak(), "This phone's player can't do night sound".into()); }
                show(ui);
            }
            7 => open_panel(ui, "louder"),
            8 => open_panel(ui, "look"),
            9 => open_panel(ui, "info"),
            10 => open_panel(ui, "speed"),
            11 => if ps.get_has_chapters() { open_panel(ui, "chapters") },
            12 => { shut(ui); ps.invoke_pip(); }
            14 => { subs::find(ui); open_panel(ui, "subfind"); }
            15 => { shut(ui); crate::jvm::pick_files("subtitle", false); }
            16 => open_panel(ui, &format!("sublang:{}", t.title)),
            17 | 18 => {
                let s = ui.global::<PanelState>();
                let was = s.get_rows().row_count();
                { let mut n = SPAN.lock(); if t.id == 17 { n.0 += MORE; } else { n.1 += MORE; } }
                show(ui);
                // (what you were looking at stays there: the new ones came in above it)
                if t.id == 17 { let rows = s.get_rows(); let new = rows.row_count() - was.min(rows.row_count()); s.set_start((0..new.saturating_sub(4)).filter_map(|i| rows.row_data(i)).map(|r| high(&r)).sum()); s.set_put(s.get_put() + 1); }
            }
            13 => {
                shut(ui);
                HEARD.with(|h| h.set(None));
                ps.set_sync_heard(false);
                show_sync(&ps, m);
                ps.set_controls(false);
                ps.set_sync(true);
            }
            _ => {}
        },
        _ => {}
    }
}

fn step(ui: &AppWindow, m: &Mpv, id: i32, more: bool) {
    let by = |n: f64| if more { n } else { -n };
    match id {
        0 => {
            // (stays for everything you watch)
            let size = ((m.get_f64("sub-scale").unwrap_or(1.0) + by(0.1)) * 10.0).round().clamp(4.0, 30.0) / 10.0;
            let _ = m.set("sub-scale", &size.to_string());
            save("sub_scale", size.into());
        }
        4 => { let _ = m.command(&["add", "audio-delay", &by(0.1).to_string()]); }
        24 => set_speed(ui, m, ((m.get_f64("speed").unwrap_or(1.0) + by(0.05)) * 20.0).round() / 20.0),
        30..=32 => { let mut p = PICTURE.lock(); let i = id as usize - 30; p[i] = (p[i] + by(5.0) as i32).clamp(-50, 50); let _ = m.set(["brightness", "contrast", "saturation"][i], &p[i].to_string()); }
        _ => {}
    }
}

fn choose(ui: &AppWindow, m: &Mpv, id: i32, i: usize) {
    match id {
        20 => { LAST_ONE.store(false, Relaxed); *NAP.lock() = NAPS.get(i).filter(|n| n.1 > 0).map(|n| (Instant::now() + Duration::from_secs(n.1 * 60), n.1)); }
        21 => { *NAP.lock() = None; LAST_ONE.fetch_xor(true, Relaxed); }
        22 => if let Some(n) = NAP.lock().as_mut() { n.0 += Duration::from_secs(600); n.1 = 1; },
        23 => if let Some(s) = SPEEDS.get(i) { set_speed(ui, m, *s); },
        25 => { LOUDER.store(i as u8, Relaxed); let _ = m.set("volume", &LOUD[loud_now()].1.to_string()); }
        26 => { save("sub_ink", i.into()); settle_look(m); }
        27 => { save("sub_behind", i.into()); settle_look(m); }
        28 => save("sub_place", i.into()),
        33 => { *PICTURE.lock() = [0; 3]; for k in ["brightness", "contrast", "saturation"] { let _ = m.set(k, "0"); } }
        _ => {}
    }
}
fn settle_look(m: &Mpv) { let on = REPEAT.load(Relaxed); settle(m); if on { let _ = m.set("loop-file", "inf"); REPEAT.store(true, Relaxed); } }
fn set_speed(ui: &AppWindow, m: &Mpv, s: f64) {
    let s = s.clamp(0.25, 4.0);
    let _ = m.set("speed", &format!("{s:.2}"));
    ui.global::<PlayerState>().set_speed_label(format!("{}×", short(s)).into());
}

// ---------------------------------------------------------------- the sleep timer

/// When it stops, and which choice that was. Goes on through the next episodes.
static NAP: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
/// "When this one ends".
static LAST_ONE: AtomicBool = AtomicBool::new(false);
/// "Up next" was closed: this one is the last.
static STAY: AtomicBool = AtomicBool::new(false);

fn nap_left() -> Option<String> {
    if LAST_ONE.load(Relaxed) { return Some("When this ends".into()); }
    NAP.lock().map(|n| { let s = n.0.saturating_duration_since(Instant::now()).as_secs(); if s >= 60 { format!("{} min left", s.div_ceil(60)) } else { format!("{s} s left") } })
}
/// Every quarter of a second: the last twenty seconds get softer, then it pauses.
pub fn nap(ui: &AppWindow, m: &Mpv) {
    const FADE: f64 = 20.0;
    let Some((at, _)) = *NAP.lock() else { return };
    let left = at.saturating_duration_since(Instant::now()).as_secs_f64();
    if left > FADE { return; }
    let full = LOUD[loud_now()].1;
    if left > 0.0 { let _ = m.set("volume", &format!("{:.1}", full * (left / FADE).max(0.05).cbrt())); return; }
    *NAP.lock() = None;
    let _ = m.set("pause", "yes");
    let _ = m.set("volume", &full.to_string());
    ui.global::<PlayerState>().set_controls(true);
    flash(ui, "Good night", "sleep");
}
/// The same for a TV: it only pauses.
pub fn nap_there(ui: &AppWindow) {
    if !NAP.lock().is_some_and(|n| Instant::now() >= n.0) { return; }
    *NAP.lock() = None;
    lumen::cast::tell(lumen::cast::Do::Pause);
    flash(ui, "Good night", "sleep");
}
pub fn last_one() -> bool { LAST_ONE.load(Relaxed) }
/// The end of a video: does the next one start by itself? (asked once)
pub fn goes_on(youtube: bool) -> bool {
    let (stay, last) = (STAY.swap(false, Relaxed), LAST_ONE.swap(false, Relaxed));
    !stay && !last && if youtube { crate::settings::yt_autoplay() } else { crate::settings::engine_flag("autoplay_next") }
}
/// The card for the next one may show.
pub fn card() -> bool { !STAY.load(Relaxed) && !LAST_ONE.load(Relaxed) && !REPEAT.load(Relaxed) && crate::settings::engine_flag("autoplay_next") }

// ---------------------------------------------------------------- before and after this one

#[derive(Clone, PartialEq)]
enum What { Item(i64), Show { typ: String, id: String } }
#[derive(Clone)]
struct Episode { what: What, number: i64, season: i64, title: String, detail: String, pct: f32, picture: String }
/// Everything this video belongs to: a season of a show, or a list. `at`: this one.
#[derive(Clone, Default)]
struct Whole { show: bool, name: String, list: Vec<Episode>, at: usize }
static WHOLE: Mutex<Whole> = Mutex::new(Whole { show: false, name: String::new(), list: Vec::new(), at: 0 });

pub fn forget() { *WHOLE.lock() = Whole::default(); *SPAN.lock() = (MORE / 2, MORE); STAY.store(false, Relaxed); PICTURES.with_borrow_mut(|p| p.clear()); }

/// Looks up what comes before and after an item, for the buttons and the list.
pub fn around(ui: slint::Weak<AppWindow>, id: i64, turn: u64) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    crate::rt().spawn(async move {
        let Some(it) = engine.app.db.item(id) else { return };
        let pct = |i: &lumen::db::Item| if i.watched { 1.0 } else { i.duration.filter(|d| *d > 0.0).map(|d| (i.position / d) as f32).unwrap_or(0.0) };
        let mut w = Whole::default();
        let (typ, meta) = (it.meta_type.clone().unwrap_or_default(), it.meta_id.clone().unwrap_or_default());
        if it.section == "yt" { return; }
        // A list or a folder: what's in the same source.
        if let (Some(sid), true) = (it.source_id, typ != "movie") {
            let l = engine.app.db.items(&lumen::db::ItemQuery { source: Some(sid), sort: Some("order".into()), ..Default::default() }).unwrap_or_default();
            w.name = it.source_title.clone();
            w.show = l.iter().filter(|i| i.episode.is_some()).count() * 2 > l.len();
            w.list = l.iter().map(|i| Episode { what: What::Item(i.id), number: i.episode.unwrap_or(0), season: i.season.unwrap_or(0), title: i.title.clone(), detail: i.duration.map(crate::fmt_duration).unwrap_or_default(), pct: pct(i), picture: format!("/api/cover/i/{}", i.id) }).collect();
        }
        // An episode of a show from an add-on: the show knows the others. (Also when a few of them are in the library: after
        // two streamed episodes that list was those two, and the third had no next one.)
        let library = w.clone();
        if typ != "movie" && lumen::addons::split_video_id(&meta).2.is_some() { 'show: {
            let show = lumen::addons::split_video_id(&meta).0;
            let enc = |s: &str| s.replace(':', "%3A").replace('/', "%2F");
            let path = format!("/api/discover/meta/{}/{}", enc(&typ), enc(&show));
            let ask = engine.call("GET", &path, None);
            let Ok(Ok(m)) = tokio::time::timeout(Duration::from_secs(20), ask).await else { break 'show };
            let mut v: Vec<&Value> = m["videos"].as_array().into_iter().flatten().filter(|v| v["season"].as_i64().unwrap_or(0) > 0 && lumen::addons::aired(v, None)).collect();
            v.sort_by_key(|v| (v["season"].as_i64().unwrap_or(0), v["episode"].as_i64().unwrap_or(0)));
            w.show = true;
            w.name = m["name"].as_str().unwrap_or("").to_string();
            w.list = v.iter().map(|v| {
                let vid = v["id"].as_str().unwrap_or("").to_string();
                let here = engine.app.db.items_with_meta(&vid).into_iter().next();
                Episode { number: v["episode"].as_i64().unwrap_or(0), season: v["season"].as_i64().unwrap_or(0), title: v["title"].as_str().or(v["name"].as_str()).unwrap_or("").to_string(), detail: v["released"].as_str().and_then(lumen::clock::read).map(lumen::clock::day).unwrap_or_default(),
                    pct: here.as_ref().map(pct).unwrap_or(0.0), picture: v["thumbnail"].as_str().unwrap_or("").to_string(), what: if vid == meta { What::Item(id) } else { What::Show { typ: typ.clone(), id: vid } } }
            }).collect();
            // (it doesn't know this one, or it's the only one it knows: what's in the library)
            if w.list.len() < library.list.len() || !w.list.iter().any(|e| e.what == What::Item(id)) { w = library; }
        } }
        let Some(at) = w.list.iter().position(|e| e.what == What::Item(id)) else { return };
        w.at = at;
        if w.list.len() < 2 || !is_turn(turn) { return; }
        let next = w.list.get(at + 1).cloned();
        let has_prev = at > 0;
        *WHOLE.lock() = w;
        let picture = match &next { Some(n) if !n.picture.is_empty() => crate::images::load(&engine, &n.picture, 324, 192, crate::images::Slot::Shaped).await, _ => None };
        let _ = ui.upgrade_in_event_loop(move |ui| {
            if !is_turn(turn) { return; }
            let ps = ui.global::<PlayerState>();
            ps.set_has_prev(has_prev);
            ps.set_has_next(next.is_some());
            ps.set_has_episodes(true);
            if let Some(n) = next { ps.set_next_title(label(&n).into()); }
            ps.set_has_next_picture(picture.is_some());
            if let Some(p) = picture { ps.set_next_picture(p.to_image()); }
        });
    });
}
fn label(e: &Episode) -> String { if e.number > 0 && !e.title.starts_with(|c: char| c.is_ascii_digit()) { format!("{}. {}", e.number, if e.title.is_empty() { "Episode" } else { &e.title }) } else { e.title.clone() } }

/// How many of a list are shown before and after the one that plays (a channel can have thousands). "Earlier" and "Later" show more.
static SPAN: Mutex<(usize, usize)> = Mutex::new((MORE / 2, MORE));
const MORE: usize = 80;

fn episode_rows(ui: &AppWindow) -> Vec<Track> {
    let w = WHOLE.lock();
    let ic = ui.global::<crate::Icons>();
    let (before, after) = *SPAN.lock();
    let (from, to) = (w.at.saturating_sub(before), (w.at + after + 1).min(w.list.len()));
    let mut out = vec![];
    if from > 0 { out.push(Track { icon: ic.get_history(), ..row("open", 17, "Earlier ones", &format!("{} more", lumen::measure::exact(from as u64))) }); }
    let mut head = -1;
    for (i, e) in w.list.iter().enumerate().take(to).skip(from) {
        if w.show && e.season > 0 && e.season != head { head = e.season; out.push(row("head", 0, &format!("Season {}", e.season), "")); }
        let picture = picture(ui, &e.picture);
        out.push(Track { selected: i == w.at, chosen: e.number as i32, pct: if i == w.at { 0.0 } else { e.pct }, has_picture: picture.is_some(), picture: picture.unwrap_or_default(), ..row("episode", i as i32, &label(e), &if i == w.at { "Playing now".into() } else if e.pct >= 0.99 { "Watched".into() } else { e.detail.clone() }) });
    }
    if to < w.list.len() { out.push(Track { icon: ic.get_playlist_play(), ..row("open", 18, "Later ones", &format!("{} more", lumen::measure::exact((w.list.len() - to) as u64))) }); }
    out
}
/// How high a row is (playpanel.slint).
fn high(t: &Track) -> f32 { match t.kind.as_str() { "head" => 34.0, "episode" => 76.0, _ if !t.detail.is_empty() => 62.0, _ => 52.0 } }
/// The picture of an episode, once it's there (the list fills itself: `tick`).
fn picture(ui: &AppWindow, path: &str) -> Option<Image> {
    if path.is_empty() { return None; }
    if let Some(p) = PICTURES.with_borrow(|l| l.get(path).cloned()) { return p; }
    // (a few at a time)
    if PICTURES.with_borrow(|l| l.values().filter(|p| p.is_none()).count()) > 40 { return None; }
    PICTURES.with_borrow_mut(|l| l.insert(path.into(), None));
    let (engine, w, path) = (crate::ENGINE.get().cloned()?, ui.as_weak(), path.to_string());
    crate::rt().spawn(async move {
        if let Some(p) = crate::images::load(&engine, &path, 306, 174, crate::images::Slot::Shaped).await { let _ = w.upgrade_in_event_loop(move |_| PICTURES.with_borrow_mut(|l| { l.insert(path, Some(p.to_image())); })); }
    });
    None
}

/// A few minutes before the end of an episode: the next one is looked up, and its first part is got, so it starts at once instead of
/// after half a minute of looking for people. Once for each; not over mobile data.
pub fn prepare_next() {
    static DONE: Mutex<String> = Mutex::new(String::new());
    if lumen::jobs::METERED.load(Relaxed) { return; }
    let Some(what) = ({ let w = WHOLE.lock(); w.list.get(w.at + 1).map(|e| (e.what.clone(), format!("{} S{:02}E{:02}", w.name, e.season, e.number))) }) else { return };
    let key = match &what.0 { What::Item(i) => i.to_string(), What::Show { id, .. } => id.clone() };
    { let mut d = DONE.lock(); if *d == key { return; } *d = key; }
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    crate::rt().spawn(async move {
        let known = |i: i64| engine.app.db.item(i);
        let item = match what.0 {
            What::Item(i) => known(i),
            What::Show { typ, id } => match engine.app.db.items_with_meta(&id).into_iter().next() {
                Some(i) => Some(i),
                None => crate::discover::take_best(&engine, &typ, &id, &what.1).await.and_then(known),
            },
        };
        let Some(it) = item.filter(|i| i.status != "done") else { return };
        let Some(part) = it.url.strip_prefix("torrent:") else { return };
        if let Err(e) = lumen::torrent::again(&engine.app, part).await { return eprintln!("next: {e}"); }
        match tokio::time::timeout(Duration::from_secs(200), lumen::torrent::prime(&engine.app, part)).await { Ok(Ok(())) => println!("next: ready"), Ok(Err(e)) => eprintln!("next: {e}"), Err(_) => eprintln!("next: too slow") }
    });
}
fn play_nth(ui: &AppWindow, n: usize) {
    let Some((e, whole)) = ({ let w = WHOLE.lock(); w.list.get(n).filter(|_| n != w.at).cloned().map(|e| (e, w.name.clone())) }) else { return };
    match &e.what {
        What::Item(id) => open(ui.as_weak(), *id),
        What::Show { typ, id } => {
            // One that's here already, or the best source for it.
            if let Some(i) = crate::ENGINE.get().and_then(|x| x.app.db.items_with_meta(id).into_iter().next()) { open(ui.as_weak(), i.id); return; }
            crate::discover::play_best(ui, typ.clone(), id.clone(), format!("{} S{:02}E{:02}{}", whole, e.season, e.number, if e.title.is_empty() { String::new() } else { format!(" — {}", e.title) }));
        }
    }
}
/// The one before (-1) or after (1) this one. false = there is none.
pub fn go(ui: &AppWindow, by: i64) -> bool {
    let n = { let w = WHOLE.lock(); let n = w.at as i64 + by; if w.list.is_empty() || n < 0 || n >= w.list.len() as i64 { return false; } n as usize };
    play_nth(ui, n);
    true
}

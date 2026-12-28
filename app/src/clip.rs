//! "Make a clip" in the player: which piece (it plays over and over while you choose), as a video, a GIF or only sound,
//! and how big it may be. The engine makes it (src/clips.rs); when it's done there's a button to share it.
use crate::{player, AppWindow, ClipState, PlayerState};
use slint::{ComponentHandle, Weak};
use std::cell::Cell;
use std::time::Duration;

#[derive(Clone, Copy, Default)]
struct At { from: f64, to: f64, dur: f64, back: f64, id: i64, high: i64, quiet: bool }
thread_local! { static AT: Cell<At> = const { Cell::new(At { from: 0.0, to: 0.0, dur: 0.0, back: 0.0, id: 0, high: 0, quiet: false }) }; }

thread_local! { static HEARD: std::cell::RefCell<serde_json::Value> = const { std::cell::RefCell::new(serde_json::Value::Null) }; }

/// The sound and the subtitles that are on, as the engine wants to know them (src/clips.rs `Want`). Subtitles that are pictures
/// can't come along.
fn heard(m: &crate::mpv::Mpv) -> serde_json::Value {
    let list: serde_json::Value = m.get_string("track-list").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    of_tracks(&list, m.get_string("sub-visibility").as_deref() != Some("no"), m.get_f64("sub-delay").unwrap_or(0.0))
}
fn of_tracks(list: &serde_json::Value, shown: bool, delay: f64) -> serde_json::Value {
    let of = |kind: &str| list.as_array().into_iter().flatten().filter(|t| t["type"] == kind).collect::<Vec<_>>();
    let place = |l: &[&serde_json::Value]| l.iter().filter(|t| t["external"] != true).position(|t| t["selected"] == true);
    let (sounds, subs) = (of("audio"), of("sub"));
    let sub = match subs.iter().find(|t| t["selected"] == true && t["main-selection"].as_i64().unwrap_or(0) == 0).filter(|_| shown) {
        Some(t) if ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "xsub"].iter().any(|c| t["codec"] == *c) => serde_json::Value::Null,
        Some(t) if t["external"] == true => serde_json::json!({ "file": t["external-filename"] }),
        Some(t) => serde_json::json!({ "n": subs.iter().filter(|x| x["external"] != true).position(|x| x["id"] == t["id"]) }),
        None => serde_json::Value::Null,
    };
    serde_json::json!({ "sound": place(&sounds).unwrap_or(0), "sub": sub, "delay": delay })
}

const GIF: f64 = 60.0;

/// What the strip shows: the piece with room on both sides.
fn window(from: f64, to: f64, dur: f64) -> (f64, f64) {
    let w = ((to - from) * 3.2).max(24.0).min(dur);
    let w0 = ((from + to) / 2.0 - w / 2.0).clamp(0.0, (dur - w).max(0.0));
    (w0, w0 + w)
}
/// Too small to grab, too big, or against an edge that isn't the video's own: the strip shows another part.
fn cramped(from: f64, to: f64, w: (f64, f64), dur: f64) -> bool {
    let (long, m) = ((w.1 - w.0).max(0.1), (w.1 - w.0) * 0.06);
    let share = (to - from) / long;
    (share < 0.15 && long > 25.0) || share > 0.75 && long < dur - 0.5 || (from < w.0 + m && w.0 > 0.1) || (to > w.1 - m && w.1 < dur - 0.1)
}
fn at(t: f64) -> String { format!("{}.{}", crate::fmt_duration(t.floor().max(0.01)), ((t.fract() * 10.0) as i64).min(9)) }
fn seconds(t: f64) -> String { if t < 60.0 { format!("{t:.1} s") } else { format!("{} min {} s", t as i64 / 60, t as i64 % 60) } }

fn hint(kind: &str, mb: i32, long: f64, high: i64) -> (String, bool) {
    match kind {
        "gif" if long > GIF + 0.05 => ("A GIF can be a minute at most. Make the piece shorter, or choose Video.".into(), false),
        "gif" => ("Without sound. A GIF takes far more room than a video of the same piece.".into(), true),
        "mp3" => ("An MP3 with only the sound.".into(), true),
        _ if mb == 0 => ("As sharp as the video, up to 1080p.".into(), true),
        _ => match lumen::clips::plan(mb as f64, long, high, true) {
            Some((_, _, h)) => (format!("About {h}p and under {mb} MB.{}", match mb { 10 => " Fits in Discord.", 25 => " Fits in an e-mail.", _ => "" }), true),
            None => (format!("Too long for {mb} MB. Make the piece shorter or choose more MB."), false),
        },
    }
}

fn show(ui: &AppWindow, fit: bool) {
    let (cs, a) = (ui.global::<ClipState>(), AT.get());
    if fit {
        let w = (cs.get_w0() as f64, cs.get_w1() as f64);
        if cramped(a.from, a.to, w, a.dur) { let w = window(a.from, a.to, a.dur); cs.set_w0(w.0 as f32); cs.set_w1(w.1 as f32); }
    }
    cs.set_from(a.from as f32);
    cs.set_to(a.to as f32);
    cs.set_from_text(at(a.from).into());
    cs.set_to_text(at(a.to).into());
    cs.set_long(seconds(a.to - a.from).into());
    let (h, can) = if a.quiet && cs.get_kind() == "mp3" { ("This video has no sound.".into(), false) } else { hint(&cs.get_kind(), cs.get_mb(), a.to - a.from, a.high) };
    cs.set_hint(h.into());
    cs.set_can(can);
}
fn round(a: At) {
    if let Some(m) = player::mpv() { let _ = m.set("ab-loop-a", &format!("{:.3}", a.from)); let _ = m.set("ab-loop-b", &format!("{:.3}", a.to)); }
}

pub fn open(ui: &AppWindow) {
    let (Some(m), Some(id)) = (player::mpv(), player::playing_id()) else { return };
    let (pos, dur) = (m.get_f64("time-pos").unwrap_or(0.0), m.get_f64("duration").unwrap_or(0.0));
    if dur < 2.0 { crate::toast(ui.as_weak(), "This can't be clipped: it has no fixed length".into()); return; }
    // The last seconds are what made you think of it: some before, some after.
    let from = (pos - 5.0).clamp(0.0, dur - 1.0);
    let a = At { from, to: (from + 15.0).min(dur), dur, back: pos, id, high: m.get_f64("height").unwrap_or(0.0) as i64, quiet: m.get_string("current-tracks/audio/id").is_none() };
    AT.set(a);
    let cs = ui.global::<ClipState>();
    let on = heard(&m);
    cs.set_subs(!on["sub"].is_null());
    cs.set_with_subs(true);
    HEARD.set(on);
    let w = window(a.from, a.to, dur);
    cs.set_w0(w.0 as f32);
    cs.set_w1(w.1 as f32);
    show(ui, false);
    cs.set_open(true);
    ui.global::<PlayerState>().set_controls(false);
    round(a);
    player::jump_to(a.from);
    let _ = m.set("pause", "no");
}

/// The part of the screen the panel takes, right and at the bottom: the picture makes room for it (full screen only; a
/// watch page has its own place for it).
pub fn taken(ui: &AppWindow) -> (f32, f32) {
    let (cs, size, sf) = (ui.global::<ClipState>(), ui.window().size(), ui.window().scale_factor());
    let (w, h) = (size.width as f32, size.height as f32);
    let ps = ui.global::<PlayerState>();
    // (what you change about the subtitles, the sound or the picture has to be seen)
    if (ps.get_sync() || matches!(ps.get_sheet().as_str(), "look" | "picture" | "sub" | "audio")) && !ps.get_page() && w > 1.0 { let p = ui.global::<crate::PanelState>(); return (p.get_wide() * sf / w, p.get_high() * sf / h); }
    if !cs.get_open() || ui.global::<PlayerState>().get_page() || w < 1.0 { (0.0, 0.0) } else if w > h { (cs.get_wide() * sf / w, 0.0) } else { (0.0, cs.get_high() * sf / h) }
}

/// Closes the panel. `back`: go on where you were.
pub fn shut(ui: &AppWindow, back: bool) {
    let cs = ui.global::<ClipState>();
    if !cs.get_open() { return; }
    cs.set_open(false);
    if let Some(m) = player::mpv() { let _ = m.set("ab-loop-a", "no"); let _ = m.set("ab-loop-b", "no"); }
    player::layout(ui);
    if back { player::jump_to(AT.get().back); }
}

pub fn wire(ui: &AppWindow) {
    let cs = ui.global::<ClipState>();
    let w = ui.as_weak();
    cs.on_drag(move |which, t, done| {
        let Some(ui) = w.upgrade() else { return };
        let mut a = AT.get();
        let t = (t as f64 * 10.0).round() / 10.0;
        match which {
            0 => a.from = t.clamp(0.0, a.to - 0.5),
            1 => a.to = t.clamp(a.from + 0.5, a.dur),
            _ => { let long = a.to - a.from; a.from = t.clamp(0.0, a.dur - long); a.to = a.from + long; }
        }
        let was = AT.replace(a);
        show(&ui, done);
        if done { round(a); player::jump_to(if which == 1 { (a.to - 2.0).max(a.from) } else { a.from }); if let Some(m) = player::mpv() { let _ = m.set("pause", "no"); } }
        else if (was.from, was.to) != (a.from, a.to) {
            // The picture at the place where your finger is.
            if let Some(m) = player::mpv() { let _ = m.set("ab-loop-a", "no"); let _ = m.set("pause", "yes"); }
            player::jump_to(if which == 1 { a.to } else { a.from });
        }
    });
    let w = ui.as_weak();
    cs.on_nudge(move |which, by| {
        let Some(ui) = w.upgrade() else { return };
        let mut a = AT.get();
        if which == 0 { a.from = (a.from + by as f64).clamp(0.0, a.to - 0.5); } else { a.to = (a.to + by as f64).clamp(a.from + 0.5, a.dur); }
        AT.set(a);
        show(&ui, true);
        round(a);
        player::jump_to(if which == 1 { (a.to - 2.0).max(a.from) } else { a.from });
    });
    let w = ui.as_weak();
    cs.on_choose(move |k, mb| { let Some(ui) = w.upgrade() else { return }; let cs = ui.global::<ClipState>(); cs.set_kind(k); cs.set_mb(mb); show(&ui, false); });
    let w = ui.as_weak();
    cs.on_shut(move || { if let Some(ui) = w.upgrade() { shut(&ui, true); } });
    let w = ui.as_weak();
    cs.on_make(move || {
        let Some(ui) = w.upgrade() else { return };
        let (cs, a) = (ui.global::<ClipState>(), AT.get());
        let on = HEARD.take();
        let sub = if cs.get_subs() && cs.get_with_subs() { on["sub"].clone() } else { serde_json::Value::Null };
        let b = serde_json::json!({ "sound": on["sound"], "sub": sub, "delay": on["delay"], "id": a.id, "from": a.from, "to": a.to, "title": ui.global::<PlayerState>().get_title().as_str(), "kind": cs.get_kind().as_str(), "mb": if cs.get_kind() == "mp4" { cs.get_mb() } else { 0 } });
        shut(&ui, true);
        start(ui.as_weak(), b, match cs.get_kind().as_str() { "gif" => "GIF", "mp3" => "sound", _ => "clip" });
    });
}

/// Has the engine make it, and says so when it's done, with a button to share it.
pub fn start(w: Weak<AppWindow>, b: serde_json::Value, what: &'static str) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    crate::rt().spawn(async move {
        let id = match engine.call("POST", "/api/clip", Some(b)).await {
            Ok(r) => r["job"].as_u64().unwrap_or(0),
            Err(e) => { crate::toast(w, e.to_string()); return; }
        };
        crate::toast(w.clone(), format!("Making your {what}. You can go on watching"));
        loop {
            tokio::time::sleep(Duration::from_millis(700)).await;
            let Some(j) = engine.app.jobs.get(id) else { return };
            match j.status.as_str() {
                "done" => { let out = j.out.clone(); crate::toast_with(w, format!("Your {what} is in Downloads → Lumen{}", if out.contains("/Clips/") { " → Clips" } else { "" }), "Share", move |ui| share(ui, &out)); return; }
                "error" => { crate::toast(w, format!("That didn't work: {}", j.error.lines().next().unwrap_or(""))); return; }
                "cancelled" => return,
                _ => {}
            }
        }
    });
}

/// Android's share sheet with a file Lumen saved in Downloads/Lumen.
pub fn share(ui: &AppWindow, out: &str) {
    match out.strip_prefix("Downloads/Lumen/") { Some(f) if crate::jvm::share_saved(f) => {} _ => crate::toast(ui.as_weak(), "Sharing only works on the phone".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_you_had_on() {
        let l = serde_json::json!([{"id":1,"type":"video","selected":true},{"id":1,"type":"audio"},{"id":2,"type":"audio","selected":true},{"id":1,"type":"sub","codec":"ass"},{"id":2,"type":"sub","codec":"subrip","selected":true},
            {"id":3,"type":"sub","external":true,"external-filename":"/x/a.srt","codec":"subrip"}]);
        assert_eq!(of_tracks(&l, true, 0.5), serde_json::json!({ "sound": 1, "sub": { "n": 1 }, "delay": 0.5 }));
        assert!(of_tracks(&l, false, 0.0)["sub"].is_null());
        let mut l = l;
        l[4]["selected"] = false.into(); l[5]["selected"] = true.into();
        assert_eq!(of_tracks(&l, true, 0.0)["sub"], serde_json::json!({ "file": "/x/a.srt" }));
        l[5]["codec"] = "hdmv_pgs_subtitle".into();
        assert!(of_tracks(&l, true, 0.0)["sub"].is_null());
    }
    #[test]
    fn strip() {
        let w = window(100.0, 115.0, 3600.0);
        assert!(w.0 < 100.0 && w.1 > 115.0 && !cramped(100.0, 115.0, w, 3600.0));
        assert_eq!(window(0.0, 15.0, 3600.0).0, 0.0);
        assert!(!cramped(0.0, 15.0, window(0.0, 15.0, 3600.0), 3600.0));
        assert_eq!(window(2.0, 9.0, 12.0), (0.0, 12.0));
        assert!(!cramped(0.0, 12.0, (0.0, 12.0), 12.0));
        assert!(cramped(100.0, w.1, w, 3600.0));
        assert_eq!(at(83.46), "1:23.4");
        assert!(!hint("gif", 0, 61.0, 1080).1 && hint("gif", 0, 60.0, 1080).1 && !hint("mp4", 10, 7200.0, 1080).1);
        assert!(hint("mp4", 10, 15.0, 1080).0.contains("1080p"), "{}", hint("mp4", 10, 15.0, 1080).0);
    }
}

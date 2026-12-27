//! How big the picture is on the screen: Fit (all of it), Fill (no black left, the edges fall off) and Stretch.
//!
//! Many movies have black bars *in* the video: a wide movie in a 16:9 picture. Left to mpv, Fit then fits the bars as well
//! (the movie small in the middle, black all around), and Fill and Stretch keep them. So the bars are looked for in the
//! drawn picture and left out of the sum. All of it goes through mpv's scale: subtitles are drawn apart from that, by the
//! screen, so they aren't cut off or stretched along.
use crate::mpv::Mpv;
use crate::{AppWindow, PlayerState};
use glow::HasContext;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

pub const LABELS: [&str; 3] = ["Fit", "Fill", "Stretch"];
/// Settings → Playback: ours, the name.
pub const BARS: [(&str, &str); 2] = [("cut", "Cut off"), ("leave", "Leave them")];

/// A rectangle on the screen, in pixels from the top left.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Rect { x: f32, y: f32, w: f32, h: f32 }

#[derive(Default)]
struct State {
    /// Which of LABELS.
    mode: usize,
    /// The black in the video itself, on each side: parts of its width and of its height.
    bars: (f32, f32),
    votes: (Vec<f32>, Vec<f32>),
    /// How often a movie went from bars to a full picture (some do that for certain scenes).
    grew: u32,
    looked: Option<(Instant, u64)>,
    /// How many looks in a row found nothing new.
    calm: u32,
    /// Subtitles go by the screen (else by the frame).
    by_screen: bool,
    /// Text stands under the picture, in the black (upright, and you want that).
    under: bool,
    /// … and how far up from the bottom of the screen that is, as a part of its height.
    up: f32,
    /// Width by height of the whole frame, as the video means it.
    aspect: f32,
    /// The whole frame of the video, and the part of the screen it may use, as they are now.
    frame: Rect,
    room: Rect,
    /// What mpv was told last.
    told: Vec<(&'static str, String)>,
}
thread_local! { static S: RefCell<State> = RefCell::new(State::default()); }

/// Another video: its bars aren't known yet.
pub fn fresh() { S.with_borrow_mut(|s| { s.bars = (0.0, 0.0); s.votes = Default::default(); s.grew = 0; s.looked = None; s.calm = 0; }); }
/// "Whole picture", "Fill" or "Stretch" is kept for YouTube and for movies apart.
pub fn other_side(yt: bool) {
    thread_local!(static KEPT: std::cell::Cell<[usize; 2]> = const { std::cell::Cell::new([0; 2]) });
    let mut k = KEPT.get();
    k[!yt as usize] = mode();
    KEPT.set(k);
    set_mode(k[yt as usize]);
    fresh();
}
pub fn mode() -> usize { S.with_borrow(|s| s.mode) }
pub fn set_mode(n: usize) { S.with_borrow_mut(|s| s.mode = n % LABELS.len()); }

/// How much bigger than "all of the frame just fits" the video has to be, across and down. `aspect`: of the whole frame.
fn scale(mode: usize, room: (f32, f32), aspect: f32, bars: (f32, f32)) -> (f32, f32) {
    let (w, h) = room;
    let fits = |a: f32| if w / h > a { (h * a, h) } else { (w, w / a) };
    let whole = fits(aspect);
    let (cw, ch) = (1.0 - 2.0 * bars.0, 1.0 - 2.0 * bars.1);
    let real = aspect * cw / ch;
    let want = match mode { 0 => fits(real), 1 => if w / h > real { (w, w / real) } else { (h * real, h) }, _ => (w, h) };
    (want.0 / (whole.0 * cw), want.1 / (whole.1 * ch))
}

/// Puts the picture and the subtitles in their place. Cheap when nothing changed: called all the time.
pub fn apply(ui: &AppWindow, m: &Mpv) {
    let ps = ui.global::<PlayerState>();
    let size = ui.window().size();
    // (small, in the bar: that picture is its screen)
    let small = ps.get_small();
    let (w, h) = if small { let s = crate::video::small_size(ui); (s.0 as f32, s.1 as f32) } else { (size.width as f32, size.height as f32) };
    if w < 2.0 || h < 2.0 { return; }
    let (dw, dh) = (m.get_f64("dwidth").unwrap_or(0.0) as f32, m.get_f64("dheight").unwrap_or(0.0) as f32);
    let page = ps.get_page();
    let mut set: Vec<(&'static str, String)> = vec![];
    // The part of the screen for it: all of it, the box at the top of a watch page, or beside the panel for clips.
    let room = if page {
        let top = ui.invoke_top_inset() * ui.window().scale_factor();
        Rect { x: 0.0, y: top, w, h: w * 9.0 / 16.0 }
    } else {
        let (right, bottom) = crate::clip::taken(ui);
        Rect { x: 0.0, y: 0.0, w: w * (1.0 - right), h: h * (1.0 - bottom) }
    };
    set.push(("video-margin-ratio-top", format!("{:.4}", (room.y / h).clamp(0.0, 0.9))));
    set.push(("video-margin-ratio-bottom", format!("{:.4}", (1.0 - (room.y + room.h) / h).clamp(0.0, 0.95))));
    set.push(("video-margin-ratio-right", format!("{:.4}", (1.0 - room.w / w).clamp(0.0, 0.95))));
    S.with_borrow_mut(|s| {
        // (a watch page shows the video as it is; beside a panel all of it is there, never stretched)
        let less = room.w < w - 1.0 || room.h < h - 1.0;
        let (mode, bars) = if page || small { (0, (0.0, 0.0)) } else { (if less { 0 } else { s.mode }, s.bars) };
        let (sx, sy) = if dw > 0.0 && dh > 0.0 { scale(mode, (room.w, room.h), dw / dh, bars) } else { (1.0, 1.0) };
        set.push(("video-scale-x", format!("{sx:.4}")));
        set.push(("video-scale-y", format!("{sy:.4}")));
        if dw > 0.0 && dh > 0.0 {
            let a = dw / dh;
            s.aspect = a;
            let (fw, fh) = if room.w / room.h > a { (room.h * a, room.h) } else { (room.w, room.w / a) };
            let (fw, fh) = (fw * sx, fh * sy);
            s.frame = Rect { x: room.x + (room.w - fw) / 2.0, y: room.y + (room.h - fh) / 2.0, w: fw, h: fh };
            s.room = room;
        }
        // Subtitles go by the screen: at its bottom and always as big. Upright they stay with the picture (the screen is much
        // taller then), except when that fills the screen. Beside the panel for clips too.
        let by_screen = !page && room.w >= w && room.h >= h && (w > h || mode != 0);
        s.by_screen = by_screen;
        s.under = !page && !by_screen && h > w && mode == 0 && crate::player::menu::under();
        let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
        set.push(("sub-use-margins", yes(by_screen || s.under)));
        set.push(("sub-ass-force-margins", yes(by_screen)));
        // Their size is worked out here, so that it's the same for every shape of picture. Text is drawn in 720ths of a height:
        // the frame's, once it's made to fit the whole screen.
        set.push(("sub-scale-with-window", "no".into()));
        let f = s.frame;
        if f.w > 0.0 && f.h > 0.0 {
            let unit = if by_screen || s.under { h.min(w * f.h / f.w) } else { f.h };
            let (size, of) = if !by_screen { (58.0, room.w * 9.0 / 16.0) } else if h > w { (50.0, room.w) } else { (44.0, room.h) };
            let size = (size * of / unit).clamp(8.0, 200.0);
            set.push(("sub-font-size", format!("{size:.1}")));
            // (the outline and the distance to the edge go along)
            set.push(("sub-border-size", format!("{:.2}", 2.5 * size / 44.0)));
            let edge = 40.0 * size / 44.0;
            set.push(("sub-margin-y", format!("{edge:.0}")));
            // Under the picture: text goes by the screen then, and up from its bottom until there's room for two lines and a bit
            // below the movie; not lower than the room there is (a sheet can be open).
            let line = size * unit / 720.0 * 1.25;
            let end = (f.y + f.h * (1.0 - bars.1) + line * 2.6).min(room.y + room.h - line * 0.7);
            s.up = if s.under { (h - end - edge * unit / 720.0) / h } else { 0.0 };
        }
        for (k, v) in &set { if s.told.iter().find(|t| t.0 == *k).is_none_or(|t| t.1 != *v) { let _ = m.set(k, v); } }
        s.told = set;
    });
}

/// Where the picture is on the screen, without its black bars: x, y, width, height.
pub fn seen(size: (u32, u32)) -> (u32, u32, u32, u32) {
    S.with_borrow(|s| {
        let (f, r) = (s.frame, s.room);
        let (bx, by) = (f.w * s.bars.0, f.h * s.bars.1);
        let (x0, y0) = ((f.x + bx).max(r.x).max(0.0).ceil(), (f.y + by).max(r.y).max(0.0).ceil());
        let (x1, y1) = ((f.x + f.w - bx).min(r.x + r.w).min(size.0 as f32).floor(), (f.y + f.h - by).min(r.y + r.h).min(size.1 as f32).floor());
        if x1 <= x0 || y1 <= y0 { (0, 0, 0, 0) } else { (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32) }
    })
}

/// How far subtitles have to go up, in hundredths of the frame's height. Pictures (from discs) sit in the frame: when its
/// bottom is off the screen. Text that goes by the frame: out of the black bar, into the movie.
pub fn lift(m: &Mpv) -> u8 {
    let (over, bar, by_screen, under, up) = S.with_borrow(|s| {
        let over = if s.frame.h > 0.0 { (s.frame.y + s.frame.h - s.room.y - s.room.h) / s.frame.h } else { 0.0 };
        (over, if s.by_screen { 0.0 } else { s.bars.1 }, s.by_screen, s.under, s.up)
    });
    if over < 0.005 && bar < 0.005 && !under { return 0; }
    let codec = m.get_string("current-tracks/sub/codec").unwrap_or_default();
    let picture = ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "xsub"].contains(&codec.as_str());
    // (those with a look and a place of their own stay in the picture)
    if under && !picture && !["ass", "ssa"].contains(&codec.as_str()) { return (up * 100.0).round().clamp(0.0, 90.0) as u8; }
    ((if picture || !by_screen { over.max(if picture { 0.0 } else { bar }) } else { 0.0 }) * 100.0).ceil().min(40.0) as u8
}

// ---------------------------------------------------------------- the black bars in a video

/// Where a picture begins, seen along a number of lines: `lit` has the first place with light on each. Real bars end on every
/// line at the same place; the dark of a night scene doesn't, and a subtitle in the bar is only on a few lines.
fn edge(lit: &[Option<usize>], near: usize) -> Option<usize> {
    let mut v: Vec<usize> = lit.iter().flatten().copied().collect();
    v.sort_unstable();
    let need = (lit.len() * 6).div_ceil(10);
    let best = (0..v.len()).max_by_key(|&i| (v[i..].iter().take_while(|x| **x <= v[i] + near).count(), std::cmp::Reverse(i)))?;
    let n = v[best..].iter().take_while(|x| **x <= v[best] + near).count();
    (n >= need).then(|| v[best + n / 2])
}

/// Bars on both sides, as a part of the frame. `off`: how much of the frame is off the screen on that side; `now`: what's
/// thought now. None: this picture says nothing about it.
fn both(a: Option<usize>, b: Option<usize>, off: f32, len: f32, now: f32) -> Option<f32> {
    let part = |e: usize| (off.max(0.0) + e as f32) / len;
    let (a, b) = (a?, b?);
    if a <= 1 && b <= 1 {
        // Light up to the edge of what can be seen of it.
        return if off.max(0.0) / len < now - 0.004 || now == 0.0 { Some(0.0) } else { None };
    }
    let (a, b) = (part(a), part(b));
    ((a - b).abs() < 0.012 && a.max(b) < 0.36).then(|| if a.min(b) < 0.01 { 0.0 } else { a.min(b) })
}

/// `need` pictures in a row have to say the same, and something else than what's thought now.
/// `line`: how much one line of the picture is; on a small screen a line or two is no difference.
fn settle(votes: &mut Vec<f32>, vote: Option<f32>, now: f32, need: usize, line: f32) -> Option<f32> {
    votes.push(vote?);
    if votes.len() > need { votes.remove(0); }
    let (lo, hi) = votes.iter().fold((f32::MAX, 0f32), |(l, h), v| (l.min(*v), h.max(*v)));
    (votes.len() == need && hi - lo < 0.004f32.max(line * 1.5) && (hi - now).abs() > 0.004f32.max(line * 3.0)).then_some(hi)
}

/// A shape that movies have: from a phone's upright video to the widest there are (2.76). A strip of light at night isn't one.
fn likely(aspect: f32, bars: (f32, f32)) -> bool { (0.5..=2.8).contains(&(aspect * (1.0 - 2.0 * bars.0) / (1.0 - 2.0 * bars.1))) }

/// Looks at the picture mpv just drew into `fb`, now and then: only thin lines of it. Call with that framebuffer's size.
pub fn look(ui: &AppWindow, gl: &glow::Context, fb: i32, size: (u32, u32)) {
    let ps = ui.global::<PlayerState>();
    if ps.get_page() || ps.get_loading() { return; }
    let new = crate::video::NEW.load(Relaxed);
    let Some((frame, room, bars, aspect, need)) = S.with_borrow_mut(|s| {
        // (reading back from the graphics chip costs it a moment: rarely, once nothing new is seen)
        let wait = Duration::from_millis(if s.calm < 12 { 300 } else { 2500 });
        if s.frame.h < 100.0 || s.looked.is_some_and(|l| l.0.elapsed() < wait || l.1 == new) { return None; }
        s.looked = Some((Instant::now(), new));
        // (filling the screen, the edges can't be looked at again later: a bit more proof)
        Some((s.frame, s.room, s.bars, s.aspect, if s.mode == 0 { 3 } else { 5 }))
    }) else { return };
    if crate::settings::local()["black_bars"] == BARS[1].0 { return; }
    // What can be seen of the frame.
    let (x0, y0) = (frame.x.max(room.x).round(), frame.y.max(room.y).round());
    let (x1, y1) = ((frame.x + frame.w).min(room.x + room.w).round(), (frame.y + frame.h).min(room.y + room.h).round());
    let (vw, vh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if vw < 100 || vh < 100 || x1 as u32 > size.0 || y1 as u32 > size.1 { return; }
    let line = |x: f32, y: f32, w: usize, h: usize| -> Vec<bool> {
        let mut px = vec![0u8; w * h * 4];
        // (the window itself has its first row at the bottom)
        let gy = if fb == 0 { size.1 as i32 - y as i32 - h as i32 } else { y as i32 };
        unsafe { gl.read_pixels(x as i32, gy, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px))); }
        let mut v: Vec<bool> = px.chunks_exact(4).map(|p| p[0].max(p[1]).max(p[2]) > 18).collect();
        if h > 1 && fb == 0 { v.reverse(); }
        v
    };
    let ends = |v: &[bool]| (v.iter().position(|l| *l), v.iter().rev().position(|l| *l));
    let down: Vec<_> = (0..14).map(|i| ends(&line(x0 + vw as f32 * (i as f32 + 0.5) / 14.0, y0, 1, vh))).collect();
    // (not where subtitles are)
    let (top, high) = ((frame.y + frame.h * bars.1).max(y0), (frame.h * (1.0 - 2.0 * bars.1)).min(vh as f32));
    let across: Vec<_> = (0..9).map(|i| ends(&line(x0, top + high * (0.08 + 0.07 * i as f32), vw, 1))).collect();
    let near = |len: f32| (len * 0.003).ceil() as usize;
    let part = |v: &[(Option<usize>, Option<usize>)], off: f32, len: f32, now: f32| {
        both(edge(&v.iter().map(|e| e.0).collect::<Vec<_>>(), near(len)), edge(&v.iter().map(|e| e.1).collect::<Vec<_>>(), near(len)), off, len, now)
    };
    let by = part(&down, y0 - frame.y, frame.h, bars.1).filter(|y| likely(aspect, (bars.0, *y)));
    let bx = part(&across, x0 - frame.x, frame.w, bars.0).filter(|x| likely(aspect, (*x, bars.1)));
    let changed = S.with_borrow_mut(|s| {
        let (lx, ly) = (1.0 / frame.w, 1.0 / frame.h);
        let other = |v: Option<f32>, now: f32, line: f32| v.is_some_and(|v| (v - now).abs() > 0.004f32.max(line * 3.0));
        s.calm = if other(bx, s.bars.0, lx) || other(by, s.bars.1, ly) { 0 } else { s.calm + 1 };
        let (x, y) = (settle(&mut s.votes.0, bx, s.bars.0, need, lx), settle(&mut s.votes.1, by, s.bars.1, need, ly));
        let mut to = s.bars;
        if let Some(x) = x { to.0 = x; }
        if let Some(y) = y { to.1 = y; }
        if to == s.bars { return false; }
        // A movie that goes full screen for some scenes: not in and out all the time. After the second time it stays.
        if to.1 < s.bars.1 || to.0 < s.bars.0 { s.grew += 1; } else if s.grew > 1 { return false; }
        // (a hair more, so no grey line is left where the bar begins)
        let hair = |v: f32, len: f32| if v > 0.0 { v + 1.5 / len } else { 0.0 };
        eprintln!("player: black bars in the video: {:.1} % at the sides, {:.1} % above and below", to.0 * 100.0, to.1 * 100.0);
        s.bars = (hair(to.0, frame.w), hair(to.1, frame.h));
        s.votes = Default::default();
        s.calm = 0;
        true
    });
    if changed {
        // (not while the window is being drawn)
        let w = ui.as_weak();
        slint::Timer::single_shot(Duration::ZERO, move || { if let (Some(ui), Some(m)) = (w.upgrade(), crate::player::mpv()) { apply(&ui, &m); } });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: (f32, f32) = (3120.0, 1440.0);
    /// The size of the real picture on the screen, from what mpv makes of the scale.
    fn real(mode: usize, room: (f32, f32), aspect: f32, bars: (f32, f32)) -> (i32, i32) {
        let (sx, sy) = scale(mode, room, aspect, bars);
        let (fw, fh) = if room.0 / room.1 > aspect { (room.1 * aspect, room.1) } else { (room.0, room.0 / aspect) };
        ((fw * sx * (1.0 - 2.0 * bars.0)).round() as i32, (fh * sy * (1.0 - 2.0 * bars.1)).round() as i32)
    }
    #[test]
    fn bars_do_not_count() {
        let wide = (0.0, 138.0 / 1080.0);
        // 1920 x 804 in 1920 x 1080 is the same as 1920 x 804.
        for m in 0..3 { let (a, b) = (real(m, SCREEN, 16.0 / 9.0, wide), real(m, SCREEN, 1920.0 / 804.0, (0.0, 0.0))); assert!((a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1, "{m} {a:?} {b:?}"); }
        assert_eq!(real(0, SCREEN, 16.0 / 9.0, wide), (3120, 1306));
        assert_eq!(real(1, SCREEN, 16.0 / 9.0, wide), (3439, 1440));
        assert_eq!(real(2, SCREEN, 16.0 / 9.0, wide), (3120, 1440));
        // An old show with bars at the sides, and an ordinary video.
        assert_eq!(real(0, SCREEN, 16.0 / 9.0, (0.125, 0.0)), (1920, 1440));
        assert_eq!(real(1, SCREEN, 16.0 / 9.0, (0.125, 0.0)), (3120, 2340));
        assert_eq!(scale(0, SCREEN, 16.0 / 9.0, (0.0, 0.0)), (1.0, 1.0));
        // Upright.
        assert_eq!(real(0, (1440.0, 3120.0), 16.0 / 9.0, wide), (1440, 603));
    }
    #[test]
    fn a_bar_or_just_dark() {
        let s = Some;
        // A bar of 184, a subtitle in it on five of the fourteen lines.
        let mut l = vec![s(184), s(185), s(184), s(184), s(60), s(61), s(58), s(60), s(64), s(184), s(184), s(185), s(184), s(184)];
        assert_eq!(edge(&l, 5), Some(184));
        // Night: light begins somewhere else on every line.
        l = (0..14).map(|i| s(i * 40)).collect();
        assert_eq!(edge(&l, 5), None);
        assert_eq!(edge(&[None; 14], 5), None);
        assert_eq!(edge(&[Some(0); 14], 5), Some(0));
        // On one side only: something in the picture.
        assert_eq!(both(s(184), s(0), 0.0, 1440.0, 0.0), None);
        assert!((both(s(184), s(183), 0.0, 1440.0, 0.0).unwrap() - 0.127).abs() < 0.001);
        // Cut off already (157 of 1755 are off the screen, the movie begins 67 lower): still the same.
        assert!((both(s(67), s(67), 157.0, 1755.0, 0.128).unwrap() - 0.1276).abs() < 0.001);
        // Now there's light where the bar was.
        assert_eq!(both(s(0), s(0), 157.0, 1755.0, 0.128), Some(0.0));
        // Filling the screen: the bars can't be seen, so nothing is known.
        assert_eq!(both(s(0), s(0), 247.0, 1934.0, 0.1278), None);
    }
    #[test]
    fn one_picture_is_not_enough() {
        let mut v = vec![];
        assert_eq!(settle(&mut v, Some(0.127), 0.0, 3, 0.0007), None);
        assert_eq!(settle(&mut v, None, 0.0, 3, 0.0007), None);
        assert_eq!(settle(&mut v, Some(0.128), 0.0, 3, 0.0007), None);
        assert_eq!(settle(&mut v, Some(0.127), 0.0, 3, 0.0007), Some(0.128));
        assert_eq!(settle(&mut v, Some(0.0), 0.128, 3, 0.0007), None);
        // 360 lines: a line and a half more than was found is still the same.
        let mut v = vec![0.128, 0.128];
        assert_eq!(settle(&mut v, Some(0.128), 0.128 + 1.5 / 360.0, 3, 1.0 / 360.0), None);
        let hd = 16.0 / 9.0;
        assert!(likely(hd, (0.0, 0.127)) && likely(hd, (0.0, 0.178)) && likely(hd, (0.125, 0.0)) && likely(hd, (0.342, 0.0)) && likely(2.39, (0.0, 0.0)));
        assert!(!likely(hd, (0.0, 0.277)));
    }
}

//! Does a list follow a finger? Swipes like a thumb over the same kind of page Lumen has (pull to refresh around a list, with a
//! shelf in it) and looks at what moves. See `touch` in ../slint.py for what this guards.
//!
//!     python3 patches/slint.py /tmp/slint > /tmp/slint.toml
//!     cd patches/touch-test && cargo run --config /tmp/slint.toml
//!
//! Without --config it shows how it is without the changes.
use i_slint_core::platform::{InternalEvent, WindowEvent};
use i_slint_core::input::{TouchHistory, TouchPhase};
slint::slint! {
    export component App inherits Window {
        width: 384px; height: 832px;
        in property <bool> pull: true;
        in-out property <length> list;
        in-out property <length> shelf;
        in-out property <int> clicks;
        g := SwipeGestureHandler {
            width: 100%; height: 100%;
            enabled: root.pull;
            handle-swipe-down: root.list > -4px;
            f := Flickable {
                content-height: 40 * 300px;
                changed content-y => { root.list = self.content-y; }
                sh := Flickable {
                    y: 0; height: 300px; content-width: 40 * 150px;
                    changed content-x => { root.shelf = self.content-x; }
                    for i in 40: Rectangle { x: i * 150px; width: 140px; TouchArea { clicked => { root.clicks += 1; } } }
                }
                for i in 39: Rectangle { y: (i + 1) * 300px; height: 295px; TouchArea { clicked => { root.clicks += 1; } } }
            }
        }
    }
}
/// One swipe: `ms` long, `v` dp a second. Returns (time until the list moves, biggest jump in one picture, how far with the finger, how far after, clicks)
fn swipe(pull: bool, sideways: bool, ms: u64, v: f32) -> (Option<u64>, f32, f32, f32, i32) {
    let app = App::new().unwrap();
    app.set_pull(pull);
    app.show().unwrap();
    let w = app.window();
    let (x0, y0) = if sideways { (300.0, 150.0) } else { (190.0, 650.0) };
    let step = 1000.0 / 120.0;
    let mut now = 0.0f64; let mut gone = 0u64;
    let at = |t: f64| { let d = v * t as f32 / 1000.0; if sideways { (x0 - d, y0) } else { (x0, y0 - d) } };
    let touch = |phase, t: f64| {
        let (x, y) = at(t.min(ms as f64));
        w.dispatch_event(WindowEvent::internal(InternalEvent::Touch { id: 0, position: i_slint_core::lengths::LogicalPoint::new(x, y), phase, event_time: None, history: TouchHistory::default() }));
    };
    let pos = || if sideways { app.get_shelf() } else { app.get_list() };
    let mut last = 0.0f32; let (mut first, mut jump) = (None, 0.0f32);
    touch(TouchPhase::Started, 0.0);
    while now < ms as f64 {
        now += step;
        let d = now.min(ms as f64) as u64 - gone; gone += d;
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(d));
        touch(TouchPhase::Moved, now);
        i_slint_core::platform::update_timers_and_animations();
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::ZERO);
        let p = pos();
        if p != 0.0 && first.is_none() { first = Some(gone); }
        jump = jump.max((p - last).abs()); last = p;
    }
    let with = -pos();
    touch(TouchPhase::Ended, now);
    for _ in 0..800 { i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(8)); }
    let after = -pos() - with;
    (first, jump, with, after, app.get_clicks())
}
/// Other things a finger does. Returns (list moved, shelf moved, taps).
fn does(pull: bool, what: impl Fn(&dyn Fn(TouchPhase, f32, f32), &dyn Fn(u64), &App)) -> (f32, f32, i32) {
    let app = App::new().unwrap();
    app.set_pull(pull);
    app.show().unwrap();
    let w = app.window();
    let touch = |phase, x: f32, y: f32| { w.dispatch_event(WindowEvent::internal(InternalEvent::Touch { id: 0, position: i_slint_core::lengths::LogicalPoint::new(x, y), phase, event_time: None, history: TouchHistory::default() })); };
    let wait = |ms: u64| { for _ in 0..ms / 8 { i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(8)); } };
    what(&touch, &wait, &app);
    (app.get_list(), app.get_shelf(), app.get_clicks())
}
fn main() {
    use TouchPhase::*;
    i_slint_backend_testing::init_no_event_loop();
    let wrong = std::cell::Cell::new(0);
    let check = |what: &str, got: (f32, f32, i32), good: bool| { println!("{} {what}: list {:.0}, shelf {:.0}, taps {}", if good { "ok   " } else { "WRONG" }, got.0, got.1, got.2); if !good { wrong.set(wrong.get() + 1); } };
    for pull in [true, false] {
        println!("-- {}", if pull { "in a tab" } else { "on a page" });
        let g = does(pull, |t, w, _| { t(Started, 100., 500.); w(48); t(Ended, 100., 500.); w(400); });
        check("a tap", g, g == (0., 0., 1));
        let g = does(pull, |t, w, _| { t(Started, 100., 500.); w(240); t(Moved, 102., 503.); w(48); t(Ended, 102., 503.); w(400); });
        check("a slow tap", g, g == (0., 0., 1));
        let g = does(pull, |t, w, _| { t(Started, 100., 500.); w(704); for i in 1..=10 { t(Moved, 100., 500. - i as f32 * 10.); w(8); } w(200); t(Ended, 100., 400.); w(400); });
        check("rests 0.7 s, then goes up 100", g, g == (-92., 0., 0));
        let at = std::cell::Cell::new(0.);
        let g = does(pull, |t, w, a| {
            t(Started, 100., 700.); for i in 1..=12 { w(8); t(Moved, 100., 700. - i as f32 * 14.); } t(Ended, 100., 532.); w(160);
            t(Started, 100., 500.); at.set(a.get_list()); w(48); t(Ended, 100., 500.); w(800); });
        check("a tap on a gliding list only stops it", g, g == (at.get(), 0., 0) && at.get() < -200.);
        let g = does(pull, |t, w, a| {
            t(Started, 350., 150.); for i in 1..=12 { w(8); t(Moved, 350. - i as f32 * 14., 150.); } t(Ended, 182., 150.); w(160);
            t(Started, 100., 150.); at.set(a.get_shelf()); w(48); t(Ended, 100., 150.); w(800); });
        check("a tap on a gliding shelf only stops it", g, g == (0., at.get(), 0) && at.get() < -200.);
        let g = does(pull, |t, w, _| { t(Started, 350., 150.); for i in 1..=12 { w(8); t(Moved, 350. - i as f32 * 14., 150. + i as f32 * 5.); } t(Ended, 182., 210.); w(1600); });
        check("sideways on a shelf with the arc of a thumb", g, g.0 == 0. && g.1 < -400. && g.2 == 0);
    }
    println!("      {:<30}{:>12}{:>12}{:>12}{:>12}{:>8}", "swipe", "starts (ms)", "jump (dp)", "finger (dp)", "glide (dp)", "taps");
    for pull in [true, false] { for sideways in [false, true] {
        for (ms, v) in [(60, 2000.0), (90, 1500.0), (120, 1500.0), (200, 1200.0), (400, 600.0)] {
            let (f, j, w, a, c) = swipe(pull, sideways, ms, v);
            // From the second picture, never more than the finger moved in one, and it glides on.
            let good = f.is_some_and(|f| f <= 16) && j <= v / 110.0 && a > 40.0 && c == 0;
            println!("{} {:<30}{:>12}{:>12.0}{:>12.0}{:>12.0}{:>8}", if good { "ok   " } else { "WRONG" }, format!("{} {} {ms} ms, {v} dp/s", if pull { "tab " } else { "page" }, if sideways { "shelf" } else { "list " }), f.map(|f| f.to_string()).unwrap_or("never".into()), j, w, a, c);
            if !good { wrong.set(wrong.get() + 1); }
        }
    } }
    if wrong.get() > 0 { println!("{} WRONG", wrong.get()); std::process::exit(1); }
}

//! (Lumen) The beat of the screen: one picture for every beat, made for that beat's moment.
//!
//! Slint draws a picture whenever something changed: at every touch message, every timer, every answer from the engine. On a
//! 120 Hz screen that gives two pictures for one beat and none for the next, and pictures that wait behind each other. Here
//! whoever wants a picture asks for a beat; when it comes, everything is drawn once, with the time of the beat.
//!
//! A thread of its own waits for the screen (the Choreographer), like Slint's.

use std::ffi::{c_int, c_long, c_void};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::android_activity::AndroidAppWaker;
use crate::ndk::looper::{ForeignLooper, ThreadLooper};

mod ffi {
    use super::*;
    pub type FrameCallback = unsafe extern "C" fn(c_long, *mut c_void);
    #[link(name = "android")]
    unsafe extern "C" {
        pub fn AChoreographer_getInstance() -> *mut c_void;
        pub fn AChoreographer_postFrameCallback(c: *mut c_void, f: FrameCallback, data: *mut c_void);
    }
    unsafe extern "C" {
        pub fn setpriority(which: c_int, who: u32, prio: c_int) -> c_int;
        pub fn clock_gettime(id: c_int, t: *mut [i64; 2]) -> c_int;
        pub fn dlsym(lib: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
        pub fn gettid() -> i32;
    }
}

fn clock(id: c_int) -> i64 {
    let mut t = [0i64; 2];
    unsafe { ffi::clock_gettime(id, &mut t) };
    t[0] * 1_000_000_000 + t[1]
}
/// The clock of touches and beats, in nanoseconds.
pub fn now() -> i64 { clock(1) }
/// How long this thread has been working.
fn worked() -> i64 { clock(3) }

/// Android gives an app's own main thread and drawing thread this priority; ours is neither, so nobody did.
fn first_in_line() { unsafe { ffi::setpriority(0, 0, -10) }; }

struct Shared {
    /// (someone wants the next beat, the app stops)
    wanted: Mutex<(bool, bool)>,
    ask: Condvar,
    on: AtomicBool,
    came: AtomicI64,
    looper: Mutex<Option<ForeignLooper>>,
    main: AndroidAppWaker,
}

pub struct Beat {
    shared: Arc<Shared>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Beat {
    pub fn new(main: AndroidAppWaker) -> Self {
        let shared = Arc::new(Shared { wanted: Default::default(), ask: Condvar::new(), on: AtomicBool::new(false), came: AtomicI64::new(0), looper: Mutex::new(None), main });
        let s = shared.clone();
        let handle = std::thread::Builder::new().name("beat".into()).spawn(move || wait_for_beats(&s)).ok();
        Self { shared, handle }
    }
    /// How long to wait for a beat before going on without one (it's still starting, or the screen is off).
    pub fn patience(&self) -> Duration { Duration::from_millis(if self.shared.on.load(Acquire) { 50 } else { 8 }) }
    pub fn want(&self) {
        let mut w = self.shared.wanted.lock().unwrap();
        if !std::mem::replace(&mut w.0, true) { drop(w); self.shared.ask.notify_one(); }
    }
    pub fn there(&self) -> bool { self.shared.came.load(Acquire) != 0 }
    /// The moment of the beat that came, once.
    pub fn take(&self) -> Option<i64> { Some(self.shared.came.swap(0, AcqRel)).filter(|t| *t != 0) }
}

impl Drop for Beat {
    fn drop(&mut self) {
        self.shared.wanted.lock().unwrap().1 = true;
        self.shared.ask.notify_one();
        if let Some(l) = self.shared.looper.lock().unwrap().as_ref() { l.wake(); }
        if let Some(h) = self.handle.take() { let _ = h.join(); }
    }
}

unsafe extern "C" fn beat(time: c_long, data: *mut c_void) { unsafe { *(data as *mut i64) = time as i64 } }

fn wait_for_beats(s: &Shared) {
    first_in_line();
    let looper = ThreadLooper::prepare();
    *s.looper.lock().unwrap() = Some(looper.as_foreign().clone());
    let screen = unsafe { ffi::AChoreographer_getInstance() };
    if screen.is_null() { return; }
    s.on.store(true, Release);
    // (written by the callback, on this same thread)
    let time = Box::into_raw(Box::new(0i64));
    loop {
        {
            let mut w = s.wanted.lock().unwrap();
            while !w.0 && !w.1 { w = s.ask.wait(w).unwrap(); }
            if w.1 { break; }
            w.0 = false;
        }
        unsafe {
            *time = 0;
            ffi::AChoreographer_postFrameCallback(screen, beat, time as *mut c_void);
            while std::ptr::read_volatile(time) == 0 {
                let _ = looper.poll_once();
                if s.wanted.lock().unwrap().1 { return; } // (`time` stays: the callback may still come)
            }
            s.came.store(std::ptr::read_volatile(time), Release);
        }
        s.main.wake();
    }
}

/// Tells Android how much work a picture was, so it gives this thread a core that's fast enough. Without it, a phone sees a
/// thread that does little on average and gives it a slow core at a low speed; it takes about 0.2 s to notice more is needed.
/// (Performance Hint, since Android 13. Phones without it: nothing happens.)
pub struct Effort {
    session: *mut c_void,
    report: Option<unsafe extern "C" fn(*mut c_void, i64) -> c_int>,
    began: i64,
}
/// A picture at 120 Hz has 8.3 ms, and the graphics chip needs its part of it.
const ENOUGH: i64 = 4_000_000;

impl Effort {
    pub fn new() -> Self {
        first_in_line();
        let find = |n: &std::ffi::CStr| unsafe { ffi::dlsym(std::ptr::null_mut(), n.as_ptr()) };
        let (m, c, r) = (find(c"APerformanceHint_getManager"), find(c"APerformanceHint_createSession"), find(c"APerformanceHint_reportActualWorkDuration"));
        let mut e = Self { session: std::ptr::null_mut(), report: None, began: 0 };
        if m.is_null() || c.is_null() || r.is_null() { return e; }
        unsafe {
            let manager = std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *mut c_void>(m)();
            if manager.is_null() { return e; }
            let me = [ffi::gettid()];
            e.session = std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void>(c)(manager, me.as_ptr(), 1, ENOUGH);
            e.report = Some(std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, i64) -> c_int>(r));
        }
        e
    }
    pub fn begin(&mut self) { self.began = worked(); }
    pub fn end(&self) {
        // (its own work, not the waiting for the screen)
        if let (false, Some(report)) = (self.session.is_null(), self.report) { unsafe { report(self.session, (worked() - self.began).max(1)) }; }
    }
}

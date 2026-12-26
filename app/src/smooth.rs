//! Smooth moving: asks the phone for its fastest screen (120 pictures a second on an S24+) while you touch or something
//! moves, and lets it rest a few seconds later. And it keeps count of how well that goes, for a report.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// What the screen can do, in pictures a second (0 = not known).
static FASTEST: AtomicU32 = AtomicU32::new(0);
static ON: AtomicBool = AtomicBool::new(false);
static MOVED: parking_lot::Mutex<Option<Instant>> = parking_lot::Mutex::new(None);
// The count: pictures drawn one after another, how many came too late, and what drawing one takes (in thousandths of a ms).
static DRAWN: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static TOOK: AtomicU64 = AtomicU64::new(0);
static WORST: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "android")]
pub static APP: std::sync::OnceLock<slint::android::AndroidApp> = std::sync::OnceLock::new();

/// Tells Android how many pictures a second this window wants (0 = whatever it likes).
fn want(rate: f32) {
    #[cfg(target_os = "android")]
    unsafe {
        type Set = unsafe extern "C" fn(*mut std::ffi::c_void, f32, i8) -> i32;
        // (there since Android 11)
        static SET: std::sync::OnceLock<Option<Set>> = std::sync::OnceLock::new();
        let f = *SET.get_or_init(|| { let p = libc::dlsym(libc::RTLD_DEFAULT, c"ANativeWindow_setFrameRate".as_ptr()); (!p.is_null()).then(|| std::mem::transmute::<*mut std::ffi::c_void, Set>(p)) });
        if let (Some(f), Some(w)) = (f, APP.get().and_then(|a| a.native_window())) { f(w.ptr().as_ptr() as *mut _, rate, 0); }
    }
    let _ = rate;
}

/// Work in the background comes after the thread that draws. (That one goes first in line: patches/android/beat.rs. What it
/// starts would inherit that.)
pub fn calm(by: i32) {
    #[cfg(target_os = "android")]
    unsafe { libc::setpriority(libc::PRIO_PROCESS as _, 0, by); }
    let _ = by;
}

/// A finger on the screen, or something that moves.
pub fn moving() {
    *MOVED.lock() = Some(Instant::now());
    if !ON.swap(true, Relaxed) {
        if FASTEST.load(Relaxed) == 0 { FASTEST.store(crate::jvm::refresh_rate(), Relaxed); }
        want(FASTEST.load(Relaxed) as f32);
    }
}
/// Is Lumen on the screen? (Android says when it goes and comes; music goes on without it.)
static SEEN: AtomicBool = AtomicBool::new(true);
pub fn on_screen() -> bool { SEEN.load(Relaxed) }
pub fn went(away: bool) { SEEN.store(!away, Relaxed); }
/// Was there a finger on the screen in the last so many milliseconds? (Then nothing may change place under it.)
pub fn touched(ms: u64) -> bool { MOVED.lock().is_some_and(|m| m.elapsed() < Duration::from_millis(ms)) }
/// Every second: nothing moved for a while, so the screen may slow down (it saves battery).
pub fn rest() {
    if ON.load(Relaxed) && MOVED.lock().is_none_or(|m| m.elapsed() > Duration::from_secs(4)) {
        ON.store(false, Relaxed);
        want(0.0);
        // (how it went, for the phone's log)
        static TOLD: AtomicU64 = AtomicU64::new(0);
        let n = DRAWN.load(Relaxed);
        if cfg!(target_os = "android") && n > TOLD.load(Relaxed) + 100 { TOLD.store(n, Relaxed); eprintln!("{}", told()); }
    }
}
/// Android made a new window: it knows nothing yet.
pub fn new_window() { ON.store(false, Relaxed); moving(); }

thread_local! { static BEGAN: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) }; static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) }; }
/// Looking for slow pictures on a computer: LUMEN_FRAMES=1 prints what each one costs this thread, drawing and between.
#[cfg(not(target_os = "android"))]
fn cpu() -> f64 { let mut t: libc::timespec = unsafe { std::mem::zeroed() }; unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t); } t.tv_sec as f64 * 1000.0 + t.tv_nsec as f64 / 1e6 }
#[cfg(not(target_os = "android"))]
fn trace(end: bool) {
    thread_local! { static AT: std::cell::Cell<(f64, f64)> = const { std::cell::Cell::new((0.0, 0.0)) }; static WALL: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) }; }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("LUMEN_FRAMES").is_ok()) { return; }
    let (b, e) = AT.get();
    let now = cpu();
    if end { AT.set((b, now)); WALL.set(Some(Instant::now())); eprintln!("frame draw {:.1}", now - b); } else { eprintln!("frame between {:.1} gap {}", now - e, WALL.get().map(|w| w.elapsed().as_millis()).unwrap_or(9999)); AT.set((now, e)); }
}
pub fn before() { #[cfg(not(target_os = "android"))] trace(false); BEGAN.set(Some(Instant::now())); }
pub fn after() {
    #[cfg(not(target_os = "android"))]
    trace(true);
    let (Some(b), now) = (BEGAN.take(), Instant::now()) else { return };
    let took = (now - b).as_micros() as u64;
    // Only pictures that follow each other closely say something: after standing still there's no "late".
    if let Some(gap) = LAST.replace(Some(b)).map(|l| b - l).filter(|g| *g < Duration::from_millis(120)) {
        DRAWN.fetch_add(1, Relaxed);
        TOOK.fetch_add(took, Relaxed);
        WORST.fetch_max(took, Relaxed);
        let period = 1_000_000 / FASTEST.load(Relaxed).max(60) as u64;
        if gap.as_micros() as u64 > period * 17 / 10 { LATE.fetch_add(1, Relaxed); }
    }
}
/// One line for a report.
pub fn told() -> String {
    let n = DRAWN.load(Relaxed);
    if n == 0 { return String::new(); }
    format!("Drawing: screen up to {} Hz, {n} pictures, {:.1} % late, {:.1} ms each, longest {:.0} ms", FASTEST.load(Relaxed), LATE.load(Relaxed) as f64 * 100.0 / n as f64, TOOK.load(Relaxed) as f64 / n as f64 / 1000.0, WORST.load(Relaxed) as f64 / 1000.0)
}

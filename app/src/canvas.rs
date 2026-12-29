//! mpv's picture on a surface of its own (Stremio.java: a SurfaceView under the site), drawn by a thread of its own.
//!
//! The film stays as it is when the surface goes and comes back (another app, the phone's lock, the small window): only what's drawn on changes.
//! With mpv's own way for this (vo=gpu) everything is taken down and set up again each time, the phone's video chip included, and not every chip can take
//! that: the film then stood still for good.

use crate::mpv::{Mpv, Renderer};
use std::{ffi::{c_void, CStr}, sync::{atomic::{AtomicBool, Ordering}, mpsc::{channel, Receiver, Sender}, Arc}};

type P = *mut c_void;
/// The few things asked of EGL.
struct Egl {
    choose: unsafe extern "C" fn(P, *const i32, *mut P, i32, *mut i32) -> u32,
    context: unsafe extern "C" fn(P, P, P, *const i32) -> P,
    current: unsafe extern "C" fn(P, P, P, P) -> u32,
    window: unsafe extern "C" fn(P, P, P, *const i32) -> P,
    away: unsafe extern "C" fn(P, P) -> u32,
    end: unsafe extern "C" fn(P, P) -> u32,
    swap: unsafe extern "C" fn(P, P) -> u32,
    error: unsafe extern "C" fn() -> i32,
    display: P, config: P, ctx: P,
    /// What's drawn on while there's no place.
    nowhere: P,
}
const NONE: i32 = 0x3038;

impl Egl {
    /// Makes it the current one of this thread.
    fn new() -> anyhow::Result<Self> {
        unsafe {
            let lib = [c"libEGL.so", c"libEGL.so.1"].iter().map(|l| libc::dlopen(l.as_ptr(), libc::RTLD_NOW)).find(|h| !h.is_null()).ok_or_else(|| anyhow::anyhow!("no EGL"))?;
            let get = |n: &CStr| -> anyhow::Result<P> { let f = libc::dlsym(lib, n.as_ptr()); if f.is_null() { anyhow::bail!("no {n:?}") } Ok(f) };
            macro_rules! f { ($n:literal) => { std::mem::transmute::<P, _>(get($n)?) } }
            let display: unsafe extern "C" fn(P) -> P = f!(c"eglGetDisplay");
            let begin: unsafe extern "C" fn(P, *mut i32, *mut i32) -> u32 = f!(c"eglInitialize");
            let api: unsafe extern "C" fn(u32) -> u32 = f!(c"eglBindAPI");
            let small: unsafe extern "C" fn(P, P, *const i32) -> P = f!(c"eglCreatePbufferSurface");
            let z = std::ptr::null_mut();
            let mut e = Egl { choose: f!(c"eglChooseConfig"), context: f!(c"eglCreateContext"), current: f!(c"eglMakeCurrent"), window: f!(c"eglCreateWindowSurface"), away: f!(c"eglDestroySurface"), end: f!(c"eglDestroyContext"), swap: f!(c"eglSwapBuffers"), error: f!(c"eglGetError"), display: display(z), config: z, ctx: z, nowhere: z };
            if e.display.is_null() || begin(e.display, z.cast(), z.cast()) == 0 { anyhow::bail!("EGL doesn't start ({:x})", (e.error)()); }
            api(0x30A0); // OpenGL ES
            // OpenGL ES 3, or else 2
            for (version, bit) in [(3, 0x40), (2, 4)] {
                // eight bits each, for a window and for something out of sight
                let want = [0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3033, 4 | 1, 0x3040, bit, NONE];
                let mut n = 0;
                if (e.choose)(e.display, want.as_ptr(), &mut e.config, 1, &mut n) == 0 || n < 1 { continue; }
                e.ctx = (e.context)(e.display, e.config, z, [0x3098, version, NONE].as_ptr());
                if !e.ctx.is_null() { break; }
            }
            if e.ctx.is_null() { anyhow::bail!("no OpenGL ({:x})", (e.error)()); }
            e.nowhere = small(e.display, e.config, [0x3057, 16, 0x3056, 16, NONE].as_ptr());
            if (e.current)(e.display, e.nowhere, e.nowhere, e.ctx) == 0 { let x = (e.error)(); (e.end)(e.display, e.ctx); anyhow::bail!("OpenGL doesn't start ({x:x})"); }
            Ok(e)
        }
    }
    fn on(&self, s: P) -> bool { unsafe { (self.current)(self.display, s, s, self.ctx) != 0 } }
}
impl Drop for Egl {
    // (not the display: the phone draws the whole app with that)
    fn drop(&mut self) { unsafe { let z = std::ptr::null_mut(); (self.current)(self.display, z, z, z); (self.away)(self.display, self.nowhere); (self.end)(self.display, self.ctx); } }
}

/// The surface, as the phone's own code knows it. Given back when it's dropped.
pub struct Window(P);
unsafe impl Send for Window {}
impl Window {
    /// `env`, `surface`: from Java. None: it's gone already.
    #[cfg(target_os = "android")]
    pub fn new(env: P, surface: P) -> Option<Self> { let w = unsafe { ANativeWindow_fromSurface(env, surface) }; (!w.is_null()).then_some(Self(w)) }
    /// A window of the computer's (tests).
    #[cfg(not(target_os = "android"))]
    pub fn test(id: usize) -> Self { Self(id as P) }
}
#[cfg(target_os = "android")]
#[link(name = "android")]
extern "C" { fn ANativeWindow_fromSurface(env: P, surface: P) -> P; fn ANativeWindow_release(w: P); }
#[cfg(target_os = "android")]
impl Drop for Window { fn drop(&mut self) { unsafe { ANativeWindow_release(self.0) } } }

enum Do { Place(Window, i32, i32), Gone(Sender<()>), Frame, End }

pub struct Canvas { to: Sender<Do> }

impl Canvas {
    /// For a player with vo=libmpv, before it opens anything.
    pub fn new(mpv: Arc<Mpv>) -> anyhow::Result<Self> {
        let (to, asked) = channel();
        let (say, made) = channel();
        let frame = to.clone();
        std::thread::Builder::new().name("picture".into()).spawn(move || {
            let egl = match Egl::new() { Ok(e) => e, Err(e) => { let _ = say.send(Err(e)); return; } };
            // (mpv finds what it needs of OpenGL by itself)
            let mut r = match Renderer::new(&mpv, &|_: &CStr| std::ptr::null()) { Ok(r) => r, Err(e) => { let _ = say.send(Err(e)); return; } };
            // One that's waiting to be drawn is enough.
            let waits = Arc::new(AtomicBool::new(false));
            let w = waits.clone();
            r.on_update(move || if !w.swap(true, Ordering::SeqCst) { let _ = frame.send(Do::Frame); });
            let _ = say.send(Ok(()));
            draw(&egl, &r, &waits, asked);
            // (in this order: mpv's part of OpenGL, then OpenGL, then maybe mpv)
            drop(r);
            drop(egl);
            drop(mpv);
        })?;
        made.recv()??;
        Ok(Self { to })
    }
    /// There's a place for the picture, or it has another size now.
    pub fn place(&self, on: Window, w: i32, h: i32) { let _ = self.to.send(Do::Place(on, w, h)); }
    /// The place is taken away: `done` is told when nothing is drawn there any more.
    pub fn gone(&self, done: Sender<()>) { let _ = self.to.send(Do::Gone(done)); }
}
impl Drop for Canvas { fn drop(&mut self) { let _ = self.to.send(Do::End); } }

fn draw(egl: &Egl, r: &Renderer, waits: &AtomicBool, asked: Receiver<Do>) {
    let mut at: Option<(P, Window, i32, i32)> = None;
    let away = |at: &mut Option<(P, Window, i32, i32)>| if let Some((s, w, ..)) = at.take() { egl.on(egl.nowhere); unsafe { (egl.away)(egl.display, s); } drop(w); };
    let paint = |at: &Option<(P, Window, i32, i32)>| {
        // (without a place too: mpv waits for somebody to take its pictures)
        let (w, h) = at.as_ref().map_or((16, 16), |a| (a.2, a.3));
        if let Err(e) = r.render(0, w, h, true) { eprintln!("the picture: {e}"); }
        if let Some((s, ..)) = at { unsafe { if (egl.swap)(egl.display, *s) == 0 { eprintln!("the picture isn't shown ({:x})", (egl.error)()); } } }
        r.swapped();
    };
    for d in asked {
        match d {
            Do::Frame => { waits.store(false, Ordering::SeqCst); paint(&at); }
            Do::Place(on, w, h) => {
                match &mut at {
                    Some(a) if a.1 .0 == on.0 => { a.2 = w; a.3 = h; }
                    _ => {
                        away(&mut at);
                        let s = unsafe { (egl.window)(egl.display, egl.config, on.0, std::ptr::null()) };
                        if s.is_null() || !egl.on(s) { eprintln!("no picture on this surface ({:x})", unsafe { (egl.error)() }); if !s.is_null() { unsafe { (egl.away)(egl.display, s); } } egl.on(egl.nowhere); continue; }
                        at = Some((s, on, w, h));
                    }
                }
                // (the first may still have the size from before)
                paint(&at); paint(&at);
            }
            Do::Gone(done) => { away(&mut at); let _ = done.send(()); }
            Do::End => break,
        }
    }
    away(&mut at);
}

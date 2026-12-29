//! A small, safe binding to libmpv — the engine of the mpv player — for the video player.
//! mpv plays every container and codec (with the phone's hardware decoder), subtitles of every
//! kind (SRT, ASS with styling, PGS) and switches audio tracks itself. It draws each frame into an
//! OpenGL texture that the Slint screen shows (see `video.rs`).

#![allow(non_camel_case_types)]
use std::ffi::{c_char, c_int, c_void, CStr, CString};

#[repr(C)] pub struct mpv_handle { _p: [u8; 0] }
#[repr(C)] pub struct mpv_render_context { _p: [u8; 0] }
#[repr(C)] struct RenderParam { ty: c_int, data: *mut c_void }
#[repr(C)] struct GlInit { get_proc_address: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>, ctx: *mut c_void }
#[repr(C)] struct GlFbo { fbo: c_int, w: c_int, h: c_int, internal_format: c_int }
#[repr(C)] struct RawEvent { event_id: c_int, error: c_int, reply_userdata: u64, data: *mut c_void }
#[repr(C)] struct RawEndFile { reason: c_int, error: c_int }

// A value of any kind, as mpv hands it over (track lists, what a video is).
#[repr(C)] union NodeValue { text: *const c_char, flag: c_int, whole: i64, real: f64, list: *const NodeList }
#[repr(C)] struct Node { v: NodeValue, format: c_int }
#[repr(C)] struct NodeList { num: c_int, values: *const Node, keys: *const *const c_char }
#[repr(C)] struct RawProp { name: *const c_char, format: c_int, data: *mut c_void }
unsafe fn plain(n: &Node) -> serde_json::Value {
    use serde_json::{json, Value};
    let list = || { let l = &*n.v.list; (0..l.num.max(0) as usize).map(move |i| (l, i)) };
    match n.format {
        1 | 2 => json!(CStr::from_ptr(n.v.text).to_string_lossy()),
        FORMAT_FLAG => json!(n.v.flag != 0),
        4 => json!(n.v.whole),
        FORMAT_DOUBLE => json!(n.v.real),
        7 => Value::Array(list().map(|(l, i)| plain(&*l.values.add(i))).collect()),
        8 => Value::Object(list().map(|(l, i)| (CStr::from_ptr(*l.keys.add(i)).to_string_lossy().into_owned(), plain(&*l.values.add(i)))).collect()),
        _ => Value::Null,
    }
}

const FORMAT_FLAG: c_int = 3;
const FORMAT_NODE: c_int = 6;
const FORMAT_DOUBLE: c_int = 5;
const RENDER_API_TYPE: c_int = 1;
const RENDER_OPENGL_INIT: c_int = 2;
const RENDER_OPENGL_FBO: c_int = 3;
const RENDER_FLIP_Y: c_int = 4;

#[link(name = "mpv")]
extern "C" {
    fn mpv_create() -> *mut mpv_handle;
    fn mpv_initialize(ctx: *mut mpv_handle) -> c_int;
    fn mpv_terminate_destroy(ctx: *mut mpv_handle);
    fn mpv_set_option_string(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int;
    fn mpv_command(ctx: *mut mpv_handle, args: *mut *const c_char) -> c_int;
    fn mpv_command_async(ctx: *mut mpv_handle, reply: u64, args: *mut *const c_char) -> c_int;
    fn mpv_command_string(ctx: *mut mpv_handle, args: *const c_char) -> c_int;
    fn mpv_set_property_string(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int;
    fn mpv_get_property(ctx: *mut mpv_handle, name: *const c_char, format: c_int, data: *mut c_void) -> c_int;
    fn mpv_get_property_string(ctx: *mut mpv_handle, name: *const c_char) -> *mut c_char;
    fn mpv_free(data: *mut c_void);
    fn mpv_wait_event(ctx: *mut mpv_handle, timeout: f64) -> *mut RawEvent;
    fn mpv_wakeup(ctx: *mut mpv_handle);
    fn mpv_observe_property(ctx: *mut mpv_handle, reply: u64, name: *const c_char, format: c_int) -> c_int;
    fn mpv_error_string(error: c_int) -> *const c_char;
    fn mpv_render_context_create(res: *mut *mut mpv_render_context, mpv: *mut mpv_handle, params: *mut RenderParam) -> c_int;
    fn mpv_render_context_set_update_callback(ctx: *mut mpv_render_context, cb: Option<unsafe extern "C" fn(*mut c_void)>, cb_ctx: *mut c_void);
    fn mpv_render_context_render(ctx: *mut mpv_render_context, params: *mut RenderParam) -> c_int;
    fn mpv_render_context_report_swap(ctx: *mut mpv_render_context);
    fn mpv_render_context_free(ctx: *mut mpv_render_context);
}

fn err(code: c_int) -> anyhow::Error {
    let msg = unsafe { CStr::from_ptr(mpv_error_string(code)) }.to_string_lossy().into_owned();
    anyhow::anyhow!("mpv: {msg}")
}
fn check(code: c_int) -> anyhow::Result<()> { if code < 0 { Err(err(code)) } else { Ok(()) } }
fn c(s: &str) -> CString { CString::new(s.replace('\0', "")).unwrap() }

#[derive(Debug, Clone)]
pub enum Event {
    FileLoaded,
    /// reason: 0 = end of file, 2 = stopped, 4 = error (with mpv's error text)
    EndFile { reason: i32, error: Option<String> },
    PlaybackRestart,
    StartFile,
    /// Something you asked to be told about (`observe`) is different now.
    Changed { name: String, value: serde_json::Value },
    Shutdown,
    Other,
}

/// One mpv player. Thread-safe (the mpv client API is); events are read on a thread of their own.
pub struct Mpv { h: *mut mpv_handle }
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

impl Mpv {
    /// Creates a player with options set before it starts (e.g. "vo"="libmpv", "hwdec"="mediacodec-copy").
    pub fn new(options: &[(&str, &str)]) -> anyhow::Result<Self> {
        let h = unsafe { mpv_create() };
        if h.is_null() { anyhow::bail!("mpv couldn't start"); }
        let m = Mpv { h };
        for (k, v) in options {
            let (k, v) = (c(k), c(v));
            // An option this mpv build doesn't know is not fatal (e.g. an audio output it lacks).
            let r = unsafe { mpv_set_option_string(h, k.as_ptr(), v.as_ptr()) };
            if r < 0 { eprintln!("mpv option {:?}={:?}: {}", k, v, err(r)); }
        }
        // Its own small programs (statistics, a console, menus) each take a thread and an interpreter, and Lumen shows none of them. (Older ones don't know all.)
        for k in ["load-stats-overlay", "load-osd-console", "load-console", "load-select", "load-positioning", "load-commands", "load-context-menu", "load-auto-profiles"] { let _ = unsafe { mpv_set_option_string(h, c(k).as_ptr(), c("no").as_ptr()) }; }
        check(unsafe { mpv_initialize(h) })?;
        Ok(m)
    }

    pub fn command(&self, args: &[&str]) -> anyhow::Result<()> {
        let owned: Vec<CString> = args.iter().map(|a| c(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|a| a.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        check(unsafe { mpv_command(self.h, ptrs.as_mut_ptr()) })
    }

    /// Like `command`, but returns at once (loading a file, seeking).
    pub fn command_async(&self, args: &[&str]) {
        let owned: Vec<CString> = args.iter().map(|a| c(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|a| a.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        unsafe { mpv_command_async(self.h, 0, ptrs.as_mut_ptr()); }
    }

    /// Several commands in one go ("a; b"): nothing happens in between.
    pub fn commands(&self, line: &str) -> anyhow::Result<()> { let l = c(line); check(unsafe { mpv_command_string(self.h, l.as_ptr()) }) }

    pub fn set(&self, name: &str, value: &str) -> anyhow::Result<()> {
        let (n, v) = (c(name), c(value));
        check(unsafe { mpv_set_property_string(self.h, n.as_ptr(), v.as_ptr()) })
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let n = c(name);
        let mut v = 0f64;
        (unsafe { mpv_get_property(self.h, n.as_ptr(), FORMAT_DOUBLE, &mut v as *mut f64 as *mut c_void) } >= 0).then_some(v)
    }

    pub fn get_flag(&self, name: &str) -> Option<bool> {
        let n = c(name);
        let mut v: c_int = 0;
        (unsafe { mpv_get_property(self.h, n.as_ptr(), FORMAT_FLAG, &mut v as *mut c_int as *mut c_void) } >= 0).then_some(v != 0)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let n = c(name);
        let p = unsafe { mpv_get_property_string(self.h, n.as_ptr()) };
        if p.is_null() { return None; }
        let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { mpv_free(p as *mut c_void) };
        Some(s)
    }

    /// Waits up to `timeout` seconds for the next event. `None` = nothing happened.
    pub fn next_event(&self, timeout: f64) -> Option<Event> {
        let e = unsafe { &*mpv_wait_event(self.h, timeout) };
        match e.event_id {
            0 => None,
            1 => Some(Event::Shutdown),
            6 => Some(Event::StartFile),
            8 => Some(Event::FileLoaded),
            22 => {
                let p = unsafe { &*(e.data as *const RawProp) };
                if p.format != FORMAT_NODE || p.data.is_null() { return Some(Event::Other); }
                Some(Event::Changed { name: unsafe { CStr::from_ptr(p.name) }.to_string_lossy().into_owned(), value: unsafe { plain(&*(p.data as *const Node)) } })
            }
            21 => Some(Event::PlaybackRestart),
            7 => {
                let d = unsafe { &*(e.data as *const RawEndFile) };
                let error = (d.error < 0).then(|| err(d.error).to_string());
                Some(Event::EndFile { reason: d.reason, error })
            }
            _ => Some(Event::Other),
        }
    }

    /// Tells about this property from now on (`Event::Changed`), and at once how it is.
    pub fn observe(&self, name: &str) { let n = c(name); unsafe { mpv_observe_property(self.h, 0, n.as_ptr(), FORMAT_NODE); } }

    /// Makes a waiting `next_event` return (used when closing).
    pub fn wake(&self) { unsafe { mpv_wakeup(self.h) } }
}

impl Drop for Mpv {
    fn drop(&mut self) { unsafe { mpv_terminate_destroy(self.h) } }
}

thread_local! {
    /// The GL loader handed to mpv while its renderer is being created (see `Renderer::new`).
    static LOADER: std::cell::Cell<Option<*const (dyn Fn(&CStr) -> *const c_void + 'static)>> = const { std::cell::Cell::new(None) };
}

unsafe extern "C" fn get_proc(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let name = CStr::from_ptr(name);
    if let Some(f) = LOADER.with(|l| l.get()) {
        let p = (*f)(name);
        if !p.is_null() { return p as *mut c_void; }
    }
    egl_proc(name)
}

/// Fallback for GL functions looked up after setup: ask EGL directly.
fn egl_proc(name: &CStr) -> *mut c_void {
    type Gpa = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    static GPA: std::sync::OnceLock<Option<Gpa>> = std::sync::OnceLock::new();
    let gpa = GPA.get_or_init(|| unsafe {
        for lib in [c"libEGL.so", c"libEGL.so.1"] {
            let h = libc::dlopen(lib.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
            if h.is_null() { continue; }
            let f = libc::dlsym(h, c"eglGetProcAddress".as_ptr());
            if !f.is_null() { return Some(std::mem::transmute::<*mut c_void, Gpa>(f)); }
        }
        None
    });
    match gpa { Some(f) => unsafe { f(name.as_ptr()) }, None => std::ptr::null_mut() }
}

/// mpv drawing into OpenGL. Create, use and drop it on the thread that owns the GL context
/// (Slint's UI thread, inside its rendering notifier).
pub struct Renderer { ctx: *mut mpv_render_context, _cb: Option<Box<Box<dyn Fn() + Send + Sync>>> }

impl Renderer {
    /// `loader` looks up OpenGL functions (from Slint's `GraphicsAPI::NativeOpenGL`).
    pub fn new(mpv: &Mpv, loader: &dyn Fn(&CStr) -> *const c_void) -> anyhow::Result<Self> {
        // The loader is only valid during this call; it is used here, then EGL takes over.
        let erased: *const (dyn Fn(&CStr) -> *const c_void + '_) = loader;
        LOADER.with(|l| l.set(Some(unsafe { std::mem::transmute::<*const (dyn Fn(&CStr) -> *const c_void + '_), *const (dyn Fn(&CStr) -> *const c_void + 'static)>(erased) })));
        let api = c"opengl";
        let mut init = GlInit { get_proc_address: Some(get_proc), ctx: std::ptr::null_mut() };
        let mut params = [
            RenderParam { ty: RENDER_API_TYPE, data: api.as_ptr() as *mut c_void },
            RenderParam { ty: RENDER_OPENGL_INIT, data: &mut init as *mut GlInit as *mut c_void },
            RenderParam { ty: 0, data: std::ptr::null_mut() },
        ];
        let mut ctx = std::ptr::null_mut();
        let r = unsafe { mpv_render_context_create(&mut ctx, mpv.h, params.as_mut_ptr()) };
        LOADER.with(|l| l.set(None));
        check(r)?;
        Ok(Renderer { ctx, _cb: None })
    }

    /// Called (from mpv's thread) whenever there is a new frame to draw.
    pub fn on_update(&mut self, f: impl Fn() + Send + Sync + 'static) {
        unsafe extern "C" fn tramp(p: *mut c_void) { let f = &*(p as *const Box<dyn Fn() + Send + Sync>); f(); }
        let b: Box<Box<dyn Fn() + Send + Sync>> = Box::new(Box::new(f));
        let p = &*b as *const Box<dyn Fn() + Send + Sync> as *mut c_void;
        unsafe { mpv_render_context_set_update_callback(self.ctx, Some(tramp), p) };
        self._cb = Some(b);
    }

    /// Draws the current frame into framebuffer `fbo` (w×h pixels). `flip` = origin at the bottom.
    pub fn render(&self, fbo: i32, w: i32, h: i32, flip: bool) -> anyhow::Result<()> {
        let mut f = GlFbo { fbo, w, h, internal_format: 0 };
        let mut flip_y: c_int = flip as c_int;
        // Don't let mpv block the UI thread waiting for the frame's display time.
        let mut block: c_int = 0;
        let mut params = [
            RenderParam { ty: RENDER_OPENGL_FBO, data: &mut f as *mut GlFbo as *mut c_void },
            RenderParam { ty: RENDER_FLIP_Y, data: &mut flip_y as *mut c_int as *mut c_void },
            RenderParam { ty: 12, data: &mut block as *mut c_int as *mut c_void }, // BLOCK_FOR_TARGET_TIME
            RenderParam { ty: 0, data: std::ptr::null_mut() },
        ];
        check(unsafe { mpv_render_context_render(self.ctx, params.as_mut_ptr()) })
    }

    pub fn swapped(&self) { unsafe { mpv_render_context_report_swap(self.ctx) } }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            mpv_render_context_set_update_callback(self.ctx, None, std::ptr::null_mut());
            mpv_render_context_free(self.ctx);
        }
    }
}

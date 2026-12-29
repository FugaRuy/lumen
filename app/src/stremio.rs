//! Stremio inside Lumen. What you see is Stremio's own web version (web.stremio.com), as it is; `Stremio.java` shows it. On a
//! computer, Stremio is this same site with a program around it that plays the video with mpv. Here Lumen is that program: this file
//! answers what the site asks of it, with the player library Lumen has anyway, and `lumen::stremio` is its "streaming server".
//!
//! The messages are those of Stremio's open programs (github.com/Stremio: stremio-web, useShell.ts; stremio-video, ShellVideo.js;
//! stremio-shell-ng, ipc.rs). Nothing in the site is changed.
//!
//! A web page gets to say what mpv does here, so only what playing a video needs is passed on: `allowed` and `address`.

use crate::mpv::{Event, Mpv};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicBool, AtomicI64, Ordering}, Arc};
use std::time::{Duration, Instant};

/// What the player tells the window around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Is { Nothing = 0, Playing = 1, Paused = 2 }

type Out = Box<dyn Fn(String) + Send + Sync>;
type Told = Box<dyn Fn(Is) + Send + Sync>;
pub struct Shell { mpv: Arc<Mpv>, out: Out, told: Told, is: Mutex<Is>, load: AtomicI64, ready: AtomicBool, closed: AtomicBool, waiting: Mutex<Option<Vec<String>>>, surface: AtomicBool, pip: AtomicBool }

/// Stremio's own computer app, whose messages these are.
const LIKE: &str = "5.0.0-lumen";

fn signal(name: &str, v: Value) -> String { json!({ "id": 1, "object": "transport", "type": 1, "args": [name, v] }).to_string() }
/// What this program can do.
fn hello() -> String {
    let p = |k: &str, v: &str| json!(["", k, "", v]);
    json!({ "id": 0, "object": "transport", "type": 3, "data": { "transport": {
        "properties": [[], p("shellVersion", LIKE), p("gpuVideoProcessing", "false"), p("cacheDirectoryPicker", "false"), p("streamingServerUrl", &format!("http://127.0.0.1:{}", lumen::stremio::PORT)),
            p("nativeInterfaceScale", "false"), p("pictureInPicture", "true"), p("nativeAssSubtitles", "true"), p("audioPassthrough", "false")],
        "signals": [], "methods": [["onEvent", ""]] } } }).to_string()
}

/// What a page may change about the player, and what it becomes. None: not that.
fn allowed(name: &str, v: &Value) -> Option<String> {
    let text = match v { Value::Bool(b) => if *b { "yes" } else { "no" }.to_string(), Value::String(s) => s.clone(), Value::Number(n) => n.to_string(), _ => return None };
    Some(match name {
        "pause" | "time-pos" | "mute" | "volume" | "speed" | "aid" | "vid" | "sid" | "audio-delay" | "keepaspect" | "panscan" | "force-media-title"
        | "sub-scale" | "sub-pos" | "sub-delay" | "sub-color" | "sub-back-color" | "sub-border-color" | "sub-bold" | "sub-ass-override" | "sub-ass-force-margins" => text,
        // (on or off: which way is this phone's matter)
        "hwdec" => if text == "no" { text } else { if cfg!(target_os = "android") { crate::player::DECODING[0].0 } else { "auto-copy-safe" }.into() },
        _ => return None,
    })
}
/// A video on the web, or from our own part for torrents. Not a file of the phone's, and none of mpv's special addresses.
fn address(u: &str) -> bool { ["http://", "https://", "rtmp://", "rtmps://", "rtsp://"].iter().any(|s| u.to_ascii_lowercase().starts_with(s)) }

/// "mpv v0.40.0-1" → (0, 40)
fn version(v: &str) -> (u32, u32) { let mut n = v.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()); (n.next().unwrap_or(0), n.next().unwrap_or(0)) }
/// The page writes "loadfile" for the mpv it thinks it has. Since 0.38 there's a number before the options.
fn loading(args: &[String], mpv: (u32, u32)) -> Vec<String> {
    let opts = args.iter().skip(3).find(|a| a.contains('=')).cloned();
    let mut l = vec!["loadfile".to_string(), args[1].clone(), "replace".into()];
    // (only where to begin)
    if let Some(o) = opts.filter(|o| o.strip_prefix("start=").is_some_and(|n| n.trim_start_matches('+').chars().all(|c| c.is_ascii_digit() || c == '.'))) { if mpv >= (0, 38) { l.push("-1".into()); } l.push(o); }
    l
}

impl Shell {
    pub fn new(opts: &[(&str, &str)], out: Out, told: Told) -> anyhow::Result<Arc<Self>> {
        let mpv = Arc::new(Mpv::new(opts)?);
        let s = Arc::new(Self { mpv, out, told, is: Mutex::new(Is::Nothing), load: AtomicI64::new(0), ready: AtomicBool::new(false), closed: AtomicBool::new(false), waiting: Mutex::new(None), surface: AtomicBool::new(!cfg!(target_os = "android")), pip: AtomicBool::new(false) });
        let t = s.clone();
        std::thread::Builder::new().name("stremio".into()).spawn(move || t.events())?;
        Ok(s)
    }
    pub fn mpv(&self) -> &Mpv { &self.mpv }
    fn say(&self, name: &str, v: Value) { (self.out)(signal(name, v)); }
    fn now(&self, is: Is) { let mut i = self.is.lock(); if *i != is { *i = is; drop(i); (self.told)(is); } }

    /// Something the page says.
    pub fn hear(&self, text: &str) {
        let Ok(m) = serde_json::from_str::<Value>(text) else { return };
        if m["type"] == 3 { eprintln!("stremio: hello"); (self.out)(hello()); return; }
        let (what, a) = (m["args"][0].as_str().unwrap_or(""), &m["args"][1]);
        let list = || -> Vec<String> { a.as_array().into_iter().flatten().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect() };
        match what {
            "mpv-observe-prop" => if let Some(n) = a.as_str() { self.mpv.observe(n); },
            "mpv-set-prop" => {
                let n = a[0].as_str().unwrap_or("");
                let Some(v) = allowed(n, &a[1]) else { return };
                if let Err(e) = self.mpv.set(n, &v) { eprintln!("stremio: {n}={v}: {e}"); }
            }
            "mpv-command" => {
                let l = list();
                match l.first().map(String::as_str) {
                    Some("loadfile") if l.len() > 1 && address(&l[1]) => {
                        // A new video before the last one is really gone: the same, one number on.
                        eprintln!("stremio: opens a video from {}{}", l[1].split('/').nth(2).unwrap_or("?"), if self.surface.load(Ordering::SeqCst) { "" } else { ", as soon as there's a place for the picture" });
                        let n = self.load.fetch_add(1, Ordering::SeqCst) + 1;
                        self.ready.store(false, Ordering::SeqCst);
                        self.say("mpv-event-video-ready", json!({ "loadId": n, "ready": false }));
                        let v = loading(&l, version(&self.mpv.get_string("mpv-version").unwrap_or_default()));
                        self.now(Is::Playing); // (the picture's place is made)
                        if self.surface.load(Ordering::SeqCst) { self.run(&v); } else { *self.waiting.lock() = Some(v); }
                    }
                    Some("loadfile") => self.say("mpv-event-ended", json!({ "reason": "error", "error": { "message": "Lumen can't play this kind of address", "critical": true } })),
                    Some("stop") => { *self.waiting.lock() = None; self.run(&l[..1]); self.now(Is::Nothing); }
                    Some("sub-add" | "audio-add") if l.len() > 1 && address(&l[1]) => self.run(&l),
                    Some("sub-remove" | "audio-remove" | "seek" | "frame-step" | "frame-back-step") => self.run(&l),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    fn run(&self, l: &[String]) { self.mpv.command_async(&l.iter().map(String::as_str).collect::<Vec<_>>()); }

    /// The place for the picture is there (Android: a surface), or gone.
    pub fn place(&self, there: bool) { self.surface.store(there, Ordering::SeqCst); if there { if let Some(v) = self.waiting.lock().take() { self.run(&v); } } }
    pub fn pause(&self, on: bool) { let _ = self.mpv.set("pause", if on { "yes" } else { "no" }); }
    pub fn small(&self, on: bool) { self.pip.store(on, Ordering::Relaxed); self.say("win-pip-changed", json!({ "enabled": on })); }
    pub fn full(&self, on: bool) { self.say("win-visibility-changed", json!({ "visible": true, "visibility": 1, "isFullscreen": on })); }
    /// A link to an add-on (stremio://…) or a torrent.
    pub fn link(&self, u: &str) { self.say("open-media", json!(u)); }
    pub fn key(&self, k: &str) { self.say("media-key", json!(k)); }
    pub fn close(&self) { self.closed.store(true, Ordering::SeqCst); self.mpv.wake(); }

    fn events(&self) {
        // The page draws the time once a second: no need to tell it sixty times.
        let mut clock = Instant::now() - Duration::from_secs(1);
        let mut last: Option<f64> = None;
        while !self.closed.load(Ordering::SeqCst) {
            match self.mpv.next_event(1.0) {
                Some(Event::Changed { name, value }) => {
                    if value.is_null() { continue; }
                    if name == "time-pos" {
                        let t = value.as_f64();
                        let jump = matches!((t, last), (Some(a), Some(b)) if (a - b).abs() > 1.0);
                        if !jump && clock.elapsed() < Duration::from_millis(230) { last = t; continue; }
                        clock = Instant::now();
                        last = t;
                    }
                    if name == "pause" && *self.is.lock() != Is::Nothing { self.now(if value == true { Is::Paused } else { Is::Playing }); }
                    // "auto": not chosen yet
                    if matches!(name.as_str(), "aid" | "sid" | "vid") && value == "auto" { continue; }
                    self.say("mpv-prop-change", json!({ "name": name, "data": value }));
                }
                Some(Event::PlaybackRestart) => if !self.ready.swap(true, Ordering::SeqCst) { eprintln!("stremio: plays, picture by {} on {}, sound through {}", self.mpv.get_string("hwdec-current").unwrap_or_default(), self.mpv.get_string("current-vo").unwrap_or_default(), self.mpv.get_string("current-ao").unwrap_or_default()); self.say("mpv-event-video-ready", json!({ "loadId": self.load.load(Ordering::SeqCst), "ready": true })); },
                Some(Event::EndFile { reason, error }) => {
                    let why = match reason { 0 => "eof", 2 => "stop", 3 => "quit", 4 => "error", 5 => "redirect", _ => "other" };
                    let mut v = json!({ "reason": why });
                    if reason == 4 { let e = error.unwrap_or_default(); eprintln!("stremio: {e}"); v["error"] = json!({ "message": lumen::words::once(&e.replace("mpv: ", "")), "critical": true }); }
                    self.say("mpv-event-ended", v);
                }
                Some(Event::Shutdown) => break,
                _ => {}
            }
        }
    }
}

/// Stremio's own picture, for its panel (hub.rs): the one its site gives to phones that put it on their home screen.
pub fn icon() -> Option<std::path::PathBuf> { let p = crate::ENGINE.get()?.app.data.join("stremio.png"); p.exists().then_some(p) }
pub async fn get_icon(site: &str) -> anyhow::Result<()> {
    let Some(e) = crate::ENGINE.get() else { return Ok(()) };
    let to = e.app.data.join("stremio.png");
    if to.exists() { return Ok(()); }
    let m: Value = serde_json::from_slice(&e.app.http.get(format!("{site}/manifest.json")).send().await?.error_for_status()?.bytes().await?)?;
    let size = |i: &Value| i["sizes"].as_str().and_then(|s| s.split('x').next()?.parse::<u32>().ok()).unwrap_or(0);
    let best = m["icons"].as_array().into_iter().flatten().filter(|i| i["purpose"].as_str().is_none_or(|p| p.contains("any")) && size(i) <= 1024).max_by_key(|i| size(i)).and_then(|i| i["src"].as_str()).ok_or_else(|| anyhow::anyhow!("no picture"))?;
    let u = if best.starts_with("https://") { best.to_string() } else { format!("{site}/{}", best.trim_start_matches("./").trim_start_matches('/')) };
    let b = e.app.http.get(u).send().await?.error_for_status()?.bytes().await?;
    if b.len() < 2 << 20 && image::load_from_memory(&b).is_ok() { std::fs::write(&to, &b)?; }
    Ok(())
}

/// How the player starts. (`vo` is set when there's a place for the picture.)
fn options() -> Vec<(&'static str, &'static str)> {
    let android = cfg!(target_os = "android");
    vec![
        ("profile", "fast"),
        ("vo", "null"), ("gpu-context", if android { "android" } else { "auto" }), ("opengl-es", if android { "yes" } else { "auto" }),
        ("hwdec", if android { crate::player::DECODING[0].0 } else { "auto-copy-safe" }),
        ("ao", if android { crate::player::SOUND[0] } else { "null" }),
        ("idle", "yes"), ("ytdl", "no"), ("osc", "no"), ("osd-level", "0"), ("input-default-bindings", "no"), ("load-scripts", "no"),
        ("keep-open", "no"), ("volume-max", "200"),
        ("cache", "yes"), ("demuxer-max-bytes", "96MiB"), ("demuxer-max-back-bytes", "32MiB"), ("demuxer-readahead-secs", "60"), ("cache-pause-wait", "2.5"),
        // (a torrent nobody answers for yet)
        ("network-timeout", "120"),
        ("sub-auto", "no"), ("sub-font-size", "44"), ("sub-border-size", "2.5"),
        ("msg-level", "all=warn"),
    ]
}

/// For tests on a computer: the same thing, with a browser in place of the window. POST /hear is what the page says; GET /out gives
/// what's said to it since the last time.
#[cfg(not(target_os = "android"))]
pub fn for_tests(data: std::path::PathBuf) -> anyhow::Result<()> {
    use std::io::{BufRead, BufReader, Read, Write};
    let engine = crate::rt().block_on(crate::start_engine(data))?;
    crate::rt().block_on(lumen::stremio::start(&engine.app))?;
    let said: Arc<Mutex<Vec<String>>> = Default::default();
    let (a, b) = (said.clone(), said.clone());
    let s = Shell::new(&options(), Box::new(move |t| a.lock().push(t)), Box::new(move |i| b.lock().push(json!({ "window": i as i32 }).to_string())))?;
    println!("ready");
    for c in std::net::TcpListener::bind("127.0.0.1:11999")?.incoming().flatten() {
        let (s, said) = (s.clone(), said.clone());
        std::thread::spawn(move || {
            let mut r = BufReader::new(c);
            let (mut line, mut len) = (String::new(), 0usize);
            if r.read_line(&mut line).is_err() { return; }
            loop { let mut h = String::new(); if r.read_line(&mut h).unwrap_or(0) < 3 { break; } if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") { len = n.trim().parse().unwrap_or(0); } }
            let mut body = vec![0u8; len];
            let _ = r.read_exact(&mut body);
            let text = String::from_utf8_lossy(&body).into_owned();
            let answer = if line.starts_with("POST /hear") { s.hear(&text); "[]".to_string() }
                else if line.starts_with("GET /get/") { json!(s.mpv.get_string(line[9..].split(' ').next().unwrap_or(""))).to_string() }
                else { json!(std::mem::take(&mut *said.lock())).to_string() };
            let _ = write!(r.get_mut(), "HTTP/1.1 200 OK\r\naccess-control-allow-origin: *\r\naccess-control-allow-private-network: true\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}", answer.len());
        });
    }
    Ok(())
}

/// Only on Android: called by Stremio.java.
#[cfg(target_os = "android")]
mod window {
    use super::*;
    use jni::{objects::{GlobalRef, JClass, JObject, JString, JValue}, sys::{jboolean, jint}, JNIEnv, JavaVM};
    /// What the window asks, one after another, on a thread of its own: mpv can take a while (a chip that starts, a picture that's let go), and the thread
    /// of the windows is the whole app's.
    /// It has the surface mpv draws on too: mpv has only its address, so it has to stay as long as mpv uses it.
    type Ask = Box<dyn FnOnce(&Shell, &mut Option<GlobalRef>) + Send>;
    static LINE: Mutex<Option<std::sync::mpsc::Sender<Ask>>> = parking_lot::const_mutex(None);
    fn with(f: impl FnOnce(&Shell, &mut Option<GlobalRef>) + Send + 'static) { if let Some(l) = LINE.lock().as_ref() { let _ = l.send(Box::new(f)); } }

    fn call(vm: &JavaVM, class: &GlobalRef, name: &str, sig: &str, f: impl for<'a> FnOnce(&mut JNIEnv<'a>) -> jni::errors::Result<Vec<jni::objects::JValueOwned<'a>>>) {
        let Ok(mut env) = vm.attach_current_thread() else { return };
        let _ = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
            let a = f(env)?;
            let a: Vec<JValue> = a.iter().map(|x| x.borrow()).collect();
            let c: &JClass = class.as_obj().into();
            env.call_static_method(c, name, sig, &a)?;
            if env.exception_check()? { env.exception_describe()?; env.exception_clear()?; }
            Ok(())
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Stremio_begin<'a>(env: JNIEnv<'a>, class: JClass<'a>) -> jboolean {
        crate::jvm::give_ffmpeg_java_vm();
        let (Ok(vm), Ok(vm2), Ok(c)) = (env.get_java_vm(), env.get_java_vm(), env.new_global_ref(&class)) else { return 0 };
        let c2 = c.clone();
        let out: Out = Box::new(move |s| call(&vm, &c, "post", "(Ljava/lang/String;)V", |env| Ok(vec![JObject::from(env.new_string(s)?).into()])));
        let told: Told = Box::new(move |i| call(&vm2, &c2, "now", "(I)V", |_| Ok(vec![(i as jint).into()])));
        let mut o = options();
        let log = crate::jvm::test_switch("debug.lumen.mpvlog").unwrap_or_default();
        let log = format!("{log}-stremio");
        if log.starts_with('/') { o.push(("log-file", log.as_str())); }
        match Shell::new(&o, out, told) {
            Ok(s) => {
                let (to, asked) = std::sync::mpsc::channel::<Ask>();
                if std::thread::Builder::new().name("stremio asks".into()).spawn(move || { let mut place = None; for f in asked { f(&s, &mut place); } s.close(); }).is_err() { return 0; }
                // (one that was still there ends with this)
                *LINE.lock() = Some(to);
            }
            Err(e) => { eprintln!("stremio: {e:#}"); return 0; }
        }
        // Songs in Lumen stop where they are, and torrents can be asked for.
        crate::in_window(|ui| { crate::music::pause(); crate::player::pause_if_open(ui); });
        if let Some(e) = crate::ENGINE.get().cloned() { crate::rt().spawn(async move { if let Err(x) = lumen::stremio::start(&e.app).await { eprintln!("stremio: its part for torrents: {x}"); } if let Err(x) = get_icon(&crate::jvm::test_switch("debug.lumen.stremio").unwrap_or_else(|| "https://web.stremio.com".into())).await { eprintln!("stremio: its picture: {x}"); } }); }
        1
    }
    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Stremio_hear<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, text: JString<'a>) { if let Ok(t) = env.get_string(&text) { let t: String = t.into(); with(move |s, _| s.hear(&t)); } }
    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Stremio_tell<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, what: JString<'a>, more: JString<'a>) {
        let (Ok(w), Ok(m)) = (env.get_string(&what).map(String::from), env.get_string(&more).map(String::from)) else { return };
        with(move |s, _| match w.as_str() { "pause" => s.pause(true), "play" => s.pause(false), "small" => s.small(m == "1"), "full" => s.full(m == "1"), "link" => s.link(&m), "key" => s.key(&m), _ => {} });
    }
    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Stremio_place<'a>(env: JNIEnv<'a>, _c: JClass<'a>, surface: JObject<'a>, w: jint, h: jint) {
        if surface.is_null() {
            // Android takes the surface away when this returns, so mpv lets go of it first. (Not for ever: without its surface it lets go by itself.)
            let (done, gone) = std::sync::mpsc::channel();
            let t = Instant::now();
            with(move |s, place| {
                let m = s.mpv();
                s.place(false);
                let _ = m.set("vo", "null"); let _ = m.set("force-window", "no"); let _ = m.set("wid", "0");
                *place = None;
                let _ = done.send(());
            });
            let late = matches!(gone.recv_timeout(Duration::from_millis(1500)), Err(std::sync::mpsc::RecvTimeoutError::Timeout));
            eprintln!("stremio: no place for the picture{} after {} ms", if late { ", and it hasn't let go" } else { "" }, t.elapsed().as_millis());
            return;
        }
        let Ok(g) = env.new_global_ref(&surface) else { return };
        with(move |s, place| {
            let m = s.mpv();
            if place.is_none() {
                let _ = m.set("wid", &(g.as_obj().as_raw() as usize as i64).to_string());
                *place = Some(g);
                let _ = m.set("force-window", "yes");
                let _ = m.set("vo", "gpu");
            }
            let _ = m.set("android-surface-size", &format!("{w}x{h}"));
            eprintln!("stremio: a place for the picture, {w}x{h}");
            s.place(true);
        });
    }
    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Stremio_test<'a>(env: JNIEnv<'a>, _c: JClass<'a>) -> jni::sys::jstring { env.new_string(crate::jvm::test_switch("debug.lumen.stremio").unwrap_or_default()).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut()) }
    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Stremio_end<'a>(_env: JNIEnv<'a>, _c: JClass<'a>) {
        // (its thread does what was still asked, and then closes the player)
        *LINE.lock() = None;
        lumen::stremio::stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_page_cant_do_everything() {
        assert_eq!(allowed("pause", &json!(true)), Some("yes".into()));
        assert_eq!(allowed("time-pos", &json!(12.5)), Some("12.5".into()));
        for n in ["vo", "script-opts", "stream-record", "log-file", "input-ipc-server", "osc", "vf"] { assert_eq!(allowed(n, &json!("x")), None, "{n}"); }
        for u in ["file:///sdcard/x", "/data/x", "edl://x", "fd://3", "memory://x", "content://x", "lavf://x"] { assert!(!address(u), "{u}"); }
        assert!(address("http://127.0.0.1:11470/aa/0") && address("HTTPS://a.example/v.mkv"));
    }
    #[test]
    fn where_to_begin() {
        let l = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!((version("mpv v0.40.0-12-gabc"), version("0.37.0"), version("mpv")), ((0, 40), (0, 37), (0, 0)));
        assert_eq!(loading(&l(&["loadfile", "http://a", "replace", "start=+12"]), (0, 40)), l(&["loadfile", "http://a", "replace", "-1", "start=+12"]));
        assert_eq!(loading(&l(&["loadfile", "http://a", "replace", "-1", "start=+12"]), (0, 37)), l(&["loadfile", "http://a", "replace", "start=+12"]));
        assert_eq!(loading(&l(&["loadfile", "http://a"]), (0, 40)), l(&["loadfile", "http://a", "replace"]));
        assert_eq!(loading(&l(&["loadfile", "http://a", "replace", "-1", "start=1,script=/x"]), (0, 40)), l(&["loadfile", "http://a", "replace"]));
    }
}

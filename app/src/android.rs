//! Android entry point. Android starts the app here (NativeActivity → `android_main`); there is
//! no Java activity. Before the engine starts, its tools are made ready: Python (for yt-dlp and
//! gallery-dl) and ffmpeg ship packed inside the app and are unpacked once per app version.

use crate::jvm::{app_version, media_dir, native_dir, unpack};
use slint::android::AndroidApp;
use std::io::Read;
use std::path::{Path, PathBuf};

#[no_mangle]
fn android_main(app: AndroidApp) {
    log_output();
    log("Lumen starting");
    crate::jvm::set_activity(app.activity_as_ptr());
    let _ = crate::smooth::APP.set(app.clone());
    crate::jvm::quick_touch();
    slint::android::init_with_event_listener(app.clone(), |e| {
        use slint::android::android_activity::{MainEvent, PollEvent};
        match e {
            PollEvent::Main(MainEvent::InputAvailable) => crate::smooth::moving(),
            PollEvent::Main(MainEvent::Stop) => { crate::smooth::went(true); crate::space::left(); crate::again::left(); lighter(); }
            PollEvent::Main(MainEvent::Start) => { crate::smooth::went(false); crate::space::returned(); crate::again::returned(); crate::in_window(|ui| { crate::size::apply(ui); crate::hub::returned(ui); }); }
            PollEvent::Main(MainEvent::ConfigChanged { .. } | MainEvent::GainedFocus) => crate::in_window(crate::size::apply),   // (its text size, in a split screen)
            PollEvent::Main(MainEvent::LowMemory) => lighter(),
            _ => {}
        }
    }).expect("Slint Android backend");
    // (the phone test's own YouTube)
    if let Some(u) = crate::jvm::test_switch("debug.lumen.ytapi") { for k in ["LUMEN_YT_API", "LUMEN_SB_API"] { std::env::set_var(k, &u); } }
    let files = app.internal_data_path().unwrap_or_else(|| "/data/local/tmp/lumen".into());
    // Sources made for Mihon: started when one is needed.
    let cache = files.parent().unwrap_or(&files).join("cache");
    lumen::ext::set_host(lumen::ext::Host { socket: cache.join("sources.sock"), start: Box::new(crate::jvm::sources_start), stop: Box::new(crate::jvm::sources_stop) });
    match prepare(&app, &files) {
        Ok(()) => {}
        Err(e) => log(&format!("tools not ready: {e:#}")), // the app still opens; downloads say what's missing
    }
    crate::jvm::ask_notifications();
    let started = std::time::Instant::now();
    crate::jvm::watch_shaking(std::fs::read(files.join("lumen/app-settings.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_none_or(|v| v["shake"] != false));
    match std::panic::catch_unwind(|| crate::run(files.join("lumen"))) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => log(&format!("Lumen stopped: {e:#}")),
        // A screen failed. Rather than just disappearing, Lumen opens again and says so (unless that's what fails).
        Err(_) => {
            log("Lumen failed (Settings → About → Last problem)");
            if started.elapsed().as_secs() > 20 { let _ = std::fs::write(files.join("lumen").join("reopened"), ""); crate::jvm::restart(); }
        }
    }
}

/// Not on the screen, or the phone runs short of memory: what can be read again is let go. Android closes the biggest
/// apps first, and Lumen has to stay open (a queue, a page you were on).
fn lighter() {
    crate::images::let_go();
    extern "C" { fn mallopt(what: i32, value: i32) -> i32; }
    // (M_PURGE: memory that's free again goes back to the phone. On its own thread: it can take a moment.)
    std::thread::spawn(|| unsafe { mallopt(-101, 0); });
}

/// Everything printed (the engine's messages, mpv's warnings) goes to the phone's log too.
fn log_output() {
    let mut fds = [0i32; 2];
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 { return; }
        libc::dup2(fds[1], 1);
        libc::dup2(fds[1], 2);
    }
    let read = fds[0];
    std::thread::Builder::new().name("log".into()).spawn(move || {
        use std::io::BufRead;
        let f = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(read) };
        for line in std::io::BufReader::new(f).lines().map_while(Result::ok) { log(&line); crate::report::heard(&line); }
    }).ok();
}

/// Messages go to the phone's log (`adb logcat -s Lumen`).
pub fn log(msg: &str) {
    #[link(name = "log")]
    extern "C" { fn __android_log_write(prio: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32; }
    let tag = std::ffi::CString::new("Lumen").unwrap();
    let text = std::ffi::CString::new(msg.replace('\0', " ")).unwrap();
    unsafe { __android_log_write(4, tag.as_ptr(), text.as_ptr()); }
}

/// Unpacks the tools (when the app is new or updated) and tells the engine where they are.
fn prepare(app: &AndroidApp, files: &Path) -> anyhow::Result<()> {
    let native = native_dir()?;
    let base = files.parent().unwrap_or(files).to_path_buf(); // /data/user/0/<app>
    let tools = base.join("no_backup").join("tools");
    let cache = base.join("cache");
    let data = files.join("lumen");
    let media = media_dir().unwrap_or_else(|_| files.join("media"));
    for d in [&tools, &cache, &data, &media] { std::fs::create_dir_all(d)?; }
    let version = app_version();

    // Who to trust on the internet: needed from the start, and only one small file.
    let certs = tools.join("cert.pem");
    if !certs.exists() { let _ = one_file(&native.join("libpython.zip.so"), "usr/etc/tls/cert.pem", &certs); }
    // The rest takes a few seconds, once after installing, and is only for downloading and converting. Lumen is there already
    // while that goes on; what needs a tool waits for it (tools::cmd).
    lumen::tools::unpacking(true);
    let (app, native2) = (app.clone(), native.clone());
    std::thread::Builder::new().name("unpack".into()).spawn(move || {
        crate::smooth::calm(5);
        let from = std::time::Instant::now();
        let r = (|| -> anyhow::Result<()> {
            unpack(&native2.join("libpython.zip.so"), &tools.join("python"))?;
            unpack(&native2.join("libffmpeg.zip.so"), &tools.join("ffmpeg"))?;
            asset(&app, "yt-dlp.pyz", &tools, &version)?;
            asset(&app, "gallery-dl.pyz", &tools, &version)?;
            Ok(())
        })();
        lumen::tools::unpacking(false);
        match r { Ok(()) => log(&format!("tools ready after {} ms", from.elapsed().as_millis())), Err(e) => log(&format!("tools not ready: {e:#}")) } // (downloads say what's missing)
    })?;
    tell_engine(files, &native, &media)
}

fn one_file(zip: &Path, name: &str, to: &Path) -> anyhow::Result<()> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
    let mut b = Vec::new();
    z.by_name(name)?.read_to_end(&mut b)?;
    Ok(lumen::write_whole(&to, b)?)
}

/// Where the tools are, for the engine. Also without a screen (night.rs): they were unpacked when Lumen was last open.
pub fn tell_engine(files: &Path, native: &Path, media: &Path) -> anyhow::Result<()> {
    let base = files.parent().unwrap_or(files).to_path_buf();
    let (tools, cache) = (base.join("no_backup").join("tools"), base.join("cache"));
    let (py, ff, ytdlp, gdl) = (tools.join("python"), tools.join("ffmpeg"), tools.join("yt-dlp.pyz"), tools.join("gallery-dl.pyz"));
    // ffmpeg / ffprobe by their usual names, pointing at the real programs.
    let bin = files.join("bin");
    std::fs::create_dir_all(&bin)?;
    for (name, lib) in [("ffmpeg", "libffmpeg.so"), ("ffprobe", "libffprobe.so")] {
        let link = bin.join(name);
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(native.join(lib), &link)?;
    }

    let path = std::env::var("PATH").unwrap_or_default();
    let set = |k: &str, v: &Path| std::env::set_var(k, v);
    set("LUMEN_MEDIA_DIR", media);
    set("LUMEN_PYTHON", &native.join("libpython.so"));
    set("LUMEN_YTDLP_ZIP", &ytdlp);
    set("LUMEN_GALLERYDL_ZIP", &gdl);
    set("LUMEN_FFMPEG_DIR", &bin);
    set("LUMEN_QJS", &native.join("libqjs.so"));
    set("PYTHONHOME", &py.join("usr"));
    let certs = tools.join("cert.pem");
    set("SSL_CERT_FILE", &if certs.exists() { certs } else { py.join("usr/etc/tls/cert.pem") });
    set("HOME", files);
    set("TMPDIR", &cache);
    std::env::set_var("LD_LIBRARY_PATH", format!("{}:{}", py.join("usr/lib").display(), ff.join("usr/lib").display()));
    std::env::set_var("PATH", format!("{}:{path}", bin.display()));
    Ok(())
}

/// Copies a file from the app's assets (yt-dlp, gallery-dl) once per app version.
fn asset(app: &AndroidApp, name: &str, dir: &Path, version: &str) -> anyhow::Result<PathBuf> {
    let out = dir.join(name);
    let mark = dir.join(format!("{name}.stamp"));
    if out.exists() && std::fs::read_to_string(&mark).ok().as_deref() == Some(version) { return Ok(out); }
    let cname = std::ffi::CString::new(name)?;
    let mut a = app.asset_manager().open(&cname).ok_or_else(|| anyhow::anyhow!("{name} is missing from the app"))?;
    let mut buf = Vec::new();
    a.read_to_end(&mut buf)?;
    std::fs::write(&out, buf)?;
    std::fs::write(mark, version)?;
    Ok(out)
}

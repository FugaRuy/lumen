//! Android system calls made through Java (JNI) and tool unpacking. Compiled on every platform
//! so the desktop build type-checks it; only the Android app calls it.
#![allow(dead_code)]

use jni::objects::{JObject, JObjectArray, JString, JValue};
use jni::JavaVM;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The app's Activity (a global reference Android keeps alive). The context `ndk_context` hands
/// out is the Application, not the Activity, so Activity calls (intents, window, PiP) need this.
/// This is Lumen's own reference: the one from `AndroidApp` ends when the window is closed, while downloads go on in
/// the background and still ask Android things (Wi-Fi, VPN, notifications).
static ACTIVITY: parking_lot::Mutex<Option<jni::objects::GlobalRef>> = parking_lot::Mutex::new(None);

/// Called each time the app's window starts, with `AndroidApp::activity_as_ptr()`.
pub fn set_activity(ptr: *mut std::ffi::c_void) {
    let own = || -> anyhow::Result<jni::objects::GlobalRef> {
        let vm = unsafe { JavaVM::from_raw(ndk_context::android_context().vm().cast()) }?;
        let env = vm.attach_current_thread()?;
        let act = unsafe { JObject::from_raw(ptr.cast()) }; // (only borrowed: a JObject doesn't free anything)
        Ok(env.new_global_ref(&act)?)
    };
    match own() { Ok(r) => *ACTIVITY.lock() = Some(r), Err(e) => eprintln!("activity: {e:#}") }
}

/// Runs `f` with the Java environment and this app's activity. Each call gets its own local
/// reference frame, so calls made over and over from the same long-lived thread don't pile up
/// references.
pub fn with_activity<T>(f: impl FnOnce(&mut jni::JNIEnv, &JObject) -> jni::errors::Result<T>) -> anyhow::Result<T> {
    if !cfg!(target_os = "android") { anyhow::bail!("not on Android"); }
    let Some(activity) = ACTIVITY.lock().clone() else { anyhow::bail!("the activity isn't ready yet") };
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let out = env.with_local_frame(32, |env| {
        let r = f(env, activity.as_obj());
        if env.exception_check().unwrap_or(false) { let _ = env.exception_describe(); let _ = env.exception_clear(); }
        r
    });
    Ok(out?)
}

fn jstring(env: &mut jni::JNIEnv, o: JObject) -> jni::errors::Result<String> {
    Ok(env.get_string(&JString::from(o))?.into())
}

/// Where Android unpacked the app's native files (the tools live there as lib*.so).
pub fn native_dir() -> anyhow::Result<PathBuf> {
    with_activity(|env, act| {
        let ai = env.call_method(act, "getApplicationInfo", "()Landroid/content/pm/ApplicationInfo;", &[])?.l()?;
        let d = env.get_field(&ai, "nativeLibraryDir", "Ljava/lang/String;")?.l()?;
        Ok(PathBuf::from(jstring(env, d)?))
    })
}

/// Android/media/<app>/Lumen — downloads you can see in the Files app.
pub fn media_dir() -> anyhow::Result<PathBuf> {
    with_activity(|env, act| {
        let arr = JObjectArray::from(env.call_method(act, "getExternalMediaDirs", "()[Ljava/io/File;", &[])?.l()?);
        let first = env.get_object_array_element(&arr, 0)?;
        let p = env.call_method(&first, "getAbsolutePath", "()Ljava/lang/String;", &[])?.l()?;
        Ok(PathBuf::from(jstring(env, p)?).join("Lumen"))
    })
}

pub fn app_version() -> String {
    with_activity(|env, act| {
        let pm = env.call_method(act, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let name = env.call_method(act, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
        let info = env.call_method(&pm, "getPackageInfo", "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;", &[JValue::Object(&name), JValue::Int(0)])?.l()?;
        Ok(env.call_method(&info, "getLongVersionCode", "()J", &[])?.j()?)
    }).map(|v| v.to_string()).unwrap_or_default()
}

/// Shows what's being downloaded as a notification, which also keeps it going while you use other apps ("" = nothing
/// any more; see `Sys.working`). false = Android doesn't allow it now.
pub fn working(what: &str) -> bool {
    if !cfg!(target_os = "android") { if let Ok(p) = std::env::var("LUMEN_KEEP") { let _ = std::fs::write(p, what); } return true; } // (what the preview would show)
    with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let t = env.new_string(what)?;
        env.call_static_method(&cls, "working", "(Landroid/app/Activity;Ljava/lang/String;)F", &[JValue::Object(act), JValue::Object(&t)])?.f()
    }).unwrap_or(0.0) > 0.0
}
/// Kinds of video the phone's chip decodes.
pub fn codecs() -> Option<String> { sys_string("codecs") }
pub fn ask_notifications() { sys("askNotifications", "(Landroid/app/Activity;)V", &[]); }

/// Unpacks a bundled zip (python, ffmpeg) when it is new or changed, keeping its symbolic links
/// (libssl.so → libssl.so.3) and never writing outside `dest`.
pub fn unpack(src: &Path, dest: &Path) -> anyhow::Result<()> {
    let meta = std::fs::metadata(src)?;
    let stamp = format!("{}:{:?}", meta.len(), meta.modified().ok());
    let mark = dest.join(".stamp");
    if std::fs::read_to_string(&mark).ok().as_deref() == Some(stamp.as_str()) { return Ok(()); }
    let _ = std::fs::remove_dir_all(dest);
    std::fs::create_dir_all(dest)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(src)?)?;
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        let Some(rel) = e.enclosed_name() else { continue }; // no escaping the folder
        let out = dest.join(rel);
        if e.is_dir() { std::fs::create_dir_all(&out)?; continue; }
        if let Some(p) = out.parent() { std::fs::create_dir_all(p)?; }
        let is_link = e.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000);
        if is_link {
            let mut target = String::new();
            e.read_to_string(&mut target)?;
            let _ = std::fs::remove_file(&out);
            std::os::unix::fs::symlink(target.trim(), &out)?;
            continue;
        }
        let mut f = std::fs::File::create(&out)?;
        std::io::copy(&mut e, &mut f)?;
        if let Some(m) = e.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(m & 0o777 | 0o600));
        }
    }
    std::fs::write(mark, stamp)?;
    Ok(())
}


// ---------------- window & sound (the player) ----------------
// On Android these go to Sys.java (window changes must run on Android's UI thread); elsewhere
// they do nothing (the desktop preview) and the player falls back to mpv's own volume.

fn sys_class<'a>(env: &mut jni::JNIEnv<'a>, act: &JObject) -> jni::errors::Result<jni::objects::JClass<'a>> {
    let cl = env.call_method(act, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
    let name = env.new_string("io.github.fugaruy.lumen.Sys")?;
    Ok(jni::objects::JClass::from(env.call_method(&cl, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?))
}

/// Calls `Sys.<name>(activity, …)`.
fn sys(name: &str, sig: &str, args: &[JValue]) -> Option<jni::objects::JValueOwned<'static>> {
    if !cfg!(target_os = "android") { return None; }
    let r = with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let mut all = vec![JValue::Object(act)];
        all.extend_from_slice(args);
        let v = env.call_static_method(&cls, name, sig, &all)?;
        // primitive results only, so nothing borrows the JNI frame
        Ok(match v { jni::objects::JValueGen::Float(f) => jni::objects::JValueGen::Float(f), _ => jni::objects::JValueGen::Void })
    });
    match r { Ok(v) => Some(v), Err(e) => { eprintln!("Sys.{name}: {e:#}"); None } }
}

/// Calls a `Sys` method that returns a String.
fn sys_string(name: &str) -> Option<String> {
    if !cfg!(target_os = "android") { return None; }
    with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let v = env.call_static_method(&cls, name, "(Landroid/app/Activity;)Ljava/lang/String;", &[JValue::Object(act)])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(v))?.into();
        Ok(s)
    }).ok().filter(|s| !s.trim().is_empty())
}

/// PDFs are drawn by Android (Pdf.java), as pages for the reader. (The preview on a computer uses pdftoppm.)
pub fn draw_pdfs() { let _ = lumen::reader::PDF.set(lumen::reader::PdfPages { count: pdf_pages, page: pdf_page }); let _ = lumen::reader::OTHER_PICTURES.set(other_picture); }
/// A picture Lumen can't read itself (AVIF, HEIC), as a JPEG or PNG.
fn other_picture(b: &[u8]) -> anyhow::Result<Vec<u8>> {
    if cfg!(target_os = "android") {
        let r = with_activity(|env, act| {
            let cls = pdf_class(env, act)?;
            let a = env.byte_array_from_slice(b)?;
            let r = env.call_static_method(&cls, "picture", "([B)[B", &[JValue::Object(&a)])?.l()?;
            if r.is_null() { return Ok(vec![]); }
            env.convert_byte_array(jni::objects::JByteArray::from(r))
        })?;
        if r.is_empty() { anyhow::bail!("this phone doesn't know that kind of picture") } else { Ok(r) }
    } else {
        let f = std::env::temp_dir().join(format!("lumen-pic-{}-{}.avif", std::process::id(), b.len()));
        std::fs::write(&f, b)?;
        let o = std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-i"]).arg(&f).args(["-frames:v", "1", "-vf", "scale='min(3200,iw)':-2", "-c:v", "mjpeg", "-q:v", "2", "-f", "image2pipe", "-"]).output();
        let _ = std::fs::remove_file(&f);
        let o = o?;
        if o.stdout.is_empty() { anyhow::bail!("{}", String::from_utf8_lossy(&o.stderr).trim()) } else { Ok(o.stdout) }
    }
}
fn pdf_class<'a>(env: &mut jni::JNIEnv<'a>, act: &JObject) -> jni::errors::Result<jni::objects::JClass<'a>> {
    let cl = env.call_method(act, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
    let name = env.new_string("io.github.fugaruy.lumen.Pdf")?;
    Ok(jni::objects::JClass::from(env.call_method(&cl, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?))
}
fn pdf_pages(f: &Path) -> anyhow::Result<usize> {
    let n = if cfg!(target_os = "android") {
        with_activity(|env, act| {
            let cls = pdf_class(env, act)?;
            let p = env.new_string(f.to_string_lossy())?;
            env.call_static_method(&cls, "pages", "(Ljava/lang/String;)I", &[JValue::Object(&p)])?.i()
        })?
    } else {
        let o = std::process::Command::new("pdfinfo").arg(f).output()?;
        String::from_utf8_lossy(&o.stdout).lines().find_map(|l| l.strip_prefix("Pages:")).and_then(|n| n.trim().parse().ok()).unwrap_or(-2)
    };
    match n { -1 => anyhow::bail!("This PDF is locked with a password, so Lumen can't open it"), n if n < 1 => anyhow::bail!("This PDF is damaged, or isn't really a PDF"), n => Ok(n as usize) }
}
fn pdf_page(f: &Path, n: usize, wide: u32) -> anyhow::Result<Vec<u8>> {
    if cfg!(target_os = "android") {
        with_activity(|env, act| {
            let cls = pdf_class(env, act)?;
            let p = env.new_string(f.to_string_lossy())?;
            let r = env.call_static_method(&cls, "page", "(Ljava/lang/String;II)[B", &[JValue::Object(&p), JValue::Int(n as i32), JValue::Int(wide as i32)])?.l()?;
            if r.is_null() { return Ok(vec![]); }
            env.convert_byte_array(jni::objects::JByteArray::from(r))
        }).and_then(|b| if b.is_empty() { Err(anyhow::anyhow!("This page can't be shown")) } else { Ok(b) })
    } else {
        let p = (n + 1).to_string();
        let o = std::process::Command::new("pdftoppm").args(["-jpeg", "-f", &p, "-l", &p, "-scale-to-x", &wide.to_string(), "-scale-to-y", "-1"]).arg(f).output()?;
        if o.stdout.is_empty() { anyhow::bail!("This page can't be shown") } else { Ok(o.stdout) }
    }
}

/// Opens Google's sign-in page for YouTube (SignIn.java). (Desktop preview: LUMEN_SIGNIN names a file with cookies.)
pub fn sign_in() -> bool { if cfg!(target_os = "android") { sys("signIn", "(Landroid/app/Activity;)V", &[]).is_some() } else { std::env::var_os("LUMEN_SIGNIN").is_some() } }
/// What came of it: YouTube's cookies, "" = closed without signing in; None = the page is still open.
pub fn signed_in() -> Option<String> {
    if !cfg!(target_os = "android") { let p = std::env::var("LUMEN_SIGNIN").ok()?; let s = std::fs::read_to_string(&p).ok()?; let _ = std::fs::remove_file(p); return Some(s.trim().to_string()); }
    sys_string("signedIn").map(|s| if s == "!" { String::new() } else { s })
}

/// Starts (and later stops) the process that runs sources made for Mihon (android/sources, Link.java).
pub fn sources_start() -> bool { link("start").unwrap_or(false) }
pub fn sources_stop() { let _ = link("stop"); }
fn link(what: &str) -> Option<bool> {
    if !cfg!(target_os = "android") { return Some(true); } // (the preview talks to a pretend one: tests/sources_phone.py)
    with_activity(|env, act| {
        let cl = env.call_method(act, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let name = env.new_string("io.github.fugaruy.lumen.sources.Link")?;
        let cls = jni::objects::JClass::from(env.call_method(&cl, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?);
        let r = env.call_static_method(&cls, what, if what == "start" { "(Landroid/content/Context;)Z" } else { "(Landroid/content/Context;)V" }, &[JValue::Object(act)])?;
        Ok(if what == "start" { r.z()? } else { true })
    }).ok()
}
/// Shows a site's own page, for its "verify you're human" (SiteCheck.kt). (Desktop preview: LUMEN_CHECK names a file.)
pub fn site_check(url: &str) -> bool {
    if !cfg!(target_os = "android") { return std::env::var("LUMEN_CHECK").is_ok_and(|p| std::fs::write(p, url).is_ok()); }
    let _ = std::fs::remove_file(std::env::temp_dir().join("site-checked"));
    sys_text("siteCheck", url);
    true
}
/// It was closed (it leaves a file behind).
pub fn site_checked() -> bool { std::fs::remove_file(if cfg!(target_os = "android") { std::env::temp_dir().join("site-checked") } else { std::path::PathBuf::from(std::env::var("LUMEN_CHECK").map(|p| p + ".done").unwrap_or_default()) }).is_ok() }

/// Text on the clipboard.
pub fn clipboard() -> Option<String> { sys_string("clipboard") }
/// A link another app shared to Lumen (read once).
pub fn shared_link() -> Option<String> { sys_string("sharedLink") }
/// Puts text on the clipboard.
pub fn set_clipboard(text: &str) {
    if !cfg!(target_os = "android") { return; }
    let _ = with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let t = env.new_string(text)?;
        env.call_static_method(&cls, "setClipboard", "(Landroid/app/Activity;Ljava/lang/String;)V", &[JValue::Object(act), JValue::Object(&t)])?;
        Ok(())
    });
}

/// Opens the phone's file picker for `purpose` ("backup", or a section for own files). `picked_files`
/// hands over copies of what was chosen. (Desktop preview: the files named in LUMEN_PICK, one per line.)
pub fn pick_files(purpose: &str, many: bool) {
    // (a backup: the picker opens where Lumen saves them)
    if purpose == "backup" { sys("pickBackup", "(Landroid/app/Activity;)V", &[]); } else { sys("pickFile", "(Landroid/app/Activity;Z)V", &[JValue::Bool(many as u8)]); }
    *PICKING.lock() = Some(purpose.to_string());
}
/// Files another app opened with Lumen are on their way (the same copies as chosen files).
pub fn expect_files() { *PICKING.lock() = Some("open".into()); }
/// A copy of the video or song another app just handed over (when Lumen may not see your videos).
pub fn copy_last() { expect_files(); sys("copyLast", "(Landroid/app/Activity;)V", &[]); }
static PICKING: parking_lot::Mutex<Option<String>> = parking_lot::Mutex::new(None);
pub enum Picked { Copying, Files(String, Vec<PathBuf>), Failed(String) }
pub fn picked_files() -> Option<Picked> {
    let mut picking = PICKING.lock();
    let purpose = picking.clone()?;
    let p = if cfg!(target_os = "android") { sys_string("pickedFile")? } else { std::env::var("LUMEN_PICK").ok()? };
    if p == "~" { return Some(Picked::Copying); }
    *picking = None;
    Some(match p.strip_prefix('!') { Some(e) => Picked::Failed(e.to_string()), None => Picked::Files(purpose, p.lines().map(PathBuf::from).collect()) })
}

/// Asks to see the phone's videos ("video") or music ("music"); `media_answer` tells what was said.
pub fn ask_media(kind: &str) {
    let _ = with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let k = env.new_string(kind)?;
        env.call_static_method(&cls, "askMedia", "(Landroid/app/Activity;Ljava/lang/String;)V", &[JValue::Object(act), JValue::Object(&k)])?;
        Ok(())
    });
}
#[derive(Clone, Copy, PartialEq)]
pub enum May { All, Some, No }
pub fn media_answer() -> Option<May> {
    if !cfg!(target_os = "android") { return Some(match std::env::var("LUMEN_MEDIA_MAY").as_deref() { Ok("some") => May::Some, Ok("no") => May::No, _ => May::All }); }
    match sys("mediaAnswer", "(Landroid/app/Activity;)F", &[])?.f().ok()? as i32 { 1 => Some(May::All), 2 => Some(May::No), 3 => Some(May::Some), _ => None }
}
/// Videos or music on the phone (Desktop preview: under the folder in LUMEN_MEDIA_LIST). Empty when Lumen may not look.
pub fn media_list(kind: &str) -> Vec<PathBuf> {
    if !cfg!(target_os = "android") {
        let Ok(d) = std::env::var("LUMEN_MEDIA_LIST") else { return vec![] };
        let (mut dirs, mut out) = (vec![PathBuf::from(d)], vec![]);
        while let Some(d) = dirs.pop() {
            for p in std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()) {
                let e = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
                if p.is_dir() { dirs.push(p); } else if (if kind == "music" { ["mp3", "flac", "m4a"] } else { ["mp4", "mkv", "webm"] }).contains(&e.as_str()) { out.push(p); }
            }
        }
        out.sort();
        return out;
    }
    with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let k = env.new_string(kind)?;
        let v = env.call_static_method(&cls, "mediaList", "(Landroid/app/Activity;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(act), JValue::Object(&k)])?.l()?;
        jstring(env, v)
    }).map(|s| s.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect()).unwrap_or_default()
}
pub fn app_settings() { sys("appSettings", "(Landroid/app/Activity;)V", &[]); }

/// Saves a copy in Downloads/Lumen (kept when Lumen is uninstalled), in a sub-folder if given; Lumen's
/// earlier file of that name is replaced. Desktop preview: LUMEN_DOWNLOADS.
pub fn save_to_downloads(path: &Path, folder: &str, name: &str) -> anyhow::Result<()> {
    if !cfg!(target_os = "android") {
        let d = PathBuf::from(std::env::var("LUMEN_DOWNLOADS").map_err(|_| anyhow::anyhow!("There's no Downloads folder here"))?);
        let d = d.join(folder);
        std::fs::create_dir_all(&d)?;
        lumen::copy_file(path, &d.join(name))?;
        return Ok(());
    }
    let r = with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let (p, f, n) = (env.new_string(path.to_string_lossy())?, env.new_string(folder)?, env.new_string(name)?);
        let v = env.call_static_method(&cls, "saveToDownloads", "(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(act), JValue::Object(&p), JValue::Object(&f), JValue::Object(&n)])?.l()?;
        jstring(env, v)
    })?;
    match r.strip_prefix('!') { Some(e) => anyhow::bail!("{e}"), None => Ok(()) }
}

/// Closes Lumen and opens it again (Desktop preview: just closes).
pub fn restart() {
    if cfg!(target_os = "android") { sys("restart", "(Landroid/app/Activity;)V", &[]); return; }
    #[cfg(unix)]
    if let Ok(me) = std::env::current_exe() { use std::os::unix::process::CommandExt; eprintln!("{}", std::process::Command::new(me).args(std::env::args_os().skip(1)).exec()); }
    std::process::exit(0);
}

/// Opens a page in the phone's browser.
pub fn open_url(url: &str) {
    if !cfg!(target_os = "android") { return; }
    let _ = with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let u = env.new_string(url)?;
        env.call_static_method(&cls, "openUrl", "(Landroid/app/Activity;Ljava/lang/String;)V", &[JValue::Object(act), JValue::Object(&u)])?;
        Ok(())
    });
}

pub fn immersive(on: bool) { sys("immersive", "(Landroid/app/Activity;Z)V", &[JValue::Bool(on as u8)]); }
pub fn keep_screen_on(on: bool) { sys("keepScreenOn", "(Landroid/app/Activity;Z)V", &[JValue::Bool(on as u8)]); }
pub fn orientation(mode: &str) {
    if !cfg!(target_os = "android") { return; }
    let _ = with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let m = env.new_string(mode)?;
        env.call_static_method(&cls, "orientation", "(Landroid/app/Activity;Ljava/lang/String;)V", &[JValue::Object(act), JValue::Object(&m)])?;
        Ok(())
    });
}
pub fn picture_in_picture(shape: (i32, i32)) { sys("pictureInPicture", "(Landroid/app/Activity;II)V", &[JValue::Int(shape.0), JValue::Int(shape.1)]); }
/// Going to another app turns a video that plays into a small window over it (or not).
pub fn small_window(on: bool, shape: (i32, i32)) { sys("smallWindow", "(Landroid/app/Activity;ZII)V", &[JValue::Bool(on as u8), JValue::Int(shape.0), JValue::Int(shape.1)]); }
/// Desktop preview: while the file in LUMEN_SMALL is there.
pub fn in_small_window() -> bool {
    if !cfg!(target_os = "android") { return std::env::var("LUMEN_SMALL").is_ok_and(|p| Path::new(&p).exists()); }
    sys("inSmallWindow", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).is_some_and(|f| f > 0.5)
}
pub fn charging() -> bool { sys("charging", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).is_some_and(|f| f > 0.5) }
/// How full the battery is, in percent. (Desktop preview: the number in the file LUMEN_BATTERY.)
pub fn battery() -> Option<i32> {
    if !cfg!(target_os = "android") { return Some(std::env::var("LUMEN_BATTERY").ok().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| t.trim().parse().ok()).unwrap_or(47)); }
    sys("battery", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).map(|f| (f * 100.0).round() as i32).filter(|b| *b >= 0)
}
/// For the buttons on headphones and in a car: what plays, and where it is.
pub fn watching_now(title: &str, sub: &str, playing: bool, pos: f64, dur: f64) {
    if !cfg!(target_os = "android") { return; }
    let r = with_activity(|env, act| {
        let cls = app_class(env, act, "Watching")?;
        let (t, s) = (env.new_string(title)?, env.new_string(sub)?);
        env.call_static_method(&cls, "now", "(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;ZJJ)V", &[JValue::Object(act), JValue::Object(&t), JValue::Object(&s), JValue::Bool(playing as u8), JValue::Long((pos * 1000.0) as i64), JValue::Long((dur * 1000.0) as i64)])?;
        Ok(())
    });
    if let Err(e) = r { eprintln!("video buttons: {e:#}"); }
}
pub fn volume() -> Option<f64> { sys("volume", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).map(|f| f as f64) }
/// Is the phone on mobile data (or a hotspot that counts data)? Desktop preview: when the file in LUMEN_METERED exists.
pub fn metered() -> bool {
    if !cfg!(target_os = "android") { return std::env::var("LUMEN_METERED").is_ok_and(|p| Path::new(&p).exists()); }
    sys("metered", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).is_some_and(|f| f > 0.5)
}
/// The internet: 0 = no network, 1 = a network that Android couldn't check, 2 = it works. Desktop preview: 0 when the file
/// in LUMEN_OFFLINE exists.
pub fn online() -> u8 {
    if !cfg!(target_os = "android") { return if std::env::var("LUMEN_OFFLINE").is_ok_and(|p| Path::new(&p).exists()) { 0 } else { 2 }; }
    sys("online", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).map(|f| f as u8).unwrap_or(2)
}
/// The little tick you feel when holding something did something.
/// Touches come as soon as they're measured (patches/android/fingers.rs makes even steps of them).
pub fn quick_touch() { sys("quickTouch", "(Landroid/app/Activity;)V", &[]); }
pub fn felt() { sys("felt", "(Landroid/app/Activity;)V", &[]); }
/// Shaking the phone opens "Something wrong?" (Settings → About).
pub fn watch_shaking(on: bool) { sys("watchShaking", "(Landroid/app/Activity;Z)V", &[JValue::Bool(on as u8)]); }
/// Was the phone just shaken? (read once) Desktop preview: when the file LUMEN_SHAKE is there.
pub fn shaken() -> bool {
    if !cfg!(target_os = "android") { return std::env::var("LUMEN_SHAKE").is_ok_and(|p| std::fs::remove_file(p).is_ok()); }
    sys("shaken", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).is_some_and(|f| f > 0.5)
}
fn sound(name: &str, sig: &str, args: &[JValue]) -> i32 { sys(name, sig, args).and_then(|v| v.f().ok()).unwrap_or(0.0) as i32 }
/// The players' own sound numbers (0 songs, 1 videos), so the phone's effects find them. 0 = none.
pub fn sound_session(who: i32) -> i32 { sound("soundSession", "(Landroid/app/Activity;I)F", &[JValue::Int(who)]) }
/// Loud and soft closer together, by the phone.
pub fn sound_night(who: i32, on: bool) -> bool { sound("soundNight", "(Landroid/app/Activity;II)F", &[JValue::Int(who), JValue::Int(on as i32)]) > 0 }
/// A big room around the sound: 0 (off) to 100.
pub fn sound_room(who: i32, level: i32) -> bool { sound("soundRoom", "(Landroid/app/Activity;II)F", &[JValue::Int(who), JValue::Int(level)]) > 0 }
/// The equalizer: louder or softer per height (60, 230, 910, 3600 and 14000 Hz), in dB.
pub fn sound_tones(who: i32, db: [i32; 5]) -> bool {
    let mut args = vec![JValue::Int(who)];
    args.extend(db.map(JValue::Int));
    sound("soundTones", "(Landroid/app/Activity;IIIIII)F", &args) > 0
}
/// Android's share sheet with some words.
/// Android's share sheet with a file in Downloads/Lumen ("Clips/x.mp4").
pub fn share_saved(file: &str) -> bool { if !cfg!(target_os = "android") { return false; } sys_text("shareSaved", file); true }
pub fn finger_works() -> bool { if !cfg!(target_os = "android") { return std::env::var("LUMEN_FINGER").is_ok(); } sys("fingerWorks", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).is_some_and(|f| f > 0.5) }
/// Asks for a fingerprint; `finger_answer` says how it went, None = still waiting.
pub fn finger_ask() { sys("fingerAsk", "(Landroid/app/Activity;)V", &[]); }
pub fn finger_answer() -> Option<bool> {
    if !cfg!(target_os = "android") { return Some(std::env::var("LUMEN_FINGER").is_ok_and(|v| v == "yes")); }
    match sys("fingerAnswer", "(Landroid/app/Activity;)F", &[])?.f().ok()? as i32 { 1 => Some(true), 2 => Some(false), _ => None }
}
/// No picture of Lumen in the list of recent apps.
pub fn hide_recents(on: bool) { sys("hideRecents", "(Landroid/app/Activity;I)V", &[JValue::Int(on as i32)]); }
pub fn share_text(text: &str) -> bool { if !cfg!(target_os = "android") { return false; } sys_text("shareText", text); true }
/// Android's share sheet with these files. They're saved in Downloads/Lumen/Reports first.
pub fn share_files(files: &[&Path]) -> bool {
    if !cfg!(target_os = "android") { return false; }
    sys_text("share", &files.iter().map(|f| f.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n"));
    true
}
/// The phone wakes Lumen up at this hour to go on with big downloads (-1 = no need).
pub fn wake_at(hour: i32) { sys_text("wakeAt", &hour.to_string()); }
/// The most pictures a second this screen can show.
pub fn refresh_rate() -> u32 { sys_string("refresh").and_then(|s| s.parse().ok()).unwrap_or(if cfg!(target_os = "android") { 0 } else { 60 }) }
/// "1.15|384": how big the text on the phone is, and how wide its short side in dp (size.rs).
pub fn text_size() -> String { sys_string("textSize").or_else(|| std::env::var("LUMEN_TEXT").ok()).unwrap_or_default() }
/// The apps on this phone, a line each: its name for Android, a tab, its name, a tab, "music" when it plays music. (Preview: the file LUMEN_APPS.)
pub fn phone_apps() -> String { if !cfg!(target_os = "android") { return std::env::var("LUMEN_APPS").ok().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default(); } sys_string("phoneApps").unwrap_or_default() }
fn sys_ask(name: &str, with: &str) -> Option<String> {
    with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let t = env.new_string(with)?;
        let o = env.call_static_method(&cls, name, "(Landroid/app/Activity;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(act), JValue::Object(&t)])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(o))?.into();
        Ok(s)
    }).ok()
}
/// Which of these apps are there.
pub fn present(ids: &[String]) -> Vec<String> {
    if !cfg!(target_os = "android") { let l = phone_apps(); return ids.iter().filter(|i| l.lines().any(|l| l.split('\t').next() == Some(i.as_str()))).cloned().collect(); }
    sys_ask("present", &ids.join("\n")).unwrap_or_default().lines().map(String::from).collect()
}
/// An app's icon, as a file. (Preview: the fourth part of its line in LUMEN_APPS.)
pub fn app_icon(id: &str) -> Option<std::path::PathBuf> {
    if !cfg!(target_os = "android") { return phone_apps().lines().find(|l| l.split('\t').next() == Some(id)).and_then(|l| l.split('\t').nth(3)).filter(|p| !p.is_empty()).map(Into::into); }
    // (Stremio in Lumen: the picture its site gives for the home screen, once it was open; stremio.rs)
    if id == "stremio" { return crate::stremio::icon().or_else(|| app_icon("com.stremio.one")); }
    sys_ask("appIcon", id).filter(|p| !p.is_empty()).map(Into::into)
}
/// Opens an app. False: it isn't there (any more).
pub fn open_app(id: &str) -> bool {
    if !cfg!(target_os = "android") {
        let there = phone_apps().lines().any(|l| l.split('\t').next() == Some(id));
        if there { eprintln!("opens {id}"); }
        return there;
    }
    with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let t = env.new_string(id)?;
        env.call_static_method(&cls, "openApp", "(Landroid/app/Activity;Ljava/lang/String;)F", &[JValue::Object(act), JValue::Object(&t)])?.f()
    }).unwrap_or(0.0) > 0.0
}
/// What kind of phone, for a report.
pub fn phone() -> String { sys_string("phone").unwrap_or_else(|| "Preview on a computer".into()) }
/// Shows notifications for new things (JSON from the engine's news::take). Desktop preview: added to the file LUMEN_NEWS.
pub fn show_news(news: &str) {
    if !cfg!(target_os = "android") {
        if let Ok(p) = std::env::var("LUMEN_NEWS") { let _ = std::fs::OpenOptions::new().create(true).append(true).open(p).and_then(|mut f| std::io::Write::write_all(&mut f, format!("{news}\n").as_bytes())); }
        return;
    }
    sys_text("news", news);
}
/// Downloads that are ready while you're somewhere else (card::ready). Desktop preview: the file LUMEN_READY.
pub fn downloaded(what: &str) {
    if !cfg!(target_os = "android") { if let Ok(p) = std::env::var("LUMEN_READY") { let _ = std::fs::write(p, what); } return; }
    sys_text("downloaded", what);
}
/// Where the tapped notification goes (read once). Desktop preview: the text in the file LUMEN_TAP.
pub fn news_tap() -> Option<String> {
    if !cfg!(target_os = "android") { let p = std::env::var("LUMEN_TAP").ok()?; let s = std::fs::read_to_string(&p).ok()?; let _ = std::fs::remove_file(p); return Some(s); }
    let s = sys_string("newsTap")?;
    // (another app can't send Lumen anywhere; the test on the emulator can, with the switch only a computer on the cable can set)
    match s.strip_prefix('?') { None => Some(s), Some(t) if test_switch("debug.lumen.open").is_some() => Some(t.into()), Some(_) => None }
}
/// The phone looks for new things every this many hours, also while Lumen is closed (0 = off).
pub fn schedule_check(hours: u32) { sys_text("scheduleCheck", &hours.to_string()); }
/// Does the phone let Lumen show notifications?
pub fn notify_allowed() -> bool { sys("notifyAllowed", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).is_none_or(|f| f > 0.5) }
/// Android closed Lumen in the background, and now it's opened again. (Preview: LUMEN_AGAIN.)
pub fn came_back() -> bool { if !cfg!(target_os = "android") { return std::env::var("LUMEN_AGAIN").is_ok(); } sys("cameBack", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).is_some_and(|f| f > 0.5) }
/// Android's page with Lumen's notification settings.
pub fn notify_settings() { sys("notifySettings", "(Landroid/app/Activity;)V", &[]); }

/// Calls a `Sys` method that takes a String.
fn sys_text(name: &str, text: &str) {
    if !cfg!(target_os = "android") { return; }
    let r = with_activity(|env, act| {
        let cls = sys_class(env, act)?;
        let t = env.new_string(text)?;
        env.call_static_method(&cls, name, "(Landroid/app/Activity;Ljava/lang/String;)V", &[JValue::Object(act), JValue::Object(&t)])?;
        Ok(())
    });
    if let Err(e) = r { eprintln!("Sys.{name}: {e:#}"); }
}

/// The VPN Lumen's traffic goes through, if one is connected: its adapter and Android's handle for its network.
/// (Desktop preview: LUMEN_VPN names a file holding "adapter" or "adapter handle".)
pub fn vpn() -> Option<(String, u64)> {
    let s = if cfg!(target_os = "android") { sys_string("vpn") } else { std::env::var("LUMEN_VPN").ok().and_then(|p| std::fs::read_to_string(p).ok()) }?;
    let mut p = s.split_whitespace();
    Some((p.next()?.to_string(), p.next().and_then(|h| h.parse().ok()).unwrap_or(0)))
}
/// false = not on Android (the caller changes mpv's own volume instead).
pub fn set_volume(v: f64) -> bool { sys("setVolume", "(Landroid/app/Activity;F)V", &[JValue::Float(v as f32)]).is_some() }
pub fn brightness() -> Option<f64> { sys("brightness", "(Landroid/app/Activity;)F", &[]).and_then(|v| v.f().ok()).map(|f| f as f64) }
pub fn set_brightness(v: f64) { sys("setBrightness", "(Landroid/app/Activity;F)V", &[JValue::Float(v as f32)]); }

/// mpv's decoders and sound output on Android need Java's VM (hardware decoding via MediaCodec).
pub fn give_ffmpeg_java_vm() {
    if !cfg!(target_os = "android") { return; }
    unsafe {
        let h = libc::dlopen(c"libavcodec.so".as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
        if h.is_null() { eprintln!("libavcodec not found"); return; }
        let f = libc::dlsym(h, c"av_jni_set_java_vm".as_ptr());
        if f.is_null() { return; }
        let set: unsafe extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> i32 = std::mem::transmute(f);
        set(ndk_context::android_context().vm(), std::ptr::null_mut());
    }
}

fn app_class<'a>(env: &mut jni::JNIEnv<'a>, act: &JObject, name: &str) -> jni::errors::Result<jni::objects::JClass<'a>> {
    let cl = env.call_method(act, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
    let name = env.new_string(format!("io.github.fugaruy.lumen.{name}"))?;
    Ok(jni::objects::JClass::from(env.call_method(&cl, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?))
}

/// What's playing, for the notification, lock screen and headphone buttons (Playback.java).
pub fn media_update(title: &str, artist: &str, album: &str, art: &str, playing: bool, pos_ms: i64, dur_ms: i64, talk: bool, speed: f32, like: i32) {
    if !cfg!(target_os = "android") { return; }
    // (what plays in the private space is nobody's business on the lock screen)
    let (title, artist, album, art, like) = if crate::space::inside() { ("Lumen", "", "", "", -1) } else { (title, artist, album, art, like) };
    let r = with_activity(|env, act| {
        let cls = app_class(env, act, "Playback")?;
        let (t, a, al, ap) = (env.new_string(title)?, env.new_string(artist)?, env.new_string(album)?, env.new_string(art)?);
        env.call_static_method(&cls, "update", "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZJJZFI)V",
            &[JValue::Object(act), JValue::Object(&t), JValue::Object(&a), JValue::Object(&al), JValue::Object(&ap), JValue::Bool(playing as u8), JValue::Long(pos_ms), JValue::Long(dur_ms), JValue::Bool(talk as u8), JValue::Float(speed), JValue::Int(like)])?;
        Ok(())
    });
    if let Err(e) = r { eprintln!("media update: {e:#}"); }
}

/// Removes the music notification.
pub fn media_stop() {
    if !cfg!(target_os = "android") { return; }
    let _ = with_activity(|env, act| {
        let cls = app_class(env, act, "Playback")?;
        env.call_static_method(&cls, "stop", "(Landroid/content/Context;)V", &[JValue::Object(act)])?;
        Ok(())
    });
}

/// The music card with or without the phone's own button for other devices (it comes with the big card).
pub fn media_plain(on: bool) {
    if !cfg!(target_os = "android") { return; }
    let _ = with_activity(|env, act| {
        let cls = app_class(env, act, "Playback")?;
        env.call_static_method(&cls, "plain", "(Landroid/content/Context;Z)V", &[JValue::Object(act), JValue::Bool(on as u8)])?;
        Ok(())
    });
}

/// Playing on a TV or speaker, this loud (0 to 1), or on this phone again.
pub fn media_tv(level: Option<f64>) {
    if !cfg!(target_os = "android") { return; }
    let _ = with_activity(|env, act| {
        let cls = app_class(env, act, "Playback")?;
        env.call_static_method(&cls, "tv", "(Landroid/content/Context;I)V", &[JValue::Object(act), JValue::Int(level.map(|l| (l.clamp(0.0, 1.0) * 100.0).round() as i32).unwrap_or(-1))])?;
        Ok(())
    });
}

/// The next button press from the notification / lock screen / headphones ("" if none).
pub fn media_poll() -> Option<String> {
    if !cfg!(target_os = "android") { return None; }
    with_activity(|env, act| {
        let cls = app_class(env, act, "Playback")?;
        let v = env.call_static_method(&cls, "poll", "()Ljava/lang/String;", &[])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(v))?.into();
        Ok(s)
    }).ok().filter(|s| !s.is_empty())
}

/// The video plays or is paused (Watching.java: sound of other apps, calls, headphones).
pub fn watching(on: bool) {
    if !cfg!(target_os = "android") { return; }
    let r = with_activity(|env, act| {
        let cls = app_class(env, act, "Watching")?;
        env.call_static_method(&cls, "playing", "(Landroid/app/Activity;Z)V", &[JValue::Object(act), JValue::Bool(on as u8)])?;
        Ok(())
    });
    if let Err(e) = r { eprintln!("video sound: {e:#}"); }
}

/// The video player is closed.
pub fn watching_done() {
    if !cfg!(target_os = "android") { return; }
    let _ = with_activity(|env, act| {
        let cls = app_class(env, act, "Watching")?;
        env.call_static_method(&cls, "done", "(Landroid/app/Activity;)V", &[JValue::Object(act)])?;
        Ok(())
    });
}

/// What happened to the video's sound: "pause", "wait" (a call) or "go on".
pub fn watching_event() -> Option<String> {
    if !cfg!(target_os = "android") {
        let f = std::env::var("LUMEN_SOUND").ok()?; // a file with the event, for the preview
        let s = std::fs::read_to_string(&f).ok()?;
        let _ = std::fs::remove_file(&f);
        return Some(s.trim().to_string()).filter(|s| !s.is_empty());
    }
    with_activity(|env, act| {
        let cls = app_class(env, act, "Watching")?;
        let v = env.call_static_method(&cls, "event", "(Landroid/app/Activity;)Ljava/lang/String;", &[JValue::Object(act)])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(v))?.into();
        Ok(s)
    }).ok().filter(|s| !s.is_empty())
}

/// A switch for tests (`adb shell setprop debug.lumen.…`); elsewhere an environment variable with that name.
pub fn test_switch(name: &str) -> Option<String> {
    #[cfg(target_os = "android")]
    {
        let n = std::ffi::CString::new(name).ok()?;
        let mut buf = [0u8; 92]; // PROP_VALUE_MAX
        let len = unsafe { libc::__system_property_get(n.as_ptr(), buf.as_mut_ptr() as *mut _) };
        (len > 0).then(|| String::from_utf8_lossy(&buf[..len as usize]).into_owned())
    }
    #[cfg(not(target_os = "android"))]
    std::env::var(name.replace('.', "_")).ok()
}

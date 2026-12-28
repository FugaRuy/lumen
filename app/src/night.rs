//! Big downloads at night while Lumen is closed: Night.java starts the engine without a screen and asks every few seconds
//! how it's going (Settings → Downloads → Only at night).

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

/// Lumen has (or had) its window in this process: its own thread looks after downloads and the network.
pub static OPEN: AtomicBool = AtomicBool::new(false);

/// Tells the phone when to wake Lumen up, when that changed (asked every two seconds).
pub fn plan() {
    if crate::space::inside() { return; }
    static SAID: AtomicI32 = AtomicI32::new(-2);
    let Some(e) = crate::ENGINE.get() else { return };
    let h = lumen::jobs::night_plans(&e.app).map(|h| h as i32).unwrap_or(-1);
    if SAID.swap(h, Relaxed) != h { crate::jvm::wake_at(h); }
}

#[cfg(target_os = "android")]
mod java {
    use jni::{objects::{JClass, JString}, JNIEnv};
    use std::path::PathBuf;

    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Night_begin<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, files: JString<'a>, libs: JString<'a>, media: JString<'a>) {
        if super::OPEN.load(super::Relaxed) || crate::ENGINE.get().is_some() { return; }
        let mut s = |j: &JString| -> PathBuf { env.get_string(j).map(|x| String::from(x)).unwrap_or_default().into() };
        let (files, libs, media) = (s(&files), s(&libs), s(&media));
        if let Err(e) = crate::android::tell_engine(&files, &libs, if media.as_os_str().is_empty() { &files } else { &media }) { crate::android::log(&format!("night: {e:#}")); return; }
        // Nothing starts before the network is known.
        lumen::jobs::METERED.store(true, super::Relaxed);
        match crate::rt().block_on(crate::start_engine(files.join("lumen"))) { Ok(_) => crate::android::log("night: going on with downloads"), Err(e) => crate::android::log(&format!("night: {e:#}")) }
    }

    /// The button of the notification.
    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Night_press<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, what: JString<'a>) -> jni::sys::jint {
        let what: String = env.get_string(&what).map(|x| x.into()).unwrap_or_default();
        crate::keep::press(&what)
    }

    #[no_mangle]
    pub extern "system" fn Java_io_github_fugaruy_lumen_Night_tick<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, metered: jni::sys::jboolean, vpn: JString<'a>) -> jni::sys::jstring {
        let vpn: String = env.get_string(&vpn).map(|x| x.into()).unwrap_or_default();
        let say = if super::OPEN.load(super::Relaxed) { "~".to_string() } else { super::tick(metered != 0, &vpn) };
        env.new_string(say).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
    }
}

/// How the downloads are going, for the notification ("" = nothing to do now).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn tick(metered: bool, vpn: &str) -> String {
    let Some(e) = crate::ENGINE.get() else { return String::new() };
    lumen::jobs::METERED.store(metered, Relaxed);
    let mut p = vpn.split_whitespace();
    lumen::protect::set_phone_vpn(p.next().map(|n| (n.to_string(), p.next().and_then(|h| h.parse().ok()).unwrap_or(0))));
    // What's ready goes along: {"ready": …}
    let with = |say: String| match lumen::card::ready(&e.app) {
        Some(r) => { let mut v: serde_json::Value = serde_json::from_str(&say).unwrap_or_else(|_| serde_json::json!({})); v["ready"] = r; v.to_string() }
        None => say,
    };
    // Only what's really going counts here: sharing a torrent or waiting isn't a reason to stay awake all night.
    match lumen::card::going(&e.app) {
        Some(g) if g.far >= 0 => lumen::card::now(&e.app, false), // (at the end, all at once)
        Some(_) => with(String::new()),
        None => with(lumen::card::now(&e.app, false)), // (paused with its button, or nothing)
    }
}

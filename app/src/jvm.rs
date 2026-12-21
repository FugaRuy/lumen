//! Android system calls made through Java (JNI) and tool unpacking. Compiled on every platform
//! so the desktop build type-checks it; only the Android app calls it.
#![allow(dead_code)]

use jni::objects::{JObject, JObjectArray, JString, JValue};
use jni::JavaVM;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Runs `f` with the Java environment and this app's activity.
pub fn with_activity<T>(f: impl FnOnce(&mut jni::JNIEnv, &JObject) -> jni::errors::Result<T>) -> anyhow::Result<T> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
    let out = f(&mut env, &activity);
    if env.exception_check().unwrap_or(false) { let _ = env.exception_describe(); let _ = env.exception_clear(); }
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

/// Starts the small foreground service that keeps downloads going while you use other apps
/// (Android only allows that from a service, which must be declared in Java).
pub fn keep_alive() -> anyhow::Result<()> {
    with_activity(|env, act| {
        let cl = env.call_method(act, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let name = env.new_string("io.github.fugaruy.lumen.KeepAlive")?;
        let cls = env.call_method(&cl, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?;
        let intent = env.new_object("android/content/Intent", "(Landroid/content/Context;Ljava/lang/Class;)V", &[JValue::Object(act), JValue::Object(&cls)])?;
        env.call_method(act, "startForegroundService", "(Landroid/content/Intent;)Landroid/content/ComponentName;", &[JValue::Object(&intent)])?;
        // Android 13+: notifications need permission (the download progress lives there).
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
        if sdk >= 33 {
            let perm = env.new_string("android.permission.POST_NOTIFICATIONS")?;
            let arr = env.new_object_array(1, "java/lang/String", &perm)?;
            env.call_method(act, "requestPermissions", "([Ljava/lang/String;I)V", &[JValue::Object(&arr), JValue::Int(1)])?;
        }
        Ok(())
    })
}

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


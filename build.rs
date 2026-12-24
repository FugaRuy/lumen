// Packs the download tools found in vendor/<os>/ into the executable.
// Each tool is zstd-compressed at build time and unpacked once at first run.
use std::{collections::hash_map::DefaultHasher, env, fs, hash::Hasher, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=native");
    cc::Build::new().file("native/ears.c").warnings(false).compile("ears");
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let (folder, ext) = match os.as_str() {
        "windows" => ("windows", ".exe"),
        "macos" => ("macos", ""),
        // The Android app brings its own tools (Python, yt-dlp, ffmpeg, QuickJS).
        "android" => ("android", ""),
        _ => ("linux", ""),
    };
    let vdir = PathBuf::from("vendor").join(folder);
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=build.rs");

    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut code = String::from("pub static EMBEDDED: &[(&str, &[u8])] = &[\n");
    let mut h = DefaultHasher::new();
    h.write(folder.as_bytes());

    // Every file in vendor/<os>/ is bundled: the tools plus any DLLs they need (Windows shared ffmpeg build).
    let mut files: Vec<PathBuf> = fs::read_dir(&vdir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect())
        .unwrap_or_default();
    files.sort();
    let _ = ext;
    for src in files {
        let name = src.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with('.') || name.ends_with(".md") || name.ends_with(".txt") { continue; }
        println!("cargo:rerun-if-changed={}", src.display());
        let Ok(raw) = fs::read(&src) else { continue };
        h.write(name.as_bytes());
        h.write(&raw);
        let packed = zstd::encode_all(&raw[..], 12).expect("zstd compression failed");
        let dst = out.join(format!("{name}.zst"));
        fs::write(&dst, packed).unwrap();
        code.push_str(&format!("    (\"{name}\", include_bytes!(r\"{}\")),\n", dst.display()));
        println!("cargo:warning=Bundling {name} ({} MB)", raw.len() / 1_000_000);
    }
    code.push_str("];\n");
    code.push_str(&format!("pub const BUNDLE_ID: &str = \"{:016x}\";\n", h.finish()));
    fs::write(out.join("embedded.rs"), code).unwrap();
}

//! yt-dlp, gallery-dl and ffmpeg live inside the executable and are unpacked
//! into the app's private data folder the first time a build runs.
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

#[derive(Clone, Debug)]
pub struct Tools {
    /// Built-in (or PATH) yt-dlp. A newer copy saved by the updater in data/tools wins, see `ytdlp()`.
    pub ytdlp_builtin: PathBuf,
    pub ytdlp_loose: PathBuf,
    pub gallerydl: PathBuf,
    pub ffmpeg_dir: Option<PathBuf>,
    /// JavaScript engine yt-dlp needs to solve YouTube's challenges.
    pub deno: Option<PathBuf>,
    pub bundled: Vec<String>,
    /// Android: yt-dlp and gallery-dl are Python programs run by this Python (from the app).
    pub python: Option<PathBuf>,
    /// Android: QuickJS instead of Deno.
    pub qjs: Option<PathBuf>,
}

/// The Android app hands Lumen its tools through these (see android/…/LumenService.java).
/// The app is still unpacking them, the first time after it was installed.
static UNPACKING: (parking_lot::Mutex<bool>, parking_lot::Condvar) = (parking_lot::Mutex::new(false), parking_lot::Condvar::new());
pub fn unpacking(on: bool) { *UNPACKING.0.lock() = on; UNPACKING.1.notify_all(); }
/// Waits until they're there (a minute at most: then whatever needs one says what's wrong).
fn ready() {
    let mut on = UNPACKING.0.lock();
    if *on { let _ = UNPACKING.1.wait_while_for(&mut on, |on| *on, std::time::Duration::from_secs(60)); }
}

fn android_tools() -> Option<Tools> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    let python = env("LUMEN_PYTHON")?;
    let data = env("LUMEN_DATA").unwrap_or_else(|| PathBuf::from("."));
    let root = data.join("tools");
    let _ = std::fs::create_dir_all(&root);
    Some(Tools {
        ytdlp_builtin: env("LUMEN_YTDLP_ZIP").unwrap_or_else(|| PathBuf::from("yt-dlp")),
        ytdlp_loose: root.join("yt-dlp.pyz"),
        gallerydl: env("LUMEN_GALLERYDL_ZIP").unwrap_or_else(|| PathBuf::from("gallery-dl")),
        ffmpeg_dir: env("LUMEN_FFMPEG_DIR"),
        deno: None,
        bundled: vec!["yt-dlp".into(), "gallery-dl".into(), "ffmpeg".into(), "ffprobe".into(), "quickjs".into()],
        python: Some(python),
        qjs: env("LUMEN_QJS"),
    })
}

pub fn prepare(data: &Path) -> Tools {
    if let Some(t) = android_tools() { return t; }
    let root = data.join("tools");
    let dir = root.join(BUNDLE_ID);
    let mut bundled = Vec::new();

    if !EMBEDDED.is_empty() {
        // Remove tool folders left behind by older builds.
        if let Ok(rd) = std::fs::read_dir(&root) {
            for e in rd.flatten() {
                if e.path().is_dir() && e.file_name() != BUNDLE_ID {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        let _ = std::fs::create_dir_all(&dir);
    }

    for (name, packed) in EMBEDDED {
        let target = dir.join(name);
        if !target.exists() {
            println!("  unpacking {name}…");
            match zstd::decode_all(*packed) {
                Ok(raw) => {
                    let tmp = dir.join(format!("{name}.partial"));
                    if std::fs::write(&tmp, raw).is_ok() {
                        let _ = std::fs::rename(&tmp, &target);
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
                    }
                }
                Err(e) => eprintln!("  could not unpack {name}: {e}"),
            }
        }
        if let Some(tool) = ["yt-dlp", "gallery-dl", "ffmpeg", "ffprobe", "deno"].iter().find(|t| **name == format!("{t}{EXE}")) {
            bundled.push(tool.to_string());
        }
    }

    // Order: a loose copy you (or the updater) put in data/tools → bundled copy → PATH.
    let find = |name: &str| -> PathBuf {
        for p in [root.join(format!("{name}{EXE}")), dir.join(format!("{name}{EXE}"))] {
            if p.exists() {
                return p;
            }
        }
        PathBuf::from(format!("{name}{EXE}"))
    };
    let ffmpeg = find("ffmpeg");
    let ytdlp_builtin = {
        let p = dir.join(format!("yt-dlp{EXE}"));
        if p.exists() { p } else { PathBuf::from(format!("yt-dlp{EXE}")) }
    };
    Tools {
        ytdlp_builtin,
        ytdlp_loose: root.join(format!("yt-dlp{EXE}")),
        gallerydl: find("gallery-dl"),
        ffmpeg_dir: if ffmpeg.is_absolute() { ffmpeg.parent().map(Path::to_path_buf) } else { None },
        deno: Some(find("deno")).filter(|p| p.is_absolute()),
        bundled,
        python: None,
        qjs: None,
    }
}

impl Tools {
    /// A yt-dlp command that knows where the built-in JavaScript engine is.
    pub fn ytdlp_cmd(&self) -> Command {
        let mut c = self.cmd_for(&self.ytdlp());
        if let Some(d) = &self.deno {
            c.arg("--js-runtimes").arg(format!("deno:{}", d.display()));
        } else if let Some(q) = &self.qjs {
            c.arg("--js-runtimes").arg(format!("quickjs:{}", q.display()));
        }
        c
    }

    /// Run yt-dlp / gallery-dl: directly, or (Android) through Python.
    pub fn cmd_for(&self, prog: &Path) -> Command {
        match &self.python {
            Some(py) => { let mut c = cmd(py); c.arg(unpacked(prog).unwrap_or_else(|| prog.to_path_buf())); c }
            None => cmd(prog),
        }
    }

    /// Unpacks the Python tools (once per version).
    pub fn unpack(&self) {
        if self.python.is_none() { return; }
        for p in [self.ytdlp(), self.gallerydl.clone()] { if let Err(e) = unpack(&p) { eprintln!("  {} stays packed: {e}", p.display()); } }
    }

    pub fn gallerydl_cmd(&self) -> Command { self.cmd_for(&self.gallerydl) }

    pub async fn version_of(&self, prog: &Path) -> String {
        if let Some(v) = self.python.as_ref().and_then(|_| written(prog)) { return v; }
        let mut c = self.cmd_for(prog);
        c.arg("--version");
        version_cmd(c).await
    }

    /// The yt-dlp to use right now: an updated copy if one was installed, else the built-in one.
    pub fn ytdlp(&self) -> PathBuf {
        if self.ytdlp_loose.exists() { self.ytdlp_loose.clone() } else { self.ytdlp_builtin.clone() }
    }
}

/// Out of its zip, a Python program starts more than twice as fast: Python translates what it reads before it can run it,
/// and only keeps that translation for files in an ordinary folder. This is that folder, when it's there and of this version.
fn unpacked(zip: &Path) -> Option<PathBuf> {
    let d = zip.with_extension("d");
    (std::fs::read_to_string(d.join(".of")).ok()? == which(zip)?).then_some(d)
}
fn which(zip: &Path) -> Option<String> {
    let m = zip.metadata().ok()?;
    Some(format!("{} {}", m.len(), m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()))
}
/// The version a Python program has written in itself. (Starting it only to ask takes the phone seconds, every time Lumen opens.)
fn written(zip: &Path) -> Option<String> {
    let of = |t: String| Some(t.split("__version__ = ").nth(1)?.trim_start().trim_start_matches(['"', '\'']).split(['"', '\'']).next()?.to_string()).filter(|v| !v.is_empty());
    let names = ["yt_dlp/version.py", "gallery_dl/version.py"];
    if let Some(d) = unpacked(zip) { return names.iter().find_map(|n| of(std::fs::read_to_string(d.join(n)).ok()?)); }
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip).ok()?).ok()?;
    names.iter().find_map(|n| { use std::io::Read; let mut t = String::new(); z.by_name(n).ok()?.read_to_string(&mut t).ok()?; of(t) })
}
fn unpack(zip: &Path) -> anyhow::Result<()> {
    if unpacked(zip).is_some() { return Ok(()); }
    let of = which(zip).ok_or_else(|| anyhow::anyhow!("not there"))?;
    let (d, new) = (zip.with_extension("d"), zip.with_extension("new"));
    let _ = std::fs::remove_dir_all(&new);
    zip::ZipArchive::new(std::fs::File::open(zip)?)?.extract(&new)?;
    std::fs::write(new.join(".of"), of)?;
    let _ = std::fs::remove_dir_all(&d);
    std::fs::rename(&new, &d)?;
    Ok(())
}

/// A child-process command with UTF-8 output and no console window on Windows.
pub fn cmd(program: &Path) -> Command {
    ready();
    let mut c = Command::new(program);
    c.env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// For work that takes a while next to something else (making a clip while a video plays): the rest of the phone goes first.
pub fn calmly(c: &mut Command) {
    #[cfg(unix)]
    // SAFETY: only a system call, between fork and exec.
    unsafe { c.pre_exec(|| { libc::setpriority(libc::PRIO_PROCESS as _, 0, 12); Ok(()) }); }
    #[cfg(not(unix))]
    let _ = c;
}

/// Stop a tool *and everything it started*. yt-dlp and gallery-dl are packed programs that run
/// as a launcher plus a worker; stopping only the launcher would leave the worker downloading.
pub async fn kill_tree(child: &mut tokio::process::Child) {
    if let Some(pid) = child.id().filter(|p| *p != std::process::id()) {
        #[cfg(windows)]
        {
            let mut k = Command::new("taskkill");
            k.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000);
            let _ = k.status().await;
        }
        #[cfg(unix)]
        {
            // The tool was started in its own process group (see run_tool): stop the whole group.
            // SAFETY: kill() with a negative pid signals that process group; no memory involved.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL); }
        }
    }
    let _ = child.kill().await;
}

pub async fn version(program: &Path, arg: &str) -> String {
    let mut c = cmd(program);
    c.arg(arg);
    version_cmd(c).await
}

pub async fn version_cmd(mut c: Command) -> String {
    match c.output().await {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(60)
            .collect(),
        _ => "not found".into(),
    }
}

/// Split a preset's argument string, honouring "quoted parts".
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            None => cur.push(c),
        }
    }
    if started || !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn safe_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let t = cleaned.trim().trim_matches('.').trim();
    // Phones allow 255 bytes for a whole name, and a Japanese letter takes 3, an emoji 4. What comes behind it (" [id].en.vtt.part")
    // has to fit too.
    let mut n = 0;
    let t: String = t.chars().take(80).take_while(|c| { n += c.len_utf8(); n <= 180 }).collect();
    let t = t.trim_end_matches(['.', ' ']);
    if t.is_empty() { "Other".into() } else { t.into() }
}

/// Download the newest yt-dlp release, verify it against the official SHA2-256SUMS,
/// and install it next to the built-in copy (which stays as the fallback).
pub async fn update_ytdlp(http: &reqwest::Client, tools: &Tools) -> anyhow::Result<String> {
    use sha2::{Digest, Sha256};
    // Android runs the plain Python version ("yt-dlp", a zip app) with the app's Python.
    let asset = if tools.python.is_some() { "yt-dlp" } else if cfg!(windows) { "yt-dlp.exe" } else if cfg!(target_os = "macos") { "yt-dlp_macos" } else { "yt-dlp_linux" };
    let latest = http.get("https://github.com/yt-dlp/yt-dlp/releases/latest").send().await?;
    let tag = latest.url().path_segments().and_then(|mut p| p.next_back()).unwrap_or("").to_string();
    if tag.is_empty() || tag == "latest" {
        anyhow::bail!("Couldn't find the latest yt-dlp version");
    }
    let base = format!("https://github.com/yt-dlp/yt-dlp/releases/download/{tag}");
    let sums = http.get(format!("{base}/SHA2-256SUMS")).send().await?.error_for_status()?.text().await?;
    let expected = sums.lines()
        .find_map(|l| l.split_once(char::is_whitespace).filter(|(_, n)| n.trim() == asset).map(|(h, _)| h.to_lowercase()))
        .ok_or_else(|| anyhow::anyhow!("No checksum published for {asset}"))?;
    let bytes = http.get(format!("{base}/{asset}")).timeout(std::time::Duration::from_secs(600))
        .send().await?.error_for_status()?.bytes().await?;
    let got = crate::auth::hex(&Sha256::digest(&bytes));
    if got != expected {
        anyhow::bail!("Checksum mismatch. Download rejected (expected {expected}, got {got})");
    }
    let target = &tools.ytdlp_loose;
    let dir = target.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("yt-dlp-new{EXE}"));
    std::fs::write(&tmp, &bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    let v = tools.version_of(&tmp).await;
    if v == "not found" {
        let _ = std::fs::remove_file(&tmp);
        anyhow::bail!("The new yt-dlp didn't run, so it wasn't installed");
    }
    let old = dir.join(format!("yt-dlp-previous{EXE}"));
    if target.exists() {
        let _ = std::fs::remove_file(&old);
        std::fs::rename(target, &old)?;
    }
    std::fs::rename(&tmp, target)?;
    tools.unpack();
    Ok(v)
}

/// Go back to the version built into Lumen.
pub fn use_builtin_ytdlp(tools: &Tools) -> anyhow::Result<()> {
    if tools.ytdlp_loose.exists() {
        std::fs::remove_file(&tools.ytdlp_loose)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_args_handles_quotes() {
        assert_eq!(split_args(r#"-f "bv*+ba/b" -S res:720"#), vec!["-f", "bv*+ba/b", "-S", "res:720"]);
        assert_eq!(split_args("  "), Vec::<String>::new());
        assert_eq!(split_args("--x ''"), vec!["--x", ""]);
    }

    #[test]
    fn version_from_the_file() {
        use std::io::Write;
        let p = std::env::temp_dir().join(format!("lumen-ver-{}.pyz", std::process::id()));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        z.start_file("yt_dlp/version.py", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"# made by a script\n\n__version__ = '2026.12.08'\n\nRELEASE = 1\n").unwrap();
        z.finish().unwrap();
        assert_eq!(written(&p).as_deref(), Some("2026.12.08"));
        unpack(&p).unwrap();
        assert_eq!(written(&p).as_deref(), Some("2026.12.08"));
        let _ = (std::fs::remove_dir_all(p.with_extension("d")), std::fs::remove_file(&p));
        assert_eq!(written(&p), None);
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_name("a/b:c?"), "a_b_c_");
        assert_eq!(safe_name("..."), "Other");
        assert_eq!(safe_name(" Course "), "Course");
        assert_eq!(safe_name(&"進".repeat(100)).len(), 180);
        assert!(safe_name(&"😀".repeat(100)).len() <= 180);
        assert_eq!(safe_name(&format!("{}. b", "a".repeat(79))), "a".repeat(79), "no dot or space at the end");
    }
}

/// Turn a browser-extension cookie export (JSON, e.g. Cookie-Editor) into the cookies.txt format
/// yt-dlp reads. Only YouTube/Google cookies are kept — nothing else is needed for sign-in.
pub fn cookies_json_to_netscape(json_text: &str) -> anyhow::Result<(String, usize)> {
    let v: serde_json::Value = serde_json::from_str(json_text)?;
    let list = v.as_array().cloned().or_else(|| v["cookies"].as_array().cloned())
        .ok_or_else(|| anyhow::anyhow!("That file isn't a cookie export"))?;
    let mut out = String::from("# Netscape HTTP Cookie File\n# Made by Lumen from a browser export (YouTube/Google only)\n\n");
    let mut n = 0;
    for c in &list {
        let domain = c["domain"].as_str().unwrap_or("");
        let base = domain.trim_start_matches('.');
        let keep = ["youtube.com", "google.com"].iter().any(|d| base == *d || base.ends_with(&format!(".{d}")));
        let (Some(name), Some(value)) = (c["name"].as_str(), c["value"].as_str()) else { continue };
        if !keep || name.is_empty() || name.contains(['\t', '\n']) || value.contains(['\t', '\n']) { continue; }
        let host_only = c["hostOnly"].as_bool().unwrap_or(!domain.starts_with('.'));
        let dom = if host_only { base.to_string() } else { format!(".{base}") };
        let exp = c["expirationDate"].as_f64().or(c["expires"].as_f64()).map(|e| e.max(0.0) as i64).unwrap_or(0);
        out += &format!("{dom}\t{}\t{}\t{}\t{exp}\t{name}\t{value}\n",
            if host_only { "FALSE" } else { "TRUE" }, c["path"].as_str().unwrap_or("/"),
            if c["secure"].as_bool().unwrap_or(false) { "TRUE" } else { "FALSE" });
        n += 1;
    }
    if n == 0 { anyhow::bail!("No YouTube or Google cookies in that file. Export them while signed in to youtube.com"); }
    Ok((out, n))
}

#[cfg(test)]
mod cookie_tests {
    #[test]
    fn converts() {
        let j = r#"[{"domain":".youtube.com","hostOnly":false,"name":"SID","value":"abc","path":"/","secure":true,"expirationDate":1800000000.5},
                   {"domain":"www.youtube.com","hostOnly":true,"name":"X","value":"1","path":"/","secure":false,"session":true},
                   {"domain":".example.com","name":"other","value":"no","path":"/"}]"#;
        let (t, n) = super::cookies_json_to_netscape(j).unwrap();
        assert_eq!(n, 2);
        assert!(t.contains(".youtube.com\tTRUE\t/\tTRUE\t1800000000\tSID\tabc\n"));
        assert!(t.contains("www.youtube.com\tFALSE\t/\tFALSE\t0\tX\t1\n"));
        assert!(!t.contains("example"));
    }
}

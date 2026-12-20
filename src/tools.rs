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
}

pub fn prepare(data: &Path) -> Tools {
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
    }
}

impl Tools {
    /// A yt-dlp command that knows where the built-in JavaScript engine is.
    pub fn ytdlp_cmd(&self) -> Command {
        let mut c = cmd(&self.ytdlp());
        if let Some(d) = &self.deno {
            c.arg("--js-runtimes").arg(format!("deno:{}", d.display()));
        }
        c
    }

    /// The yt-dlp to use right now: an updated copy if one was installed, else the built-in one.
    pub fn ytdlp(&self) -> PathBuf {
        if self.ytdlp_loose.exists() { self.ytdlp_loose.clone() } else { self.ytdlp_builtin.clone() }
    }
}

/// A child-process command with UTF-8 output and no console window on Windows.
pub fn cmd(program: &Path) -> Command {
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

/// Stop a tool *and everything it started*. yt-dlp and gallery-dl are packed programs that run
/// as a launcher plus a worker; stopping only the launcher would leave the worker downloading.
pub async fn kill_tree(child: &mut tokio::process::Child) {
    if let Some(pid) = child.id() {
        #[cfg(windows)]
        {
            let mut k = Command::new("taskkill");
            k.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000);
            let _ = k.status().await;
        }
        #[cfg(unix)]
        {
            // The tool was started in its own process group (see run_tool): stop the whole group.
            let _ = Command::new("kill").args(["-s", "KILL", "--", &format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status().await;
        }
    }
    let _ = child.kill().await;
}

pub async fn version(program: &Path, arg: &str) -> String {
    match cmd(program).arg(arg).output().await {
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
    let t: String = t.chars().take(80).collect();
    if t.is_empty() { "Other".into() } else { t }
}

/// Download the newest yt-dlp release, verify it against the official SHA2-256SUMS,
/// and install it next to the built-in copy (which stays as the fallback).
pub async fn update_ytdlp(http: &reqwest::Client, tools: &Tools) -> anyhow::Result<String> {
    use sha2::{Digest, Sha256};
    let asset = if cfg!(windows) { "yt-dlp.exe" } else if cfg!(target_os = "macos") { "yt-dlp_macos" } else { "yt-dlp_linux" };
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
        anyhow::bail!("Checksum mismatch — download rejected (expected {expected}, got {got})");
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
    let v = version(&tmp, "--version").await;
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
    fn safe_names() {
        assert_eq!(safe_name("a/b:c?"), "a_b_c_");
        assert_eq!(safe_name("..."), "Other");
        assert_eq!(safe_name(" Course "), "Course");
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
    if n == 0 { anyhow::bail!("No YouTube or Google cookies in that file — export them while signed in to youtube.com"); }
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

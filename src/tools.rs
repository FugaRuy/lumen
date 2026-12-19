//! yt-dlp, gallery-dl and ffmpeg live inside the executable and are unpacked
//! into the app's private data folder the first time a build runs.
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

#[derive(Clone, Debug)]
pub struct Tools {
    pub ytdlp: PathBuf,
    pub gallerydl: PathBuf,
    pub ffmpeg_dir: Option<PathBuf>,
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
        if let Some(tool) = ["yt-dlp", "gallery-dl", "ffmpeg", "ffprobe"].iter().find(|t| **name == format!("{t}{EXE}")) {
            bundled.push(tool.to_string());
        }
    }

    // Order: bundled copy → loose copy in data/tools → whatever is on PATH.
    let find = |name: &str| -> PathBuf {
        for p in [dir.join(format!("{name}{EXE}")), root.join(format!("{name}{EXE}"))] {
            if p.exists() {
                return p;
            }
        }
        PathBuf::from(format!("{name}{EXE}"))
    };
    let ffmpeg = find("ffmpeg");
    Tools {
        ytdlp: find("yt-dlp"),
        gallerydl: find("gallery-dl"),
        ffmpeg_dir: if ffmpeg.is_absolute() { ffmpeg.parent().map(Path::to_path_buf) } else { None },
        bundled,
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

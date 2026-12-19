//! Protection: risky-file filtering, virus scanning (Windows Defender / ClamAV),
//! quarantine, a security log, VPN adapter detection and a public-IP check.
use crate::{db::now, tools::cmd, App};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, process::Stdio, time::Duration};

pub const MEDIA_EXT: [&str; 22] = [
    "mp4", "mkv", "webm", "avi", "mov", "m4v", "wmv", "flv", "ts", "mpg", "mpeg",
    "mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "m4b", "oga", "wma", "3gp",
];
pub const AUDIO_EXT: [&str; 10] = ["mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "m4b", "oga", "wma"];
const SUB_EXT: [&str; 4] = ["srt", "vtt", "ass", "ssa"];
const ARCHIVE_EXT: [&str; 6] = ["zip", "rar", "7z", "tar", "gz", "cab"];

pub fn ext_of(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Classify a file by name: (kind, reason-if-risky).
pub fn classify(name: &str, risky_list: &str) -> (&'static str, Option<String>) {
    let ext = ext_of(name);
    let lower = name.to_lowercase();
    if risky_list.split([' ', ',']).any(|e| !e.is_empty() && e.trim_start_matches('.') == ext) {
        return ("risky", Some(format!("Program or script file (.{ext}) — a common way to hide malware")));
    }
    // "movie.mp4.exe"-style tricks are caught above; also catch "video.mp4 .scr" with spaces etc.
    if lower.contains(".mp4.") || lower.contains(".mkv.") || lower.contains(".avi.") {
        if !MEDIA_EXT.contains(&ext.as_str()) && !SUB_EXT.contains(&ext.as_str()) {
            return ("risky", Some("Disguised file: looks like a video but isn't".into()));
        }
    }
    if MEDIA_EXT.contains(&ext.as_str()) {
        return (if AUDIO_EXT.contains(&ext.as_str()) { "audio" } else { "video" }, None);
    }
    if SUB_EXT.contains(&ext.as_str()) { return ("subtitle", None); }
    if ARCHIVE_EXT.contains(&ext.as_str()) { return ("archive", None); }
    ("other", None)
}

/// Whole-torrent warnings, e.g. a "movie" that only contains a program or a locked archive.
pub fn torrent_warnings(name: &str, files: &[(String, u64, &str)]) -> Vec<String> {
    let mut w = vec![];
    let media = files.iter().filter(|f| f.2 == "video" || f.2 == "audio").count();
    let risky = files.iter().filter(|f| f.2 == "risky").count();
    let archives = files.iter().filter(|f| f.2 == "archive").count();
    let lower = name.to_lowercase();
    let claims_video = ["1080p", "720p", "2160p", "4k", "x264", "x265", "hevc", "web-dl", "bluray", "mp4", "mkv", "season", "episode", "lecture", "course"]
        .iter().any(|k| lower.contains(k));
    if claims_video && media == 0 && (risky > 0 || archives > 0) {
        w.push("⚠️ Looks fake: it's named like a video but contains no video files, only programs or archives.".into());
    }
    if risky > 0 {
        w.push(format!("{risky} program/script file(s) found. They're blocked by your protection settings."));
    }
    if archives > 0 && media == 0 {
        w.push("Contains archives (zip/rar). Videos inside archives can't be streamed, and password-protected archives are a classic scam.".into());
    }
    if media > 0 && files.iter().any(|f| (f.2 == "video") && f.1 < 2_000_000) && files.iter().all(|f| f.2 != "video" || f.1 < 2_000_000) {
        w.push("The video files are suspiciously small (under 2 MB).".into());
    }
    w
}

#[derive(Debug)]
pub enum Scan { Clean, Threat(String), Unavailable(String) }

pub fn scanner_name() -> &'static str {
    if cfg!(windows) { "Microsoft Defender" } else { "ClamAV" }
}

fn defender_path() -> Option<PathBuf> {
    let base = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let p = PathBuf::from(base).join("Windows Defender").join("MpCmdRun.exe");
    p.exists().then_some(p)
}

pub async fn scanner_available() -> bool {
    if cfg!(windows) {
        defender_path().is_some()
    } else {
        cmd(Path::new("clamscan")).arg("--version").stdout(Stdio::null()).stderr(Stdio::null())
            .status().await.map(|s| s.success()).unwrap_or(false)
    }
}

/// Scan a file or folder. Never deletes anything by itself — Lumen decides what to do.
pub async fn scan(path: &Path) -> Scan {
    let run = async {
        if cfg!(windows) {
            let Some(exe) = defender_path() else { return Scan::Unavailable("Microsoft Defender not found".into()) };
            let out = cmd(&exe)
                .args(["-Scan", "-ScanType", "3", "-DisableRemediation", "-File"])
                .arg(path)
                .output().await;
            match out {
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stdout).to_string();
                    match o.status.code() {
                        Some(0) => Scan::Clean,
                        Some(2) => {
                            let threat = text.lines().find(|l| l.trim_start().starts_with("Threat")).unwrap_or("Threat detected").trim().to_string();
                            Scan::Threat(threat)
                        }
                        c => Scan::Unavailable(format!("Defender exit code {c:?}")),
                    }
                }
                Err(e) => Scan::Unavailable(e.to_string()),
            }
        } else {
            match cmd(Path::new("clamscan")).args(["--no-summary", "--infected", "-r"]).arg(path).output().await {
                Ok(o) => match o.status.code() {
                    Some(0) => Scan::Clean,
                    Some(1) => Scan::Threat(String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("Threat detected").to_string()),
                    _ => Scan::Unavailable("ClamAV error".into()),
                },
                Err(_) => Scan::Unavailable("ClamAV not installed".into()),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(1800), run).await.unwrap_or(Scan::Unavailable("Scan timed out".into()))
}

/// Move (or delete) a dangerous file so it can't be opened by accident.
pub fn neutralize(app: &App, path: &Path) -> String {
    if app.settings().scan_action == "delete" {
        let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        return "deleted".into();
    }
    let q = app.data.join("quarantine");
    let _ = std::fs::create_dir_all(&q);
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let dest = q.join(format!("{}-{name}.quarantined", now()));
    if std::fs::rename(path, &dest).is_err() {
        // Different drive: copy then delete.
        if std::fs::copy(path, &dest).is_ok() { let _ = std::fs::remove_file(path); }
    }
    format!("moved to quarantine ({})", dest.display())
}

/// Scan a finished file. Returns Err(message) if it was dangerous and has been neutralized.
pub async fn check_file(app: &App, path: &Path, from_torrent: bool) -> Result<(), String> {
    let mode = app.settings().scan_mode;
    if mode == "off" || (mode == "torrents" && !from_torrent) {
        return Ok(());
    }
    match scan(path).await {
        Scan::Clean => Ok(()),
        Scan::Threat(t) => {
            let action = neutralize(app, path);
            let msg = format!("Blocked by {}: {t} — {action}", scanner_name());
            log(app, "threat", &format!("{}: {msg}", path.display()));
            Err(msg)
        }
        Scan::Unavailable(why) => {
            log(app, "info", &format!("Not scanned ({why}): {}", path.display()));
            Ok(())
        }
    }
}

pub fn log(app: &App, level: &str, msg: &str) {
    use std::io::Write;
    let line = json!({ "t": now(), "level": level, "msg": msg }).to_string();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(app.data.join("security.log")) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn read_log(app: &App, n: usize) -> Vec<Value> {
    let text = std::fs::read_to_string(app.data.join("security.log")).unwrap_or_default();
    let mut v: Vec<Value> = text.lines().rev().take(n).filter_map(|l| serde_json::from_str(l).ok()).collect();
    v.shrink_to_fit();
    v
}

/// Network adapters with an IPv4 address, e.g. "Ethernet", "Wi-Fi", "ProtonVPN", "wg0".
pub fn adapters() -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        if i.is_loopback() || !i.ip().is_ipv4() { continue; }
        if out.iter().any(|o| o["name"] == i.name) { continue; }
        let n = i.name.to_lowercase();
        let vpnish = ["vpn", "wg", "tun", "tap", "wireguard", "proton", "mullvad", "nord", "ppp", "utun", "openvpn", "windscribe", "privado", "surfshark", "express"]
            .iter().any(|k| n.contains(k));
        out.push(json!({ "name": i.name, "ip": i.ip().to_string(), "vpn": vpnish }));
    }
    out
}

pub fn adapter_up(name: &str) -> Option<std::net::IpAddr> {
    if name.trim().is_empty() { return None; }
    if_addrs::get_if_addrs().ok()?.into_iter()
        .find(|i| i.name == name && i.ip().is_ipv4())
        .map(|i| i.ip())
}

/// The public IP address websites (and torrent peers) see, via Cloudflare's trace endpoint.
pub async fn public_ip(app: &App) -> Value {
    match app.http.get("https://cloudflare.com/cdn-cgi/trace").send().await {
        Ok(r) => {
            let t = r.text().await.unwrap_or_default();
            let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).unwrap_or("").to_string();
            json!({ "ip": get("ip"), "country": get("loc"), "warp": get("warp") })
        }
        Err(e) => json!({ "error": e.to_string() }),
    }
}

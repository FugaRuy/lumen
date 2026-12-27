//! Protection: risky-file filtering, virus scanning (Windows Defender / ClamAV),
//! quarantine, a security log, VPN adapter detection and a public-IP check.
use crate::{db::now, tools::cmd, App};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, process::Stdio, time::Duration};

pub const MEDIA_EXT: [&str; 26] = [
    "mp4", "mkv", "webm", "avi", "mov", "m4v", "wmv", "flv", "ts", "mpg", "mpeg", "m2ts", "mts", "vob", "ogv",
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
        return ("risky", Some(format!("A program (.{ext}): Lumen doesn't download it")));
    }
    // "movie.mp4.exe"-style tricks are caught above; also catch "video.mp4 .scr" with spaces etc.
    if (lower.contains(".mp4.") || lower.contains(".mkv.") || lower.contains(".avi."))
        && !MEDIA_EXT.contains(&ext.as_str()) && !SUB_EXT.contains(&ext.as_str()) {
            return ("risky", Some("Looks like a video, but isn't one".into()));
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
        let one = files.iter().find(|f| f.2 == "risky").map(|f| f.0.rsplit('/').next().unwrap_or(&f.0).to_string()).unwrap_or_default();
        w.push(if risky == 1 { format!("There's a program in it ({one}). A film or a song doesn't need one") } else { format!("There are {risky} programs in it, like {one}. A film or a song doesn't need those") });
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

/// Set by the phone app: the adapter of the VPN that Lumen's traffic goes through (None = no VPN).
/// Its name can change with every connection, so it's asked for again and again.
static PHONE_VPN: parking_lot::Mutex<Option<String>> = parking_lot::Mutex::new(None);
/// "auto" as the chosen adapter: whichever VPN is connected.
pub const AUTO: &str = "auto";

/// The chosen adapter's name right now ("auto" becomes e.g. "tun0"; empty = none).
pub fn adapter_name(chosen: &str) -> String {
    if chosen != AUTO { return chosen.trim().to_string(); }
    let phone = PHONE_VPN.lock().clone();
    if phone.is_some() || cfg!(target_os = "android") { return phone.unwrap_or_default(); }
    adapters().iter().find(|a| a["vpn"] == true).and_then(|a| a["name"].as_str()).unwrap_or("").to_string()
}

/// The phone app says which VPN is connected: its adapter and Android's handle for its network.
pub fn set_phone_vpn(vpn: Option<(String, u64)>) {
    let (name, network) = match vpn { Some((n, h)) => (Some(n), h), None => (None, 0) };
    librqbit_dualstack_sockets::ANDROID_NETWORK.store(network, std::sync::atomic::Ordering::SeqCst);
    *PHONE_VPN.lock() = name;
}

/// Tells one connection of the VPN from the next, even when the adapter keeps its name.
pub fn adapter_key(chosen: &str) -> String {
    format!("{}#{}", adapter_name(chosen), librqbit_dualstack_sockets::ANDROID_NETWORK.load(std::sync::atomic::Ordering::SeqCst))
}

pub fn adapter_up(chosen: &str) -> Option<std::net::IpAddr> {
    let name = adapter_name(chosen);
    if name.is_empty() { return None; }
    if_addrs::get_if_addrs().ok()?.into_iter()
        .find(|i| i.name == name && i.ip().is_ipv4())
        .map(|i| i.ip())
}

/// The public IP address websites (and torrent peers) see, via Cloudflare's trace endpoint.
/// With `via` set, the request is sent from that local address (e.g. the VPN adapter's).
pub async fn public_ip_via(via: Option<std::net::IpAddr>) -> Value {
    let client = match reqwest::Client::builder().local_address(via).timeout(Duration::from_secs(10)).build() {
        Ok(c) => c,
        Err(e) => return json!({ "error": e.to_string() }),
    };
    match client.get("https://cloudflare.com/cdn-cgi/trace").send().await {
        Ok(r) => {
            let t = r.text().await.unwrap_or_default();
            let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).unwrap_or("").to_string();
            json!({ "ip": get("ip"), "country": get("loc"), "warp": get("warp") })
        }
        Err(e) => json!({ "error": e.to_string() }),
    }
}

pub fn home_ip(app: &App) -> String {
    std::fs::read_to_string(app.data.join("home_ip.txt")).unwrap_or_default().trim().to_string()
}

/// Remember the real (non-VPN) address, seen while the VPN is off, to detect leaks later.
pub async fn record_home_ip(app: &App) {
    if let Some(ip) = public_ip_via(None).await["ip"].as_str().filter(|i| !i.is_empty()) {
        let _ = std::fs::write(app.data.join("home_ip.txt"), ip);
    }
}

/// Leak test: what address do torrent peers see, and is it different from your real one?
pub async fn leak_test(app: &App) -> Value {
    let s = app.settings();
    let default = public_ip_via(None).await;
    let vpn_ip = if s.killswitch { adapter_up(&s.vpn_adapter) } else { None };
    let via_vpn = match vpn_ip { Some(ip) => public_ip_via(Some(ip)).await, None => Value::Null };
    let home = home_ip(app);
    let torrent_ip = if vpn_ip.is_some() { via_vpn["ip"].as_str().unwrap_or("") } else { default["ip"].as_str().unwrap_or("") }.to_string();
    let verdict = if !s.killswitch {
        "unprotected"
    } else if vpn_ip.is_none() {
        "vpn_down"
    } else if torrent_ip.is_empty() {
        "unknown"
    } else if !home.is_empty() && torrent_ip == home {
        "leak"
    } else if home.is_empty() {
        "unverified"
    } else {
        "protected"
    };
    json!({ "default": default, "vpn": via_vpn, "home_ip": home, "torrent_ip": torrent_ip, "verdict": verdict })
}

#[cfg(test)]
mod tests {
    use super::*;
    const RISKY: &str = "exe bat scr lnk";

    #[test]
    fn classifies_files() {
        assert_eq!(classify("Lecture 1.mp4", RISKY).0, "video");
        assert_eq!(classify("ep.MP3", RISKY).0, "audio");
        assert_eq!(classify("subs.srt", RISKY).0, "subtitle");
        assert_eq!(classify("Setup.exe", RISKY).0, "risky");
        assert_eq!(classify("movie.mp4.scr", RISKY).0, "risky");
        assert_eq!(classify("movie.mp4.zip", RISKY).0, "risky", "disguised as video");
        assert_eq!(classify("notes.pdf", RISKY).0, "other");
    }

    #[test]
    fn flags_fake_torrents() {
        let fake = vec![("Movie.2024.1080p.exe".to_string(), 3_000_000u64, "risky")];
        assert!(torrent_warnings("Movie 2024 1080p", &fake).iter().any(|w| w.contains("fake")));
        let ok = vec![("Lecture 1.mp4".to_string(), 300_000_000u64, "video")];
        assert!(torrent_warnings("Physics course", &ok).is_empty());
    }
}

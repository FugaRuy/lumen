//! Built-in BitTorrent client (librqbit): inspect before downloading, pick files,
//! stream while downloading, VPN kill switch, seeding rules and virus scanning.
use crate::{db::Entry, protect, tools::safe_name, App};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use librqbit::{
    api::TorrentIdOrHash, dht::Id20, limits::LimitsConfig, AddTorrent, AddTorrentOptions, AddTorrentResponse,
    ConnectionOptions, ListenerOptions, Session, SessionOptions, SessionPersistenceConfig,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::SocketAddr,
    num::NonZeroU32,
    path::{Path, PathBuf},
    str::FromStr,
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, OnceLock},
    time::Duration,
};

#[derive(Default)]
pub struct Torrents {
    pub session: OnceLock<Arc<Session>>,
    pub start_error: Mutex<Option<String>>,
    /// .torrent data from "inspect", kept until the user confirms which files to download.
    pending: Mutex<HashMap<String, (bytes::Bytes, String, Vec<(usize, String, u64)>)>>,
    /// True while the kill switch is holding torrents back (VPN down).
    pub blocked: AtomicBool,
    bound_to: Mutex<Option<String>>,
}

fn session(app: &App) -> Result<Arc<Session>> {
    app.torrents.session.get().cloned().ok_or_else(|| {
        anyhow!(app.torrents.start_error.lock().unwrap().clone().unwrap_or_else(|| "Torrent engine is starting…".into()))
    })
}

pub fn torrent_dir(app: &App) -> PathBuf {
    let s = app.settings();
    if s.torrent_dir.trim().is_empty() { PathBuf::from(&s.media_dir).join("Torrents") } else { PathBuf::from(s.torrent_dir.trim()) }
}

fn kill_switch_blocks(app: &App) -> Option<String> {
    let s = app.settings();
    if s.killswitch && protect::adapter_up(&s.vpn_adapter).is_none() {
        Some(if s.vpn_adapter.is_empty() {
            "Kill switch is on but no VPN adapter is chosen (Torrents → Protection).".into()
        } else {
            format!("Blocked by kill switch: your VPN ({}) is not connected.", s.vpn_adapter)
        })
    } else {
        None
    }
}

pub async fn start(app: App) {
    let s = app.settings();
    let dir = torrent_dir(&app);
    let _ = std::fs::create_dir_all(&dir);
    let vpn_ip = if s.killswitch { protect::adapter_up(&s.vpn_adapter) } else { None };

    let build = |bind_device: bool, v4: bool| {
        let mut listen = ListenerOptions { enable_upnp_port_forwarding: s.upnp, ..Default::default() };
        if v4 {
            listen.listen_addr = SocketAddr::from(([0, 0, 0, 0], 0));
            listen.ipv4_only = true;
        }
        // With the kill switch on, only accept incoming peers on the VPN's address.
        if let Some(ip) = vpn_ip {
            listen.listen_addr = SocketAddr::new(ip, 0);
            listen.ipv4_only = true;
        }
        SessionOptions {
            fastresume: true,
            persistence: Some(SessionPersistenceConfig::Json { folder: Some(app.data.join("torrents")) }),
            listen: Some(listen),
            connect: Some(ConnectionOptions {
                proxy_url: Some(s.proxy_url.trim().to_string()).filter(|p| !p.is_empty()),
                ..Default::default()
            }),
            // macOS/Linux can pin all torrent traffic to the VPN adapter itself.
            bind_device_name: (bind_device && s.killswitch && !s.vpn_adapter.is_empty() && !cfg!(windows)).then(|| s.vpn_adapter.clone()),
            ratelimits: LimitsConfig {
                upload_bps: NonZeroU32::new(s.ul_limit_kb.saturating_mul(1024)),
                download_bps: NonZeroU32::new(s.dl_limit_kb.saturating_mul(1024)),
            },
            blocklist_url: Some(s.blocklist_url.trim().to_string()).filter(|b| !b.is_empty()),
            peer_limit: (s.peer_limit > 0).then_some(s.peer_limit as usize),
            ipv4_only: v4 || vpn_ip.is_some(),
            ..Default::default()
        }
    };

    // Try the strictest setup first, then fall back: binding to the VPN device can need extra
    // permissions (the polling kill switch still protects), and some PCs have IPv6 turned off.
    let mut res = Session::new_with_opts(dir.clone(), build(true, false)).await;
    for (bind, v4) in [(true, true), (false, false), (false, true)] {
        if res.is_ok() { break; }
        res = Session::new_with_opts(dir.clone(), build(bind, v4)).await;
    }
    match res {
        Ok(sess) => {
            *app.torrents.bound_to.lock().unwrap() = vpn_ip.map(|ip| format!("{} ({ip})", s.vpn_adapter));
            let _ = app.torrents.session.set(sess);
            println!("  Torrent engine ready");
        }
        Err(e) => {
            let msg = format!("Torrent engine failed to start: {e:#}");
            eprintln!("  {msg}");
            *app.torrents.start_error.lock().unwrap() = Some(msg);
        }
    }
}

fn parse_hash(h: &str) -> Result<Id20> {
    Id20::from_str(h).map_err(|_| anyhow!("bad torrent hash"))
}

fn handle(app: &App, hash: &str) -> Result<Arc<librqbit::ManagedTorrent>> {
    session(app)?.get(TorrentIdOrHash::Hash(parse_hash(hash)?)).ok_or_else(|| anyhow!("Torrent not found"))
}

/// Fetch a torrent's file list without downloading anything.
pub async fn inspect(app: &App, magnet_or_url: Option<String>, file_b64: Option<String>) -> Result<Value> {
    if let Some(msg) = kill_switch_blocks(app) {
        bail!(msg);
    }
    let sess = session(app)?;
    let add = match (magnet_or_url, file_b64) {
        (_, Some(b64)) => {
            let b64 = b64.split(',').next_back().unwrap_or("").to_string();
            let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).context("That .torrent file couldn't be read")?;
            AddTorrent::TorrentFileBytes(bytes.into())
        }
        (Some(u), None) => {
            let u = u.trim().to_string();
            let is_hash = u.len() == 40 && u.chars().all(|c| c.is_ascii_hexdigit());
            let u = if is_hash { format!("magnet:?xt=urn:btih:{u}") } else { u };
            if !(u.starts_with("magnet:") || u.starts_with("http://") || u.starts_with("https://")) {
                bail!("Paste a magnet link, a link to a .torrent file, or upload a .torrent file");
            }
            AddTorrent::from_url(u)
        }
        _ => bail!("Nothing to add"),
    };
    let opts = AddTorrentOptions { list_only: true, ..Default::default() };
    let res = tokio::time::timeout(Duration::from_secs(120), sess.add_torrent(add, Some(opts)))
        .await
        .map_err(|_| anyhow!("Couldn't find this torrent's details in 2 minutes. It may have no active peers."))??;
    let AddTorrentResponse::ListOnly(r) = res else { bail!("This torrent is already in your list") };

    let s = app.settings();
    let name = r.info.name().map(|n| n.to_string()).unwrap_or_else(|| r.info_hash.as_string());
    let mut files = vec![];
    let mut classified = vec![];
    for (idx, f) in r.info.iter_file_details().enumerate() {
        let path = f.filename.to_pathbuf().to_string_lossy().replace('\\', "/");
        if f.attrs().padding || path.starts_with(".pad/") {
            classified.push((path, f.len, "padding"));
            continue; // alignment filler, not a real file
        }
        let (kind, reason) = protect::classify(&path, &s.risky_ext);
        classified.push((path.clone(), f.len, kind));
        let selected = matches!(kind, "video" | "audio" | "subtitle");
        files.push(json!({ "idx": idx, "path": path, "len": f.len, "kind": kind, "reason": reason, "selected": selected,
                           "locked": kind == "risky" && s.block_risky }));
    }
    // A torrent with no media at all (e.g. PDFs for a course): select everything that's safe.
    if !files.iter().any(|f| f["selected"] == true) {
        for f in files.iter_mut() {
            if f["kind"] != "risky" { f["selected"] = json!(true); }
        }
    }
    let plain: Vec<(usize, String, u64)> = classified.iter().enumerate().filter(|(_, f)| f.2 != "padding").map(|(i, f)| (i, f.0.clone(), f.1)).collect();
    classified.retain(|f| f.2 != "padding");
    let warnings = protect::torrent_warnings(&name, &classified);
    let hash = r.info_hash.as_string();
    let already = app.db.torrents().iter().any(|t| t.hash == hash);
    app.torrents.pending.lock().unwrap().insert(hash.clone(), (r.torrent_bytes.clone(), name.clone(), plain));
    Ok(json!({
        "hash": hash, "name": name, "files": files, "warnings": warnings, "already": already,
        "total": classified.iter().map(|f| f.1).sum::<u64>(), "peers_seen": r.seen_peers.len(),
    }))
}

fn episode_numbers(name: &str) -> (Option<i64>, Option<i64>) {
    // S01E02 / s1e2 / 1x02
    let lower = name.to_lowercase();
    let b = lower.as_bytes();
    for i in 0..b.len() {
        if b[i] == b's' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() { j += 1; }
            if j < b.len() && b[j] == b'e' {
                let mut k = j + 1;
                while k < b.len() && b[k].is_ascii_digit() { k += 1; }
                if k > j + 1 {
                    return (lower[i + 1..j].parse().ok(), lower[j + 1..k].parse().ok());
                }
            }
        }
    }
    (None, None)
}

fn nice_title(path: &str) -> String {
    let file = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.into());
    file.replace(['.', '_'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Start downloading the chosen files. Returns the library source id and the first playable item.
pub async fn add(app: &App, hash: &str, wanted: Vec<usize>) -> Result<Value> {
    let (bytes, name, files) = app.torrents.pending.lock().unwrap().get(hash).cloned()
        .ok_or_else(|| anyhow!("Look the torrent up again first"))?;
    let sess = session(app)?;
    let s = app.settings();

    // Re-check the protection rules server-side, whatever the page sent.
    let path_of = |i: usize| files.iter().find(|f| f.0 == i).map(|f| f.1.clone());
    let mut chosen: Vec<usize> = wanted.into_iter().filter(|i| path_of(*i).is_some()).collect();
    if s.block_risky {
        let before = chosen.len();
        chosen.retain(|i| path_of(*i).map_or(false, |p| protect::classify(&p, &s.risky_ext).0 != "risky"));
        if before != chosen.len() {
            protect::log(app, "blocked", &format!("{}: skipped {} risky file(s)", name, before - chosen.len()));
        }
    }
    chosen.sort();
    chosen.dedup();
    if chosen.is_empty() {
        bail!("No files selected (risky files are blocked by your protection settings)");
    }

    let folder = torrent_dir(app).join(safe_name(&name));
    let blocked = kill_switch_blocks(app);
    let opts = AddTorrentOptions {
        only_files: Some(chosen.clone()),
        output_folder: Some(folder.to_string_lossy().to_string()),
        overwrite: true,
        paused: blocked.is_some(),
        ..Default::default()
    };
    match sess.add_torrent(AddTorrent::TorrentFileBytes(bytes), Some(opts)).await? {
        AddTorrentResponse::Added(..) => {}
        AddTorrentResponse::AlreadyManaged(_, h) => {
            sess.update_only_files(&h, &chosen.iter().copied().collect()).await?;
        }
        AddTorrentResponse::ListOnly(_) => bail!("unexpected list-only response"),
    }

    // Put the playable files into the library as a "series" so progress tracking just works.
    let src = app.db.upsert_source(&format!("torrent:{hash}"), &name, "torrent", "")?;
    let mut media: Vec<&(usize, String, u64)> = files.iter()
        .filter(|f| chosen.contains(&f.0) && matches!(protect::classify(&f.1, "").0, "video" | "audio"))
        .collect();
    media.sort_by(|a, b| natural_key(&a.1).cmp(&natural_key(&b.1)));
    let mut first = None;
    for (n, (idx, path, len)) in media.iter().enumerate() {
        let (season, episode) = episode_numbers(path);
        let e = Entry {
            url: format!("torrent:{hash}/{idx}"),
            title: nice_title(path),
            uploader: name.clone(),
            duration: None,
            thumb: String::new(),
            season,
            episode,
            idx: n as i64 + 1,
            audio: protect::AUDIO_EXT.contains(&protect::ext_of(path).as_str()),
        };
        let (id, _) = app.db.insert_item(src, &e)?;
        let full = folder.join(path);
        let done = std::fs::metadata(&full).map(|m| m.len() == *len).unwrap_or(false);
        if !done {
            app.db.set_status(id, "downloading", Some("torrent"), "");
        }
        first.get_or_insert(id);
    }
    app.db.add_torrent(hash, &name, src, &folder.to_string_lossy(), &chosen)?;
    app.torrents.pending.lock().unwrap().remove(hash);
    protect::log(app, "info", &format!("Added torrent: {name} ({} file(s))", chosen.len()));
    Ok(json!({ "source": src, "first": first, "paused_by_killswitch": blocked }))
}

/// Sort "Lecture 2" before "Lecture 10".
fn natural_key(s: &str) -> Vec<(String, u64)> {
    let mut out = vec![];
    let mut text = String::new();
    let mut num = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut text), num.parse().unwrap_or(0)));
                num.clear();
            }
            text.push(c);
        }
    }
    out.push((text, num.parse().unwrap_or(0)));
    out
}

pub fn list(app: &App) -> Value {
    let rows = app.db.torrents();
    let sess = app.torrents.session.get().cloned();
    let list: Vec<Value> = rows.iter().map(|t| {
        let mut v = json!({ "hash": t.hash, "name": t.name, "source_id": t.source_id, "folder": t.folder,
                            "files": t.files.len(), "added_at": t.added_at, "auto_paused": t.auto_paused });
        let h = sess.as_ref().and_then(|s| parse_hash(&t.hash).ok().and_then(|id| s.get(TorrentIdOrHash::Hash(id))));
        match h {
            Some(h) => {
                let st = serde_json::to_value(h.stats()).unwrap_or(Value::Null);
                v["state"] = st["state"].clone();
                v["error"] = st["error"].clone();
                v["finished"] = st["finished"].clone();
                v["total"] = st["total_bytes"].clone();
                v["done"] = st["progress_bytes"].clone();
                v["uploaded"] = st["uploaded_bytes"].clone();
                v["down_mbps"] = st.pointer("/live/download_speed/mbps").cloned().unwrap_or(json!(0));
                v["up_mbps"] = st.pointer("/live/upload_speed/mbps").cloned().unwrap_or(json!(0));
                v["peers"] = st.pointer("/live/snapshot/peer_stats/live").cloned().unwrap_or(json!(0));
                v["eta"] = st.pointer("/live/time_remaining/human_readable").cloned().unwrap_or(Value::Null);
            }
            None => v["state"] = json!("missing"),
        }
        v
    }).collect();
    Value::Array(list)
}

pub async fn set_paused(app: &App, hash: &str, pause: bool) -> Result<()> {
    if !pause {
        if let Some(msg) = kill_switch_blocks(app) { bail!(msg); }
    }
    let sess = session(app)?;
    let h = handle(app, hash)?;
    if pause { sess.pause(&h).await?; } else { sess.unpause(&h).await?; }
    app.db.set_auto_paused(hash, false);
    Ok(())
}

pub async fn remove(app: &App, hash: &str, delete_files: bool) -> Result<()> {
    if let Ok(sess) = session(app) {
        if let Ok(id) = parse_hash(hash) {
            let _ = sess.delete(TorrentIdOrHash::Hash(id), delete_files).await;
        }
    }
    if let Some(t) = app.db.torrents().into_iter().find(|t| t.hash == hash) {
        if let Some(src) = t.source_id {
            let _ = app.db.delete_source(src);
        }
        if delete_files && !t.folder.is_empty() {
            let _ = std::fs::remove_dir_all(&t.folder);
        }
    }
    app.db.delete_torrent(hash);
    Ok(())
}

/// Every 2 seconds: kill switch, finished files → library (after a virus scan), seeding rules.
pub async fn sync_loop(app: App) {
    let mut last_blocked: Option<bool> = None;
    let mut scanning: std::collections::HashSet<i64> = Default::default();
    let mut cleaned: std::collections::HashSet<String> = Default::default();
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let Some(sess) = app.torrents.session.get().cloned() else { continue };
        let s = app.settings();
        let rows = app.db.torrents();

        // --- kill switch ---
        let blocked = kill_switch_blocks(&app).is_some();
        app.torrents.blocked.store(blocked, Ordering::Relaxed);
        if last_blocked != Some(blocked) {
            if blocked && s.killswitch {
                protect::log(&app, "warning", "VPN not connected: all torrents paused by the kill switch");
            } else if last_blocked == Some(true) {
                protect::log(&app, "info", "VPN connected again: torrents resumed");
            }
            last_blocked = Some(blocked);
        }
        for t in &rows {
            let Ok(h) = handle(&app, &t.hash) else { continue };
            if blocked && !h.is_paused() {
                let _ = sess.pause(&h).await;
                app.db.set_auto_paused(&t.hash, true);
            } else if !blocked && t.auto_paused && h.is_paused() {
                let _ = sess.unpause(&h).await;
                app.db.set_auto_paused(&t.hash, false);
            }
        }

        // --- finished files & seeding ---
        for t in &rows {
            let Ok(h) = handle(&app, &t.hash) else { continue };
            let stats = h.stats();
            let lens: Vec<u64> = h.with_metadata(|m| m.file_infos.iter().map(|f| f.len).collect()).unwrap_or_default();
            let paths: Vec<PathBuf> = h.with_metadata(|m| m.file_infos.iter().map(|f| f.relative_filename.clone()).collect()).unwrap_or_default();
            for item in app.db.items(&crate::db::ItemQuery { source: t.source_id, limit: Some(100_000), ..Default::default() }).unwrap_or_default() {
                if item.status == "done" || item.status == "error" || scanning.contains(&item.id) { continue; }
                let Some(idx) = item.url.rsplit('/').next().and_then(|x| x.parse::<usize>().ok()) else { continue };
                let (Some(len), Some(done)) = (lens.get(idx), stats.file_progress.get(idx)) else { continue };
                if done < len { continue; }
                let path = Path::new(&t.folder).join(&paths[idx]);
                scanning.insert(item.id);
                match protect::check_file(&app, &path, true).await {
                    Ok(()) => app.db.set_done(item.id, &path.to_string_lossy(), &find_subs(&path), false),
                    Err(msg) => app.db.set_status(item.id, "error", None, &msg),
                }
                scanning.remove(&item.id);
            }
            // Unselected files can be created empty (or partly) on disk; remove them so nothing
            // you didn't choose — like a blocked .exe — is left lying around.
            let key = format!("{}:{}", t.hash, t.added_at);
            if stats.finished && !cleaned.contains(&key) {
                cleaned.insert(key);
                for (idx, rel) in paths.iter().enumerate() {
                    if !t.files.contains(&(idx as i64)) {
                        let p = Path::new(&t.folder).join(rel);
                        if p.is_file() { let _ = std::fs::remove_file(&p); }
                    }
                }
                let _ = std::fs::remove_dir(Path::new(&t.folder).join(".pad"));
            }
            if stats.finished && !h.is_paused() && !t.auto_paused {
                let ratio = if stats.total_bytes > 0 { stats.uploaded_bytes as f64 / stats.total_bytes as f64 } else { 0.0 };
                let stop = match s.seed_mode.as_str() {
                    "always" => false,
                    "ratio" => ratio >= s.seed_ratio,
                    _ => true,
                };
                if stop {
                    let _ = sess.pause(&h).await;
                }
            }
        }
    }
}

/// Subtitles shipped next to a video (same name, .srt/.vtt) — .vtt plays directly in the browser.
fn find_subs(video: &Path) -> Value {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem().map(|s| s.to_string_lossy().to_string())) else { return json!([]) };
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with(&stem) && n.ends_with(".vtt") {
                let lang: String = n[stem.len()..n.len() - 4].trim_matches('.').chars().take(12).collect();
                out.push(json!({ "lang": if lang.is_empty() { "Subtitles".to_string() } else { lang }, "path": e.path().to_string_lossy() }));
            }
        }
    }
    Value::Array(out)
}

pub fn status(app: &App) -> Value {
    let s = app.settings();
    json!({
        "engine": app.torrents.session.get().is_some(),
        "engine_error": app.torrents.start_error.lock().unwrap().clone(),
        "killswitch": s.killswitch,
        "vpn_adapter": s.vpn_adapter,
        "vpn_ip": protect::adapter_up(&s.vpn_adapter).map(|ip| ip.to_string()),
        "blocked": app.torrents.blocked.load(Ordering::Relaxed),
        "bound_to": app.torrents.bound_to.lock().unwrap().clone(),
        "proxy": !s.proxy_url.trim().is_empty(),
        "blocklist": !s.blocklist_url.trim().is_empty(),
        "adapters": protect::adapters(),
        "scanner": protect::scanner_name(),
        "log": protect::read_log(app, 40),
        "dir": torrent_dir(app).to_string_lossy(),
    })
}

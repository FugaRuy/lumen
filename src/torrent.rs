//! Built-in BitTorrent client (librqbit): inspect before downloading, pick files,
//! stream while downloading, VPN kill switch, seeding rules and virus scanning.
use crate::{db::Entry, protect, tools::safe_name, App};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use librqbit::{
    api::TorrentIdOrHash, dht::Id20, limits::LimitsConfig, AddTorrent, AddTorrentOptions, AddTorrentResponse,
    ConnectionOptions, ListenerOptions, Session, SessionOptions, SessionPersistenceConfig, TorrentStatsState,
};
use serde_json::{json, Value};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    net::SocketAddr,
    num::NonZeroU32,
    path::{Path, PathBuf},
    str::FromStr,
    sync::{atomic::{AtomicBool, Ordering}, Arc},
    time::Duration,
};

#[derive(Default)]
pub struct Torrents {
    pub session: parking_lot::RwLock<Option<Arc<Session>>>,
    starting: tokio::sync::Mutex<()>,
    pub start_error: Mutex<Option<String>>,
    /// .torrent data from "inspect", kept until the user confirms which files to download.
    /// Looked-up torrents: details, name, files, and the people who were sharing it a moment ago.
    pending: Mutex<HashMap<String, (bytes::Bytes, String, Vec<(usize, String, u64)>, Vec<SocketAddr>)>>,
    /// True while the kill switch is holding torrents back (VPN down).
    pub blocked: AtomicBool,
    /// Torrents being played: how many readers, and when the last one was there.
    watched: Mutex<HashMap<String, (usize, std::time::Instant)>>,
    bound_to: Mutex<Option<String>>,
    /// The VPN connection the engine was started on (protect::adapter_key).
    bound_name: Mutex<String>,
}

fn session(app: &App) -> Result<Arc<Session>> {
    current(app).ok_or_else(|| {
        anyhow!(app.torrents.start_error.lock().clone().unwrap_or_else(|| "Torrent engine is starting…".into()))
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
        } else if s.vpn_adapter == protect::AUTO {
            "Torrents only run with a VPN, and none is connected. Connect it and try again.".into()
        } else {
            format!("Blocked by kill switch: your VPN ({}) is not connected.", s.vpn_adapter)
        })
    } else {
        None
    }
}

/// A reader of a torrent's file; while one is around (and shortly after) the torrent counts as being watched.
pub struct Watching(App, String);
impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(w) = self.0.torrents.watched.lock().get_mut(&self.1) { *w = (w.0.saturating_sub(1), std::time::Instant::now()); }
    }
}
/// The stream together with its `Watching`, so both end at the same moment.
pub struct Watched<R>(pub R, pub Watching);
impl<R: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Watched<R> {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

/// Marks a torrent as being watched, and wakes it if it was only waiting for Wi-Fi.
pub async fn watch(app: &App, hash: &str) -> Watching {
    app.torrents.watched.lock().entry(hash.to_string()).or_insert((0, std::time::Instant::now())).0 += 1;
    if app.db.torrents().iter().any(|t| t.hash == hash && t.auto_paused) { let _ = set_paused(app, hash, false).await; }
    Watching(app.clone(), hash.to_string())
}
fn is_watched(app: &App, hash: &str) -> bool {
    app.torrents.watched.lock().get(hash).is_some_and(|(n, at)| *n > 0 || at.elapsed() < Duration::from_secs(30))
}

/// Start (or restart) the torrent engine.
///
/// With the kill switch on, the engine only ever starts *pinned to the VPN adapter*: every socket
/// (peers, DHT, trackers, incoming) is bound to it, so if the VPN is down nothing can leak — the
/// engine simply waits. There is no unprotected fallback.
pub async fn start(app: App) {
    let _lock = app.torrents.starting.lock().await;
    let old = app.torrents.session.write().take();
    if let Some(old) = old {
        old.stop().await;
    }
    *app.torrents.bound_to.lock() = None;
    let s = app.settings();
    let dir = torrent_dir(&app);
    let _ = std::fs::create_dir_all(&dir);
    let proxy = Some(s.proxy_url.trim().to_string()).filter(|p| !p.is_empty());

    if s.killswitch && protect::adapter_up(&s.vpn_adapter).is_none() {
        *app.torrents.start_error.lock() = Some(format!(
            "Waiting for your VPN{} to connect. Torrents stay off until then.",
            if s.vpn_adapter.is_empty() || s.vpn_adapter == protect::AUTO { String::new() } else { format!(" ({})", s.vpn_adapter) }
        ));
        app.torrents.blocked.store(true, Ordering::Relaxed);
        return; // sync_loop starts us once the VPN is up
    }
    let vpn_ip = if s.killswitch { protect::adapter_up(&s.vpn_adapter) } else { None };
    let (vpn_name, key) = (protect::adapter_name(&s.vpn_adapter), protect::adapter_key(&s.vpn_adapter));
    *app.torrents.bound_name.lock() = if s.killswitch { key } else { String::new() };

    let build = |v4: bool| {
        let fast = s.stream_profile != "balanced";
        let ultra = s.stream_profile == "ultra";
        let mut listen = ListenerOptions { enable_upnp_port_forwarding: s.upnp && proxy.is_none(), ..Default::default() };
        // Faster profiles also accept uTP peers (many home users only reachable that way).
        if fast { listen.mode = librqbit::ListenerMode::TcpAndUtp; }
        if v4 {
            listen.listen_addr = SocketAddr::from(([0, 0, 0, 0], 0));
            listen.ipv4_only = true;
        }
        if let Some(ip) = vpn_ip {
            listen.listen_addr = SocketAddr::new(ip, 0);
            listen.ipv4_only = true;
        }
        SessionOptions {
            fastresume: true,
            persistence: Some(SessionPersistenceConfig::Json { folder: Some(app.data.join("torrents")) }),
            // Proxy mode: only what can go through the proxy is allowed — no DHT, no local
            // discovery, no incoming connections.
            listen: if proxy.is_some() { None } else { Some(listen) },
            dht: if proxy.is_some() { None } else { Some(Default::default()) },
            disable_local_service_discovery: proxy.is_some() || s.killswitch,
            connect: Some(ConnectionOptions {
                proxy_url: proxy.clone(),
                // Give up on slow peers quickly and move on to responsive ones.
                peer_opts: fast.then(|| librqbit::PeerConnectionOptions {
                    connect_timeout: Some(Duration::from_secs(if ultra { 2 } else { 4 })),
                    read_write_timeout: Some(Duration::from_secs(if ultra { 10 } else { 20 })),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            bind_device_name: s.killswitch.then(|| vpn_name.clone()),
            ratelimits: LimitsConfig {
                upload_bps: NonZeroU32::new(s.ul_limit_kb.saturating_mul(1024)),
                download_bps: NonZeroU32::new(s.dl_limit_kb.saturating_mul(1024)),
            },
            watch_only: app.db.torrents().into_iter().filter(|t| !t.watch_only.is_empty())
                .filter_map(|t| Some((parse_hash(&t.hash).ok()?, t.watch_only.iter().map(|f| *f as usize).collect()))).collect(),
            blocklist_url: Some(s.blocklist_url.trim().to_string()).filter(|b| !b.is_empty()),
            peer_limit: if s.peer_limit > 0 { Some(s.peer_limit as usize) } else if ultra { Some(400) } else if fast { Some(200) } else { None },
            ipv4_only: v4 || vpn_ip.is_some(),
            ..Default::default()
        }
    };

    // IPv6 first, then IPv4-only for PCs with IPv6 turned off. Both keep the VPN binding.
    let mut res = Session::new_with_opts(dir.clone(), build(false)).await;
    if res.is_err() {
        res = Session::new_with_opts(dir.clone(), build(true)).await;
    }
    match res {
        Ok(sess) => {
            *app.torrents.bound_to.lock() = vpn_ip.map(|ip| format!("{} ({ip})", vpn_name));
            *app.torrents.session.write() = Some(sess);
            *app.torrents.start_error.lock() = None;
            app.torrents.blocked.store(false, Ordering::Relaxed);
            println!("  Torrent engine ready{}", if vpn_ip.is_some() { " (pinned to VPN)" } else { "" });
        }
        Err(e) => {
            let msg = if s.killswitch {
                format!("Couldn't pin torrents to {}. They stay off to protect you ({e:#})", if s.vpn_adapter == protect::AUTO { "your VPN" } else { &s.vpn_adapter })
            } else {
                format!("Torrent engine failed to start: {e:#}")
            };
            eprintln!("  {msg}");
            *app.torrents.start_error.lock() = Some(msg);
        }
    }
}

pub fn current(app: &App) -> Option<Arc<Session>> {
    app.torrents.session.read().clone()
}

/// How far a torrent is: what you wanted to have (its downloads), and apart from that what stayed of what you watched.
#[derive(Default, Debug)]
struct Far { done: u64, total: u64, kept: u64, watched: u64 }
impl Far {
    /// Nothing (more) to download: what's left is only fetched while somebody watches it.
    fn got_all(&self) -> bool { self.done >= self.total }
}
fn far(t: &crate::db::TorrentRow, h: &librqbit::ManagedTorrent, st: &librqbit::TorrentStats) -> Far {
    if t.watch_only.is_empty() { return Far { done: st.progress_bytes, total: st.total_bytes.max(1), ..Default::default() }; }
    let lens: Vec<u64> = h.with_metadata(|m| m.file_infos.iter().map(|f| f.len).collect()).unwrap_or_default();
    let mut far = Far::default();
    for f in &t.files {
        let (len, have) = (lens.get(*f as usize).copied().unwrap_or(0), st.file_progress.get(*f as usize).copied().unwrap_or(0));
        if t.watch_only.contains(f) { far.kept += have; far.watched += len; } else { far.done += have; far.total += len; }
    }
    far
}

/// Torrents that are downloading now: name and how far (0..100). (Not those you only watch.)
pub fn downloading(app: &App) -> Vec<(String, f32)> {
    app.db.torrents().iter().filter_map(|t| {
        let h = handle(app, &t.hash).ok()?;
        let st = h.stats();
        let far = far(t, &h, &st);
        if st.finished || far.got_all() || !matches!(st.state, TorrentStatsState::Live | TorrentStatsState::Initializing { paused: false }) { return None; }
        Some((t.name.clone(), (far.done as f64 / far.total.max(1) as f64 * 100.0) as f32))
    }).collect()
}
/// What a movie that's still loading is waiting for, in words. None = nothing to say.
pub fn waiting_for(app: &App, hash: &str) -> Option<(String, f64)> {
    if app.torrents.blocked.load(Ordering::Relaxed) { return Some(("Waiting for your VPN…".into(), 0.0)); }
    let st = handle(app, hash).ok()?.stats();
    if matches!(st.state, TorrentStatsState::Initializing { .. }) {
        let p = if st.total_bytes > 0 { st.progress_bytes * 100 / st.total_bytes } else { 0 };
        return Some((if p > 0 { format!("Checking the file… {p} %") } else { "Getting ready…".into() }, 0.0));
    }
    let live = st.live?;
    let peers = &live.snapshot.peer_stats;
    // (mbps here is megabytes per second)
    let speed = live.download_speed.mbps;
    Some((match peers.live {
        0 if peers.seen == 0 => "Looking for people who share this…".into(),
        0 => format!("Found {} people, connecting…", peers.seen),
        n if speed < 0.05 => format!("Connected to {n}, waiting for the first part…"),
        1 => format!("Loading from 1 person · {}", crate::measure::speed(speed * 1_048_576.0)),
        n => format!("Loading from {n} people · {}", crate::measure::speed(speed * 1_048_576.0)),
    }, speed))
}

/// Unfinished ones that were paused because there's no Wi-Fi or VPN.
pub fn waiting(app: &App) -> bool {
    app.db.torrents().iter().any(|t| t.auto_paused && handle(app, &t.hash).map_or(true, |h| { let st = h.stats(); !st.finished && !far(t, &h, &st).got_all() }))
}
/// Something that still has to be downloaded (not what you only watched).
pub fn unfinished(app: &App) -> bool {
    app.db.torrents().iter().any(|t| handle(app, &t.hash).is_ok_and(|h| { let st = h.stats(); !st.finished && !far(t, &h, &st).got_all() && (t.auto_paused || !matches!(st.state, TorrentStatsState::Paused)) }))
}
/// Torrents you started yourself although they'd have to wait for the night.
static NOW: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);
pub fn wanted_now(hash: &str) { NOW.lock().insert(hash.to_string()); }

pub fn seeding(app: &App) -> bool {
    app.db.torrents().iter().any(|t| handle(app, &t.hash).is_ok_and(|h| { let st = h.stats(); st.finished && matches!(st.state, TorrentStatsState::Live) }))
}

fn parse_hash(h: &str) -> Result<Id20> {
    Id20::from_str(h).map_err(|_| anyhow!("bad torrent hash"))
}

fn handle(app: &App, hash: &str) -> Result<Arc<librqbit::ManagedTorrent>> {
    session(app)?.get(TorrentIdOrHash::Hash(parse_hash(hash)?)).ok_or_else(|| anyhow!("Torrent not found"))
}

/// The names of the files in a torrent you have, in its own order.
pub fn names(app: &App, hash: &str) -> Vec<String> {
    handle(app, hash).ok().and_then(|h| h.with_metadata(|m| m.file_infos.iter().map(|f| f.relative_filename.to_string_lossy().replace('\\', "/")).collect()).ok()).unwrap_or_default()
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
    // Already in your list? Use what we know instead of asking peers again.
    let known = match &add {
        AddTorrent::Url(u) => magnet_hash(u).and_then(|h| sess.get(TorrentIdOrHash::Hash(h))),
        _ => None,
    };
    // Looked up a moment ago: no need to ask people for its details again.
    let looked_up = match &add {
        AddTorrent::Url(u) if known.is_none() => magnet_hash(u).and_then(|h| app.torrents.pending.lock().get(&h.as_string()).map(|p| (p.0.clone(), p.3.clone()))),
        _ => None,
    };
    let (add, known_peers) = match looked_up { Some((b, p)) => (AddTorrent::TorrentFileBytes(b), p), None => (add, vec![]) };
    let res = match known {
        Some(h) => AddTorrentResponse::AlreadyManaged(h.id(), h),
        None => {
            let opts = AddTorrentOptions { list_only: true, ..Default::default() };
            tokio::time::timeout(Duration::from_secs(120), sess.add_torrent(add, Some(opts)))
                .await
                .map_err(|_| anyhow!("Couldn't find this torrent's details in 2 minutes. It may have no active peers."))??
        }
    };
    // A torrent that's already in your list (e.g. another episode from the same season pack)
    // is read from its stored details instead.
    let (info_hash, name_opt, raw_files, torrent_bytes, peers) = match res {
        AddTorrentResponse::ListOnly(r) => (r.info_hash, r.info.name().map(|n| n.to_string()), file_list(&r.info), r.torrent_bytes.clone(), r.seen_peers),
        AddTorrentResponse::AlreadyManaged(_, h) => {
            let (n, fl, b) = h.with_metadata(|m| (m.info.name().map(|x| x.to_string()), file_list(&m.info), m.torrent_bytes.clone()))?;
            (h.info_hash(), n, fl, b, vec![])
        }
        AddTorrentResponse::Added(..) => bail!("unexpected response"),
    };

    let s = app.settings();
    let name = name_opt.unwrap_or_else(|| info_hash.as_string());
    let mut files = vec![];
    let mut classified = vec![];
    for (idx, (path, len, padding)) in raw_files.into_iter().enumerate() {
        if padding {
            classified.push((path, len, "padding"));
            continue; // alignment filler, not a real file
        }
        let (kind, reason) = protect::classify(&path, &s.risky_ext);
        classified.push((path.clone(), len, kind));
        let selected = matches!(kind, "video" | "audio" | "subtitle");
        files.push(json!({ "idx": idx, "path": path, "len": len, "kind": kind, "reason": reason, "selected": selected,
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
    let hash = info_hash.as_string();
    let already = app.db.torrents().iter().any(|t| t.hash == hash);
    let peers = if peers.is_empty() { known_peers } else { peers };
    let peers_seen = peers.len();
    app.torrents.pending.lock().insert(hash.clone(), (torrent_bytes, name.clone(), plain, peers));
    Ok(json!({
        "hash": hash, "name": name, "files": files, "warnings": warnings, "already": already,
        "total": classified.iter().map(|f| f.1).sum::<u64>(), "peers_seen": peers_seen,
    }))
}

/// The info hash inside a magnet link (hex form).
fn magnet_hash(u: &str) -> Option<Id20> {
    let lower = u.to_lowercase();
    let i = lower.find("urn:btih:")? + 9;
    let h: String = lower[i..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    if h.len() == 40 { return parse_hash(&h).ok(); }
    // (some sites write it in 32 letters: base32)
    if h.len() != 32 { return None; }
    let (mut hex, mut have, mut bits) = (String::new(), 0u64, 0);
    for c in h.bytes() {
        have = have << 5 | match c { b'a'..=b'z' => c - b'a', b'2'..=b'7' => c - b'2' + 26, _ => return None } as u64;
        bits += 5;
        while bits >= 4 { bits -= 4; hex.push(char::from_digit((have >> bits & 15) as u32, 16)?); }
        have &= (1 << bits) - 1;
    }
    parse_hash(&hex).ok()
}

fn file_list(info: &librqbit::ValidatedTorrentMetaV1Info<librqbit::ByteBufOwned>) -> Vec<(String, u64, bool)> {
    info.iter_file_details()
        .map(|f| {
            let path = f.filename.to_pathbuf().to_string_lossy().replace('\\', "/");
            let pad = f.attrs().padding || path.starts_with(".pad/");
            (path, f.len, pad)
        })
        .collect()
}

pub fn episode_numbers(name: &str) -> (Option<i64>, Option<i64>) {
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

/// How much room a file takes on the phone (a film that's half there takes half, whatever its size says).
fn taken(p: &Path) -> u64 {
    #[cfg(unix)]
    { use std::os::unix::fs::MetadataExt; std::fs::metadata(p).map(|m| (m.blocks() * 512).min(m.len())).unwrap_or(0) }
    #[cfg(not(unix))]
    { std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) }
}

/// Start downloading the chosen files; `watch`: only what is played of them (see `watch_only`). Returns the library
/// source id and the first playable item.
pub async fn add(app: &App, hash: &str, wanted: Vec<usize>, watch: bool) -> Result<Value> {
    let (bytes, name, files, peers) = app.torrents.pending.lock().get(hash).cloned()
        .ok_or_else(|| anyhow!("Look the torrent up again first"))?;
    let sess = session(app)?;
    let s = app.settings();

    // Re-check the protection rules server-side, whatever the page sent.
    let path_of = |i: usize| files.iter().find(|f| f.0 == i).map(|f| f.1.clone());
    let mut chosen: Vec<usize> = wanted.into_iter().filter(|i| path_of(*i).is_some()).collect();
    if s.block_risky {
        let before = chosen.len();
        chosen.retain(|i| path_of(*i).is_some_and(|p| protect::classify(&p, &s.risky_ext).0 != "risky"));
        if before != chosen.len() {
            protect::log(app, "blocked", &format!("{}: skipped {} risky file(s)", name, before - chosen.len()));
        }
    }
    // Adding more files to a torrent you already have keeps the earlier ones, and what was a download stays one.
    let had = app.db.torrents().into_iter().find(|t| t.hash == hash);
    let (had_files, had_watched): (Vec<usize>, Vec<usize>) = had.map(|t| (t.files.iter().map(|f| *f as usize).collect(), t.watch_only.iter().map(|f| *f as usize).collect())).unwrap_or_default();
    let mut watch_only: Vec<usize> = if watch {
        had_watched.iter().copied().chain(chosen.iter().copied().filter(|f| !had_files.contains(f))).collect()
    } else {
        had_watched.iter().copied().filter(|f| !chosen.contains(f)).collect()
    };
    watch_only.sort();
    watch_only.dedup();
    chosen.extend(had_files);
    chosen.sort();
    chosen.dedup();
    if chosen.is_empty() {
        bail!("No files selected (risky files are blocked by your protection settings)");
    }

    let folder = torrent_dir(app).join(safe_name(&name));
    // (a full phone says so now, not at 80 %)
    if !watch {
        let need: u64 = files.iter().filter(|f| chosen.contains(&f.0) && !watch_only.contains(&f.0)).map(|f| f.2.saturating_sub(taken(&folder.join(&f.1)))).sum();
        if folder.ancestors().find(|p| p.exists()).and_then(|p| fs4::available_space(p).ok()).is_some_and(|free| free < need + (100 << 20)) { bail!(crate::fetch::FULL); }
    }
    let blocked = kill_switch_blocks(app);
    let profile = app.settings().stream_profile;
    let opts = AddTorrentOptions {
        // Ask trackers for fresh peers more often on the faster profiles.
        force_tracker_interval: match profile.as_str() { "ultra" => Some(Duration::from_secs(60)), "fast" => Some(Duration::from_secs(120)), _ => None },
        only_files: Some(chosen.clone()),
        watch_only: watch_only.iter().copied().collect(),
        output_folder: Some(folder.to_string_lossy().to_string()),
        overwrite: true,
        paused: blocked.is_some(),
        // No need to go and find them all over again.
        initial_peers: Some(peers).filter(|p| !p.is_empty()),
        ..Default::default()
    };
    match sess.add_torrent(AddTorrent::TorrentFileBytes(bytes), Some(opts)).await? {
        AddTorrentResponse::Added(..) => {}
        AddTorrentResponse::AlreadyManaged(_, h) => {
            h.set_watch_only(watch_only.iter().copied().collect());
            sess.update_only_files(&h, &chosen.iter().copied().collect()).await?;
        }
        AddTorrentResponse::ListOnly(_) => bail!("unexpected list-only response"),
    }

    // Put the playable files into the library as a "series" so progress tracking just works.
    let src = app.db.upsert_source(&format!("torrent:{hash}"), &name, "torrent", "")?;
    let mut media: Vec<&(usize, String, u64)> = files.iter()
        .filter(|f| chosen.contains(&f.0) && matches!(protect::classify(&f.1, "").0, "video" | "audio"))
        .collect();
    media.sort_by_key(|a| natural_key(&a.1));
    let mut first = None;
    for (n, (idx, path, _)) in media.iter().enumerate() {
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
            ..Default::default()
        };
        let (id, _) = app.db.insert_item(src, &e)?;
        if !watch_only.contains(idx) && app.db.item(id).is_some_and(|i| i.status != "done") {
            app.db.set_status(id, "downloading", Some("torrent"), "");
        }
        first.get_or_insert(id);
    }
    app.db.add_torrent(hash, &name, src, &folder.to_string_lossy(), &chosen, &watch_only)?;
    // It had everything it was asked for before, so it stood still: there's something to do again (sync_loop starts it).
    if handle(app, hash).is_ok_and(|h| h.is_paused()) { app.db.set_auto_paused(hash, true); }
    // The player will be there in a moment.
    if watch { app.torrents.watched.lock().entry(hash.to_string()).or_insert((0, std::time::Instant::now())).1 = std::time::Instant::now(); }
    app.torrents.pending.lock().remove(hash);
    protect::log(app, "info", &format!("Added torrent: {name} ({} file(s))", chosen.len()));
    Ok(json!({ "source": src, "first": first, "paused_by_killswitch": blocked }))
}

/// Something from your library whose torrent isn't here any more (removed to make room, or this is another phone and the
/// library came from a backup): looks it up again, to watch it. `rest`: "hash/file".
pub async fn again(app: &App, rest: &str) -> Result<()> {
    let Some((hash, file)) = rest.split_once('/') else { return Ok(()) };
    if current(app).is_none() || handle(app, hash).is_ok() { return Ok(()); }
    let magnet = app.db.kv(&format!("magnet:{hash}")).unwrap_or_else(|| hash.to_string());
    let info = inspect(app, Some(magnet), None).await?;
    let mut pick: Vec<usize> = file.parse().ok().into_iter().collect();
    pick.extend(info["files"].as_array().into_iter().flatten().filter(|f| f["kind"] == "subtitle").filter_map(|f| f["idx"].as_u64()).map(|i| i as usize));
    // (its old entry may still be in the list, from before)
    if app.db.torrents().iter().any(|t| t.hash == hash) { app.db.delete_torrent(hash); }
    add(app, hash, pick, true).await?;
    Ok(())
}

/// Download the rest of something you only watched so far: one file ("hash/3" → 3), or all of them. false = nothing to do.
pub fn get_rest(app: &App, hash: &str, file: Option<i64>) -> bool {
    let Some(t) = app.db.torrents().into_iter().find(|t| t.hash == hash) else { return false };
    let (get, left): (Vec<i64>, Vec<i64>) = t.watch_only.iter().partition(|f| file.is_none() || file == Some(**f));
    if get.is_empty() { return false; }
    app.db.set_watch_only(hash, &left);
    if let Ok(h) = handle(app, hash) { h.set_watch_only(left.iter().map(|f| *f as usize).collect()); if h.is_paused() { app.db.set_auto_paused(hash, true); } }
    for f in get {
        if let Some(it) = app.db.item_by_url(&format!("torrent:{hash}/{f}")).and_then(|id| app.db.item(id)) {
            if it.status != "done" { app.db.set_status(it.id, "downloading", Some("torrent"), ""); }
        }
    }
    // (sync_loop wakes it if it was asleep)
    true
}

/// Downloads one file of a torrent: the rest of what you watched, or all of it, also when the torrent itself was let go.
pub fn fetch(app: &App, it: &crate::db::Item) -> bool {
    let Some((hash, idx)) = it.url.strip_prefix("torrent:").and_then(|r| r.split_once('/')).and_then(|(h, i)| Some((h.to_string(), i.parse::<usize>().ok()?))) else { return false };
    if it.status == "done" && Path::new(&it.file).exists() { return false; }
    if get_rest(app, &hash, Some(idx as i64)) { return true; }
    let known = handle(app, &hash).is_ok();
    if known && it.status == "downloading" { return false; }
    app.db.set_status(it.id, "downloading", Some("torrent"), "");
    let (app, id) = (app.clone(), it.id);
    tokio::spawn(async move {
        let r = async {
            let files = if known { waiting_again(&app, &hash)? } else {
                let magnet = app.db.kv(&format!("magnet:{hash}")).unwrap_or_else(|| hash.clone());
                inspect(&app, Some(magnet), None).await?;
                if app.db.torrents().iter().any(|t| t.hash == hash) { app.db.delete_torrent(&hash); }
                app.torrents.pending.lock().get(&hash).map(|p| p.2.iter().map(|f| f.1.clone()).collect()).unwrap_or_default()
            };
            let mut pick = vec![idx];
            if let Some(p) = files.get(idx) { pick.extend(crate::subs::belongs(p, &files).into_iter().map(|x| x.0)); }
            add(&app, &hash, pick, false).await
        }.await;
        if let Err(e) = r { app.db.set_status(id, "error", None, &crate::words::once(&format!("{e:#}"))); }
    });
    true
}
/// Puts a torrent you have where `add` looks for it, and gives the names of its files.
fn waiting_again(app: &App, hash: &str) -> Result<Vec<String>> {
    let h = handle(app, hash)?;
    let (bytes, files) = h.with_metadata(|m| (m.torrent_bytes.clone(), m.file_infos.iter().enumerate().map(|(i, f)| (i, f.relative_filename.to_string_lossy().replace('\\', "/"), f.len)).collect::<Vec<_>>()))?;
    let names = files.iter().map(|f| f.1.clone()).collect();
    app.torrents.pending.lock().insert(hash.into(), (bytes, h.name().unwrap_or_default(), files, vec![]));
    Ok(names)
}

/// Stop downloading one file: what's there of it stays, for when you watch it or go on.
pub fn stop_file(app: &App, it: &crate::db::Item) {
    let Some((hash, idx)) = it.url.strip_prefix("torrent:").and_then(|r| r.split_once('/')).and_then(|(h, i)| Some((h, i.parse::<i64>().ok()?))) else { return };
    app.db.set_status(it.id, "remote", None, "");
    let Some(t) = app.db.torrents().into_iter().find(|t| t.hash == hash) else { return };
    let mut only = t.watch_only.clone();
    if !only.contains(&idx) { only.push(idx); }
    app.db.set_watch_only(hash, &only);
    if let Ok(h) = handle(app, hash) { h.set_watch_only(only.iter().map(|f| *f as usize).collect()); }
}

/// Sort "Lecture 2" before "Lecture 10".
pub fn natural_key(s: &str) -> Vec<(String, u64)> {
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
    let sess = current(app);
    let list: Vec<Value> = rows.iter().map(|t| {
        // Episodes picked in Discover live under their show: open that instead of the empty torrent entry.
        let source_id = app.db.items_with_url_prefix(&format!("torrent:{}/", t.hash)).first().and_then(|i| i.source_id).or(t.source_id);
        let mut v = json!({ "hash": t.hash, "name": t.name, "source_id": source_id, "folder": t.folder,
                            "files": t.files.len(), "added_at": t.added_at, "auto_paused": t.auto_paused });
        let h = sess.as_ref().and_then(|s| parse_hash(&t.hash).ok().and_then(|id| s.get(TorrentIdOrHash::Hash(id))));
        match h {
            Some(h) => {
                let stats = h.stats();
                let far = far(t, &h, &stats);
                // How far each file is that's wanted: {"12": 0.4}
                let lens: Vec<u64> = h.with_metadata(|m| m.file_infos.iter().map(|f| f.len).collect()).unwrap_or_default();
                v["each"] = t.files.iter().filter(|f| !t.watch_only.contains(f)).filter_map(|f| Some((f.to_string(), json!(*stats.file_progress.get(*f as usize)? as f64 / (*lens.get(*f as usize)?).max(1) as f64)))).collect::<serde_json::Map<_, _>>().into();
                let st = serde_json::to_value(stats).unwrap_or(Value::Null);
                v["state"] = st["state"].clone();
                v["error"] = st["error"].clone();
                v["finished"] = json!(st["finished"] == true || !t.watch_only.is_empty() && far.total > 0 && far.got_all());
                v["total"] = json!(far.total);
                v["done"] = json!(far.done);
                // Files that are only watched: how much of them stayed on the device.
                v["watched_files"] = json!(t.watch_only);
                v["kept"] = json!(far.kept);
                v["kept_of"] = json!(far.watched);
                v["uploaded"] = st["uploaded_bytes"].clone();
                v["down_mbps"] = st.pointer("/live/download_speed/mbps").cloned().unwrap_or(json!(0));
                v["up_mbps"] = st.pointer("/live/upload_speed/mbps").cloned().unwrap_or(json!(0));
                v["peers"] = st.pointer("/live/snapshot/peer_stats/live").cloned().unwrap_or(json!(0));
                v["eta"] = st.pointer("/live/time_remaining/duration/secs").and_then(|x| x.as_u64()).map(|s| json!(crate::measure::left_of(s))).unwrap_or(Value::Null);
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
    // Still checking its files: the loop starts it right after (see sync_loop).
    let later = !pause && matches!(h.stats().state, TorrentStatsState::Initializing { .. });
    if pause { sess.pause(&h).await?; } else if !later { sess.unpause(&h).await?; }
    app.db.set_auto_paused(hash, later);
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
    // A movie or episode picked in Watch stays under its title, but it's not on the device anymore.
    if delete_files { for i in app.db.items_with_url_prefix(&format!("torrent:{hash}/")) { app.db.clear_file(i.id); } }
    app.db.delete_torrent(hash);
    Ok(())
}

/// A finished file of a torrent was deleted: the torrent has to know, or it would say "I have that" for ever and never fetch it
/// again. It's let go (the other files stay), and goes on with what was still being downloaded.
pub fn file_gone(app: &App, it: &crate::db::Item) {
    let Some(hash) = it.url.strip_prefix("torrent:").and_then(|r| r.split_once('/')).map(|x| x.0.to_string()) else { return };
    let (app, id) = (app.clone(), it.id);
    tokio::spawn(async move {
        static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _one = ONE.lock().await;
        let Ok(paths) = waiting_again(&app, &hash) else { return };
        let left: Vec<usize> = app.db.items_with_url_prefix(&format!("torrent:{hash}/")).into_iter().filter(|i| i.id != id && i.status == "downloading").filter_map(|i| i.url.rsplit('/').next()?.parse().ok()).collect();
        let Ok(sess) = session(&app) else { return };
        if let Ok(k) = parse_hash(&hash) { let _ = sess.delete(TorrentIdOrHash::Hash(k), false).await; }
        app.db.delete_torrent(&hash);
        if left.is_empty() { app.torrents.pending.lock().remove(&hash); return; }
        let mut pick = left.clone();
        for v in left { if let Some(p) = paths.get(v) { pick.extend(crate::subs::belongs(p, &paths).into_iter().map(|x| x.0)); } }
        if let Err(e) = add(&app, &hash, pick, false).await { eprintln!("torrent: {}", crate::words::once(&e.to_string())); }
    });
}

/// Every 2 seconds: kill switch, finished files → library (after a virus scan), seeding rules.
pub async fn sync_loop(app: App) {
    let mut last_blocked: Option<bool> = None;
    let mut last_try = std::time::Instant::now() - Duration::from_secs(60);
    let mut scanning: std::collections::HashSet<i64> = Default::default();
    let mut cleaned: std::collections::HashSet<String> = Default::default();
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        // Kill switch: (re)start the engine pinned to the VPN when it (re)appears. The adapter
        // can come back with a new identity, so a fresh start is safer than just resuming.
        let ks = app.settings();
        if ks.killswitch {
            let up = protect::adapter_up(&ks.vpn_adapter).is_some();
            // Back after a break, or on another adapter (a phone's VPN can come back as "tun1").
            let reconnected = last_blocked == Some(true) || up && current(&app).is_some() && *app.torrents.bound_name.lock() != protect::adapter_key(&ks.vpn_adapter);
            if up && (reconnected || (current(&app).is_none() && last_try.elapsed() > Duration::from_secs(15))) {
                last_try = std::time::Instant::now();
                start(app.clone()).await;
                if current(&app).is_some() {
                    protect::log(&app, "info", "VPN connected: torrent engine started, pinned to the VPN");
                    last_blocked = Some(false);
                }
            }
        }
        let Some(sess) = current(&app) else {
            app.torrents.blocked.store(ks.killswitch, Ordering::Relaxed);
            if ks.killswitch && last_blocked != Some(true) {
                protect::log(&app, "warning", "VPN not connected: torrents are off");
                last_blocked = Some(true);
                let a = app.clone();
                tokio::spawn(async move { protect::record_home_ip(&a).await });
            }
            continue;
        };
        let s = app.settings();
        let rows = app.db.torrents();

        // --- kill switch ---
        let blocked = kill_switch_blocks(&app).is_some();
        app.torrents.blocked.store(blocked, Ordering::Relaxed);
        if last_blocked != Some(blocked) {
            if blocked && s.killswitch {
                protect::log(&app, "warning", "VPN not connected: all torrents paused by the kill switch");
                let a = app.clone();
                tokio::spawn(async move { protect::record_home_ip(&a).await });
            } else if last_blocked == Some(true) {
                protect::log(&app, "info", "VPN connected again: torrents resumed");
            }
            last_blocked = Some(blocked);
        }
        // ...and downloads that wait for Wi-Fi (unless you're watching that one).
        let no_wifi = crate::jobs::held(&app);
        let night = crate::jobs::night_wait(&app).is_some();
        for t in &rows {
            let Ok(h) = handle(&app, &t.hash) else { continue };
            // Only watched, and nobody's watching now: nothing to do until the player comes back.
            let idle = !t.watch_only.is_empty() && !is_watched(&app, &t.hash) && !matches!(h.stats().state, TorrentStatsState::Initializing { .. }) && far(t, &h, &h.stats()).got_all();
            let blocked = blocked || idle || ((no_wifi || night && !NOW.lock().contains(&t.hash)) && !is_watched(&app, &t.hash));
            if blocked && !h.is_paused() {
                let _ = sess.pause(&h).await;
                app.db.set_auto_paused(&t.hash, true);
            } else if !blocked && t.auto_paused {
                // Only once its files are checked: started before that, it would come out of the check paused for good.
                match h.stats().state {
                    TorrentStatsState::Paused => { let _ = sess.unpause(&h).await; }
                    TorrentStatsState::Initializing { .. } => {}
                    _ => app.db.set_auto_paused(&t.hash, false),
                }
            }
        }

        // --- finished files & seeding ---
        for t in &rows {
            let Ok(h) = handle(&app, &t.hash) else { continue };
            let stats = h.stats();
            let lens: Vec<u64> = h.with_metadata(|m| m.file_infos.iter().map(|f| f.len).collect()).unwrap_or_default();
            let paths: Vec<PathBuf> = h.with_metadata(|m| m.file_infos.iter().map(|f| f.relative_filename.clone()).collect()).unwrap_or_default();
            // By link, not by list: a movie or episode picked in Watch lives under its own title, not under the torrent.
            for item in app.db.items_with_url_prefix(&format!("torrent:{}/", t.hash)) {
                if item.status == "done" || item.status == "error" || scanning.contains(&item.id) { continue; }
                let Some(idx) = item.url.rsplit('/').next().and_then(|x| x.parse::<usize>().ok()) else { continue };
                let (Some(len), Some(done)) = (lens.get(idx), stats.file_progress.get(idx)) else { continue };
                if done < len { continue; }
                let path = Path::new(&t.folder).join(&paths[idx]);
                // (deleted a moment ago)
                if !path.exists() { if item.status == "downloading" { file_gone(&app, &crate::db::Item { id: 0, ..item }); } continue; }
                scanning.insert(item.id);
                match protect::check_file(&app, &path, true).await {
                    Ok(()) => { app.db.set_done(item.id, &path.to_string_lossy(), &json!([]), false); crate::subs::after_download(&app, item.id); }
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

pub fn status(app: &App) -> Value {
    let s = app.settings();
    json!({
        "engine": current(app).is_some(),
        "engine_error": app.torrents.start_error.lock().clone(),
        "killswitch": s.killswitch,
        "vpn_adapter": s.vpn_adapter,
        "vpn_ip": protect::adapter_up(&s.vpn_adapter).map(|ip| ip.to_string()),
        "blocked": app.torrents.blocked.load(Ordering::Relaxed),
        "bound_to": app.torrents.bound_to.lock().clone(),
        "proxy": !s.proxy_url.trim().is_empty(),
        "blocklist": !s.blocklist_url.trim().is_empty(),
        "adapters": protect::adapters(),
        "scanner": protect::scanner_name(),
        "log": protect::read_log(app, 40),
        "dir": torrent_dir(app).to_string_lossy(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnet_in_both_ways() {
        let hex = magnet_hash("magnet:?xt=urn:btih:0123456789abcdef0123456789ABCDEF01234567&dn=x");
        assert!(hex.is_some());
        assert_eq!(magnet_hash("magnet:?xt=urn:btih:AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH&dn=x"), hex);
        assert_eq!(magnet_hash("magnet:?xt=urn:btih:abc"), None);
    }

    #[test]
    fn natural_sort() {
        let mut v = vec!["Lecture 10.mp4", "Lecture 2.mp4", "Lecture 1.mp4"];
        v.sort_by_key(|s| natural_key(s));
        assert_eq!(v, ["Lecture 1.mp4", "Lecture 2.mp4", "Lecture 10.mp4"]);
    }

    #[test]
    fn episode_parsing() {
        assert_eq!(episode_numbers("Show.S02E05.1080p.mkv"), (Some(2), Some(5)));
        assert_eq!(episode_numbers("Lecture 3.mp4"), (None, None));
        assert_eq!(nice_title("folder/My_Talk.Part.1.mp4"), "My Talk Part 1");
    }
}

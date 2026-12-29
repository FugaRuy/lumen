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
use crate::jobs::METERED;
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
    /// Looked-up torrents, kept until you choose what to have of them.
    pending: Mutex<HashMap<String, Looked>>,
    /// True while the kill switch is holding torrents back (VPN down).
    pub blocked: AtomicBool,
    /// Torrents being played: how many readers, and when the last one was there.
    watched: Mutex<HashMap<String, (usize, std::time::Instant)>>,
    bound_to: Mutex<Option<String>>,
    /// The VPN connection the engine was started on (protect::adapter_key).
    bound_name: Mutex<String>,
}

/// A torrent that was looked up: its details, name, files (number, path, size), the people who were sharing it a moment ago, and
/// the link it came from.
#[derive(Clone, Default)]
struct Looked { bytes: bytes::Bytes, name: String, files: Vec<(usize, String, u64)>, peers: Vec<SocketAddr>, from: String }

fn session(app: &App) -> Result<Arc<Session>> {
    current(app).ok_or_else(|| {
        anyhow!(app.torrents.start_error.lock().clone().unwrap_or_else(|| "Torrents are still starting. Try again in a few seconds".into()))
    })
}

pub fn torrent_dir(app: &App) -> PathBuf {
    let s = app.settings();
    if s.torrent_dir.trim().is_empty() { PathBuf::from(&s.media_dir).join("Torrents") } else { PathBuf::from(s.torrent_dir.trim()) }
}

pub const NO_VPN: &str = "Torrents only play with your VPN on, and it isn't connected. Connect it and try again";
fn kill_switch_blocks(app: &App) -> Option<String> {
    let s = app.settings();
    if s.killswitch && protect::adapter_up(&s.vpn_adapter).is_none() {
        Some(if s.vpn_adapter.is_empty() {
            "Torrents only run with a VPN, and none is chosen. Settings → Advanced → Torrents".into()
        } else if s.vpn_adapter == protect::AUTO {
            "Torrents only run with a VPN, and none is connected. Connect it and try again.".into()
        } else {
            format!("Torrents only run with your VPN ({}), and it isn't connected", s.vpn_adapter)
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
                .filter_map(|t| Some((parse_hash(&t.hash).ok()?, t.watch_only.iter().map(|f| *f as usize).collect())))
                .chain(borrowed(&app).into_iter().filter_map(|(h, b)| Some((parse_hash(&h).ok()?, b.files.into_iter().collect())))).collect(),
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
            rest_borrowed(&app, true).await;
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
        Some((clean_name(&t.name), (far.done as f64 / far.total.max(1) as f64 * 100.0) as f32))
    }).collect()
}
/// What a movie that's still loading is waiting for, in words. None = nothing to say.
pub fn waiting_for(app: &App, hash: &str) -> Option<(String, f64)> {
    if app.torrents.blocked.load(Ordering::Relaxed) { return Some(("Waiting for your VPN…".into(), 0.0)); }
    let st = handle(app, hash).ok()?.stats();
    if st.error.as_deref().is_some_and(is_full) { return Some(("Your phone is full. Make some room to go on watching".into(), 0.0)); }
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

/// Which stretches of a movie that comes from a torrent are here already (parts of its length), at most 40: there you can jump
/// without waiting.
pub fn parts(app: &App, rest: &str) -> Vec<(f32, f32)> {
    let Some((hash, idx)) = rest.split_once('/').and_then(|(h, i)| Some((h, i.parse::<usize>().ok()?))) else { return vec![] };
    let Ok(h) = handle(app, hash) else { return vec![] };
    joined(h.parts_here(idx))
}
/// Neighbours that are nearly next to each other become one, until there are few enough to draw.
fn joined(mut l: Vec<(f64, f64)>) -> Vec<(f32, f32)> {
    let mut gap = 0.002;
    loop {
        let mut out: Vec<(f64, f64)> = vec![];
        for p in l { match out.last_mut() { Some(o) if p.0 - o.1 < gap => o.1 = p.1, _ => out.push(p) } }
        if out.len() <= 40 { return out.into_iter().filter(|p| p.1 - p.0 > 0.001).map(|p| (p.0 as f32, p.1 as f32)).collect(); }
        l = out;
        gap *= 1.6;
    }
}

/// Something from a feed with torrents that you want now: looks inside, and it becomes the video in it (the biggest one).
pub async fn from_feed(app: &App, it: &crate::db::Item, link: &str) -> Result<crate::db::Item> {
    // (right after Lumen started, the engine needs a moment)
    for _ in 0..60 { if current(app).is_some() || kill_switch_blocks(app).is_some() || app.torrents.start_error.lock().is_some() { break; } tokio::time::sleep(Duration::from_millis(500)).await; }
    let info = inspect(app, Some(link.to_string()), None).await?;
    let hash = info["hash"].as_str().unwrap_or("").to_string();
    let best = |kind: &str| info["files"].as_array().into_iter().flatten().filter(|f| f["kind"] == kind && f["locked"] != true).max_by_key(|f| f["len"].as_u64().unwrap_or(0)).and_then(|f| f["idx"].as_u64());
    let idx = best("video").or_else(|| best("audio")).ok_or_else(|| anyhow!("There's no video in this torrent"))?;
    app.db.set_kv(&format!("magnet:{hash}"), link);
    let url = format!("torrent:{hash}/{idx}");
    match app.db.item_id_by_url(&url) { Some(i) if i != it.id => app.db.item(i), _ => { app.db.set_url(it.id, &url); app.db.item(it.id) } }.ok_or_else(|| anyhow!("Not found"))
}

/// Watch one file of a torrent that was just looked up, without downloading it: with the subtitles that belong to it.
pub async fn watch_now(app: &App, hash: &str, idx: usize) -> Result<i64> {
    let turn = turn(hash);
    let _one = turn.lock().await;
    let names: Vec<(usize, String)> = app.torrents.pending.lock().get(hash).map(|l| l.files.iter().map(|f| (f.0, f.1.replace('\\', "/"))).collect()).unwrap_or_default();
    let paths: Vec<String> = names.iter().map(|f| f.1.clone()).collect();
    let mut pick = vec![idx];
    if let Some(at) = names.iter().position(|f| f.0 == idx) { pick.extend(crate::subs::belongs(&paths[at], &paths).into_iter().filter_map(|x| names.get(x.0).map(|f| f.0))); }
    if !names.is_empty() { let r = add(app, hash, pick, true).await?; if let Some(w) = r["paused_by_killswitch"].as_str() { bail!("{w}"); } }
    app.db.item_id_by_url(&format!("torrent:{hash}/{idx}")).ok_or_else(|| anyhow!("That can't be played. Take another file from the list"))
}

/// The start of a file, and its end (where many keep their table of contents): the next episode then starts at once.
pub async fn prime(app: &App, rest: &str) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let (hash, idx) = rest.split_once('/').and_then(|(h, i)| Some((h, i.parse::<usize>().ok()?))).ok_or_else(|| anyhow!("no file"))?;
    let _here = watch(app, hash).await;
    let h = handle(app, hash)?;
    let mut st = h.stream(idx).await?;
    let len = st.len();
    let mut b = vec![0u8; 1 << 16];
    for (from, many) in [(0, 6u64 << 20), (len.saturating_sub(1 << 20), 1 << 20)] {
        st.seek(std::io::SeekFrom::Start(from)).await?;
        let mut left = many.min(len - from);
        while left > 0 { let n = st.read(&mut b[..(left as usize).min(1 << 16)]).await?; if n == 0 { break; } left -= n as u64; }
    }
    Ok(())
}

/// How it is with one torrent, for the page about it.
pub fn about(app: &App, hash: &str) -> Option<Value> {
    let v = list(app).as_array()?.iter().find(|t| t["hash"] == hash)?.clone();
    let st = handle(app, hash).ok().map(|h| h.stats());
    let peers = st.as_ref().and_then(|s| s.live.as_ref()).map(|l| (l.snapshot.peer_stats.live, l.snapshot.peer_stats.seen)).unwrap_or_default();
    let (up, total) = st.as_ref().map(|s| (s.uploaded_bytes, s.total_bytes)).unwrap_or_default();
    Some(json!({ "name": v["name"], "state": v["state"], "total": v["total"], "done": v["done"], "kept": v["kept"], "kept_of": v["kept_of"], "files": v["files"],
        "connected": peers.0, "found": peers.1, "uploaded": up, "ratio": if total > 0 { up as f64 / total as f64 } else { 0.0 }, "added_at": v["added_at"], "goes": goes_at(app, hash), "link": link(app, hash) }))
}
/// The link to it, to give to somebody else.
pub fn link(app: &App, hash: &str) -> String {
    let own = app.db.kv(&format!("magnet:{hash}")).filter(|m| m.starts_with("magnet:"));
    own.unwrap_or_else(|| format!("magnet:?xt=urn:btih:{hash}{}", app.db.torrents().iter().find(|t| t.hash == hash).map(|t| format!("&dn={}", crate::words::enc(&t.name))).unwrap_or_default()))
}

// ---- What you only watched (you never asked to keep it) goes by itself, a few days after you last watched it, or sooner when
// the phone gets full. It stays in your list with where you were; when you go on, it's looked up again.
/// Free space Lumen wants to leave: below it, what was only watched goes first.
const TIGHT: u64 = 2 << 30;
/// When it goes by itself (0 = it stays).
pub fn goes_at(app: &App, hash: &str) -> i64 {
    let days = app.settings().streamed_days as i64;
    if days == 0 { return 0; }
    app.db.torrents().iter().find(|t| t.hash == hash).filter(|t| only_watched(app, t)).map_or(0, |t| last_watched(app, t) + days * 86_400)
}
fn last_watched(app: &App, t: &crate::db::TorrentRow) -> i64 {
    app.db.items_with_url_prefix(&format!("torrent:{}/", t.hash)).iter().map(|i| i.last_played).max().unwrap_or(0).max(t.added_at)
}
fn only_watched(app: &App, t: &crate::db::TorrentRow) -> bool {
    !t.watch_only.is_empty() && app.db.items_with_url_prefix(&format!("torrent:{}/", t.hash)).iter().all(|i| {
        let f = i.url.rsplit('/').next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(-1);
        !t.files.contains(&f) || t.watch_only.contains(&f)
    })
}
pub async fn tidy_streamed(app: &App) -> usize {
    let days = app.settings().streamed_days as i64;
    if days == 0 { return 0; }
    let free = || torrent_dir(app).ancestors().find(|p| p.exists()).and_then(|p| fs4::available_space(p).ok()).unwrap_or(u64::MAX);
    let mut l: Vec<(i64, String)> = app.db.torrents().iter().filter(|t| only_watched(app, t) && !is_watched(app, &t.hash)).map(|t| (last_watched(app, t), t.hash.clone())).collect();
    l.sort();
    let mut n = 0;
    for (at, hash) in l {
        let old = crate::db::now() - at;
        if old < days * 86_400 && (free() > TIGHT || old < 3600) { continue; }
        if let Err(e) = take_away(app, &hash, true, false).await { eprintln!("torrent: couldn't be tidied: {e}"); } else { n += 1; }
    }
    if n > 0 { println!("  {n} torrents that were only watched are gone"); }
    n
}

/// How big what you chose from it is.
pub fn size(app: &App, hash: &str) -> u64 {
    app.db.torrents().iter().find(|t| t.hash == hash).and_then(|t| { let h = handle(app, hash).ok()?; let st = h.stats(); Some(far(t, &h, &st).total) }).unwrap_or(0)
}
/// The ones `downloading` is about.
pub fn downloading_now(app: &App) -> Vec<String> {
    app.db.torrents().iter().filter(|t| handle(app, &t.hash).is_ok_and(|h| { let st = h.stats(); !st.finished && !far(t, &h, &st).got_all() && matches!(st.state, TorrentStatsState::Live | TorrentStatsState::Initializing { paused: false }) })).map(|t| t.hash.clone()).collect()
}
pub fn is_paused(app: &App, hash: &str) -> bool { handle(app, hash).is_ok_and(|h| { let st = h.stats(); !st.finished && matches!(st.state, TorrentStatsState::Paused | TorrentStatsState::Initializing { paused: true }) }) }
/// Finished ones that others can get from you.
pub fn sharing(app: &App) -> Vec<String> {
    app.db.torrents().iter().filter(|t| handle(app, &t.hash).is_ok_and(|h| { let st = h.stats(); st.finished && matches!(st.state, TorrentStatsState::Live) })).map(|t| t.hash.clone()).collect()
}
pub fn seeding(app: &App) -> bool { !sharing(app).is_empty() }

fn parse_hash(h: &str) -> Result<Id20> {
    Id20::from_str(h).map_err(|_| anyhow!("bad torrent hash"))
}

fn handle(app: &App, hash: &str) -> Result<Arc<librqbit::ManagedTorrent>> {
    session(app)?.get(TorrentIdOrHash::Hash(parse_hash(hash)?)).ok_or_else(|| anyhow!("That torrent isn't in Lumen any more"))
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
            if !looks_like_one(&bytes) { bail!("That isn't a .torrent file, or it's damaged"); }
            AddTorrent::TorrentFileBytes(bytes.into())
        }
        (Some(u), None) => {
            let u = u.trim().to_string();
            let is_hash = u.len() == 40 && u.chars().all(|c| c.is_ascii_hexdigit());
            let u = if is_hash { format!("magnet:?xt=urn:btih:{u}") } else { u };
            if !(u.starts_with("magnet:") || u.starts_with("http://") || u.starts_with("https://")) {
                bail!("Paste a magnet link or a link to a .torrent file");
            }
            AddTorrent::from_url(u)
        }
        _ => bail!("Nothing to add"),
    };
    let from = match &add { AddTorrent::Url(u) if u.starts_with("magnet:") => u.to_string(), _ => String::new() };
    // Already in your list? Use what we know instead of asking peers again.
    let known = match &add {
        AddTorrent::Url(u) => magnet_hash(u).and_then(|h| sess.get(TorrentIdOrHash::Hash(h))),
        _ => None,
    };
    // Looked up a moment ago: no need to ask people for its details again.
    let looked_up = match &add {
        AddTorrent::Url(u) if known.is_none() => magnet_hash(u).and_then(|h| app.torrents.pending.lock().get(&h.as_string()).map(|p| (p.bytes.clone(), p.peers.clone()))),
        _ => None,
    };
    let (add, known_peers) = match looked_up { Some((b, p)) => (AddTorrent::TorrentFileBytes(b), p), None => (add, vec![]) };
    let res = match known {
        Some(h) => AddTorrentResponse::AlreadyManaged(h.id(), h),
        None => {
            let opts = AddTorrentOptions { list_only: true, ..Default::default() };
            tokio::time::timeout(Duration::from_secs(120), sess.add_torrent(add, Some(opts)))
                .await
                .map_err(|_| anyhow!("Nobody who shares this answered. Try again later, or take another link"))?
                .map_err(|e| anyhow!(in_words(&format!("{e:#}"))))?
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
    let biggest = raw_files.iter().filter(|f| protect::classify(&f.0, "").0 == "video").map(|f| f.1).max().unwrap_or(0);
    for (idx, (path, len, padding)) in raw_files.into_iter().enumerate() {
        if padding {
            classified.push((path, len, "padding"));
            continue; // alignment filler, not a real file
        }
        let (kind, reason) = protect::classify(&path, &s.risky_ext);
        classified.push((path.clone(), len, kind));
        // (a minute out of it, to see how it looks: nobody wants that in the library)
        let sample = kind == "video" && len < biggest / 4 && crate::re!(r"(?i)(^|[^a-z])sample([^a-z]|$)").is_match(&path);
        let reason = if sample { Some("Only a short sample".into()) } else { reason };
        let selected = matches!(kind, "video" | "audio" | "subtitle") && !sample;
        files.push(json!({ "idx": idx, "path": path, "len": len, "kind": kind, "reason": reason, "selected": selected,
                           "locked": kind == "risky" && s.block_risky }));
    }
    // A torrent with no media at all (e.g. PDFs for a course): select everything that's safe.
    if !files.iter().any(|f| f["selected"] == true) {
        for f in files.iter_mut() {
            if f["kind"] != "risky" { f["selected"] = json!(true); }
        }
    }
    // The ones you have, or are getting.
    let hash = info_hash.as_string();
    let here = app.db.torrents().into_iter().find(|t| t.hash == hash);
    for f in files.iter_mut() {
        let i = f["idx"].as_i64().unwrap_or(-1);
        if here.as_ref().is_some_and(|t| t.files.contains(&i) && !t.watch_only.contains(&i)) { f["have"] = json!(true); f["selected"] = json!(false); }
    }
    // What they're called for a person: "Episode 3 · The Lake". (Release names all start the same, and the screen cuts them off before
    // they differ.)
    let show = crate::covers::parse_release(&name).title;
    let numbers: Vec<_> = files.iter().map(|f| if f["kind"] == "video" || f["kind"] == "subtitle" { numbered(f["path"].as_str().unwrap_or(""), &name) } else { (None, None) }).collect();
    let seasons: std::collections::HashSet<_> = numbers.iter().filter(|n| n.1.is_some()).map(|n| n.0).collect();
    for (f, (s, e)) in files.iter_mut().zip(numbers) {
        let path = f["path"].as_str().unwrap_or("").to_string();
        let stem = Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        f["title"] = json!(match (f["kind"].as_str(), e) {
            (Some("video"), Some(e)) => {
                let (n, t) = (match s { Some(s) if seasons.len() > 1 => format!("Season {s}, episode {e}"), _ => format!("Episode {e}") }, crate::media::nice_title(&stem, Some(e), &show));
                if t == format!("Episode {e}") { n } else { format!("{n} · {t}") }
            }
            (Some("subtitle"), _) => {
                let lang = crate::subs::code(stem.rsplit('.').next().unwrap_or(&stem));
                let what = if lang.is_empty() { "Subtitles".to_string() } else { format!("{} subtitles", crate::media::lang_name(lang)) };
                match e { Some(e) => format!("Episode {e} · {what}"), None => what }
            }
            (Some("video"), None) => crate::media::nice_title(&stem, None, ""),
            _ => path.rsplit('/').next().unwrap_or(&path).to_string(),
        });
    }
    // What it's about first, and 2 before 10.
    files.sort_by_cached_key(|f| (match f["kind"].as_str() { Some("video" | "audio") => 0, Some("subtitle") => 1, Some("risky") => 3, _ => 2 }, natural_key(f["path"].as_str().unwrap_or(""))));
    let plain: Vec<(usize, String, u64)> = classified.iter().enumerate().filter(|(_, f)| f.2 != "padding").map(|(i, f)| (i, f.0.clone(), f.1)).collect();
    classified.retain(|f| f.2 != "padding");
    let warnings = protect::torrent_warnings(&name, &classified);
    let already = here.is_some();
    let peers = if peers.is_empty() { known_peers } else { peers };
    let peers_seen = peers.len();
    let from = if from.is_empty() { app.torrents.pending.lock().get(&hash).map(|l| l.from.clone()).filter(|f| !f.is_empty()).unwrap_or_else(|| magnet_of(&hash, &torrent_bytes)) } else { from };
    {
        let mut p = app.torrents.pending.lock();
        if p.len() > 30 { p.clear(); } // (looked at, never taken)
        p.insert(hash.clone(), Looked { bytes: torrent_bytes, name: name.clone(), files: plain, peers, from });
    }
    Ok(json!({
        "hash": hash, "name": name, "title": clean_name(&name), "files": files, "warnings": warnings, "already": already,
        "total": classified.iter().map(|f| f.1).sum::<u64>(), "peers_seen": peers_seen,
    }))
}

/// A .torrent file starts with a list of names: "d8:announce…", "d4:info…".
pub fn looks_like_one(b: &[u8]) -> bool { b.first() == Some(&b'd') && b.get(1).is_some_and(|c| c.is_ascii_digit()) && b.iter().take(6).any(|c| *c == b':') && b.windows(6).any(|w| w == b"4:info") }

/// A .torrent file the way `inspect` takes it.
pub fn as_text(b: &[u8]) -> String { base64::engine::general_purpose::STANDARD.encode(b) }

/// What the torrent engine says, in words for a person.
fn in_words(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("btv1") || l.contains("btmh") { return "This link is for a newer kind of torrent (v2) that Lumen can't open. Take another one".into(); }
    if l.contains("not a valid magnet") { return "That magnet link isn't whole. Copy all of it and try again".into(); }
    if l.contains("path traversal") { return "This torrent wants to put files outside its own folder. That's never right, so Lumen doesn't open it".into(); }
    if l.contains("error decoding torrent") { return "What's behind that link isn't a .torrent file. Open its page in your browser: maybe you have to sign in there, or the link is old".into(); }
    if let Some(r) = crate::again::reason(&l) { return r.into(); }
    if l.contains(" returned ") || l.contains("reading response body") { return crate::probe::plain(e); }
    if l.contains("downloading torrent metadata") { return "Couldn't get that .torrent file: its site doesn't answer".into(); }
    crate::words::clear(e)
}

/// A magnet link for a .torrent file, with the servers that know who shares it: to find it again later.
fn magnet_of(hash: &str, bytes: &[u8]) -> String {
    let mut m = format!("magnet:?xt=urn:btih:{hash}");
    if let Ok(t) = librqbit::torrent_from_bytes(bytes) {
        for a in t.iter_announce().take(12) { m += &format!("&tr={}", crate::jobs::urlenc(&String::from_utf8_lossy(a.as_ref()))); }
    }
    m
}

/// "Harbour.Nights.S01.1080p.WEB.x264-GRP" → "Harbour Nights, season 1". Only what looks like a release; the rest keeps its name.
pub fn clean_name(name: &str) -> String {
    let stem = if protect::MEDIA_EXT.contains(&protect::ext_of(name).as_str()) { Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.into()) } else { name.to_string() };
    let title = crate::media::nice_title(&stem, None, "");
    let (s, e) = crate::media::episode_of(&stem);
    match (s, e) {
        (Some(s), Some(e)) => { let t = crate::covers::parse_release(&stem).title; if t.is_empty() { title } else { format!("{t}, season {s}, episode {e}") } }
        _ => match season_in(&stem) { Some(n) if !title.to_lowercase().contains("season") && title.len() < stem.len() => format!("{title}, season {n}"), _ => title },
    }
}
/// The season a folder or a whole pack is about: "Season 2", "Show.S02.1080p".
fn season_in(s: &str) -> Option<i64> { crate::re!(r"(?i)(?:^|[^a-z0-9])(?:season[ ._-]?|s)(\d{1,2})(?:[^\da-z]|$)").captures(s).and_then(|c| c[1].parse().ok()) }

/// Season and episode of a video in a torrent; the season can be in its folder's name or in that of the whole thing.
pub(crate) fn numbered(path: &str, torrent: &str) -> (Option<i64>, Option<i64>) {
    let (s, e) = crate::media::episode_of(&Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    if s.is_some() || e.is_none() { return (s, e); }
    (Path::new(path).parent().and_then(|p| season_in(&p.to_string_lossy())).or_else(|| season_in(torrent)), e)
}

/// Where a torrent's files go: a folder with its name. When something else already lives there (another torrent can have
/// exactly the same name), one of its own.
fn folder_for(app: &App, hash: &str, name: &str) -> PathBuf {
    if let Some(t) = app.db.torrents().into_iter().find(|t| t.hash == hash && !t.folder.is_empty()) { return PathBuf::from(t.folder); }
    let dir = torrent_dir(app).join(safe_name(name));
    if others_in(app, hash, &dir) { dir.with_file_name(format!("{} [{}]", safe_name(name), &hash[..hash.len().min(6)])) } else { dir }
}
/// Another torrent, or files that came from one, in this same folder. (Phones often see no difference between capitals.)
fn others_in(app: &App, hash: &str, dir: &Path) -> bool {
    let d = dir.to_string_lossy().to_lowercase();
    app.db.torrents().iter().any(|t| t.hash != hash && t.folder.to_lowercase() == d) || app.db.files_in(&format!("{d}/")).iter().any(|u| !u.starts_with(&format!("torrent:{hash}/")))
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
    let Looked { bytes, name, files, peers, from } = app.torrents.pending.lock().get(hash).cloned()
        .ok_or_else(|| anyhow!("That was looked up too long ago. Open the link once more"))?;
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
        bail!("Pick at least one file. Programs aren't downloaded");
    }

    let folder = folder_for(app, hash, &name);
    // (a full phone says so now, not at 80 %)
    if !watch {
        let need: u64 = files.iter().filter(|f| chosen.contains(&f.0) && !watch_only.contains(&f.0)).map(|f| f.2.saturating_sub(taken(&folder.join(&f.1)))).sum();
        if folder.ancestors().find(|p| p.exists()).and_then(|p| fs4::available_space(p).ok()).is_some_and(|free| free < need + crate::jobs::LOW) { bail!(crate::fetch::FULL); }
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
            // (while it still looks at what's there, nothing can be added: another episode of the same season a moment later)
            tokio::time::timeout(Duration::from_secs(900), h.wait_until_initialized()).await.map_err(|_| anyhow!("It's still checking the files that are there. Try again in a while"))?.map_err(|e| anyhow!(in_words(&format!("{e:#}"))))?;
            h.set_watch_only(watch_only.iter().copied().collect());
            sess.update_only_files(&h, &chosen.iter().copied().collect()).await?;
        }
        AddTorrentResponse::ListOnly(_) => bail!("unexpected list-only response"),
    }

    // Put the playable files into the library as a "series" so progress tracking just works.
    let shown = clean_name(&name);
    let src = app.db.upsert_source(&format!("torrent:{hash}"), &shown, "torrent", "")?;
    if app.db.kv(&format!("magnet:{hash}")).is_none() && !from.is_empty() { app.db.set_kv(&format!("magnet:{hash}"), &from); } // to find it again (`again`)
    let show = crate::covers::parse_release(&name).title;
    let mut media: Vec<&(usize, String, u64)> = files.iter()
        .filter(|f| chosen.contains(&f.0) && matches!(protect::classify(&f.1, "").0, "video" | "audio"))
        .collect();
    media.sort_by_key(|a| natural_key(&a.1));
    let mut first = None;
    for (n, (idx, path, _)) in media.iter().enumerate() {
        let audio = protect::AUDIO_EXT.contains(&protect::ext_of(path).as_str());
        let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.clone());
        let (season, episode) = if audio { (None, None) } else { numbered(path, &name) };
        let e = Entry {
            url: format!("torrent:{hash}/{idx}"),
            title: if audio { nice_title(path) } else { crate::media::nice_title(&stem, episode, &show) },
            uploader: shown.clone(),
            duration: None,
            thumb: String::new(),
            season,
            episode,
            idx: n as i64 + 1,
            audio,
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

// ---- Torrents Stremio plays (stremio.rs). They're in the engine, and nowhere in Lumen: not in the library, not in the downloads.
// Of each, only what's being watched is fetched, as with everything you watch here.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
struct Borrowed { folder: String, files: Vec<usize>, at: i64 }
fn borrowed(app: &App) -> std::collections::BTreeMap<String, Borrowed> { app.db.kv("stremio_torrents").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default() }
fn keep_borrowed(app: &App, b: &std::collections::BTreeMap<String, Borrowed>) { app.db.set_kv("stremio_torrents", &serde_json::to_string(b).unwrap_or_default()); }
fn in_library(app: &App, hash: &str) -> bool { app.db.torrents().iter().any(|t| t.hash == hash) }

/// Its name and files (number, path, size), once somebody told.
pub fn borrowed_files(app: &App, hash: &str) -> Option<(String, Vec<(usize, String, u64)>)> {
    if let Some(l) = app.torrents.pending.lock().get(hash) { return Some((l.name.clone(), l.files.clone())); }
    handle(app, hash).ok()?.with_metadata(|m| (m.info.name().map(|n| n.to_string()).unwrap_or_else(|| hash.to_string()), file_list(&m.info).into_iter().enumerate().filter(|(_, f)| !f.2).map(|(i, f)| (i, f.0, f.1)).collect())).ok()
}
pub fn borrowed_stats(app: &App, hash: &str) -> Value { handle(app, hash).ok().and_then(|h| serde_json::to_value(h.stats()).ok()).unwrap_or(Value::Null) }
/// This file can be played after this.
pub async fn borrow(app: &App, hash: &str, idx: usize) -> Result<()> {
    if let Some(m) = kill_switch_blocks(app) { bail!(m); }
    let turn = turn(hash);
    let _one = turn.lock().await;
    let sess = session(app)?;
    let mut all = borrowed(app);
    let s = app.settings();
    if s.block_risky && borrowed_files(app, hash).and_then(|(_, f)| f.into_iter().find(|f| f.0 == idx)).is_some_and(|f| protect::classify(&f.1, &s.risky_ext).0 == "risky") { bail!("That's a program, not a video. Lumen doesn't open it"); }
    if let Ok(h) = handle(app, hash) {
        let have = h.only_files();
        if have.as_ref().is_some_and(|f| !f.contains(&idx)) {
            tokio::time::timeout(Duration::from_secs(900), h.wait_until_initialized()).await.map_err(|_| anyhow!("It's still checking the files that are there. Try again in a while"))?.map_err(|e| anyhow!(in_words(&format!("{e:#}"))))?;
            // (one you have in Lumen as well: what's a download there stays one)
            let mut only: std::collections::HashSet<usize> = app.db.torrents().iter().find(|t| t.hash == hash).map(|t| t.watch_only.iter().map(|f| *f as usize).collect()).unwrap_or_else(|| have.iter().flatten().copied().collect());
            only.insert(idx);
            h.set_watch_only(only);
            sess.update_only_files(&h, &have.into_iter().flatten().chain([idx]).collect()).await?;
        }
        if !in_library(app, hash) { let b = all.entry(hash.to_string()).or_default(); if !b.files.contains(&idx) { b.files.push(idx); } b.at = crate::db::now(); keep_borrowed(app, &all); }
        if h.is_paused() && !matches!(h.stats().state, TorrentStatsState::Initializing { .. }) { let _ = sess.unpause(&h).await; }
        return Ok(());
    }
    let Looked { bytes, name, files, peers, .. } = app.torrents.pending.lock().get(hash).cloned().ok_or_else(|| anyhow!("That was looked up too long ago. Open it once more"))?;
    if !files.iter().any(|f| f.0 == idx) { bail!("There's no such file in it"); }
    let folder = torrent_dir(app).join("Stremio").join(format!("{} [{}]", safe_name(&name), &hash[..hash.len().min(6)]));
    // (written down first: if Lumen is closed halfway, it's still known whose it is)
    all.insert(hash.to_string(), Borrowed { folder: folder.to_string_lossy().to_string(), files: vec![idx], at: crate::db::now() });
    keep_borrowed(app, &all);
    let opts = AddTorrentOptions {
        force_tracker_interval: match s.stream_profile.as_str() { "ultra" => Some(Duration::from_secs(60)), "fast" => Some(Duration::from_secs(120)), _ => None },
        only_files: Some(vec![idx]), watch_only: [idx].into_iter().collect(), output_folder: Some(folder.to_string_lossy().to_string()), overwrite: true,
        initial_peers: Some(peers).filter(|p| !p.is_empty()), ..Default::default()
    };
    sess.add_torrent(AddTorrent::TorrentFileBytes(bytes), Some(opts)).await.map_err(|e| anyhow!(in_words(&format!("{e:#}"))))?;
    app.torrents.watched.lock().entry(hash.to_string()).or_insert((0, std::time::Instant::now())).1 = std::time::Instant::now();
    Ok(())
}
/// The ones nobody's watching stop talking to others. `all`: Stremio was closed.
pub async fn rest_borrowed(app: &App, all: bool) {
    let Some(sess) = current(app) else { return };
    for hash in borrowed(app).into_keys() {
        if !all && is_watched(app, &hash) || in_library(app, &hash) { continue; }
        if let Ok(h) = handle(app, &hash) { if !h.is_paused() { let _ = sess.pause(&h).await; } }
    }
}
pub async fn end_borrowed(app: &App, hash: &str) {
    let mut all = borrowed(app);
    let Some(b) = all.remove(hash) else { return };
    if !in_library(app, hash) {
        if let (Ok(sess), Ok(id)) = (session(app), parse_hash(hash)) { let _ = sess.delete(TorrentIdOrHash::Hash(id), true).await; }
        if Path::new(&b.folder).parent().is_some_and(|p| p.ends_with("Stremio")) { let _ = std::fs::remove_dir_all(&b.folder); }
    }
    keep_borrowed(app, &all);
}
/// No more of what you watched than you wanted to keep, the oldest first. Everything when the phone is nearly full.
pub async fn tidy_borrowed(app: &App, most: Option<u64>) {
    fn size(d: &Path) -> u64 { std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { size(&e.path()) } else { taken(&e.path()) }).sum() }
    let mut l: Vec<(i64, String, u64)> = borrowed(app).into_iter().map(|(h, b)| (b.at, h, size(Path::new(&b.folder)))).collect();
    l.sort();
    let mut total: u64 = l.iter().map(|x| x.2).sum();
    let free = || torrent_dir(app).ancestors().find(|p| p.exists()).and_then(|p| fs4::available_space(p).ok()).unwrap_or(u64::MAX);
    for (_, hash, n) in l {
        if most.is_none_or(|m| total <= m) && free() > TIGHT { break; }
        if is_watched(app, &hash) { continue; }
        end_borrowed(app, &hash).await;
        total -= n;
    }
}

/// Two things from one torrent asked for at the same moment (episodes of a season): one after the other, or the second one
/// would take the first one's place.
pub fn turn(hash: &str) -> Arc<tokio::sync::Mutex<()>> {
    static ALL: std::sync::LazyLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = std::sync::LazyLock::new(Default::default);
    ALL.lock().entry(hash.to_lowercase()).or_default().clone()
}

/// Something from your library whose torrent isn't here any more (removed to make room, or this is another phone and the
/// library came from a backup): looks it up again, to watch it. `rest`: "hash/file".
pub async fn again(app: &App, rest: &str) -> Result<()> {
    let Some((hash, file)) = rest.split_once('/') else { return Ok(()) };
    if current(app).is_none() || handle(app, hash).is_ok() { return Ok(()); }
    let turn = turn(hash);
    let _one = turn.lock().await;
    if handle(app, hash).is_ok_and(|_| app.db.torrents().iter().any(|t| t.hash == hash && file.parse::<i64>().is_ok_and(|f| t.files.contains(&f)))) { return Ok(()); }
    let magnet = app.db.kv(&format!("magnet:{hash}")).unwrap_or_else(|| hash.to_string());
    let info = inspect(app, Some(magnet), None).await?;
    let mut pick: Vec<usize> = file.parse().ok().into_iter().collect();
    pick.extend(info["files"].as_array().into_iter().flatten().filter(|f| f["kind"] == "subtitle").filter_map(|f| f["idx"].as_u64()).map(|i| i as usize));
    // (its old entry may still be in the list, from before)
    if handle(app, hash).is_err() && app.db.torrents().iter().any(|t| t.hash == hash) { app.db.delete_torrent(hash); }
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
    if handle(app, &hash).is_ok() && it.status == "downloading" { return false; }
    app.db.set_status(it.id, "downloading", Some("torrent"), "");
    let (app, id) = (app.clone(), it.id);
    tokio::spawn(async move {
        let turn = turn(&hash);
        let _one = turn.lock().await;
        let still = || app.db.item(id).is_some_and(|i| i.status == "downloading"); // (you can change your mind meanwhile)
        if !still() { return; }
        let r = async {
            let files = if handle(&app, &hash).is_ok() { waiting_again(&app, &hash)? } else {
                let magnet = app.db.kv(&format!("magnet:{hash}")).unwrap_or_else(|| hash.clone());
                inspect(&app, Some(magnet), None).await?;
                if handle(&app, &hash).is_err() && app.db.torrents().iter().any(|t| t.hash == hash) { app.db.delete_torrent(&hash); }
                app.torrents.pending.lock().get(&hash).map(|p| p.files.iter().map(|f| f.1.clone()).collect()).unwrap_or_default()
            };
            if !still() { return Ok(Value::Null); }
            let mut pick = vec![idx];
            if let Some(p) = files.get(idx) { pick.extend(crate::subs::belongs(p, &files).into_iter().map(|x| x.0)); }
            add(&app, &hash, pick, false).await
        }.await;
        if let Err(e) = r { if still() { app.db.set_status(id, "error", None, &crate::words::once(&format!("{e:#}"))); } }
    });
    true
}
/// What you asked for that isn't among the torrents: Lumen is still finding people who share it, or that didn't work. One for
/// each torrent, for the Downloads page.
fn loose(app: &App, rows: &[crate::db::TorrentRow]) -> Vec<Value> {
    let mut out: Vec<(String, bool, Vec<crate::db::Item>)> = vec![];
    for it in app.db.torrent_items(&["error", "downloading"]) {
        let Some(hash) = it.url.strip_prefix("torrent:").and_then(|r| r.split_once('/')).map(|x| x.0.to_string()) else { continue };
        let bad = it.status == "error";
        if !bad && rows.iter().any(|t| t.hash == hash) { continue; }
        match out.iter_mut().find(|o| o.0 == hash && o.1 == bad) { Some(o) => o.2.push(it), None => out.push((hash, bad, vec![it])) }
    }
    let feed: Vec<Value> = app.db.items_with_url_prefix(crate::news::TORRENT).into_iter().filter(|i| matches!(i.status.as_str(), "downloading" | "error")).map(|i| {
        json!({ "hash": format!("feed-{}", i.id), "name": i.title, "loose": true, "source_id": i.source_id, "state": if i.status == "error" { "error" } else { "looking" }, "error": if i.status == "error" { json!(i.error) } else { Value::Null } })
    }).collect();
    feed.into_iter().chain(out.into_iter().map(|(hash, bad, l)| {
        let (a, n) = (&l[0], l.len());
        let of = if a.source_title.is_empty() || a.title.contains(&a.source_title) || a.source_title == "Singles" { String::new() } else { a.source_title.clone() };
        let name = match (of.is_empty(), n) { (true, 1) => a.title.clone(), (true, _) => format!("{} and {} more", a.title, n - 1), (_, 1) => format!("{of} · {}", a.title), _ => format!("{of} · {n} videos") };
        json!({ "hash": hash, "name": name, "loose": true, "source_id": a.source_id, "state": if bad { "error" } else { "looking" }, "error": if bad { json!(a.error) } else { Value::Null } })
    })).collect()
}
/// "feed-12": something from a feed that isn't a torrent yet.
fn feed_item(app: &App, hash: &str) -> Option<crate::db::Item> { app.db.item(hash.strip_prefix("feed-")?.parse().ok()?) }
/// Those that didn't work: once more, or never mind.
pub fn once_more(app: &App, hash: &str) -> usize {
    if let Some(i) = feed_item(app, hash) { return crate::jobs::enqueue_download(app, i.id, "").is_some() as usize; }
    app.db.torrent_items(&["error"]).into_iter().filter(|i| i.url.starts_with(&format!("torrent:{hash}/"))).filter(|i| fetch(app, i)).count()
}
pub fn never_mind(app: &App, hash: &str) {
    if let Some(i) = feed_item(app, hash) { return app.db.set_status(i.id, "remote", None, ""); }
    let here: Vec<i64> = app.db.torrents().into_iter().find(|t| t.hash == hash).map(|t| t.files).unwrap_or_default();
    for i in app.db.torrent_items(&["error", "downloading"]) {
        if !i.url.starts_with(&format!("torrent:{hash}/")) || i.status == "downloading" && i.url.rsplit('/').next().and_then(|f| f.parse::<i64>().ok()).is_some_and(|f| here.contains(&f)) { continue; }
        app.db.set_status(i.id, "remote", None, "");
    }
}
/// Puts a torrent you have where `add` looks for it, and gives the names of its files.
fn waiting_again(app: &App, hash: &str) -> Result<Vec<String>> {
    let h = handle(app, hash)?;
    let (bytes, files) = h.with_metadata(|m| (m.torrent_bytes.clone(), m.file_infos.iter().enumerate().map(|(i, f)| (i, f.relative_filename.to_string_lossy().replace('\\', "/"), f.len)).collect::<Vec<_>>()))?;
    let names = files.iter().map(|f| f.1.clone()).collect();
    app.torrents.pending.lock().insert(hash.into(), Looked { bytes, name: h.name().unwrap_or_default(), files, ..Default::default() });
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
        let mut v = json!({ "hash": t.hash, "name": clean_name(&t.name), "source_id": source_id, "folder": t.folder,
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
                v["error"] = match st["error"].as_str() { Some(e) if !e.is_empty() => json!(if is_full(e) { crate::jobs::PHONE_FULL.to_string() } else { in_words(e.lines().next().unwrap_or(e)) }), _ => Value::Null };
                v["full"] = json!(NO_ROOM.load(Ordering::Relaxed));
                v["finished"] = json!(st["finished"] == true || !t.watch_only.is_empty() && far.total > 0 && far.got_all());
                v["total"] = json!(far.total);
                v["done"] = json!(far.done);
                // Files that are only watched: how much of them stayed on the device.
                v["watched_files"] = json!(t.watch_only);
                v["kept"] = json!(far.kept);
                v["kept_of"] = json!(far.watched);
                v["goes"] = json!(if far.total == 0 && far.watched > 0 { goes_at(app, &t.hash) } else { 0 });
                v["uploaded"] = st["uploaded_bytes"].clone();
                v["down_mbps"] = st.pointer("/live/download_speed/mbps").cloned().unwrap_or(json!(0));
                v["up_mbps"] = st.pointer("/live/upload_speed/mbps").cloned().unwrap_or(json!(0));
                v["peers"] = st.pointer("/live/snapshot/peer_stats/live").cloned().unwrap_or(json!(0));
                v["eta"] = st.pointer("/live/time_remaining/duration/secs").and_then(|x| x.as_u64()).map(|s| json!(crate::measure::left_of(s))).unwrap_or(Value::Null);
            }
            None => v["state"] = json!("missing"),
        }
        v
    }).chain(loose(app, &rows)).collect();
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

pub async fn remove(app: &App, hash: &str, delete_files: bool) -> Result<()> { take_away(app, hash, delete_files, true).await }
/// `whole`: out of your library too (when it has a place of its own there).
async fn take_away(app: &App, hash: &str, delete_files: bool, whole: bool) -> Result<()> {
    let (paths, row) = (names(app, hash), app.db.torrents().into_iter().find(|t| t.hash == hash));
    // (what was put here by something else, in the same folder, stays: older versions could put two torrents of one name together)
    let folder = row.as_ref().map(|t| PathBuf::from(&t.folder)).filter(|f| delete_files && !f.as_os_str().is_empty());
    let alone = folder.as_ref().is_some_and(|f| !others_in(app, hash, f) && f.parent().is_some_and(|p| p == torrent_dir(app) || p.ends_with("Torrents")));
    if let Ok(sess) = session(app) {
        if let Ok(id) = parse_hash(hash) {
            let _ = sess.delete(TorrentIdOrHash::Hash(id), alone).await;
        }
    }
    if let Some(src) = row.as_ref().and_then(|t| t.source_id).filter(|_| whole) { let _ = app.db.delete_source(src); }
    if let Some(f) = folder {
        if alone { let _ = std::fs::remove_dir_all(&f); } else {
            let kept = app.db.files_in(&format!("{}/", f.to_string_lossy().to_lowercase()));
            let mine = |p: &str| !kept.iter().any(|u| !u.starts_with(&format!("torrent:{hash}/")) && app.db.item_by_url(u).and_then(|i| app.db.item(i)).is_some_and(|i| Path::new(&i.file) == f.join(p)));
            for p in paths.iter().filter(|p| mine(p)) { let _ = std::fs::remove_file(f.join(p)); }
            for p in &paths { let mut d = f.join(p); while d.pop() && d.starts_with(&f) { if std::fs::remove_dir(&d).is_err() { break; } } }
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

fn is_full(e: &str) -> bool { ["ENOSPC", "No space left", "os error 28", "disk is full"].iter().any(|x| e.contains(x)) }
/// Hardly any room left where torrents go: they wait, instead of filling the phone to the last byte.
static NO_ROOM: AtomicBool = AtomicBool::new(false);
fn look_for_room(app: &App) {
    let dir = torrent_dir(app);
    let free = dir.ancestors().find(|p| p.exists()).and_then(|p| fs4::available_space(p).ok());
    NO_ROOM.store(free.is_some_and(|f| f < crate::jobs::LOW), Ordering::Relaxed);
}

/// Every 2 seconds: kill switch, finished files → library (after a virus scan), seeding rules.
pub async fn sync_loop(app: App) {
    let mut last_blocked: Option<bool> = None;
    let mut last_try = std::time::Instant::now() - Duration::from_secs(60);
    let mut scanning: std::collections::HashSet<i64> = Default::default();
    let mut cleaned: std::collections::HashSet<String> = Default::default();
    let mut again: HashMap<String, (u32, std::time::Instant)> = Default::default(); // those that stopped with an error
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
        let night = crate::jobs::night_wait(&app).is_some();
        if !rows.is_empty() { look_for_room(&app); }
        let full = NO_ROOM.load(Ordering::Relaxed);
        for t in &rows {
            let Ok(h) = handle(&app, &t.hash) else { continue };
            let no_wifi = crate::jobs::torrent_waits_wifi(&app, &t.hash);
            // Only watched, and nobody's watching now: nothing to do until the player comes back.
            // It stopped with an error (the phone was full, a card that was taken out): again when there's room, else after a while.
            if matches!(h.stats().state, TorrentStatsState::Error) {
                let no_room = h.stats().error.as_deref().is_some_and(is_full);
                let n = again.get(&t.hash).map_or(0, |a| a.0);
                if blocked || no_room && full || !no_room && n >= 4 || again.get(&t.hash).is_some_and(|a| a.1.elapsed() < Duration::from_secs(if no_room { 8 } else { 20 << n.min(3) })) { continue; }
                again.insert(t.hash.clone(), (n + 1, std::time::Instant::now()));
                let _ = sess.unpause(&h).await;
                continue;
            }
            let idle = !t.watch_only.is_empty() && !is_watched(&app, &t.hash) && !matches!(h.stats().state, TorrentStatsState::Initializing { .. }) && far(t, &h, &h.stats()).got_all();
            let no_place = full && { let st = h.stats(); !st.finished && !far(t, &h, &st).got_all() };
            // (giving to others what you have costs mobile data too)
            let gives = METERED.load(Ordering::Relaxed) && h.stats().finished && s.seed_mode != "stop";
            let tired = crate::jobs::tired(&app) && !is_watched(&app, &t.hash) && !h.stats().finished;
            let blocked = blocked || idle || gives || tired || ((no_wifi || no_place || night && !NOW.lock().contains(&t.hash)) && !is_watched(&app, &t.hash));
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
                    Ok(()) => { app.db.set_done(item.id, &path.to_string_lossy(), &json!([]), false); crate::subs::after_download(&app, item.id); if t.watch_only.is_empty() { crate::card::ended(&item.title, Some(item.id), false, None); } }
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
                        let mut d = p;
                        while d.pop() && d != Path::new(&t.folder) && d.starts_with(&t.folder) { if std::fs::remove_dir(&d).is_err() { break; } } // (only when it's empty)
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
        assert_eq!(nice_title("folder/My_Talk.Part.1.mp4"), "My Talk Part 1");
        assert_eq!(clean_name("Harbour.Nights.S01.1080p.WEB.x264-GRP"), "Harbour Nights, season 1");
        assert_eq!(clean_name("Harbour.Nights.S01E04.1080p.WEB.x264-GRP.mkv"), "Harbour Nights, season 1, episode 4");
        assert_eq!(clean_name("The.Quiet.Shore.2021.1080p.WEB.x264.mp4"), "The Quiet Shore (2021)");
        assert_eq!(clean_name("Drawing course"), "Drawing course");
        assert_eq!(clean_name("Vol. 2 of 3"), "Vol 2 of 3");
        assert_eq!(season_in("Season 2"), Some(2));
        assert_eq!(season_in("Parts1234"), None);
    }
    #[test]
    fn parts_to_draw() {
        assert_eq!(joined(vec![(0.0, 0.1), (0.1005, 0.2), (0.5, 0.6), (0.7, 0.7005)]), [(0.0, 0.2), (0.5, 0.6)]);
        // (every other piece of 2000: a handful of stretches, not a thousand)
        let many: Vec<(f64, f64)> = (0..1000).map(|n| (n as f64 / 1000.0, n as f64 / 1000.0 + 0.0005)).collect();
        assert!(joined(many).len() <= 40);
    }
    /// What was only watched goes after a few days, and stays in the library; what was downloaded, or watched yesterday, stays.
    #[tokio::test]
    async fn only_watched_goes_by_itself() {
        let app = crate::test_app();
        let mut set = app.settings(); set.media_dir = app.data.join("m").to_string_lossy().into(); *app.settings.write() = set;
        let day = 86_400;
        let add = |h: char, days_ago: i64, only: bool| {
            let hash: String = std::iter::repeat_n(h, 40).collect();
            let dir = torrent_dir(&app).join(format!("film {h}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("a.mkv"), "x").unwrap();
            let src = app.db.upsert_source(&format!("torrent:{hash}"), &format!("Film {h}"), "torrent", "").unwrap();
            let (id, _) = app.db.insert_item(src, &Entry { url: format!("torrent:{hash}/0"), title: format!("Film {h}"), ..Default::default() }).unwrap();
            app.db.add_torrent(&hash, &format!("Film {h}"), src, &dir.to_string_lossy(), &[0], if only { &[0] } else { &[] }).unwrap();
            let c = app.db.conn();
            c.execute("UPDATE items SET last_played=?2, position=300 WHERE id=?1", rusqlite::params![id, crate::db::now() - days_ago * day]).unwrap();
            c.execute("UPDATE torrents SET added_at=?2 WHERE hash=?1", rusqlite::params![hash, crate::db::now() - 30 * day]).unwrap();
            (hash, id, dir)
        };
        let (old, new, kept) = (add('a', 4, true), add('b', 1, true), add('c', 9, false));
        app.settings.write().streamed_days = 0;
        assert_eq!(tidy_streamed(&app).await, 0);
        app.settings.write().streamed_days = 3;
        let at = goes_at(&app, &new.0) - crate::db::now();
        assert!((at - 2 * day).abs() < 60 && goes_at(&app, &kept.0) == 0, "{at}");
        assert_eq!(tidy_streamed(&app).await, 1);
        let left: Vec<String> = app.db.torrents().into_iter().map(|t| t.hash).collect();
        assert!(!left.contains(&old.0) && left.contains(&new.0) && left.contains(&kept.0));
        assert!(!old.2.exists() && new.2.exists() && kept.2.exists());
        let it = app.db.item(old.1).expect("it's still in your list");
        assert_eq!((it.status.as_str(), it.position), ("remote", 300.0));
        assert!(link(&app, &kept.0).starts_with(&format!("magnet:?xt=urn:btih:{}&dn=Film", kept.0)));
    }
}

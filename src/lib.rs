//! Lumen — a personal all-in-one media hub: library, player, downloads, torrents.
/// A pattern that is made once and then kept (making one is slow).
#[macro_export]
macro_rules! re { ($p:expr) => {{ static R: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new($p).unwrap()); &*R }}; }

pub mod addons;
pub mod again;
pub mod api;
pub mod auth;
pub mod backup;
pub mod covers;
#[cfg(feature = "app")]
pub mod desktop;
pub mod db;
pub mod export;
pub mod fetch;
pub mod card;
pub mod jobs;
pub mod kindle;
pub mod lines;
pub mod links;
pub mod lists;
pub mod media;
pub mod music;
pub mod news;
pub mod own;
pub mod others;
pub mod msrc;
pub mod manga;
pub mod ext;
pub mod connect;
pub mod probe;
pub mod pics;
pub mod undo;
pub mod versions;
pub mod watching;
pub mod words;
pub mod update;
pub mod mihon;
pub mod reader;
pub mod reading;
pub mod books;
pub mod webnovel;
pub mod clips;
pub mod cast;
pub mod ears;
pub mod eyes;
pub mod space;
pub mod collection;
pub mod pick;
pub mod protect;
pub mod clock;
pub mod measure;
pub mod safe;
pub mod signin;
pub mod skip;
pub mod songs;
pub mod story;
pub mod stremio;
pub mod subs;
pub mod taste;
pub mod torrent;
pub mod track;
pub mod tools;
pub mod ytdlp;
pub mod yt;
pub mod ytaccount;
pub mod ytmore;
pub mod ytjs;

use parking_lot::{Mutex, RwLock};
use std::{collections::HashMap, net::SocketAddr, path::PathBuf, sync::Arc};

pub struct Inner {
    pub db: db::Db,
    pub jobs: jobs::Jobs,
    pub tools: tools::Tools,
    pub data: PathBuf,
    pub port: u16,
    /// What goes in front of the addresses of Lumen's own server inside the Android app: "/" and a long random word.
    pub key: String,
    pub settings: RwLock<db::Settings>,
    pub streams: Mutex<HashMap<i64, (String, clock::Since)>>,
    pub versions: Mutex<serde_json::Value>,
    pub http: reqwest::Client,
    pub torrents: torrent::Torrents,
    pub auth: auth::Auth,
    pub addons: addons::Addons,
    pub media: media::Media,
}
pub type App = Arc<Inner>;

impl Inner {
    /// The address of something of Lumen's own, for the video player.
    pub fn here(&self, path: &str) -> String { format!("http://127.0.0.1:{}{}{path}", self.port, self.key) }
    pub fn settings(&self) -> db::Settings {
        self.settings.read().clone()
    }
    /// The cookies.txt to hand yt-dlp. A JSON export (from a browser extension) is converted
    /// into a private copy in Lumen's data folder first.
    pub fn cookies_file(&self, path: &str) -> Option<std::path::PathBuf> {
        if path.is_empty() { return None; }
        let src = std::path::PathBuf::from(path);
        let text = std::fs::read_to_string(&src).ok()?;
        if !text.trim_start().starts_with(['[', '{']) { return Some(src); }
        let dest = self.data.join("yt-cookies.txt");
        let fresh = match (std::fs::metadata(&src).and_then(|m| m.modified()), std::fs::metadata(&dest).and_then(|m| m.modified())) {
            (Ok(a), Ok(b)) => b >= a,
            _ => false,
        };
        if !fresh {
            let (txt, _) = tools::cookies_json_to_netscape(&text).ok()?;
            std::fs::write(&dest, txt).ok()?;
        }
        Some(dest)
    }
    /// yt-dlp, ready to run: JS runtime, plus your browser's sign-in if you turned that on.
    pub fn ytdlp(&self) -> tokio::process::Command {
        let mut c = self.tools.ytdlp_cmd();
        c.env("PYTHONIOENCODING", "utf-8");
        let s = self.settings();
        match s.yt_cookies.as_str() {
            // The account you signed in with on the phone.
            "" => { if let Some(f) = ytaccount::for_ytdlp(self) { c.arg("--cookies").arg(f); } }
            "file" => {
                if let Some(f) = self.cookies_file(s.yt_cookies_file.trim()) { c.arg("--cookies").arg(f); }
            }
            b => { c.arg("--cookies-from-browser").arg(b); }
        }
        c
    }
    /// This PC's address on the home network (the one the default route uses).
    pub fn lan_ip(&self) -> Option<std::net::IpAddr> {
        let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("192.168.0.1:80").or_else(|_| s.connect("8.8.8.8:80")).ok()?;
        let ip = s.local_addr().ok()?.ip();
        (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
    }
    pub fn lan_url(&self) -> Option<String> {
        self.lan_ip().map(|ip| format!("http://{ip}:{}", self.port))
    }
}

/// What the server tells the window (or the console) once it has started.
pub enum Ready {
    Url(String),
    Busy(String),
    Failed(String),
}
pub type Notify = Box<dyn Fn(Ready) + Send + Sync>;

/// Set by the desktop app: opens a site in its own window to pass an "are you human?" check.
pub static SOLVE_SITE: std::sync::OnceLock<Box<dyn Fn(String) + Send + Sync>> = std::sync::OnceLock::new();

/// Set by the desktop window so `/api/app/show` can bring it to the front.
pub static SHOW_WINDOW: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// The Windows/Linux program: own window + tray, or a headless server.
pub fn desktop_main() -> anyhow::Result<()> {
    let rt = tokio::runtime::Runtime::new()?;
    let headless = !cfg!(feature = "app") || std::env::var("LUMEN_HEADLESS").is_ok();
    if headless {
        return rt.block_on(server(Box::new(|r| match r {
            Ready::Url(u) => {
                println!("  Lumen is running: {u}");
                if std::env::var("LUMEN_NO_BROWSER").is_err() { let _ = open::that(&u); }
            }
            Ready::Busy(u) => {
                eprintln!("Lumen is already running — opening it.");
                let _ = open::that(&u);
            }
            Ready::Failed(e) => eprintln!("Lumen failed to start: {e}"),
        })));
    }
    #[cfg(feature = "app")]
    return desktop::run(rt);
    #[allow(unreachable_code)]
    Ok(())
}

pub async fn server(notify: Notify) -> anyhow::Result<()> {
    let res = server_inner(&notify).await;
    if let Err(e) = &res {
        notify(Ready::Failed(format!("{e:#}")));
    }
    res
}

async fn server_inner(notify: &Notify) -> anyhow::Result<()> {
    let exe_dir = std::env::current_exe()?.parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    // Portable by default: everything lives next to the program, so it stays off C: if you put it elsewhere.
    let data = std::env::var("LUMEN_DATA").map(PathBuf::from).unwrap_or_else(|_| exe_dir.join("lumen-data"));
    let port: u16 = std::env::var("LUMEN_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8686);
    let local = format!("http://localhost:{port}");

    // Claim the port first: if another Lumen is running, hand over to it right away.
    let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await {
        Ok(l) => l,
        Err(_) => {
            notify(Ready::Busy(local));
            return Ok(());
        }
    };
    let (app, router) = boot(data, port).await?;

    // Only this PC can connect by default. Phone access is a separate listener on the
    // home-network address, switched on/off from Settings → Phone access.
    if let Ok(l6) = tokio::net::TcpListener::bind(SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port))).await {
        let r = router.clone();
        tokio::spawn(async move { let _ = axum::serve(l6, r.into_make_service_with_connect_info::<SocketAddr>()).await; });
    }
    tokio::spawn(lan_loop(app.clone(), router.clone()));
    println!("  Data folder: {}", app.data.display());
    notify(Ready::Url(local));
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}

fn make(db: db::Db, tools: tools::Tools, data: PathBuf, port: u16, key: String, settings: db::Settings) -> anyhow::Result<App> {
    Ok(Arc::new(Inner {
        db,
        jobs: jobs::Jobs::default(),
        tools,
        data,
        port,
        key,
        settings: RwLock::new(settings),
        streams: Mutex::new(HashMap::new()),
        versions: Mutex::new(serde_json::json!({})),
        torrents: torrent::Torrents::default(),
        auth: auth::Auth::default(),
        addons: addons::Addons::default(),
        media: media::Media::default(),
        http: reqwest::Client::builder().user_agent("Lumen/0.1").connect_timeout(std::time::Duration::from_secs(10)).timeout(std::time::Duration::from_secs(20)).build()?,
    }))
}

/// Playing something doesn't download it any more: only the download button does. Once for everyone, because it used to be on by
/// itself; whoever wants it switches it on (Settings, Playback, "Keep links you play").
fn listening_is_no_download(app: &App) {
    if app.db.kv("play_only_plays").is_some() { return; }
    app.db.set_kv("play_only_plays", "1");
    let mut s = app.settings();
    if !s.cache_on_play { return; }
    s.cache_on_play = false;
    if app.db.save_settings(&s).is_ok() { *app.settings.write() = s; }
}

/// An engine with an empty library and nothing running, for tests.
#[cfg(test)]
pub fn test_app() -> App {
    let app = bare_test_app();
    app.db.init_reading();
    manga::init(&app);
    ext::init(&app);
    track::init(&app);
    app
}
#[cfg(test)]
fn bare_test_app() -> App {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let data = std::env::temp_dir().join(format!("lumen-t{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let db = db::Db::open(&data.join("library.db")).unwrap();
    make(db, tools::prepare(&data), data, 0, String::new(), db::Settings::default()).unwrap()
}

/// Opens an existing library without starting anything: no downloads, torrents, server or tools. For the short
/// checks while Lumen is closed (news.rs). None = there is no library yet, or a restored backup waits for the next start.
pub async fn open_light(data: PathBuf) -> Option<App> {
    let file = data.join("library.db");
    if !file.exists() || backup::pending(&data) { return None; }
    let d = data.clone();
    let tools = tokio::task::spawn_blocking(move || tools::prepare(&d)).await.ok()?;
    let db = db::Db::open(&file).ok()?;
    db.init_reading();
    let settings = db.settings();
    let app = make(db, tools, data, 0, String::new(), settings).ok()?;
    msrc::load_passed(app.data.join("site-checks.json"));
    manga::init(&app);
    ext::init(&app);
    yt::videos_out_of_music(&app);
    listening_is_no_download(&app);
    news::init(&app);
    Some(app)
}

/// The name something has while it's being written.
fn half_of(file: &std::path::Path) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.half", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    file.with_file_name(name)
}
/// Writes a file whole or not at all: next to it first, then in its place. (A phone can close Lumen halfway, and half a cover or
/// half the subtitles would be there for ever.)
pub fn write_whole(file: &std::path::Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    let half = half_of(file);
    let r = std::fs::write(&half, bytes).and_then(|_| std::fs::rename(&half, file));
    if r.is_err() { let _ = std::fs::remove_file(&half); }
    r
}
/// Copies a file, whole or not at all. Never `std::fs::copy`: that gives the copy the rights of the original as well, which Android
/// doesn't allow on the phone's shared storage ("Operation not permitted"), and what's left is an empty file.
pub fn copy_file(from: impl AsRef<std::path::Path>, to: impl AsRef<std::path::Path>) -> std::io::Result<u64> {
    let to = to.as_ref();
    let mut r = std::fs::File::open(from)?;
    if r.metadata()?.is_dir() { return Err(std::io::Error::other("that's a folder")); }
    let half = half_of(to);
    let n = std::fs::File::create(&half).and_then(|mut w| std::io::copy(&mut r, &mut w)).and_then(|n| std::fs::rename(&half, to).map(|_| n));
    if n.is_err() { let _ = std::fs::remove_file(&half); }
    n
}
/// Moves a file, also between the phone's own storage and Lumen's.
pub fn move_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() { return Ok(()); }
    copy_file(from, to)?;
    let _ = std::fs::remove_file(from);
    Ok(())
}

/// What was being written when Lumen was closed.
fn sweep_halves(dir: &std::path::Path, deep: u32) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (p, Ok(k)) = (e.path(), e.file_type()) else { continue };
        if k.is_dir() { if deep > 0 { sweep_halves(&p, deep - 1); } }
        // (older than a minute: another part of Lumen may be writing right now)
        else if p.extension().is_some_and(|x| x == "half") && e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 60) { let _ = std::fs::remove_file(&p); }
    }
}

/// Opens the library, starts every background task (downloads, torrents, updates, tracking) and
/// returns the engine plus its API. Used by the desktop server and, in-process, by the Android app.
pub async fn boot(data: PathBuf, port: u16) -> anyhow::Result<(App, axum::Router)> { boot_at(data, port, String::new()).await }
async fn boot_at(data: PathBuf, port: u16, key: String) -> anyhow::Result<(App, axum::Router)> {
    std::fs::create_dir_all(&data)?;
    println!("Lumen {} starting…", env!("CARGO_PKG_VERSION"));
    let d = data.clone();
    let tools = tokio::task::spawn_blocking(move || tools::prepare(&d)).await?;

    backup::apply_pending(&data);
    let db = safe::open(&data.join("library.db"))?;
    db.init_reading();
    let mut settings = db.settings();
    if settings.media_dir.is_empty() {
        // The Android app picks a folder you can see in the Files app (Android/media/…).
        settings.media_dir = std::env::var("LUMEN_MEDIA_DIR").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| data.join("media").to_string_lossy().into_owned());
        db.save_settings(&settings)?;
    }
    std::fs::create_dir_all(&settings.media_dir).ok();

    let app = make(db, tools, data, port, key, settings)?;

    {
        let app = app.clone();
        tokio::spawn(async move {
            let a = app.clone();
            let _ = tokio::task::spawn_blocking(move || { a.tools.unpack(); sweep_halves(&a.data, 3); }).await;
            api::refresh_versions(app).await;
        });
    }
    {
        // First run: install Cinemeta (Stremio's official movie & series catalog), like Stremio does.
        books::ensure_catalogs(&app);
        let app = app.clone();
        tokio::spawn(async move { addons::ensure_catalog(&app).await; addons::regroup_old(&app).await; addons::ensure_catalog_later(app).await; });
    }

    app.db.tidy_names();
    news::init(&app);
    app.auth.load(app.db.device_hashes());
    tokio::spawn(torrent::start(app.clone()));
    tokio::spawn(torrent::sync_loop(app.clone()));
    jobs::restore(&app);
    fetch::tidy(&app);
    jobs::resume(&app);
    tokio::spawn(jobs::save_loop(app.clone()));
    tokio::spawn(jobs::dispatcher(app.clone()));
    tokio::spawn(jobs::follow_loop(app.clone()));
    // One value for the whole program: tests start several engines, so there the comics test sets it.
    if !cfg!(test) { let _ = reader::CONVERTED.set(app.data.join("converted")); }
    msrc::load_passed(app.data.join("site-checks.json"));
    tokio::spawn(pics::care(app.clone()));
    undo::init(&app);
    manga::init(&app);
    ext::init(&app);
    yt::videos_out_of_music(&app);
    listening_is_no_download(&app);
    track::init(&app);
    app.db.tidy_orphans();
    tokio::spawn(track::sync_loop(app.clone()));
    tokio::spawn(manga::update_loop(app.clone()));
    tokio::spawn(ext::care(app.clone()));
    tokio::spawn(jobs::tidy_loop(app.clone()));
    tokio::spawn(jobs::streamed_loop(app.clone()));
    tokio::spawn(safe::care(app.clone()));
    let router = api::router(app.clone());
    Ok((app, router))
}

/// The engine running inside another program (the Android app). Its API is called directly —
/// no browser, no pages. A loopback-only listener stays open just so the video player (mpv) can
/// read streams (torrents being downloaded, repackaged files) by address.
pub struct Embedded {
    pub app: App,
    pub router: axum::Router,
}

impl Embedded {
    /// `open`: also without the key, for tests.
    pub async fn start(data: PathBuf, open: bool) -> anyhow::Result<Self> {
        // Loopback only (nothing outside this device can reach it). 8686 when free, so tests can
        // reach the engine the same way as on the PC; any free port otherwise.
        let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 8686))).await {
            Ok(l) => l,
            Err(_) => tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?,
        };
        let port = listener.local_addr()?.port();
        // Every app on a phone can reach every other app's server. Only who knows this word gets an answer: Lumen's own player.
        let key = format!("/{}", auth::secret());
        let (app, router) = boot_at(data, port, key.clone()).await?;
        let served = behind(router.clone(), key, open);
        tokio::spawn(async move { let _ = axum::serve(listener, served.into_make_service_with_connect_info::<SocketAddr>()).await; });
        Ok(Self { app, router })
    }

    /// Calls the engine's API in-process (the same handlers the desktop window uses), as this device.
    pub async fn call(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> anyhow::Result<serde_json::Value> {
        use tower::ServiceExt;
        let mut req = axum::http::Request::builder().method(method).uri(path).header("host", "localhost");
        if body.is_some() { req = req.header("content-type", "application/json"); }
        let mut req = req.body(axum::body::Body::from(body.map(|b| b.to_string()).unwrap_or_default()))?;
        req.extensions_mut().insert(axum::extract::ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))));
        // A failure inside the engine becomes a message, not a screen that waits for ever.
        let run = std::panic::AssertUnwindSafe(self.router.clone().oneshot(req));
        let res = futures::FutureExt::catch_unwind(run).await.map_err(|_| anyhow::anyhow!("something went wrong in Lumen (Settings → About → Last problem)"))??;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 64 << 20).await?;
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        if !status.is_success() {
            let msg = v.get("error").and_then(|e| e.as_str()).map(String::from).unwrap_or_else(|| v.as_str().unwrap_or("").to_string());
            // (without the number: these words are shown to you)
            if msg.trim().is_empty() { anyhow::bail!("that didn't work ({})", status.as_u16()); }
            anyhow::bail!("{}", words::clear(&msg));
        }
        Ok(v)
    }

    /// Raw bytes from the API (covers, thumbnails); follows the engine's redirects to web images.
    pub async fn bytes(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        use tower::ServiceExt;
        // A picture on the web (posters from add-ons), or the one that was kept.
        if path.starts_with("https://") || path.starts_with("http://") { return pics::get(&self.app, path).await; }
        let mut req = axum::http::Request::builder().uri(path).header("host", "localhost").body(axum::body::Body::empty())?;
        req.extensions_mut().insert(axum::extract::ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))));
        let res = self.router.clone().oneshot(req).await?;
        if res.status().is_redirection() {
            let to = res.headers().get("location").and_then(|l| l.to_str().ok()).unwrap_or("").to_string();
            if to.starts_with("http") { return pics::get(&self.app, &to).await; }
            anyhow::bail!("redirect to {to}");
        }
        if !res.status().is_success() { anyhow::bail!("{}", res.status()); }
        Ok(axum::body::to_bytes(res.into_body(), 64 << 20).await?.to_vec())
    }

    /// An address mpv can open for an engine stream path, e.g. "/api/items/5/stream".
    pub fn url(&self, path: &str) -> String {
        self.app.here(path)
    }
}

/// The engine's API and streams, for who has the key. (No web pages here.)
fn behind(router: axum::Router, key: String, open: bool) -> axum::Router {
    use axum::{extract::Request, http::StatusCode, response::IntoResponse};
    axum::Router::new().fallback(move |mut req: Request| {
        let (router, key) = (router.clone(), key.clone());
        async move {
            let whole = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default();
            let path = match whole.strip_prefix(&key) { Some(p) => p, None if open => whole.as_str(), None => return StatusCode::NOT_FOUND.into_response() };
            if !["/api/", "/stream/", "/torrent/", "/media/", "/subs/"].iter().any(|p| path.starts_with(p)) { return StatusCode::NOT_FOUND.into_response(); }
            let Ok(to) = path.parse() else { return StatusCode::NOT_FOUND.into_response() };
            *req.uri_mut() = to;
            tower::ServiceExt::oneshot(router, req).await.into_response()
        }
    })
}

/// Opens/closes the home-network listener as "Allow phones" is switched, and follows IP changes.
async fn lan_loop(app: App, router: axum::Router) {
    let mut current: Option<(std::net::IpAddr, tokio::sync::oneshot::Sender<()>)> = None;
    loop {
        let want = if app.settings().allow_lan { app.lan_ip() } else { None };
        if want != current.as_ref().map(|c| c.0) {
            if let Some((ip, tx)) = current.take() {
                let _ = tx.send(());
                println!("  Phone access closed on {ip}");
            }
            if let Some(ip) = want {
                match tokio::net::TcpListener::bind(SocketAddr::new(ip, app.port)).await {
                    Ok(l) => {
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        let r = router.clone();
                        tokio::spawn(async move {
                            let _ = axum::serve(l, r.into_make_service_with_connect_info::<SocketAddr>())
                                .with_graceful_shutdown(async { let _ = rx.await; })
                                .await;
                        });
                        println!("  Phone access open: http://{ip}:{}", app.port);
                        current = Some((ip, tx));
                    }
                    Err(e) => eprintln!("  Couldn't open phone access on {ip}: {e}"),
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
}

#[cfg(test)]
mod key_tests {
    /// Another app on the phone gets nothing; Lumen's own player gets everything.
    #[tokio::test]
    async fn only_with_the_key() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;
        let app = crate::test_app();
        let inner = axum::Router::new().route("/api/info", axum::routing::get(|| async { "mine" })).route("/stream/a", axum::routing::get(|u: axum::http::Uri| async move { u.to_string() })).route("/", axum::routing::get(|| async { "page" }));
        let ask = |r: &axum::Router, p: &str| { let r = r.clone(); let q = Request::builder().uri(p).body(Body::empty()).unwrap(); async move { let a = r.oneshot(q).await.unwrap(); (a.status().as_u16(), String::from_utf8(axum::body::to_bytes(a.into_body(), 1000).await.unwrap().to_vec()).unwrap()) } };
        let shut = super::behind(inner.clone(), "/abc123".into(), false);
        for p in ["/api/info", "/", "/abc12/api/info", "/abc123", "/abc123/", "//api/info", "/api/abc123/info"] { assert_eq!(ask(&shut, p).await.0, 404, "{p}"); }
        assert_eq!(ask(&shut, "/abc123/api/info").await, (200, "mine".into()));
        assert_eq!(ask(&shut, "/abc123/stream/a?x=1&y=%20").await, (200, "/stream/a?x=1&y=%20".into()));
        assert_eq!(ask(&super::behind(inner, "/abc123".into(), true), "/api/info").await.0, 200);
        assert!(app.here("/x").ends_with(":0/x"));
    }
}

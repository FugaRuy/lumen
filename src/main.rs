//! Lumen — a personal all-in-one media hub: library, player, downloads, torrents.
// The desktop app has its own window, so no console window on Windows.
#![cfg_attr(all(windows, feature = "app", not(debug_assertions)), windows_subsystem = "windows")]
mod addons;
mod api;
mod auth;
mod covers;
#[cfg(feature = "app")]
mod desktop;
mod db;
mod export;
mod jobs;
mod media;
mod music;
mod msrc;
mod manga;
mod mihon;
mod reader;
mod books;
mod protect;
mod torrent;
mod track;
mod tools;
mod ytdlp;

use std::{collections::HashMap, net::SocketAddr, path::PathBuf, sync::{Arc, Mutex, RwLock}, time::Instant};

pub struct Inner {
    pub db: db::Db,
    pub jobs: jobs::Jobs,
    pub tools: tools::Tools,
    pub data: PathBuf,
    pub port: u16,
    pub settings: RwLock<db::Settings>,
    pub streams: Mutex<HashMap<i64, (String, Instant)>>,
    pub versions: Mutex<serde_json::Value>,
    pub http: reqwest::Client,
    pub torrents: torrent::Torrents,
    pub auth: auth::Auth,
    pub addons: addons::Addons,
    pub media: media::Media,
}
pub type App = Arc<Inner>;

impl Inner {
    pub fn settings(&self) -> db::Settings {
        self.settings.read().unwrap().clone()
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
            "" => {}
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

fn main() -> anyhow::Result<()> {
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
    std::fs::create_dir_all(&data)?;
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

    println!("Lumen {} starting…", env!("CARGO_PKG_VERSION"));
    let d = data.clone();
    let tools = tokio::task::spawn_blocking(move || tools::prepare(&d)).await?;

    let db = db::Db::open(&data.join("library.db"))?;
    db.init_reading();
    let mut settings = db.settings();
    if settings.media_dir.is_empty() {
        // The Android app picks a folder you can see in the Files app (Android/media/…).
        settings.media_dir = std::env::var("LUMEN_MEDIA_DIR").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| data.join("media").to_string_lossy().into_owned());
        db.save_settings(&settings)?;
    }
    std::fs::create_dir_all(&settings.media_dir).ok();

    let app: App = Arc::new(Inner {
        db,
        jobs: jobs::Jobs::default(),
        tools,
        data,
        port,
        settings: RwLock::new(settings),
        streams: Mutex::new(HashMap::new()),
        versions: Mutex::new(serde_json::json!({})),
        torrents: torrent::Torrents::default(),
        auth: auth::Auth::default(),
        addons: addons::Addons::default(),
        media: media::Media::default(),
        http: reqwest::Client::builder().user_agent("Lumen/0.1").timeout(std::time::Duration::from_secs(20)).build()?,
    });

    tokio::spawn(api::refresh_versions(app.clone()));
    {
        // First run: install Cinemeta (Stremio's official movie & series catalog), like Stremio does.
        books::ensure_catalogs(&app);
        let app = app.clone();
        tokio::spawn(async move { addons::ensure_catalog(&app).await; addons::regroup_old(&app).await; });
    }

    app.auth.load(app.db.device_hashes());
    tokio::spawn(torrent::start(app.clone()));
    tokio::spawn(torrent::sync_loop(app.clone()));
    jobs::restore(&app);
    jobs::resume(&app);
    tokio::spawn(jobs::save_loop(app.clone()));
    tokio::spawn(jobs::dispatcher(app.clone()));
    tokio::spawn(jobs::follow_loop(app.clone()));
    let _ = reader::CONVERTED.set(app.data.join("converted"));
    msrc::load_passed(app.data.join("site-checks.json"));
    manga::init(&app);
    track::init(&app);
    tokio::spawn(track::sync_loop(app.clone()));
    tokio::spawn(manga::update_loop(app.clone()));

    // Only this PC can connect by default. Phone access is a separate listener on the
    // home-network address, switched on/off from Settings → Phone access.
    let router = api::router(app.clone());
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

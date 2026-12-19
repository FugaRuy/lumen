//! Lumen — a personal, Stremio-style hub for learning videos and podcasts.
mod api;
mod auth;
mod db;
mod jobs;
mod protect;
mod torrent;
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
}
pub type App = Arc<Inner>;

impl Inner {
    pub fn settings(&self) -> db::Settings {
        self.settings.read().unwrap().clone()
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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let exe_dir = std::env::current_exe()?.parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    // Portable by default: everything lives next to the program, so it stays off C: if you put it elsewhere.
    let data = std::env::var("LUMEN_DATA").map(PathBuf::from).unwrap_or_else(|_| exe_dir.join("lumen-data"));
    std::fs::create_dir_all(&data)?;
    let port: u16 = std::env::var("LUMEN_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8686);

    println!("Lumen {} starting…", env!("CARGO_PKG_VERSION"));
    let d = data.clone();
    let tools = tokio::task::spawn_blocking(move || tools::prepare(&d)).await?;

    let db = db::Db::open(&data.join("library.db"))?;
    let mut settings = db.settings();
    if settings.media_dir.is_empty() {
        settings.media_dir = data.join("media").to_string_lossy().into_owned();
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
        http: reqwest::Client::builder().user_agent("Lumen/0.1").timeout(std::time::Duration::from_secs(20)).build()?,
    });

    tokio::spawn(api::refresh_versions(app.clone()));

    app.auth.load(app.db.device_hashes());
    tokio::spawn(torrent::start(app.clone()));
    tokio::spawn(torrent::sync_loop(app.clone()));
    jobs::resume(&app);
    tokio::spawn(jobs::dispatcher(app.clone()));
    tokio::spawn(jobs::follow_loop(app.clone()));

    let local = format!("http://localhost:{port}");
    // Only this PC can connect by default. Phone access is a separate listener on the
    // home-network address, switched on/off from Settings → Phone access.
    let router = api::router(app.clone());
    let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Port {port} is busy ({e}). Lumen may already be running — opening it.");
            let _ = open::that(&local);
            return Ok(());
        }
    };
    if let Ok(l6) = tokio::net::TcpListener::bind(SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port))).await {
        let r = router.clone();
        tokio::spawn(async move { let _ = axum::serve(l6, r.into_make_service_with_connect_info::<SocketAddr>()).await; });
    }
    tokio::spawn(lan_loop(app.clone(), router.clone()));
    println!();
    println!("  On this PC:   {local}");
    println!("  Phone access: off — turn it on in Settings → Phone access");
    println!("  Data folder:  {}", app.data.display());
    println!();
    println!("Keep this window open while you use Lumen. Close it to quit.");
    if std::env::var("LUMEN_NO_BROWSER").is_err() {
        let _ = open::that(&local);
    }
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

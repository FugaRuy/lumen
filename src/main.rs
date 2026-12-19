//! Lumen — a personal, Stremio-style hub for learning videos and podcasts.
mod api;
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
}
pub type App = Arc<Inner>;

impl Inner {
    pub fn settings(&self) -> db::Settings {
        self.settings.read().unwrap().clone()
    }
    pub fn lan_url(&self) -> Option<String> {
        let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("192.168.0.1:80").or_else(|_| s.connect("8.8.8.8:80")).ok()?;
        let ip = s.local_addr().ok()?.ip();
        (!ip.is_loopback() && !ip.is_unspecified()).then(|| format!("http://{ip}:{}", self.port))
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
        http: reqwest::Client::builder().user_agent("Lumen/0.1").timeout(std::time::Duration::from_secs(20)).build()?,
    });

    {
        let app = app.clone();
        tokio::spawn(async move {
            let v = serde_json::json!({
                "yt-dlp": tools::version(&app.tools.ytdlp, "--version").await,
                "gallery-dl": tools::version(&app.tools.gallerydl, "--version").await,
                "ffmpeg": match &app.tools.ffmpeg_dir {
                    Some(d) => tools::version(&d.join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" }), "-version").await,
                    None => tools::version(std::path::Path::new("ffmpeg"), "-version").await,
                },
            });
            *app.versions.lock().unwrap() = v;
        });
    }

    tokio::spawn(torrent::start(app.clone()));
    tokio::spawn(torrent::sync_loop(app.clone()));
    jobs::resume(&app);
    tokio::spawn(jobs::dispatcher(app.clone()));
    tokio::spawn(jobs::follow_loop(app.clone()));

    let local = format!("http://localhost:{port}");
    let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Port {port} is busy ({e}). Lumen may already be running — opening it.");
            let _ = open::that(&local);
            return Ok(());
        }
    };
    println!();
    println!("  On this PC:            {local}");
    if let Some(lan) = app.lan_url() {
        println!("  On your phone (Wi-Fi): {lan}");
    }
    println!("  Data folder:           {}", app.data.display());
    println!();
    println!("Keep this window open while you use Lumen. Close it to quit.");
    if std::env::var("LUMEN_NO_BROWSER").is_err() {
        let _ = open::that(&local);
    }
    axum::serve(listener, api::router(app)).await?;
    Ok(())
}

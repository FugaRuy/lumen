//! Library storage (SQLite): sources (channels, playlists, feeds, series), items and settings.
use anyhow::Result;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use parking_lot::Mutex;
use std::{path::Path, time::{SystemTime, UNIX_EPOCH}};

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

const SCHEMA: &str = r#"
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS sources(
  id INTEGER PRIMARY KEY, url TEXT UNIQUE NOT NULL, title TEXT NOT NULL DEFAULT '',
  kind TEXT NOT NULL DEFAULT 'playlist', follow INTEGER NOT NULL DEFAULT 0,
  auto_max INTEGER NOT NULL DEFAULT 3, preset TEXT NOT NULL DEFAULT '',
  last_checked INTEGER NOT NULL DEFAULT 0, added_at INTEGER NOT NULL DEFAULT 0,
  thumb TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS items(
  id INTEGER PRIMARY KEY, source_id INTEGER, url TEXT UNIQUE NOT NULL,
  title TEXT NOT NULL DEFAULT '', uploader TEXT NOT NULL DEFAULT '', duration REAL,
  thumb TEXT NOT NULL DEFAULT '', season INTEGER, episode INTEGER, idx INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'remote', file TEXT NOT NULL DEFAULT '', subs TEXT NOT NULL DEFAULT '[]',
  is_audio INTEGER NOT NULL DEFAULT 0, position REAL NOT NULL DEFAULT 0, watched INTEGER NOT NULL DEFAULT 0,
  last_played INTEGER NOT NULL DEFAULT 0, added_at INTEGER NOT NULL DEFAULT 0,
  preset TEXT NOT NULL DEFAULT '', error TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS items_source ON items(source_id);
CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS playlists(id INTEGER PRIMARY KEY, name TEXT NOT NULL, created INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS playlist_items(playlist_id INTEGER NOT NULL, item_id INTEGER NOT NULL, pos INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(playlist_id, item_id));
CREATE TABLE IF NOT EXISTS seen(meta_id TEXT PRIMARY KEY, at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS picked(key INTEGER PRIMARY KEY, kind TEXT NOT NULL, shown INTEGER NOT NULL DEFAULT 0, landed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS follows(
  meta_id TEXT PRIMARY KEY, meta_type TEXT NOT NULL, name TEXT NOT NULL DEFAULT '', poster TEXT NOT NULL DEFAULT '',
  added_at INTEGER NOT NULL DEFAULT 0, last_check INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS addons(
  id INTEGER PRIMARY KEY, url TEXT UNIQUE NOT NULL, base TEXT NOT NULL, manifest TEXT NOT NULL, added_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS devices(
  id INTEGER PRIMARY KEY, token_hash TEXT UNIQUE NOT NULL, name TEXT NOT NULL DEFAULT '',
  created INTEGER NOT NULL DEFAULT 0, last_seen INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS torrents(
  hash TEXT PRIMARY KEY, name TEXT NOT NULL DEFAULT '', source_id INTEGER, folder TEXT NOT NULL DEFAULT '',
  files TEXT NOT NULL DEFAULT '[]', added_at INTEGER NOT NULL DEFAULT 0, auto_paused INTEGER NOT NULL DEFAULT 0);
"#;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub args: String,
    pub audio: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub media_dir: String,
    pub default_preset: String,
    pub subtitles: bool,
    pub sub_langs: String,
    pub sponsorblock: bool,
    /// Titles and pictures without the shouting (DeArrow), and an estimate of the dislikes (Return YouTube Dislike).
    pub calm_titles: bool,
    pub show_dislikes: bool,
    pub sb_categories: String,
    pub embed_meta: bool,
    pub concurrency: u32,
    pub rate_limit: String,
    /// How many lines to one server for a download or a film (0 = as many as helps).
    pub lines: u32,
    pub cache_on_play: bool,
    /// Downloads (torrents too) wait while the device is on mobile data. Playing isn't affected.
    pub wifi_only: bool,
    pub check_hours: u32,
    // --- what's new (news.rs): what to tell about ---
    pub notify_shows: bool,
    pub notify_podcasts: bool,
    pub notify_videos: bool,
    pub notify_chapters: bool,
    /// The phone also looks while Lumen is closed.
    pub notify_closed: bool,
    /// Downloads that are ready while you're not looking at Lumen.
    pub notify_done: bool,
    /// New episodes and uploads of what you follow download by themselves (otherwise you're only told).
    pub follow_download: bool,
    pub autoplay_next: bool,
    /// A video counts as watched once you've seen this much of it, in percent (100 = only at the end).
    pub watched_at: u32,
    /// Movies, shows and torrents only download between these hours, on Wi-Fi.
    pub night_only: bool,
    pub night_from: u32,
    pub night_to: u32,
    /// Downloaded videos and podcasts go this many days after you watched them (0 = they stay).
    pub delete_watched_days: u32,
    /// What you only watched from torrents goes this many days after you last watched it (0 = it stays).
    pub streamed_days: u32,
    /// Downloads wait while the battery is below 15 % and the phone isn't charging.
    pub spare_battery: bool,
    /// The same for chapters of manga and novels you read. Bookmarked ones stay.
    pub delete_read_days: u32,
    pub presets: Vec<Preset>,
    // --- torrents & protection ---
    pub torrent_dir: String,
    pub seed_mode: String, // stop | ratio | always
    pub seed_ratio: f64,
    pub dl_limit_kb: u32,
    pub ul_limit_kb: u32,
    pub peer_limit: u32,
    pub block_risky: bool,
    pub risky_ext: String,
    pub scan_mode: String, // torrents | all | off
    pub scan_action: String, // quarantine | delete
    pub killswitch: bool,
    pub vpn_adapter: String,
    pub proxy_url: String,
    pub blocklist_url: String,
    pub upnp: bool,
    pub allow_lan: bool,
    /// Play the English dub (when a file has one) instead of the original audio.
    pub prefer_dub: bool,
    /// Turn English subtitles on automatically.
    pub auto_subs: bool,
    /// Quality the one-click buttons aim for: 2160p | 1080p | 720p | 480p
    pub pref_quality: String,
    /// The most on mobile data: 720p | 480p | 360p ("" = the same as on Wi-Fi).
    pub mobile_quality: String,
    /// Prefer releases with original + English audio ("dual audio").
    pub prefer_dual: bool,
    /// Largest size one-click downloads may pick, in GB (0 = no limit).
    pub max_size_gb: f64,
    /// Streaming speed profile, like Stremio's: balanced | fast | ultra
    pub stream_profile: String,
    /// Default format for music downloads: mp3 | m4a | opus | flac
    pub music_format: String,
    /// Sign YouTube requests in with your browser's cookies ("" off, or firefox/chrome/edge/brave/opera/vivaldi/file).
    pub yt_cookies: String,
    /// cookies.txt path when yt_cookies == "file".
    pub yt_cookies_file: String,
    /// Set when you remove Cinemeta yourself, so Lumen doesn't add it back.
    pub cinemeta_removed: bool,
    pub opensubs_removed: bool,
    // --- manga (Mihon-style library) ---
    /// Check library manga for new chapters every N hours (0 = only when you press Update).
    pub manga_update_hours: u32,
    /// Don't check manga marked Completed / Cancelled.
    pub manga_skip_completed: bool,
    /// New chapters of library manga download by themselves.
    pub manga_auto_dl: bool,
    /// While reading, download the next N chapters (0 = off).
    pub manga_ahead: u32,
    /// Delete a chapter's download once it's marked read (bookmarked chapters are kept).
    pub manga_delete_read: bool,
    /// Save chapters as CBZ files (otherwise as folders of pictures).
    pub manga_cbz: bool,
    /// Folder for the Local source ("" = "Local manga" in the download folder).
    pub manga_local_dir: String,
    /// Size of the cache for pages read online, in MB.
    pub manga_cache_mb: u32,
    /// Show sources marked 18+.
    pub manga_nsfw: bool,
    /// Where exports go (empty = Exports inside the library folder).
    #[serde(default)]
    pub export_dir: String,
    /// Look up missing covers by name (Cinemeta posters, Deezer album art, Open Library book covers).
    pub cover_lookup: bool,
}

impl Settings {
    /// The quality to look for now, in lines (None = any): on mobile data maybe less.
    pub fn lines(&self) -> Option<i64> { self.lines_on(crate::jobs::METERED.load(std::sync::atomic::Ordering::Relaxed)) }
    pub fn lines_on(&self, mobile: bool) -> Option<i64> {
        let n = |s: &str| s.trim_end_matches('p').parse::<i64>().ok();
        let normal = if self.pref_quality == "any" { None } else { Some(n(&self.pref_quality).unwrap_or(1080)) };
        match n(&self.mobile_quality).filter(|_| mobile) { Some(m) => Some(normal.map_or(m, |x| x.min(m))), None => normal }
    }
}
impl Settings {
    /// From how they were saved. One that isn't what it should be (from a very old or a newer Lumen) gets its usual value; the
    /// others stay as you set them.
    pub fn read(text: &str) -> Settings {
        if let Ok(s) = serde_json::from_str(text) { return s; }
        let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(text) else { return Settings::default() };
        let Ok(mut all) = serde_json::to_value(Settings::default()) else { return Settings::default() };
        for (k, v) in saved {
            let Some(was) = all.get(&k).cloned() else { continue };
            all[&k] = v;
            if serde_json::from_value::<Settings>(all.clone()).is_err() { all[&k] = was; }
        }
        serde_json::from_value(all).unwrap_or_default()
    }
}

impl Default for Settings {
    fn default() -> Self {
        let p = |id: &str, name: &str, args: &str, audio: bool| Preset {
            id: id.into(), name: name.into(), args: args.into(), audio,
        };
        Settings {
            media_dir: String::new(),
            default_preset: "best".into(),
            subtitles: true,
            sub_langs: "en.*,en".into(),
            sponsorblock: true,
            calm_titles: true,
            show_dislikes: true,
            sb_categories: "sponsor,selfpromo,interaction".into(),
            embed_meta: true,
            concurrency: 2,
            rate_limit: String::new(),
            lines: 0,
            cache_on_play: false,
            wifi_only: false,
            check_hours: 6,
            notify_shows: true,
            notify_podcasts: true,
            notify_videos: true,
            notify_chapters: true,
            notify_closed: true,
            notify_done: true,
            follow_download: true,
            autoplay_next: true,
            watched_at: 80,
            night_only: false,
            night_from: 1,
            night_to: 7,
            delete_watched_days: 0,
            streamed_days: 3,
            spare_battery: false,
            delete_read_days: 0,
            presets: vec![
                p("best", "Best (up to 1080p)", "-f bv*+ba/b -S res:1080,vcodec:h264,acodec:m4a --merge-output-format mp4", false),
                p("720", "Balanced (720p)", "-f bv*+ba/b -S res:720,vcodec:h264,acodec:m4a --merge-output-format mp4", false),
                p("480", "Small (480p)", "-f bv*+ba/b -S res:480,vcodec:h264,acodec:m4a --merge-output-format mp4", false),
                p("max", "Max quality (4K, any codec)", "-f bv*+ba/b -S res --merge-output-format mp4", false),
                p("audio", "Audio only (podcasts)", "-f ba/b -x --audio-format m4a", true),
            ],
            torrent_dir: String::new(),
            seed_mode: "stop".into(),
            seed_ratio: 1.0,
            dl_limit_kb: 0,
            ul_limit_kb: 0,
            peer_limit: 0,
            block_risky: true,
            risky_ext: "exe msi msix appx bat cmd com scr pif cpl vbs vbe js jse wsf wsh ps1 psm1 hta lnk url reg dll sys jar apk app dmg pkg deb rpm sh run bin iso img vhd".into(),
            scan_mode: "torrents".into(),
            scan_action: "quarantine".into(),
            killswitch: false,
            vpn_adapter: String::new(),
            proxy_url: String::new(),
            blocklist_url: String::new(),
            upnp: false,
            allow_lan: false,
            cinemeta_removed: false,
            opensubs_removed: false,
            prefer_dub: false,
            auto_subs: true,
            pref_quality: "1080p".into(),
            mobile_quality: String::new(),
            prefer_dual: true,
            max_size_gb: 0.0,
            stream_profile: "fast".into(),
            music_format: "mp3".into(),
            yt_cookies: String::new(),
            yt_cookies_file: String::new(),
            manga_update_hours: 12,
            manga_skip_completed: true,
            manga_auto_dl: false,
            manga_ahead: 0,
            manga_delete_read: false,
            manga_cbz: true,
            manga_local_dir: String::new(),
            manga_cache_mb: 400,
            manga_nsfw: false,
            export_dir: String::new(),
            cover_lookup: true,
        }
    }
}

impl Settings {
    pub fn preset(&self, id: &str) -> Preset {
        if let Some(p) = music_preset(id) {
            return p;
        }
        self.presets.iter().find(|p| p.id == id)
            .or_else(|| self.presets.iter().find(|p| p.id == self.default_preset))
            .or(self.presets.first())
            .cloned()
            .unwrap_or_else(|| Settings::default().presets[0].clone())
    }
}

/// Built-in music formats (always available, whatever presets you've edited).
pub fn music_preset(id: &str) -> Option<Preset> {
    let tags = "--embed-metadata --embed-thumbnail --convert-thumbnails jpg";
    let (name, args) = match id {
        "music-mp3" => ("MP3 320 kbps", format!("-f ba/b -x --audio-format mp3 --audio-quality 320K {tags}")),
        "music-m4a" => ("M4A (AAC)", format!("-f ba[acodec^=mp4a]/ba/b -x --audio-format m4a {tags}")),
        "music-opus" => ("Opus (best original)", format!("-f ba/b -x --audio-format opus {tags}")),
        "music-flac" => ("FLAC", format!("-f ba/b -x --audio-format flac {tags}")),
        _ => return None,
    };
    Some(Preset { id: id.into(), name: name.into(), args, audio: true })
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Item {
    pub id: i64,
    pub source_id: Option<i64>,
    pub source_title: String,
    pub url: String,
    pub title: String,
    pub uploader: String,
    pub duration: Option<f64>,
    pub thumb: String,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub idx: i64,
    pub status: String,
    pub file: String,
    pub subs: Value,
    pub is_audio: bool,
    pub position: f64,
    pub watched: bool,
    pub last_played: i64,
    pub added_at: i64,
    pub preset: String,
    pub error: String,
    /// Stremio-style id this item came from (e.g. movie "tt0111161", episode "tt0944947:1:2").
    pub meta_type: Option<String>,
    pub meta_id: Option<String>,
    /// "" for videos, "music" for songs.
    pub section: String,
    pub artist: String,
    pub album: String,
    pub track: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Entry {
    pub url: String,
    pub title: String,
    #[serde(default)] pub uploader: String,
    #[serde(default)] pub duration: Option<f64>,
    #[serde(default)] pub thumb: String,
    #[serde(default)] pub season: Option<i64>,
    #[serde(default)] pub episode: Option<i64>,
    #[serde(default)] pub idx: i64,
    #[serde(default)] pub audio: bool,
    /// When it came out, and what it's about (podcasts).
    #[serde(default)] pub date: i64,
    #[serde(default)] pub about: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Source {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub kind: String,
    pub follow: bool,
    pub auto_max: i64,
    pub preset: String,
    pub last_checked: i64,
    pub thumb: String,
    pub total: i64,
    pub downloaded: i64,
    pub watched: i64,
}

const ITEM_COLS: &str = "i.id,i.source_id,COALESCE(s.title,''),i.url,i.title,i.uploader,i.duration,i.thumb,i.season,i.episode,i.idx,i.status,i.file,i.subs,i.is_audio,i.position,i.watched,i.last_played,i.added_at,i.preset,i.error,i.meta_type,i.meta_id,i.section,i.artist,i.album,i.track FROM items i LEFT JOIN sources s ON s.id=i.source_id";

fn row_item(r: &Row) -> rusqlite::Result<Item> {
    let subs: String = r.get(13)?;
    Ok(Item {
        id: r.get(0)?, source_id: r.get(1)?, source_title: r.get(2)?, url: r.get(3)?,
        title: r.get(4)?, uploader: r.get(5)?, duration: r.get(6)?, thumb: r.get(7)?,
        season: r.get(8)?, episode: r.get(9)?, idx: r.get(10)?, status: r.get(11)?,
        file: r.get(12)?, subs: serde_json::from_str(&subs).unwrap_or(Value::Array(vec![])),
        is_audio: r.get::<_, i64>(14)? != 0, position: r.get(15)?, watched: r.get::<_, i64>(16)? != 0,
        last_played: r.get(17)?, added_at: r.get(18)?, preset: r.get(19)?, error: r.get(20)?,
        meta_type: r.get(21)?, meta_id: r.get(22)?,
        section: r.get(23)?, artist: r.get(24)?, album: r.get(25)?, track: r.get(26)?,
    })
}

/// Lists have no end of their own: a library can have thousands of songs, a channel thousands of videos.
pub const ALL: i64 = 1_000_000;

#[derive(Deserialize, Default)]
pub struct ItemQuery {
    /// "music" = only songs; anything else = videos & everything that isn't music.
    pub section: Option<String>,
    pub q: Option<String>,
    pub source: Option<i64>,
    pub status: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
}

pub struct Db(Mutex<Connection>);

/// The number for something new. Never one that was used before: SQLite gives the number of the last thing you deleted to the
/// next one, and that one then had its pictures, its subtitles, its marks and its place in your playlists.
pub const NEXT_ITEM: &str = "(SELECT MAX(IFNULL((SELECT MAX(id) FROM items),0), IFNULL((SELECT CAST(value AS INTEGER) FROM settings WHERE key='kv:top:items'),0))+1)";
pub const NEXT_SOURCE: &str = "(SELECT MAX(IFNULL((SELECT MAX(id) FROM sources),0), IFNULL((SELECT CAST(value AS INTEGER) FROM settings WHERE key='kv:top:sources'),0))+1)";

/// has(text, words) in a question to the library: compared as in `words::Look`.
fn teach(c: &Connection) -> rusqlite::Result<()> {
    use rusqlite::functions::FunctionFlags as F;
    c.create_scalar_function("has", 2, F::SQLITE_UTF8 | F::SQLITE_DETERMINISTIC, |x| {
        let look = x.get_or_create_aux(1, |v| -> Result<_, rusqlite::types::FromSqlError> { Ok(crate::words::Look::new(v.as_str()?)) })?;
        Ok(look.fits(x.get_raw(0).as_str().unwrap_or("")))
    })
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let c = Connection::open(path)?;
        teach(&c)?;
        c.execute_batch(SCHEMA)?;
        // Upgrades for libraries created by older versions (errors mean "already there").
        for sql in [
            "ALTER TABLE items ADD COLUMN meta_type TEXT",
            "ALTER TABLE playlists ADD COLUMN used INTEGER NOT NULL DEFAULT 0", // when you last did something with it
            "ALTER TABLE items ADD COLUMN meta_id TEXT",
            "ALTER TABLE items ADD COLUMN section TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE items ADD COLUMN artist TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE items ADD COLUMN album TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE items ADD COLUMN track INTEGER",
            "ALTER TABLE sources ADD COLUMN section TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE torrents ADD COLUMN watch_only TEXT NOT NULL DEFAULT '[]'",
        ] {
            let _ = c.execute(sql, []);
        }
        let _ = c.execute("CREATE INDEX IF NOT EXISTS items_meta ON items(meta_id)", []);
        // The highest number that was ever used (see NEXT_ITEM). A library from before this starts a thousand further: nobody
        // knows any more what its last deleted things were.
        for t in ["items", "sources"] {
            let _ = c.execute(&format!("INSERT OR IGNORE INTO settings(key,value) SELECT 'kv:top:{t}', MAX(id)+1000 FROM {t}"), []);
            c.execute_batch(&format!("CREATE TEMP TRIGGER top_{t} AFTER DELETE ON main.{t} BEGIN INSERT INTO settings(key,value) VALUES('kv:top:{t}', OLD.id) ON CONFLICT(key) DO UPDATE SET value=MAX(CAST(value AS INTEGER), OLD.id); END;"))?;
        }
        Ok(Db(Mutex::new(c)))
    }

    fn c(&self) -> parking_lot::MutexGuard<'_, Connection> {
        self.0.lock()
    }

    /// For modules that keep their own tables (manga.rs).
    pub fn conn(&self) -> parking_lot::MutexGuard<'_, Connection> {
        self.c()
    }

    /// Small saved values (timestamps and the like) next to the settings.
    pub fn kv(&self, key: &str) -> Option<String> {
        self.c().query_row("SELECT value FROM settings WHERE key=?1", params![format!("kv:{key}")], |r| r.get(0)).optional().ok().flatten()
    }
    pub fn set_kv(&self, key: &str, value: &str) {
        let _ = self.c().execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![format!("kv:{key}"), value],
        );
    }

    pub fn settings(&self) -> Settings {
        let v: Option<String> = self.c()
            .query_row("SELECT value FROM settings WHERE key='settings'", [], |r| r.get(0))
            .optional().ok().flatten();
        v.map(|s| Settings::read(&s)).unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        self.c().execute(
            "INSERT INTO settings(key,value) VALUES('settings',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![serde_json::to_string(s)?],
        )?;
        Ok(())
    }

    /// Insert a source or return the existing one with the same URL.
    pub fn upsert_source(&self, url: &str, title: &str, kind: &str, thumb: &str) -> Result<i64> {
        let (c, title) = (self.c(), crate::links::one_line(title));
        c.execute(
            &format!("INSERT OR IGNORE INTO sources(id,url,title,kind,added_at,thumb) VALUES({NEXT_SOURCE},?1,?2,?3,?4,?5)"),
            params![url, title, kind, now(), thumb],
        )?;
        if !thumb.is_empty() {
            c.execute("UPDATE sources SET thumb=?2 WHERE url=?1 AND thumb=''", params![url, thumb])?;
        }
        Ok(c.query_row("SELECT id FROM sources WHERE url=?1", params![url], |r| r.get(0))?)
    }

    pub fn update_source(&self, id: i64, v: &Value) -> Result<()> {
        let c = self.c();
        if let Some(b) = v.get("follow").and_then(Value::as_bool) {
            c.execute("UPDATE sources SET follow=?2 WHERE id=?1", params![id, b as i64])?;
        }
        if let Some(n) = v.get("auto_max").and_then(Value::as_i64) {
            c.execute("UPDATE sources SET auto_max=?2 WHERE id=?1", params![id, n.clamp(0, 500)])?;
        }
        if let Some(p) = v.get("preset").and_then(Value::as_str) {
            c.execute("UPDATE sources SET preset=?2 WHERE id=?1", params![id, p])?;
        }
        if let Some(t) = v.get("title").and_then(Value::as_str) {
            if !t.trim().is_empty() {
                c.execute("UPDATE sources SET title=?2 WHERE id=?1", params![id, crate::links::one_line(t)])?;
            }
        }
        Ok(())
    }

    /// The clock was ahead for a while: moments that still have to come become now, so that what you played then doesn't stay on
    /// top for years, and what was looked at then is looked at again.
    pub fn no_future(&self) {
        let (c, t) = (self.c(), now());
        for (table, col, to) in [("items", "last_played", t), ("items", "added_at", t), ("sources", "added_at", t), ("sources", "last_checked", 0), ("follows", "added_at", t), ("follows", "last_check", 0), ("news", "at", t), ("seen", "at", t)] {
            let _ = c.execute(&format!("UPDATE {table} SET {col}=?1 WHERE {col}>?2"), params![to, t + 3600]);
        }
    }
    pub fn touch_source_at(&self, id: i64, at: i64) { let _ = self.c().execute("UPDATE sources SET last_checked=?2 WHERE id=?1", params![id, at]); }
    pub fn touch_source(&self, id: i64) {
        let _ = self.c().execute("UPDATE sources SET last_checked=?2 WHERE id=?1", params![id, now()]);
    }

    /// Video sources (channels, playlists, courses, podcasts, shows).
    pub fn sources(&self) -> Result<Vec<Source>> {
        // A torrent's own entry is hidden once its episodes moved under their show.
        self.sources_q("s.section = '' AND NOT ((s.kind = 'torrent' OR s.url LIKE 'addon:%') AND NOT EXISTS (SELECT 1 FROM items x WHERE x.source_id = s.id))")
    }

    fn sources_q(&self, cond: &str) -> Result<Vec<Source>> {
        let c = self.c();
        let mut st = c.prepare(&format!(
            "SELECT s.id,s.url,s.title,s.kind,s.follow,s.auto_max,s.preset,s.last_checked,s.thumb,
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id),
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.status='done'),
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.watched=1)
             FROM sources s WHERE {cond} ORDER BY s.title COLLATE NOCASE"))?;
        let rows = st.query_map([], |r| Ok(Source {
            id: r.get(0)?, url: r.get(1)?, title: r.get(2)?, kind: r.get(3)?,
            follow: r.get::<_, i64>(4)? != 0, auto_max: r.get(5)?, preset: r.get(6)?,
            last_checked: r.get(7)?, thumb: r.get(8)?, total: r.get(9)?, downloaded: r.get(10)?, watched: r.get(11)?,
        }))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn source(&self, id: i64) -> Option<Source> {
        self.sources_q(&format!("s.id = {id}")).ok()?.into_iter().next()
    }

    /// The first few items of a group, in order.
    pub fn items_of_source(&self, id: i64, n: i64) -> Vec<Item> {
        let c = self.c();
        let Ok(mut st) = c.prepare(&format!("SELECT {ITEM_COLS} WHERE i.source_id=?1 ORDER BY COALESCE(i.season, 0), COALESCE(i.track, i.episode, i.idx), i.id LIMIT ?2")) else { return vec![] };
        st.query_map(params![id, n], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    pub fn delete_source(&self, id: i64) -> Result<Vec<Item>> {
        let items = self.items(&ItemQuery { source: Some(id), limit: Some(1_000_000), ..Default::default() })?;
        let c = self.c();
        c.execute("DELETE FROM items WHERE source_id=?1", params![id])?;
        c.execute("DELETE FROM sources WHERE id=?1", params![id])?;
        Ok(items)
    }

    /// Returns (item id, was newly inserted).
    pub fn insert_item(&self, source_id: i64, e: &Entry) -> Result<(i64, bool)> {
        let c = self.c();
        let n = c.execute(
            &format!("INSERT OR IGNORE INTO items(id,source_id,url,title,uploader,duration,thumb,season,episode,idx,is_audio,added_at)
             VALUES({NEXT_ITEM},?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"),
            params![source_id, e.url, crate::links::one_line(&e.title), crate::links::one_line(&e.uploader), e.duration, e.thumb, e.season, e.episode, e.idx, e.audio as i64, now()],
        )?;
        let id = c.query_row("SELECT id FROM items WHERE url=?1", params![e.url], |r| r.get(0))?;
        if e.date > 0 || !e.about.is_empty() { let _ = c.execute("UPDATE items SET date_upload=CASE WHEN ?2>0 THEN ?2 ELSE date_upload END, about=CASE WHEN ?3='' THEN about ELSE ?3 END WHERE id=?1", params![id, e.date, e.about]); }
        Ok((id, n > 0))
    }
    /// When everything in a podcast came out (what's known of it).
    pub fn dates(&self, source_id: i64) -> std::collections::HashMap<i64, i64> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT id, date_upload FROM items WHERE source_id=?1 AND date_upload>0") else { return Default::default() };
        st.query_map(params![source_id], |r| Ok((r.get(0)?, r.get(1)?))).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
    /// The same episode, at another address now.
    pub fn moved_to(&self, id: i64, url: &str) { let _ = self.c().execute("UPDATE OR IGNORE items SET url=?2 WHERE id=?1", params![id, url]); }
    pub fn set_about(&self, id: i64, date: i64, about: &str) { let _ = self.c().execute("UPDATE items SET date_upload=?2, about=?3 WHERE id=?1", params![id, date, about]); }
    /// What an episode is about, in the words of its makers.
    pub fn about(&self, id: i64) -> String { self.c().query_row("SELECT about FROM items WHERE id=?1", params![id], |r| r.get(0)).unwrap_or_default() }

    pub fn set_meta(&self, id: i64, meta_type: &str, meta_id: &str) {
        let _ = self.c().execute("UPDATE items SET meta_type=?2, meta_id=?3 WHERE id=?1", params![id, meta_type, meta_id]);
    }

    /// Put an item under a show/movie entry with its season & episode.
    pub fn move_item(&self, id: i64, source_id: i64, season: Option<i64>, episode: Option<i64>, title: &str, thumb: &str) {
        let c = self.c();
        let _ = c.execute("UPDATE items SET source_id=?2, season=?3, episode=?4, idx=COALESCE(?3,0)*10000+COALESCE(?4,0) WHERE id=?1", params![id, source_id, season, episode]);
        if !title.is_empty() { let _ = c.execute("UPDATE items SET title=?2 WHERE id=?1", params![id, crate::links::one_line(title)]); }
        if !thumb.is_empty() { let _ = c.execute("UPDATE items SET thumb=?2 WHERE id=?1", params![id, thumb]); }
    }

    /// Items picked in Discover that aren't under their show/movie yet (from older versions).
    pub fn ungrouped_meta_items(&self) -> Vec<Item> {
        let c = self.c();
        let Ok(mut st) = c.prepare(&format!("SELECT {ITEM_COLS} WHERE i.meta_id IS NOT NULL AND i.meta_id != '' AND (s.url IS NULL OR (s.url NOT LIKE 'show:%' AND s.url NOT LIKE 'movie:%'))")) else { return vec![] };
        st.query_map([], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    /// What you already have of a show/movie: video id → item.
    /// Movies and episodes marked as watched that aren't in the library ("tt123", "tt123:1:4").
    pub fn seen(&self, base: &str) -> Vec<String> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT meta_id FROM seen WHERE meta_id = ?1 OR substr(meta_id, 1, length(?1) + 1) = ?1 || ':'") else { return vec![] };
        st.query_map(params![base], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
    /// Marks movies and episodes by their number in the catalogs. Returns the library items among them.
    pub fn set_seen(&self, metas: &[String], on: bool) -> Vec<i64> {
        let c = self.c();
        let mut items = vec![];
        for m in metas {
            let _ = if on { c.execute("INSERT OR REPLACE INTO seen(meta_id, at) VALUES(?1, ?2)", params![m, now()]) } else { c.execute("DELETE FROM seen WHERE meta_id=?1", params![m]) };
            if let Ok(mut st) = c.prepare("SELECT id FROM items WHERE meta_id=?1") { if let Ok(l) = st.query_map(params![m], |r| r.get::<_, i64>(0)) { items.extend(l.filter_map(|x| x.ok())); } }
        }
        items
    }
    /// Watched somewhere else. What's marked here already keeps its date.
    pub fn also_seen<'a>(&self, metas: impl IntoIterator<Item = &'a String>) {
        let mut c = self.c();
        let Ok(t) = c.transaction() else { return };
        for m in metas { let _ = t.execute("INSERT OR IGNORE INTO seen(meta_id, at) VALUES(?1, ?2)", params![m, now()]); }
        let _ = t.commit();
    }
    /// Is this a movie or an episode?
    pub fn is_title(&self, id: i64) -> bool { self.c().query_row("SELECT meta_id IS NOT NULL FROM items WHERE id=?1", params![id], |r| r.get::<_, bool>(0)).unwrap_or(false) }
    /// Movies and episodes that are being downloaded, or wait for it.
    pub fn titles_going(&self) -> std::collections::HashSet<i64> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT id FROM items WHERE meta_id IS NOT NULL AND status NOT IN ('done', 'remote')") else { return Default::default() };
        st.query_map([], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
    /// Marked by hand: the next time it starts at the beginning.
    pub fn from_start(&self, ids: &[i64]) { let c = self.c(); for id in ids { let _ = c.execute("UPDATE items SET position=0 WHERE id=?1", params![id]); } }

    pub fn items_for_title(&self, base: &str) -> Vec<Item> {
        let c = self.c();
        let Ok(mut st) = c.prepare(&format!("SELECT {ITEM_COLS} WHERE i.meta_id = ?1 OR substr(i.meta_id, 1, length(?1) + 1) = ?1 || ':'")) else { return vec![] };
        st.query_map(params![base], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    pub fn items_with_url_prefix(&self, prefix: &str) -> Vec<Item> {
        let c = self.c();
        let Ok(mut st) = c.prepare(&format!("SELECT {ITEM_COLS} WHERE i.url >= ?1 AND i.url < ?1 || char(1114111)")) else { return vec![] };
        st.query_map(params![prefix], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    /// Library items from torrents with one of these statuses.
    pub fn torrent_items(&self, status: &[&str]) -> Vec<Item> {
        let c = self.c();
        let l = status.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(",");
        let Ok(mut st) = c.prepare(&format!("SELECT {ITEM_COLS} WHERE i.url >= 'torrent:' AND i.url < 'torrent;' AND i.status IN ({l}) ORDER BY i.season, i.episode, i.id")) else { return vec![] };
        st.query_map([], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    pub fn items_with_meta(&self, meta_id: &str) -> Vec<Item> {
        let c = self.c();
        let Ok(mut st) = c.prepare(&format!("SELECT {ITEM_COLS} WHERE i.meta_id=?1")) else { return vec![] };
        st.query_map(params![meta_id], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    pub fn item_id_by_url(&self, url: &str) -> Option<i64> {
        self.c().query_row("SELECT id FROM items WHERE url=?1", params![url], |r| r.get(0)).ok()
    }

    pub fn item_by_url(&self, url: &str) -> Option<i64> {
        self.c().query_row("SELECT id FROM items WHERE url=?1", params![url], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn has_url(&self, url: &str) -> bool {
        self.c().query_row("SELECT 1 FROM items WHERE url=?1", params![url], |_| Ok(())).is_ok()
    }

    pub fn item(&self, id: i64) -> Option<Item> {
        self.c().query_row(&format!("SELECT {ITEM_COLS} WHERE i.id=?1"), params![id], row_item).ok()
    }

    pub fn items(&self, q: &ItemQuery) -> Result<Vec<Item>> {
        let mut sql = format!("SELECT {ITEM_COLS} WHERE 1=1");
        // A source page shows whatever is in it; otherwise videos and music are kept apart.
        if q.source.is_none() {
            // section: "" = videos (default), or music / book / manga / novel / audiobook
            let sec: String = q.section.clone().unwrap_or_default().chars().filter(|c| c.is_ascii_lowercase()).collect();
            // "*" = every section (storage page).
            if q.section.as_deref() != Some("*") { sql += &format!(" AND i.section='{sec}'"); }
        }
        let mut args: Vec<rusqlite::types::Value> = vec![];
        if let Some(t) = q.q.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            args.push(t.to_string().into());
            sql += &format!(" AND has(i.title||' '||IFNULL(s.title,'')||' '||IFNULL(i.uploader,'')||' '||IFNULL(i.artist,''), ?{})", args.len());
        }
        if let Some(s) = q.source {
            args.push(s.into());
            sql += &format!(" AND i.source_id=?{}", args.len());
        }
        match q.status.as_deref().unwrap_or("all") {
            "downloaded" => sql += " AND i.status='done'",
            "downloading" => sql += " AND i.status IN ('queued','downloading','paused')",
            "unwatched" => sql += " AND i.watched=0",
            "progress" => sql += " AND i.watched=0 AND i.position>5",
            "opened" => sql += " AND i.watched=0 AND i.last_played>0",
            "watched" => sql += " AND i.watched=1",
            "played" => sql += " AND i.last_played>0",
            "statuses" => sql += " AND i.status IN ('queued','downloading','paused')",
            _ => {}
        }
        sql += match q.sort.as_deref().unwrap_or("added") {
            "title" => " ORDER BY i.title COLLATE NOCASE",
            "played" => " ORDER BY i.last_played DESC",
            "idx" => " ORDER BY i.idx, i.id",
            // Episode order for series and courses; newest-first channels/feeds keep their feed order.
            "order" => " ORDER BY CASE WHEN s.kind='feed' THEN -i.added_at ELSE 0 END, COALESCE(i.season,0), i.idx, i.id",
            _ => " ORDER BY i.added_at DESC, i.idx ASC",
        };
        args.push(q.limit.unwrap_or(ALL).clamp(1, ALL).into());
        sql += &format!(" LIMIT ?{}", args.len());
        let c = self.c();
        let mut st = c.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(args), row_item)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn next_item(&self, id: i64) -> Option<Item> {
        let it = self.item(id)?;
        let list = self.items(&ItemQuery { source: it.source_id, sort: Some("order".into()), limit: Some(1_000_000), ..Default::default() }).ok()?;
        let pos = list.iter().position(|x| x.id == id)?;
        list.into_iter().nth(pos + 1)
    }

    pub fn set_status(&self, id: i64, status: &str, preset: Option<&str>, error: &str) {
        let c = self.c();
        let _ = c.execute("UPDATE items SET status=?2, error=?3 WHERE id=?1", params![id, status, error]);
        if let Some(p) = preset {
            let _ = c.execute("UPDATE items SET preset=?2 WHERE id=?1", params![id, p]);
        }
    }

    pub fn set_done(&self, id: i64, file: &str, subs: &Value, audio: bool) {
        let _ = self.c().execute(
            "UPDATE items SET status='done', file=?2, subs=?3, is_audio=CASE WHEN ?4 THEN 1 ELSE is_audio END, error='' WHERE id=?1",
            params![id, file, subs.to_string(), audio],
        );
    }

    pub fn clear_file(&self, id: i64) {
        let _ = self.c().execute("UPDATE items SET status='remote', file='', subs='[]' WHERE id=?1", params![id]);
    }

    pub fn set_progress(&self, id: i64, pos: f64, dur: Option<f64>) {
        let c = self.c();
        let _ = c.execute("UPDATE items SET position=?2, last_played=?3 WHERE id=?1", params![id, pos, now()]);
        if let Some(d) = dur.filter(|d| *d > 0.0) {
            // (At the end already, though it was said to be longer: then this is how long it is. Else it would go on at its end next time.)
            let _ = c.execute("UPDATE items SET duration=?2 WHERE id=?1 AND (duration IS NULL OR duration=0 OR (?3 > ?2-5 AND duration > ?2+5))", params![id, d, pos]);
        }
    }

    pub fn set_watched(&self, ids: &[i64], watched: bool) {
        let c = self.c();
        for id in ids {
            let _ = c.execute(
                "UPDATE items SET watched=?2, position=CASE WHEN ?2 THEN position ELSE 0 END WHERE id=?1",
                params![id, watched as i64],
            );
            // (the same chapter by another group)
            let _ = c.execute("UPDATE items SET watched=?2, new_at=CASE WHEN ?2 THEN 0 ELSE new_at END, position=CASE WHEN ?2 THEN position ELSE 0 END WHERE twin>0 AND twin=(SELECT twin FROM items WHERE id=?1)", params![id, watched as i64]);
        }
    }

    pub fn touch_played(&self, id: i64) {
        let _ = self.c().execute("UPDATE items SET last_played=?2 WHERE id=?1", params![id, now()]);
    }

    /// What was kept for things that aren't there any more: at the start, when nothing can be undone.
    pub fn tidy_orphans(&self) {
        let c = self.c();
        for k in ["marks", "direct", "song-was", "subs"] { let _ = c.execute("DELETE FROM settings WHERE key LIKE 'kv:'||?1||':%' AND CAST(SUBSTR(key, LENGTH(?1)+5) AS INTEGER) NOT IN (SELECT id FROM items)", params![k]); }
        let _ = c.execute("DELETE FROM playlist_items WHERE item_id NOT IN (SELECT id FROM items)", []);
        let _ = c.execute("DELETE FROM track_links WHERE source_id NOT IN (SELECT id FROM sources)", []);
    }
    pub fn has_item(&self, id: i64) -> bool { self.c().query_row("SELECT 1 FROM items WHERE id=?1", params![id], |_| Ok(())).is_ok() }
    pub fn delete_item(&self, id: i64) {
        let _ = self.c().execute("DELETE FROM items WHERE id=?1", params![id]);
    }

    /// Everything with a downloaded file (for the storage page).
    pub fn downloaded_items(&self) -> Vec<Item> {
        self.items(&ItemQuery { status: Some("downloaded".into()), section: Some("*".into()), limit: Some(1_000_000), ..Default::default() }).unwrap_or_default()
    }
    pub fn is_bookmarked(&self, id: i64) -> bool {
        self.c().query_row("SELECT bookmark FROM items WHERE id=?1", params![id], |r| r.get::<_, i64>(0)).map(|b| b == 1).unwrap_or(false)
    }

    /// Downloads that failed (shown in Downloads so they can be retried).
    pub fn failed_items(&self) -> Vec<Item> {
        let ids: Vec<i64> = {
            let c = self.c();
            let mut st = match c.prepare("SELECT id FROM items WHERE status='error' ORDER BY added_at DESC LIMIT 300") { Ok(s) => s, Err(_) => return vec![] };
            let v = st.query_map([], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default();
            v
        };
        ids.into_iter().filter_map(|i| self.item(i)).collect()
    }

    /// What was still being downloaded, or waiting for it, when Lumen stopped: of every kind (songs, chapters and books were
    /// forgotten here, and stayed "waiting" for ever), what was busy first and then in the order of their list.
    pub fn pending(&self) -> Vec<Item> {
        let mut l = self.items(&ItemQuery { section: Some("*".into()), status: Some("statuses".into()), limit: Some(100_000), ..Default::default() }).unwrap_or_default();
        l.sort_by_key(|i| (i.status != "downloading", i.source_id, i.season, i.idx, i.id));
        l
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct TorrentRow {
    pub hash: String,
    pub name: String,
    pub source_id: Option<i64>,
    pub folder: String,
    pub files: Vec<i64>,
    /// Those of them that are only watched: just the parts that were played are fetched (and kept).
    pub watch_only: Vec<i64>,
    pub added_at: i64,
    pub auto_paused: bool,
}

impl Db {
    pub fn add_torrent(&self, hash: &str, name: &str, source_id: i64, folder: &str, files: &[usize], watch_only: &[usize]) -> Result<()> {
        self.c().execute(
            "INSERT INTO torrents(hash,name,source_id,folder,files,added_at,watch_only) VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(hash) DO UPDATE SET files=excluded.files, folder=excluded.folder, watch_only=excluded.watch_only",
            params![hash, name, source_id, folder, serde_json::to_string(files)?, now(), serde_json::to_string(watch_only)?],
        )?;
        Ok(())
    }

    pub fn set_watch_only(&self, hash: &str, files: &[i64]) {
        let _ = self.c().execute("UPDATE torrents SET watch_only=?2 WHERE hash=?1", params![hash, serde_json::to_string(files).unwrap_or_default()]);
    }

    pub fn torrents(&self) -> Vec<TorrentRow> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT hash,name,source_id,folder,files,added_at,auto_paused,watch_only FROM torrents ORDER BY added_at DESC") else { return vec![] };
        st.query_map([], |r| {
            let (f, w): (String, String) = (r.get(4)?, r.get(7)?);
            Ok(TorrentRow {
                watch_only: serde_json::from_str(&w).unwrap_or_default(),
                hash: r.get(0)?, name: r.get(1)?, source_id: r.get(2)?, folder: r.get(3)?,
                files: serde_json::from_str(&f).unwrap_or_default(), added_at: r.get(5)?, auto_paused: r.get::<_, i64>(6)? != 0,
            })
        }).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    pub fn torrent_for_source(&self, source_id: i64) -> Option<TorrentRow> {
        self.torrents().into_iter().find(|t| t.source_id == Some(source_id))
    }

    pub fn set_auto_paused(&self, hash: &str, v: bool) {
        let _ = self.c().execute("UPDATE torrents SET auto_paused=?2 WHERE hash=?1", params![hash, v as i64]);
    }

    pub fn delete_torrent(&self, hash: &str) {
        let _ = self.c().execute("DELETE FROM torrents WHERE hash=?1", params![hash]);
    }
}

impl Db {
    pub fn device_add(&self, token_hash: &str, name: &str) {
        let _ = self.c().execute("INSERT INTO devices(token_hash,name,created,last_seen) VALUES(?1,?2,?3,?3)", params![token_hash, name, now()]);
    }
    pub fn device_hashes(&self) -> Vec<String> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT token_hash FROM devices") else { return vec![] };
        st.query_map([], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
    pub fn devices(&self) -> Value {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT id,name,created,last_seen FROM devices ORDER BY last_seen DESC") else { return Value::Array(vec![]) };
        let v: Vec<Value> = st.query_map([], |r| Ok(serde_json::json!({
            "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "created": r.get::<_, i64>(2)?, "last_seen": r.get::<_, i64>(3)?,
        }))).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default();
        Value::Array(v)
    }
    pub fn device_seen(&self, token_hash: &str) {
        let _ = self.c().execute("UPDATE devices SET last_seen=?2 WHERE token_hash=?1 AND last_seen < ?2 - 60", params![token_hash, now()]);
    }
    /// Removes a paired device and returns its token hash so the session can be revoked.
    pub fn device_remove(&self, id: i64) -> Option<String> {
        let c = self.c();
        let h: Option<String> = c.query_row("SELECT token_hash FROM devices WHERE id=?1", params![id], |r| r.get(0)).ok();
        let _ = c.execute("DELETE FROM devices WHERE id=?1", params![id]);
        h
    }
}

pub struct AddonRow {
    pub id: i64,
    pub url: String,
    pub base: String,
    pub manifest: Value,
}

impl Db {
    pub fn addon_add(&self, url: &str, base: &str, manifest: &Value) -> Result<()> {
        self.c().execute(
            "INSERT INTO addons(url,base,manifest,added_at) VALUES(?1,?2,?3,?4) ON CONFLICT(url) DO UPDATE SET manifest=excluded.manifest",
            params![url, base, manifest.to_string(), now()],
        )?;
        Ok(())
    }
    pub fn addons(&self) -> Vec<AddonRow> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT id,url,base,manifest FROM addons ORDER BY id") else { return vec![] };
        st.query_map([], |r| {
            let m: String = r.get(3)?;
            let mut manifest: Value = serde_json::from_str(&m).unwrap_or(Value::Null);
            // (a name is one line of words)
            if let Some(n) = manifest["name"].as_str() { let c: String = crate::links::one_line(n).chars().take(60).collect(); if c != n { manifest["name"] = serde_json::json!(c); } }
            Ok(AddonRow { id: r.get(0)?, url: r.get(1)?, base: r.get(2)?, manifest })
        }).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
    /// Which add-ons there are, to notice that one came or went.
    pub fn addon_ids(&self) -> String { self.c().query_row("SELECT COALESCE(group_concat(id||url),'') FROM (SELECT id,url FROM addons ORDER BY id)", [], |r| r.get(0)).unwrap_or_default() }
    pub fn addon_remove(&self, id: i64) {
        let _ = self.c().execute("DELETE FROM addons WHERE id=?1", params![id]);
    }
}

impl Db {
    pub fn follow_set(&self, meta_type: &str, meta_id: &str, name: &str, poster: &str, on: bool) {
        let c = self.c();
        if on {
            let _ = c.execute("INSERT OR IGNORE INTO follows(meta_id,meta_type,name,poster,added_at) VALUES(?1,?2,?3,?4,?5)", params![meta_id, meta_type, name, poster, now()]);
        } else {
            let _ = c.execute("DELETE FROM follows WHERE meta_id=?1", params![meta_id]);
        }
    }
    pub fn follows(&self) -> Vec<(String, String, String, String, i64, i64)> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT meta_type,meta_id,name,poster,added_at,last_check FROM follows ORDER BY name") else { return vec![] };
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
            .map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
    pub fn follow_again(&self, meta_id: &str, at: i64) { let _ = self.c().execute("UPDATE follows SET last_check=?2 WHERE meta_id=?1", params![meta_id, at]); }
    pub fn follow_checked(&self, meta_id: &str) {
        let _ = self.c().execute("UPDATE follows SET last_check=?2 WHERE meta_id=?1", params![meta_id, now()]);
    }
    /// Is this movie or episode on the phone, or on its way? (Only streamed isn't either: it can still be downloaded.)
    pub fn saved_meta(&self, meta_id: &str) -> bool {
        self.c().query_row("SELECT 1 FROM items WHERE meta_id=?1 AND status IN ('done','downloading','queued','paused')", params![meta_id], |_| Ok(())).is_ok()
    }
    /// A link from an add-on starts with a list of its own, until it's put under its show. What's left of those goes.
    pub fn no_empty_sources(&self) { let _ = self.c().execute("DELETE FROM sources WHERE url LIKE 'addon:%' AND NOT EXISTS (SELECT 1 FROM items WHERE source_id=sources.id)", []); }
    /// Is there already a usable item for this movie/episode?
    pub fn have_meta(&self, meta_id: &str) -> bool {
        self.c().query_row("SELECT 1 FROM items WHERE meta_id=?1 AND status != 'error'", params![meta_id], |_| Ok(())).is_ok()
    }
}

// ---------------- music ----------------

#[derive(Deserialize, Default, Clone)]
pub struct Track {
    #[serde(default)] pub url: String,
    #[serde(default)] pub title: String,
    #[serde(default)] pub artist: String,
    #[serde(default)] pub album: String,
    #[serde(default)] pub track: Option<i64>,
    #[serde(default)] pub duration: Option<f64>,
    #[serde(default)] pub thumb: String,
}

impl Db {
    pub fn upsert_music_source(&self, url: &str, title: &str, kind: &str, thumb: &str) -> Result<i64> {
        let id = self.upsert_source(url, title, kind, thumb)?;
        let _ = self.c().execute("UPDATE sources SET section='music' WHERE id=?1", params![id]);
        Ok(id)
    }

    /// Insert (or find) a song. Returns (id, is_new).
    pub fn insert_track(&self, source_id: i64, t: &Track, idx: i64) -> Result<(i64, bool)> {
        let e = Entry { url: t.url.clone(), title: t.title.clone(), uploader: t.artist.clone(), duration: t.duration,
                        thumb: t.thumb.clone(), idx, audio: true, ..Default::default() };
        let (id, new) = self.insert_item(source_id, &e)?;
        let _ = self.c().execute(
            "UPDATE items SET section='music', is_audio=1, artist=CASE WHEN ?2='' THEN artist ELSE ?2 END,
             album=CASE WHEN ?3='' THEN album ELSE ?3 END, track=COALESCE(?4, track) WHERE id=?1",
            params![id, t.artist, t.album, t.track],
        );
        Ok((id, new))
    }

    /// A song from another list was found on YouTube Music. (Its address is there once: a second song with the same one says which.)
    pub fn set_found(&self, id: i64, url: &str, v: &serde_json::Value, seconds: Option<f64>) {
        let s = |k: &str| v[k].as_str().unwrap_or("");
        let c = self.c();
        if c.execute("UPDATE items SET url=?2 WHERE id=?1", params![id, url]).is_err() { let _ = c.execute("UPDATE items SET url=?2 WHERE id=?1", params![id, format!("{url}&n={id}")]); }
        let _ = c.execute("UPDATE items SET thumb=CASE WHEN ?2='' THEN thumb ELSE ?2 END, album=CASE WHEN album='' THEN ?3 ELSE album END, artist=CASE WHEN artist='' THEN ?4 ELSE artist END, duration=COALESCE(?5, duration) WHERE id=?1",
            params![id, s("thumb"), s("album"), s("artist"), seconds]);
    }
    /// Another address for the same thing. False: something else has that one.
    pub fn set_url(&self, id: i64, url: &str) -> bool { self.c().execute("UPDATE items SET url=?2 WHERE id=?1", params![id, url]).is_ok() }
    /// What a song is called, when a list only had its number.
    pub fn set_named(&self, id: i64, title: &str, artist: &str, thumb: &str) {
        let _ = self.c().execute("UPDATE items SET title=?2, artist=?3, thumb=CASE WHEN thumb='' THEN ?4 ELSE thumb END WHERE id=?1", params![id, crate::links::one_line(title), crate::links::one_line(artist), thumb]);
    }

    pub fn set_local_done(&self, id: i64, file: &str) {
        let _ = self.c().execute("UPDATE items SET status='done', file=?2 WHERE id=?1", params![id, file]);
    }

    /// The Songs list: your library's songs, and those you played (or downloaded) from YouTube Music.
    pub fn music_items(&self, q: &str, limit: i64) -> Vec<Item> {
        let c = self.c();
        let Ok(mut st) = c.prepare(&format!(
            "SELECT {ITEM_COLS} WHERE (i.section='music' OR (i.url LIKE 'https://music.youtube.com/watch?v=%' AND (i.last_played>0 OR i.status='done'))) AND (?1='' OR has(i.title||' '||IFNULL(i.artist,'')||' '||IFNULL(i.album,''), ?1))
             ORDER BY i.added_at DESC, i.album, COALESCE(i.track, i.idx) LIMIT ?2")) else { return vec![] };
        let mut all: Vec<Item> = st.query_map(params![q.trim(), limit], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default();
        // A song you saved and also played from YouTube Music shows once: the library's, unless only the other has a file.
        let done = |i: &Item| i.status == "done";
        let lib: std::collections::HashMap<String, bool> = all.iter().filter(|i| i.section == "music").filter_map(|i| Some((crate::yt::video_id(&i.url)?, done(i)))).collect();
        all.retain(|i| i.section == "music" || match crate::yt::video_id(&i.url).and_then(|k| lib.get(&k)) { None => true, Some(lib_done) => done(i) && !lib_done });
        all
    }

    /// What changes while you look at a page: (status, position, length, watched, last played), for everything in a source.
    pub fn moving(&self, source: i64) -> std::collections::HashMap<i64, (String, f64, Option<f64>, bool, i64)> {
        let c = self.c();
        let r = c.prepare_cached("SELECT id, status, position, duration, watched, last_played FROM items WHERE source_id=?1")
            .and_then(|mut s| s.query_map(params![source], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? == 1, r.get(5)?)))).map(|m| m.filter_map(|x| x.ok()).collect()));
        r.unwrap_or_default()
    }
    /// The links of what has its file in this folder (small letters, with the last slash).
    pub fn files_in(&self, dir: &str) -> Vec<String> {
        let c = self.c();
        let r = c.prepare_cached("SELECT url FROM items WHERE file!='' AND lower(substr(file, 1, length(?1)))=?1").and_then(|mut s| s.query_map(params![dir], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect()));
        r.unwrap_or_default()
    }
    /// How many things are in a source.
    pub fn size_of(&self, source: i64) -> i64 { self.c().query_row("SELECT COUNT(*) FROM items WHERE source_id=?1", params![source], |r| r.get(0)).unwrap_or(0) }
    /// The titles of add-ons that things in a source belong to: (kind, id), each once.
    pub fn titles_in(&self, source: i64) -> Vec<(String, String)> {
        let c = self.c();
        let r = c.prepare("SELECT DISTINCT meta_type, meta_id FROM items WHERE source_id=?1 AND meta_type!='' AND meta_id!=''")
            .and_then(|mut s| s.query_map(params![source], |r| Ok((r.get(0)?, r.get(1)?))).map(|m| m.filter_map(|x| x.ok()).collect()));
        r.unwrap_or_default()
    }

    /// Albums & playlists in the music section, with counts.
    pub fn music_sources(&self) -> Vec<Value> {
        let c = self.c();
        let Ok(mut st) = c.prepare(
            "SELECT s.id, s.title, s.kind, s.thumb, s.url,
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id),
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.status='done'),
               (SELECT i.artist FROM items i WHERE i.source_id=s.id AND i.artist!='' GROUP BY i.artist ORDER BY COUNT(*) DESC LIMIT 1),
               (SELECT i.thumb FROM items i WHERE i.source_id=s.id AND i.thumb!='' LIMIT 1),
               s.added_at,
               (SELECT i.id FROM items i WHERE i.source_id=s.id ORDER BY COALESCE(i.track, i.idx) LIMIT 1)
             FROM sources s WHERE s.section='music' ORDER BY s.added_at DESC") else { return vec![] };
        st.query_map([], |r| {
            let t: String = r.get(3)?;
            let thumb = if t.is_empty() { r.get::<_, Option<String>>(8)?.unwrap_or_default() } else { t };
            Ok(serde_json::json!({
            "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?,
            "thumb": thumb,
            "url": r.get::<_, String>(4)?, "tracks": r.get::<_, i64>(5)?, "downloaded": r.get::<_, i64>(6)?,
            "artist": r.get::<_, Option<String>>(7)?.unwrap_or_default(), "added_at": r.get::<_, i64>(9)?,
            "first_id": r.get::<_, Option<i64>>(10)?,
        }))}).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    pub fn playlists(&self) -> Vec<Value> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT p.id, p.name, (SELECT COUNT(*) FROM playlist_items x WHERE x.playlist_id=p.id),
            (SELECT i.thumb FROM playlist_items x JOIN items i ON i.id=x.item_id WHERE x.playlist_id=p.id AND i.thumb!='' ORDER BY x.pos LIMIT 1),
            (SELECT x.item_id FROM playlist_items x WHERE x.playlist_id=p.id ORDER BY x.pos LIMIT 1),
            p.used FROM playlists p") else { return vec![] };
        let mut l: Vec<Value> = st.query_map([], |r| Ok(serde_json::json!({ "used": r.get::<_, i64>(5)?, "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "tracks": r.get::<_, i64>(2)?, "thumb": r.get::<_, Option<String>>(3)?.unwrap_or_default(), "first_id": r.get::<_, Option<i64>>(4)? })))
            .map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default();
        drop(st);
        drop(c);
        // Your liked songs, then the ones you used last; the rest by name ("Mix 2" before "Mix 10").
        let liked = self.liked_playlist();
        let key = |v: &Value| (v["id"].as_i64() != liked, std::cmp::Reverse(v["used"].as_i64().unwrap_or(0)));
        l.sort_by(|a, b| key(a).cmp(&key(b)).then_with(|| crate::reader::natural_cmp(a["name"].as_str().unwrap_or(""), b["name"].as_str().unwrap_or(""))));
        l
    }
    /// The first four different pictures in a playlist.
    pub fn playlist_covers(&self, id: i64) -> Vec<String> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT i.thumb FROM playlist_items x JOIN items i ON i.id=x.item_id WHERE x.playlist_id=?1 AND i.thumb!='' GROUP BY i.thumb ORDER BY MIN(x.pos) LIMIT 4") else { return vec![] };
        st.query_map(params![id], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
    pub fn playlist_create(&self, name: &str) -> Result<i64> {
        let c = self.c();
        c.execute("INSERT INTO playlists(name,created,used) VALUES(?1,?2,?2)", params![name.trim(), now()])?;
        Ok(c.last_insert_rowid())
    }
    /// Liked songs is a playlist like any other (so it's in backups and can be downloaded whole), known by its number.
    pub fn liked_playlist(&self) -> Option<i64> {
        let id: i64 = self.kv("liked_songs")?.parse().ok()?;
        self.c().query_row("SELECT id FROM playlists WHERE id=?1", params![id], |r| r.get(0)).optional().ok().flatten()
    }
    pub fn like(&self, item: i64, on: bool) -> Result<()> {
        match (self.liked_playlist(), on) {
            (Some(p), true) => { self.playlist_add(p, &[item]); }
            (Some(p), false) => self.playlist_remove(p, item),
            (None, true) => { let p = self.playlist_create("Liked songs")?; self.set_kv("liked_songs", &p.to_string()); self.playlist_add(p, &[item]); }
            (None, false) => {}
        }
        Ok(())
    }
    pub fn is_liked(&self, item: i64) -> bool {
        self.liked_playlist().is_some_and(|p| self.c().query_row("SELECT 1 FROM playlist_items WHERE playlist_id=?1 AND item_id=?2", params![p, item], |_| Ok(())).optional().ok().flatten().is_some())
    }
    pub fn playlist_rename(&self, id: i64, name: &str) {
        let _ = self.c().execute("UPDATE playlists SET name=?2 WHERE id=?1", params![id, name.trim()]);
    }
    pub fn playlist_delete(&self, id: i64) {
        let c = self.c();
        let _ = c.execute("DELETE FROM playlist_items WHERE playlist_id=?1", params![id]);
        let _ = c.execute("DELETE FROM playlists WHERE id=?1", params![id]);
    }
    pub fn playlist_add(&self, id: i64, items: &[i64]) -> usize {
        let c = self.c();
        let mut pos: i64 = c.query_row("SELECT COALESCE(MAX(pos),0) FROM playlist_items WHERE playlist_id=?1", params![id], |r| r.get(0)).unwrap_or(0);
        let mut n = 0;
        for it in items {
            pos += 1;
            n += c.execute("INSERT OR IGNORE INTO playlist_items(playlist_id,item_id,pos) VALUES(?1,?2,?3)", params![id, it, pos]).unwrap_or(0);
        }
        n
    }
    /// You did something with it: it stands in front.
    pub fn playlist_used(&self, id: i64) { let _ = self.c().execute("UPDATE playlists SET used=?2 WHERE id=?1", params![id, now()]); }
    /// Puts one of its songs in another place.
    pub fn playlist_move(&self, id: i64, item: i64, to: usize) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let mut l: Vec<i64> = tx.prepare("SELECT item_id FROM playlist_items WHERE playlist_id=?1 ORDER BY pos, item_id")?.query_map(params![id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let Some(from) = l.iter().position(|x| *x == item) else { return Ok(()) };
        l.remove(from);
        l.insert(to.min(l.len()), item);
        for (n, x) in l.iter().enumerate() { tx.execute("UPDATE playlist_items SET pos=?3 WHERE playlist_id=?1 AND item_id=?2", params![id, x, n as i64 + 1])?; }
        tx.commit()?;
        Ok(())
    }
    /// Another order for good: by "title", "artist" or "album", or the other way round ("turn").
    pub fn playlist_order(&self, id: i64, by: &str) -> Result<()> {
        let mut l = self.playlist_items(id);
        // ("The Low Tide" is under L, and what has no artist goes last)
        let key = |s: &str| { let b = crate::words::bare(s); b.strip_prefix("the ").map(String::from).unwrap_or(b) };
        let of = |i: &Item| { let a = key(if i.artist.is_empty() { &i.uploader } else { &i.artist }); (a.is_empty(), a, i.album.is_empty(), key(&i.album), i.track.unwrap_or(i64::MAX), key(&i.title)) };
        match by {
            "title" => l.sort_by_cached_key(|i| key(&i.title)),
            "artist" => l.sort_by_cached_key(of),
            "album" => l.sort_by_cached_key(|i| { let o = of(i); (o.2, o.3, o.4, o.5) }),
            "turn" => l.reverse(),
            _ => anyhow::bail!("Unknown order"),
        }
        let mut c = self.c();
        let tx = c.transaction()?;
        for (n, i) in l.iter().enumerate() { tx.execute("UPDATE playlist_items SET pos=?3 WHERE playlist_id=?1 AND item_id=?2", params![id, i.id, n as i64 + 1])?; }
        tx.commit()?;
        Ok(())
    }
    pub fn playlist_remove(&self, id: i64, item: i64) {
        let _ = self.c().execute("DELETE FROM playlist_items WHERE playlist_id=?1 AND item_id=?2", params![id, item]);
    }
    pub fn playlist_items(&self, id: i64) -> Vec<Item> {
        let c = self.c();
        let Ok(mut st) = c.prepare(&format!("SELECT {ITEM_COLS} JOIN playlist_items x ON x.item_id=i.id WHERE x.playlist_id=?1 ORDER BY x.pos")) else { return vec![] };
        st.query_map(params![id], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
}

// ---------------- reading (books, manga, novels, audiobooks) ----------------

#[derive(Serialize, Clone, Debug)]
pub struct Catalog {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub username: String,
    #[serde(skip_serializing)]
    pub password: String,
    pub builtin: bool,
}

impl Db {
    pub fn init_reading(&self) {
        let c = self.c();
        let _ = c.execute_batch(
            "CREATE TABLE IF NOT EXISTS catalogs(id INTEGER PRIMARY KEY, url TEXT UNIQUE NOT NULL, title TEXT NOT NULL DEFAULT '',
               username TEXT NOT NULL DEFAULT '', password TEXT NOT NULL DEFAULT '', builtin INTEGER NOT NULL DEFAULT 0);",
        );
        let _ = c.execute("ALTER TABLE sources ADD COLUMN author TEXT NOT NULL DEFAULT ''", []);
        let _ = c.execute("ALTER TABLE sources ADD COLUMN summary TEXT NOT NULL DEFAULT ''", []);
    }

    /// A shelf entry: a book series, manga, web novel or audiobook.
    pub fn upsert_section_source(&self, section: &str, url: &str, title: &str, kind: &str, thumb: &str, author: &str, summary: &str) -> Result<i64> {
        let id = self.upsert_source(url, title, kind, thumb)?;
        let c = self.c();
        c.execute("UPDATE sources SET section=?2 WHERE id=?1", params![id, section])?;
        if !author.is_empty() { c.execute("UPDATE sources SET author=?2 WHERE id=?1", params![id, author])?; }
        if !summary.is_empty() { c.execute("UPDATE sources SET summary=?2 WHERE id=?1", params![id, summary])?; }
        Ok(id)
    }

    pub fn source_section(&self, id: i64) -> String {
        self.c().query_row("SELECT section FROM sources WHERE id=?1", params![id], |r| r.get(0)).unwrap_or_default()
    }

    /// Insert a book / chapter. `preset` says how it downloads: file | gallery | webnovel | (yt-dlp preset).
    pub fn insert_reading(&self, source_id: i64, section: &str, e: &Entry, preset: &str) -> Result<(i64, bool)> {
        let (id, new) = self.insert_item(source_id, e)?;
        self.c().execute("UPDATE items SET section=?2, preset=CASE WHEN preset='' THEN ?3 ELSE preset END WHERE id=?1", params![id, section, preset])?;
        Ok((id, new))
    }

    /// Names that were saved before `one_line` was there. Once.
    pub fn tidy_names(&self) {
        if self.kv("names_tidied").is_some() { return; }
        for t in ["items", "sources"] {
            let odd: Vec<(i64, String)> = {
                let c = self.c();
                let Ok(mut st) = c.prepare(&format!("SELECT id, title FROM {t} WHERE title LIKE '%'||char(10)||'%' OR title LIKE '%'||char(9)||'%' OR title LIKE ' %' OR title LIKE '% ' OR title LIKE '%&%;%'")) else { continue };
                st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
            };
            for (id, n) in odd { let _ = self.c().execute(&format!("UPDATE {t} SET title=?2 WHERE id=?1"), params![id, crate::links::one_line(&n)]); }
        }
        self.set_kv("names_tidied", "1");
    }

    pub fn rename_item(&self, id: i64, title: &str) {
        let _ = self.c().execute("UPDATE items SET title=?2 WHERE id=?1", params![id, crate::links::one_line(title)]);
    }
    pub fn set_thumb(&self, id: i64, thumb: &str) {
        let _ = self.c().execute("UPDATE items SET thumb=?2 WHERE id=?1", params![id, thumb]);
    }
    pub fn set_idx(&self, id: i64, idx: i64) {
        let _ = self.c().execute("UPDATE items SET idx=?2 WHERE id=?1", params![id, idx]);
    }

    pub fn set_item_meta(&self, id: i64, artist: &str, album: &str) {
        let _ = self.c().execute("UPDATE items SET artist=?2, album=?3 WHERE id=?1", params![id, crate::links::one_line(artist), crate::links::one_line(album)]);
    }

    /// Shelves of one section, with counts and reading progress.
    pub fn shelves(&self, section: &str) -> Vec<Value> {
        let c = self.c();
        let Ok(mut st) = c.prepare(
            "SELECT s.id, s.title, s.kind, s.thumb, s.url, s.author, s.follow, s.added_at,
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id),
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.status='done'),
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.watched=1),
               (SELECT MAX(i.last_played) FROM items i WHERE i.source_id=s.id),
               (SELECT i.id FROM items i WHERE i.source_id=s.id ORDER BY i.idx LIMIT 1),
               s.summary
             FROM sources s WHERE s.section=?1 AND (s.section!='manga' OR s.in_library=1) ORDER BY COALESCE((SELECT MAX(i.last_played) FROM items i WHERE i.source_id=s.id), 0) DESC, s.added_at DESC") else { return vec![] };
        st.query_map(params![section], |r| Ok(serde_json::json!({
            "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?, "thumb": r.get::<_, String>(3)?,
            "url": r.get::<_, String>(4)?, "author": r.get::<_, String>(5)?, "follow": r.get::<_, i64>(6)? == 1, "added_at": r.get::<_, i64>(7)?,
            "total": r.get::<_, i64>(8)?, "downloaded": r.get::<_, i64>(9)?, "read": r.get::<_, i64>(10)?,
            "last_read": r.get::<_, Option<i64>>(11)?.unwrap_or(0), "first_id": r.get::<_, Option<i64>>(12)?, "summary": r.get::<_, String>(13)?,
        }))).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    pub fn reading_follows(&self) -> Vec<Source> {
        self.sources_q("s.section IN ('book','manga','novel','audiobook') AND s.follow=1").unwrap_or_default()
    }

    pub fn catalogs(&self) -> Vec<Catalog> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT id,url,title,username,password,builtin FROM catalogs ORDER BY builtin DESC, title COLLATE NOCASE") else { return vec![] };
        st.query_map([], |r| Ok(Catalog { id: r.get(0)?, url: r.get(1)?, title: r.get(2)?, username: r.get(3)?, password: r.get(4)?, builtin: r.get::<_, i64>(5)? == 1 }))
            .map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
    pub fn catalog_add(&self, url: &str, title: &str, user: &str, pass: &str, builtin: bool) -> Result<i64> {
        let c = self.c();
        c.execute("INSERT INTO catalogs(url,title,username,password,builtin) VALUES(?1,?2,?3,?4,?5)
                   ON CONFLICT(url) DO UPDATE SET title=excluded.title, username=excluded.username, password=excluded.password",
                  params![url, title, user, pass, builtin as i64])?;
        Ok(c.query_row("SELECT id FROM catalogs WHERE url=?1", params![url], |r| r.get(0))?)
    }
    pub fn catalog_remove(&self, id: i64) {
        let _ = self.c().execute("DELETE FROM catalogs WHERE id=?1", params![id]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_odd_setting_leaves_the_others() {
        let s = Settings::read(r#"{"concurrency":7,"check_hours":"often","sub_langs":"nl","something_newer":[1]}"#);
        assert_eq!((s.concurrency, s.check_hours, s.sub_langs.as_str()), (7, Settings::default().check_hours, "nl"));
        assert_eq!(Settings::read("not json").concurrency, Settings::default().concurrency);
    }
    #[test]
    fn signs_in_a_search_are_signs() {
        let p = std::env::temp_dir().join(format!("lumen-signs-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let d = Db::open(&p).unwrap();
        let s = d.upsert_source("https://a", "A", "feed", "").unwrap();
        for t in ["100% pure", "Plain", "snake_case", r"back\slash"] { d.insert_item(s, &Entry { url: t.into(), title: t.into(), ..Default::default() }).unwrap(); }
        let look = |q: &str| d.items(&ItemQuery { q: Some(q.into()), ..Default::default() }).unwrap().into_iter().map(|i| i.title).collect::<Vec<_>>();
        assert_eq!(look("%"), ["100% pure"]);
        assert_eq!(look("_"), ["snake_case"]);
        assert_eq!(look(r"back\s"), [r"back\slash"]);
        assert_eq!(look("case snake"), ["snake_case"], "in any order");
        assert_eq!(look("plain"), ["Plain"]);
        let _ = std::fs::remove_file(&p);
    }
    #[test]
    fn songs_in_a_playlist_can_be_moved() {
        let p = std::env::temp_dir().join(format!("lumen-move-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let d = Db::open(&p).unwrap();
        let s = d.upsert_source("https://a", "A", "feed", "").unwrap();
        let l: Vec<i64> = (0..5).map(|i| d.insert_item(s, &Entry { url: format!("u{i}"), title: format!("{i}"), ..Default::default() }).unwrap().0).collect();
        let a = d.playlist_create("Mix 2").unwrap();
        let b = d.playlist_create("Mix 10").unwrap();
        d.playlist_add(a, &l);
        let now = || d.playlist_items(a).iter().map(|i| i.title.clone()).collect::<String>();
        d.playlist_move(a, l[0], 3).unwrap();
        assert_eq!(now(), "12304");
        d.playlist_move(a, l[4], 0).unwrap();
        assert_eq!(now(), "41230");
        d.playlist_move(a, l[1], 99).unwrap(); // past the end: last
        assert_eq!(now(), "42301");
        d.playlist_remove(a, l[2]);
        d.playlist_add(a, &[l[2]]);
        assert_eq!(now(), "43012");
        // The one you used last is in front, then by name.
        d.c().execute("UPDATE playlists SET used=5", []).unwrap();
        assert_eq!(d.playlists().iter().map(|p| p["id"].as_i64().unwrap()).collect::<Vec<_>>(), [a, b]);
        d.playlist_used(b);
        assert_eq!(d.playlists()[0]["id"], b);
        let _ = std::fs::remove_file(&p);
    }
    #[test]
    fn a_number_is_never_used_twice() {
        let p = std::env::temp_dir().join(format!("lumen-top-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let d = Db::open(&p).unwrap();
        let s = d.upsert_source("https://a", "A", "feed", "").unwrap();
        let add = |s: i64, u: &str| d.insert_item(s, &Entry { url: u.into(), title: u.into(), ..Default::default() }).unwrap();
        let (a, b) = (add(s, "1").0, add(s, "2").0);
        d.set_kv(&format!("marks:{b}"), "mine");
        d.delete_item(b);
        let c = add(s, "3");
        assert!(a < b && c.0 > b && c.1, "{a} {b} {c:?}");
        assert_eq!(add(s, "3"), (c.0, false));
        d.delete_source(s).unwrap();
        let t = d.upsert_source("https://b", "B", "feed", "").unwrap();
        assert!(t > s && add(t, "4").0 > c.0);
        assert_eq!(d.upsert_source("https://b", "B", "feed", "").unwrap(), t);
        d.tidy_orphans();
        assert!(d.kv(&format!("marks:{b}")).is_none());
        let _ = std::fs::remove_file(&p);
    }
}

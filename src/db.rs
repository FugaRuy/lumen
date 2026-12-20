//! Library storage (SQLite): sources (channels, playlists, feeds, series), items and settings.
use anyhow::Result;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{path::Path, sync::Mutex, time::{SystemTime, UNIX_EPOCH}};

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
    pub sb_categories: String,
    pub embed_meta: bool,
    pub concurrency: u32,
    pub rate_limit: String,
    pub cache_on_play: bool,
    pub check_hours: u32,
    pub autoplay_next: bool,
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
    /// Prefer releases with original + English audio ("dual audio").
    pub prefer_dual: bool,
    /// Largest size one-click downloads may pick, in GB (0 = no limit).
    pub max_size_gb: f64,
    /// Streaming speed profile, like Stremio's: balanced | fast | ultra
    pub stream_profile: String,
    /// Set when you remove Cinemeta yourself, so Lumen doesn't add it back.
    pub cinemeta_removed: bool,
    pub opensubs_removed: bool,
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
            sb_categories: "sponsor,selfpromo,interaction".into(),
            embed_meta: true,
            concurrency: 2,
            rate_limit: String::new(),
            cache_on_play: true,
            check_hours: 6,
            autoplay_next: true,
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
            prefer_dual: true,
            max_size_gb: 0.0,
            stream_profile: "fast".into(),
        }
    }
}

impl Settings {
    pub fn preset(&self, id: &str) -> Preset {
        self.presets.iter().find(|p| p.id == id)
            .or_else(|| self.presets.iter().find(|p| p.id == self.default_preset))
            .or(self.presets.first())
            .cloned()
            .unwrap_or_else(|| Settings::default().presets[0].clone())
    }
}

#[derive(Serialize, Clone, Debug)]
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

const ITEM_COLS: &str = "i.id,i.source_id,COALESCE(s.title,''),i.url,i.title,i.uploader,i.duration,i.thumb,i.season,i.episode,i.idx,i.status,i.file,i.subs,i.is_audio,i.position,i.watched,i.last_played,i.added_at,i.preset,i.error,i.meta_type,i.meta_id FROM items i LEFT JOIN sources s ON s.id=i.source_id";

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
    })
}

#[derive(Deserialize, Default)]
pub struct ItemQuery {
    pub q: Option<String>,
    pub source: Option<i64>,
    pub status: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
}

pub struct Db(Mutex<Connection>);

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let c = Connection::open(path)?;
        c.execute_batch(SCHEMA)?;
        // Upgrades for libraries created by older versions (errors mean "already there").
        for sql in [
            "ALTER TABLE items ADD COLUMN meta_type TEXT",
            "ALTER TABLE items ADD COLUMN meta_id TEXT",
        ] {
            let _ = c.execute(sql, []);
        }
        let _ = c.execute("CREATE INDEX IF NOT EXISTS items_meta ON items(meta_id)", []);
        Ok(Db(Mutex::new(c)))
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn settings(&self) -> Settings {
        let v: Option<String> = self.c()
            .query_row("SELECT value FROM settings WHERE key='settings'", [], |r| r.get(0))
            .optional().ok().flatten();
        v.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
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
        let c = self.c();
        c.execute(
            "INSERT OR IGNORE INTO sources(url,title,kind,added_at,thumb) VALUES(?1,?2,?3,?4,?5)",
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
                c.execute("UPDATE sources SET title=?2 WHERE id=?1", params![id, t.trim()])?;
            }
        }
        Ok(())
    }

    pub fn touch_source(&self, id: i64) {
        let _ = self.c().execute("UPDATE sources SET last_checked=?2 WHERE id=?1", params![id, now()]);
    }

    pub fn sources(&self) -> Result<Vec<Source>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT s.id,s.url,s.title,s.kind,s.follow,s.auto_max,s.preset,s.last_checked,s.thumb,
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id),
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.status='done'),
               (SELECT COUNT(*) FROM items i WHERE i.source_id=s.id AND i.watched=1)
             FROM sources s ORDER BY s.title COLLATE NOCASE")?;
        let rows = st.query_map([], |r| Ok(Source {
            id: r.get(0)?, url: r.get(1)?, title: r.get(2)?, kind: r.get(3)?,
            follow: r.get::<_, i64>(4)? != 0, auto_max: r.get(5)?, preset: r.get(6)?,
            last_checked: r.get(7)?, thumb: r.get(8)?, total: r.get(9)?, downloaded: r.get(10)?, watched: r.get(11)?,
        }))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn source(&self, id: i64) -> Option<Source> {
        self.sources().ok()?.into_iter().find(|s| s.id == id)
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
            "INSERT OR IGNORE INTO items(source_id,url,title,uploader,duration,thumb,season,episode,idx,is_audio,added_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![source_id, e.url, e.title, e.uploader, e.duration, e.thumb, e.season, e.episode, e.idx, e.audio as i64, now()],
        )?;
        let id = c.query_row("SELECT id FROM items WHERE url=?1", params![e.url], |r| r.get(0))?;
        Ok((id, n > 0))
    }

    pub fn set_meta(&self, id: i64, meta_type: &str, meta_id: &str) {
        let _ = self.c().execute("UPDATE items SET meta_type=?2, meta_id=?3 WHERE id=?1", params![id, meta_type, meta_id]);
    }

    pub fn items_with_meta(&self, meta_id: &str) -> Vec<Item> {
        let c = self.c();
        let Ok(mut st) = c.prepare(&format!("SELECT {ITEM_COLS} WHERE i.meta_id=?1")) else { return vec![] };
        st.query_map(params![meta_id], row_item).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }

    pub fn item_id_by_url(&self, url: &str) -> Option<i64> {
        self.c().query_row("SELECT id FROM items WHERE url=?1", params![url], |r| r.get(0)).ok()
    }

    pub fn has_url(&self, url: &str) -> bool {
        self.c().query_row("SELECT 1 FROM items WHERE url=?1", params![url], |_| Ok(())).is_ok()
    }

    pub fn item(&self, id: i64) -> Option<Item> {
        self.c().query_row(&format!("SELECT {ITEM_COLS} WHERE i.id=?1"), params![id], row_item).ok()
    }

    pub fn items(&self, q: &ItemQuery) -> Result<Vec<Item>> {
        let mut sql = format!("SELECT {ITEM_COLS} WHERE 1=1");
        let mut args: Vec<rusqlite::types::Value> = vec![];
        if let Some(t) = q.q.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            args.push(format!("%{t}%").into());
            sql += &format!(" AND (i.title LIKE ?{0} OR s.title LIKE ?{0} OR i.uploader LIKE ?{0})", args.len());
        }
        if let Some(s) = q.source {
            args.push(s.into());
            sql += &format!(" AND i.source_id=?{}", args.len());
        }
        match q.status.as_deref().unwrap_or("all") {
            "downloaded" => sql += " AND i.status='done'",
            "downloading" => sql += " AND i.status IN ('queued','downloading')",
            "unwatched" => sql += " AND i.watched=0",
            "progress" => sql += " AND i.watched=0 AND i.position>5",
            "watched" => sql += " AND i.watched=1",
            "statuses" => sql += " AND i.status IN ('queued','downloading')",
            _ => {}
        }
        sql += match q.sort.as_deref().unwrap_or("added") {
            "title" => " ORDER BY i.title COLLATE NOCASE",
            "played" => " ORDER BY i.last_played DESC",
            // Episode order for series and courses; newest-first channels/feeds keep their feed order.
            "order" => " ORDER BY CASE WHEN s.kind='feed' THEN -i.added_at ELSE 0 END, COALESCE(i.season,0), i.idx, i.id",
            _ => " ORDER BY i.added_at DESC, i.idx ASC",
        };
        args.push(q.limit.unwrap_or(500).clamp(1, 1_000_000).into());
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
            let _ = c.execute("UPDATE items SET duration=?2 WHERE id=?1 AND (duration IS NULL OR duration=0)", params![id, d]);
        }
    }

    pub fn set_watched(&self, ids: &[i64], watched: bool) {
        let c = self.c();
        for id in ids {
            let _ = c.execute(
                "UPDATE items SET watched=?2, position=CASE WHEN ?2 THEN position ELSE 0 END WHERE id=?1",
                params![id, watched as i64],
            );
        }
    }

    pub fn touch_played(&self, id: i64) {
        let _ = self.c().execute("UPDATE items SET last_played=?2 WHERE id=?1", params![id, now()]);
    }

    pub fn delete_item(&self, id: i64) {
        let _ = self.c().execute("DELETE FROM items WHERE id=?1", params![id]);
    }

    pub fn pending(&self) -> Vec<Item> {
        self.items(&ItemQuery { status: Some("statuses".into()), limit: Some(100_000), ..Default::default() }).unwrap_or_default()
    }

    pub fn storage_bytes(&self) -> u64 {
        let c = self.c();
        let mut st = match c.prepare("SELECT file FROM items WHERE status='done'") { Ok(s) => s, Err(_) => return 0 };
        let files: Vec<String> = st.query_map([], |r| r.get(0)).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default();
        files.iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum()
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct TorrentRow {
    pub hash: String,
    pub name: String,
    pub source_id: Option<i64>,
    pub folder: String,
    pub files: Vec<i64>,
    pub added_at: i64,
    pub auto_paused: bool,
}

impl Db {
    pub fn add_torrent(&self, hash: &str, name: &str, source_id: i64, folder: &str, files: &[usize]) -> Result<()> {
        self.c().execute(
            "INSERT INTO torrents(hash,name,source_id,folder,files,added_at) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(hash) DO UPDATE SET files=excluded.files, folder=excluded.folder",
            params![hash, name, source_id, folder, serde_json::to_string(files)?, now()],
        )?;
        Ok(())
    }

    pub fn torrents(&self) -> Vec<TorrentRow> {
        let c = self.c();
        let Ok(mut st) = c.prepare("SELECT hash,name,source_id,folder,files,added_at,auto_paused FROM torrents ORDER BY added_at DESC") else { return vec![] };
        st.query_map([], |r| {
            let f: String = r.get(4)?;
            Ok(TorrentRow {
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
            Ok(AddonRow { id: r.get(0)?, url: r.get(1)?, base: r.get(2)?, manifest: serde_json::from_str(&m).unwrap_or(Value::Null) })
        }).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default()
    }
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
    pub fn follow_checked(&self, meta_id: &str) {
        let _ = self.c().execute("UPDATE follows SET last_check=?2 WHERE meta_id=?1", params![meta_id, now()]);
    }
    /// Is there already a usable item for this movie/episode?
    pub fn have_meta(&self, meta_id: &str) -> bool {
        self.c().query_row("SELECT 1 FROM items WHERE meta_id=?1 AND status != 'error'", params![meta_id], |_| Ok(())).is_ok()
    }
}

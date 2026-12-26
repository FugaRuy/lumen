//! Pictures from the web (posters, thumbnails, album covers), kept on the phone: they're there at once the next time, cost
//! no data twice, and what you downloaded still has its picture without internet.
use crate::again::Again;
use crate::App;
use anyhow::{bail, Result};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

/// Together. The ones that weren't looked at for the longest time go first; those of what's downloaded stay.
const MOST: u64 = 250 << 20;
const ONE: usize = 16 << 20;
/// After this a picture is asked for again (a channel gets another one now and then). Without an answer the old one stays.
const FRESH: Duration = Duration::from_secs(21 * 86_400);

pub fn dir(app: &App) -> PathBuf { app.data.join("pics") }
fn name(url: &str) -> String { crate::auth::hex(&Sha256::digest(url.as_bytes()))[..32].to_string() }
fn file(app: &App, url: &str) -> PathBuf { let n = name(url); dir(app).join(&n[..2]).join(n) }
fn age(f: &std::path::Path) -> Option<Duration> { f.metadata().ok()?.modified().ok().map(|t| t.elapsed().unwrap_or_default()) }
fn picture(b: &[u8]) -> bool {
    b.starts_with(&[0xff, 0xd8, 0xff]) || b.starts_with(b"\x89PNG") || b.starts_with(b"GIF8") || b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") || b.get(4..8) == Some(b"ftyp")
}

pub async fn get(app: &App, url: &str) -> Result<Vec<u8>> {
    // (the same picture for two places on the screen: fetched once)
    static ONCE: [tokio::sync::Mutex<()>; 32] = [const { tokio::sync::Mutex::const_new(()) }; 32];
    let f = file(app, url);
    let old = |f: &PathBuf| { let f = f.clone(); async move { tokio::fs::read(&f).await.ok().filter(|b| !b.is_empty()) } };
    let is_fresh = |f: &PathBuf| age(f).is_some_and(|a| a < FRESH);
    if is_fresh(&f) { if let Some(b) = old(&f).await { return Ok(b); } }
    if crate::jobs::NO_NET.load(Relaxed) { return old(&f).await.ok_or_else(|| anyhow::anyhow!("no internet")); }
    let _one = ONCE[usize::from_str_radix(&name(url)[..2], 16).unwrap_or(0) % 32].lock().await;
    if is_fresh(&f) { if let Some(b) = old(&f).await { return Ok(b); } }
    match fetch(app, url).await {
        Ok(b) => {
            if picture(&b) {
                let (f, b, a) = (f.clone(), b.clone(), app.clone());
                tokio::task::spawn_blocking(move || {
                    let part = f.with_extension("part");
                    let _ = std::fs::create_dir_all(f.parent().unwrap());
                    if std::fs::write(&part, b).is_ok() { let _ = std::fs::rename(&part, &f); }
                    static NEW: AtomicUsize = AtomicUsize::new(0);
                    if NEW.fetch_add(1, Relaxed) % 300 == 299 { tidy(&a, MOST); }
                });
            }
            Ok(b)
        }
        Err(e) => old(&f).await.ok_or(e),
    }
}
async fn fetch(app: &App, url: &str) -> Result<Vec<u8>> {
    let r = app.http.get(url).timeout(Duration::from_secs(20)).again().await?.error_for_status()?;
    if r.content_length().is_some_and(|n| n > ONE as u64) { bail!("picture too big"); }
    let b = r.bytes().await?;
    if b.len() > ONE { bail!("picture too big"); }
    Ok(b.to_vec())
}

/// Pictures of what's on the phone.
fn needed(app: &App) -> Vec<String> {
    let c = app.db.conn();
    let l = c.prepare("SELECT thumb FROM items WHERE status='done' AND thumb LIKE 'http%' UNION SELECT s.thumb FROM sources s WHERE s.thumb LIKE 'http%' AND EXISTS (SELECT 1 FROM items i WHERE i.source_id=s.id AND i.status='done')")
        .and_then(|mut q| q.query_map([], |r| r.get(0)).map(|m| m.flatten().collect())).unwrap_or_default();
    l
}
/// Down to `most` bytes.
pub fn tidy(app: &App, most: u64) {
    let keep: HashSet<String> = needed(app).iter().map(|u| name(u)).collect();
    let mut all: Vec<(SystemTime, u64, PathBuf)> = vec![];
    for d in std::fs::read_dir(dir(app)).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            let Ok(m) = f.metadata() else { continue };
            all.push((m.accessed().ok().max(m.modified().ok()).unwrap_or(SystemTime::UNIX_EPOCH), m.len(), f.path()));
        }
    }
    let mut sum: u64 = all.iter().map(|x| x.1).sum();
    if sum <= most { return; }
    all.sort();
    for (_, n, f) in all {
        if sum <= most / 5 * 4 { break; }
        if f.file_name().is_some_and(|n| keep.contains(&*n.to_string_lossy())) { continue; }
        if std::fs::remove_file(&f).is_ok() { sum -= n; }
    }
}
/// A while after the start: room for new ones, and the pictures of what's downloaded that weren't seen yet.
pub async fn care(app: App) {
    tokio::time::sleep(Duration::from_secs(45)).await;
    let a = app.clone();
    let l = tokio::task::spawn_blocking(move || { tidy(&a, MOST); needed(&a).into_iter().filter(|u| !file(&a, u).exists()).take(200).collect::<Vec<_>>() }).await.unwrap_or_default();
    for u in l { let _ = get(&app, &u).await; }
}
/// Moved to the private space: its pictures aren't here any more either.
pub fn drop(app: &App, url: &str) { let _ = std::fs::remove_file(file(app, url)); }

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[tokio::test]
    async fn kept_and_tidied() {
        static UP: AtomicBool = AtomicBool::new(true);
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            let r = axum::Router::new().fallback(|u: axum::http::Uri| async move {
                ASKED.fetch_add(1, Relaxed);
                if !UP.load(Relaxed) { return Err(axum::http::StatusCode::BAD_GATEWAY); }
                Ok(if u.path().starts_with("/html") { b"<html>".to_vec() } else { [b"\x89PNG".to_vec(), vec![1; 1000]].concat() })
            });
            axum::serve(l, r).await.unwrap();
        });
        let base = std::env::temp_dir().join(format!("lumen-pics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let app = crate::boot(base.clone(), 0).await.unwrap().0;
        let (a, b) = (format!("{at}/a"), format!("{at}/b"));
        for _ in 0..3 { assert_eq!(get(&app, &a).await.unwrap().len(), 1004); tokio::time::sleep(Duration::from_millis(60)).await; }
        assert_eq!(ASKED.load(Relaxed), 1, "kept after the first time");
        // Something else than a picture isn't kept.
        for _ in 0..2 { get(&app, &format!("{at}/html")).await.unwrap(); }
        assert_eq!(ASKED.load(Relaxed), 3);
        // Too old, and the site is down: better the old one than none.
        let f = std::fs::File::options().write(true).open(file(&app, &a)).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(60 * 86_400)).unwrap();
        UP.store(false, Relaxed);
        assert_eq!(get(&app, &a).await.unwrap().len(), 1004);
        assert!(get(&app, &b).await.is_err());
        UP.store(true, Relaxed);
        // Too many: the ones of what's downloaded stay.
        let s = app.db.upsert_source("https://x.org/1", "One", "show", &b).unwrap();
        let i = app.db.insert_item(s, &crate::db::Entry { url: "https://x.org/1/1".into(), title: "1".into(), ..Default::default() }).unwrap().0;
        app.db.set_done(i, "/nowhere", &serde_json::json!([]), false);
        for u in [&b, &format!("{at}/c"), &format!("{at}/d")] { get(&app, u).await.unwrap(); tokio::time::sleep(Duration::from_millis(60)).await; }
        tidy(&app, 1500);
        assert!(file(&app, &b).exists() && [&a, &format!("{at}/c"), &format!("{at}/d")].iter().all(|u| !file(&app, u).exists()));
        drop(&app, &b);
        assert!(!file(&app, &b).exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}

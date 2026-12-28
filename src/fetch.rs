//! Downloads by Lumen itself: YouTube videos, songs, and links that are simply a file. It starts in about a second, because
//! it uses the same links as the player. yt-dlp needs 15 to 20 seconds on a phone before anything comes in (starting
//! Python, then asking YouTube everything again): it only does what this can't (`run` gives None, or fails).
//!
//! The file comes in pieces over several lines at the same time; for a link that is a file more are added while that makes it
//! faster (lines.rs). What's there stays when you pause, when the connection goes or when Lumen
//! closes. ffmpeg then puts picture, sound, chapters and tags together without encoding (a song becomes an MP3 if you want).
use crate::{db::{Item, Preset, Settings}, jobs::Job, media, tools::{cmd, safe_name}, yt, App};
use anyhow::{anyhow, bail, Result};
use futures::StreamExt;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::VecDeque;
use crate::lines::{self, Grow, Line};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicU64, AtomicU8, Ordering::Relaxed}, Arc};
use std::time::{Duration, Instant};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

const PIECE: u64 = 4 << 20;
/// How many lines it starts with. (YouTube: always; it gives a piece as fast as it can.)
const AT_ONCE: usize = 4;
/// How many pieces a line takes in one go, at most: asking again for every 4 MB takes time as well.
const IN_ONE_GO: usize = 16;

/// What the quality you chose means.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wish { Video(u64), Sound(&'static str) }

fn wish(p: &Preset) -> Option<Wish> {
    if let Some(m) = crate::db::music_preset(&p.id) {
        if m.args != p.args { return None; }
        return Some(Wish::Sound(match p.id.as_str() { "music-mp3" => "mp3", "music-m4a" => "m4a", "music-opus" => "opus", "music-flac" => "flac", _ => return None }));
    }
    // (someone who wrote their own instructions for yt-dlp gets yt-dlp)
    let ours = Settings::default().presets.into_iter().find(|x| x.id == p.id)?;
    if ours.args.split_whitespace().ne(p.args.split_whitespace()) { return None; }
    Some(match p.id.as_str() { "best" => Wish::Video(1080), "720" => Wish::Video(720), "480" => Wish::Video(480), "max" => Wish::Video(9999), "audio" => Wish::Sound("m4a"), _ => return None })
}

// ------------------------------------------------------------------ getting a file in pieces

/// Where a file comes from. YouTube's links can stop working halfway (another network): then a new one to the same file is
/// asked for, once for all the pieces that wait for it.
struct Src { app: App, link: Mutex<(String, String)>, of: Option<(String, bool, bool)>, headers: Vec<(String, String)>, moved: Mutex<Option<(String, Vec<(String, String)>)>>, gate: tokio::sync::Mutex<()>, renewed: AtomicU8 }

/// Why a line gets nothing.
enum No { Refused(u16), Broke(String), Final(String) }

impl Src {
    fn new(app: &App, url: &str, ua: &str, of: Option<(String, bool, bool)>, headers: Vec<(String, String)>) -> Arc<Src> {
        Arc::new(Src { app: app.clone(), link: Mutex::new((url.into(), ua.into())), of, headers, moved: Mutex::new(None), gate: Default::default(), renewed: AtomicU8::new(0) })
    }
    fn ask(&self, url: &str, ua: &str) -> reqwest::RequestBuilder {
        let mut r = crate::again::AsItIs::as_it_is(self.app.http.get(url).timeout(Duration::from_secs(6 * 3600)));
        if !ua.is_empty() { r = r.header("User-Agent", ua); }
        for (k, v) in &self.headers { r = r.header(k, v); }
        r
    }
    fn host(&self) -> String { let u = self.moved.lock().as_ref().map(|m| m.0.clone()).unwrap_or_else(|| self.link.lock().0.clone()); reqwest::Url::parse(&u).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default() }
    /// Asks once, where the link leads to (that's remembered: not every piece goes past the first server again).
    async fn once(&self, from: u64, to: u64) -> std::result::Result<reqwest::Response, No> {
        loop {
            let moved = self.moved.lock().clone();
            let (url, headers) = moved.clone().unwrap_or_else(|| (self.link.lock().0.clone(), self.headers.clone()));
            let mut r = crate::again::AsItIs::as_it_is(self.app.http.get(&url).timeout(Duration::from_secs(6 * 3600))).header("Range", format!("bytes={from}-{to}"));
            for (k, v) in &headers { r = r.header(k, v); }
            let r = match tokio::time::timeout(Duration::from_secs(20), r.send()).await { Ok(Ok(r)) => r, Ok(Err(e)) => return Err(No::Broke(e.without_url().to_string())), Err(_) => return Err(No::Broke("no answer".into())) };
            let code = r.status().as_u16();
            if code == 206 || (r.status().is_success() && from == 0) {
                if moved.is_none() && r.url().as_str() != url { *self.moved.lock() = Some((r.url().to_string(), lines::after_moving(&url, r.url(), &headers))); }
                return Ok(r);
            }
            // The place it led to has run out: the link itself may know another.
            if let Some(m) = moved.filter(|_| lines::final_no(code)) { let mut now = self.moved.lock(); if now.as_ref().is_some_and(|n| n.0 == m.0) { *now = None; } continue; }
            return Err(if r.status().is_success() { No::Final("it can't be fetched in pieces".into()) } else if lines::turned_away(code) { No::Refused(code) } else { No::Broke(format!("the other side answered {code}")) });
        }
    }
    async fn get(&self, from: u64, to: u64) -> std::result::Result<reqwest::Response, String> {
        let mut tries = 0u32;
        loop {
            let (url, ua) = self.link.lock().clone();
            let why = match tokio::time::timeout(Duration::from_secs(20), self.ask(&url, &ua).header("Range", format!("bytes={from}-{to}")).send()).await {
                Ok(Ok(r)) if r.status() == reqwest::StatusCode::PARTIAL_CONTENT || (r.status().is_success() && from == 0) => return Ok(r),
                Ok(Ok(r)) if r.status().is_success() => return Err("it can't be fetched in pieces".into()),
                Ok(Ok(r)) => {
                    let code = r.status().as_u16();
                    if r.status().is_client_error() && code != 429 && self.of.is_some() {
                        let _one = self.gate.lock().await;
                        if self.link.lock().0 != url { continue; } // (another piece got the new one meanwhile)
                        if self.renewed.fetch_add(1, Relaxed) < 3 {
                            if let Some(new) = yt::renew(&self.app, &url, &self.of).await { *self.link.lock() = new; continue; }
                        }
                    }
                    if matches!(code, 401 | 403 | 404 | 410 | 416) { return Err(format!("it was refused ({code})")); }
                    format!("the other side answered {code}")
                }
                Ok(Err(e)) => e.without_url().to_string(),
                Err(_) => "no answer".into(),
            };
            tries += 1;
            if tries > 7 { return Err(why); }
            tokio::time::sleep(Duration::from_millis((400u64 << tries.min(5)).min(8000))).await;
        }
    }
}

/// One file that's coming in. `key`: which file it is exactly, so that a part of another one is never added to.
struct Part { src: Arc<Src>, path: PathBuf, note: PathBuf, len: u64, key: String }
impl Part {
    fn pieces(&self) -> usize { self.len.div_ceil(PIECE) as usize }
    fn size(&self, i: usize) -> u64 { PIECE.min(self.len - i as u64 * PIECE) }
    /// How much of each piece is there already.
    fn have(&self) -> Vec<u64> {
        let v: Value = std::fs::read(&self.note).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let there = v["key"] == self.key && v["len"] == self.len && self.path.metadata().is_ok_and(|m| m.len() == self.len);
        let mut h: Vec<u64> = if there { v["have"].as_array().into_iter().flatten().map(|x| x.as_u64().unwrap_or(0)).collect() } else { vec![] };
        h.resize(self.pieces(), 0);
        for (i, x) in h.iter_mut().enumerate() { *x = (*x).min(self.size(i)); }
        h
    }
    fn write_note(&self, have: &[u64]) {
        let _ = crate::write_whole(&self.note, json!({ "key": self.key, "len": self.len, "file": self.path, "have": have }).to_string());
    }
}
/// Paused or cancelled in the middle of a piece: what came in of it counts too.
struct Noted<'a> { parts: &'a [Part], have: Vec<Mutex<Vec<u64>>> }
impl Drop for Noted<'_> { fn drop(&mut self) { for (p, h) in self.parts.iter().zip(&self.have) { p.write_note(&h.lock()); } } }

/// "500K" or "2M" a second, as in Settings.
fn rate(s: &str) -> Option<f64> {
    let s = s.trim().to_uppercase();
    let n = s.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok().filter(|n| *n > 0.0)?;
    Some(n * match s.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.').chars().next() { Some('K') => 1024.0, Some('M') => 1048576.0, Some('G') => 1073741824.0, _ => 1.0 })
}
struct Brake { rate: Option<f64>, free: Mutex<Instant> }
impl Brake {
    async fn took(&self, bytes: usize) {
        let Some(r) = self.rate else { return };
        let until = { let mut f = self.free.lock(); *f = (*f).max(Instant::now()) + Duration::from_secs_f64(bytes as f64 / r); *f };
        tokio::time::sleep_until((until - Duration::from_millis(200).min(until.saturating_duration_since(Instant::now()))).into()).await;
    }
}


fn missing(parts: &[Part]) -> u64 { parts.iter().map(|p| p.len.saturating_sub(p.have().iter().sum::<u64>())).sum() }
/// Picture and sound are put together in a new file: is there room for that too? (Twenty videos were fetched whole on a full
/// phone, and failed one by one at that last step.)
fn room_to_join(d: &Path, to: &Path, parts: &[Part]) -> Result<()> {
    let _ = std::fs::create_dir_all(d);
    let total: u64 = parts.iter().map(|p| p.len).sum();
    let free = |p: &Path| fs4::available_space(p).unwrap_or(u64::MAX);
    // (nearly always the same storage)
    let (a, b) = (free(d), free(to));
    if b < total + (30 << 20) || a.abs_diff(b) < 1 << 20 && a < missing(parts) + total + (30 << 20) { bail!(FULL); }
    Ok(())
}

/// Pieces that belong together: `at..to` of file `n`. `at` is the one that's coming in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run { n: usize, at: usize, to: usize }
/// Who gets what. Every line takes a run of pieces; when nothing's left, half of what the busiest one still has to do.
#[derive(Default)]
struct Board { free: VecDeque<Run>, busy: Vec<Option<Run>> }
impl Board {
    fn lines(&self) -> usize { self.busy.iter().flatten().count() }
    fn done(&self) -> bool { self.free.is_empty() && self.lines() == 0 }
    fn take(&mut self, me: usize, most: usize) -> Option<Run> {
        let r = if let Some(f) = self.free.front_mut() {
            let r = Run { to: f.to.min(f.at + most.max(1)), ..*f };
            f.at = r.to;
            if f.at >= f.to { self.free.pop_front(); }
            r
        } else {
            let v = self.busy.iter_mut().flatten().max_by_key(|r| r.to - r.at).filter(|r| r.to - r.at > 1)?;
            let left = v.to - v.at - 1; // (the one that's coming in stays)
            let r = Run { n: v.n, at: v.to - left.div_ceil(2), to: v.to };
            v.to = r.at;
            r
        };
        self.busy[me] = Some(r);
        Some(r)
    }
    /// Its piece is in. The next one of its run, if it may go on.
    fn next(&mut self, me: usize, go_on: bool) -> Option<usize> {
        let r = self.busy[me].as_mut()?;
        r.at += 1;
        if r.at < r.to && go_on { return Some(r.at); }
        self.stop(me);
        None
    }
    /// This line stops: what's left of its run is for another.
    fn stop(&mut self, me: usize) { if let Some(r) = self.busy[me].take() { if r.at < r.to { self.free.push_front(r); } } }
}

/// Gets all of them, side by side. Can be dropped (paused, cancelled) at any moment.
async fn get_all(app: &App, jid: u64, parts: &[Part]) -> Result<()> {
    let total: u64 = parts.iter().map(|p| p.len).sum();
    // (a full phone says so now, and not after an hour)
    for p in parts { std::fs::create_dir_all(p.path.parent().unwrap_or(Path::new(".")))?; }
    if let Some(p) = parts.first() { if fs4::available_space(p.path.parent().unwrap_or(Path::new("."))).is_ok_and(|free| free < missing(parts) + (30 << 20)) { bail!(FULL); } }
    let noted = Noted { parts, have: parts.iter().map(|p| Mutex::new(p.have())).collect() };
    let have = &noted.have;
    let mut board = Board::default();
    let mut there = 0;
    for (n, p) in parts.iter().enumerate() {
        let h = have[n].lock();
        if h.iter().all(|x| *x == 0) {
            let f = std::fs::File::create(&p.path).map_err(room)?;
            f.set_len(p.len).map_err(room)?;
            p.write_note(&h);
        }
        for (i, x) in h.iter().enumerate() {
            there += x;
            if *x >= p.size(i) { continue; }
            // (one that's half there starts a run: the ones behind it have to be empty)
            match board.free.back_mut() { Some(r) if r.n == n && r.to == i && *x == 0 => r.to += 1, _ => board.free.push_back(Run { n, at: i, to: i + 1 }) }
        }
    }
    // YouTube: four lines, piece by piece. A file: as many as help, or as many as you chose.
    let youtube = parts.iter().any(|p| p.src.of.is_some());
    let host = parts.first().map(|p| p.src.host()).unwrap_or_default();
    let grow = match lines::chosen(app) { _ if youtube => Grow::fixed(AT_ONCE), 0 => Grow::new(lines::start_with(&host, AT_ONCE, f64::MAX), lines::MOST), n => Grow::fixed(n) };
    let most = if youtube { AT_ONCE } else { lines::MOST };
    board.busy = vec![None; most];
    let (board, grow, got) = (Mutex::new(board), Mutex::new(grow), AtomicU64::new(there));
    let last = Mutex::new(crate::clock::Since::now()); // when something came in
    let run = AtomicU64::new(1); // how many pieces in one go
    let brake = Brake { rate: rate(&app.settings().rate_limit), free: Mutex::new(Instant::now()) };
    // A film or video you're watching goes first.
    let allowed = || allowed_now(&grow.lock());
    // One line, for one run of pieces.
    let fetch = |me: usize, r: Run| {
        let (board, got, brake, last, allowed) = (&board, &got, &brake, &last, &allowed);
        async move {
            let p = &parts[r.n];
            let (mut i, mut pos) = (r.at, r.at as u64 * PIECE + have[r.n].lock()[r.at]);
            let mut f = tokio::fs::OpenOptions::new().write(true).open(&p.path).await.map_err(|e| No::Final(room(e).to_string()))?;
            f.seek(std::io::SeekFrom::Start(pos)).await.map_err(|e| No::Final(room(e).to_string()))?;
            let mut empty = 0;
            loop {
                let end = { let b = board.lock(); let Some(r) = b.busy[me] else { return Ok(()) }; (r.to as u64 * PIECE).min(p.len) };
                let mut a = if youtube { p.src.get(pos, end - 1).await.map_err(No::Final)? } else { p.src.once(pos, end - 1).await? };
                let before = pos;
                while pos < end {
                    let Ok(Ok(Some(b))) = tokio::time::timeout(Duration::from_secs(20), a.chunk()).await else { break };
                    let mut b = &b[..b.len().min((end - pos) as usize)];
                    *last.lock() = crate::clock::Since::now();
                    while !b.is_empty() {
                        let stop = i as u64 * PIECE + p.size(i);
                        let now = &b[..b.len().min((stop - pos) as usize)];
                        f.write_all(now).await.map_err(|e| No::Final(room(e).to_string()))?;
                        pos += now.len() as u64;
                        have[r.n].lock()[i] = pos - i as u64 * PIECE;
                        got.fetch_add(now.len() as u64, Relaxed);
                        brake.took(now.len()).await;
                        b = &b[now.len()..];
                        if pos < stop {
                            // Too many now (you started watching something): this one stops here, and not at the end of its piece.
                            if stop - pos > 1 << 19 {
                                let over = { let mut b = board.lock(); let over = b.lines() > allowed(); if over { b.stop(me); } over };
                                if over { f.flush().await.map_err(|e| No::Final(room(e).to_string()))?; return Ok(()); }
                            }
                            continue;
                        }
                        f.flush().await.map_err(|e| No::Final(room(e).to_string()))?;
                        p.write_note(&have[r.n].lock());
                        let mut b = board.lock();
                        let go_on = b.lines() <= allowed();
                        let Some(next) = b.next(me, go_on) else { return Ok(()) };
                        i = next;
                    }
                }
                // Something came in: the connection is slow or shaky, not gone.
                if pos > before { empty = 0; } else { empty += 1; }
                if empty > 0 { if youtube && empty <= 5 { tokio::time::sleep(Duration::from_secs(1)).await; } else { return Err(No::Broke("the connection keeps breaking off".into())); } }
            }
        }
    };
    let work = |me: usize| {
        let (board, grow, last, run, host, fetch, allowed) = (&board, &grow, &last, &run, &host, &fetch, &allowed);
        async move {
            let mut tries = 0u32;
            loop {
                let r = {
                    let mut b = board.lock();
                    if b.done() { return Ok::<(), anyhow::Error>(()); }
                    let first = b.lines() == 0;
                    if b.lines() < allowed() { Line::open(host, first).and_then(|l| b.take(me, if youtube { 1 } else { run.load(Relaxed) as usize }).map(|r| (l, r))) } else { None }
                };
                let Some((line, r)) = r else { tokio::time::sleep(Duration::from_millis(250)).await; continue };
                let no = match fetch(me, r).await { Ok(()) => { tries = 0; continue; } Err(no) => no };
                drop(line);
                let others = { let mut b = board.lock(); b.stop(me); b.lines() };
                let others = if last.lock().elapsed() < Duration::from_secs(12) { others } else { 0 };
                tries += 1;
                match no {
                    No::Final(e) => bail!("{e}"),
                    // Others do get something: then this one was too many. They do its part.
                    // (once can be a line of before that the server is still counting)
                    No::Refused(_) if others > 0 => { if tries > 1 { let mut g = grow.lock(); g.refused(others); lines::helped(host, &g); } tokio::time::sleep(Duration::from_secs(2)).await; }
                    No::Refused(code) if lines::final_no(code) => bail!("it was refused ({code})"),
                    No::Broke(_) if others > 0 && tries >= 3 => { grow.lock().refused(others); tries = 0; }
                    No::Refused(code) => { if last.lock().elapsed() > Duration::from_secs(50) { bail!("the other side answered {code}"); } grow.lock().refused(1); tokio::time::sleep(Duration::from_millis((400u64 << tries.min(5)).min(8000))).await; }
                    No::Broke(e) => { if others == 0 && last.lock().elapsed() > Duration::from_secs(50) { bail!("{e}"); } tokio::time::sleep(Duration::from_millis((400u64 << tries.min(5)).min(8000))).await; }
                }
            }
        }
    };
    let show = async {
        // The speed over the last few seconds.
        let mut seen: VecDeque<(Instant, u64)> = VecDeque::new();
        let mut second = (Instant::now(), there);
        loop {
            let g = got.load(Relaxed);
            seen.push_back((Instant::now(), g));
            while seen.len() > 2 && seen[0].0.elapsed() > Duration::from_secs(4) { seen.pop_front(); }
            let per = (g - seen[0].1) as f64 / seen[0].0.elapsed().as_secs_f64().max(0.2);
            // Every second: would more lines help? (Not judged while a film has the right of way, or at the very end.)
            let busy = board.lock().lines();
            if second.0.elapsed() >= Duration::from_secs(1) {
                let speed = (g - second.1) as f64 / second.0.elapsed().as_secs_f64();
                second = (Instant::now(), g);
                let mut w = grow.lock();
                if busy == w.now() && allowed_now(&w) == busy {
                    let was = w.now();
                    let is = w.tick(speed);
                    lines::helped(&host, &w);
                    if is != was { eprintln!("download {jid}: {} lines ({:.1} MB/s with {was})", w.now(), speed / 1e6); }
                }
                // So much in one go that a line is busy with it for about ten seconds.
                run.store(((speed / busy.max(1) as f64 * 10.0 / PIECE as f64) as u64).clamp(1, IN_ONE_GO as u64), Relaxed);
            }
            app.jobs.update(jid, |j| if j.status == "running" {
                j.stage = "downloading".into();
                j.size = total;
                j.lines = busy as u32;
                j.progress = (g as f64 * 100.0 / total.max(1) as f64) as f32;
                (j.speed, j.eta) = if per < 1.0 { Default::default() } else {
                    (crate::measure::speed(per), crate::measure::time(total.saturating_sub(g) as f64 / per))
                };
            });
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    let all = futures::future::try_join_all((0..most).map(work));
    tokio::select! { r = all => { r?; } _ = show => {} }
    Ok(())
}
/// How many lines there may be right now: one while you watch something.
fn allowed_now(g: &Grow) -> usize { if yt::device::watching() || lines::watching() { 1 } else { g.now() } }

fn room(e: std::io::Error) -> anyhow::Error {
    if e.kind() == std::io::ErrorKind::StorageFull || e.raw_os_error() == Some(28) { anyhow!(FULL) } else { e.into() }
}
/// (yt-dlp couldn't do it either)
pub const FULL: &str = "There's no room left for this one. Settings → Storage shows what takes the most";

// ------------------------------------------------------------------ parts that are left behind

pub fn desk(app: &App, item: i64) -> PathBuf { app.data.join("getting").join(item.to_string()) }

/// What's here of downloads that aren't finished: stopped, failed, or still busy.
pub fn unfinished_bytes(app: &App) -> u64 {
    std::fs::read_dir(app.data.join("getting")).into_iter().flatten().flatten().map(|d| {
        let next_to = std::fs::read_dir(d.path()).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_slice::<Value>(&std::fs::read(e.path()).ok()?).ok()?["file"].as_str().map(PathBuf::from))
            .map(|f| if f.is_dir() { crate::export::dir_size(&f) } else { f.metadata().map(|m| m.len()).unwrap_or(0) }).sum::<u64>();
        crate::export::dir_size(&d.path()) + next_to
    }).sum()
}

/// Cancelled or done: what came in goes away.
pub fn clean(app: &App, item: i64) {
    let d = desk(app, item);
    for e in std::fs::read_dir(&d).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")) {
        // (a plain file comes in next to where it'll be, and what ffmpeg makes is there too)
        let v: Value = std::fs::read(e.path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if let Some(f) = v["file"].as_str().map(Path::new).filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!(".lumen-{item}.")))) { let _ = if f.is_dir() { std::fs::remove_dir_all(f) } else { std::fs::remove_file(f) }; }
    }
    let _ = std::fs::remove_dir_all(d);
}
/// When Lumen starts: parts of downloads that aren't waiting any more.
pub fn tidy(app: &App) {
    let waiting: std::collections::HashSet<i64> = app.db.pending().iter().map(|i| i.id).collect();
    for e in std::fs::read_dir(app.data.join("getting")).into_iter().flatten().flatten() {
        if let Ok(id) = e.file_name().to_string_lossy().parse() { if !waiting.contains(&id) { clean(app, id); } }
    }
}

// ------------------------------------------------------------------ the whole thing

/// What ffmpeg is making, next to where it'll be. Noted, so that it goes when it isn't finished.
fn unfinished(app: &App, item: i64, dir: &Path) -> Result<PathBuf> { beside(app, item, dir, "temp") }
/// A place for something unfinished of this item (a file or a folder), next to where it'll be. `clean` takes it away.
pub fn beside(app: &App, item: i64, dir: &Path, what: &str) -> Result<PathBuf> {
    let t = dir.join(format!(".lumen-{item}.{what}"));
    std::fs::create_dir_all(dir)?;
    std::fs::create_dir_all(desk(app, item))?;
    crate::write_whole(&desk(app, item).join(format!("{what}.json")), json!({ "file": t }).to_string())?;
    Ok(t)
}

/// The file is about to get its own name. Noted, so that it isn't fetched a second time when Lumen is closed before the library
/// knows about it (there were two of the same film then, and one of them belonged to nobody).
pub fn about_to_be(app: &App, item: i64, out: &Path) {
    let d = desk(app, item);
    let _ = std::fs::create_dir_all(&d).and_then(|_| std::fs::write(d.join("made.txt"), out.to_string_lossy().as_bytes()));
}
pub fn made_already(app: &App, item: i64) -> Option<PathBuf> { std::fs::read_to_string(desk(app, item).join("made.txt")).ok().map(PathBuf::from).filter(|p| p.exists()) }

/// Where it goes. `name`: a tidy name for a song; otherwise it gets the video's own.
#[derive(Clone)]
pub struct Place<'a> { pub dir: &'a Path, pub name: Option<String> }

/// Gets an item. (What it made on the way stays until the library has the file: `clean`.) None: not something this can do (another site, a live video, YouTube only gives the small file): yt-dlp's turn.
pub async fn run(app: &App, job: &Job, item: &Item, preset: &Preset, to: Place<'_>, direct: &Value) -> Result<Option<PathBuf>> {
    if let Some(f) = made_already(app, item.id) { return Ok(Some(f)); }
    let Some(w) = wish(preset) else { return Ok(None) };
    app.jobs.update(job.id, |j| j.stage = "getting ready".into());
    // A song from another list: the same one on YouTube Music.
    let found;
    let item = if item.url.starts_with("spotify:") { found = crate::lists::real(app, item.clone()).await?; &found } else { item };
    let id = yt::video_id(&item.url);
    match id {
        Some(id) => youtube(app, job, item, &id, w, to).await,
        None if item.url.starts_with("http") => match plain(app, job, item, w, to.clone(), direct).await {
            // Links from add-ons work for a few hours or days. A new one for the same film, and then that one.
            Err(e) if e.to_string() == GONE => {
                app.jobs.update(job.id, |j| j.stage = "looking for a new link".into());
                let Some(new) = crate::addons::new_link(app, item).await else { bail!(NO_LINK) };
                let how = crate::addons::direct(app, new.id).unwrap_or(Value::Null);
                plain(app, job, &new, w, to, &how).await
            }
            r => r,
        },
        None => Ok(None),
    }
}

async fn youtube(app: &App, job: &Job, item: &Item, id: &str, w: Wish, to: Place<'_>) -> Result<Option<PathBuf>> {
    let s = app.settings();
    let only_sound = matches!(w, Wish::Sound(_));
    let st = yt::stream(app, id, only_sound).await?;
    // (only the small file with everything in it: yt-dlp may still get a better one)
    if st["live"] == true || st["whole"] == true { return Ok(None); }
    // (sound that was looked up along with a video can only be renewed that way)
    let of_sound = !st["videos"].as_array().is_some_and(|v| !v.is_empty());
    let ua = st["ua"].as_str().unwrap_or("");
    let d = desk(app, item.id);
    let part = |name: &str, url: &str, sound: bool| -> Option<Part> {
        let len = yt::param(url, "clen")?.parse().ok().filter(|l| *l > 0)?;
        let key = format!("{id} {} {len}", yt::param(url, "itag").unwrap_or(""));
        Some(Part { src: Src::new(app, url, ua, Some((id.into(), of_sound, sound)), vec![]), path: d.join(name), note: d.join(format!("{name}.json")), len, key })
    };
    // Sound: AAC fits in an MP4 and in an M4A as it is; for the rest the best there is.
    let sounds = st["sounds"].as_array().cloned().unwrap_or_default();
    let aac = matches!(w, Wish::Video(_) | Wish::Sound("m4a"));
    let Some(sound) = sounds.iter().find(|x| x["aac"] == aac).or(sounds.first()).cloned() else { return Ok(None) };
    let Some(sound_part) = part("sound", sound["url"].as_str().unwrap_or(""), true) else { return Ok(None) };

    let title = if !item.title.trim().is_empty() { item.title.clone() } else { st["title"].as_str().unwrap_or("Video").to_string() };
    let stem = to.name.clone().unwrap_or_else(|| format!("{} [{id}]", short(&title)));
    let mut tags: Vec<(&str, String)> = vec![];
    if s.embed_meta || only_sound {
        let by = [item.artist.as_str(), item.uploader.as_str(), st["channel"].as_str().unwrap_or("")].into_iter().find(|x| !x.trim().is_empty()).unwrap_or("").to_string();
        tags = vec![("title", title.clone()), ("artist", by), ("album", item.album.clone()), ("track", item.track.map(|t| t.to_string()).unwrap_or_default()), ("comment", format!("https://www.youtube.com/watch?v={id}"))];
        tags.retain(|t| !t.1.is_empty());
    }

    if let Wish::Sound(kind) = w {
        let parts = [sound_part];
        let (a, cover) = tokio::join!(get_all(app, job.id, &parts), cover(app, item, id));
        a?;
        app.jobs.update(job.id, |j| { j.stage = "processing".into(); j.progress = 100.0; });
        let pic = cover.and_then(|b| { let p = d.join("cover.jpg"); std::fs::write(&p, b).ok().map(|_| p) });
        let out = to_sound(app, item.id, &parts[0].path, sound["aac"] == true, kind, &tags, pic.as_deref(), to.dir, &stem).await?;
        return Ok(Some(out));
    }
    let Wish::Video(max) = w else { return Ok(None) };
    // (biggest first; at one size H.264 comes first)
    let videos = st["videos"].as_array().cloned().unwrap_or_default();
    let Some(v) = videos.iter().find(|v| v["h"].as_u64().unwrap_or(0) <= max).or(videos.last()) else { return Ok(None) };
    let Some(video_part) = part("video", v["url"].as_str().unwrap_or(""), false) else { return Ok(None) };

    // What goes with it comes in at the same time.
    let long = st["duration"].as_f64().or(item.duration).unwrap_or(0.0);
    let extras = async {
        let chapters = async { if s.embed_meta { yt::watch_next(app, id).await.map(|n| n["chapters"].clone()).unwrap_or_default() } else { Value::Null } };
        let cuts = async { if s.sponsorblock && !s.sb_categories.trim().is_empty() { cuts(&yt::sponsor_segments(app, id).await, long) } else { vec![] } };
        let subs = async { if s.subtitles { subtitles(app, id, &st, &s.sub_langs).await } else { vec![] } };
        tokio::join!(chapters, cuts, subs)
    };
    let parts = [video_part, sound_part];
    room_to_join(&d, to.dir, &parts)?;
    tokio::pin!(extras);
    let mut more = None;
    {
        let get = get_all(app, job.id, &parts);
        tokio::pin!(get);
        loop { tokio::select! { r = &mut get => { r?; break; } x = &mut extras, if more.is_none() => more = Some(x) } }
    }
    if more.is_none() { more = tokio::time::timeout(Duration::from_secs(8), extras).await.ok(); }
    let (chapters, cuts, subs) = more.unwrap_or_default();
    app.jobs.update(job.id, |j| { j.stage = "processing".into(); j.progress = 100.0; (j.speed, j.eta) = Default::default(); });

    // One file.
    let (out, temp) = (to.dir.join(format!("{stem}.mp4")), unfinished(app, item.id, to.dir)?);
    let note = d.join("about.txt");
    std::fs::write(&note, about(&tags, &chapters, &cuts, long))?;
    let joined = if cuts.is_empty() { temp.clone() } else { d.join("joined.mp4") };
    let mut c = ffmpeg(app);
    c.arg("-i").arg(&parts[0].path).arg("-i").arg(&parts[1].path).arg("-i").arg(&note)
        .args(["-map", "0:v:0", "-map", "1:a:0", "-map_metadata", "2", "-map_chapters", if cuts.is_empty() { "2" } else { "-1" }, "-c", "copy"]);
    if cuts.is_empty() { c.args(["-movflags", "+faststart"]); }
    c.args(["-f", "mp4"]).arg(&joined);
    let r = ffmpeg_run(c).await;
    if r.is_ok() && !cuts.is_empty() {
        for p in &parts { let _ = std::fs::remove_file(&p.path); } // (room for the next step)
        let list = d.join("pieces.txt");
        std::fs::write(&list, pieces(&joined, &cuts, long))?;
        let mut c = ffmpeg(app);
        c.args(["-f", "concat", "-safe", "0", "-i"]).arg(&list).arg("-i").arg(&note)
            .args(["-map", "0", "-map_metadata", "1", "-map_chapters", "1", "-c", "copy", "-movflags", "+faststart", "-f", "mp4"]).arg(&temp);
        ffmpeg_run(c).await.inspect_err(|_| { let _ = std::fs::remove_file(&temp); clean(app, item.id); })?;
    }
    r.inspect_err(|_| { let _ = std::fs::remove_file(&temp); clean(app, item.id); })?;
    about_to_be(app, item.id, &out);
    std::fs::rename(&temp, &out)?;
    for (lang, text) in subs { let _ = std::fs::write(to.dir.join(format!("{stem}.{lang}.vtt")), if cuts.is_empty() { text } else { cut_vtt(&text, &cuts) }); }
    Ok(Some(out))
}

const GONE: &str = "this link has run out";
/// Nobody else can get it either: yt-dlp isn't asked.
pub const NO_LINK: &str = "the link for this doesn't work any more, and your add-ons have no other one. Open it and pick a source";
pub fn is_final(e: &str) -> bool { e == FULL || e == NO_LINK || e.ends_with("isn't on YouTube Music") }
/// A link that is a file: an add-on's movie, a podcast episode. It stays as it is.
async fn plain(app: &App, job: &Job, item: &Item, w: Wish, to: Place<'_>, direct: &Value) -> Result<Option<PathBuf>> {
    let headers: Vec<(String, String)> = direct["headers"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
    let src = Src::new(app, &item.url, "", None, headers);
    let mut tries = 0;
    let r = loop {
        let r = tokio::time::timeout(Duration::from_secs(12), src.ask(&item.url, "").header("Range", "bytes=0-0").send()).await.map_err(|_| anyhow!("no answer"))??;
        // Too many at once for this server: in a moment there's a place.
        if !matches!(r.status().as_u16(), 420 | 429 | 503 | 509) || tries == 5 { break r; }
        tries += 1;
        tokio::time::sleep(Duration::from_millis((250u64 << tries).min(5000))).await;
    };
    if r.url().as_str() != item.url { if let Ok(u) = reqwest::Url::parse(r.url().as_str()) { *src.moved.lock() = Some((u.to_string(), lines::after_moving(&item.url, &u, &src.headers))); } }
    if item.meta_id.is_some() && matches!(r.status().as_u16(), 401 | 403 | 404 | 410) { bail!(GONE); }
    if r.status() != reqwest::StatusCode::PARTIAL_CONTENT { return Ok(None); } // (it can't give pieces, or it's a page)
    let h = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let Some(len) = h("content-range").rsplit('/').next().and_then(|t| t.trim().parse::<u64>().ok()).filter(|l| *l > 0) else { return Ok(None) };
    let Some(ext) = kind_of(&h("content-type"), r.url().path()) else { return Ok(None) };
    let is_sound = SOUNDS.contains(&ext.as_str());
    let named = r.url().path_segments().and_then(|mut p| p.next_back()).unwrap_or("").rsplit_once('.').map(|n| n.0.to_string()).unwrap_or_default();
    let stem = to.name.clone().unwrap_or_else(|| short(if item.title.trim().is_empty() { &named } else { &item.title }));

    let d = desk(app, item.id);
    std::fs::create_dir_all(&d)?;
    std::fs::create_dir_all(to.dir)?;
    // (next to where it'll be: a movie isn't copied from one place to another afterwards)
    let key = format!("{} {}", item.url, h("etag"));
    let parts = [Part { src, path: to.dir.join(format!(".lumen-{}.part", item.id)), note: d.join("file.json"), len, key }];
    get_all(app, job.id, &parts).await?;
    app.jobs.update(job.id, |j| { j.stage = "processing".into(); j.progress = 100.0; (j.speed, j.eta) = Default::default(); });
    // Only the sound was wanted (a podcast that comes as a video, a song in another format).
    if let Wish::Sound(kind) = w {
        let music = job.preset.starts_with("music-");
        if !is_sound || (music && ext != kind) {
            let tags: Vec<(&str, String)> = [("title", item.title.clone()), ("artist", item.artist.clone()), ("album", item.album.clone())].into_iter().filter(|t| !t.1.is_empty()).collect();
            let out = to_sound(app, item.id, &parts[0].path, false, kind, &tags, None, to.dir, &stem).await?;
            return Ok(Some(out));
        }
    }
    let mut out = to.dir.join(format!("{stem}.{ext}"));
    if out.exists() { out = to.dir.join(format!("{stem} ({}).{ext}", item.id)); }
    about_to_be(app, item.id, &out);
    std::fs::rename(&parts[0].path, &out)?;
    Ok(Some(out))
}

const SOUNDS: [&str; 8] = ["mp3", "m4a", "m4b", "aac", "ogg", "opus", "flac", "wav"];
const VIDEOS: [&str; 8] = ["mp4", "mkv", "webm", "m4v", "mov", "avi", "ts", "m2ts"];
/// What kind of file it is, from what the other side says and from its address. None: not a video or sound.
fn kind_of(said: &str, path: &str) -> Option<String> {
    let said = said.split(';').next().unwrap_or("").trim().to_lowercase();
    let ext = path.rsplit('/').next().unwrap_or("").rsplit_once('.').map(|x| x.1.to_lowercase()).filter(|x| SOUNDS.contains(&x.as_str()) || VIDEOS.contains(&x.as_str()));
    if said.contains("mpegurl") || said.contains("dash") || said.starts_with("text/") || said.starts_with("image/") || said.contains("json") || said.contains("html") { return None; }
    if let Some(e) = ext { return Some(e); }
    Some(match said.as_str() {
        "video/mp4" | "video/x-m4v" => "mp4", "video/x-matroska" | "video/matroska" => "mkv", "video/webm" => "webm", "video/quicktime" => "mov", "video/x-msvideo" => "avi", "video/mp2t" => "ts",
        "audio/mpeg" | "audio/mp3" => "mp3", "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a", "audio/aac" => "aac", "audio/ogg" => "ogg", "audio/opus" => "opus", "audio/flac" | "audio/x-flac" => "flac", "audio/wav" | "audio/x-wav" => "wav",
        _ => return None,
    }.into())
}

/// A title that's a good file name: not longer than 120 bytes.
fn short(t: &str) -> String {
    let mut n = safe_name(t);
    while n.len() > 120 { n.pop(); }
    n.trim_end().to_string()
}

// ------------------------------------------------------------------ putting it together

fn ffmpeg(app: &App) -> tokio::process::Command { let mut c = cmd(&media::tool(app, "ffmpeg")); c.args(["-hide_banner", "-nostats", "-loglevel", "error", "-y"]); c }
async fn ffmpeg_run(c: tokio::process::Command) -> Result<()> {
    let (_keep, rx) = tokio::sync::oneshot::channel();
    let mut said = String::new();
    let (ok, _) = crate::jobs::run_tool_pub(c, rx, |l| if !l.trim().is_empty() { said = l.trim().to_string(); }).await?;
    if !ok { if said.contains("No space left") { bail!(FULL); } bail!("{}", if said.is_empty() { "ffmpeg couldn't put it together".into() } else { said }); }
    Ok(())
}

/// A song in the kind of file you chose, with its tags and cover.
#[allow(clippy::too_many_arguments)]
async fn to_sound(app: &App, item: i64, from: &Path, aac: bool, kind: &str, tags: &[(&str, String)], pic: Option<&Path>, dir: &Path, stem: &str) -> Result<PathBuf> {
    let (out, temp) = (dir.join(format!("{stem}.{kind}")), unfinished(app, item, dir)?);
    let mut c = ffmpeg(app);
    c.arg("-i").arg(from);
    // An Opus file carries its cover as a tag, the others as a picture.
    let mut tags: Vec<(&str, String)> = tags.to_vec();
    if let Some(b) = pic.filter(|_| kind == "opus").and_then(|p| std::fs::read(p).ok()) { tags.push(("METADATA_BLOCK_PICTURE", picture_tag(&b))); }
    let pic = pic.filter(|_| kind != "opus");
    let note = desk(app, item).join("about.txt");
    std::fs::write(&note, about(&tags, &Value::Null, &[], 0.0))?;
    c.arg("-i").arg(&note);
    if let Some(p) = pic { c.arg("-i").arg(p); }
    c.args(["-map", "0:a:0", "-map_metadata", "1"]);
    if pic.is_some() { c.args(["-map", "2:v:0", "-c:v", "copy", "-disposition:v:0", "attached_pic", "-metadata:s:v", "title=Album cover", "-metadata:s:v", "comment=Cover (front)"]); }
    match kind {
        "mp3" => c.args(["-c:a", "libmp3lame", "-b:a", "320k", "-id3v2_version", "3", "-f", "mp3"]),
        "flac" => c.args(["-c:a", "flac", "-f", "flac"]),
        "opus" => c.args(["-c:a", if aac { "libopus" } else { "copy" }, "-f", "opus"]),
        _ => { if aac { c.args(["-c:a", "copy"]); } else { c.args(["-c:a", "aac", "-b:a", "192k"]); } c.args(["-movflags", "+faststart", "-f", "ipod"]) }
    };
    c.arg(&temp);
    if let Err(e) = ffmpeg_run(c).await { let _ = std::fs::remove_file(&temp); return Err(e); }
    about_to_be(app, item, &out);
    std::fs::rename(&temp, &out)?;
    Ok(out)
}

/// A cover the way Ogg files have it (a FLAC picture block, as text).
fn picture_tag(jpg: &[u8]) -> String {
    use base64::Engine;
    let mut b = vec![];
    let mut n = |v: u32, more: &[u8]| { b.extend(v.to_be_bytes()); b.extend(more); };
    n(3, &[]); n(10, b"image/jpeg"); n(0, &[]);
    for _ in 0..4 { n(0, &[]); } // (its size: "not said")
    n(jpg.len() as u32, jpg);
    base64::engine::general_purpose::STANDARD.encode(b)
}

/// The cover of a song (or the picture of the video it comes from), as a JPEG.
async fn cover(app: &App, item: &Item, id: &str) -> Option<Vec<u8>> {
    let mut from = vec![];
    if item.thumb.starts_with("http") && !item.thumb.contains("ytimg.com/") { from.push(crate::music::big_thumb(&item.thumb)); }
    from.extend([format!("https://i.ytimg.com/vi/{id}/maxresdefault.jpg"), format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")]);
    for u in from {
        let Ok(r) = app.http.get(&u).header("User-Agent", yt::UA).timeout(Duration::from_secs(6)).send().await else { continue };
        if !r.status().is_success() { continue; }
        if let Ok(b) = r.bytes().await { if b.starts_with(&[0xff, 0xd8]) { return Some(b.to_vec()); } }
    }
    None
}

/// The subtitles in your languages: the maker's own, else what YouTube heard, else translated.
async fn subtitles(app: &App, id: &str, st: &Value, langs: &str) -> Vec<(String, String)> {
    let base = |s: &str| s.split(['-', '_', '.']).next().unwrap_or("").trim().to_lowercase();
    let mut want: Vec<String> = vec![];
    for l in langs.split(',').map(base).filter(|l| l.len() == 2 || l.len() == 3) { if !want.contains(&l) { want.push(l); } }
    let rows = yt::captions(app, st);
    let rows: Vec<&Value> = rows.as_array().into_iter().flatten().collect();
    let pick: Vec<(String, String)> = want.iter().filter_map(|w| {
        let same = |r: &&&Value| base(r["lang"].as_str().unwrap_or("")) == *w;
        let r = rows.iter().filter(same).min_by_key(|r| (!r["from"].is_null(), r["auto"] == true))?;
        Some((w.clone(), r["key"].as_str()?.to_string()))
    }).collect();
    futures::stream::iter(pick).map(|(l, key)| async move { yt::caption(app, id, &key).await.ok().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| (l, t)) })
        .buffered(2).filter_map(|x| async move { x }).collect().await
}

// ------------------------------------------------------------------ sponsors out, chapters in

/// What to leave out, in order and not overlapping. Parts noted for another version of the video don't count.
fn cuts(segs: &Value, long: f64) -> Vec<(f64, f64)> {
    if long < 5.0 { return vec![]; }
    let mut l: Vec<(f64, f64)> = segs.as_array().into_iter().flatten().filter_map(|s| {
        let (mut a, mut b) = (s["start"].as_f64()?, s["end"].as_f64()?);
        if a <= 1.0 { a = 0.0; }
        if long - b <= 1.0 { b = long; }
        // (YouTube gives whole seconds, so up to one and a half counts as the same)
        let off = s["of"].as_f64().filter(|d| *d > 0.0).map(|d| (d - long).abs()).unwrap_or(0.0);
        (b > a && a < long && (off < 1.5 || (off < 5.0 && off / (b - a) < 0.05))).then_some((a, b.min(long)))
    }).collect();
    l.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = vec![];
    for (a, b) in l { match out.last_mut() { Some(p) if a <= p.1 + 0.5 => p.1 = p.1.max(b), _ => out.push((a, b)) } }
    // (all of it? then something's wrong)
    if out.iter().map(|c| c.1 - c.0).sum::<f64>() > long * 0.9 { return vec![]; }
    out
}
/// Where a moment ends up once those are out.
fn after(t: f64, cuts: &[(f64, f64)]) -> f64 { t - cuts.iter().map(|c| (t.min(c.1) - c.0).max(0.0)).sum::<f64>() }

/// For ffmpeg: the pieces that stay.
fn pieces(file: &Path, cuts: &[(f64, f64)], long: f64) -> String {
    let f = file.to_string_lossy().replace('\'', "'\\''");
    let mut s = String::from("ffconcat version 1.0\n");
    let mut at = 0.0;
    for c in cuts.iter().copied().chain([(long, f64::MAX)]) {
        if c.0 - at > 0.2 {
            s += &format!("file '{f}'\n");
            if at > 0.0 { s += &format!("inpoint {at:.3}\n"); }
            if c.1 < f64::MAX { s += &format!("outpoint {:.3}\n", c.0); }
        }
        at = c.1;
    }
    s
}

/// Tags and chapters, the way ffmpeg reads them.
fn about(tags: &[(&str, String)], chapters: &Value, cuts: &[(f64, f64)], long: f64) -> String {
    let esc = |t: &str| t.chars().flat_map(|c| if "=;#\\".contains(c) { vec!['\\', c] } else if c.is_control() { vec![' '] } else { vec![c] }).collect::<String>();
    let mut s = String::from(";FFMETADATA1\n");
    for (k, v) in tags { s += &format!("{k}={}\n", esc(v)); }
    let mut l: Vec<(f64, &str)> = vec![];
    // (YouTube lists them more than once: only until it begins again)
    for c in chapters.as_array().into_iter().flatten() { if let (Some(a), Some(t)) = (c["start"].as_f64(), c["title"].as_str()) { if l.last().is_some_and(|p| a <= p.0) { break; } l.push((a, t)); } }
    for (i, (a, t)) in l.iter().enumerate() {
        let (a, b) = (after(*a, cuts), after(l.get(i + 1).map(|n| n.0).unwrap_or(long), cuts));
        if b - a >= 1.0 { s += &format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n", (a * 1000.0) as u64, (b * 1000.0) as u64, esc(t)); }
    }
    s
}

/// The same subtitles for the shorter video.
fn cut_vtt(text: &str, cuts: &[(f64, f64)]) -> String {
    let time = |t: &str| t.trim().split(':').try_fold(0.0, |a, p| p.replace(',', ".").parse::<f64>().ok().map(|n| a * 60.0 + n));
    let say = |t: f64| { let ms = (t * 1000.0).round().max(0.0) as u64; format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000) };
    text.replace("\r\n", "\n").split("\n\n").filter_map(|block| {
        let Some(line) = block.lines().find(|l| l.contains("-->")) else { return Some(block.to_string()) };
        let (a, rest) = line.split_once("-->")?;
        let (b, more) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
        let (a, b) = (after(time(a)?, cuts), after(time(b)?, cuts));
        (b - a > 0.05).then(|| block.replace(line, format!("{} --> {} {more}", say(a), say(b)).trim_end()))
    }).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn who_gets_what() {
        // 40 pieces, 4 lines, at most 5 in one go; the lines are not as fast as each other. Every piece once, and nobody waits
        // while another still has two or more to do.
        let mut b = Board { free: [Run { n: 0, at: 0, to: 33 }, Run { n: 1, at: 2, to: 9 }].into(), busy: vec![None; 4] };
        let (mut got, mut at) = (vec![], [None; 4]);
        for turn in 0..2000 {
            for me in 0..4 {
                if turn % (me * me + 1) != 0 { continue; }
                match at[me] {
                    None => at[me] = b.take(me, 5).map(|r| (r.n, r.at)),
                    Some((n, i)) => { got.push((n, i)); at[me] = b.next(me, turn != 40).map(|i| (n, i)); }
                }
            }
            if turn == 30 { b.stop(2); at[2] = None; } // (broke off: its piece is for another)
            if b.done() { break; }
        }
        assert!(b.done());
        got.sort(); let mut all: Vec<(usize, usize)> = (0..33).map(|i| (0, i)).chain((2..9).map(|i| (1, i))).collect(); all.sort();
        assert_eq!(got, all);
        // the last run is shared, down to single pieces
        let mut b = Board { free: [Run { n: 0, at: 0, to: 8 }].into(), busy: vec![None; 4] };
        assert_eq!(b.take(0, 16), Some(Run { n: 0, at: 0, to: 8 })); assert_eq!(b.take(1, 16), Some(Run { n: 0, at: 4, to: 8 })); assert_eq!(b.take(2, 16), Some(Run { n: 0, at: 6, to: 8 }));
        assert_eq!(b.take(3, 16), Some(Run { n: 0, at: 2, to: 4 }));
        let mut b = Board { free: Default::default(), busy: vec![Some(Run { n: 0, at: 7, to: 8 }), None] }; assert_eq!(b.take(1, 16), None);
    }

    #[test]
    fn what_you_chose() {
        let s = Settings::default();
        assert_eq!(wish(&s.preset("best")), Some(Wish::Video(1080)));
        assert_eq!(wish(&s.preset("audio")), Some(Wish::Sound("m4a")));
        assert_eq!(wish(&s.preset("music-mp3")), Some(Wish::Sound("mp3")));
        let mut own = s.preset("best");
        own.args += " --write-description";
        assert_eq!(wish(&own), None);
        assert_eq!((rate(""), rate("500K"), rate("2M"), rate("1.5M")), (None, Some(512000.0), Some(2097152.0), Some(1572864.0)));
    }

    #[test]
    fn sponsors_go_and_the_rest_moves_up() {
        let segs = json!([{ "start": 100.0, "end": 130.0, "of": 600.4 }, { "start": 0.4, "end": 10.0, "of": 0 }, { "start": 120.0, "end": 140.0 }, { "start": 300.0, "end": 330.0, "of": 540.0 }, { "start": 580.0, "end": 599.5 }]);
        let c = cuts(&segs, 600.0);
        assert_eq!(c, [(0.0, 10.0), (100.0, 140.0), (580.0, 600.0)]);
        assert_eq!([after(5.0, &c), after(50.0, &c), after(120.0, &c), after(200.0, &c), after(600.0, &c)], [0.0, 40.0, 90.0, 150.0, 530.0]);
        assert_eq!(pieces(Path::new("/a/it's.mp4"), &c, 600.0), "ffconcat version 1.0\nfile '/a/it'\\''s.mp4'\ninpoint 10.000\noutpoint 100.000\nfile '/a/it'\\''s.mp4'\ninpoint 140.000\noutpoint 580.000\n");
        assert!(pieces(Path::new("/a"), &c[..2], 600.0).ends_with("inpoint 140.000\n"));
        let a = about(&[("title", "A = b".into())], &json!([{ "start": 0.0, "title": "Intro" }, { "start": 9.8, "title": "One" }, { "start": 140.0, "title": "Two" }]), &c, 600.0);
        assert!(!a.contains("Intro") && a.contains("title=A \\= b\n") && a.contains("START=0\nEND=90000\ntitle=One") && a.contains("START=90000\nEND=530000\ntitle=Two"), "{a}");
        let v = cut_vtt("WEBVTT\n\n00:00:05.000 --> 00:00:09.000\ngone\n\n00:01:39.000 --> 00:01:45.000 align:start\nhalf\n\n03:20.000 --> 03:22.500\nlater", &c);
        assert_eq!(v, "WEBVTT\n\n00:01:29.000 --> 00:01:30.000 align:start\nhalf\n\n00:02:30.000 --> 00:02:32.500\nlater");
    }

    #[test]
    fn is_it_a_file() {
        assert_eq!(kind_of("application/octet-stream", "/x/Movie.MKV").as_deref(), Some("mkv"));
        assert_eq!(kind_of("audio/mpeg; charset=x", "/listen/123").as_deref(), Some("mp3"));
        assert_eq!(kind_of("text/html", "/x/video.mp4"), None);
        assert_eq!(kind_of("application/vnd.apple.mpegurl", "/x.ts"), None);
        assert_eq!(kind_of("application/octet-stream", "/get.php"), None);
    }

    /// Half of it is there, the connection breaks off now and then: the rest comes in, and nothing twice.
    #[tokio::test]
    async fn goes_on_where_it_was() {
        use axum::{extract::State, http::{header, HeaderMap, StatusCode}, response::IntoResponse};
        let data: Arc<Vec<u8>> = Arc::new((0..11_000_003u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect());
        let asked = Arc::new(AtomicU64::new(0));
        async fn give(State((d, asked)): State<(Arc<Vec<u8>>, Arc<AtomicU64>)>, h: HeaderMap) -> axum::response::Response {
            let r = h[header::RANGE].to_str().unwrap().strip_prefix("bytes=").unwrap().split_once('-').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
            let n = asked.fetch_add(1, Relaxed);
            if n % 5 == 3 { return StatusCode::SERVICE_UNAVAILABLE.into_response(); }
            // (every third answer stops halfway)
            let end = if n % 3 == 1 { r.0 + (r.1 - r.0) / 2 } else { r.1 };
            (StatusCode::PARTIAL_CONTENT, d[r.0..=end].to_vec()).into_response()
        }
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/f", l.local_addr().unwrap());
        let r = axum::Router::new().route("/f", axum::routing::get(give)).with_state((data.clone(), asked.clone()));
        tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
        let dir = std::env::temp_dir().join(format!("lumen-fetch-{}", std::process::id()));
        let app = crate::boot(dir.clone(), 0).await.unwrap().0;
        let part = || Part { src: Src::new(&app, &url, "x", None, vec![]), path: dir.join("f"), note: dir.join("f.json"), len: data.len() as u64, key: "k".into() };
        // The second piece is there.
        let mut half = vec![0u8; data.len()];
        half[PIECE as usize..2 * PIECE as usize].copy_from_slice(&data[PIECE as usize..2 * PIECE as usize]);
        half[..1000].copy_from_slice(&data[..1000]);
        std::fs::write(dir.join("f"), &half).unwrap();
        part().write_note(&[1000, PIECE, 0]);
        assert_eq!(part().have(), [1000, PIECE, 0]);
        get_all(&app, 0, &[part()]).await.unwrap();
        assert!(std::fs::read(dir.join("f")).unwrap() == *data, "the same file");
        assert_eq!(part().have(), [PIECE, PIECE, data.len() as u64 - 2 * PIECE]);
        let n = asked.load(Relaxed);
        get_all(&app, 0, &[part()]).await.unwrap();
        assert_eq!(asked.load(Relaxed), n, "nothing left to ask for");
        // Another file under the same name starts from nothing.
        let mut other = part();
        other.key = "other".into();
        assert_eq!(other.have(), [0; 3]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

//! More lines at the same time. Many servers give every connection only so much; a film then comes in several times as fast over
//! several of them, as download managers do it. More isn't always better, and not every server likes it. So: a line is only added
//! while that really makes it faster (`Grow`), one that's refused isn't asked for again, and there are never more than `MOST` to
//! one server. Downloads (fetch.rs) use it, and films from a direct link while you watch (`watch`).
use crate::{clock::Since, App};
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

/// Never more than this many to one server, whatever is going on.
pub const MOST: usize = 16;
/// While watching: enough for the biggest films, and it all has to fit in the memory.
const MOST_WATCHING: usize = 8;

/// What you chose in Settings (0 = as many as helps).
pub fn chosen(app: &App) -> usize { (app.settings.read().lines as usize).min(MOST) }

/// How many lines. `tick` once a second with the speed; it answers how many there should be.
#[derive(Debug)]
pub struct Grow { now: usize, max: usize, at: At, sum: f64, n: u32, waits: u32, looks: u32, good: Option<(usize, f64)>, limit: usize, sorry: u32 }
#[derive(Debug, PartialEq)]
enum At { Measuring, Trying { from: usize, speed: f64 }, Resting(u32) }
impl Grow {
    /// Starts with a few and looks whether more helps.
    pub fn new(start: usize, max: usize) -> Grow { Grow { now: start.min(max).max(1), max: max.max(1), at: At::Measuring, sum: 0.0, n: 0, waits: 45, looks: 4, good: None, limit: max.max(1), sorry: 0 } }
    /// Decides after two seconds instead of three: somebody is waiting for the film.
    pub fn hurry(mut self) -> Grow { self.looks = 3; self.waits = 8; self }
    pub fn trying(&self) -> bool { matches!(self.at, At::Trying { .. }) }
    pub fn fixed(n: usize) -> Grow { Grow::new(n, n) }
    pub fn now(&self) -> usize { self.now }
    fn go(&mut self, now: usize, at: At) { self.now = now; self.at = at; self.sum = 0.0; self.n = 0; }
    pub fn tick(&mut self, speed: f64) -> usize { self.tick_for(speed, f64::MAX) }
    /// `enough`: with this speed there's no use for more.
    pub fn tick_for(&mut self, speed: f64, enough: f64) -> usize {
        if let At::Resting(left) = &mut self.at {
            *left = left.saturating_sub(1);
            if *left == 0 {
                // (turned away a while ago: maybe there's room for one more by now)
                if self.sorry > 0 && self.now == self.max { self.max = (self.max + 1).min(self.limit); }
                self.go(self.now, At::Measuring);
            }
            return self.now;
        }
        self.n += 1;
        // (a new line needs a moment to get going)
        if self.n == 1 { return self.now; }
        self.sum += speed;
        if self.n < self.looks { return self.now; }
        let speed = self.sum / (self.n - 1) as f64;
        if matches!(self.at, At::Trying { speed: before, .. } if speed >= before * 1.12) { self.good = Some((self.now, speed / self.now as f64)); }
        match self.at {
            At::Trying { from, speed: before } if speed < before * 1.12 => {
                // It doesn't help. Later once more: by then it can be different.
                self.waits = (self.waits * 2).min(600);
                self.go(from, At::Resting(self.waits));
            }
            _ if self.now >= self.max || speed <= 0.0 => self.go(self.now, At::Resting(30)),
            _ if speed >= enough => self.go(self.now, At::Measuring),
            _ => {
                let from = self.now;
                // (when it's known how much is needed: right away as many as that takes, not step by step while the film stops)
                let step = if enough < 1e12 { ((enough / (speed / from as f64)).ceil() as usize).clamp(from + 1, MOST) } else { from * 2 };
                self.go(step.min(self.max), At::Trying { from, speed });
            }
        }
        self.now
    }
    /// A line was turned away while `others` work: that's how many the server wants to give.
    pub fn refused(&mut self, others: usize) { self.max = self.max.min(others.max(1)); self.sorry = (self.sorry + 1).min(5); self.go(self.now.min(self.max), At::Resting(40 << self.sorry)); }
}

/// Servers where more lines helped: how many, and how much each of them gave. The next film from there starts that way.
static HELPED: Mutex<Option<HashMap<String, (usize, f64)>>> = Mutex::new(None);
pub fn helped(host: &str, g: &Grow) {
    let mut h = HELPED.lock();
    let h = h.get_or_insert_with(HashMap::new);
    if h.len() > 200 { h.clear(); }
    // (turned away: never start with more than it wants to give)
    if let Some((n, per)) = g.good { h.insert(host.into(), (n.min(g.max), per)); } else if let Some(x) = h.get_mut(host) { x.0 = x.0.min(g.max); }
}
/// How many to start with: `few`, or what helped before. `need`: no more than it takes for so much a second.
pub fn start_with(host: &str, few: usize, need: f64) -> usize {
    match HELPED.lock().as_ref().and_then(|h| h.get(host)) { Some((n, per)) => (*n).min((need / per.max(1.0)).ceil().clamp(1.0, MOST as f64) as usize).max(few), None => few }
}

/// How many lines there are to every server, of everything together.
static BUSY: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
pub struct Line(String);
impl Line {
    /// `must`: the first one is always allowed.
    pub fn open(host: &str, must: bool) -> Option<Line> {
        let mut b = BUSY.lock();
        let n = b.get_or_insert_with(HashMap::new).entry(host.to_string()).or_default();
        if !must && *n >= MOST { return None; }
        *n += 1;
        Some(Line(host.to_string()))
    }
}
impl Drop for Line { fn drop(&mut self) { let mut b = BUSY.lock(); if let Some(m) = b.as_mut() { if let Some(n) = m.get_mut(&self.0) { *n -= 1; if *n == 0 { m.remove(&self.0); } } } } }

/// The server says there are too many of them (or nothing but no).
pub fn turned_away(code: u16) -> bool { matches!(code, 401 | 403 | 404 | 410 | 416 | 420 | 429 | 503 | 509) }
/// It'll keep saying that.
pub fn final_no(code: u16) -> bool { matches!(code, 401 | 403 | 404 | 410 | 416) }

/// Where a link really leads, and what may be told there: a key for the first server isn't for another one.
pub fn after_moving(from: &str, to: &reqwest::Url, headers: &[(String, String)]) -> Vec<(String, String)> {
    let same = reqwest::Url::parse(from).is_ok_and(|f| f.host_str() == to.host_str() && f.port_or_known_default() == to.port_or_known_default() && !(f.scheme() == "https" && to.scheme() == "http"));
    headers.iter().filter(|(k, _)| same || !["authorization", "cookie", "cookie2", "proxy-authorization", "www-authenticate"].contains(&k.to_lowercase().as_str())).cloned().collect()
}
pub fn total_of(r: &reqwest::Response) -> Option<u64> { r.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit('/').next()).and_then(|t| t.trim().parse().ok()).filter(|t| *t > 0) }

// ------------------------------------------------------------------ watching

/// Something you watch over these lines is coming in right now: a download leaves it the room.
static LAST: Mutex<Option<Since>> = Mutex::new(None);
pub fn watching() -> bool { LAST.lock().is_some_and(|t| t.elapsed() < Duration::from_secs(5)) }

/// A film the player reads through Lumen. `item`: in the library.
struct Film { url: String, headers: Vec<(String, String)>, item: i64, max: usize, made: Since, moved: Option<(String, Vec<(String, String)>)>, lines: usize }
static FILMS: Mutex<Option<HashMap<String, Film>>> = Mutex::new(None);

/// An address on this phone for a direct link, for the player. None: with one line there's nothing to gain, or it's a list of
/// small files (the player gets those itself).
pub fn watch(app: &App, url: &str, headers: &Value, item: i64) -> Option<String> {
    let max = match chosen(app) { 0 => MOST_WATCHING, n => n.min(MOST_WATCHING) };
    let path = reqwest::Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?.path().to_lowercase();
    if max < 2 || path.ends_with(".m3u8") || path.ends_with(".mpd") || path.ends_with(".m3u") { return None; }
    let headers = headers.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
    let token = crate::yt::token();
    let mut f = FILMS.lock();
    let f = f.get_or_insert_with(HashMap::new);
    f.retain(|_, x| x.made.elapsed() < Duration::from_secs(12 * 3600));
    f.insert(token.clone(), Film { url: url.into(), headers, item, max, made: Since::now(), moved: None, lines: 1 });
    Some(app.here(&format!("/stream/film/{token}")))
}
/// Over how many lines the film at this address comes in (for the player's details). 0: not one of these.
pub fn used(url: &str) -> usize { FILMS.lock().as_ref().and_then(|f| f.get(url.rsplit('/').next().unwrap_or(""))).map_or(0, |f| f.lines) }

/// How many bytes a second it takes: the film in the time it lasts, and a good deal more for the busy scenes and to get ahead.
/// (How long it is, the player only tells after a few seconds: until then it's guessed.)
fn needed(app: &App, item: i64, total: u64) -> f64 {
    let it = app.db.item(item);
    let long = it.as_ref().and_then(|i| i.duration).filter(|d| *d > 60.0).unwrap_or(if it.is_some_and(|i| i.meta_type.as_deref() == Some("movie")) { 6000.0 } else { 1800.0 });
    total as f64 / long * 2.5
}

/// So long without anything: a tunnel is over by then, and the player itself doesn't wait longer than a minute.
const PATIENCE: Duration = Duration::from_secs(52);

/// One piece of a film for the player, fetched ahead.
struct Piece { rx: tokio::sync::mpsc::UnboundedReceiver<Result<bytes::Bytes, ()>>, task: tokio::task::JoinHandle<()>, done: std::sync::Arc<std::sync::atomic::AtomicBool>, flows: std::sync::Arc<std::sync::atomic::AtomicBool> }
impl Drop for Piece { fn drop(&mut self) { self.task.abort(); } }

const PIECE: u64 = 2 << 20;
/// What everything about one reading needs.
#[derive(Clone)]
struct From { app: App, token: String, got: std::sync::Arc<std::sync::atomic::AtomicU64>, refused: std::sync::Arc<std::sync::atomic::AtomicBool> }
impl From {
    /// Where to ask: where the link led to the last time, else the link itself.
    fn at(&self) -> Option<(String, Vec<(String, String)>, bool)> { let f = FILMS.lock(); let f = f.as_ref()?.get(&self.token)?; Some(match &f.moved { Some((u, h)) => (u.clone(), h.clone(), true), None => (f.url.clone(), f.headers.clone(), false) }) }
    fn film<R>(&self, x: impl FnOnce(&mut Film) -> R) -> Option<R> { FILMS.lock().as_mut()?.get_mut(&self.token).map(x) }
    async fn ask(&self, from: u64, to: Option<u64>) -> Result<reqwest::Response, String> {
        loop {
            let (url, headers, moved) = self.at().ok_or("closed")?;
            let mut r = crate::again::AsItIs::as_it_is(self.app.http.get(&url).timeout(Duration::from_secs(12 * 3600))).header("Range", format!("bytes={from}-{}", to.map(|t| t.to_string()).unwrap_or_default()));
            if !headers.iter().any(|h| h.0.eq_ignore_ascii_case("user-agent")) { r = r.header("User-Agent", "Mozilla/5.0 (Linux; Android 14) Lumen"); }
            for (k, v) in &headers { r = r.header(k, v); }
            let r = tokio::time::timeout(Duration::from_secs(25), r.send()).await.map_err(|_| "no answer".to_string())?.map_err(|e| e.without_url().to_string())?;
            if r.status().is_success() {
                if !moved && r.url().as_str() != url { let h = after_moving(&url, r.url(), &headers); let u = r.url().to_string(); self.film(|f| f.moved = Some((u, h))); }
                return Ok(r);
            }
            // Where it led to doesn't work any more: the link itself may lead somewhere else by now.
            if moved && final_no(r.status().as_u16()) { self.film(|f| f.moved = None); continue; }
            return Err(format!("{}", r.status().as_u16()));
        }
    }
    /// Fetches `from..=to` in the background. A line that breaks off goes on where it was.
    fn piece(&self, from: u64, to: u64) -> Piece {
        use std::sync::atomic::Ordering::Relaxed;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let (done, flows) = (std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let (me, over, flow) = (self.clone(), done.clone(), flows.clone());
        let task = tokio::spawn(async move {
            let (mut pos, mut tries, mut seen, mut firm) = (from, 0u32, Since::now(), 0);
            while pos <= to {
                match me.ask(pos, Some(to)).await {
                    Ok(mut r) if r.status().as_u16() == 206 || pos == 0 => {
                        let before = pos;
                                                while let Ok(Ok(Some(b))) = tokio::time::timeout(Duration::from_secs(20), r.chunk()).await {
                            let b = b.slice(..b.len().min((to + 1 - pos) as usize));
                            pos += b.len() as u64;
                            flow.store(true, Relaxed);
                            seen = Since::now();
                            me.got.fetch_add(b.len() as u64, Relaxed);
                            if tx.send(Ok(b)).is_err() { return; }
                            if pos > to { break; }
                        }
                        if pos > before { tries = 0; } else { tries += 1; }
                    }
                    Ok(_) => { tries += 1; }
                    Err(e) => {
                        tries += 1;
                        if e.parse().is_ok_and(final_no) { firm += 1; }
                        // (once can be a line of before that the server is still counting)
                        if tries > 1 && e.parse().is_ok_and(turned_away) { me.refused.store(true, Relaxed); }
                    }
                }
                if pos <= to { flow.store(false, Relaxed); }
                if pos <= to && tries > 0 {
                    if firm > 6 || seen.elapsed() > PATIENCE { let _ = tx.send(Err(())); return; }
                    tokio::time::sleep(Duration::from_millis((250u64 << tries.min(6)).min(4000))).await;
                }
            }
            over.store(true, Relaxed);
        });
        Piece { rx, task, done, flows }
    }
}

/// The player reads a film. As long as one line is enough, that's all there is: the same as when the player does it itself. When it
/// has to wait for a film that comes in too slowly, more are added, each with a piece of its own ahead of the last.
/// Whatever is odd (a list, a page, a server that can't give parts, one that refuses): the player is sent to the link itself.
pub async fn serve(app: &App, token: &str, range: Option<&str>) -> axum::response::Response {
    use axum::http::{header, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    use std::sync::atomic::Ordering::Relaxed;
    let Some((url, item, max, before)) = FILMS.lock().as_ref().and_then(|f| f.get(token)).map(|f| (f.url.clone(), f.item, f.max, f.lines)) else { return StatusCode::NOT_FOUND.into_response() };
    let itself = || { let mut r = StatusCode::TEMPORARY_REDIRECT.into_response(); if let Ok(v) = HeaderValue::from_str(&reqwest::Url::parse(&url).map(String::from).unwrap_or_default()) { r.headers_mut().insert(header::LOCATION, v); } r };
    let from = From { app: app.clone(), token: token.into(), got: Default::default(), refused: Default::default() };
    // "bytes=5-" and "bytes=5-9"; the last so many bytes are asked rarely, and the server can do that itself.
    let (start, till) = match range.and_then(|r| r.strip_prefix("bytes=")) {
        None => (0, None),
        Some(r) => match r.split(',').next().and_then(|r| r.split_once('-')).map(|(a, b)| (a.trim().parse::<u64>().ok(), b.trim())) { Some((Some(a), b)) => (a, b.parse::<u64>().ok()), _ => return itself() },
    };
    // (after a jump the server can still be counting the lines of before)
    let mut tries = 0;
    let mut first = match loop {
        match from.ask(start, None).await {
            Err(e) if tries < 6 && e.parse().is_ok_and(|c: u16| matches!(c, 420 | 429 | 503 | 509) || before > 1 && c == 403) => { tries += 1; tokio::time::sleep(Duration::from_millis((150u64 << tries).min(2500))).await; }
            r => break r,
        }
    } {
        Ok(r) => r,
        Err(e) if e == "416" => return StatusCode::RANGE_NOT_SATISFIABLE.into_response(),
        Err(e) => { eprintln!("film: the player gets it itself ({e})"); return itself(); }
    };
    let Some(total) = total_of(&first).filter(|_| first.status().as_u16() == 206) else { eprintln!("film: no parts, the player gets it itself"); return itself(); };
    let mime = first.headers().get(header::CONTENT_TYPE).cloned().unwrap_or(HeaderValue::from_static("application/octet-stream"));
    let kind = mime.to_str().unwrap_or("").to_lowercase();
    if kind.contains("mpegurl") || kind.contains("dash+xml") || kind.starts_with("text/") { return itself(); }
    let begin = match tokio::time::timeout(Duration::from_secs(25), first.chunk()).await { Ok(Ok(Some(b))) => b, _ => return itself() };
    if start == 0 { let b = begin.trim_ascii_start(); if b.starts_with(b"#EXTM3U") || b.starts_with(b"<") { return itself(); } }
    let end = till.unwrap_or(u64::MAX).min(total - 1);
    if start > end { return StatusCode::RANGE_NOT_SATISFIABLE.into_response(); }

    let (mut tx, rx) = tokio::io::duplex(1 << 20);
    let host = first.url().host_str().unwrap_or("").to_string();
    tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        let one = Line::open(&host, true);
        let mut lines: Vec<Line> = vec![]; // the ones that were added
        let mut grow = Grow::new(start_with(&host, before, needed(&from.app, item, total)), max).hurry(); // (after a jump: as many as before)
        let mut pos = start;                  // the next byte for the player
        let mut cut = end + 1;                // up to where the first line goes
        let mut ahead: VecDeque<Piece> = VecDeque::new();
        let mut next = 0u64;                  // where the next piece starts
        let mut line = Some(first);
        let mut have = Some(begin);
        let (mut waited, mut since) = (Duration::ZERO, Since::now());
        let (mut empty, mut seen, mut firm) = (0u32, Since::now(), 0);
        let (mut last, mut grew, begun, mut lowered) = (0.0f64, false, Since::now(), None::<Since>);
        let mut flowed = [0usize; 3]; // over how many lines something came in, in the last three seconds
        loop {
            if pos > end { break; }
            // One thing to give to the player.
            let t = std::time::Instant::now();
            let b: bytes::Bytes = if let Some(b) = have.take() { b } else if let Some(r) = &mut line {
                match tokio::time::timeout(Duration::from_secs(20), r.chunk()).await {
                    Ok(Ok(Some(b))) => { (empty, seen) = (0, Since::now()); from.got.fetch_add(b.len() as u64, Relaxed); b }
                    _ => {
                        // Broke off (or paused for so long that the server hung up): on from here.
                        empty += 1;
                        if empty == 1 { seen = Since::now(); } // (paused for an hour isn't an hour without internet)
                        if firm > 5 || seen.elapsed() > PATIENCE { break; }
                        if empty > 1 { tokio::time::sleep(Duration::from_millis((300u64 << empty.min(5)).min(4000))).await; }
                        match from.ask(pos, Some(cut - 1)).await { Ok(r) if r.status().as_u16() == 206 || pos == 0 => line = Some(r), Err(e) if e.parse().is_ok_and(final_no) => firm += 1, _ => {} }
                        waited += t.elapsed();
                        continue;
                    }
                }
            } else {
                let Some(p) = ahead.front_mut() else {
                    // (nothing ahead any more: as with one line)
                    if next > end { break; }
                    ahead.push_back(from.piece(next, (next + PIECE - 1).min(end))); next += PIECE; continue;
                };
                match p.rx.recv().await { Some(Ok(b)) => b, Some(Err(())) => break, None => { ahead.pop_front(); continue; } }
            };
            waited += t.elapsed();
            *LAST.lock() = Some(Since::now());
            let b = b.slice(..b.len().min((end + 1 - pos) as usize).min(if line.is_some() { (cut - pos) as usize } else { usize::MAX }));
            if tx.write_all(&b).await.is_err() { return; } // the player stopped reading
            pos += b.len() as u64;
            if line.is_some() && pos >= cut { line = None; }

            let n = ahead.iter().filter(|p| !p.done.load(Relaxed) && p.flows.load(Relaxed)).count() + line.is_some() as usize;
            flowed[0] = flowed[0].max(n);
            // Is it enough? Looked at every second.
            let gone = since.elapsed();
            if gone >= Duration::from_secs(1) {
                let speed = from.got.swap(0, Relaxed) as f64 / gone.as_secs_f64();
                let hungry = waited > gone / 2;
                (waited, since) = (Duration::ZERO, Since::now());
                if from.refused.swap(false, Relaxed) && lowered.is_none_or(|l| l.elapsed() > Duration::from_secs(6)) {
                    // As many as something came in over just now. (The others keep trying: soon there's a place for them.)
                    let n = flowed.iter().copied().max().unwrap_or(1).clamp(1, grow.now());
                    grow.refused(n); helped(&host, &grow); lowered = Some(Since::now());
                    from.film(|f| f.max = n);
                    eprintln!("film: no more than {n} lines here");
                }
                else if let Some(need) = hungry.then(|| needed(&from.app, item, total)).filter(|n| speed < *n || grow.trying()) {
                    let was = grow.now();
                    let n = grow.tick_for(speed, need);
                    helped(&host, &grow);
                    if n != was { grew = true; eprintln!("film: {n} lines ({:.1} of {:.1} MB/s)", speed / 1e6, need / 1e6); }
                }
                let n = grow.now();
                from.film(|f| f.lines = n);
                last = speed;
                flowed = [0, flowed[0], flowed[1]];
            }
            // More than one for the first time: the line there is goes on for about three seconds, the others start from there.
            // (Not for the few bytes a player reads here and there to see what is in it.)
            if cut > end && grow.now() > 1 && !grew && (pos - start >= 1 << 18 || begun.elapsed() > Duration::from_millis(700)) {
                // It took more the last time. This time as well?
                if (pos - start) as f64 / begun.elapsed().as_secs_f64().max(0.001) >= needed(&from.app, item, total) { grow = Grow::new(1, max).hurry(); from.film(|f| f.lines = 1); } else { grew = true; }
            }
            if cut > end && grow.now() > 1 && grew { cut = (pos + ((last * 3.0) as u64).clamp(PIECE / 4, 8 * PIECE)).min(end + 1); next = cut; }
            // Pieces for the lines there are: never more than twice as many as there are lines (that's what's in the memory).
            if cut <= end {
                let want = grow.now();
                loop {
                    let busy = ahead.iter().filter(|p| !p.done.load(Relaxed)).count() + line.is_some() as usize;
                    if next > end || busy >= want || ahead.len() >= want * 2 { break; }
                    if lines.len() < busy { match Line::open(&host, false) { Some(l) => lines.push(l), None => break } }
                    ahead.push_back(from.piece(next, (next + PIECE - 1).min(end))); next += PIECE;
                }
                lines.truncate(want.max(1) - 1);
            }
        }
        let _ = tx.shutdown().await;
        drop(one);
    });
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::with_capacity(rx, 256 * 1024));
    let mut r = axum::response::Response::new(body);
    *r.status_mut() = if range.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, mime);
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&(end - start + 1).to_string()) { h.insert(header::CONTENT_LENGTH, v); }
    if range.is_some() { if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) { h.insert(header::CONTENT_RANGE, v); } }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A server that gives `line` a line and `all` together; how many lines there are in the end, and the most there were.
    fn play(mut g: Grow, line: f64, all: f64, enough: f64, seconds: usize) -> (usize, usize) { let mut top = g.now(); for _ in 0..seconds { let s = (g.now() as f64 * line).min(all); top = top.max(g.tick_for(s, enough)); } (g.now(), top) }
    #[test]
    fn as_many_as_help() {
        let big = f64::MAX;
        assert_eq!(play(Grow::new(4, 16), 1e6, 1e9, big, 20), (16, 16));            // so much a line: all of them
        assert_eq!(play(Grow::new(4, 16), 1e7, 1.2e7, big, 60), (4, 8));            // your internet is full: it was only tried
        assert_eq!(play(Grow::new(4, 16), 1e6, 7e6, big, 60), (8, 16));             // up to eight helped
        assert_eq!(play(Grow::fixed(6), 1e6, 1e9, big, 60), (6, 6));                // chosen
        assert_eq!(play(Grow::new(4, 2), 1e6, 1e9, big, 60), (2, 2));
        assert_eq!(play(Grow::new(1, 8).hurry(), 1e6, 1e9, 1.5e6, 60), (2, 2));     // a film: until it's enough
        assert_eq!(play(Grow::new(1, 8).hurry(), 3e6, 1e9, 1.5e6, 60), (1, 1));
        assert_eq!(play(Grow::new(1, 8).hurry(), 7e5, 1e9, 2.9e6, 4), (5, 5));      // five at once, after two seconds
        assert_eq!(play(Grow::new(4, 16), 0.0, 0.0, big, 60), (4, 4));              // nothing comes in at all: not more of that
    }
    #[test]
    fn turned_away_stays_away() {
        let mut g = Grow::new(4, 16);
        while g.now() < 16 { let n = g.now() as f64; g.tick(n * 1e6); }
        g.refused(5); assert_eq!(g.now(), 5);
        for _ in 0..79 { assert_eq!(g.tick(5e6), 5); }
        for _ in 0..5 { g.tick(5e6); } assert_eq!(g.now(), 6);   // much later one more, very carefully
        g.refused(5); for _ in 0..159 { assert_eq!(g.tick(5e6), 5); }
        let mut g = Grow::new(4, 16); g.refused(0); assert_eq!(g.now(), 1);
    }
    #[test]
    fn remembers_what_helped() {
        let mut g = Grow::new(4, 16);
        assert_eq!(start_with("c.test", 4, f64::MAX), 4);
        for _ in 0..30 { let n = g.now() as f64; g.tick((n * 1e6).min(8.5e6)); helped("c.test", &g); }
        assert_eq!(start_with("c.test", 4, f64::MAX), 8);   // eight helped, sixteen didn't
        assert_eq!((start_with("c.test", 1, 2.5e6), start_with("c.test", 1, 0.5e6), start_with("d.test", 1, 9e9)), (3, 1, 1)); // a film: as many as it takes
        g.refused(3); helped("c.test", &g); assert_eq!(start_with("c.test", 1, f64::MAX), 3);
    }
    #[test]
    fn never_too_many() {
        let host = "a.test";
        let l: Vec<Line> = (0..40).filter_map(|_| Line::open(host, false)).collect();
        assert_eq!(l.len(), MOST); assert!(Line::open(host, true).is_some() && Line::open("b.test", false).is_some() && Line::open(host, false).is_none());
        drop(l); assert!(Line::open(host, false).is_some()); assert!(!BUSY.lock().as_ref().unwrap().contains_key(host));
    }
    #[test]
    fn keys_stay_where_they_belong() {
        let h = vec![("Authorization".to_string(), "x".to_string()), ("Referer".into(), "y".into()), ("cookie".into(), "z".into())];
        let u = |t: &str| reqwest::Url::parse(t).unwrap();
        assert_eq!(after_moving("https://a.test/1", &u("https://a.test/2"), &h).len(), 3);
        for to in ["https://b.test/1", "http://a.test/1", "https://a.test:444/1"] { assert_eq!(after_moving("https://a.test/1", &u(to), &h), vec![("Referer".to_string(), "y".to_string())], "{to}"); }
    }
}

//! The door on the Wi-Fi through which one TV gets one video: addresses nobody can guess, open to that TV only, and only while it plays.
use super::make::Recipe;
use crate::App;
use anyhow::{anyhow, Result};
use axum::{body::Body, extract::{ConnectInfo, Path, State}, http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode}, response::{IntoResponse, Response}, routing::any, Router};
use parking_lot::Mutex;
use std::{collections::HashMap, net::{IpAddr, SocketAddr}, path::PathBuf, sync::Arc};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

pub enum What {
    /// A file on the phone.
    File(PathBuf, String),
    /// Something on the internet, or a torrent that's coming in: the phone fetches it and passes it on.
    Web { url: String, headers: Vec<(String, String)>, mime: String },
    /// Made by ffmpeg while it plays.
    Live(Recipe),
    /// Subtitles.
    Text(String, &'static str),
    Picture(Vec<u8>, String),
}

type Shares = Arc<Mutex<HashMap<String, Arc<What>>>>;

pub struct Door { at: SocketAddr, shares: Shares, run: tokio::task::JoinHandle<()>, dlna: Arc<std::sync::atomic::AtomicBool>, captions: Arc<Mutex<String>> }
impl Drop for Door { fn drop(&mut self) { self.run.abort(); } }

#[derive(Clone)]
struct Inside { app: App, shares: Shares, guest: IpAddr, dlna: Arc<std::sync::atomic::AtomicBool>, captions: Arc<Mutex<String>> }

fn secret() -> String { let mut b = [0u8; 18]; let _ = getrandom::fill(&mut b); b.iter().map(|b| format!("{b:02x}")).collect() }

impl Door {
    pub async fn open(app: &App, guest: SocketAddr, dlna: bool) -> Result<Door> {
        // The phone's address on the way to that TV.
        let probe = tokio::net::UdpSocket::bind(("0.0.0.0", 0)).await?;
        probe.connect(guest).await.map_err(|_| anyhow!("Your phone isn't on the same Wi-Fi any more"))?;
        let here = probe.local_addr()?.ip();
        let l = tokio::net::TcpListener::bind((here, 0)).await?;
        let at = l.local_addr()?;
        let (shares, dlna, captions): (Shares, _, _) = (Default::default(), Arc::new(std::sync::atomic::AtomicBool::new(dlna)), Arc::new(Mutex::new(String::new())));
        let inside = Inside { app: app.clone(), shares: shares.clone(), guest: guest.ip(), dlna: dlna.clone(), captions: captions.clone() };
        let r = Router::new().route("/{token}/{name}", any(answer)).with_state(inside);
        let run = tokio::spawn(async move { let _ = axum::serve(l, r.into_make_service_with_connect_info::<SocketAddr>()).await; });
        Ok(Door { at, shares, run, dlna, captions })
    }

    /// An address for it. What was shared before stops working, except `keep`.
    pub fn share(&self, what: What, name: &str) -> String {
        let token = secret();
        self.shares.lock().insert(token.clone(), Arc::new(what));
        format!("http://{}/{token}/{name}", self.at)
    }
    pub fn clear(&self) { self.shares.lock().clear(); self.captions.lock().clear(); }
    /// Samsung's TVs ask for the subtitles' address together with the video.
    pub fn captions(&self, url: &str) { *self.captions.lock() = url.to_string(); let _ = &self.dlna; }
}

const FLAGS: &str = "01700000000000000000000000000000";
/// How DLNA says what can be done with it: jumping to a place (OP=01) only in what isn't being made on the way.
pub fn features(live: bool) -> String { format!("DLNA.ORG_OP={};DLNA.ORG_CI={};DLNA.ORG_FLAGS={FLAGS}", if live { "00" } else { "01" }, live as u8) }

async fn answer(State(s): State<Inside>, ConnectInfo(who): ConnectInfo<SocketAddr>, Path((token, _name)): Path<(String, String)>, method: Method, h: HeaderMap) -> Response {
    if who.ip() != s.guest { return StatusCode::NOT_FOUND.into_response(); }
    let Some(what) = s.shares.lock().get(&token).cloned() else { return StatusCode::NOT_FOUND.into_response() };
    let mut r = match method {
        Method::OPTIONS => StatusCode::NO_CONTENT.into_response(),
        Method::GET | Method::HEAD => give(&s.app, &what, method == Method::HEAD, &h).await.unwrap_or_else(|e| { eprintln!("cast: {}", crate::words::once(&e.to_string())); StatusCode::BAD_GATEWAY.into_response() }),
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    let out = r.headers_mut();
    let mut set = |k: &'static str, v: &str| if let Ok(v) = HeaderValue::from_str(v) { out.insert(HeaderName::from_static(k), v); };
    // (a Chromecast plays it in a web page of its own, which has to be allowed)
    set("access-control-allow-origin", "*");
    set("access-control-allow-headers", "Content-Type, Accept-Encoding, Range");
    set("access-control-expose-headers", "Content-Length, Content-Range, Accept-Ranges");
    set("access-control-allow-methods", "GET, HEAD, OPTIONS");
    set("cache-control", "no-store");
    if s.dlna.load(std::sync::atomic::Ordering::Relaxed) {
        let text = matches!(*what, What::Text(..) | What::Picture(..));
        set("transfermode.dlna.org", if text { "Interactive" } else { "Streaming" });
        if !text {
            set("contentfeatures.dlna.org", &features(matches!(*what, What::Live(_))));
            let c = s.captions.lock().clone();
            if !c.is_empty() && h.contains_key("getcaptioninfo.sec") { set("captioninfo.sec", &c); }
        }
    }
    r
}

/// "bytes=100-", "bytes=100-199", "bytes=-50" of something `size` big.
fn range(h: &HeaderMap, size: u64) -> Option<(u64, u64)> {
    let r = h.get(header::RANGE)?.to_str().ok()?.strip_prefix("bytes=")?;
    let (a, b) = r.split(',').next()?.trim().split_once('-')?;
    let (from, to) = match (a.parse::<u64>().ok(), b.parse::<u64>().ok()) {
        (Some(a), b) => (a, b.unwrap_or(u64::MAX).min(size.saturating_sub(1))),
        (None, Some(last)) => (size.saturating_sub(last), size.saturating_sub(1)),
        _ => return None,
    };
    (from <= to && from < size).then_some((from, to))
}

async fn give(app: &App, what: &What, head: bool, h: &HeaderMap) -> Result<Response> {
    Ok(match what {
        What::Text(t, mime) => ([(header::CONTENT_TYPE, *mime)], t.clone()).into_response(),
        What::Picture(b, mime) => ([(header::CONTENT_TYPE, mime.as_str())], b.clone()).into_response(),
        What::File(p, mime) => {
            let mut f = tokio::fs::File::open(p).await?;
            let size = f.metadata().await?.len();
            let part = range(h, size);
            if h.contains_key(header::RANGE) && part.is_none() { return Ok((StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{size}"))]).into_response()); }
            let (from, to) = part.unwrap_or((0, size.saturating_sub(1)));
            let long = if size == 0 { 0 } else { to - from + 1 };
            let mut r = Response::builder().status(if part.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
                .header(header::CONTENT_TYPE, mime).header(header::ACCEPT_RANGES, "bytes").header(header::CONTENT_LENGTH, long);
            if part.is_some() { r = r.header(header::CONTENT_RANGE, format!("bytes {from}-{to}/{size}")); }
            if head { return Ok(r.body(Body::empty())?); }
            f.seek(std::io::SeekFrom::Start(from)).await?;
            r.body(Body::from_stream(ReaderStream::with_capacity(f.take(long), 256 * 1024)))?
        }
        What::Web { url, headers, mime } => {
            // (asked for as a part always, so the answer says how big it is and that jumping works)
            let mut q = crate::again::AsItIs::as_it_is(app.http.get(url)).header(header::RANGE, h.get(header::RANGE).cloned().unwrap_or(HeaderValue::from_static("bytes=0-")));
            for (k, v) in headers { q = q.header(k.as_str(), v.as_str()); }
            let a = q.send().await?;
            let whole = !h.contains_key(header::RANGE) && a.status() == StatusCode::PARTIAL_CONTENT;
            let mut r = Response::builder().status(if whole { StatusCode::OK } else { a.status() }).header(header::CONTENT_TYPE, mime).header(header::ACCEPT_RANGES, "bytes");
            for k in [header::CONTENT_LENGTH, header::CONTENT_RANGE] { if whole && k == header::CONTENT_RANGE { continue; } if let Some(v) = a.headers().get(&k) { r = r.header(k, v); } }
            if head { return Ok(r.body(Body::empty())?); }
            r.body(Body::from_stream(futures::stream::try_unfold(a, |mut a| async move { Ok::<_, reqwest::Error>(a.chunk().await?.map(|b| (b, a))) })))?
        }
        What::Live(recipe) => {
            let r = Response::builder().status(StatusCode::OK).header(header::CONTENT_TYPE, recipe.mime()).header(header::ACCEPT_RANGES, "none");
            if head { return Ok(r.body(Body::empty())?); }
            let mut child = recipe.command(app).spawn().map_err(|e| anyhow!("Couldn't start ffmpeg: {e}"))?;
            let out = child.stdout.take().ok_or_else(|| anyhow!("ffmpeg gives nothing"))?;
            // (the TV hangs up, the stream goes, and ffmpeg with it)
            let s = futures::StreamExt::map(ReaderStream::with_capacity(out, 64 * 1024), move |b| { let _ = &child; b });
            r.body(Body::from_stream(s))?
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges() {
        let r = |v: &str| { let mut h = HeaderMap::new(); h.insert(header::RANGE, v.parse().unwrap()); range(&h, 1000) };
        assert_eq!(r("bytes=0-"), Some((0, 999)));
        assert_eq!(r("bytes=100-199"), Some((100, 199)));
        assert_eq!(r("bytes=990-5000"), Some((990, 999)));
        assert_eq!(r("bytes=-100"), Some((900, 999)));
        assert_eq!(r("bytes=1000-"), None);
        assert_eq!(r("bytes=5-2"), None);
        assert_eq!(range(&HeaderMap::new(), 1000), None);
    }
}

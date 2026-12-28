//! A connection that breaks off before there's an answer (in a tunnel, from Wi-Fi to mobile data): asked again right away, so you
//! don't notice. Only for questions; nothing is sent twice that changes something. A slow answer isn't asked for again: that would
//! only take longer.
use reqwest::{RequestBuilder, Response};
use std::time::Duration;

const WAITS: [u64; 3] = [120, 400, 1200];

/// Broken off, or no connection made. (Not: too slow, or an answer Lumen doesn't like.)
pub fn broke_off(e: &reqwest::Error) -> bool { !e.is_timeout() && !e.is_builder() && !e.is_redirect() && (e.is_connect() || e.is_request()) }

/// Why no site can be reached that should be there: the reason lies on this side. (The words an error ends up with only say that
/// it didn't work.)
static WHY: parking_lot::Mutex<Option<(std::time::Instant, &'static str)>> = parking_lot::const_mutex(None);
const DATE: &str = "The site's safety certificate isn't valid on your phone's date. Is the date right? Look in Android's settings, under Date and time";
const TRUST: &str = "The site's safety certificate isn't right, so Lumen doesn't trust it. A Wi-Fi that wants you to sign in first can do this too: open any page in your browser";
pub fn reason(e: &str) -> Option<&'static str> {
    let l = e.to_lowercase();
    if !l.contains("certificate") { return None; }
    Some(if ["expired", "notvalidyet", "not valid yet", "verification time"].iter().any(|x| l.contains(x)) { DATE } else { TRUST })
}
fn note(e: &reqwest::Error) {
    let (mut all, mut at) = (String::new(), std::error::Error::source(e));
    while let Some(s) = at { all += &format!("{s} "); at = s.source(); }
    *WHY.lock() = reason(&all).map(|r| (std::time::Instant::now(), r));
}
pub fn why() -> Option<&'static str> { WHY.lock().filter(|w| w.0.elapsed() < Duration::from_secs(8)).map(|w| w.1) }

/// An answer of somebody else's server, but no more of it than makes sense. One that never stops talking (broken, or on purpose)
/// would fill the phone's memory until Android closes Lumen.
pub trait UpTo {
    fn up_to(self, max: usize) -> impl std::future::Future<Output = anyhow::Result<Vec<u8>>> + Send;
    /// In the letters the server says it's in.
    fn text_up_to(self, max: usize) -> impl std::future::Future<Output = anyhow::Result<String>> + Send;
    fn json_up_to(self, max: usize) -> impl std::future::Future<Output = anyhow::Result<serde_json::Value>> + Send;
}
impl UpTo for Response {
    async fn up_to(mut self, max: usize) -> anyhow::Result<Vec<u8>> {
        let host = self.url().host_str().unwrap_or("The site").to_string();
        let much = || anyhow::anyhow!("{host} sends far more than it should, so Lumen stopped");
        if self.content_length().is_some_and(|n| n > max as u64) { return Err(much()); }
        let mut b = Vec::with_capacity(self.content_length().unwrap_or(0) as usize);
        while let Some(x) = self.chunk().await? { if b.len() + x.len() > max { return Err(much()); } b.extend_from_slice(&x); }
        Ok(b)
    }
    async fn text_up_to(self, max: usize) -> anyhow::Result<String> {
        let kind = self.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
        let letters = kind.split("charset=").nth(1).map(|c| c.split(';').next().unwrap_or(c).trim().trim_matches('"').to_string()).and_then(|c| encoding_rs::Encoding::for_label(c.as_bytes())).unwrap_or(encoding_rs::UTF_8);
        Ok(letters.decode(&self.up_to(max).await?).0.into_owned())
    }
    async fn json_up_to(self, max: usize) -> anyhow::Result<serde_json::Value> { Ok(serde_json::from_slice(&self.up_to(max).await?)?) }
}

/// The time, by the clock of the one that answers. (Not one in the house: its clock can be wrong as well.)
fn said(r: &reqwest::Result<Response>) {
    let Ok(r) = r else { return };
    if r.url().scheme() != "https" { return; }
    let h = |n: &str| r.headers().get(n).and_then(|v| v.to_str().ok()).unwrap_or("");
    crate::clock::told(h("date"), h("age"));
}
/// Pages and lists come packed (a page of YouTube is then a sixth of the size). A file comes as it is, or how much of it there
/// is can't be told.
pub trait AsItIs { fn as_it_is(self) -> Self; }
impl AsItIs for RequestBuilder { fn as_it_is(self) -> Self { self.header("Accept-Encoding", "identity") } }

/// Sites that couldn't be reached a moment ago, after all the tries: for a while they're asked only once. (An add-on that's down
/// made everything that asks all of them wait almost two seconds, every time.)
static DOWN: parking_lot::Mutex<Vec<(String, std::time::Instant)>> = parking_lot::Mutex::new(vec![]);
const REST: Duration = Duration::from_secs(20);
fn is_down(host: &str) -> bool { let mut d = DOWN.lock(); d.retain(|x| x.1.elapsed() < REST); d.iter().any(|x| x.0 == host) }
fn went(host: &str, down: bool) { let mut d = DOWN.lock(); d.retain(|x| x.0 != host); if down && !host.is_empty() { d.push((host.into(), std::time::Instant::now())); } }

pub trait Again { fn again(self) -> impl std::future::Future<Output = reqwest::Result<Response>> + Send; }
impl Again for RequestBuilder {
    async fn again(self) -> reqwest::Result<Response> {
        let host = self.try_clone().and_then(|r| r.build().ok()).and_then(|r| r.url().host_str().map(|h| format!("{h}:{}", r.url().port_or_known_default().unwrap_or(0)))).unwrap_or_default();
        for wait in WAITS {
            if is_down(&host) { break; }
            let Some(r) = self.try_clone() else { break };
            match r.send().await {
                Err(e) if broke_off(&e) && !crate::jobs::NO_NET.load(std::sync::atomic::Ordering::Relaxed) => tokio::time::sleep(Duration::from_millis(wait)).await,
                r => { said(&r); return r }
            }
        }
        let r = self.send().await;
        said(&r);
        if let Err(e) = &r { note(e); }
        went(&host, r.as_ref().is_err_and(broke_off));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    /// Hangs up on the first `bad` who come, then answers.
    async fn site(bad: usize) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (at, n) = (format!("http://{}/", l.local_addr().unwrap()), std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)));
        let count = n.clone();
        tokio::spawn(async move { loop {
            let (mut s, _) = l.accept().await.unwrap();
            let i = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut b = [0; 2048];
            let _ = s.read(&mut b).await;
            if i >= bad { let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nhi").await; }
        } });
        (at, n)
    }
    #[tokio::test]
    async fn never_too_much() {
        let c = reqwest::Client::builder().no_proxy().build().unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}/", l.local_addr().unwrap());
        // Says nothing about how much it is, and goes on for ever.
        tokio::spawn(async move { loop {
            let (mut s, _) = l.accept().await.unwrap();
            let mut b = [0; 2048];
            let n = s.read(&mut b).await.unwrap_or(0);
            let short = String::from_utf8_lossy(&b[..n]).contains("/short");
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/plain; charset=iso-8859-1\r\nconnection: close\r\n\r\n").await;
            if short { let _ = s.write_all(b"caf\xe9").await; continue; }
            tokio::spawn(async move { while s.write_all(&[b'x'; 65536]).await.is_ok() {} });
        } });
        let e = c.get(&at).send().await.unwrap().up_to(1 << 20).await.unwrap_err().to_string();
        assert!(e.contains("far more than it should"), "{e}");
        assert_eq!(c.get(format!("{at}short")).send().await.unwrap().text_up_to(100).await.unwrap(), "café");
    }
    #[test]
    fn whose_fault() {
        assert_eq!(reason("invalid peer certificate: Expired"), Some(DATE));
        assert_eq!(reason("invalid peer certificate: UnknownIssuer"), Some(TRUST));
        assert_eq!(reason("connection refused"), None);
    }
    #[tokio::test]
    async fn asks_again() {
        let c = reqwest::Client::builder().no_proxy().build().unwrap();
        let (at, n) = site(2).await;
        assert_eq!(c.get(&at).again().await.unwrap().text().await.unwrap(), "hi");
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 3);
        let (at, n) = site(9).await;
        assert!(c.post(&at).body("x").again().await.is_err());
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 4, "then it gives up");
        // (for a while it's asked once, so nothing waits for it)
        assert!(c.get(&at).again().await.is_err());
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 5);
    }
}

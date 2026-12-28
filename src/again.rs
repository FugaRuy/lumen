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

pub trait Again { fn again(self) -> impl std::future::Future<Output = reqwest::Result<Response>> + Send; }
impl Again for RequestBuilder {
    async fn again(self) -> reqwest::Result<Response> {
        for wait in WAITS {
            let Some(r) = self.try_clone() else { break };
            match r.send().await {
                Err(e) if broke_off(&e) && !crate::jobs::NO_NET.load(std::sync::atomic::Ordering::Relaxed) => tokio::time::sleep(Duration::from_millis(wait)).await,
                r => return r,
            }
        }
        let r = self.send().await;
        if let Err(e) = &r { note(e); }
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
    }
}

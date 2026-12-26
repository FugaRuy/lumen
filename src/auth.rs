//! Who may use Lumen: the PC itself always; phones only after pairing with a code shown on the PC.
//! Also blocks other websites (and DNS-rebinding tricks) from driving the local API.
use crate::App;
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use parking_lot::Mutex;
use std::{collections::HashSet, net::SocketAddr, time::{Duration, Instant}};

pub const COOKIE: &str = "lumen_token";
const CODE_TTL: Duration = Duration::from_secs(300);
const MAX_ATTEMPTS: u32 = 5;

/// Set on every request by the guard: true when it comes from this PC itself.
#[derive(Clone, Copy)]
pub struct Local(pub bool);

#[derive(Default)]
pub struct Auth {
    code: Mutex<Option<(String, Instant, u32)>>,
    tokens: Mutex<HashSet<String>>, // SHA-256 hashes of device tokens
}

pub fn hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("OS random generator unavailable");
    b
}

/// 128 random bits as a word.
pub fn secret() -> String { hex(&random_bytes::<16>()) }

impl Auth {
    pub fn load(&self, hashes: Vec<String>) {
        *self.tokens.lock() = hashes.into_iter().collect();
    }

    pub fn new_code(&self) -> String {
        let r = random_bytes::<4>();
        let n = u32::from_le_bytes(r) % 1_000_000;
        let code = format!("{n:06}");
        *self.code.lock() = Some((code.clone(), Instant::now(), 0));
        code
    }

    pub fn code_status(&self) -> Option<(String, u64)> {
        let g = self.code.lock();
        g.as_ref().and_then(|(c, t, _)| {
            let left = CODE_TTL.checked_sub(t.elapsed())?;
            Some((c.clone(), left.as_secs()))
        })
    }

    /// Check a pairing code. Wrong guesses are limited; the code is single-use.
    pub fn redeem(&self, attempt: &str) -> Result<String, &'static str> {
        let mut g = self.code.lock();
        let Some((code, t, tries)) = g.as_mut() else { return Err("No pairing code is active. Start pairing on the PC first.") };
        if t.elapsed() > CODE_TTL {
            *g = None;
            return Err("That code expired. Make a new one on the PC.");
        }
        if attempt.trim() != code {
            *tries += 1;
            if *tries >= MAX_ATTEMPTS {
                *g = None;
                return Err("Too many wrong codes. Make a new one on the PC.");
            }
            return Err("Wrong code");
        }
        *g = None;
        let token = hex(&random_bytes::<32>());
        self.tokens.lock().insert(hash(&token));
        Ok(token)
    }

    pub fn valid(&self, token: &str) -> bool {
        !token.is_empty() && self.tokens.lock().contains(&hash(token))
    }

    pub fn revoke(&self, token_hash: &str) {
        self.tokens.lock().remove(token_hash);
    }
}

pub fn cookie_token(req: &Request) -> String {
    req.headers().get_all(header::COOKIE).iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_string())
        .unwrap_or_default()
}

/// Host names we answer to. A domain name that isn't ours (DNS rebinding) is refused.
fn host_allowed(host: &str) -> bool {
    let h = host.trim().to_lowercase();
    let name = if let Some(rest) = h.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_string()
    } else {
        h.rsplit_once(':').map(|(a, _)| a.to_string()).unwrap_or(h.clone())
    };
    if name == "localhost" || name.ends_with(".ts.net") {
        return true;
    }
    let Ok(ip) = name.parse::<std::net::IpAddr>() else { return false };
    ip.is_loopback() || if_addrs::get_if_addrs().map(|v| v.iter().any(|i| i.ip() == ip)).unwrap_or(false)
}

fn deny(code: StatusCode, msg: &str, pair: bool) -> Response {
    (code, Json(json!({ "error": msg, "pair": pair }))).into_response()
}

pub async fn guard(State(app): State<App>, ConnectInfo(peer): ConnectInfo<SocketAddr>, mut req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    if !host_allowed(&host) {
        return deny(StatusCode::FORBIDDEN, "Unknown host", false);
    }
    // Another website open in your browser must not be able to send commands to Lumen.
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|o| o.to_str().ok()) {
            let o = origin.trim_start_matches("http://").trim_start_matches("https://");
            if !o.eq_ignore_ascii_case(&host) {
                return deny(StatusCode::FORBIDDEN, "Request from another website was blocked", false);
            }
        }
    }
    let local = peer.ip().is_loopback() || peer.ip().to_canonical().is_loopback();
    req.extensions_mut().insert(Local(local));
    if local {
        return next.run(req).await;
    }
    if !app.settings().allow_lan {
        return deny(StatusCode::FORBIDDEN, "Phone access is turned off on the PC (Settings → Phone access).", false);
    }
    let path = req.uri().path();
    let open = matches!(path, "/" | "/manga.js" | "/track.js" | "/manifest.json" | "/icon.svg" | "/api/pair" | "/api/whoami");
    let token = cookie_token(&req);
    if open || app.auth.valid(&token) {
        if !token.is_empty() && app.auth.valid(&token) {
            app.db.device_seen(&hash(&token));
        }
        return next.run(req).await;
    }
    deny(StatusCode::UNAUTHORIZED, "This device isn't paired yet", true)
}

pub fn set_cookie(token: &str) -> String {
    format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=315360000")
}

pub fn device_name(ua: &str) -> String {
    let ua_l = ua.to_lowercase();
    let os = if ua_l.contains("android") { "Android" } else if ua_l.contains("iphone") || ua_l.contains("ipad") { "iPhone/iPad" }
        else if ua_l.contains("windows") { "Windows" } else if ua_l.contains("mac os") { "Mac" } else if ua_l.contains("linux") { "Linux" } else { "Device" };
    let br = if ua_l.contains("edg/") { "Edge" } else if ua_l.contains("firefox") { "Firefox" } else if ua_l.contains("samsungbrowser") { "Samsung Internet" }
        else if ua_l.contains("chrome") { "Chrome" } else if ua_l.contains("safari") { "Safari" } else { "browser" };
    format!("{os} · {br}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_code_is_single_use_and_limited() {
        let a = Auth::default();
        let code = a.new_code();
        assert_eq!(code.len(), 6);
        assert!(a.redeem("000000x").is_err());
        let tok = a.redeem(&code).expect("right code works");
        assert!(a.valid(&tok));
        assert!(a.redeem(&code).is_err(), "code can't be reused");
        let code2 = a.new_code();
        for _ in 0..MAX_ATTEMPTS { let _ = a.redeem("nope"); }
        assert!(a.redeem(&code2).is_err(), "locked after too many tries");
    }

    #[test]
    fn hosts() {
        assert!(host_allowed("localhost:8686"));
        assert!(host_allowed("127.0.0.1:8686"));
        assert!(host_allowed("[::1]:8686"));
        assert!(host_allowed("my-pc.tail1234.ts.net"));
        assert!(!host_allowed("evil.example.com:8686"));
        assert!(!host_allowed("8.8.8.8:8686"));
    }
}

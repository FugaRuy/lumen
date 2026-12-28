//! A name and password for a server of your own (books): sent the way that server wants them. The usual way ("basic") says the
//! password itself. Calibre at home, over an ordinary line, wants a sum made with it instead ("digest"): then the password never
//! leaves the phone. So over such a line Lumen asks first what the server wants, and only then signs in.
use crate::again::Again;
use crate::App;
use reqwest::{header::HeaderValue, RequestBuilder, Response, Url};
use std::{collections::HashMap, sync::atomic::{AtomicU32, Ordering}, time::Duration};

#[derive(Clone, PartialEq, Debug)]
enum How { Basic, Sum(Asked) }
/// What a server wants the sum made of.
#[derive(Clone, PartialEq, Debug, Default)]
struct Asked { realm: String, nonce: String, opaque: Option<String>, algorithm: String, qop: bool }

/// How each server wants it (until Lumen closes).
static KNOWN: parking_lot::Mutex<Option<HashMap<String, How>>> = parking_lot::const_mutex(None);
static COUNT: AtomicU32 = AtomicU32::new(0);
fn place(u: &Url) -> String { format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or(""), u.port_or_known_default().unwrap_or(0)) }

/// Asks for an address, with your name and password if it's on a server you gave them for.
pub async fn get(app: &App, url: &str, with: impl Fn(RequestBuilder) -> RequestBuilder) -> reqwest::Result<Response> {
    let (mut url, who) = crate::books::login(app, url);
    let Some((name, word)) = who else { return with(app.http.get(&url)).again().await };
    let Ok(u) = Url::parse(&url) else { return with(app.http.get(&url)).again().await };
    let (at, safe) = (place(&u), u.scheme() == "https");
    let mut how = KNOWN.lock().as_ref().and_then(|k| k.get(&at).cloned()).or(safe.then_some(How::Basic));
    let mut tries = 0;
    loop {
        tries += 1;
        let r = with(app.http.get(&url));
        let r = match &how {
            None => r.timeout(Duration::from_secs(30)),
            Some(How::Basic) => r.basic_auth(&name, Some(&word)),
            Some(How::Sum(a)) => match Url::parse(&url).ok().and_then(|u| HeaderValue::from_bytes(sum(a, &u, &name, &word, COUNT.fetch_add(1, Ordering::Relaxed) + 1).as_bytes()).ok()) { Some(mut v) => { v.set_sensitive(true); r.header("Authorization", v) } None => r },
        };
        let res = r.again().await?;
        let refused = res.status().as_u16() == 401;
        if tries >= 4 || how.is_some() && !refused { return Ok(res); }
        // What it wants. (A server that lets guests in doesn't ask, but shows you more once it knows you.)
        let wants = if refused { wanted(res.headers().get_all("www-authenticate").iter().filter_map(|h| h.to_str().ok()), safe) } else { Some(How::Basic) };
        let Some(wants) = wants.or(how.is_none().then_some(How::Basic)) else { return Ok(res) };
        // Refused the same way twice: the password is wrong. (A sum can also be refused because its time was up: once more, then.)
        match (&how, &wants) { (Some(How::Basic), How::Basic) => return Ok(res), (Some(How::Sum(a)), How::Sum(b)) if a.nonce == b.nonce || tries >= 3 => return Ok(res), _ => {} }
        // Sent on to another address of the same server: the sum is made for that one.
        if refused { let to = res.url().to_string(); if crate::books::login(app, &to).1.is_some() { url = to; } }
        KNOWN.lock().get_or_insert_default().insert(at.clone(), wants.clone());
        how = Some(wants);
    }
}
/// Another password was given for a server, or it's gone.
pub fn forget() { *KNOWN.lock() = None; }

/// What the server says it wants ("WWW-Authenticate"). Over an ordinary line rather the sum, over a safe one the usual way.
fn wanted<'a>(said: impl Iterator<Item = &'a str>, safe: bool) -> Option<How> {
    let all = said.collect::<Vec<_>>().join(", ");
    let low = all.to_ascii_lowercase();
    let basic = crate::re!(r"(^|,\s*)basic(\s|,|$)").is_match(&low);
    let sums: Vec<Asked> = crate::re!(r"(?i)(^|,\s*)digest\s").find_iter(&all).filter_map(|m| {
        let mut a = Asked { algorithm: "MD5".into(), ..Default::default() };
        let mut qops: Option<String> = None;
        for c in crate::re!(r#"([A-Za-z][\w-]*)\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^\s,"]+))|(?i:,\s*(?:basic|digest)\s)"#).captures_iter(&all[m.end()..]) {
            let Some(k) = c.get(1) else { break }; // (the next way begins)
            let v = c.get(2).map(|v| v.as_str().replace("\\\"", "\"").replace("\\\\", "\\")).or(c.get(3).map(|v| v.as_str().to_string())).unwrap_or_default();
            match k.as_str().to_ascii_lowercase().as_str() { "realm" => a.realm = v, "nonce" => a.nonce = v, "opaque" => a.opaque = Some(v), "algorithm" => a.algorithm = v, "qop" => qops = Some(v), _ => {} }
        }
        a.qop = qops.as_ref().is_some_and(|q| q.split(',').any(|q| q.trim().eq_ignore_ascii_case("auth")));
        let known = ["MD5", "MD5-SESS", "SHA-256", "SHA-256-SESS"].contains(&a.algorithm.to_ascii_uppercase().as_str());
        (known && !a.nonce.is_empty() && (a.qop || qops.is_none())).then_some(a)
    }).collect();
    let best = sums.iter().find(|a| a.algorithm.to_ascii_uppercase().starts_with("SHA")).or(sums.first()).cloned();
    match best { Some(a) if !(safe && basic) => Some(How::Sum(a)), _ => basic.then_some(How::Basic) }
}

/// The line that proves you know the password (RFC 7616).
fn sum(a: &Asked, u: &Url, name: &str, word: &str, n: u32) -> String {
    let mut mine = [0; 12];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut mine);
    let path = match u.query() { Some(q) => format!("{}?{q}", u.path()), None => u.path().to_string() };
    sum_with(a, &path, name, word, n, &crate::auth::hex(&mine))
}
fn sum_with(a: &Asked, path: &str, name: &str, word: &str, n: u32, mine: &str) -> String {
    let kind = a.algorithm.to_ascii_uppercase();
    let h = |s: String| if kind.starts_with("SHA") { use sha2::Digest; crate::auth::hex(&sha2::Sha256::digest(s.as_bytes())) } else { crate::auth::hex(&md5(s.as_bytes())) };
    let mut one = h(format!("{name}:{}:{word}", a.realm));
    if kind.ends_with("-SESS") { one = h(format!("{one}:{}:{mine}", a.nonce)); }
    let two = h(format!("GET:{path}"));
    let answer = if a.qop { h(format!("{one}:{}:{n:08x}:{mine}:auth:{two}", a.nonce)) } else { h(format!("{one}:{}:{two}", a.nonce)) };
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut l = format!("Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{path}\", algorithm={}, response=\"{answer}\"", q(name), q(&a.realm), q(&a.nonce), a.algorithm);
    if a.qop { l += &format!(", qop=auth, nc={n:08x}, cnonce=\"{mine}\""); } else if kind.ends_with("-SESS") { l += &format!(", cnonce=\"{mine}\""); }
    if let Some(o) = &a.opaque { l += &format!(", opaque=\"{}\"", q(o)); }
    l
}

/// MD5 (RFC 1321). Only because these servers want it: it protects nothing of Lumen's own.
fn md5(data: &[u8]) -> [u8; 16] {
    const S: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let mut st = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    let mut m = data.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 { m.push(0); }
    m.extend(((data.len() as u64) * 8).to_le_bytes());
    for block in m.chunks_exact(64) {
        let w: Vec<u32> = block.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let [mut a, mut b, mut c, mut d] = st;
        for i in 0..64 {
            let (f, g) = match i / 16 { 0 => (b & c | !b & d, i), 1 => (d & b | !d & c, (5 * i + 1) % 16), 2 => (b ^ c ^ d, (3 * i + 5) % 16), _ => (c ^ (b | !d), 7 * i % 16) };
            let k = (((i + 1) as f64).sin().abs() * 4294967296.0) as u32;
            let t = a.wrapping_add(f).wrapping_add(k).wrapping_add(w[g]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(t.rotate_left(S[i / 16][i % 4]));
        }
        for (s, x) in st.iter_mut().zip([a, b, c, d]) { *s = s.wrapping_add(x); }
    }
    let mut out = [0; 16];
    for (o, s) in out.chunks_exact_mut(4).zip(st) { o.copy_from_slice(&s.to_le_bytes()); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums() {
        for (t, w) in [("", "d41d8cd98f00b204e9800998ecf8427e"), ("abc", "900150983cd24fb0d6963f7d28e17f72"), ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "57edf4a22be3c955ac49da2e2107b67a")] { assert_eq!(crate::auth::hex(&md5(t.as_bytes())), w); }
        // the examples in RFC 7616, 3.9.1
        let said = [r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=SHA-256, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#,
            r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=MD5, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#];
        let go = |s: &[&str]| { let Some(How::Sum(a)) = wanted(s.iter().copied(), false) else { panic!("no sum") }; sum_with(&a, "/dir/index.html", "Mufasa", "Circle of Life", 1, "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ") };
        assert!(go(&said).contains("753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1"));
        assert!(go(&said[1..]).contains("8ca523f5e9506fed4657c9700eebdbec"), "{}", go(&said[1..]));
    }
    #[test]
    fn what_it_wants() {
        let w = |s: &str, safe| wanted([s].into_iter(), safe);
        assert_eq!(w(r#"Basic realm="calibre""#, false), Some(How::Basic));
        assert!(matches!(w(r#"Basic realm="a, digest b", Digest realm="x", nonce="n1", qop=auth"#, false), Some(How::Sum(a)) if a.nonce == "n1" && a.qop && a.realm == "x"));
        assert!(matches!(w(r#"Digest realm="x", nonce="n1", Basic realm="other""#, false), Some(How::Sum(a)) if a.realm == "x" && !a.qop));
        assert_eq!(w(r#"Digest realm="x", nonce="n1", Basic realm="other""#, true), Some(How::Basic), "over a safe line the usual way will do");
        assert_eq!(w(r#"Digest realm="x", nonce="n1", algorithm=SHA-512-256"#, false), None);
        assert_eq!((w("Bearer", false), w("", false)), (None, None));
    }
}

//! Chromecasts and TVs with Google's casting built in: small messages over a secure line to the device itself (port 8009).
//! It opens its own plain player ("Default Media Receiver") with the address of the video; nothing goes through Google.
use super::{Media, Play, Status};
use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::{Duration, Instant}};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpStream, sync::{mpsc, oneshot}};

const PLAYER: &str = "CC1AD845";
const LINE: &str = "urn:x-cast:com.google.cast.tp.connection";
const BEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const DEVICE: &str = "urn:x-cast:com.google.cast.receiver";
const MEDIA: &str = "urn:x-cast:com.google.cast.media";
const ME: &str = "sender-lumen";

pub struct Chrome { out: mpsc::UnboundedSender<Vec<u8>>, known: Arc<Mutex<Known>>, n: u32, tasks: Vec<tokio::task::JoinHandle<()>> }
#[derive(Default)]
struct Known { waits: HashMap<u32, oneshot::Sender<Value>>, player: String, session: String, media: Option<i64>, status: Status, gone: bool }
impl Drop for Chrome { fn drop(&mut self) { for t in &self.tasks { t.abort(); } } }

// ---------------------------------------------------------------- the messages (protobuf, by hand: seven fields)

fn pack(to: &str, about: &str, text: &str) -> Vec<u8> {
    fn number(b: &mut Vec<u8>, mut n: usize) { while n > 127 { b.push(n as u8 | 128); n >>= 7; } b.push(n as u8); }
    let mut m = vec![0x08, 0]; // version 1.0
    for (field, s) in [(2u8, ME), (3, to), (4, about)] { m.push(field << 3 | 2); number(&mut m, s.len()); m.extend(s.as_bytes()); }
    m.extend([0x28, 0]); // text, not bytes
    m.push(6 << 3 | 2); number(&mut m, text.len()); m.extend(text.as_bytes());
    let mut b = (m.len() as u32).to_be_bytes().to_vec();
    b.extend(m);
    b
}

/// (who, about what, the text)
fn unpack(b: &[u8]) -> Option<(String, String, String)> {
    let mut at = 0;
    let number = |at: &mut usize| -> Option<u64> { let (mut n, mut s) = (0u64, 0); loop { let x = *b.get(*at)?; *at += 1; n |= ((x & 127) as u64) << s; if x < 128 { return Some(n); } s += 7; if s > 56 { return None; } } };
    let (mut who, mut about, mut text) = (String::new(), String::new(), String::new());
    while at < b.len() {
        let key = number(&mut at)?;
        match key & 7 {
            0 => { number(&mut at)?; }
            2 => {
                let l = number(&mut at)? as usize;
                let s = b.get(at..at.checked_add(l)?)?;
                at += l;
                let s = || String::from_utf8_lossy(s).to_string();
                match key >> 3 { 2 => who = s(), 4 => about = s(), 6 => text = s(), _ => {} }
            }
            _ => return None,
        }
    }
    Some((who, about, text))
}

/// These devices have a certificate they made themselves, so there's nothing to check it against. (What goes over the line is an address
/// that only that device can use.)
#[derive(Debug)]
struct AsItComes(Arc<rustls::crypto::CryptoProvider>);
impl rustls::client::danger::ServerCertVerifier for AsItComes {
    fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer<'_>, _: &[rustls::pki_types::CertificateDer<'_>], _: &rustls::pki_types::ServerName<'_>, _: &[u8], _: rustls::pki_types::UnixTime) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &rustls::pki_types::CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> { Ok(rustls::client::danger::HandshakeSignatureValid::assertion()) }
    fn verify_tls13_signature(&self, _: &[u8], _: &rustls::pki_types::CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> { Ok(rustls::client::danger::HandshakeSignatureValid::assertion()) }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> { self.0.signature_verification_algorithms.supported_schemes() }
}

impl Chrome {
    #[allow(deprecated)] // (rustls would rather have a newer kind of key exchange; a Chromecast doesn't know it)
    pub async fn connect(at: SocketAddr) -> Result<Chrome> {
        let crypto = Arc::new(rustls::crypto::ring::default_provider());
        let mut c = rustls::ClientConfig::builder_with_provider(crypto.clone()).with_safe_default_protocol_versions()?
            .dangerous().with_custom_certificate_verifier(Arc::new(AsItComes(crypto))).with_no_client_auth();
        c.enable_sni = false;
        let tcp = tokio::time::timeout(Duration::from_secs(6), TcpStream::connect(at)).await.map_err(|_| anyhow!("it doesn't answer"))??;
        let _ = tcp.set_nodelay(true);
        let line = tokio::time::timeout(Duration::from_secs(8), tokio_rustls::TlsConnector::from(Arc::new(c)).connect(rustls::pki_types::ServerName::IpAddress(at.ip().into()), tcp)).await.map_err(|_| anyhow!("it doesn't answer"))??;
        let (mut read, mut write) = tokio::io::split(line);
        let (out, mut todo) = mpsc::unbounded_channel::<Vec<u8>>();
        let known: Arc<Mutex<Known>> = Default::default();
        let writer = tokio::spawn(async move { while let Some(b) = todo.recv().await { if write.write_all(&b).await.is_err() || write.flush().await.is_err() { return; } } });
        let (k, o) = (known.clone(), out.clone());
        let reader = tokio::spawn(async move {
            // (it says something at least every few seconds: silence means it's gone)
            while let Ok(Ok(l)) = tokio::time::timeout(Duration::from_secs(25), read.read_u32()).await {
                if l > 1 << 20 { break; }
                let mut b = vec![0; l as usize];
                if read.read_exact(&mut b).await.is_err() { break; }
                let Some((who, about, text)) = unpack(&b) else { continue };
                if let Ok(v) = serde_json::from_str::<Value>(&text) { heard(&k, &o, &who, &about, v); }
            }
            let mut k = k.lock();
            k.gone = true;
            k.waits.clear();
        });
        let o = out.clone();
        let beat = tokio::spawn(async move { loop { tokio::time::sleep(Duration::from_secs(5)).await; if o.send(pack("receiver-0", BEAT, r#"{"type":"PING"}"#)).is_err() { return; } } });
        let me = Chrome { out, known, n: 0, tasks: vec![writer, reader, beat] };
        me.say("receiver-0", LINE, json!({ "type": "CONNECT" }))?;
        Ok(me)
    }

    fn say(&self, to: &str, about: &str, v: Value) -> Result<()> {
        if self.known.lock().gone { bail!("the connection to it is gone"); }
        self.out.send(pack(to, about, &v.to_string())).map_err(|_| anyhow!("the connection to it is gone"))
    }
    async fn ask(&mut self, to: &str, about: &str, mut v: Value, secs: u64) -> Result<Value> {
        self.n += 1;
        v["requestId"] = json!(self.n);
        let (tx, rx) = oneshot::channel();
        self.known.lock().waits.insert(self.n, tx);
        self.say(to, about, v)?;
        tokio::time::timeout(Duration::from_secs(secs), rx).await.map_err(|_| anyhow!("it doesn't answer"))?.map_err(|_| anyhow!("the connection to it is gone"))
    }

    /// Its own player is opened (or used when it's open already).
    async fn player(&mut self) -> Result<String> {
        self.ask("receiver-0", DEVICE, json!({ "type": "GET_STATUS" }), 8).await?;
        if self.known.lock().player.is_empty() {
            let a = self.ask("receiver-0", DEVICE, json!({ "type": "LAUNCH", "appId": PLAYER }), 25).await?;
            if a["type"] == "LAUNCH_ERROR" { bail!("it can't open its player ({})", a["reason"].as_str().unwrap_or("no reason given")); }
            let from = Instant::now();
            while self.known.lock().player.is_empty() {
                if from.elapsed() > Duration::from_secs(15) { bail!("its player doesn't open"); }
                tokio::time::sleep(Duration::from_millis(300)).await;
                self.ask("receiver-0", DEVICE, json!({ "type": "GET_STATUS" }), 8).await?;
            }
        }
        let p = self.known.lock().player.clone();
        self.say(&p, LINE, json!({ "type": "CONNECT" }))?;
        Ok(p)
    }

    /// After the connection was lost: to what's still playing on it.
    pub async fn back(&mut self) -> Result<()> {
        self.ask("receiver-0", DEVICE, json!({ "type": "GET_STATUS" }), 8).await?;
        let p = self.known.lock().player.clone();
        if p.is_empty() { self.known.lock().status.play = Play::Taken; return Ok(()); }
        self.say(&p, LINE, json!({ "type": "CONNECT" }))
    }

    pub async fn load(&mut self, m: &Media, from: f64) -> Result<()> {
        let p = self.player().await?;
        { let mut k = self.known.lock(); k.media = None; k.status = Status { play: Play::Loading, volume: k.status.volume, ..Default::default() }; }
        let images: Vec<Value> = m.art.iter().map(|a| json!({ "url": a })).collect();
        let about = if m.video { json!({ "metadataType": 0, "title": m.title, "subtitle": m.sub, "images": images }) } else { json!({ "metadataType": 3, "title": m.title, "artist": m.sub, "images": images }) };
        let mut media = json!({ "contentId": m.url, "contentType": m.mime, "streamType": "BUFFERED", "metadata": about });
        if m.duration > 0.0 && !m.live { media["duration"] = json!(m.duration); }
        let mut on = json!([]);
        if let Some(s) = &m.subs {
            media["tracks"] = json!([{ "trackId": 1, "type": "TEXT", "subtype": "SUBTITLES", "trackContentId": s, "trackContentType": "text/vtt", "name": "Subtitles", "language": "en" }]);
            media["textTrackStyle"] = json!({ "backgroundColor": "#00000000", "foregroundColor": "#FFFFFFFF", "edgeType": "OUTLINE", "edgeColor": "#000000FF", "fontScale": 1.0, "fontFamily": "Roboto", "fontGenericFamily": "SANS_SERIF" });
            on = json!([1]);
        }
        let a = self.ask(&p, MEDIA, json!({ "type": "LOAD", "sessionId": self.known.lock().session.clone(), "media": media, "autoplay": true, "currentTime": from, "activeTrackIds": on }), 75).await?;
        match a["type"].as_str() {
            Some("MEDIA_STATUS") => Ok(()),
            Some("LOAD_CANCELLED") => bail!("something else was started on it"),
            _ => bail!("it can't play this"),
        }
    }

    fn media(&self, what: &str) -> Value { json!({ "type": what, "mediaSessionId": self.known.lock().media }) }
    async fn tell(&mut self, v: Value) -> Result<()> { let p = self.known.lock().player.clone(); if p.is_empty() { bail!("its player was closed"); } self.ask(&p, MEDIA, v, 8).await.map(|_| ()) }
    pub async fn play(&mut self) -> Result<()> { let v = self.media("PLAY"); self.tell(v).await }
    pub async fn pause(&mut self) -> Result<()> { let v = self.media("PAUSE"); self.tell(v).await }
    pub async fn seek(&mut self, t: f64) -> Result<()> { let mut v = self.media("SEEK"); v["currentTime"] = json!(t); self.tell(v).await }
    pub async fn volume(&mut self, level: f64) -> Result<()> { self.ask("receiver-0", DEVICE, json!({ "type": "SET_VOLUME", "volume": { "level": level } }), 8).await.map(|_| ()) }
    /// Closes the player on it, so the TV shows its own screen again.
    pub async fn stop(&mut self) { let id = self.known.lock().session.clone(); if !id.is_empty() { let _ = self.ask("receiver-0", DEVICE, json!({ "type": "STOP", "sessionId": id }), 4).await; } }

    pub async fn status(&mut self) -> Result<Status> {
        if self.known.lock().gone { bail!("the connection to it is gone"); }
        let p = self.known.lock().player.clone();
        // (what it answers is written down by the reader)
        if !p.is_empty() { self.say(&p, MEDIA, json!({ "type": "GET_STATUS", "requestId": 0 }))?; }
        Ok(self.known.lock().status.clone())
    }
}

fn heard(k: &Mutex<Known>, out: &mpsc::UnboundedSender<Vec<u8>>, who: &str, about: &str, v: Value) {
    let mut k = k.lock();
    match (about, v["type"].as_str().unwrap_or("")) {
        (BEAT, "PING") => { let _ = out.send(pack(who, BEAT, r#"{"type":"PONG"}"#)); }
        (LINE, "CLOSE") if !k.player.is_empty() && who == k.player => { k.player.clear(); k.status.play = Play::Taken; }
        (DEVICE, "RECEIVER_STATUS") => {
            if let Some(l) = v["status"]["volume"]["level"].as_f64() { k.status.volume = Some(l); }
            let ours = v["status"]["applications"].as_array().into_iter().flatten().find(|a| a["appId"] == PLAYER);
            match ours {
                Some(a) if a["transportId"].is_string() => { k.player = a["transportId"].as_str().unwrap_or("").into(); k.session = a["sessionId"].as_str().unwrap_or("").into(); }
                // Someone started something else on it, or closed it with the remote.
                None if !k.player.is_empty() => { k.player.clear(); k.session.clear(); k.status.play = Play::Taken; }
                _ => {}
            }
        }
        (MEDIA, "MEDIA_STATUS") => if let Some(s) = v["status"].as_array().and_then(|l| l.first()) {
            let id = s["mediaSessionId"].as_i64();
            // (what's left of the video before this one)
            if k.media.is_some() && id < k.media { return; }
            k.media = id;
            k.status.play = match s["playerState"].as_str().unwrap_or("") {
                "PLAYING" => Play::On, "PAUSED" => Play::Paused,
                "IDLE" => match s["idleReason"].as_str().unwrap_or("") { "FINISHED" => Play::Ended, "ERROR" => Play::Broken, "CANCELLED" | "INTERRUPTED" => Play::Taken, _ => Play::Loading },
                _ => Play::Loading,
            };
            if let Some(t) = s["currentTime"].as_f64() { k.status.pos = t; k.status.at = Some(Instant::now()); }
            if let Some(d) = s["media"]["duration"].as_f64().filter(|d| *d > 0.0) { k.status.dur = Some(d); }
        },
        _ => {}
    }
    if let Some(w) = v["requestId"].as_u64().filter(|n| *n > 0).and_then(|n| k.waits.remove(&(n as u32))) { let _ = w.send(v); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn messages_there_and_back() {
        let long = "x".repeat(300);
        let b = pack("receiver-0", MEDIA, &long);
        assert_eq!(u32::from_be_bytes(b[..4].try_into().unwrap()) as usize, b.len() - 4);
        assert_eq!(unpack(&b[4..]), Some((ME.into(), MEDIA.into(), long)));
        for n in 0..b.len() - 4 { let _ = unpack(&b[4..4 + n]); }
    }
}

//! TVs without Google's casting: DLNA, which nearly every TV on a network has (Samsung, LG, Sony, Philips, Panasonic, …).
//! They're asked questions over plain http; what they do is looked up every second.
use super::{make, serve, Media, Play, Status};
use anyhow::{anyhow, bail, Result};
use std::time::{Duration, Instant};

pub struct Tv { pub http: reqwest::Client, pub transport: (String, String), pub rendering: Option<(String, String)>, pub manager: Option<(String, String)>, last: Status, seen: f64, started: Instant, on: Option<Instant> }

pub fn plain(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }
fn clock(t: f64) -> String { let t = t.max(0.0) as u64; format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) }
fn seconds(c: &str) -> Option<f64> { let mut t = 0.0; let mut n = 0; for p in c.trim().split(':') { t = t * 60.0 + p.parse::<f64>().ok()?; n += 1; } (n == 3).then_some(t) }

impl Tv {
    pub fn new(http: reqwest::Client, transport: (String, String), rendering: Option<(String, String)>, manager: Option<(String, String)>) -> Tv {
        Tv { http, transport, rendering, manager, last: Status::default(), seen: 0.0, started: Instant::now(), on: None }
    }

    // (the first time, many TVs ask whoever is watching whether this phone may; that takes as long as it takes to find the remote)
    async fn ask(&self, (url, service): &(String, String), what: &str, with: &[(&str, &str)]) -> Result<String> {
        let args: String = with.iter().map(|(k, v)| format!("<{k}>{}</{k}>", plain(v))).collect();
        let body = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{what} xmlns:u=\"{service}\">{args}</u:{what}></s:Body></s:Envelope>");
        let r = self.http.post(url).header("Content-Type", "text/xml; charset=\"utf-8\"").header("SOAPACTION", format!("\"{service}#{what}\"")).timeout(Duration::from_secs(if what == "SetAVTransportURI" { 45 } else { 10 })).body(body).send().await.map_err(|_| anyhow!("it doesn't answer"))?;
        let ok = r.status().is_success();
        let text = r.text().await.unwrap_or_default();
        if !ok { bail!("{}", field(&text, "errorCode").map(|c| format!("it says no ({c}{})", field(&text, "errorDescription").map(|d| format!(": {d}")).unwrap_or_default())).unwrap_or("it says no".into())); }
        Ok(text)
    }
    async fn go(&self, what: &str, with: &[(&str, &str)]) -> Result<String> { let mut a = vec![("InstanceID", "0")]; a.extend(with); self.ask(&self.transport, what, &a).await }

    /// The kinds of files it says it plays.
    pub async fn plays(&self) -> String {
        match &self.manager { Some(m) => self.ask(m, "GetProtocolInfo", &[]).await.ok().and_then(|x| field(&x, "Sink")).unwrap_or_default(), None => String::new() }
    }

    pub async fn load(&mut self, m: &Media, from: f64) -> Result<()> {
        let class = if m.video { "object.item.videoItem.movie" } else { "object.item.audioItem.musicTrack" };
        let how = serve::features(m.live);
        let long = if m.duration > 0.0 && !m.live { format!(" duration=\"{}.000\"", clock(m.duration)) } else { String::new() };
        let subs = m.subs.as_ref().map(|s| format!("<sec:CaptionInfoEx sec:type=\"srt\">{0}</sec:CaptionInfoEx><sec:CaptionInfo sec:type=\"srt\">{0}</sec:CaptionInfo><res protocolInfo=\"http-get:*:text/srt:*\">{0}</res>", plain(s))).unwrap_or_default();
        let art = m.art.as_ref().map(|a| format!("<upnp:albumArtURI>{}</upnp:albumArtURI>", plain(a))).unwrap_or_default();
        let who = if m.video { String::new() } else { format!("<upnp:artist>{0}</upnp:artist><dc:creator>{0}</dc:creator>", plain(&m.sub)) };
        let about = format!("<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" xmlns:sec=\"http://www.sec.co.kr/\"><item id=\"0\" parentID=\"-1\" restricted=\"1\"><dc:title>{}</dc:title>{who}<upnp:class>{class}</upnp:class>{art}<res protocolInfo=\"http-get:*:{}:{how}\"{long}>{}</res>{subs}</item></DIDL-Lite>",
            plain(&m.title), m.mime, plain(&m.url));
        let _ = self.go("Stop", &[]).await; // (what was on it)
        self.last = Status { play: Play::Loading, volume: self.last.volume, ..Default::default() };
        (self.seen, self.started, self.on) = (0.0, Instant::now(), None);
        self.go("SetAVTransportURI", &[("CurrentURI", &m.url), ("CurrentURIMetaData", &about)]).await?;
        // Many need a moment before they can start.
        let mut r = Err(anyhow!("it doesn't start"));
        for _ in 0..8 {
            r = self.go("Play", &[("Speed", "1")]).await;
            if !r.as_ref().is_err_and(|e| e.to_string().contains("(701")) { break; } // ("not now": anything else is a no)
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        r?;
        if from > 1.0 && !m.live {
            for _ in 0..24 {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let state = self.go("GetTransportInfo", &[]).await.ok().and_then(|x| field(&x, "CurrentTransportState")).unwrap_or_default();
                if state == "PLAYING" && self.seek(from).await.is_ok() { break; }
            }
        }
        Ok(())
    }
    pub async fn play(&mut self) -> Result<()> { self.go("Play", &[("Speed", "1")]).await.map(|_| ()) }
    pub async fn pause(&mut self) -> Result<()> { self.go("Pause", &[]).await.map(|_| ()) }
    pub async fn seek(&mut self, t: f64) -> Result<()> { self.go("Seek", &[("Unit", "REL_TIME"), ("Target", &clock(t))]).await.map(|_| ()) }
    pub async fn stop(&mut self) { let _ = self.go("Stop", &[]).await; }
    pub async fn volume(&mut self, level: f64) -> Result<()> {
        let Some(r) = &self.rendering else { bail!("its volume can't be changed from here") };
        self.ask(r, "SetVolume", &[("InstanceID", "0"), ("Channel", "Master"), ("DesiredVolume", &((level * 100.0).round() as i64).to_string())]).await?;
        self.last.volume = Some(level);
        Ok(())
    }

    pub async fn status(&mut self) -> Result<Status> {
        let state = field(&self.go("GetTransportInfo", &[]).await?, "CurrentTransportState").unwrap_or_default();
        let place = self.go("GetPositionInfo", &[]).await.unwrap_or_default();
        let (pos, dur) = (field(&place, "RelTime").and_then(|t| seconds(&t)), field(&place, "TrackDuration").and_then(|t| seconds(&t)).filter(|d| *d > 0.0));
        if self.last.volume.is_none() {
            if let Some(r) = &self.rendering { self.last.volume = self.ask(r, "GetVolume", &[("InstanceID", "0"), ("Channel", "Master")]).await.ok().and_then(|x| field(&x, "CurrentVolume")).and_then(|v| v.parse::<f64>().ok()).map(|v| v / 100.0); }
        }
        if state == "PLAYING" { self.on.get_or_insert_with(Instant::now); }
        // (some say they play for a moment, and then find out that they can't)
        let playing = self.seen > 0.0 || self.on.is_some_and(|t| t.elapsed() > Duration::from_secs(4));
        self.last.play = match state.as_str() {
            "PLAYING" => Play::On,
            "PAUSED_PLAYBACK" | "PAUSED_RECORDING" => Play::Paused,
            // It stopped by itself: at the end, or never started.
            "STOPPED" | "NO_MEDIA_PRESENT" if playing => if self.last.dur.is_none_or(|d| self.seen > d - 12.0) { Play::Ended } else { Play::Taken },
            "STOPPED" | "NO_MEDIA_PRESENT" if self.started.elapsed() > Duration::from_secs(8) => Play::Broken,
            _ => Play::Loading,
        };
        if let Some(p) = pos.filter(|_| matches!(self.last.play, Play::On | Play::Paused | Play::Loading)) { self.last.pos = p; self.last.at = Some(Instant::now()); self.seen = self.seen.max(p); }
        if dur.is_some() { self.last.dur = dur; }
        Ok(self.last.clone())
    }
}

/// What stands in <name>…</name>, wherever it is.
fn field(xml: &str, name: &str) -> Option<String> {
    let d = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}').trim()).ok()?;
    let t = d.descendants().find(|n| n.tag_name().name() == name)?.text()?.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// The subtitles as a TV wants them.
pub fn subtitles(vtt: &str) -> String { make::srt(vtt) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clocks() {
        assert_eq!(clock(3725.9), "01:02:05");
        assert_eq!(seconds("1:02:05.500"), Some(3725.5));
        assert_eq!(seconds("NOT_IMPLEMENTED"), None);
        assert_eq!(field("<a><b:RelTime xmlns:b=\"x\"> 0:00:05 </b:RelTime></a>", "RelTime").as_deref(), Some("0:00:05"));
        assert_eq!(plain("a & <b>"), "a &amp; &lt;b&gt;");
    }
}

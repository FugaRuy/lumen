//! What a TV can play as it is, and what ffmpeg has to do to the rest: only a new wrapping, or also other sound, or everything.
use crate::App;
use serde_json::Value;

/// From least work to most. When a TV refuses one, the next is tried.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How { AsIs, Wrap, Remake }

/// What the TV gets, made while it plays.
#[derive(Clone, Debug)]
pub struct Recipe {
    pub input: String,
    /// The sound, when it's apart (YouTube).
    pub sound: Option<String>,
    pub headers: Vec<(String, String)>,
    pub start: f64,
    pub audio_n: usize,
    /// None: only sound.
    pub video: Option<Video>,
    /// "" = as it is.
    pub audio: &'static str,
    /// For TVs that aren't Chromecasts.
    pub ts: bool,
    pub silent: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Video { Copy { hevc: bool }, H264 }

impl Recipe {
    pub fn mime(&self) -> &'static str { if self.video.is_none() { "audio/mpeg" } else if self.ts { "video/mp2t" } else { "video/mp4" } }
    pub fn ending(&self) -> &'static str { if self.video.is_none() { "mp3" } else if self.ts { "ts" } else { "mp4" } }

    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-probesize", "4M", "-analyzeduration", "4M"].map(String::from).to_vec();
        for (n, i) in [Some(&self.input), self.sound.as_ref()].into_iter().flatten().enumerate() {
            if i.starts_with("http") {
                a.extend(["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5"].map(String::from));
                if n == 0 && !self.headers.is_empty() { a.extend(["-headers".into(), self.headers.iter().map(|(k, v)| format!("{}: {}\r\n", k.replace(['\r', '\n'], ""), v.replace(['\r', '\n'], ""))).collect()]); }
            }
            if self.start > 0.1 { a.extend(["-ss".into(), format!("{:.3}", self.start)]); }
            a.extend(["-i".into(), i.clone()]);
        }
        if self.video.is_some() { a.extend(["-map", "0:v:0"].map(String::from)); }
        if !self.silent { a.extend(["-map".into(), if self.sound.is_some() { "1:a:0".into() } else { format!("0:a:{}", self.audio_n) }]); }
        a.extend(["-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1"].map(String::from));
        match self.video {
            Some(Video::Copy { hevc }) => { a.extend(["-c:v", "copy"].map(String::from)); if hevc && !self.ts { a.extend(["-tag:v", "hvc1"].map(String::from)); } }
            Some(Video::H264) => a.extend(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "23", "-maxrate", "12M", "-bufsize", "24M", "-g", "60", "-pix_fmt", "yuv420p",
                "-vf", "scale='min(1920,iw)':'min(1080,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"].map(String::from)),
            None => {}
        }
        if !self.silent {
            a.extend(match self.audio {
                _ if self.video.is_none() => vec!["-c:a", "libmp3lame", "-b:a", "256k"],
                "" => vec!["-c:a", "copy"],
                "ac3" => vec!["-c:a", "ac3", "-b:a", "448k"],
                _ => vec!["-c:a", "aac", "-b:a", "224k", "-ac", "2"],
            }.into_iter().map(String::from));
        }
        a.extend(if self.video.is_none() { vec!["-f", "mp3"] } else if self.ts { vec!["-f", "mpegts"] }
            else { vec!["-movflags", "frag_keyframe+empty_moov+default_base_moof", "-frag_duration", "1000000", "-f", "mp4"] }.into_iter().map(String::from));
        a.extend(["-flush_packets", "1", "pipe:1"].map(String::from));
        a
    }
    pub fn command(&self, app: &App) -> tokio::process::Command {
        let mut c = crate::tools::cmd(&crate::media::tool(app, "ffmpeg"));
        c.args(self.args()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        c
    }
}

/// What a file is called to a TV, by what's in it (as ffprobe names it).
pub fn mime(container: &str, video: bool, vcodec: &str) -> &'static str {
    let is = |x: &str| container.split(',').any(|c| c == x);
    if is("webm") && matches!(vcodec, "vp8" | "vp9" | "av1") { "video/webm" }
    else if is("matroska") { if video { "video/x-matroska" } else { "audio/x-matroska" } }
    else if is("mp4") || is("mov") { if video { "video/mp4" } else { "audio/mp4" } }
    else if is("mp3") { "audio/mpeg" } else if is("flac") { "audio/flac" } else if is("ogg") { if video { "video/ogg" } else { "audio/ogg" } } else if is("wav") { "audio/wav" }
    else if is("aac") { "audio/aac" } else if is("mpegts") { "video/mp2t" } else if is("avi") { "video/x-msvideo" } else if is("hls") { "application/x-mpegurl" }
    else if video { "video/mp4" } else { "audio/mpeg" }
}

/// The same, spelled as this TV does.
pub fn spelled(mime: &str, sinks: &str) -> String {
    let says = |x: &str| sinks.to_lowercase().contains(&format!(":{x}:"));
    if says(mime) { return mime.to_string(); }
    let other: &[&str] = match mime { "video/x-matroska" => &["video/x-mkv", "video/mkv"], "audio/mp4" => &["audio/x-m4a", "audio/m4a"], "video/mp2t" => &["video/vnd.dlna.mpeg-tts", "video/mpeg"], "video/x-msvideo" => &["video/avi", "video/x-avi"], "audio/flac" => &["audio/x-flac"], "audio/wav" => &["audio/x-wav"], _ => &[] };
    other.iter().find(|x| says(x)).unwrap_or(&mime).to_string()
}

/// Which ways are worth trying, best first. `apart`: picture and sound are two addresses. `sinks`: what the TV says it plays (empty: it doesn't say).
pub fn ways(info: &Value, audio_n: usize, apart: bool, chromecast: bool, sinks: &str) -> Vec<How> {
    let v = info["video"]["codec"].as_str().unwrap_or("");
    let video = !info["video"].is_null();
    let bits = info["video"]["bits"].as_i64().unwrap_or(8);
    let a = info["audio"][audio_n]["codec"].as_str().unwrap_or("");
    let mime = mime(info["container"].as_str().unwrap_or(""), video, v);
    let first = audio_n == 0;
    let wrap = matches!(v, "h264" if bits <= 8) || matches!(v, "hevc" | "vp9" | "av1") && (chromecast || v == "hevc");
    let as_is = if chromecast {
        // (its own list: no Matroska, no sound for cinemas, no more than two speakers in AAC on the older ones)
        let stereo = info["audio"][audio_n]["channels"].as_i64().unwrap_or(2) <= 2;
        matches!(mime, "video/mp4" | "video/webm" | "audio/mpeg" | "audio/mp4" | "audio/flac" | "audio/ogg" | "audio/wav" | "audio/aac")
            && (!video || matches!(v, "vp8" | "vp9" | "av1" | "hevc") || v == "h264" && bits <= 8)
            && matches!(a, "aac" if stereo) | matches!(a, "" | "mp3" | "opus" | "vorbis" | "flac" | "pcm_s16le")
    } else {
        let says = sinks.to_lowercase();
        let known = says.is_empty() || says.contains(&format!(":{}:", spelled(mime, sinks)));
        known && !matches!(a, "dts" | "truehd" | "opus" | "vorbis") && !matches!(mime, "application/x-mpegurl") && !(v == "h264" && bits > 8)
    };
    let mut l = vec![];
    if as_is && first && !apart { l.push(How::AsIs); }
    if video && wrap { l.push(How::Wrap); }
    l.push(How::Remake);
    l
}

/// The sound of what's made: as it is when the TV knows it, else something it certainly knows.
pub fn sound(info: &Value, audio_n: usize, chromecast: bool) -> &'static str {
    let a = &info["audio"][audio_n];
    let many = a["channels"].as_i64().unwrap_or(2) > 2;
    match a["codec"].as_str().unwrap_or("") {
        "aac" if !many || !chromecast => "",
        "mp3" => "",
        "ac3" | "eac3" if !chromecast => "",
        _ if many && !chromecast => "ac3",
        _ => "aac",
    }
}

/// WebVTT as the older .srt, for TVs.
pub fn srt(vtt: &str) -> String {
    let (mut out, mut n) = (String::new(), 0);
    let tag = crate::re!(r"<[^>]*>");
    for block in vtt.replace('\r', "").split("\n\n") {
        let mut l = block.lines().skip_while(|l| !l.contains("-->"));
        let Some(time) = l.next() else { continue };
        let clock = |t: &str| { let t = t.split_whitespace().next().unwrap_or("").replace('.', ","); if t.matches(':').count() == 1 { format!("00:{t}") } else { t } };
        let Some((a, b)) = time.split_once("-->") else { continue };
        let text: Vec<String> = l.map(|l| tag.replace_all(l, "").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ")).filter(|l| !l.trim().is_empty()).collect();
        if text.is_empty() { continue; }
        n += 1;
        out.push_str(&format!("{n}\r\n{} --> {}\r\n{}\r\n\r\n", clock(a), clock(b), text.join("\r\n")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn info(c: &str, v: &str, bits: i64, a: &[(&str, i64)]) -> Value {
        json!({ "container": c, "video": if v.is_empty() { Value::Null } else { json!({ "codec": v, "bits": bits }) }, "audio": a.iter().map(|a| json!({ "codec": a.0, "channels": a.1 })).collect::<Vec<_>>() })
    }
    #[test]
    fn as_little_work_as_possible() {
        let mp4 = "mov,mp4,m4a,3gp,3g2,mj2";
        let mkv = "matroska,webm";
        assert_eq!(ways(&info(mp4, "h264", 8, &[("aac", 2)]), 0, false, true, ""), [How::AsIs, How::Wrap, How::Remake]);
        assert_eq!(ways(&info(mp4, "h264", 8, &[("aac", 6)]), 0, false, true, ""), [How::Wrap, How::Remake]);
        assert_eq!(ways(&info(mkv, "hevc", 10, &[("eac3", 6)]), 0, false, true, ""), [How::Wrap, How::Remake]);
        assert_eq!(ways(&info(mkv, "h264", 10, &[("aac", 2)]), 0, false, true, ""), [How::Remake]);
        assert_eq!(ways(&info(mp4, "h264", 8, &[("aac", 2)]), 0, true, true, ""), [How::Wrap, How::Remake], "YouTube: picture and sound apart");
        assert_eq!(ways(&info("mp3", "", 8, &[("mp3", 2)]), 0, false, true, ""), [How::AsIs, How::Remake]);
        // A TV that takes Matroska gets it as it is, also with cinema sound; not when it says it doesn't.
        assert_eq!(ways(&info(mkv, "hevc", 10, &[("eac3", 6)]), 0, false, false, "http-get:*:video/x-mkv:*,http-get:*:video/mp4:*")[0], How::AsIs);
        assert_eq!(ways(&info(mkv, "hevc", 10, &[("eac3", 6)]), 0, false, false, "http-get:*:video/mp4:*")[0], How::Wrap);
        assert_eq!(ways(&info(mkv, "hevc", 10, &[("dts", 6)]), 0, false, false, "")[0], How::Wrap);
        assert_eq!(ways(&info(mkv, "h264", 8, &[("aac", 2), ("aac", 2)]), 1, false, false, "")[0], How::Wrap, "the second language");
        assert_eq!(spelled("video/x-matroska", "http-get:*:video/x-mkv:DLNA.ORG_PN=x"), "video/x-mkv");
        assert_eq!(spelled("video/mp4", ""), "video/mp4");
        assert_eq!(sound(&info(mkv, "hevc", 10, &[("dts", 6)]), 0, false), "ac3");
        assert_eq!(sound(&info(mkv, "hevc", 10, &[("dts", 6)]), 0, true), "aac");
        assert_eq!(sound(&info(mkv, "hevc", 10, &[("aac", 2)]), 0, true), "");
    }
    #[test]
    fn subtitles_for_a_tv() {
        assert_eq!(srt("WEBVTT\n\n00:01.000 --> 00:02.500 line:80%\n<i>Hello</i> you\nthere\n\nNOTE x\n\n01:00:03.000 --> 01:00:04.000\nBye &amp; go"),
            "1\r\n00:00:01,000 --> 00:00:02,500\r\nHello you\r\nthere\r\n\r\n2\r\n01:00:03,000 --> 01:00:04,000\r\nBye & go\r\n\r\n");
    }
}

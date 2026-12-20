//! "Play every file": look inside a file with ffprobe, then either play it directly or have
//! ffmpeg repackage / convert it on the fly (NVIDIA NVENC when available) into something the
//! player understands. Also: audio-track choice and subtitles (embedded, files next to the
//! video, and OpenSubtitles), shifted to match where playback started.
use crate::{db::Item, tools::cmd, App};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::{collections::HashMap, path::{Path, PathBuf}, process::Stdio, sync::Mutex, time::{Duration, Instant}};
use tokio::sync::OnceCell;

#[derive(Default)]
pub struct Media {
    probes: Mutex<HashMap<String, (Value, Instant)>>,
    nvenc: OnceCell<bool>,
}

pub fn tool(app: &App, name: &str) -> PathBuf {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    match &app.tools.ffmpeg_dir {
        Some(d) => d.join(exe),
        None => PathBuf::from(exe),
    }
}

/// What ffmpeg should read for this item: the downloaded file, or the torrent stream while it downloads.
pub fn input_for(app: &App, it: &Item) -> Option<String> {
    if it.status == "done" && Path::new(&it.file).exists() {
        return Some(it.file.clone());
    }
    it.url.strip_prefix("torrent:").map(|rest| format!("http://127.0.0.1:{}/torrent/{rest}", app.port))
}

pub async fn probe(app: &App, input: &str) -> Result<Value> {
    if let Some((v, t)) = app.media.probes.lock().unwrap().get(input) {
        if t.elapsed() < Duration::from_secs(1800) { return Ok(v.clone()); }
    }
    let out = tokio::time::timeout(Duration::from_secs(60),
        cmd(&tool(app, "ffprobe")).args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", input]).output())
        .await.map_err(|_| anyhow!("Reading the file took too long"))??;
    if !out.status.success() {
        bail!("Couldn't read this file: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("unknown error"));
    }
    let raw: Value = serde_json::from_slice(&out.stdout)?;
    let v = summarize(&raw);
    app.media.probes.lock().unwrap().insert(input.to_string(), (v.clone(), Instant::now()));
    Ok(v)
}

fn tag(s: &Value, k: &str) -> String {
    s["tags"][k].as_str().or(s["tags"][k.to_uppercase()].as_str()).unwrap_or("").to_string()
}

/// The parts of ffprobe's output the player needs.
pub fn summarize(raw: &Value) -> Value {
    let streams = raw["streams"].as_array().cloned().unwrap_or_default();
    let mut video = Value::Null;
    let (mut audio, mut subs) = (vec![], vec![]);
    for st in &streams {
        let codec = st["codec_name"].as_str().unwrap_or("").to_string();
        match st["codec_type"].as_str() {
            Some("video") if video.is_null() && st["disposition"]["attached_pic"].as_i64() != Some(1) => {
                video = json!({ "codec": codec, "width": st["width"], "height": st["height"],
                                "bits": st["bits_per_raw_sample"].as_str().and_then(|b| b.parse::<i64>().ok()).unwrap_or(if st["pix_fmt"].as_str().unwrap_or("").contains("10") { 10 } else { 8 }) });
            }
            Some("audio") => audio.push(json!({
                "n": audio.len(), "codec": codec, "lang": tag(st, "language"), "title": tag(st, "title"),
                "channels": st["channels"], "default": st["disposition"]["default"].as_i64() == Some(1),
            })),
            Some("subtitle") => subs.push(json!({
                "n": subs.len(), "codec": codec, "lang": tag(st, "language"), "title": tag(st, "title"),
                // Picture subtitles (Blu-ray PGS, DVD) can't become text.
                "text": !matches!(codec.as_str(), "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub"),
                "forced": st["disposition"]["forced"].as_i64() == Some(1),
            })),
            _ => {}
        }
    }
    json!({
        "duration": raw["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()),
        "container": raw["format"]["format_name"], "video": video, "audio": audio, "subs": subs,
    })
}

pub fn is_english(lang: &str, title: &str) -> bool {
    let l = lang.to_lowercase();
    let t = title.to_lowercase();
    matches!(l.as_str(), "en" | "eng" | "english") || t.contains("english") || t.contains("eng dub") || t == "eng"
}

/// Choose the audio track: your original-audio preference, or an English dub when you prefer it.
pub fn pick_audio(info: &Value, prefer_dub: bool) -> usize {
    let audio = info["audio"].as_array().cloned().unwrap_or_default();
    if prefer_dub {
        if let Some(a) = audio.iter().find(|a| is_english(a["lang"].as_str().unwrap_or(""), a["title"].as_str().unwrap_or(""))) {
            return a["n"].as_u64().unwrap_or(0) as usize;
        }
    }
    audio.iter().find(|a| a["default"] == true).or(audio.first()).and_then(|a| a["n"].as_u64()).unwrap_or(0) as usize
}

/// direct = play as-is · remux = same video, new package (and maybe audio) · transcode = convert the video.
pub fn decide(info: &Value, caps: &[String], audio_n: usize, input: &str) -> &'static str {
    let has = |c: &str| caps.iter().any(|x| x == c);
    let vcodec = info["video"]["codec"].as_str().unwrap_or("");
    let vbits = info["video"]["bits"].as_i64().unwrap_or(8);
    let video_ok = info["video"].is_null() || match vcodec {
        "h264" => vbits <= 8 && has("h264"),
        "hevc" => has("hevc"),
        "av1" => has("av1"),
        "vp9" => has("vp9"),
        "vp8" => has("vp8"),
        _ => false,
    };
    let acodec = info["audio"][audio_n]["codec"].as_str().unwrap_or("aac");
    let audio_ok = info["audio"].as_array().map_or(true, |a| a.is_empty()) || has(acodec);
    let first_audio = audio_n == 0 || info["audio"].as_array().map_or(0, |a| a.len()) <= 1;
    let lower = input.to_lowercase();
    let browser_container = [".mp4", ".m4v", ".webm", ".mp3", ".m4a", ".ogg", ".opus", ".flac", ".wav"].iter().any(|e| lower.ends_with(e));
    if video_ok && audio_ok && first_audio && browser_container {
        "direct"
    } else if video_ok {
        "remux"
    } else {
        "transcode"
    }
}

async fn nvenc_ok(app: &App) -> bool {
    *app.media.nvenc.get_or_init(|| async {
        let out = cmd(&tool(app, "ffmpeg"))
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=black:s=256x256:d=0.2", "-c:v", "h264_nvenc", "-f", "null", "-"])
            .output().await;
        matches!(out, Ok(o) if o.status.success())
    }).await
}

/// Start ffmpeg producing a fragmented MP4 on stdout, beginning at `start` seconds.
pub async fn spawn_stream(app: &App, input: &str, info: &Value, mode: &str, audio_n: usize, start: f64, caps: &[String]) -> Result<tokio::process::Child> {
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
    if input.starts_with("http") {
        a.extend(["-seekable".into(), "1".into()]);
    }
    if start > 0.5 {
        a.extend(["-ss".into(), format!("{start:.3}")]);
    }
    a.extend(["-i".into(), input.into()]);
    if !info["video"].is_null() {
        a.extend(["-map".into(), "0:v:0".into()]);
    }
    if info["audio"].as_array().is_some_and(|x| !x.is_empty()) {
        a.extend(["-map".into(), format!("0:a:{audio_n}")]);
    }
    a.extend(["-sn".into(), "-dn".into()]);
    let profile = app.settings().stream_profile;
    if mode == "transcode" {
        let tall = info["video"]["height"].as_i64().unwrap_or(1080) > 1080;
        if nvenc_ok(app).await {
            let preset = match profile.as_str() { "ultra" => "p1", "fast" => "p2", _ => "p4" };
            a.extend(["-c:v", "h264_nvenc", "-preset", preset, "-tune", "ll", "-rc", "vbr", "-cq", "23", "-b:v", "0", "-pix_fmt", "yuv420p"].map(String::from));
            if tall { a.extend(["-vf".into(), "scale=-2:2160:flags=fast_bilinear".into()]); }
        } else {
            // Without a GPU encoder, keep it real-time: 1080p max.
            let preset = match profile.as_str() { "ultra" => "ultrafast", "fast" => "superfast", _ => "veryfast" };
            a.extend(["-c:v", "libx264", "-preset", preset, "-tune", "zerolatency", "-crf", "22", "-pix_fmt", "yuv420p", "-vf", "scale='min(1920,iw)':-2"].map(String::from));
        }
    } else if !info["video"].is_null() {
        a.extend(["-c:v".into(), "copy".into()]);
        if info["video"]["codec"] == "hevc" { a.extend(["-tag:v".into(), "hvc1".into()]); }
    }
    let acodec = info["audio"][audio_n]["codec"].as_str().unwrap_or("");
    if caps.iter().any(|c| c == acodec) && matches!(acodec, "aac" | "mp3" | "opus" | "flac") {
        a.extend(["-c:a".into(), "copy".into()]);
    } else {
        a.extend(["-c:a", "aac", "-b:a", "192k", "-ac", "2"].map(String::from));
    }
    // Smaller first fragments = the picture appears sooner.
    let frag = match profile.as_str() { "ultra" => "500000", "fast" => "1000000", _ => "2000000" };
    if input.starts_with("http") || profile != "balanced" {
        a.splice(3..3, ["-probesize", "2M", "-analyzeduration", "2M"].map(String::from));
    }
    a.extend(["-movflags", "frag_keyframe+empty_moov+default_base_moof", "-frag_duration", frag, "-flush_packets", "1", "-f", "mp4", "pipe:1"].map(String::from));
    let child = cmd(&tool(app, "ffmpeg")).args(&a).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|e| anyhow!("Couldn't start ffmpeg: {e}"))?;
    Ok(child)
}

// ---------------- subtitles ----------------

/// All subtitles for an item: embedded text tracks, files next to the video, and OpenSubtitles.
pub async fn subtitle_list(app: &App, it: &Item, info: Option<&Value>) -> Vec<Value> {
    let mut out = vec![];
    if let Some(info) = info {
        for s in info["subs"].as_array().into_iter().flatten().filter(|s| s["text"] == true) {
            let lang = s["lang"].as_str().unwrap_or("").to_string();
            let title = s["title"].as_str().unwrap_or("").to_string();
            out.push(json!({ "key": format!("e{}", s["n"]), "lang": lang, "label": label(&lang, &title, "in file"), "eng": is_english(&lang, &title), "forced": s["forced"] }));
        }
    }
    for (n, s) in sidecars(it).iter().enumerate() {
        let lang = s.1.clone();
        out.push(json!({ "key": format!("f{n}"), "lang": lang, "label": label(&lang, "", "file"), "eng": is_english(&lang, "") }));
    }
    for (n, s) in online_subs(app, it).await.iter().enumerate() {
        let lang = s["lang"].as_str().unwrap_or("").to_string();
        out.push(json!({ "key": format!("o{n}"), "lang": lang, "label": label(&lang, "", "OpenSubtitles"), "eng": is_english(&lang, "") }));
    }
    // English first (full before forced-only), then the rest.
    out.sort_by_key(|s| (s["eng"] != true, s["forced"] == true));
    out
}

fn label(lang: &str, title: &str, from: &str) -> String {
    let name = lang_name(lang);
    if title.is_empty() { format!("{name} ({from})") } else { format!("{name} — {title} ({from})") }
}

pub fn lang_name(lang: &str) -> String {
    let low = lang.to_lowercase();
    let name = match low.as_str() {
        "en" | "eng" => "English", "ja" | "jpn" => "Japanese", "ko" | "kor" => "Korean", "nl" | "nld" | "dut" => "Dutch",
        "fr" | "fre" | "fra" => "French", "de" | "ger" | "deu" => "German", "es" | "spa" => "Spanish", "pt" | "por" | "pob" => "Portuguese",
        "zh" | "chi" | "zho" => "Chinese", "it" | "ita" => "Italian", "ru" | "rus" => "Russian", "hi" | "hin" => "Hindi", "ar" | "ara" => "Arabic",
        "" | "und" => "Unknown", other => other,
    };
    name.to_string()
}

/// .srt / .vtt / .ass files next to the video that start with the same name.
fn sidecars(it: &Item) -> Vec<(PathBuf, String)> {
    let mut v: Vec<(PathBuf, String)> = it.subs.as_array().into_iter().flatten()
        .filter_map(|s| Some((PathBuf::from(s["path"].as_str()?), s["lang"].as_str().unwrap_or("").to_string())))
        .collect();
    let f = Path::new(&it.file);
    if let (Some(dir), Some(stem)) = (f.parent(), f.file_stem().map(|s| s.to_string_lossy().to_string())) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                let n = e.file_name().to_string_lossy().to_string();
                let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
                if n.starts_with(&stem) && matches!(ext.as_str(), "srt" | "vtt" | "ass" | "ssa") && !v.iter().any(|x| x.0 == p) {
                    let lang = n[stem.len()..n.len() - ext.len() - 1].trim_matches(['.', '_', '-', ' ']).to_string();
                    v.push((p, lang));
                }
            }
        }
    }
    v
}

async fn online_subs(app: &App, it: &Item) -> Vec<Value> {
    let (Some(t), Some(id)) = (it.meta_type.as_deref(), it.meta_id.as_deref()) else { return vec![] };
    crate::addons::subtitles(app, t, id).await
}

fn cache_dir(app: &App) -> PathBuf {
    let d = app.data.join("subs");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Produce WebVTT for one subtitle key (cached on disk after the first time).
pub async fn subtitle_vtt(app: &App, it: &Item, key: &str) -> Result<String> {
    let cached = cache_dir(app).join(format!("{}-{key}.vtt", it.id));
    if let Ok(t) = std::fs::read_to_string(&cached) { return Ok(t); }
    let n: usize = key[1..].parse().unwrap_or(0);
    let source: String = match &key[..1] {
        "e" => {
            let input = input_for(app, it).ok_or_else(|| anyhow!("file not available"))?;
            return extract(app, &input, Some(n), &cached).await;
        }
        "f" => sidecars(it).get(n).map(|s| s.0.to_string_lossy().to_string()).ok_or_else(|| anyhow!("subtitle not found"))?,
        "o" => {
            let list = online_subs(app, it).await;
            let url = list.get(n).and_then(|s| s["url"].as_str()).ok_or_else(|| anyhow!("subtitle not found"))?.to_string();
            let bytes = app.http.get(&url).timeout(Duration::from_secs(30)).send().await?.error_for_status()?.bytes().await?;
            let tmp = cache_dir(app).join(format!("{}-{key}.srt", it.id));
            std::fs::write(&tmp, &bytes)?;
            tmp.to_string_lossy().to_string()
        }
        _ => bail!("bad subtitle key"),
    };
    if source.to_lowercase().ends_with(".vtt") {
        let t = std::fs::read_to_string(&source)?;
        let _ = std::fs::write(&cached, &t);
        return Ok(t);
    }
    extract(app, &source, None, &cached).await
}

async fn extract(app: &App, input: &str, stream: Option<usize>, out: &Path) -> Result<String> {
    let mut c = cmd(&tool(app, "ffmpeg"));
    c.args(["-hide_banner", "-loglevel", "error", "-y", "-i", input]);
    if let Some(n) = stream { c.args(["-map", &format!("0:s:{n}")]); }
    c.args(["-f", "webvtt"]).arg(out);
    let o = tokio::time::timeout(Duration::from_secs(300), c.output()).await.map_err(|_| anyhow!("subtitle took too long"))??;
    if !o.status.success() {
        bail!("Couldn't convert this subtitle");
    }
    Ok(std::fs::read_to_string(out)?)
}

fn parse_ts(t: &str) -> Option<f64> {
    let t = t.trim().replace(',', ".");
    let parts: Vec<&str> = t.split(':').collect();
    let (h, m, s) = match parts.len() {
        3 => (parts[0].parse::<f64>().ok()?, parts[1].parse::<f64>().ok()?, parts[2].parse::<f64>().ok()?),
        2 => (0.0, parts[0].parse::<f64>().ok()?, parts[1].parse::<f64>().ok()?),
        _ => return None,
    };
    Some(h * 3600.0 + m * 60.0 + s)
}

fn fmt_ts(x: f64) -> String {
    let ms = (x.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// Shift cue times back by `offset` seconds (playback that started mid-file), dropping past cues.
pub fn shift_vtt(vtt: &str, offset: f64) -> String {
    if offset <= 0.0 { return vtt.to_string(); }
    let mut out = String::with_capacity(vtt.len());
    let mut skip = false;
    for line in vtt.lines() {
        if let Some((a, rest)) = line.split_once("-->") {
            let mut it = rest.trim().splitn(2, ' ');
            let b = it.next().unwrap_or("");
            let settings = it.next().unwrap_or("");
            match (parse_ts(a), parse_ts(b)) {
                (Some(s), Some(e)) if e - offset > 0.0 => {
                    skip = false;
                    out.push_str(&format!("{} --> {} {}\n", fmt_ts(s - offset), fmt_ts(e - offset), settings).trim_end());
                    out.push('\n');
                }
                (Some(_), Some(_)) => skip = true,
                _ => { out.push_str(line); out.push('\n'); }
            }
        } else if line.trim().is_empty() {
            skip = false;
            out.push('\n');
        } else if !skip {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(v: &str, bits: i64, audio: &[(&str, &str, bool)]) -> Value {
        json!({ "video": { "codec": v, "height": 1080, "bits": bits },
                "audio": audio.iter().enumerate().map(|(n, a)| json!({ "n": n, "codec": a.0, "lang": a.1, "title": "", "default": a.2 })).collect::<Vec<_>>() })
    }
    fn caps() -> Vec<String> { ["h264", "vp9", "av1", "aac", "mp3", "opus", "flac"].map(String::from).to_vec() }

    #[test]
    fn decisions() {
        assert_eq!(decide(&info("h264", 8, &[("aac", "eng", true)]), &caps(), 0, "a.mp4"), "direct");
        assert_eq!(decide(&info("h264", 8, &[("aac", "jpn", true)]), &caps(), 0, "a.mkv"), "remux");
        assert_eq!(decide(&info("h264", 8, &[("eac3", "eng", true)]), &caps(), 0, "a.mp4"), "remux");
        assert_eq!(decide(&info("hevc", 10, &[("aac", "eng", true)]), &caps(), 0, "a.mkv"), "transcode");
        assert_eq!(decide(&info("h264", 10, &[("aac", "eng", true)]), &caps(), 0, "a.mp4"), "transcode");
        assert_eq!(decide(&info("h264", 8, &[("aac", "jpn", true), ("aac", "eng", false)]), &caps(), 1, "a.mp4"), "remux");
    }

    #[test]
    fn audio_choice() {
        let i = info("h264", 8, &[("aac", "jpn", true), ("aac", "eng", false)]);
        assert_eq!(pick_audio(&i, false), 0, "original by default");
        assert_eq!(pick_audio(&i, true), 1, "dub when preferred");
    }

    #[test]
    fn vtt_shift() {
        let v = "WEBVTT\n\n00:00:05.000 --> 00:00:07.000\nGone\n\n00:01:05.500 --> 00:01:08.000 line:90%\nHello\n";
        let s = shift_vtt(v, 60.0);
        assert!(!s.contains("Gone"));
        assert!(s.contains("00:00:05.500 --> 00:00:08.000 line:90%"));
        assert!(s.contains("Hello"));
    }
}

//! "Play every file": look inside a file with ffprobe, then either play it directly or have
//! ffmpeg repackage / convert it on the fly (NVIDIA NVENC when available) into something the
//! player understands. Also: audio-track choice and subtitles (embedded, files next to the
//! video, and OpenSubtitles), shifted to match where playback started.
use crate::again::Again;
use crate::{db::Item, tools::cmd, App};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use parking_lot::Mutex;
use std::{collections::HashMap, path::{Path, PathBuf}, process::Stdio, time::Duration};
use tokio::sync::OnceCell;

#[derive(Default)]
pub struct Media {
    probes: Mutex<HashMap<String, (Value, crate::clock::Since)>>,
    nvenc: OnceCell<bool>,
    pub hw264: OnceCell<Option<&'static str>>,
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
    it.url.strip_prefix("torrent:").map(|rest| app.here(&format!("/torrent/{rest}")))
}

/// Like `probe`, but always reads the file again (for checking a file that was just made).
pub async fn probe_fresh(app: &App, input: &str) -> Result<Value> {
    app.media.probes.lock().remove(input);
    let v = probe(app, input).await;
    app.media.probes.lock().remove(input);
    v
}

pub async fn probe(app: &App, input: &str) -> Result<Value> {
    if let Some((v, t)) = app.media.probes.lock().get(input) {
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
    app.media.probes.lock().insert(input.to_string(), (v.clone(), crate::clock::Since::now()));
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
                                // (made for a screen that gets much brighter: on any other its colours are grey)
                                "hdr": matches!(st["color_transfer"].as_str(), Some("smpte2084" | "arib-std-b67")),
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
        // Cover art inside a music file (a picture "stream").
        "cover": streams.iter().any(|st| st["codec_type"] == "video" && st["disposition"]["attached_pic"].as_i64() == Some(1)),
    })
}

/// Makes the picture at most `short` lines on its short side (a tall video of 1080 by 1920 is "1080p" too), in even numbers, and
/// gives HDR ordinary colours.
pub fn smaller(info: &Value, short: i64) -> String {
    let (w, h) = (info["video"]["width"].as_i64().unwrap_or(0), info["video"]["height"].as_i64().unwrap_or(0));
    let size = if w > 0 && w < h { format!("scale='trunc(min({short},iw)/2)*2':-2") } else { format!("scale=-2:'trunc(min({short},ih)/2)*2'") };
    if info["video"]["hdr"] == true { format!("{size},zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p") } else { size }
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
    let audio_ok = info["audio"].as_array().is_none_or(|a| a.is_empty()) || has(acodec);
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
/// Text subtitles ffmpeg can turn into WebVTT while it streams.
pub fn live_sub_ok(s: &Value) -> bool {
    s["text"] == true && matches!(s["codec"].as_str().unwrap_or(""), "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text")
}

/// Where a stream's live subtitles go: `<data>/subs/live/<session>-e<n>.vtt`.
pub fn live_sub_path(app: &App, sid: &str, n: u64) -> PathBuf {
    app.data.join("subs").join("live").join(format!("{sid}-e{n}.vtt"))
}

/// Read the cues written so far, starting at byte `from`. Only whole cues are returned,
/// with the position to continue from.
pub fn live_cues(path: &Path, from: u64) -> (Vec<Value>, u64, bool) {
    let Ok(bytes) = std::fs::read(path) else { return (vec![], from, false) };
    let from = (from as usize).min(bytes.len());
    let rest = &bytes[from..];
    // Only up to the last blank line: anything after it may still be being written.
    let Some(end) = rest.windows(2).rposition(|w| w == b"\n\n") else { return (vec![], from as u64, true) };
    let done = String::from_utf8_lossy(&rest[..end + 2]).replace('\r', "");
    let mut cues = vec![];
    for block in done.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some(timing) = lines.next() else { continue };
        let (a, b) = timing.split_once("-->").unwrap_or(("", ""));
        let b = b.split_whitespace().next().unwrap_or("");
        if let (Some(s), Some(e)) = (parse_ts(a), parse_ts(b)) {
            let t: Vec<&str> = lines.collect();
            if !t.is_empty() { cues.push(json!({ "s": s, "e": e, "t": t.join("\n") })); }
        }
    }
    (cues, (from + end + 2) as u64, true)
}

pub async fn spawn_stream(app: &App, input: &str, info: &Value, mode: &str, audio_n: usize, start: f64, caps: &[String], live_sid: Option<&str>) -> Result<tokio::process::Child> {
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
    if input.starts_with("http") {
        a.extend(["-seekable".into(), "1".into()]);
    }
    if start > 0.5 {
        // Rounded up to the millisecond: `start` is often a keyframe time, and rounding down
        // would make ffmpeg go back to the keyframe before it.
        a.extend(["-ss".into(), format!("{:.3}", (start * 1000.0).ceil() / 1000.0)]);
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
    // Subtitles come out of the same run, written as the picture is read — so they're there
    // right away, even in a huge file, instead of after reading the whole thing.
    if let Some(sid) = live_sid {
        let dir = app.data.join("subs").join("live");
        let _ = std::fs::create_dir_all(&dir);
        clean_live(&dir);
        for s in info["subs"].as_array().into_iter().flatten().filter(|s| live_sub_ok(s)) {
            let n = s["n"].as_u64().unwrap_or(0);
            let p = live_sub_path(app, sid, n);
            let _ = std::fs::remove_file(&p);
            a.extend(["-map".into(), format!("0:s:{n}"), "-c:s".into(), "webvtt".into(), "-flush_packets".into(), "1".into(), "-f".into(), "webvtt".into(), p.to_string_lossy().to_string()]);
        }
    }
    let child = cmd(&tool(app, "ffmpeg")).args(&a).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|e| anyhow!("The part of Lumen that reads videos didn't start. Close Lumen and open it again ({e})"))?;
    Ok(child)
}

/// Live subtitle files from streams more than a few hours old.
fn clean_live(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(6 * 3600));
        if old { let _ = std::fs::remove_file(e.path()); }
    }
}

// ---------------- your own videos ----------------

pub const VIDEO_EXT: &[&str] = &["mkv", "mp4", "m4v", "avi", "webm", "mov", "wmv", "ts", "m2ts", "mpg", "mpeg", "flv", "3gp", "ogv"];

/// Season/episode from a file name: "S01E02", "1x02", "Episode 5", "- 05 -".
pub fn episode_of(name: &str) -> (Option<i64>, Option<i64>) {
    let n = name.to_lowercase();
    if let Some(c) = crate::re!(r"s(\d{1,2})[ ._-]?e(\d{1,4})").captures(&n) { return (c[1].parse().ok(), c[2].parse().ok()); }
    if let Some(c) = crate::re!(r"(?:^|[^\d])(\d{1,2})x(\d{2,3})(?:[^\d]|$)").captures(&n) { return (c[1].parse().ok(), c[2].parse().ok()); }
    if let Some(c) = crate::re!(r"(?:^|[^a-z])(?:episode|ep\.?|e)[ ._-]?(\d{1,4})(?:[^\d]|$)").captures(&n) { return (None, c[1].parse().ok()); }
    if let Some(c) = crate::re!(r" - (\d{1,4})(?: |\[|\(|v\d|$)").captures(&n) { return (None, c[1].parse().ok().filter(|e| !(1900..2100).contains(e))); } // ("Concert - 2019" is a year)
    (None, None)
}

fn walk_videos(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 6 || out.len() > 20000 { return; }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() { walk_videos(&p, depth + 1, out); }
        else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| VIDEO_EXT.contains(&x.to_lowercase().as_str()))
            && !p.to_string_lossy().to_lowercase().contains("sample") { out.push(p); }
    }
}

/// Bring in videos you already have (movies, shows, courses). Files stay where they are;
/// each folder becomes a group in your library, and Lumen never deletes them.
pub async fn import_folder(app: &App, folder: &str) -> Result<Value> {
    let root = PathBuf::from(folder.trim().trim_matches('"'));
    if !root.is_dir() { bail!("That folder doesn't exist"); }
    let mut files = vec![];
    walk_videos(&root, 0, &mut files);
    if files.is_empty() { bail!("No video files found in that folder"); }
    import_files(app, &root, &files).await
}

/// Made by a phone's camera or screen recorder, or sent in a chat: when, and what kind ("" = just filmed).
pub fn filmed(stem: &str) -> Option<(String, &'static str)> {
    let c = crate::re!(r"(?i)^(vid|pxl|img|mvi|video|screen[ _-]?recording|screenrecorder|recording|signal|telegram)?[-_ ]*(20\d\d)[-_.]?(0[1-9]|1[0-2])[-_.]?([0-2]\d|3[01])(?:[-_ ]+(\d{2})[-_.]?([0-5]\d)(?:[-_.]?[0-5]\d)?|[-_ ]+wa\d+)?(?:[-_ ].*|\d{3})?$").captures(stem)?;
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let g = |i: usize| c.get(i).map(|m| m.as_str()).unwrap_or("");
    let day = format!("{} {} {}", g(4).trim_start_matches('0'), MONTHS[g(3).parse::<usize>().ok()? - 1], g(2));
    let when = if g(5).is_empty() { day } else { format!("{day}, {}:{}", g(5), g(6)) };
    let low = stem.to_lowercase();
    Some((when, if low.contains("screen") { "Screen recording" } else if low.contains("-wa") { "WhatsApp" } else { "" }))
}
/// What a video on the phone is called in the library, from its file's name: "The.Lake.2019.1080p.WEB-DL" → "The Lake (2019)".
pub fn nice_title(stem: &str, episode: Option<i64>, show: &str) -> String {
    let plain = || stem.replace(['.', '_'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((when, what)) = filmed(stem) { return if what.is_empty() { when } else { format!("{what}, {when}") }; }
    if let Some(e) = episode {
        // What comes after "S01E02", without what the file is made of; else its number.
        let s = plain();
        let after = crate::re!(r"(?i)(?:s\d{1,2}\s?e\d{1,4}|\b\d{1,2}x\d{2,3}|\b(?:episode|ep|e)\s?\d{1,4}| - \d{1,4})(?:v\d)?\b(.*)$").captures(&s).map(|c| c[1].to_string()).unwrap_or_default();
        let name = crate::covers::parse_release(&format!("x {after}")).title.trim_start_matches('x').trim_matches(|c: char| c.is_whitespace() || "-–·:".contains(c)).to_string();
        return if name.is_empty() || name.eq_ignore_ascii_case(show) { format!("Episode {e}") } else { name };
    }
    // Only what looks like a release; anything else keeps the name it has.
    if crate::re!(r"(?i)\b(2160p|1080p|720p|480p|blu-?ray|bdrip|brrip|web-?dl|webrip|hdtv|dvdrip|remux|x26[45]|h\.?26[45]|hevc)\b").is_match(stem) {
        let r = crate::covers::parse_release(stem);
        if r.title.chars().count() > 1 { return match r.year { Some(y) => format!("{} ({y})", r.title), None => r.title }; }
    }
    plain()
}

/// The same for a list of files (the phone finds them itself). Ones already in the library are quick.
pub async fn import_files(app: &App, root: &Path, files: &[PathBuf]) -> Result<Value> {
    let (mut added, mut groups) = (0usize, std::collections::HashSet::new());
    for (n, f) in files.iter().enumerate() {
        let parent = f.parent().unwrap_or(root);
        // "Show/Season 1/ep.mkv" groups under "Show".
        let mut group_dir = parent.to_path_buf();
        let pname = parent.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        // (also when it's the season's folder that you added)
        if pname.starts_with("season") || pname.starts_with("s0") || pname == "specials" { if let Some(g) = parent.parent() { group_dir = g.to_path_buf(); } }
        let title = group_dir.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "My videos".into());
        let sid = app.db.upsert_source(&format!("local:{}", group_dir.display()), &title, "local", "")?;
        groups.insert(sid);
        if app.db.has_url(&format!("file:{}", f.display())) { continue; }
        if f.metadata().is_ok_and(|m| m.len() == 0) { continue; } // (a download of another app that never came)
        let stem = f.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let (mut season, episode) = episode_of(&stem);
        if season.is_none() && episode.is_some() {
            season = crate::re!(r"(?i)season[ ._-]?(\d{1,2})").captures(&pname).and_then(|c| c[1].parse().ok());
        }
        let duration = probe(app, &f.to_string_lossy()).await.ok().and_then(|v| v["duration"].as_f64());
        let e = crate::db::Entry { url: format!("file:{}", f.display()), title: nice_title(&stem, episode, &title), duration, season, episode, idx: n as i64, ..Default::default() };
        let (id, new) = app.db.insert_item(sid, &e)?;
        app.db.set_local_done(id, &f.to_string_lossy());
        if new { added += 1; }
    }
    Ok(json!({ "files": files.len(), "added": added, "groups": groups.len() }))
}

// ---------------- subtitles ----------------

/// All subtitles for an item: embedded text tracks, files next to the video, and OpenSubtitles.
pub async fn subtitle_list(app: &App, it: &Item, info: Option<&Value>) -> Vec<Value> {
    let mut out = vec![];
    if let Some(info) = info {
        for s in info["subs"].as_array().into_iter().flatten().filter(|s| s["text"] == true) {
            let lang = s["lang"].as_str().unwrap_or("").to_string();
            let title = s["title"].as_str().unwrap_or("").to_string();
            let key = format!("e{}", s["n"]);
            let ready = cached_vtt(&sub_cache(app, it, &key)).is_some();
            out.push(json!({ "key": key, "lang": lang, "label": label(&lang, &title, "in file"), "eng": is_english(&lang, &title), "forced": s["forced"], "ready": ready, "live": live_sub_ok(s) }));
        }
    }
    for (n, x) in crate::subs::here(app, it)["list"].as_array().into_iter().flatten().enumerate() {
        let lang = x["lang"].as_str().unwrap_or("").to_string();
        out.push(json!({ "key": format!("f{n}"), "lang": lang, "label": label(&lang, x["title"].as_str().unwrap_or(""), "file"), "eng": is_english(&lang, ""), "forced": x["title"] == "only foreign lines" }));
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
        "" | "und" => "Unknown", other => match crate::subs::LANGS.iter().find(|l| l.0 == crate::subs::code(other)) { Some(l) => l.2, None => other },
    };
    name.to_string()
}

/// The files with subtitles that came with a video, or stand next to it: (file, language, what kind).
pub fn sidecars(it: &Item) -> Vec<(PathBuf, String, &'static str)> {
    let mut v: Vec<(PathBuf, String, &'static str)> = it.subs.as_array().into_iter().flatten()
        .filter_map(|s| Some((PathBuf::from(s["path"].as_str()?), s["lang"].as_str().unwrap_or("").to_string(), "")))
        .collect();
    for (p, l, k) in crate::subs::beside(Path::new(&it.file)) { if !v.iter().any(|x| x.0 == p) { v.push((p, l.into(), k)); } }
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
/// One lock per subtitle file being made, so two requests never write the same file at once.
fn sub_lock(key: &Path) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    static L: std::sync::OnceLock<Mutex<HashMap<PathBuf, std::sync::Arc<tokio::sync::Mutex<()>>>>> = std::sync::OnceLock::new();
    L.get_or_init(Default::default).lock().entry(key.to_path_buf()).or_default().clone()
}

fn cached_vtt(p: &Path) -> Option<String> {
    let t = std::fs::read_to_string(p).ok()?;
    t.trim_start_matches('\u{feff}').starts_with("WEBVTT").then_some(t)
}

fn sub_cache(app: &App, it: &Item, key: &str) -> PathBuf {
    // ".v2": older versions could leave half-made files behind; those are ignored.
    cache_dir(app).join(format!("{}-{key}.v2.vtt", it.id))
}

/// Pull every text subtitle out of a file in one read (big movies take a while to read through),
/// in the background — a player that stops waiting doesn't stop it.
pub async fn extract_embedded(app: &App, it: &Item, input: &str, info: &Value) -> Result<()> {
    let first = sub_cache(app, it, "e");
    let lock = sub_lock(&first);
    let _g = lock.lock().await;
    let todo: Vec<u64> = info["subs"].as_array().into_iter().flatten()
        .filter(|s| s["text"] == true).filter_map(|s| s["n"].as_u64())
        .filter(|n| cached_vtt(&sub_cache(app, it, &format!("e{n}"))).is_none()).collect();
    if todo.is_empty() { return Ok(()); }
    let mut c = cmd(&tool(app, "ffmpeg"));
    c.args(["-hide_banner", "-loglevel", "error", "-y", "-i", input]);
    let mut parts = vec![];
    for n in &todo {
        let out = sub_cache(app, it, &format!("e{n}"));
        let part = out.with_extension("part");
        c.args(["-map", &format!("0:s:{n}"), "-f", "webvtt"]).arg(&part);
        parts.push((part, out));
    }
    let job = tokio::spawn(async move { tokio::time::timeout(Duration::from_secs(900), c.output()).await });
    let o = job.await?.map_err(|_| anyhow!("Reading the subtitles took too long"))??;
    for (part, out) in &parts {
        if o.status.success() && cached_vtt(part).is_some() { let _ = std::fs::rename(part, out); } else { let _ = std::fs::remove_file(part); }
    }
    if !o.status.success() { bail!("Couldn't read the subtitles in this file: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("")); }
    Ok(())
}

pub async fn subtitle_vtt(app: &App, it: &Item, key: &str) -> Result<String> {
    let cached = sub_cache(app, it, key);
    if let Some(t) = cached_vtt(&cached) { return Ok(t); }
    let n: usize = key.get(1..).and_then(|x| x.parse().ok()).unwrap_or(0);
    let source: String = match key.get(..1).unwrap_or("") {
        "e" => {
            let input = input_for(app, it).ok_or_else(|| anyhow!("That file isn't on your phone any more"))?;
            let info = probe(app, &input).await?;
            extract_embedded(app, it, &input, &info).await?;
            return cached_vtt(&cached).ok_or_else(|| anyhow!("This subtitle couldn't be read"));
        }
        "f" => {
            let l = crate::subs::here(app, it);
            let f = l["list"][n]["path"].as_str().ok_or_else(|| anyhow!("subtitle not found"))?.to_string();
            // (one that came with a link is still on the internet)
            if f.starts_with("http") { crate::subs::take(app, it.id, &f, l["list"][n]["lang"].as_str().unwrap_or(""), "", false).await?["path"].as_str().unwrap_or("").to_string() } else { f }
        }
        "o" => {
            let list = online_subs(app, it).await;
            let s = list.get(n).ok_or_else(|| anyhow!("subtitle not found"))?;
            crate::subs::take(app, it.id, s["url"].as_str().unwrap_or(""), s["lang"].as_str().unwrap_or(""), "", false).await?["path"].as_str().unwrap_or("").to_string()
        }
        "y" => {
            let list = crate::ytdlp::subtitles(app, it).await?;
            let url = list.get(n).and_then(|s| s["url"].as_str()).ok_or_else(|| anyhow!("subtitle not found"))?.to_string();
            let t = crate::again::UpTo::text_up_to(app.http.get(&url).timeout(Duration::from_secs(30)).again().await?.error_for_status()?, 20 << 20).await?;
            let t = clean_youtube_vtt(&t);
            if !t.starts_with("WEBVTT") { bail!("YouTube sent no subtitles"); }
            let _ = crate::write_whole(&cached, &t);
            return Ok(t);
        }
        _ => bail!("bad subtitle key"),
    };
    let lock = sub_lock(&cached);
    let _g = lock.lock().await;
    if let Some(t) = cached_vtt(&cached) { return Ok(t); }
    if source.to_lowercase().ends_with(".vtt") {
        let t = std::fs::read_to_string(&source)?;
        let t = if t.contains("<c>") || t.contains("<c.") { clean_youtube_vtt(&t) } else { t };
        let _ = crate::write_whole(&cached, &t);
        return Ok(t);
    }
    let mut c = cmd(&tool(app, "ffmpeg"));
    let part = cached.with_extension("part");
    c.args(["-hide_banner", "-loglevel", "error", "-y", "-i", &source, "-f", "webvtt"]).arg(&part);
    let o = tokio::spawn(async move { tokio::time::timeout(Duration::from_secs(120), c.output()).await }).await?
        .map_err(|_| anyhow!("subtitle took too long"))??;
    if !o.status.success() || cached_vtt(&part).is_none() { let _ = std::fs::remove_file(&part); bail!("Couldn't convert this subtitle"); }
    std::fs::rename(&part, &cached)?;
    cached_vtt(&cached).ok_or_else(|| anyhow!("Couldn't convert this subtitle"))
}

/// YouTube's automatic captions repeat each line as the next one rolls in, with word-timing tags.
/// Keep each line once, without the tags.
pub fn clean_youtube_vtt(vtt: &str) -> String {
    let tag = crate::re!(r"<[^>]+>");
    let mut out = String::from("WEBVTT\n\n");
    let mut prev: Vec<String> = vec![];
    let mut block: Vec<&str> = vec![];
    let flush = |block: &mut Vec<&str>, prev: &mut Vec<String>, out: &mut String| {
        if let Some(pos) = block.iter().position(|l| l.contains("-->")) {
            let timing = block[pos];
            let timing = timing.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
            let lines: Vec<String> = block[pos + 1..].iter().map(|l| tag.replace_all(l, "").trim().to_string()).filter(|l| !l.is_empty()).collect();
            let fresh: Vec<String> = lines.iter().filter(|l| !prev.contains(l)).cloned().collect();
            if !fresh.is_empty() {
                out.push_str(&timing); out.push('\n');
                out.push_str(&fresh.join("\n")); out.push_str("\n\n");
            }
            if !lines.is_empty() { *prev = lines; }
        }
        block.clear();
    };
    for line in vtt.lines() {
        if line.trim().is_empty() { flush(&mut block, &mut prev, &mut out); } else { block.push(line); }
    }
    flush(&mut block, &mut prev, &mut out);
    out
}

/// The keyframe at or just before `t`: a repackaged stream can only start the picture there,
/// so starting exactly there keeps sound, picture, clock and subtitles together.
pub async fn keyframe_before(app: &App, input: &str, t: f64) -> f64 {
    if t <= 0.5 { return 0.0; }
    for back in [12.0, 40.0, 150.0] {
        let from = (t - back).max(0.0);
        let out = tokio::time::timeout(Duration::from_secs(20), cmd(&tool(app, "ffprobe"))
            .args(["-v", "error", "-select_streams", "v:0", "-read_intervals", &format!("{from:.3}%{:.3}", t + 0.05),
                   "-show_entries", "packet=pts_time,flags", "-of", "csv=p=0", input]).output()).await;
        let Ok(Ok(o)) = out else { return t };
        let best = String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| {
            let mut p = l.split(',');
            let pts: f64 = p.next()?.trim().parse().ok()?;
            p.next()?.contains('K').then_some(pts)
        }).filter(|p| *p <= t + 0.02).fold(None, |m: Option<f64>, p| Some(m.map_or(p, |m| m.max(p))));
        if let Some(k) = best { return k.max(0.0); }
        if from <= 0.0 { break; }
    }
    t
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
                    out.push_str(format!("{} --> {} {}\n", fmt_ts(s - offset), fmt_ts(e - offset), settings).trim_end());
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
    fn names_of_your_own_files() {
        for (a, b) in [("20261225_120000", "25 Dec 2026, 12:00"), ("VID_20260703_090501", "3 Jul 2026, 09:05"), ("PXL_20260703_090501123", "3 Jul 2026, 09:05"), ("VID-20261225-WA0003", "WhatsApp, 25 Dec 2026"),
            ("Screen_Recording_20260102_101112_YouTube", "Screen recording, 2 Jan 2026, 10:11"), ("The.Lake.2019.1080p.WEB-DL.x264-GRP", "The Lake (2019)"), ("Beach (2019)", "Beach (2019)"),
            ("My_holiday.film", "My holiday film"), ("2001 A Space Odyssey 1968 1080p", "2001 A Space Odyssey (1968)"), ("Concert - 2019", "Concert - 2019"), ("20 years later", "20 years later")] {
            assert_eq!(nice_title(a, episode_of(a).1, "Camera"), b, "{a}");
        }
        for (a, b) in [("Kind Regards S01E02", "Episode 2"), ("Kind.Regards.S01E02.The.Lake.1080p.WEB", "The Lake"), ("[Group] Small Machines - 07 [1080p]", "Episode 7"), ("Kind Regards 1x04 - Salt", "Salt")] {
            assert_eq!(nice_title(a, episode_of(a).1, "Kind Regards"), b, "{a}");
        }
    }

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
    fn youtube_captions() {
        let raw = "WEBVTT\nKind: captions\n\n00:00:00.000 --> 00:00:02.000 align:start position:0%\nhello<00:00:00.500><c> world</c>\n\n00:00:02.000 --> 00:00:02.010 align:start position:0%\nhello world\n\n00:00:02.010 --> 00:00:04.000 align:start position:0%\nhello world\nhow<c> are</c> you\n";
        let c = clean_youtube_vtt(raw);
        assert_eq!(c.matches("hello world").count(), 1, "{c}");
        assert!(c.contains("00:00:02.010 --> 00:00:04.000\nhow are you"), "{c}");
        assert!(!c.contains("<c>"));
    }
    #[test]
    fn episodes() {
        assert_eq!(episode_of("Show.Name.S02E05.1080p"), (Some(2), Some(5)));
        assert_eq!(episode_of("show 1x07 title"), (Some(1), Some(7)));
        assert_eq!(episode_of("[Group] Anime - 12 [1080p]"), (None, Some(12)));
        assert_eq!(episode_of("Episode 3 - Start"), (None, Some(3)));
        assert_eq!(episode_of("The Movie 2019"), (None, None));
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

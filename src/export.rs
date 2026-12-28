//! Export: turn what you downloaded into files that play anywhere — a phone, Windows, a TV,
//! a USB stick — as jobs in Downloads (progress, pause, cancel, retry). Plus the storage
//! manager: what takes space, and safe ways to free it.
use crate::{db::Item, jobs::Job, media, tools::{cmd, safe_name}, App};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tokio::sync::oneshot;

pub struct Profile {
    pub id: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
    pub audio: bool,
    pub ext: &'static str,
    pub folder: &'static str,
}

pub const PROFILES: &[Profile] = &[
    Profile { id: "phone", name: "Phone (MP4)", hint: "Plays on any phone, tablet, Windows and TV. Keeps the quality up to 1080p; subtitles included.", audio: false, ext: "mp4", folder: "Phone" },
    Profile { id: "phone-small", name: "Phone, small file (720p)", hint: "About a third of the size. Good for lots of episodes on the phone.", audio: false, ext: "mp4", folder: "Phone (small)" },
    Profile { id: "windows", name: "Windows & TV (MKV, all tracks)", hint: "Every audio track and subtitle kept, nothing re-encoded. Quick. For VLC, Windows Media Player, TVs.", audio: false, ext: "mkv", folder: "Windows" },
    Profile { id: "mp3", name: "MP3 (320 kbps)", hint: "Works on everything, with cover art and tags.", audio: true, ext: "mp3", folder: "Music (MP3)" },
    Profile { id: "m4a", name: "AAC / M4A (256 kbps)", hint: "Smaller than MP3 at the same quality; great on phones.", audio: true, ext: "m4a", folder: "Music (M4A)" },
    Profile { id: "opus", name: "Opus (small)", hint: "Smallest files that still sound good. Android, VLC, browsers.", audio: true, ext: "opus", folder: "Music (Opus)" },
    Profile { id: "flac", name: "FLAC (lossless)", hint: "No quality lost from the file you have. Big files.", audio: true, ext: "flac", folder: "Music (FLAC)" },
    Profile { id: "original", name: "Original file (copy)", hint: "The file exactly as downloaded, copied to your export folder.", audio: false, ext: "", folder: "Files" },
];

pub fn profile(id: &str) -> Option<&'static Profile> { PROFILES.iter().find(|p| p.id == id) }

pub fn profiles_json() -> Value {
    Value::Array(PROFILES.iter().map(|p| json!({ "id": p.id, "name": p.name, "hint": p.hint, "audio": p.audio })).collect())
}

/// Where exports go: your chosen folder, or Exports inside the library folder.
pub fn root(app: &App) -> PathBuf {
    let s = app.settings();
    if !s.export_dir.trim().is_empty() { PathBuf::from(s.export_dir.trim()) } else { PathBuf::from(&s.media_dir).join("Exports") }
}

pub fn is_audio_item(it: &Item) -> bool {
    it.section == "music" || it.section == "audiobook" || it.is_audio
}

/// Set by the phone app: puts a finished file where every app can see it (Downloads/Lumen on
/// Android), given the file, a sub-folder and a name. Lumen's own copy goes afterwards.
pub type Save = fn(&Path, &str, &str) -> Result<()>;
pub static SAVE: std::sync::OnceLock<Save> = std::sync::OnceLock::new();

/// Hands a finished export (and the subtitle files next to it) to `SAVE`, if there is one.
async fn hand_over(app: &App, jid: u64, dest: &Path, extras: Vec<PathBuf>) -> Result<Option<String>> {
    let Some(save) = SAVE.get().copied() else { return Ok(None) };
    app.jobs.update(jid, |j| { j.stage = "saving to Downloads".into(); j.speed.clear(); j.eta.clear(); });
    let base = root(app);
    let dest = dest.to_path_buf();
    tokio::task::spawn_blocking(move || {
        // "Phone/My Show" → "My Show": on a phone the kind of file doesn't need its own folder.
        let folder: PathBuf = dest.parent().and_then(|p| p.strip_prefix(&base).ok()).map(|p| p.components().skip(1).collect()).unwrap_or_default();
        let folder = folder.to_string_lossy().replace('\\', "/");
        let files: Vec<PathBuf> = std::iter::once(dest).chain(extras).filter(|f| f.is_file()).collect();
        let r = files.iter().try_for_each(|f| save(f, &folder, &f.file_name().unwrap_or_default().to_string_lossy()));
        for f in &files { let _ = std::fs::remove_file(f); }
        if let Some(d) = files[0].parent() { let _ = std::fs::remove_dir(d); } // only when empty
        r.map(|_| Some(if folder.is_empty() { "Downloads/Lumen".to_string() } else { format!("Downloads/Lumen/{folder}") }))
    }).await?
}

/// Queue exports for these items. Returns how many were queued.
pub fn enqueue(app: &App, ids: &[i64], profile_id: &str) -> Result<usize> {
    let p = profile(profile_id).ok_or_else(|| anyhow!("Unknown export format"))?;
    let mut n = 0;
    for id in ids {
        let Some(it) = app.db.item(*id) else { continue };
        if it.status != "done" || it.file.is_empty() || !Path::new(&it.file).is_file() { continue; }
        // Video formats for videos, audio formats for anything (a video can become an MP3).
        if !p.audio && p.id != "original" && is_audio_item(&it) { continue; }
        // ("Episode 1" alone doesn't say of what)
        let what = match (it.season, it.episode) { (Some(s), Some(e)) if !it.source_title.is_empty() => format!("{} S{s} E{e}", it.source_title), _ => it.title.clone() };
        let title = format!("{what} → {}", p.name);
        app.jobs.add(Job { kind: "export".into(), url: format!("item:{}", it.id), preset: p.id.into(), title, ..Default::default() });
        n += 1;
    }
    if n == 0 { bail!("Nothing to export. Download these first (picture and book formats are under the Read section)"); }
    Ok(n)
}

fn out_path(app: &App, it: &Item, p: &Profile) -> PathBuf {
    let src = PathBuf::from(&it.file);
    let stem = src.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| it.title.clone());
    let group = if is_audio_item(it) && !it.album.is_empty() { it.album.clone() } else if !it.source_title.is_empty() { it.source_title.clone() } else { String::new() };
    let mut dir = root(app).join(p.folder);
    if !group.is_empty() && !group.starts_with("lumen:") { dir = dir.join(safe_name(&group)); }
    let ext = if p.ext.is_empty() { src.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_default() } else { p.ext.to_string() };
    // Songs are named "Artist - Title", like most music apps expect.
    let name = if it.section == "music" && p.audio && !it.title.is_empty() {
        if it.artist.is_empty() || it.title.contains(&it.artist) { it.title.clone() } else { format!("{} - {}", it.artist, it.title) }
    } else { stem };
    dir.join(format!("{}.{ext}", safe_name(&name)))
}

/// Which H.264 hardware encoder this PC has (NVIDIA, Intel, AMD), if any.
async fn hw_h264(app: &App) -> Option<&'static str> {
    *app.media.hw264.get_or_init(|| async {
        for enc in ["h264_nvenc", "h264_qsv", "h264_amf"] {
            let out = cmd(&media::tool(app, "ffmpeg"))
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=black:s=256x256:d=0.2", "-c:v", enc, "-f", "null", "-"])
                .output().await;
            if matches!(out, Ok(o) if o.status.success()) { return Some(enc); }
        }
        None
    }).await
}

/// Sound exports. Input 0 is the sound (read with `-vn`, so a cover picture can't get in the way);
/// the cover, if wanted, comes from input 1 (the same file read again with `-an`).
/// `meta` is the input whose title/artist/album tags are kept.
pub fn plan_audio(p: &Profile, cover: bool, meta: usize) -> Vec<String> {
    let s = |x: &[&str]| x.iter().map(|y| y.to_string()).collect::<Vec<_>>();
    let mut a = s(&["-map", "0:a:0"]);
    if cover && p.id != "opus" { a.extend(s(&["-map", "1:v:0", "-c:v", "copy", "-disposition:v:0", "attached_pic"])); }
    a.extend(match p.id {
        "mp3" => s(&["-c:a", "libmp3lame", "-b:a", "320k", "-id3v2_version", "3"]),
        "m4a" => s(&["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"]),
        "opus" => s(&["-c:a", "libopus", "-b:a", "128k"]),
        _ => s(&["-c:a", "flac"]),
    });
    a.extend(["-map_metadata".into(), meta.to_string()]);
    a
}

/// The ffmpeg arguments for one export (after `-i input` and any subtitle inputs).
pub fn plan(p: &Profile, info: &Value, sidecars: usize, hw: Option<&str>) -> Vec<String> {
    let s = |x: &[&str]| x.iter().map(|y| y.to_string()).collect::<Vec<_>>();
    let has_video = !info["video"].is_null();
    let audio_n = info["audio"].as_array().map_or(0, |a| a.len());
    let mut a: Vec<String> = vec![];
    if p.audio { return plan_audio(p, info["cover"] == true, 0); }
    if p.id == "windows" {
        // Everything, untouched, in a container that holds anything.
        a.extend(s(&["-map", "0", "-c", "copy"]));
        for i in 0..sidecars { a.extend(["-map".into(), format!("{}:s:0", i + 1)]); }
        a.extend(s(&["-map_metadata", "0"]));
        return a;
    }
    // phone / phone-small: H.264 + AAC in MP4.
    let max_h: i64 = if p.id == "phone-small" { 720 } else { 1080 };
    let codec = info["video"]["codec"].as_str().unwrap_or("");
    let bits = info["video"]["bits"].as_i64().unwrap_or(8);
    let h = { let v = |k: &str| info["video"][k].as_i64().unwrap_or(0); if v("width") > 0 { v("width").min(v("height")) } else { v("height") } }; // (its short side)
    if has_video { a.extend(s(&["-map", "0:v:0"])); }
    // Every audio track, so dubbed and original both come along.
    if audio_n > 0 { a.extend(s(&["-map", "0:a"])); }
    let text_subs: Vec<u64> = info["subs"].as_array().map(|x| x.iter().filter(|t| t["text"] == true).filter_map(|t| t["n"].as_u64()).collect()).unwrap_or_default();
    for n in &text_subs { a.extend(["-map".into(), format!("0:s:{n}")]); }
    for i in 0..sidecars { a.extend(["-map".into(), format!("{}:s:0", i + 1)]); }
    if has_video {
        if codec == "h264" && bits <= 8 && h <= max_h {
            a.extend(s(&["-c:v", "copy"]));
        } else {
            let scale = crate::media::smaller(info, max_h);
            match hw {
                Some("h264_nvenc") => a.extend(s(&["-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", if max_h == 720 { "27" } else { "23" }, "-b:v", "0"])),
                Some("h264_qsv") => a.extend(s(&["-c:v", "h264_qsv", "-global_quality", if max_h == 720 { "27" } else { "23" }])),
                Some("h264_amf") => a.extend(s(&["-c:v", "h264_amf", "-quality", "balanced", "-rc", "cqp", "-qp_i", "23", "-qp_p", "25"])),
                _ => a.extend(s(&["-c:v", "libx264", "-preset", "faster", "-crf", if max_h == 720 { "26" } else { "21" }])),
            }
            a.extend(["-vf".into(), scale, "-pix_fmt".into(), "yuv420p".into(), "-profile:v".into(), "high".into()]);
        }
    }
    if audio_n > 0 {
        let all_aac = info["audio"].as_array().is_some_and(|x| x.iter().all(|t| t["codec"] == "aac"));
        if all_aac && p.id == "phone" { a.extend(s(&["-c:a", "copy"])); }
        else { a.extend(s(&["-c:a", "aac", "-b:a", if p.id == "phone-small" { "128k" } else { "192k" }, "-ac", "2"])); }
    }
    if !text_subs.is_empty() || sidecars > 0 { a.extend(s(&["-c:s", "mov_text"])); }
    a.extend(s(&["-map_metadata", "0", "-movflags", "+faststart"]));
    a
}

/// (Not the ones that are pictures, and not the odd kinds a phone's players can't show.)
fn sidecar_subs(app: &App, it: &Item) -> Vec<(PathBuf, String)> {
    crate::subs::here(app, it)["list"].as_array().into_iter().flatten().map(|x| (PathBuf::from(x["path"].as_str().unwrap_or("")), x["lang"].as_str().unwrap_or("").to_string()))
        .filter(|(p, _)| p.is_file() && p.extension().is_some_and(|e| ["srt", "vtt", "ass", "ssa"].iter().any(|x| e.eq_ignore_ascii_case(x)))).collect()
}

/// Run one export job.
pub async fn run(app: &App, job: &Job, cancel: oneshot::Receiver<()>) -> Result<()> {
    let id: i64 = job.url.strip_prefix("item:").and_then(|x| x.parse().ok()).ok_or_else(|| anyhow!("missing item"))?;
    let it = app.db.item(id).ok_or_else(|| anyhow!("It was removed from your library"))?;
    if job.preset.starts_with(crate::ears::TAG) { return crate::ears::run(app, job, &it, cancel).await; }
    if let Some(w) = crate::clips::Want::parse(&job.preset) { return crate::clips::run(app, job, &it, w, cancel).await; }
    if it.status != "done" || !Path::new(&it.file).is_file() { bail!("The downloaded file is gone. Download it again first"); }
    let p = profile(&job.preset).ok_or_else(|| anyhow!("Unknown export format"))?;
    let dest = out_path(app, &it, p);
    if let Some(d) = dest.parent() { std::fs::create_dir_all(d).map_err(|e| anyhow!("Couldn't make the export folder {}: {e}", d.display()))?; }
    let jid = job.id;
    if p.id == "original" {
        app.jobs.update(jid, |j| j.stage = "copying".into());
        let (src, d) = (PathBuf::from(&it.file), dest.clone());
        let mut copying = tokio::task::spawn_blocking(move || crate::copy_file(&src, &d));
        tokio::select! {
            r = &mut copying => { r??; }
            // (it can't be stopped halfway: what it makes goes as soon as it's there)
            _ = cancel => { tokio::spawn(async move { let _ = copying.await; let _ = std::fs::remove_file(&dest); }); bail!("Cancelled"); }
        }
        let mut extras = vec![];
        for (s, _) in sidecar_subs(app, &it) {
            if let Some(n) = s.file_name() { let to = dest.with_file_name(n); if crate::copy_file(&s, &to).is_ok() { extras.push(to); } }
        }
        finish(app, jid, &dest, extras).await?;
        return Ok(());
    }
    let info = media::probe(app, &it.file).await?;
    if p.audio && info["audio"].as_array().is_none_or(|a| a.is_empty()) { bail!("This file has no sound to export"); }
    let duration = info["duration"].as_f64().unwrap_or(0.0);
    let subs = if p.audio { vec![] } else { sidecar_subs(app, &it) };
    let hw = if p.audio || p.id == "windows" { None } else { hw_h264(app).await };
    // Write to a temporary name first, so a stopped export never leaves a broken file behind.
    let part = dest.with_file_name(format!("{}.part.{}", dest.file_stem().unwrap_or_default().to_string_lossy(), dest.extension().unwrap_or_default().to_string_lossy()));
    let wav = dest.with_file_name(format!("{}.part.wav", dest.file_stem().unwrap_or_default().to_string_lossy()));
    // with_cover: include the cover picture. from_wav: sound comes from an unpacked WAV (the safe way).
    let attempt = |with_cover: bool, from_wav: bool| {
        let mut c = cmd(&media::tool(app, "ffmpeg"));
        crate::tools::calmly(&mut c);
        c.args(["-hide_banner", "-nostats", "-loglevel", "error", "-y", "-progress", "pipe:1"]);
        if p.audio {
            // (a picture and names you gave it yourself go along)
            let mine = crate::songs::own_cover(app, it.id).filter(|_| with_cover && !from_wav && p.id != "opus");
            let cover = with_cover && info["cover"] == true && p.id != "opus" || mine.is_some();
            if from_wav { c.arg("-i").arg(&wav); } else { c.args(["-vn", "-sn", "-dn", "-i"]).arg(&it.file); }
            if let Some(m) = &mine { c.arg("-i").arg(m); } else if cover || from_wav { c.args(["-an", "-sn", "-dn", "-i"]).arg(&it.file); }
            c.args(plan_audio(p, cover, if from_wav { 1 } else { 0 }));
            c.args(crate::songs::names(app, &it));
            c.arg(&part);
            return c;
        }
        c.arg("-i").arg(&it.file);
        for (s, _) in &subs { c.arg("-i").arg(s); }
        let mut info2 = info.clone();
        if !with_cover { info2["video"] = Value::Null; info2["cover"] = Value::Bool(false); }
        c.args(plan(p, &info2, subs.len(), hw));
        for (i, (_, lang)) in subs.iter().enumerate() {
            if !lang.is_empty() {
                let n = info["subs"].as_array().map_or(0, |x| x.iter().filter(|t| p.id == "windows" || t["text"] == true).count()) + i;
                c.arg(format!("-metadata:s:s:{n}")).arg(format!("language={lang}"));
            }
        }
        c.arg(&part);
        c
    };
    let on_line = |l: &str| {
        if let Some(us) = l.strip_prefix("out_time_us=").or_else(|| l.strip_prefix("out_time_ms=")) {
            if let (Ok(us), true) = (us.trim().parse::<f64>(), duration > 0.0) {
                let pct = (us / 1e6 / duration * 100.0).clamp(0.0, 99.5) as f32;
                app.jobs.update(jid, |j| { j.progress = pct; j.stage = "converting".into(); });
            }
        } else if let Some(sp) = l.strip_prefix("speed=") {
            let sp = sp.trim().to_string();
            if sp != "N/A" { app.jobs.update(jid, |j| j.speed = sp); }
        }
    };
    app.jobs.update(jid, |j| j.stage = if hw.is_some() { format!("converting ({})", hw.unwrap_or("").trim_start_matches("h264_")) } else { "converting".into() });
    // One cancel for whichever ffmpeg run is going (there can be a second try without a cover).
    let token = tokio_util::sync::CancellationToken::new();
    let t2 = token.clone();
    let fwd = tokio::spawn(async move { if cancel.await.is_ok() { t2.cancel(); } });
    let rx = || {
        let (tx, rx) = oneshot::channel::<()>();
        let t = token.clone();
        tokio::spawn(async move { t.cancelled().await; let _ = tx.send(()); });
        rx
    };
    let res = crate::jobs::run_tool_pub(attempt(true, false), rx(), on_line).await;
    let mut res = match res {
        // Some cover pictures can't go into some formats — try again without the picture.
        Ok((false, _)) if p.audio && info["cover"] == true && !token.is_cancelled() => crate::jobs::run_tool_pub(attempt(false, false), rx(), on_line).await,
        r => r,
    };
    // Check the result really has its sound (and picture) and full length.
    if matches!(res, Ok((true, _))) && !token.is_cancelled() {
        if let Err(why) = verify(app, &part, &info, p).await {
            eprintln!("export check failed for {}: {why}", dest.display());
            res = if p.audio {
                // Safer way: unpack the sound first, then encode that.
                app.jobs.update(jid, |j| { j.stage = "converting (careful mode)".into(); j.progress = 0.0; });
                let mut un = cmd(&media::tool(app, "ffmpeg"));
                un.args(["-hide_banner", "-nostats", "-loglevel", "error", "-y", "-progress", "pipe:1", "-vn", "-sn", "-dn", "-i"]).arg(&it.file)
                    .args(["-map", "0:a:0", "-c:a", "pcm_s16le"]).arg(&wav);
                match crate::jobs::run_tool_pub(un, rx(), |_: &str| {}).await {
                    Ok((true, _)) => {
                        let r = crate::jobs::run_tool_pub(attempt(true, true), rx(), on_line).await;
                        match r {
                            Ok((true, x)) => match verify(app, &part, &info, p).await {
                                Ok(()) => Ok((true, x)),
                                Err(w) => Ok((false, vec![format!("The exported file came out wrong ({w})")])),
                            },
                            other => other,
                        }
                    }
                    other => other,
                }
            } else {
                Ok((false, vec![format!("The exported file came out wrong ({why}) — try another format")]))
            };
            let _ = std::fs::remove_file(&wav);
        }
    }
    fwd.abort();
    token.cancel(); // lets the little helper tasks finish
    match res {
        Ok((true, _)) => {
            if dest.exists() { let _ = std::fs::remove_file(&dest); }
            std::fs::rename(&part, &dest)?;
            // Also keep subtitle files next to the video: many phone players look for them.
            let mut extras = vec![];
            if !p.audio {
                for (s, lang) in &subs {
                    let ext = s.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "srt".into());
                    let stem = dest.file_stem().unwrap_or_default().to_string_lossy().to_string();
                    let name = if lang.is_empty() { format!("{stem}.{ext}") } else { format!("{stem}.{lang}.{ext}") };
                    let to = dest.with_file_name(name);
                    if crate::copy_file(s, &to).is_ok() { extras.push(to); }
                }
            }
            finish(app, jid, &dest, extras).await
        }
        Ok((false, errs)) => { let _ = std::fs::remove_file(&part); bail!("{}", errs.first().cloned().unwrap_or_else(|| "ffmpeg couldn't convert this file".into())) }
        Err(e) => { let _ = std::fs::remove_file(&part); Err(e) }
    }
}

/// Does the exported file have what it should: sound (and picture for videos), about the full length?
async fn verify(app: &App, file: &Path, src: &Value, p: &Profile) -> Result<()> {
    let got = media::probe_fresh(app, &file.to_string_lossy()).await.map_err(|e| anyhow!("can't be read: {e}"))?;
    let src_audio = src["audio"].as_array().is_some_and(|a| !a.is_empty());
    if (p.audio || src_audio) && got["audio"].as_array().is_none_or(|a| a.is_empty()) { bail!("no sound in it"); }
    if !p.audio && !src["video"].is_null() && got["video"].is_null() { bail!("no picture in it"); }
    let (want, have) = (src["duration"].as_f64().unwrap_or(0.0), got["duration"].as_f64().unwrap_or(0.0));
    if want > 2.0 && have < want * 0.9 { bail!("only {have:.0} of {want:.0} seconds"); }
    Ok(())
}

pub(crate) async fn finish(app: &App, jid: u64, dest: &Path, extras: Vec<PathBuf>) -> Result<()> {
    let size = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    let name = dest.file_name().unwrap_or_default().to_string_lossy().to_string();
    let shown = hand_over(app, jid, dest, extras).await?.map(|d| format!("{d}/{name}")).unwrap_or_else(|| dest.to_string_lossy().to_string());
    app.jobs.update(jid, |j| { j.out = shown.clone(); j.stage = format!("saved · {}", crate::measure::size(size)); });
    Ok(())
}


/// A finished export's file, if it's still inside an export folder (for downloading it to a phone).
pub fn job_file(app: &App, job: &Job) -> Option<PathBuf> {
    if job.kind != "export" || job.out.is_empty() { return None; }
    let p = PathBuf::from(&job.out);
    let r = root(app);
    (p.is_file() && p.starts_with(&r)).then_some(p)
}

// ======================= storage =======================

/// What a file really takes: a half-watched movie's file is as long as the movie, but mostly empty.
fn taken(m: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    { use std::os::unix::fs::MetadataExt; (m.blocks() * 512).min(m.len()) }
    #[cfg(not(unix))]
    m.len()
}

pub(crate) fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten().map(|e| match e.file_type() {
        Ok(t) if t.is_dir() => dir_size(&e.path()),
        Ok(t) if t.is_file() => e.metadata().map(|m| taken(&m)).unwrap_or(0),
        _ => 0,
    }).sum()
}

fn file_size(p: &str) -> u64 {
    let pb = Path::new(p);
    if pb.is_dir() { dir_size(pb) } else { std::fs::metadata(pb).map(|m| m.len()).unwrap_or(0) }
}

pub fn section_label(s: &str) -> &'static str {
    match s { "music" => "Music", "book" => "Books", "manga" | "comic" => "Manga & comics", "novel" => "Novels", "audiobook" => "Audiobooks", _ => "Videos & podcasts" }
}

/// Free and total space on the drive that holds this folder.
pub fn disk_space(p: &Path) -> Option<(u64, u64)> {
    let mut q = p.to_path_buf();
    while !q.exists() { q = q.parent()?.to_path_buf(); }
    Some((fs4::available_space(&q).ok()?, fs4::total_space(&q).ok()?))
}

/// What Lumen has on this phone, of one kind or everything: a show, manga or album is one, the biggest first.
pub fn here(app: &App, label: Option<&str>) -> Vec<Value> {
    let s = app.settings();
    let mut whole: std::collections::HashMap<i64, bool> = Default::default(); // (not a shelf of loose files, or a movie)
    let mut by: std::collections::HashMap<i64, Vec<(Item, u64, u64, bool)>> = Default::default();
    for it in app.db.downloaded_items() {
        if label.is_some_and(|l| l != section_label(&it.section)) || !kept_here(app, &s, &it.file) { continue; }
        let m = std::fs::metadata(&it.file).ok();
        let at = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let (key, own) = (it.source_id.filter(|x| *whole.entry(*x).or_insert_with(|| app.db.source(*x).is_some_and(|x| !x.url.starts_with("lumen:") && x.kind != "movie"))).unwrap_or(-it.id), owned(app, &it));
        by.entry(key).or_default().push((it, m.map_or(0, |m| m.len()), at, own));
    }
    let mut l: Vec<Value> = by.into_iter().map(|(k, mut v)| {
        v.sort_by(|a, b| (a.0.season, a.0.episode).cmp(&(b.0.season, b.0.episode)).then_with(|| crate::reader::natural_cmp(&a.0.title, &b.0.title)));
        json!({
            "of": k.max(0), "title": if k > 0 { &v[0].0.source_title } else { &v[0].0.title }, "label": section_label(&v[0].0.section),
            "size": v.iter().map(|x| x.1).sum::<u64>(), "at": v.iter().map(|x| x.2).max(),
            "files": v.iter().map(|(i, size, _, own)| json!({ "id": i.id, "title": i.title, "season": i.season, "episode": i.episode, "size": size, "watched": i.watched, "own": own })).collect::<Vec<_>>(),
        })
    }).collect();
    l.sort_by_key(|g| std::cmp::Reverse(g["size"].as_u64()));
    l
}

/// What's using space: per section, the biggest items, caches and exports.
pub fn report(app: &App) -> Value {
    let s = app.settings();
    let items = app.db.downloaded_items();
    let mut by: std::collections::BTreeMap<&'static str, (u64, usize)> = Default::default();
    let mut list: Vec<Value> = vec![];
    let tdir = if s.torrent_dir.is_empty() { PathBuf::from(&s.media_dir).join("Torrents") } else { PathBuf::from(&s.torrent_dir) };
    let (mut yours, mut in_torrents) = ((0u64, 0usize), 0u64);
    let (mut watched_bytes, mut watched_n) = (0u64, 0usize);
    let (mut read_bytes, mut read_n) = (0u64, 0usize);
    for it in &items {
        let sz = file_size(&it.file);
        let label = section_label(&it.section);
        // Your own videos and songs elsewhere on the phone aren't Lumen's: they only show up in it.
        if !kept_here(app, &s, &it.file) { yours.0 += sz; yours.1 += 1; continue; }
        if Path::new(&it.file).starts_with(&tdir) { in_torrents += sz; }
        let e = by.entry(label).or_default();
        e.0 += sz; e.1 += 1;
        let own = owned(app, it);
        if own && goes(app, it, "watched") { watched_bytes += sz; watched_n += 1; }
        if own && goes(app, it, "read_manga") { read_bytes += sz; read_n += 1; }
        list.push(json!({ "id": it.id, "title": it.title, "group": it.source_title, "section": it.section, "label": label, "size": sz, "watched": it.watched, "own": own }));
    }
    list.sort_by_key(|v| std::cmp::Reverse(v["size"].as_u64().unwrap_or(0)));
    list.truncate(60);
    let caches = json!([
        { "id": "manga", "name": "Manga picture cache", "hint": "Pages and covers kept for online reading", "size": dir_size(&app.data.join("mcache")) },
        { "id": "subs", "name": "Subtitle cache", "hint": "Converted subtitles", "size": sub_cache_size(app) },
        { "id": "pics", "name": "Pictures from the web", "hint": "Posters and thumbnails", "size": dir_size(&app.data.join("pics")) },
        { "id": "tmp", "name": "Temporary files", "hint": "Leftovers from conversions", "size": dir_size(&app.data.join("tmp")) },
        { "id": "converted", "name": "Opened CBR / CB7 comics", "hint": "Readable copies of RAR and 7z comics (made again when needed)", "size": dir_size(&app.data.join("converted")) },
    ]);
    let exports = root(app);
    let (free, total) = disk_space(Path::new(&s.media_dir)).unwrap_or((0, 0));
    json!({
        "media_dir": s.media_dir, "free": free, "total": total,
        "sections": by.iter().map(|(k, (b, n))| json!({ "name": k, "size": b, "count": n })).collect::<Vec<_>>(),
        "library": by.values().map(|x| x.0).sum::<u64>(),
        "yours": { "size": yours.0, "count": yours.1 },
        "helpers": { "ears": dir_size(&crate::ears::folder(app)), "eyes": dir_size(&crate::eyes::folder(app)) + dir_size(&app.data.join("pages-en")) },
        // (what's in the library is counted there)
        "unfinished": crate::fetch::unfinished_bytes(app),
        "torrents": { "path": tdir, "size": dir_size(&tdir).saturating_sub(in_torrents) },
        "exports": { "path": exports, "size": dir_size(&exports) },
        "caches": caches, "biggest": list, "shows": here(app, None).into_iter().take(20).collect::<Vec<_>>(),
        "cleanup": { "watched": { "count": watched_n, "size": watched_bytes }, "read_manga": { "count": read_n, "size": read_bytes } },
    })
}

/// In one of Lumen's own folders (downloaded, or copied in).
fn kept_here(app: &App, s: &crate::db::Settings, file: &str) -> bool {
    let f = Path::new(file);
    f.starts_with(&s.media_dir) || f.starts_with(&app.data) || !s.torrent_dir.is_empty() && f.starts_with(&s.torrent_dir)
}
/// What the library takes on this phone, without your own files elsewhere on it.
pub fn library_bytes(app: &App) -> u64 {
    let s = app.settings();
    app.db.downloaded_items().iter().filter(|i| kept_here(app, &s, &i.file)).map(|i| file_size(&i.file)).sum()
}
/// Subtitles the phone wrote itself, by listening (that takes long), and those gotten or chosen for a video: not a "cache".
fn written(p: &Path) -> bool { p.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("heard-") || n.starts_with("kept-") }) }
fn sub_cache_size(app: &App) -> u64 {
    let d = app.data.join("subs");
    dir_size(&d).saturating_sub(std::fs::read_dir(&d).into_iter().flatten().flatten().filter(|e| written(&e.path())).filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
}

/// Files Lumen downloaded itself (never your own imported files).
pub fn owned(app: &App, it: &Item) -> bool {
    if it.url.starts_with("file:") || it.preset == "file" || it.file.is_empty() { return false; }
    let s = app.settings();
    let f = Path::new(&it.file);
    let tdir = if s.torrent_dir.is_empty() { PathBuf::from(&s.media_dir).join("Torrents") } else { PathBuf::from(&s.torrent_dir) };
    f.starts_with(&s.media_dir) || f.starts_with(&tdir) || f.starts_with(&app.data)
}

/// Delete a folder's contents, skipping files that are in use (Windows won't delete an open file,
/// e.g. an export still being written). Returns (bytes freed, files skipped).
fn remove_tree(p: &Path) -> (u64, usize) { remove_older(p, std::time::Duration::ZERO) }
/// The same, but what was written less than `than` ago stays: something may be busy with it. (On a phone an open file can be
/// deleted, and whoever was writing it finds nothing in the end.)
fn remove_older(p: &Path, than: std::time::Duration) -> (u64, usize) {
    let (mut freed, mut skipped) = (0u64, 0usize);
    let Ok(rd) = std::fs::read_dir(p) else { return (0, 0) };
    for e in rd.flatten() {
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => { let (f, s) = remove_older(&path, than); freed += f; skipped += s; }
            _ if written(&path) => {}
            _ if !than.is_zero() && e.metadata().ok().and_then(|m| m.modified().ok()).is_some_and(|t| t.elapsed().is_ok_and(|t| t < than)) => skipped += 1,
            _ => {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                if std::fs::remove_file(&path).is_ok() { freed += size; } else { skipped += 1; }
            }
        }
    }
    let _ = std::fs::remove_dir(p);
    (freed, skipped)
}

/// Would "Videos and podcasts you've watched" (or "Manga chapters you've read") take this one? Bookmarked chapters are kept.
fn goes(app: &App, it: &Item, what: &str) -> bool {
    it.watched && match what { "watched" => matches!(it.section.as_str(), "" | "yt" | "audiobook"), _ => it.section == "manga" && !app.db.is_bookmarked(it.id) }
}

/// Free space. Returns (files removed, bytes freed).
pub fn cleanup(app: &App, what: &str) -> Result<(usize, u64)> {
    let mut n = 0usize;
    let mut bytes = 0u64;
    match what {
        "watched" | "read_manga" => {
            for it in app.db.downloaded_items() {
                if !goes(app, &it, what) || !owned(app, &it) { continue; }
                bytes += file_size(&it.file);
                crate::api::remove_files_pub(app, &it);
                app.db.clear_file(it.id);
                n += 1;
            }
        }
        "caches" => for k in ["manga", "pics", "subs", "tmp", "converted"] { if let Ok((_, b)) = cleanup(app, k) { bytes += b; n = 1; } },
        "ears" => { bytes = dir_size(&crate::ears::folder(app)); crate::ears::delete(app); n = 1; }
        "eyes" => { bytes = dir_size(&crate::eyes::folder(app)) + dir_size(&app.data.join("pages-en")); crate::eyes::delete(app); n = 1; }
        "exports" | "manga" | "pics" | "subs" | "tmp" | "converted" => {
            let d = match what { "exports" => root(app), "manga" => app.data.join("mcache"), w => app.data.join(w) };
            if what == "exports" && app.jobs.snapshot().iter().any(|j| j.kind == "export" && j.finished == 0) { bail!("An export is still busy. Try again when it's done"); }
            // (a backup, a source being installed, a playlist being read: they use the temporary folder too)
            let (freed, skipped) = if what == "tmp" { remove_older(&d, std::time::Duration::from_secs(900)) } else { remove_tree(&d) };
            if what == "tmp" { let _ = std::fs::create_dir_all(&d); }
            bytes = freed;
            n = 1;
            if skipped > 0 && freed == 0 && what != "tmp" { bail!("Those files are in use right now (an export still running?). Try again in a moment"); }
            if skipped > 0 { eprintln!("clean-up {what}: {skipped} file(s) in use were left"); }
        }
        _ => bail!("Unknown clean-up"),
    }
    Ok((n, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn info(codec: &str, h: i64, audio: &[&str], subs: &[(&str, bool)]) -> Value {
        json!({ "duration": 60.0, "video": { "codec": codec, "width": h * 16 / 9, "height": h, "bits": 8 },
            "audio": audio.iter().enumerate().map(|(n, c)| json!({ "n": n, "codec": c })).collect::<Vec<_>>(),
            "subs": subs.iter().enumerate().map(|(n, (c, t))| json!({ "n": n, "codec": c, "text": t })).collect::<Vec<_>>() })
    }
    /// What's on the phone: a show as one, your own files elsewhere not at all, and a file you brought in yourself isn't Lumen's to delete.
    #[test]
    fn what_is_here_by_show() {
        let app = crate::test_app();
        let dir = std::env::temp_dir().join(format!("lumen-here-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("media")).unwrap();
        let mut s = app.settings();
        s.media_dir = dir.join("media").to_string_lossy().into();
        app.db.save_settings(&s).unwrap();
        *app.settings.write() = s;
        let show = app.db.upsert_source("https://a/show", "Kind Regards", "show", "").unwrap();
        let loose = app.db.upsert_source("lumen:movies", "Movies", "local", "").unwrap();
        let add = |src: i64, url: &str, title: &str, file: std::path::PathBuf, n: usize| {
            std::fs::write(&file, vec![0u8; n]).unwrap();
            let id = app.db.insert_item(src, &crate::db::Entry { url: url.into(), title: title.into(), ..Default::default() }).unwrap().0;
            app.db.conn().execute("UPDATE items SET status='done', file=?2 WHERE id=?1", rusqlite::params![id, file.to_string_lossy()]).unwrap();
        };
        add(show, "https://a/2", "Two", dir.join("media/2.mp4"), 200);
        add(show, "https://a/10", "Ten", dir.join("media/10.mp4"), 300);
        add(loose, "https://a/m", "A film", dir.join("media/m.mp4"), 400);
        add(loose, "file:///x", "Brought in", dir.join("media/x.mp4"), 50);
        add(loose, "file:///y", "Elsewhere", dir.join("y.mp4"), 9000);
        let l = here(&app, Some("Videos & podcasts"));
        let names: Vec<(&str, u64, usize, bool)> = l.iter().map(|g| (g["title"].as_str().unwrap(), g["size"].as_u64().unwrap(), g["files"].as_array().unwrap().len(), g["files"][0]["own"] == true)).collect();
        assert_eq!(names, [("Kind Regards", 500, 2, true), ("A film", 400, 1, true), ("Brought in", 50, 1, false)]);
        assert!(here(&app, Some("Music")).is_empty());
        // Watched ones: the number you see is what goes, YouTube's too. A bookmarked chapter stays.
        add(show, "https://www.youtube.com/watch?v=abcdefghijk", "From YouTube", dir.join("media/yt.mp4"), 70);
        for (n, mark) in [(1, 0), (2, 1)] {
            add(show, &format!("https://m/{n}"), "Chapter", dir.join(format!("media/{n}.cbz")), 10);
            app.db.conn().execute("UPDATE items SET section='manga', bookmark=?2 WHERE url=?1", rusqlite::params![format!("https://m/{n}"), mark]).unwrap();
        }
        app.db.conn().execute_batch("UPDATE items SET section='yt' WHERE url LIKE '%youtube%'; UPDATE items SET watched=1 WHERE section!='' OR title='Two'").unwrap();
        let c = report(&app)["cleanup"].clone();
        assert_eq!((c["watched"].clone(), c["read_manga"].clone()), (json!({ "count": 2, "size": 270 }), json!({ "count": 1, "size": 10 })));
        assert_eq!((cleanup(&app, "watched").unwrap(), cleanup(&app, "read_manga").unwrap()), ((2, 270), (1, 10)));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn phone_plans() {
        let ph = profile("phone").unwrap();
        // Already phone-friendly: nothing re-encoded.
        let a = plan(ph, &info("h264", 1080, &["aac"], &[]), 0, None).join(" ");
        assert!(a.contains("-c:v copy") && a.contains("-c:a copy"), "{a}");
        // HEVC 4K with AC3 and a picture subtitle: converted, scaled, picture subs left out.
        let a = plan(ph, &info("hevc", 2160, &["ac3", "aac"], &[("subrip", true), ("hdmv_pgs_subtitle", false)]), 1, Some("h264_nvenc")).join(" ");
        assert!(a.contains("h264_nvenc") && a.contains("min(1080,ih)") && a.contains("-c:a aac"), "{a}");
        assert!(a.contains("-map 0:s:0") && !a.contains("-map 0:s:1") && a.contains("-map 1:s:0") && a.contains("mov_text"), "{a}");
        let small = plan(profile("phone-small").unwrap(), &info("h264", 1080, &["aac"], &[]), 0, None).join(" ");
        assert!(small.contains("libx264") && small.contains("min(720,ih)") && small.contains("128k"), "{small}");
    }
    #[test]
    fn other_plans() {
        let w = plan(profile("windows").unwrap(), &info("hevc", 2160, &["dts"], &[("hdmv_pgs_subtitle", false)]), 2, None).join(" ");
        assert!(w.contains("-map 0 -c copy") && w.contains("-map 2:s:0"), "{w}");
        let mut mi = info("mjpeg", 500, &["opus"], &[]); mi["video"] = Value::Null; mi["cover"] = json!(true);
        let m = plan(profile("mp3").unwrap(), &mi, 0, None).join(" ");
        assert!(m.contains("libmp3lame") && m.contains("-map 1:v:0") && m.contains("attached_pic") && m.contains("-map_metadata 0"), "{m}");
        let w = plan_audio(profile("m4a").unwrap(), true, 1).join(" ");
        assert!(w.starts_with("-map 0:a:0 -map 1:v:0") && w.ends_with("-map_metadata 1"), "{w}");
        let o = plan(profile("opus").unwrap(), &json!({ "video": null, "audio": [{ "n": 0, "codec": "aac" }], "subs": [] }), 0, None).join(" ");
        assert!(o.contains("libopus") && !o.contains("1:v:0"), "{o}");
    }
}

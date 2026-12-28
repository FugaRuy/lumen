//! Clips: a piece of a video as a video, a GIF or only its sound; and a whole video made to fit in so many megabytes
//! (for sending). Runs as an export: progress and cancel in Downloads, the result in the phone's Downloads/Lumen/Clips.
use crate::{api::ApiErr, db::Item, jobs::{run_tool_pub, Job}, media, tools::{cmd, safe_name}, App};
use anyhow::{anyhow, bail, Result};
use axum::{extract::State, Json};
use serde_json::{json, Value};
use std::path::PathBuf;
use tokio::sync::oneshot;

pub const TAG: &str = "clip:";
/// From the internet: a connection that's lost, or a site that gives a film in parts, isn't the end of it.
const AGAIN: [&str; 6] = ["-reconnect", "1", "-reconnect_on_network_error", "1", "-reconnect_delay_max", "8"];

/// `sound`: which of the sound tracks you were listening to. `sub`: the subtitles you were reading, as `{"n": 2}` (the third inside
/// the file) or `{"file": …}`, null = none; `delay`: how much later they come.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Want { pub from: f64, pub to: f64, pub kind: String, pub mb: f64, pub title: String, pub sound: u64, pub sub: Value, pub delay: f64 }
impl Want {
    pub fn parse(s: &str) -> Option<Want> {
        let v: Value = serde_json::from_str(s.strip_prefix(TAG)?).ok()?;
        let s = |k: &str, or: &str| v[k].as_str().unwrap_or(or).to_string();
        let n = |k: &str| v[k].as_f64().unwrap_or(0.0);
        Some(Want { from: n("from").max(0.0), to: n("to"), kind: s("kind", "mp4"), mb: n("mb"), title: s("title", "Clip"), sound: v["sound"].as_u64().unwrap_or(0), sub: v["sub"].clone(), delay: n("delay") })
    }
    fn long(&self) -> f64 { self.to - self.from }
}
fn clock(t: f64) -> String { crate::measure::time(t).replace(':', ".") }

/// {id, from, to (seconds; both 0 = all of it), kind: mp4 | gif | mp3, mb: 0 = as good as it gets}
pub fn enqueue(app: &App, b: &Value) -> Result<u64> {
    let it = b["id"].as_i64().and_then(|i| app.db.item(i)).ok_or_else(|| anyhow!("That video isn't here any more"))?;
    let kind = match b["kind"].as_str() { Some("gif") => "gif", Some("mp3") => "mp3", _ => "mp4" };
    let (from, to, mb) = (b["from"].as_f64().unwrap_or(0.0).max(0.0), b["to"].as_f64().unwrap_or(0.0), b["mb"].as_f64().unwrap_or(0.0).clamp(0.0, 4000.0));
    if to > 0.0 && to - from < 0.5 { bail!("That piece is too short"); }
    if to <= 0.0 && media::input_for(app, &it).is_none_or(|i| i.starts_with("http")) { bail!("Download it first, then Lumen can make it fit"); }
    if kind == "gif" && to - from > 60.0 { bail!("A GIF can be a minute at most. Choose Video for a longer piece"); }
    // (a video opened from a link has no name of its own here: the player knows it)
    // (the file goes to the phone's own folders: from the private space without its name)
    let title = if crate::space::is_private(&app.data) { "Lumen".into() } else if it.title.trim().is_empty() { b["title"].as_str().unwrap_or("Clip").to_string() } else { it.title.clone() };
    let what = if to > 0.0 { format!("{} to {}", crate::measure::time(from), crate::measure::time(to)) } else { format!("{mb:.0} MB") };
    let id = app.jobs.add(Job { kind: "export".into(), url: format!("item:{}", it.id), preset: format!("{TAG}{}", json!({ "from": from, "to": to, "kind": kind, "mb": mb, "title": title, "sound": b["sound"], "sub": b["sub"], "delay": b["delay"] })), title: format!("{} → {} ({what})", title, match kind { "gif" => "GIF", "mp3" => "Sound", _ => if to > 0.0 { "Clip" } else { "Video" } }), ..Default::default() });
    Ok(id)
}
pub async fn post(State(app): State<App>, Json(b): Json<Value>) -> std::result::Result<Json<Value>, ApiErr> { Ok(Json(json!({ "job": enqueue(&app, &b)? }))) }

/// How big the picture may be and how much data it gets, to end up under `mb` (1 MB = 1,000,000 bytes).
/// None = it can't look like anything at this size.
pub fn plan(mb: f64, long: f64, height: i64, sound: bool) -> Option<(i64, i64, i64)> {
    if long <= 0.0 { return None; }
    let all = mb * 8000.0 * 0.95 / long;                       // kbit a second for everything
    let voice = if !sound { 0.0 } else if all > 1200.0 { 128.0 } else if all > 350.0 { 80.0 } else { 40.0 };
    let v = all - voice;
    if v < 45.0 { return None; }
    let best = if v > 2600.0 { 1080 } else if v > 1200.0 { 720 } else if v > 550.0 { 480 } else if v > 260.0 { 360 } else { 240 };
    Some((v as i64, voice as i64, best.min(if height > 0 { height } else { best })))
}

/// Where the picture and the sound come from: the file, a torrent that's coming in, or YouTube.
pub(crate) async fn inputs(app: &App, it: &Item) -> Result<Vec<String>> {
    if let Some(i) = media::input_for(app, it) { return Ok(vec![i]); }
    let Some(vid) = crate::yt::video_id(&it.url) else { bail!("This can't be read a second time while it plays. Download it first") };
    let st = crate::yt::stream(app, &vid, false).await?;
    if st["live"] == true { bail!("A live video can't be clipped"); }
    let ua = st["ua"].as_str().unwrap_or("").to_string();
    let v = crate::yt::choose(app, &st, None, Some(1080)).and_then(|v| v["url"].as_str().map(String::from)).or(st["video"].as_str().map(String::from)).ok_or_else(|| anyhow!("YouTube gave no picture for this one"))?;
    let mut out = vec![crate::yt::proxied(app, &v, &ua, Some((vid.clone(), false, false)))];
    if st["whole"] != true { if let Some(a) = st["audio"].as_str() { out.push(crate::yt::proxied(app, a, &ua, Some((vid, false, true)))); } }
    Ok(out)
}

/// The subtitles of this piece, ready to be drawn in the picture: what ffmpeg has to do for it, and their file.
async fn letters(app: &App, jid: u64, input: &str, told: &str, info: &Value, w: &Want) -> Result<Option<(String, PathBuf)>> {
    if w.sub.is_null() { return Ok(None); }
    let tmp = app.data.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    let f = tmp.join(format!("clip-{jid}.ass"));
    let mut c = cmd(&media::tool(app, "ffmpeg"));
    c.args(["-hide_banner", "-loglevel", "error", "-y"]);
    // (a line that started a little earlier is still there)
    let start = (w.from - 12.0).max(0.0);
    let (at, styled) = match (w.sub["file"].as_str(), w.sub["n"].as_u64()) {
        (Some(p), _) => { c.args(["-i", p]); (0.0, matches!(PathBuf::from(p).extension().and_then(|e| e.to_str()), Some("ass" | "ssa"))) }
        (_, Some(n)) => {
            if !told.is_empty() { c.args(["-headers", told]); }
            if input.starts_with("http") { c.args(AGAIN); }
            c.args(["-ss", &format!("{start:.3}"), "-t", &format!("{:.3}", w.to - start + 5.0), "-i", input, "-map", &format!("0:s:{n}")]);
            (start, matches!(info["subs"][n as usize]["codec"].as_str(), Some("ass" | "ssa")))
        }
        _ => return Ok(None),
    };
    let o = c.args(["-f", "ass"]).arg(&f).output().await?;
    let text = std::fs::read_to_string(&f).unwrap_or_default();
    if !o.status.success() || !text.contains("Dialogue:") { let _ = std::fs::remove_file(&f); if o.status.success() { return Ok(None); } bail!("{}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("they can't be read")); }
    let said: String = text.lines().filter(|l| l.starts_with("Dialogue:")).filter_map(|l| l.splitn(10, ',').nth(9)).collect();
    let (family, dir) = font(app, &said)?;
    // Drawn for a height of 288: as big as in the player (they go by the width: a wide film isn't high), in a GIF a bit bigger.
    let (pw, ph) = (info["video"]["width"].as_f64().unwrap_or(16.0), info["video"]["height"].as_f64().unwrap_or(9.0).max(1.0));
    let size = 19.0 * (pw / ph * 9.0 / 16.0).clamp(0.2, 1.4) * if w.kind == "gif" { 1.25 } else { 1.0 };
    let look = if styled { format!("FontName={family}") } else { format!("FontName={family},FontSize={size:.1},Outline={:.2},Shadow=0,MarginV={:.0}", size / 17.0, 14.0 * size / 17.0) };
    let safe = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/").replace(':', "\\\\:").replace('\'', "");
    let off = w.from - at - w.delay;
    Ok(Some((format!("setpts=PTS+{off:.3}/TB,subtitles=filename='{}':fontsdir='{}':force_style='{look}',setpts=PTS-{off:.3}/TB", safe(&f), safe(&dir)), f)))
}

const ROBOTO: &[u8] = include_bytes!("../app/ui/fonts/Roboto-Regular.ttf");
/// Letters that can write all of this: Lumen's own, or one of the phone's (Japanese, Arabic, …). Its name, and a folder with only that.
fn font(app: &App, said: &str) -> Result<(String, PathBuf)> {
    let need: std::collections::BTreeSet<char> = said.chars().filter(|c| c.is_alphanumeric()).collect();
    let name = |b: &[u8], n: u32| -> Option<(String, usize)> {
        let f = ttf_parser::Face::parse(b, n).ok()?;
        let missing = need.iter().filter(|c| f.glyph_index(**c).is_none()).count();
        let name = f.names().into_iter().filter(|x| x.name_id == ttf_parser::name_id::FAMILY && x.is_unicode()).find_map(|x| x.to_string())?;
        Some((name, missing))
    };
    let dir = app.data.join("tmp").join("clip-letters");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let own = name(ROBOTO, 0).map_or(usize::MAX, |x| x.1);
    let mut best = (own, "Roboto".to_string(), None);
    if own > 0 {
        let mut l: Vec<PathBuf> = ["/system/fonts", "/usr/share/fonts/opentype/noto", "/usr/share/fonts/truetype"].iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path())).collect();
        let low = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        l.retain(|p| { let n = low(p); [".ttf", ".otf", ".ttc"].iter().any(|e| n.ends_with(e)) && !n.contains("emoji") && !n.contains("symbol") });
        l.sort_by_key(|p| { let n = low(p); (!(n.contains("regular") || n.contains("cjk")), n.contains("serif"), n) });
        for p in l {
            let Ok(b) = std::fs::read(&p) else { continue };
            if let Some((n, missing)) = name(&b, 0).filter(|x| x.1 < best.0) { best = (missing, n, Some(p)); if missing == 0 { break; } }
        }
    }
    match best.2 { Some(p) => { std::fs::copy(&p, dir.join(p.file_name().unwrap_or_default()))?; } None => std::fs::write(dir.join("Roboto.ttf"), ROBOTO)? }
    Ok((best.1, dir))
}

pub async fn run(app: &App, job: &Job, it: &Item, mut w: Want, cancel: oneshot::Receiver<()>) -> Result<()> {
    let jid = job.id;
    app.jobs.update(jid, |j| j.stage = "looking at the video".into());
    // (a film that comes straight from a link: the link, and what its site wants to be told)
    let link = if media::input_for(app, it).is_none() && crate::addons::direct(app, it.id).is_some() { Some(crate::api::source_for(app, it.id, json!({})).await?) } else { None };
    let (ins, told) = match &link {
        Some(l) => (vec![l["url"].as_str().unwrap_or("").to_string()], l["headers"].as_object().into_iter().flatten().filter_map(|(k, v)| Some(format!("{}: {}\r\n", k.replace(['\r', '\n'], ""), v.as_str()?.replace(['\r', '\n'], "")))).collect::<String>()),
        None => (inputs(app, it).await?, String::new()),
    };
    let info = if told.is_empty() { media::probe(app, &ins[0]).await? } else {
        let o = cmd(&media::tool(app, "ffprobe")).args(["-v", "error", "-headers", &told, "-print_format", "json", "-show_format", "-show_streams", &ins[0]]).output().await?;
        if !o.status.success() { bail!("The site doesn't give this video a second time while it plays. Download it first"); }
        media::summarize(&serde_json::from_slice(&o.stdout)?)
    };
    let whole = w.to <= 0.0;
    let dur = info["duration"].as_f64().unwrap_or(0.0);
    if whole { w.from = 0.0; w.to = dur; } else if dur > 0.0 { w.to = w.to.min(dur); }
    if w.long() < 0.4 { bail!("There's nothing there: the video ends at {}", crate::measure::time(dur)); }
    let (wide, height) = (info["video"]["width"].as_i64().unwrap_or(0), info["video"]["height"].as_i64().unwrap_or(0));
    let height = if wide > 0 { height.min(wide) } else { height }; // (its short side: tall videos are named by that too)
    if w.kind != "mp3" && info["video"].is_null() { bail!("This has no picture"); }
    let sound = ins.len() > 1 || info["audio"].as_array().is_some_and(|a| !a.is_empty());
    if w.kind == "mp3" && !sound { bail!("This has no sound"); }

    let name = if whole { format!("{} ({:.0} MB)", w.title, w.mb) } else { format!("{} {}-{}", w.title, clock(w.from), clock(w.to)) };
    let dir = crate::export::root(app).join("Phone").join("Clips");
    std::fs::create_dir_all(&dir)?;
    let dest = dir.join(format!("{}.{}", safe_name(&name), w.kind));
    let part = dir.join(format!(".clip-{jid}.{}", w.kind));
    let passes = dir.join(format!(".clip-{jid}-pass"));

    let token = tokio_util::sync::CancellationToken::new();
    let t2 = token.clone();
    let fwd = tokio::spawn(async move { if cancel.await.is_ok() { t2.cancel(); } });
    let rx = || { let (tx, rx) = oneshot::channel::<()>(); let t = token.clone(); tokio::spawn(async move { t.cancelled().await; let _ = tx.send(()); }); rx };
    let base = || {
        let mut c = cmd(&media::tool(app, "ffmpeg"));
        crate::tools::calmly(&mut c);
        c.args(["-hide_banner", "-nostats", "-loglevel", "error", "-y", "-progress", "pipe:1"]);
        // (a jump in the input itself is quick, and exact because it's encoded again)
        for i in &ins { if w.from > 0.0 { c.args(["-ss", &format!("{:.3}", w.from)]); } c.args(["-t", &format!("{:.3}", w.long())]); if !told.is_empty() { c.args(["-headers", &told]); } if i.starts_with("http") { c.args(AGAIN); } c.args(["-i", i]); }
        c
    };
    let voice = if ins.len() > 1 { "1:a:0".to_string() } else { format!("0:a:{}", w.sound.min(info["audio"].as_array().map_or(0, |a| a.len() as u64).saturating_sub(1))) };
    let voice = voice.as_str();
    let words = if w.kind == "mp3" { None } else { letters(app, jid, &ins[0], &told, &info, &w).await.unwrap_or_else(|e| { eprintln!("clip: without subtitles: {e}"); None }) };
    let drawn = words.as_ref().map(|x| format!(",{}", x.0)).unwrap_or_default();
    let step = |from: f32, to: f32| { let (app, long) = (app.clone(), w.long()); move |l: &str| {
        if let Some(us) = l.strip_prefix("out_time_us=").or_else(|| l.strip_prefix("out_time_ms=")).and_then(|x| x.trim().parse::<f64>().ok()) { let p = (us / 1e6 / long).clamp(0.0, 1.0) as f32; app.jobs.update(jid, |j| { j.progress = from + (to - from) * p; j.stage = "making it".into(); }); }
        else if let Some(sp) = l.strip_prefix("speed=").map(str::trim).filter(|s| *s != "N/A") { let sp = sp.to_string(); app.jobs.update(jid, |j| j.speed = sp); }
    } };
    let work = async {
        let done = |r: Result<(bool, Vec<String>)>| -> Result<()> { let (ok, errs) = r?; if !ok { bail!("{}", errs.first().cloned().unwrap_or_else(|| "It couldn't be made from this video".into())); } Ok(()) };
        match w.kind.as_str() {
            "mp3" => { let mut c = base(); c.args(["-map", voice, "-vn", "-c:a", "libmp3lame", "-b:a", "256k"]).arg(&part); done(run_tool_pub(c, rx(), step(0.0, 99.0)).await)?; }
            "gif" => {
                let (wide, fps) = if w.long() > 20.0 { (360, 10) } else { (480, 12) };
                let tone = if info["video"]["hdr"] == true { media::smaller(&info, 1080).split_once(',').map(|x| format!(",{}", x.1)).unwrap_or_default() } else { String::new() };
                let mut c = base();
                c.args(["-an", "-filter_complex", &format!("[0:v:0]fps={fps},scale='min({wide},iw)':-2:flags=lanczos{tone}{drawn},split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4"), "-loop", "0"]).arg(&part);
                done(run_tool_pub(c, rx(), step(0.0, 99.0)).await)?;
            }
            _ if w.mb <= 0.0 => {
                let mut c = base();
                c.args(["-map", "0:v:0"]); if sound { c.args(["-map", voice, "-c:a", "aac", "-b:a", "192k", "-ac", "2"]); }
                c.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-vf", &format!("{}{drawn}", media::smaller(&info, 1080)), "-pix_fmt", "yuv420p", "-movflags", "+faststart"]).arg(&part);
                done(run_tool_pub(c, rx(), step(0.0, 99.0)).await)?;
            }
            _ => {
                // Twice: first looking which parts need the data, then making it. Still too big? Once more with less.
                let mut goal = w.mb;
                for turn in 0..3 {
                    let Some((v, a, h)) = plan(goal, w.long(), height, sound) else { bail!("{} is too long for {:.0} MB. Choose a shorter piece or more MB", if whole { "This video" } else { "This piece" }, w.mb) };
                    let picture = |c: &mut tokio::process::Command, pass: &str| { c.args(["-map", "0:v:0", "-c:v", "libx264", "-preset", if w.long() > 900.0 { "veryfast" } else { "medium" }, "-b:v", &format!("{v}k"), "-maxrate", &format!("{}k", v * 2), "-bufsize", &format!("{}k", v * 4), "-vf", &format!("{}{drawn}{}", media::smaller(&info, h), if v < 900 { ",fps='min(30,source_fps)'" } else { "" }), "-pix_fmt", "yuv420p", "-pass", pass, "-passlogfile"]).arg(&passes); };
                    let mut c = base(); picture(&mut c, "1"); c.args(["-an", "-f", "null", "-"]);
                    done(run_tool_pub(c, rx(), step(0.0, 45.0)).await)?;
                    let mut c = base(); picture(&mut c, "2"); if sound { c.args(["-map", voice, "-c:a", "aac", "-b:a", &format!("{a}k"), "-ac", if a < 64 { "1" } else { "2" }]); }
                    c.args(["-movflags", "+faststart"]).arg(&part);
                    done(run_tool_pub(c, rx(), step(45.0, 99.0)).await)?;
                    let size = std::fs::metadata(&part)?.len() as f64 / 1e6;
                    if size <= w.mb { break; }
                    if turn == 2 { bail!("It came out as {size:.1} MB, more than {:.0} MB", w.mb); }
                    goal *= w.mb / size * 0.96;
                }
            }
        }
        if !part.is_file() || std::fs::metadata(&part)?.len() < 500 { bail!("Nothing came out of it"); }
        // (ffmpeg calls it a success when the connection stopped halfway)
        let came = media::probe_fresh(app, &part.to_string_lossy()).await.ok().and_then(|v| v["duration"].as_f64()).unwrap_or(w.long());
        if came < w.long() * 0.85 - 1.0 { bail!("Only {} of it came in. Try it again, or download the video first", crate::measure::time(came)); }
        Ok(())
    }.await;
    fwd.abort();
    token.cancel();
    if let Some(x) = &words { let _ = std::fs::remove_file(&x.1); }
    for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() { if f.file_name().to_string_lossy().starts_with(&format!(".clip-{jid}-pass")) { let _ = std::fs::remove_file(f.path()); } }
    if let Err(e) = work { let _ = std::fs::remove_file(&part); return Err(e); }
    let dest: PathBuf = if dest.exists() { let _ = std::fs::remove_file(&dest); dest } else { dest };
    std::fs::rename(&part, &dest)?;
    crate::export::finish(app, jid, &dest, vec![]).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes() {
        // 10 MB for a minute: about 1.27 Mbit a second.
        assert_eq!(plan(10.0, 60.0, 1080, true), Some((1138, 128, 480)));
        assert_eq!(plan(25.0, 30.0, 720, true).unwrap().2, 720);
        assert_eq!(plan(100.0, 20.0, 1080, false).unwrap().2, 1080);
        assert!(plan(8.0, 7200.0, 1080, true).is_none());
        assert_eq!(Want::parse("clip:{\"from\":3.5,\"to\":9,\"kind\":\"gif\",\"mb\":0}"), Some(Want { from: 3.5, to: 9.0, kind: "gif".into(), mb: 0.0, title: "Clip".into(), ..Default::default() }));
        assert_eq!((clock(75.0), clock(3725.9)), ("1.15".into(), "1.02.05".into()));
    }
    /// With ffmpeg here: a clip under its limit, a GIF, and sound.
    #[tokio::test]
    async fn really() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() { return; }
        let app = crate::test_app();
        let mut set = app.settings(); set.media_dir = app.data.join("m").to_string_lossy().into(); set.export_dir = String::new(); *app.settings.write() = set;
        let f = app.data.join("in.mp4");
        assert!(std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=12", "-f", "lavfi", "-i", "sine=d=12", "-shortest", "-c:v", "libx264", "-pix_fmt", "yuv420p"]).arg(&f).status().unwrap().success());
        let sid = app.db.upsert_section_source("", "local:x", "X", "movie", "", "", "").unwrap();
        let (id, _) = app.db.insert_item(sid, &crate::db::Entry { url: "file:x".into(), title: "In: a test".into(), ..Default::default() }).unwrap();
        app.db.set_done(id, &f.to_string_lossy(), &json!([]), false);
        for (kind, mb) in [("mp4", 0.3), ("mp4", 0.0), ("gif", 0.0), ("mp3", 0.0)] {
            let j = enqueue(&app, &json!({ "id": id, "from": 2.0, "to": 7.0, "kind": kind, "mb": mb })).unwrap();
            let job = app.jobs.get(j).unwrap();
            let it = app.db.item(id).unwrap();
            let (_tx, rx) = oneshot::channel();
            run(&app, &job, &it, Want::parse(&job.preset).unwrap(), rx).await.unwrap();
            let out = PathBuf::from(app.jobs.get(j).unwrap().out);
            let size = std::fs::metadata(&out).unwrap().len();
            let long = media::probe_fresh(&app, &out.to_string_lossy()).await.unwrap()["duration"].as_f64().unwrap_or(0.0);
            assert!((long - 5.0).abs() < 0.4, "{kind} {long}");
            if mb > 0.0 { assert!(size as f64 <= mb * 1e6, "{size}"); }
        }
        let left: Vec<_> = std::fs::read_dir(crate::export::root(&app).join("Phone").join("Clips")).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with('.')).collect();
        assert!(left.is_empty(), "{left:?}");
    }
    /// The subtitles you were reading are in the clip, at the right moment, in letters that can write them; the sound is the one you
    /// had on; a tall video keeps its sharpness; HDR gets ordinary colours.
    #[tokio::test]
    async fn as_you_saw_it() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() { return; }
        let app = crate::test_app();
        let mut set = app.settings(); set.media_dir = app.data.join("m").to_string_lossy().into(); set.export_dir = String::new(); *app.settings.write() = set;
        let make = |name: &str, a: &[&str]| { let f = app.data.join(name); assert!(std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-y"]).args(a).arg(&f).status().unwrap().success(), "{name}"); f };
        let srt = |name: &str, t: &str| { let f = app.data.join(name); std::fs::write(&f, format!("1\n00:00:01,000 --> 00:00:04,000\n{t}\n\n2\n00:00:06,000 --> 00:00:09,000\n{t}\n")).unwrap(); f.to_string_lossy().to_string() };
        let (own, far) = (srt("a.srt", "Hello, café, Привет"), srt("b.srt", "こんにちは"));
        let film = make("film.mkv", &["-f", "lavfi", "-i", "color=black:s=640x360:r=25:d=12", "-f", "lavfi", "-i", "anullsrc=d=12", "-f", "lavfi", "-i", "sine=d=12", "-i", &own, "-map", "0:v", "-map", "1:a", "-map", "2:a", "-map", "3:s", "-c:v", "libx264", "-c:s", "srt", "-shortest"]);
        let tall = make("tall.mp4", &["-f", "lavfi", "-i", "testsrc2=s=720x1280:r=25:d=4", "-c:v", "libx264", "-pix_fmt", "yuv420p"]);
        let hdr = make("hdr.mkv", &["-f", "lavfi", "-i", "color=gray:s=320x180:r=10:d=4", "-c:v", "libx264", "-pix_fmt", "yuv420p10le", "-color_trc", "smpte2084", "-color_primaries", "bt2020", "-colorspace", "bt2020nc"]);
        let sid = app.db.upsert_section_source("", "local:x", "X", "movie", "", "", "").unwrap();
        let add = |f: &PathBuf| { let u = f.to_string_lossy().to_string(); let (id, _) = app.db.insert_item(sid, &crate::db::Entry { url: format!("file:{u}"), title: u.clone(), ..Default::default() }).unwrap(); app.db.set_done(id, &u, &json!([]), false); id };
        let (film, tall, hdr) = (add(&film), add(&tall), add(&hdr));
        async fn go(app: &App, b: Value) -> PathBuf {
            let j = enqueue(app, &b).unwrap();
            let job = app.jobs.get(j).unwrap();
            let it = app.db.item(b["id"].as_i64().unwrap()).unwrap();
            let (_tx, rx) = oneshot::channel();
            run(app, &job, &it, Want::parse(&job.preset).unwrap(), rx).await.unwrap();
            let f = PathBuf::from(app.jobs.get(j).unwrap().out);
            let to = f.with_file_name(format!("{j}-{}", f.file_name().unwrap().to_string_lossy()));
            std::fs::rename(&f, &to).unwrap();
            to
        }
        // How many light dots there are at this moment.
        let light = |f: &PathBuf, t: f64| { let o = std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-ss", &t.to_string(), "-i"]).arg(f).args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "gray", "-"]).output().unwrap(); o.stdout.iter().filter(|b| **b > 180).count() };
        let loud = |f: &PathBuf| { let o = std::process::Command::new("ffmpeg").args(["-i"]).arg(f).args(["-af", "volumedetect", "-vn", "-f", "null", "-"]).output().unwrap(); !String::from_utf8_lossy(&o.stderr).contains("mean_volume: -91") };
        for (kind, sub, delay) in [("mp4", json!({ "n": 0 }), 0.0), ("mp4", json!({ "file": own }), 0.0), ("gif", json!({ "n": 0 }), 0.0), ("mp4", json!({ "file": own }), 1.5)] {
            let f = go(&app, json!({ "id": film, "from": 2.0, "to": 10.0, "kind": kind, "mb": 0, "sub": sub, "sound": 1, "delay": delay })).await;
            let l: Vec<usize> = [1.0, 3.0, 5.0].iter().map(|t| light(&f, *t)).collect();
            let there: Vec<bool> = l.iter().map(|n| *n > 60).collect();
            assert_eq!(there, if delay == 0.0 { [true, false, true] } else { [true, true, false] }, "{kind} {sub} {delay} {l:?}");
            if kind == "mp4" { assert!(loud(&f)); }
        }
        let f = go(&app, json!({ "id": film, "from": 2.0, "to": 4.0, "kind": "mp4", "mb": 1 })).await;
        assert!(light(&f, 1.0) < 5 && !loud(&f), "nothing you didn't have on");
        if ["/system/fonts", "/usr/share/fonts/opentype/noto", "/usr/share/fonts/truetype"].iter().any(|d| std::path::Path::new(d).join("NotoSansCJK-Regular.ttc").exists()) {
            let f = go(&app, json!({ "id": film, "from": 2.0, "to": 4.0, "kind": "mp4", "mb": 1, "sub": { "file": far } })).await;
            assert!(light(&f, 1.0) > 60);
        }
        let v = media::probe_fresh(&app, &go(&app, json!({ "id": tall, "from": 0.0, "to": 2.0, "kind": "mp4", "mb": 0 })).await.to_string_lossy()).await.unwrap();
        assert_eq!((v["video"]["width"].as_i64(), v["video"]["height"].as_i64()), (Some(720), Some(1280)));
        let v = media::probe_fresh(&app, &go(&app, json!({ "id": hdr, "from": 0.0, "to": 2.0, "kind": "mp4", "mb": 0 })).await.to_string_lossy()).await.unwrap();
        assert_eq!((v["video"]["hdr"].as_bool(), v["video"]["bits"].as_i64()), (Some(false), Some(8)));
    }
}

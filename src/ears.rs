//! English subtitles for a video that has none: the phone listens to it and writes down in English what's said, whatever
//! language it is. Whisper (OpenAI's "small", 99 languages) through sherpa-onnx, on the phone itself: nothing about the
//! video goes anywhere. The first time it gets the 375 MB it needs for that.
//!
//! It starts where you are and goes on to the end, then does the part before. What's written is kept, so it goes on where
//! it was when it's stopped.
use crate::{api::ApiErr, db::Item, jobs::Job, media, App};
use anyhow::{anyhow, bail, Result};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{ffi::{c_char, c_int, c_void, CStr, CString}, io::Read, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc}, time::{Duration, Instant}};
use tokio::sync::oneshot;

pub const TAG: &str = "ears:";
const RATE: usize = 16_000;

const HF: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main";
/// name, where from, size, SHA-256
const FILES: [(&str, &str, u64, &str); 4] = [
    ("small-encoder.int8.onnx", "", 112_442_483, "4cbe7b22fa9026b843b60a68640c747de05bafb1a11b57edc0e66c232d9f33a9"),
    ("small-decoder.int8.onnx", "", 262_226_114, "acad50b5c782696e91b55914cc5ab4f756f1532f76e22aa6fc615f39fb69a8ee"),
    ("small-tokens.txt", "", 816_730, "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126"),
    ("silero_vad.onnx", "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx", 643_854, "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6"),
];

extern "C" {
    fn ears_open(lib: *const c_char, encoder: *const c_char, decoder: *const c_char, tokens: *const c_char, vad: *const c_char, lang: *const c_char, threads: c_int, err: *mut c_char, n: c_int) -> *mut c_void;
    fn ears_feed(e: *mut c_void, s: *const f32, n: c_int);
    fn ears_flush(e: *mut c_void);
    fn ears_next(e: *mut c_void, start: *mut f64, end: *mut f64, text: *mut c_char, n: c_int, lang: *mut c_char, m: c_int) -> c_int;
    fn ears_language(e: *mut c_void, lang: *const c_char);
    fn ears_close(e: *mut c_void);
}
struct Ears(*mut c_void);
// SAFETY: made, used and closed on one thread; only its pointer is moved there.
unsafe impl Send for Ears {}
impl Drop for Ears { fn drop(&mut self) { unsafe { ears_close(self.0) } } }
fn c(s: &str) -> CString { CString::new(s.replace('\0', "")).unwrap() }
impl Ears {
    fn open(dir: &Path, threads: usize) -> Result<Ears> {
        let lib = std::env::var("LUMEN_EARS_LIB").unwrap_or_else(|_| "libsherpa-onnx-c-api.so".into());
        let f = |i: usize| c(&dir.join(FILES[i].0).to_string_lossy());
        let mut err = [0 as c_char; 300];
        // SAFETY: strings end in a zero and live until the call returns (ears.c keeps copies); err is written within its size.
        let e = unsafe { ears_open(c(&lib).as_ptr(), f(0).as_ptr(), f(1).as_ptr(), f(2).as_ptr(), f(3).as_ptr(), c"".as_ptr(), threads as c_int, err.as_mut_ptr(), 300) };
        if e.is_null() { bail!("Lumen can't listen on this device: {}", unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy()); }
        Ok(Ears(e))
    }
    fn feed(&mut self, s: &[f32]) { unsafe { ears_feed(self.0, s.as_ptr(), s.len() as c_int) } }
    fn flush(&mut self) { unsafe { ears_flush(self.0) } }
    fn language(&mut self, l: &str) { unsafe { ears_language(self.0, c(l).as_ptr()) } }
    /// (from, to, what's said, in which language)
    fn next(&mut self) -> Option<(f64, f64, String, String)> {
        let (mut a, mut b, mut t, mut l) = (0f64, 0f64, vec![0 as c_char; 4096], [0 as c_char; 16]);
        // SAFETY: every buffer goes with its own size, and ears.c ends them in a zero.
        unsafe { (ears_next(self.0, &mut a, &mut b, t.as_mut_ptr(), 4096, l.as_mut_ptr(), 16) == 1).then(|| (a, b, CStr::from_ptr(t.as_ptr()).to_string_lossy().trim().to_string(), CStr::from_ptr(l.as_ptr()).to_string_lossy().into_owned())) }
    }
}

// ---------------------------------------------------------------- what it needs

/// One copy for the normal library and the private space.
pub fn folder(app: &App) -> PathBuf {
    let main = if crate::space::is_private(&app.data) { crate::space::main_of(&app.data) } else { app.data.clone() };
    std::env::var("LUMEN_EARS").map(PathBuf::from).unwrap_or_else(|_| main.with_file_name("ears"))
}
pub fn ready(app: &App) -> bool { let d = folder(app); FILES.iter().all(|f| std::fs::metadata(d.join(f.0)).is_ok_and(|m| m.len() == f.2)) }
pub fn size() -> u64 { FILES.iter().map(|f| f.2).sum() }
pub fn delete(app: &App) { let _ = std::fs::remove_dir_all(folder(app)); }

async fn get(app: &App, say: &(dyn Fn(u64) + Send + Sync)) -> Result<()> {
    let files: Vec<(&str, String, u64, &str)> = FILES.iter().map(|f| (f.0, if f.1.is_empty() { format!("{HF}/{}", f.0) } else { f.1.to_string() }, f.2, f.3)).collect();
    fetch(app, &folder(app), &files, say).await
}
/// Gets what isn't there yet, going on where it stopped, and checks that it's the real thing (name, address, size, SHA-256).
pub(crate) async fn fetch(app: &App, dir: &Path, files: &[(&str, String, u64, &str)], say: &(dyn Fn(u64) + Send + Sync)) -> Result<()> {
    use sha2::{Digest, Sha256};
    use tokio::io::AsyncWriteExt;
    std::fs::create_dir_all(dir)?;
    let mut before = 0;
    for (name, url, size, sha) in files {
        let (to, part, size) = (dir.join(name), dir.join(format!("{name}.part")), *size);
        if std::fs::metadata(&to).is_ok_and(|m| m.len() == size || size == 0 && m.len() > 0) { before += size; say(before); continue; }
        for turn in 0..4 {
            let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if size > 0 && have > size { let _ = std::fs::remove_file(&part); continue; }
            if size == 0 || have < size {
                let r = async {
                    let mut q = app.http.get(url).timeout(Duration::from_secs(3600));
                    if have > 0 && size > 0 { q = q.header("Range", format!("bytes={have}-")); }
                    let mut r = q.send().await?.error_for_status()?;
                    let on = have > 0 && size > 0 && r.status().as_u16() == 206;
                    let mut f = tokio::fs::OpenOptions::new().create(true).write(true).append(on).truncate(!on).open(&part).await?;
                    let mut n = if on { have } else { 0 };
                    while let Some(b) = tokio::time::timeout(Duration::from_secs(40), r.chunk()).await.map_err(|_| anyhow!("the connection stopped"))?? { f.write_all(&b).await?; n += b.len() as u64; if size > 0 && n > size { bail!("it isn't the file Lumen knows"); } say(before + n); }
                    f.flush().await?;
                    anyhow::Ok(())
                }.await;
                if let Err(e) = r { if turn == 3 { bail!("Couldn't get what Lumen needs for this: {e}"); } tokio::time::sleep(Duration::from_secs(3)).await; continue; }
            }
            let p2 = part.clone();
            let got = tokio::task::spawn_blocking(move || -> Result<String> { let mut h = Sha256::new(); let mut f = std::fs::File::open(p2)?; let mut b = vec![0u8; 1 << 20]; loop { let n = f.read(&mut b)?; if n == 0 { break; } h.update(&b[..n]); } Ok(h.finalize().iter().map(|x| format!("{x:02x}")).collect()) }).await??;
            if got == *sha || sha.is_empty() { std::fs::rename(&part, &to)?; break; }
            let _ = std::fs::remove_file(&part);
            if turn == 3 { bail!("What Lumen needs for this came in damaged. Try again later"); }
        }
        if !to.exists() { bail!("Couldn't get what Lumen needs for this"); }
        before += size;
    }
    Ok(())
}

// ---------------------------------------------------------------- what's written

/// What there is so far: lines (from, to, text) and the parts that were listened to.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Heard { lang: String, lines: Vec<(f64, f64, String)>, parts: Vec<(f64, f64)>, whole: bool }

fn paths(app: &App, id: i64) -> (PathBuf, PathBuf) { let d = app.data.join("subs"); (d.join(format!("heard-{id}.json")), d.join(format!("heard-{id}.srt"))) }
fn read(app: &App, id: i64) -> Heard { std::fs::read(paths(app, id).0).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
/// The subtitles written for this video, also when they're not complete.
pub fn file(app: &App, id: i64) -> Option<PathBuf> { let p = paths(app, id).1; p.is_file().then_some(p) }
pub fn whole(app: &App, id: i64) -> bool { read(app, id).whole }
/// The job that's writing for this video.
pub fn job(app: &App, id: i64) -> Option<Job> { let u = format!("item:{id}"); app.jobs.snapshot().into_iter().find(|j| j.finished == 0 && j.url == u && j.preset.starts_with(TAG)) }

fn save(app: &App, id: i64, h: &Heard) {
    let (a, b) = paths(app, id);
    let _ = std::fs::create_dir_all(app.data.join("subs"));
    for (p, t) in [(a, serde_json::to_string(h).unwrap_or_default()), (b, srt(&h.lines))] {
        let part = p.with_extension("new");
        if std::fs::write(&part, t).is_ok() { let _ = std::fs::rename(&part, &p); }
    }
}
fn stamp(t: f64) -> String { let ms = (t.max(0.0) * 1000.0).round() as u64; format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000) }
/// At most two lines of about 42 letters at a time, each as long as it takes to say it.
fn srt(lines: &[(f64, f64, String)]) -> String {
    let mut l = lines.to_vec();
    l.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = String::new();
    let mut n = 0;
    for (i, (from, to, text)) in l.iter().enumerate() {
        let pieces = pieces(text);
        let all: usize = pieces.iter().map(|p| p.chars().count()).sum();
        // It may stay a moment longer to be read, until the next one.
        let next = l.get(i + 1).map(|x| x.0).unwrap_or(f64::MAX);
        let to = to.max(from + (all as f64 / 17.0).max(1.0)).min(next.max(from + 0.3));
        let mut at = *from;
        for p in &pieces {
            let end = at + (to - from) * p.chars().count() as f64 / all.max(1) as f64;
            n += 1;
            out += &format!("{n}\n{} --> {}\n{}\n\n", stamp(at), stamp(end), wrap(p));
            at = end;
        }
    }
    out
}
fn pieces(t: &str) -> Vec<String> {
    // As many as it takes, about equally long, rather at the end of a sentence.
    let total = t.chars().count();
    let n = total.div_ceil(80).max(1);
    let goal = total as f64 / n as f64;
    let mut out = vec![String::new()];
    for w in t.split_whitespace() {
        let left = n.saturating_sub(out.len());
        let cur = out.last_mut().unwrap();
        let (have, more) = (cur.chars().count(), w.chars().count() + 1);
        let full = have + more > 84 || left > 0 && (have as f64 + more as f64 / 2.0 > goal || have as f64 > goal * 0.6 && cur.ends_with(['.', '?', '!']));
        if !cur.is_empty() && full { out.push(w.to_string()); continue; }
        if !cur.is_empty() { cur.push(' '); }
        cur.push_str(w);
    }
    out
}
fn wrap(t: &str) -> String {
    let n = t.chars().count();
    if n <= 42 { return t.to_string(); }
    // The space nearest to the middle.
    let mid = t.char_indices().filter(|c| c.1 == ' ').map(|c| c.0).min_by_key(|i| (*i as i64 - t.len() as i64 / 2).abs());
    match mid { Some(i) => format!("{}\n{}", &t[..i], &t[i + 1..]), None => t.to_string() }
}
/// Whisper makes things up when nobody really speaks: thanks for watching, or the same words over and over.
fn clean(t: &str, long: f64, last: Option<&str>) -> Option<String> {
    let t = t.trim().trim_matches('♪').trim();
    let bare: String = t.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    let words: Vec<&str> = bare.split_whitespace().collect();
    if words.is_empty() { return None; }
    const MADE_UP: [&str; 10] = ["thank you for watching", "thanks for watching", "thank you for watching this video", "please subscribe", "please subscribe to my channel", "subscribe to my channel", "see you in the next video", "subtitles by the amaraorg community", "music", "applause"];
    if MADE_UP.contains(&words.join(" ").as_str()) || last == Some(t) && long < 2.0 { return None; }
    // "a student who is a student who is a student": what comes three times or more in a row is said once.
    for n in 1..=8usize {
        let mut i = 0;
        while i + n * 3 <= words.len() {
            if words[i..i + n] == words[i + n..i + 2 * n] && words[i..i + n] == words[i + 2 * n..i + 3 * n] {
                if n == 1 && words.len() < 6 { break; } // "no no no"
                let keep: Vec<&str> = t.split_whitespace().take(i + n).collect();
                return (keep.len() > 1).then(|| keep.join(" "));
            }
            i += 1;
        }
    }
    Some(t.to_string())
}

// ---------------------------------------------------------------- the work

/// {id, at: where you are (seconds), track: which sound (0 = the first), url: what plays, when that isn't a file}
pub fn start(app: &App, b: &Value) -> Result<u64> {
    let it = b["id"].as_i64().and_then(|i| app.db.item(i)).ok_or_else(|| anyhow!("That video isn't here any more"))?;
    if let Some(j) = job(app, it.id) { return Ok(j.id); }
    if !ready(app) && crate::jobs::held(app) { bail!("The first time Lumen gets {} MB for this. Connect to Wi-Fi first", size() / 1_000_000); }
    let title = if it.title.trim().is_empty() { b["title"].as_str().unwrap_or("Video") } else { &it.title };
    Ok(app.jobs.add(Job { kind: "export".into(), url: format!("item:{}", it.id), title: format!("{title} → English subtitles"),
        preset: format!("{TAG}{}", json!({ "at": b["at"].as_f64().unwrap_or(0.0), "track": b["track"].as_i64().unwrap_or(0).max(0), "url": b["url"].as_str().filter(|u| u.starts_with("http://") || u.starts_with("https://")).unwrap_or("") })), ..Default::default() }))
}
pub async fn post(State(app): State<App>, Json(b): Json<Value>) -> std::result::Result<Json<Value>, ApiErr> { Ok(Json(json!({ "job": start(&app, &b)? }))) }

/// What's written so far.
pub async fn text(State(app): State<App>, axum::extract::Path(id): axum::extract::Path<i64>) -> String { file(&app, id).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default() }

/// The parts that weren't listened to yet: from where you are to the end, then the rest.
fn gaps(done: &[(f64, f64)], at: f64, dur: f64) -> Vec<(f64, f64)> {
    let mut d = done.to_vec();
    d.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut out, mut p) = (vec![], 0.0);
    for (a, b) in d { if a - p > 1.0 { out.push((p, a)); } p = f64::max(p, b); }
    if dur - p > 1.0 { out.push((p, dur)); }
    let mut late = vec![];
    let mut now = vec![];
    for (a, b) in out { if b <= at { late.push((a, b)); } else if a < at - 1.0 { now.push((at, b)); late.push((a, at)); } else { now.push((a, b)); } }
    now.extend(late);
    now
}

pub async fn run(app: &App, job: &Job, it: &Item, cancel: oneshot::Receiver<()>) -> Result<()> {
    let jid = job.id;
    let w: Value = serde_json::from_str(job.preset.strip_prefix(TAG).unwrap_or("")).unwrap_or(Value::Null);
    let stop = Arc::new(AtomicBool::new(false));
    let (s2, a2) = (stop.clone(), app.clone());
    let end = tokio_util::sync::CancellationToken::new();
    let (e2, guard) = (end.clone(), end.clone().drop_guard());
    tokio::spawn(async move { tokio::select! { r = cancel => if r.is_ok() { s2.store(true, Relaxed); e2.cancel(); }, _ = e2.cancelled() => {} } });
    if !ready(app) {
        let say = move |n: u64| a2.jobs.update(jid, |j| { j.progress = (n as f64 / size() as f64 * 100.0) as f32; j.stage = format!("getting what it needs to listen, only this once ({} of {} MB)", n / 1_000_000, size() / 1_000_000); });
        tokio::select! { r = get(app, &say) => r?, _ = end.cancelled() => bail!("Stopped") }
    }
    app.jobs.update(jid, |j| { j.progress = 0.0; j.stage = "starting".into(); });
    let url = w["url"].as_str().unwrap_or("");
    let input = match media::input_for(app, it) { Some(i) => i, None if !url.is_empty() => url.to_string(), None => crate::clips::inputs(app, it).await?.pop().ok_or_else(|| anyhow!("There's no sound to listen to"))? };
    let info = media::probe(app, &input).await?;
    let tracks = info["audio"].as_array().map(|a| a.len()).unwrap_or(0) as i64;
    if tracks == 0 { bail!("This video has no sound"); }
    let track = w["track"].as_i64().unwrap_or(0).min(tracks - 1);
    let dur = info["duration"].as_f64().filter(|d| *d > 1.0).or(it.duration).ok_or_else(|| anyhow!("Lumen can't tell how long this video is"))?;
    let (a, id, at, ff) = (app.clone(), it.id, w["at"].as_f64().unwrap_or(0.0).clamp(0.0, dur), media::tool(app, "ffmpeg"));
    let (tx, rx) = oneshot::channel();
    // A thread of its own that lets everything else go first (and so do the threads that Whisper starts from it).
    std::thread::Builder::new().name("ears".into()).spawn(move || {
        #[cfg(unix)]
        // SAFETY: only lowers this thread's priority.
        unsafe { libc::setpriority(libc::PRIO_PROCESS as _, 0, 10); }
        let _ = tx.send(listen(&a, jid, id, &ff, &input, track, at, dur, &stop));
    })?;
    let r = rx.await.map_err(|_| anyhow!("Listening stopped unexpectedly"))?;
    drop(guard);
    r
}

#[allow(clippy::too_many_arguments)]
fn listen(app: &App, jid: u64, id: i64, ffmpeg: &Path, input: &str, track: i64, at: f64, dur: f64, stop: &AtomicBool) -> Result<()> {
    let mut h = read(app, id);
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    // (the big ones: more threads than those makes a phone slower, not faster)
    let mut ears = Ears::open(&folder(app), (cores / 2).clamp(2, 4))?;
    if !h.lang.is_empty() { ears.language(&h.lang); }
    let mut votes: std::collections::HashMap<String, f64> = Default::default();
    let mut heard = 0;
    let began = Instant::now();
    let todo = gaps(&h.parts, at, dur);
    let all: f64 = todo.iter().map(|g| g.1 - g.0).sum::<f64>().max(1.0);
    let mut before = 0.0;
    for (from, to) in todo {
        let mut c = std::process::Command::new(ffmpeg);
        c.args(["-hide_banner", "-nostats", "-loglevel", "error"]);
        if from > 0.0 { c.args(["-ss", &format!("{from:.3}")]); }
        c.args(["-t", &format!("{:.3}", to - from), "-i", input, "-map", &format!("0:a:{track}"), "-vn", "-sn", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"]);
        let mut child = c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn()?;
        let mut out = child.stdout.take().ok_or_else(|| anyhow!("no sound"))?;
        let (mut raw, mut sound) = (vec![0u8; 512 * 2 * 16], vec![0f32; 512 * 16]);
        let (mut fed, mut covered, mut saved) = (0usize, from, Instant::now());
        // (the time in the pieces counts from the first sample ever given to it)
        let base = from - offset(&mut ears);
        loop {
            if stop.load(Relaxed) { let _ = child.kill(); let _ = child.wait(); add(&mut h.parts, from, covered); save(app, id, &h); bail!("Stopped"); }
            let mut n = 0;
            while n < raw.len() { match out.read(&mut raw[n..]) { Ok(0) => break, Ok(k) => n += k, Err(_) => break } }
            let last = n < raw.len();
            for (i, s) in raw[..n - n % 2].chunks_exact(2).enumerate() { sound[i] = i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0; }
            let count = n / 2;
            sound[count..].fill(0.0);
            ears.feed(&sound[..if last { count.div_ceil(512) * 512 } else { count }]);
            FED.with(|f| f.set(f.get() + if last { count.div_ceil(512) * 512 } else { count }));
            fed += count;
            if last { ears.flush(); }
            let mut new = false;
            while let Some((a, b, text, lang)) = ears.next() {
                let (a, b) = ((base + a).max(from), (base + b).min(to));
                if h.lang.is_empty() && !lang.is_empty() {
                    *votes.entry(lang).or_default() += b - a;
                    heard += 1;
                    if heard >= 8 { h.lang = votes.iter().max_by(|x, y| x.1.total_cmp(y.1)).map(|x| x.0.clone()).unwrap_or_default(); ears.language(&h.lang); }
                }
                if let Some(t) = clean(&text, b - a, h.lines.last().map(|l| l.2.as_str())) { h.lines.retain(|l| (l.0 - a).abs() > 0.05); h.lines.push((a, b, t)); new = true; }
                covered = b;
                if stop.load(Relaxed) { break; }
            }
            let here = (fed as f64 / RATE as f64).min(to - from);
            if new && saved.elapsed() > Duration::from_secs(3) || last { saved = Instant::now(); if last { covered = to; add(&mut h.parts, from, to); } save(app, id, &h); }
            let p = (before + here) / all;
            let left = began.elapsed().as_secs_f64() / p.max(0.001) * (1.0 - p);
            app.jobs.update(jid, |j| { j.progress = (p * 100.0).min(99.0) as f32; j.stage = "listening and writing".into(); j.eta = if p > 0.02 { clock(left) } else { String::new() }; });
            if last { break; }
        }
        let ok = child.wait().is_ok_and(|s| s.success());
        // Nothing came out at all: that's not a silent video.
        if fed < RATE / 2 && !ok { h.parts.retain(|p| *p != (from, to)); save(app, id, &h); bail!("Lumen couldn't read the sound of this video"); }
        before += to - from;
    }
    h.whole = true;
    save(app, id, &h);
    app.jobs.update(jid, |j| { j.eta.clear(); j.stage = format!("{} lines", h.lines.len()); });
    Ok(())
}
/// "04:10", as other jobs say how long it takes.
fn clock(s: f64) -> String { let s = s as u64; if s >= 3600 { format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) } }
thread_local! { static FED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
/// How much sound it has had already (its clock goes on from one part to the next).
fn offset(_: &mut Ears) -> f64 { FED.with(|f| f.get()) as f64 / RATE as f64 }
fn add(parts: &mut Vec<(f64, f64)>, a: f64, b: f64) {
    if b <= a { return; }
    parts.push((a, b));
    parts.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out: Vec<(f64, f64)> = vec![];
    for p in parts.drain(..) { match out.last_mut() { Some(l) if p.0 <= l.1 + 0.05 => l.1 = l.1.max(p.1), _ => out.push(p) } }
    *parts = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn writing() {
        assert_eq!(gaps(&[], 0.0, 100.0), [(0.0, 100.0)]);
        assert_eq!(gaps(&[], 40.0, 100.0), [(40.0, 100.0), (0.0, 40.0)]);
        assert_eq!(gaps(&[(40.0, 70.0)], 50.0, 100.0), [(70.0, 100.0), (0.0, 40.0)]);
        assert_eq!(gaps(&[(0.0, 99.5)], 50.0, 100.0), []);
        let mut p = vec![(40.0, 50.0)];
        add(&mut p, 0.0, 40.0);
        assert_eq!(p, [(0.0, 50.0)]);
        assert_eq!(clean("Thank you for watching!", 1.0, None), None);
        assert_eq!(clean("My junior is a student who is a student who is a student who is a student who is", 3.0, None).unwrap(), "My junior is a student who");
        assert_eq!(clean("No, no, no!", 1.0, None).unwrap(), "No, no, no!");
        assert_eq!(clean("I'll be back.", 1.0, None).unwrap(), "I'll be back.");
        let s = srt(&[(5.0, 7.0, "Second.".into()), (1.0, 2.0, "First one is a longer sentence that has to go over two lines.".into())]);
        assert!(s.starts_with("1\n00:00:01,000 --> 00:00:04,588\nFirst one is a longer sentence\nthat has to go over two lines.\n\n2\n00:00:05,000 --> 00:00:07,000\nSecond."), "{s}");
        assert_eq!(pieces(&"word ".repeat(40)).iter().map(|p| p.len() <= 84 && p.len() > 50).collect::<Vec<_>>(), [true, true, true]);
        assert_eq!(pieces("My junior high school is a bento school, so if I don't have it, I buy a 50 yen school-selling bread.").len(), 2);
        assert!(pieces("My junior high school is a bento school, so if I don't have it, I buy a 50 yen school-selling bread.")[1].len() > 35);
    }
    /// With the real thing (LUMEN_EARS, LUMEN_EARS_LIB) and a Japanese recording (LUMEN_EARS_WAV): stopped half-way, gone on, complete.
    #[tokio::test]
    async fn really() {
        let Ok(wav) = std::env::var("LUMEN_EARS_WAV") else { return };
        let app = crate::test_app();
        if !ready(&app) { get(&app, &|_| {}).await.unwrap(); }
        assert!(ready(&app));
        let sid = app.db.upsert_section_source("", "local:x", "X", "movie", "", "", "").unwrap();
        let (id, _) = app.db.insert_item(sid, &crate::db::Entry { url: "file:x".into(), title: "Talk".into(), ..Default::default() }).unwrap();
        app.db.set_done(id, &wav, &json!([]), false);
        let j = start(&app, &json!({ "id": id, "at": 9.0 })).unwrap();
        assert_eq!(start(&app, &json!({ "id": id })).unwrap(), j);
        let (_tx, rx) = oneshot::channel();
        let t = Instant::now();
        run(&app, &app.jobs.get(j).unwrap(), &app.db.item(id).unwrap(), rx).await.unwrap();
        let s = std::fs::read_to_string(file(&app, id).unwrap()).unwrap();
        println!("EARS {:.1} s for {:?}, {}\n{s}", t.elapsed().as_secs_f32(), read(&app, id).parts, read(&app, id).lang);
        assert!(whole(&app, id) && s.to_lowercase().contains("bread"));
    }
}

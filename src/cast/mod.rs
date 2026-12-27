//! Playing on a TV or speaker: finds them (find.rs), talks to them (chrome.rs, dlna.rs), gives them the video through a door of its
//! own on the Wi-Fi (serve.rs), and turns what they can't play into what they can (make.rs).
//!
//! The phone stays the one that knows everything: the TV only ever gets an address for one video, that only works for that TV and
//! only while it plays. What a source wants to be told (headers, links that belong to you) stays here.
pub mod chrome;
pub mod dlna;
pub mod find;
pub mod make;
pub mod serve;

use crate::{media, App};
use anyhow::{anyhow, bail, Result};
use make::{How, Recipe, Video};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::{net::SocketAddr, path::Path, sync::Arc, time::{Duration, Instant}};
use tokio::sync::mpsc;

#[derive(Clone, Debug)]
pub struct Device { pub id: String, pub name: String, pub model: String, pub at: SocketAddr, pub picture: bool, pub kind: Kind }
#[derive(Clone, Debug)]
pub enum Kind {
    Cast,
    /// Addresses to talk to, each with the name of the service there.
    Dlna { transport: (String, String), rendering: Option<(String, String)>, manager: Option<(String, String)> },
}

/// What a device is told to play.
pub struct Media { pub url: String, pub mime: String, pub title: String, pub sub: String, pub art: Option<String>, pub subs: Option<String>, pub duration: f64, pub live: bool, pub video: bool }

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Play { #[default] Loading, On, Paused, Ended, Broken, Taken }
#[derive(Clone, Default, Debug)]
pub struct Status { pub play: Play, pub pos: f64, pub at: Option<Instant>, pub dur: Option<f64>, pub volume: Option<f64> }

/// How it's going, for the screen.
#[derive(Clone, Default, Debug)]
pub struct Now {
    pub device: String, pub device_id: String,
    /// It has a screen.
    pub picture: bool,
    pub item: i64, pub title: String, pub sub: String, pub video: bool,
    /// What it's doing before it plays ("" = it plays).
    pub stage: String,
    pub playing: bool, pub ended: bool,
    /// It's over: stopped here, or on the TV itself (`error` says why when something went wrong).
    pub over: bool, pub error: Option<String>,
    pub pos: f64, pub dur: f64, at: Option<Instant>,
    pub volume: Option<f64>,
    /// The subtitles and languages there are: key/label, and which is on.
    pub subs: Vec<(String, String)>, pub sub_on: String,
    pub sounds: Vec<(usize, String)>, pub sound_on: usize,
}

#[derive(Clone, Debug)]
pub struct Wish {
    pub item: i64,
    /// Where to start; None: where you were.
    pub from: Option<f64>,
    /// Languages for the subtitles, the first one there is. Empty: none.
    pub subs: Vec<String>,
    /// Language of the sound, when there's a choice.
    pub sound: String,
    /// A video you're only listening to.
    pub only_sound: bool,
}

/// What comes after this one is for the app to say (a queue of songs, or a sleep timer that stops here).
static ALONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn alone(on: bool) { ALONE.store(on, std::sync::atomic::Ordering::Relaxed); }

pub enum Do { Play, Pause, Seek(f64), Volume(f64), Subs(String), Sound(usize), Item(Wish), Stop }

struct Session { tx: mpsc::UnboundedSender<Do>, now: Arc<Mutex<Now>> }
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// What's playing on a TV, if anything. (Between two answers of the TV, the clock here goes on by itself.)
pub fn now() -> Option<Now> {
    let s = SESSION.lock();
    let mut n = s.as_ref()?.now.lock().clone();
    n.pos = here(&n);
    Some(n)
}
fn here(n: &Now) -> f64 {
    let Some(at) = n.at.filter(|_| n.playing) else { return n.pos };
    (n.pos + at.elapsed().as_secs_f64().min(15.0)).min(if n.dur > 0.0 { n.dur } else { f64::MAX })
}
pub fn on() -> bool { SESSION.lock().as_ref().is_some_and(|s| !s.now.lock().over) }
pub fn tell(d: Do) { if let Some(s) = &*SESSION.lock() { let _ = s.tx.send(d); } }
/// The screen has seen that it's over.
pub fn forget() { let mut s = SESSION.lock(); if s.as_ref().is_some_and(|s| s.now.lock().over) { *s = None; } }

pub fn start(app: &App, device: Device, wish: Wish) {
    let (tx, rx) = mpsc::unbounded_channel();
    let now = Arc::new(Mutex::new(Now { device: device.name.clone(), device_id: device.id.clone(), picture: device.picture, item: wish.item, stage: "Connecting…".into(), video: true, ..Default::default() }));
    if let Some(old) = SESSION.lock().replace(Session { tx, now: now.clone() }) { let _ = old.tx.send(Do::Stop); }
    let app = app.clone();
    tokio::spawn(async move {
        let r = work(&app, &device, wish, &now, rx).await;
        let mut w = now.lock();
        if let Err(e) = r { let e = crate::words::once(&e.to_string()); eprintln!("cast: {e}"); w.error = Some(e); }
        w.over = true;
        w.pos = here(&w); // (the phone goes on from there)
        w.playing = false;
    });
}

// ---------------------------------------------------------------- over the engine's own door (for tests, and whoever wants to)

static FOUND: Mutex<Vec<Device>> = Mutex::new(vec![]);
/// Looks around for `long`; each device is told about once, as it answers.
pub async fn look(app: &App, long: Duration, mut tell: impl FnMut(&Device)) -> Result<()> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let find = tokio::spawn(find::look(app.http.clone(), long, tx));
    while let Some(d) = rx.recv().await {
        let mut f = FOUND.lock();
        match f.iter_mut().find(|x| x.id == d.id) { Some(x) => *x = d.clone(), None => f.push(d.clone()) }
        drop(f);
        tell(&d);
    }
    find.await?
}
pub fn found() -> Vec<Device> { FOUND.lock().clone() }

pub fn routes() -> axum::Router<App> {
    use axum::{extract::State, routing::{get, post}, Json};
    let show = || match now() { Some(n) => json!({ "device": n.device, "item": n.item, "title": n.title, "sub": n.sub, "video": n.video, "stage": n.stage, "playing": n.playing, "ended": n.ended, "over": n.over, "error": n.error, "pos": n.pos, "dur": n.dur, "volume": n.volume, "subs": n.subs, "sub_on": n.sub_on, "sounds": n.sounds, "sound_on": n.sound_on }), None => Value::Null };
    axum::Router::new()
        .route("/api/cast", get(move || async move { Json(show()) }))
        .route("/api/cast/look", post(|State(app): State<App>| async move {
            let r = look(&app, Duration::from_secs(3), |_| {}).await;
            Json(json!({ "error": r.err().map(|e| e.to_string()), "devices": found().iter().map(|d| json!({ "id": d.id, "name": d.name, "model": d.model, "picture": d.picture })).collect::<Vec<_>>() }))
        }))
        .route("/api/cast/start", post(|State(app): State<App>, Json(b): Json<Value>| async move {
            let Some(d) = found().into_iter().find(|d| b["device"] == d.id.as_str()) else { return Json(json!({ "error": "not found" })) };
            start(&app, d, wish(&b));
            Json(json!({ "ok": true }))
        }))
        .route("/api/cast/do", post(|Json(b): Json<Value>| async move {
            let n = b["value"].as_f64().unwrap_or(0.0);
            tell(match b["what"].as_str().unwrap_or("") { "play" => Do::Play, "pause" => Do::Pause, "seek" => Do::Seek(n), "volume" => Do::Volume(n), "subs" => Do::Subs(b["value"].as_str().unwrap_or("").into()), "sound" => Do::Sound(n as usize), "item" => Do::Item(wish(&b)), _ => Do::Stop });
            Json(json!({ "ok": true }))
        }))
}
fn wish(b: &Value) -> Wish {
    Wish { item: b["item"].as_i64().unwrap_or(0), from: b["from"].as_f64(), subs: b["subs"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect(), sound: b["sound"].as_str().unwrap_or("").into(), only_sound: b["only_sound"] == true }
}

// ---------------------------------------------------------------- one way to talk to both kinds

enum Link { Chrome(chrome::Chrome), Tv(dlna::Tv) }
impl Link {
    async fn connect(app: &App, d: &Device) -> Result<Link> {
        Ok(match &d.kind {
            Kind::Cast => Link::Chrome(chrome::Chrome::connect(d.at).await?),
            Kind::Dlna { transport, rendering, manager } => Link::Tv(dlna::Tv::new(app.http.clone(), transport.clone(), rendering.clone(), manager.clone())),
        })
    }
    async fn plays(&self) -> String { match self { Link::Chrome(_) => String::new(), Link::Tv(t) => t.plays().await } }
    async fn load(&mut self, m: &Media, from: f64) -> Result<()> { match self { Link::Chrome(c) => c.load(m, from).await, Link::Tv(t) => t.load(m, from).await } }
    async fn play(&mut self) -> Result<()> { match self { Link::Chrome(c) => c.play().await, Link::Tv(t) => t.play().await } }
    async fn pause(&mut self) -> Result<()> { match self { Link::Chrome(c) => c.pause().await, Link::Tv(t) => t.pause().await } }
    async fn seek(&mut self, to: f64) -> Result<()> { match self { Link::Chrome(c) => c.seek(to).await, Link::Tv(t) => t.seek(to).await } }
    async fn volume(&mut self, v: f64) -> Result<()> { match self { Link::Chrome(c) => c.volume(v).await, Link::Tv(t) => t.volume(v).await } }
    async fn status(&mut self) -> Result<Status> { match self { Link::Chrome(c) => c.status().await, Link::Tv(t) => t.status().await } }
    async fn stop(&mut self) { match self { Link::Chrome(c) => c.stop().await, Link::Tv(t) => t.stop().await } }
}

// ---------------------------------------------------------------- what's played

struct Sub { key: String, label: String, lang: String }
struct Thing { src: Value, info: Value, input: String, sound: Option<String>, headers: Vec<(String, String)>, subs: Vec<Sub>, sub: String, audio_n: usize, video: bool, duration: f64, title: String, under: String, art: Option<serve::What>, on_phone: bool, keep: bool, broke: Option<Instant> }

async fn prepare(app: &App, w: Wish) -> Result<Thing> {
    let it = app.db.item(w.item).ok_or_else(|| anyhow!("That isn't in your library any more"))?;
    // (1080p: what every TV shows, and YouTube has it in the kind of video they all know)
    let src = crate::api::source_for(app, w.item, json!({ "quality": 1080, "sound": w.only_sound })).await?;
    let s = |k: &str| src[k].as_str().unwrap_or("").to_string();
    let (input, sound) = (s("url"), src["audio_url"].as_str().filter(|u| !u.is_empty()).map(String::from));
    if input.is_empty() { bail!("there's no address for this one"); }
    let headers: Vec<(String, String)> = src["headers"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
    let mut info = look_inside(app, &input, &headers).await?;
    if let Some(a) = &sound { let b = look_inside(app, a, &[]).await?; info["audio"] = b["audio"].clone(); }
    let on_phone = it.status == "done" && Path::new(&it.file).exists();
    let video = !info["video"].is_null() && src["audio"] != true && !w.only_sound;
    let mut subs: Vec<Sub> = vec![];
    if video {
        let l = |v: &Value| v["lang"].as_str().unwrap_or("").to_string();
        for c in src["captions"].as_array().into_iter().flatten() { subs.push(Sub { key: format!("c{}", c["key"].as_str().unwrap_or("")), label: name(&l(c)), lang: l(c) }); }
        if src["youtube"].is_null() {
            // (the ones inside a film that isn't on the phone would mean reading all of it first)
            let list = tokio::time::timeout(Duration::from_secs(12), media::subtitle_list(app, &it, Some(&info))).await.unwrap_or_default();
            for x in list { let k = x["key"].as_str().unwrap_or("").to_string(); if on_phone || !k.starts_with('e') { subs.push(Sub { key: k, label: x["label"].as_str().unwrap_or("").replace("Unknown (", "Subtitles ("), lang: l(&x) }); } }
        }
    }
    let same = |a: &str, b: &str| !a.is_empty() && media::lang_name(short(a)) == media::lang_name(short(b));
    // (many files don't say which language theirs are in)
    let sub = w.subs.iter().find_map(|l| subs.iter().find(|x| same(&x.lang, l))).or(subs.iter().find(|x| !w.subs.is_empty() && matches!(x.lang.as_str(), "" | "und"))).map(|x| x.key.clone()).unwrap_or_default();
    let sounds = info["audio"].as_array().cloned().unwrap_or_default();
    let audio_n = sounds.iter().position(|a| same(a["lang"].as_str().unwrap_or(""), &w.sound)).unwrap_or_else(|| media::pick_audio(&info, app.settings().prefer_dub));
    let (show, season, episode) = (s("show"), src["season"].as_i64(), src["episode"].as_i64());
    let title = crate::words::bare_title(&if s("title").is_empty() { it.title.clone() } else { s("title") }, season, episode);
    let under = if !video { if it.artist.is_empty() { it.uploader.clone() } else { it.artist.clone() } }
        else if let (Some(s), Some(e)) = (season, episode) { format!("{show} · S{s} E{e}") } else if show != title { show } else { String::new() };
    let poster = it.source_id.filter(|_| video && src["youtube"].is_null()).and_then(|i| app.db.source(i)).map(|s| s.thumb).filter(|t| !t.is_empty()).unwrap_or(it.thumb.clone());
    let art = if poster.starts_with("http") { Some(serve::What::Web { url: poster, headers: vec![], mime: "image/jpeg".into() }) }
        else { std::fs::read(&poster).ok().filter(|b| b.len() < 4 << 20).map(|b| serve::What::Picture(b, "image/jpeg".into())) };
    let duration = info["duration"].as_f64().filter(|d| *d > 0.0).or(it.duration).unwrap_or(0.0);
    Ok(Thing { input, sound, headers, subs, sub, audio_n, video, duration, title, under, art, on_phone, info, keep: video || it.section != "music" && crate::yt::video_id(&it.url).is_none(), broke: None, src })
}
fn short(l: &str) -> &str { l.split(['-', '_']).next().unwrap_or(l) }
fn name(l: &str) -> String { let n = media::lang_name(short(l)); if n.is_empty() { "Subtitles".into() } else { n } }

async fn look_inside(app: &App, input: &str, headers: &[(String, String)]) -> Result<Value> {
    if headers.is_empty() { return media::probe(app, input).await; }
    let h: String = headers.iter().map(|(k, v)| format!("{}: {}\r\n", k.replace(['\r', '\n'], ""), v.replace(['\r', '\n'], ""))).collect();
    let out = tokio::time::timeout(Duration::from_secs(60), crate::tools::cmd(&media::tool(app, "ffprobe")).args(["-v", "error", "-headers", &h, "-print_format", "json", "-show_format", "-show_streams", input]).output()).await.map_err(|_| anyhow!("Reading the video took too long"))??;
    if !out.status.success() { bail!("the video can't be opened"); }
    Ok(media::summarize(&serde_json::from_slice(&out.stdout)?))
}

async fn words(app: &App, t: &Thing, item: i64) -> Option<String> {
    if t.sub.is_empty() { return None; }
    let key = &t.sub;
    let r = async {
        if let (Some(k), Some(v)) = (key.strip_prefix('c'), t.src["youtube"].as_str()) { return as_vtt(app, &std::fs::read(crate::yt::caption(app, v, k).await?)?).await; }
        let it = app.db.item(item).ok_or_else(|| anyhow!("gone"))?;
        media::subtitle_vtt(app, &it, key).await
    }.await;
    r.map_err(|e| eprintln!("cast: no subtitles: {}", crate::words::once(&e.to_string()))).ok()
}
async fn as_vtt(app: &App, b: &[u8]) -> Result<String> {
    let t = String::from_utf8_lossy(b);
    if t.trim_start_matches('\u{feff}').starts_with("WEBVTT") { return Ok(t.trim_start_matches('\u{feff}').to_string()); }
    let f = app.data.join("tmp").join(format!("cast-{}.srt", std::process::id()));
    let _ = std::fs::create_dir_all(app.data.join("tmp"));
    std::fs::write(&f, b)?;
    let o = crate::tools::cmd(&media::tool(app, "ffmpeg")).args(["-hide_banner", "-loglevel", "error", "-i"]).arg(&f).args(["-f", "webvtt", "pipe:1"]).output().await;
    let _ = std::fs::remove_file(&f);
    let o = o?;
    if !o.status.success() { bail!("they can't be read"); }
    Ok(String::from_utf8_lossy(&o.stdout).to_string())
}

// ---------------------------------------------------------------- the evening

/// How it went with one video, or with one place in it.
/// `Way`: another way of giving it; true = the TV said no to this one.
enum After { Again(f64), Next(Wish), Way(bool), Over }

async fn work(app: &App, dev: &Device, mut wish: Wish, now: &Mutex<Now>, mut rx: mpsc::UnboundedReceiver<Do>) -> Result<()> {
    let cast = matches!(dev.kind, Kind::Cast);
    let mut link = match Link::connect(app, dev).await { Ok(l) => l, Err(e) => bail!("{}: {e}", dev.name) };
    let door = serve::Door::open(app, dev.at, !cast).await?;
    let sinks = link.plays().await;
    loop {
        { let mut n = now.lock(); let (device, device_id, volume, picture) = (n.device.clone(), n.device_id.clone(), n.volume, n.picture); *n = Now { device, device_id, volume, picture, item: wish.item, video: n.video, title: std::mem::take(&mut n.title), stage: "Getting the video ready…".into(), pos: wish.from.unwrap_or(0.0), ..Default::default() }; }
        let ready = 'one: loop {
            let p = prepare(app, wish.clone());
            tokio::pin!(p);
            loop {
                tokio::select! {
                    t = &mut p => break 'one t,
                    d = rx.recv() => match d {
                        None | Some(Do::Stop) => { link.stop().await; return Ok(()); }
                        // (another one was chosen meanwhile: that one, and this can still be stopped)
                        Some(Do::Item(w)) => { now.lock().item = w.item; wish = w; continue 'one; }
                        Some(Do::Seek(to)) => { wish.from = Some(to.max(0.0)); now.lock().pos = to.max(0.0); }
                        Some(Do::Volume(v)) => { let v = v.clamp(0.0, 1.0); now.lock().volume = Some(v); let _ = link.volume(v).await; }
                        Some(_) => {}
                    },
                }
            }
        };
        // (what played before it doesn't go on there without a remote)
        let mut t = match ready { Ok(t) => t, Err(e) => { link.stop().await; return Err(e); } };
        if t.video && !dev.picture { link.stop().await; bail!("{} is a speaker: it has no screen for this", dev.name); }
        let mut from = wish.from.unwrap_or(t.src["start"].as_f64().unwrap_or(0.0));
        if t.duration > 0.0 && from > t.duration - 5.0 { from = 0.0; }
        {
            let mut n = now.lock();
            (n.title, n.sub, n.video, n.dur, n.pos) = (t.title.clone(), t.under.clone(), t.video, t.duration, from);
            n.subs = t.subs.iter().map(|s| (s.key.clone(), s.label.clone())).collect();
            n.sounds = t.info["audio"].as_array().into_iter().flatten().enumerate().map(|(i, a)| (i, { let (l, x) = (a["lang"].as_str().unwrap_or(""), a["title"].as_str().unwrap_or("")); let l = if l.is_empty() { String::new() } else { media::lang_name(l) }; if l.is_empty() && x.is_empty() { format!("Track {}", i + 1) } else if x.is_empty() { l } else if l.is_empty() { x.into() } else { format!("{l}, {x}") } })).collect();
        }
        // What this one refused before isn't tried again: the next episode starts straight away.
        static REFUSED: Mutex<Vec<(String, String, How)>> = Mutex::new(vec![]);
        let kind = format!("{} {} {}", t.info["container"], t.info["video"]["codec"], t.info["video"]["bits"]);
        let mut way = make::ways(&t.info, t.audio_n, t.sound.is_some(), cast, &sinks).iter().take_while(|w| REFUSED.lock().iter().any(|r| r.0 == dev.id && r.1 == kind && r.2 == **w)).count();
        let after = loop {
            { let mut n = now.lock(); (n.sub_on, n.sound_on, n.ended) = (t.sub.clone(), t.audio_n, false); }
            let ways = make::ways(&t.info, t.audio_n, t.sound.is_some(), cast, &sinks);
            let how = ways[way.min(ways.len() - 1)];
            let last = way + 1 >= ways.len();
            match one(app, dev, &mut link, &door, &mut t, wish.item, how, last, &sinks, from, now, &mut rx).await {
                Ok(After::Way(no)) => { if no { let mut r = REFUSED.lock(); r.push((dev.id.clone(), kind.clone(), how)); if r.len() > 60 { r.remove(0); } } way += 1; from = now.lock().pos.max(from); }
                Ok(After::Again(at)) => from = at,
                Ok(o) => break o,
                Err(e) => { link.stop().await; return Err(e); }
            }
        };
        match after { After::Next(w) => wish = w, _ => return Ok(()) }
    }
}

#[allow(clippy::too_many_arguments)]
async fn one(app: &App, dev: &Device, link: &mut Link, door: &serve::Door, t: &mut Thing, item: i64, how: How, last: bool, sinks: &str, from: f64, now: &Mutex<Now>, rx: &mut mpsc::UnboundedReceiver<Do>) -> Result<After> {
    let cast = matches!(dev.kind, Kind::Cast);
    let live = how != How::AsIs;
    let vcodec = t.info["video"]["codec"].as_str().unwrap_or("");
    { let mut n = now.lock(); n.stage = if how == How::Remake && t.video { format!("Making it fit for {}…", dev.name) } else { format!("Starting on {}…{}", dev.name, if cast { "" } else { " It may ask you if that's OK." }) }; n.playing = false; n.pos = from; }
    // What's made on the way starts at a full picture, or sound and picture would run apart.
    let base = if !live || from < 0.5 { 0.0 } else if how == How::Wrap && t.video { media::keyframe_before(app, &t.input, from).await } else { from };
    door.clear();
    let what = if live {
        let silent = t.info["audio"].as_array().is_none_or(|a| a.is_empty());
        serve::What::Live(Recipe { input: t.input.clone(), sound: t.sound.clone(), headers: t.headers.clone(), start: base, audio_n: t.audio_n, ts: !cast, silent, audio: make::sound(&t.info, t.audio_n, cast),
            video: t.video.then_some(if how == How::Wrap { Video::Copy { hevc: vcodec == "hevc" } } else { Video::H264 }) })
    } else {
        let mime = make::mime(t.info["container"].as_str().unwrap_or(""), t.video, vcodec).to_string();
        if t.input.starts_with("http") { serve::What::Web { url: t.input.clone(), headers: t.headers.clone(), mime } } else { serve::What::File(t.input.clone().into(), mime) }
    };
    let (mime, ending) = match &what { serve::What::Live(r) => (r.mime().to_string(), r.ending()), serve::What::Web { mime, .. } | serve::What::File(_, mime) => (mime.clone(), ending(mime)), _ => unreachable!() };
    let mime = if cast { mime } else { make::spelled(&mime, sinks) };
    let vtt = words(app, t, item).await.map(|v| if base > 0.0 { media::shift_vtt(&v, base) } else { v });
    let subs = vtt.map(|v| if cast { door.share(serve::What::Text(v, "text/vtt; charset=utf-8"), "subtitles.vtt") } else { door.share(serve::What::Text(dlna::subtitles(&v), "application/x-subrip"), "video.srt") });
    if let Some(s) = &subs { door.captions(s); }
    let art = t.art.take().map(|a| match a { serve::What::Picture(b, m) => { t.art = Some(serve::What::Picture(b.clone(), m.clone())); serve::What::Picture(b, m) } serve::What::Web { url, headers, mime } => { t.art = Some(serve::What::Web { url: url.clone(), headers: headers.clone(), mime: mime.clone() }); serve::What::Web { url, headers, mime } } o => o }).map(|a| door.share(a, "cover.jpg"));
    // A TV, and other phones on the same Wi-Fi, show what plays: not what's in the private space.
    let (title, sub, art) = if crate::space::is_private(&app.data) { ("Lumen".into(), String::new(), None) } else { (t.title.clone(), t.under.clone(), art) };
    let m = Media { url: door.share(what, &format!("video.{ending}")), mime, title, sub, art, subs, duration: t.duration, live, video: t.video };
    println!("cast: {} on {} ({}), {how:?}, {} from {:.1} s", if t.video { "a video" } else { "sound" }, if cast { "a Chromecast" } else { "a TV" }, dev.model, m.mime, if live { base } else { from });
    let next = |t: &Thing| t.src["next"]["id"].as_i64();
    let mut later: Vec<Do> = vec![];
    let r = {
        let loading = link.load(&m, if live { 0.0 } else { from });
        tokio::pin!(loading);
        loop {
            tokio::select! {
                r = &mut loading => break r,
                d = rx.recv() => match d {
                    None | Some(Do::Stop) => { later.push(Do::Stop); break Ok(()); }
                    Some(Do::Item(w)) => return Ok(After::Next(w)),
                    Some(Do::Seek(to)) => return Ok(After::Again(to.clamp(0.0, if t.duration > 1.0 { t.duration - 1.0 } else { f64::MAX }))),
                    Some(d) => later.push(d),
                },
            }
        }
    };
    if let Err(e) = r {
        println!("cast: {how:?} doesn't work: {e}");
        if last || e.to_string().contains("connection to it") { bail!("{}: {e}", dev.name); }
        return Ok(After::Way(!e.to_string().contains("answer")));
    }
    // ---- it goes on
    let place = |s: &Status| if live { base + s.pos } else { s.pos };
    let (mut started, begun, mut lost, mut saved) = (false, Instant::now(), 0u32, Instant::now());
    let mut jumped: Option<(f64, Instant)> = None;
    // When it last played. An evening that's over doesn't keep the phone awake all night.
    let mut lively = Instant::now();
    let mut beat = tokio::time::interval(Duration::from_millis(1000));
    loop {
        let d = if let Some(d) = (!later.is_empty()).then(|| later.remove(0)) { Some(d) } else {
            tokio::select! { d = rx.recv() => Some(d.unwrap_or(Do::Stop)), _ = beat.tick() => None }
        };
        let here = { let n = now.lock(); match (n.playing, n.at) { (true, Some(a)) => n.pos + a.elapsed().as_secs_f64(), _ => n.pos } };
        match d {
            Some(Do::Stop) => { if started { save(app, t, item, here).await; } link.stop().await; return Ok(After::Over); }
            Some(Do::Item(w)) => { if started { save(app, t, item, here).await; } return Ok(After::Next(w)); }
            Some(Do::Seek(to)) => {
                let to = to.clamp(0.0, if t.duration > 1.0 { t.duration - 1.0 } else { f64::MAX });
                { let mut n = now.lock(); n.pos = to; n.at = Some(Instant::now()); }
                if live || now.lock().ended {
                    // Starting again from there takes a moment: several taps in a row are one jump.
                    let mut to = to;
                    while let Ok(Some(d)) = tokio::time::timeout(Duration::from_millis(450), rx.recv()).await {
                        match d {
                            Do::Seek(t) => { to = t.max(0.0); now.lock().pos = to; }
                            Do::Stop => { link.stop().await; return Ok(After::Over); }
                            Do::Item(w) => return Ok(After::Next(w)),
                            _ => {}
                        }
                    }
                    return Ok(After::Again(to));
                }
                jumped = Some((to, Instant::now()));
                if link.seek(to).await.is_err() { return Ok(After::Again(to)); }
            }
            Some(Do::Subs(k)) => { t.sub = k; return Ok(After::Again(here)); }
            Some(Do::Sound(n)) => { t.audio_n = n; return Ok(After::Again(here)); }
            Some(Do::Play) => { if now.lock().ended { return Ok(After::Again(0.0)); } if link.play().await.is_ok() { let mut n = now.lock(); n.pos = here; n.at = Some(Instant::now()); n.playing = true; } }
            Some(Do::Pause) => { if link.pause().await.is_ok() { let mut n = now.lock(); n.pos = here; n.playing = false; } save(app, t, item, here).await; }
            Some(Do::Volume(v)) => { let v = v.clamp(0.0, 1.0); now.lock().volume = Some(v); let _ = link.volume(v).await; }
            None => {
                if { let n = now.lock(); n.playing || !n.stage.is_empty() } { lively = Instant::now(); }
                if lively.elapsed() > Duration::from_secs(if now.lock().ended { 600 } else { 3600 }) { save(app, t, item, here).await; link.stop().await; return Ok(After::Over); }
                if now.lock().ended { continue; }
                let s = match link.status().await {
                    Ok(s) => { lost = 0; s }
                    Err(e) => {
                        lost += 1;
                        now.lock().stage = format!("Looking for {}…", dev.name);
                        if lost > 8 { save(app, t, item, here).await; bail!("{}: {e}", dev.name); }
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                        if cast { if let Ok(l) = Link::connect(app, dev).await { *link = l; let _ = if let Link::Chrome(c) = link { c.back().await } else { Ok(()) }; } }
                        continue;
                    }
                };
                match s.play {
                    Play::On | Play::Paused | Play::Loading => {
                        let at = place(&s);
                        started |= s.play == Play::On && (s.pos > 0.0 || begun.elapsed() > Duration::from_secs(6)) || s.play == Play::Paused;
                        let (on, pos) = {
                        let mut n = now.lock();
                        n.playing = s.play == Play::On;
                        n.stage = if s.play == Play::Loading { if started { "Loading…".into() } else { n.stage.clone() } } else { String::new() };
                        // (right after a jump it still tells the old place)
                        if !jumped.is_some_and(|(to, w)| w.elapsed() < Duration::from_secs(4) && (at - to).abs() > 4.0) { jumped = None; if at > 0.0 || started { n.pos = at.max(if started { 0.0 } else { from }); n.at = s.at; } }
                        if let Some(d) = s.dur.filter(|_| !live && t.duration <= 0.0) { n.dur = d; t.duration = d; }
                        if s.volume.is_some() { n.volume = s.volume; }
                            (n.playing, n.pos)
                        };
                        if on && saved.elapsed() > Duration::from_secs(10) { saved = Instant::now(); save(app, t, item, pos).await; }
                        // Files on the phone start within seconds: when one doesn't, the TV doesn't understand it.
                        if !started && !last && t.on_phone && begun.elapsed() > Duration::from_secs(45) { return Ok(After::Way(true)); }
                    }
                    Play::Broken if !started && !last => { println!("cast: {how:?} doesn't work"); return Ok(After::Way(true)); }
                    // (once a minute it may have been the Wi-Fi)
                    Play::Broken if started && t.broke.is_none_or(|b| b.elapsed() > Duration::from_secs(60)) => { t.broke = Some(Instant::now()); return Ok(After::Again(here)); }
                    Play::Broken => { save(app, t, item, here).await; bail!("{} can't play this", dev.name); }
                    // A TV doesn't know how long something is that's made on the way: stopped before the end is someone with its remote.
                    Play::Ended if live && !cast && started && t.duration > 0.0 && here < t.duration - 30.0 => { save(app, t, item, here).await; return Ok(After::Over); }
                    // (and a Chromecast calls it the end when it breaks off)
                    Play::Ended if live && t.duration > 0.0 && here < t.duration - 40.0 => {
                        if begun.elapsed() > Duration::from_secs(20) { return Ok(After::Again(here)); }
                        if !last { return Ok(After::Way(true)); }
                        bail!("{}: the video broke off", dev.name);
                    }
                    Play::Ended if !started && !last => return Ok(After::Way(true)),
                    Play::Ended => {
                        if t.duration > 0.0 { save(app, t, item, t.duration).await; }
                        if let Some(id) = next(t).filter(|_| app.settings().autoplay_next && !ALONE.load(std::sync::atomic::Ordering::Relaxed)) {
                            let lang = |k: &str| t.subs.iter().find(|s| s.key == k).map(|s| s.lang.clone());
                            return Ok(After::Next(Wish { item: id, from: None, subs: lang(&t.sub).into_iter().collect(), sound: t.info["audio"][t.audio_n]["lang"].as_str().unwrap_or("").into(), only_sound: false }));
                        }
                        let mut n = now.lock();
                        (n.ended, n.playing, n.pos) = (true, false, n.dur);
                    }
                    Play::Taken => { save(app, t, item, here).await; return Ok(After::Over); }
                }
            }
        }
    }
}

fn ending(mime: &str) -> &'static str {
    match mime { "video/webm" => "webm", "video/x-matroska" | "audio/x-matroska" => "mkv", "audio/mpeg" => "mp3", "audio/mp4" | "audio/aac" => "m4a", "audio/flac" => "flac", "audio/ogg" | "video/ogg" => "ogg", "audio/wav" => "wav", "video/mp2t" => "ts", "video/x-msvideo" => "avi", _ => "mp4" }
}

async fn save(app: &App, t: &Thing, item: i64, pos: f64) { let dur = t.duration; if t.keep && dur > 0.0 && pos > 1.0 { crate::api::progress_for(app, item, pos.min(dur), dur).await; } }

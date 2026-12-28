//! The puzzles in some of YouTube's links. A link that isn't for a phone or headset has a scrambled signature and a
//! number ("n") that only YouTube's own player script can put right. That script is fetched once per version (every few
//! days), boiled down to the two functions by yt-dlp's solver (`src/ejs`), and kept; after that a video takes well under
//! a second. The JavaScript runs in QuickJS (on the phone) or Deno/Node (elsewhere), in a process of its own.
//! yt-dlp itself isn't started for this.

use crate::again::Again;
use crate::App;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::{collections::HashMap, io::Read, path::PathBuf, process::Stdio, time::{Duration, Instant}};

/// Which edition of the script goes with which kind of client.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Edition { Tv, Tcl }
impl Edition {
    fn path(self) -> &'static str {
        match self { Edition::Tv => "tv-player-ias.vflset/tv-player-ias.js", Edition::Tcl => "player_ias_tcl.vflset/en_US/base.js" }
    }
}

#[derive(Clone, Debug)]
pub struct Player {
    /// "Signature time stamp": tells YouTube which version of the script we have.
    pub sts: u64,
    file: PathBuf,
}

fn base() -> String { std::env::var("LUMEN_YT_API").unwrap_or_else(|_| "https://www.youtube.com".into()) }

/// The JavaScript engine here, if there is one.
fn engine(app: &App) -> Option<(PathBuf, &'static str)> {
    if let Some(q) = &app.tools.qjs { return Some((q.clone(), "qjs")); }
    if let Some(d) = &app.tools.deno { return Some((d.clone(), "deno")); }
    if let Some(n) = std::env::var_os("LUMEN_NODE") { return Some((n.into(), "node")); }
    None
}
pub fn possible(app: &App) -> bool { engine(app).is_some() }

/// The solver: from the yt-dlp in use, else the one built in.
fn solver(app: &App) -> (String, String) {
    let from_zip = || -> Option<(String, String)> {
        let mut z = zip::ZipArchive::new(std::fs::File::open(app.tools.ytdlp()).ok()?).ok()?;
        let mut get = |n: &str| -> Option<String> { let mut s = String::new(); z.by_name(&format!("yt_dlp_ejs/yt/solver/{n}.min.js")).ok()?.read_to_string(&mut s).ok()?; Some(s) };
        Some((get("lib")?, get("core")?))
    };
    from_zip().unwrap_or_else(|| (include_str!("ejs/lib.min.js").into(), include_str!("ejs/core.min.js").into()))
}

/// Runs the solver on `input` and gives its answer.
async fn run(app: &App, input: &Value) -> Result<Value> {
    let (prog, kind) = engine(app).ok_or_else(|| anyhow!("no JavaScript engine"))?;
    let (lib, core) = solver(app);
    let program = format!(
        "{lib}\nfunction require(name) {{ const r = (lib?.lib ?? lib)[name]; if (!r) throw `Missing library: ${{name}}`; return r; }}\n\
         if (typeof structuredClone !== \"function\") {{ function structuredClone(x) {{ return JSON.parse(JSON.stringify(x)); }} }}\n\
         {core}\nconsole.log(JSON.stringify(jsc.default({input})));\n");
    let dir = app.data.join("tmp");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("solve-{:x}.js", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
    crate::write_whole(&file, program)?;
    let mut c = crate::tools::cmd(&prog);
    match kind {
        // (older QuickJS versions don't know "--script")
        "qjs" => { c.arg(&file); }
        "deno" => { c.args(["run", "--ext=js", "--no-prompt", "--no-remote", "--no-npm", "--no-config", "--no-lock", "-"]).stdin(std::fs::File::open(&file)?); }
        _ => { c.arg("-").stdin(std::fs::File::open(&file)?); }
    }
    if kind == "qjs" { c.stdin(Stdio::null()); }
    let out = tokio::time::timeout(Duration::from_secs(90), c.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).output()).await;
    let _ = std::fs::remove_file(&file);
    let out = out.map_err(|_| anyhow!("the player script took too long"))?.context("the JavaScript engine didn't start")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let v: Value = text.lines().rev().find(|l| l.starts_with('{')).and_then(|l| serde_json::from_str(l).ok()).ok_or_else(|| {
        let e = String::from_utf8_lossy(&out.stderr);
        anyhow!("the player script couldn't be read: {}", e.lines().find(|l| !l.trim().is_empty()).unwrap_or("no answer").chars().take(200).collect::<String>())
    })?;
    if v["type"] != "result" { bail!("the player script couldn't be read: {}", v["error"].as_str().unwrap_or("?").chars().take(200).collect::<String>()); }
    Ok(v)
}

/// The version of the script YouTube uses now. Asked again after half a day; older ones go on working for days.
async fn current(app: &App) -> Result<String> {
    let known = app.db.kv("yt_player").and_then(|v| { let (t, id) = v.split_once(' ')?; Some((t.parse::<u64>().ok()?, id.to_string())) });
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Some((t, id)) = &known { if now.saturating_sub(*t) < 12 * 3600 { return Ok(id.clone()); } }
    let ask = async {
        let t = app.http.get(format!("{}/iframe_api", base())).timeout(Duration::from_secs(10)).again().await?.text().await?;
        version_in(&t).ok_or_else(|| anyhow!("YouTube didn't say which player it uses"))
    };
    match ask.await {
        Ok(id) => { app.db.set_kv("yt_player", &format!("{now} {id}")); Ok(id) }
        Err(e) => known.map(|k| k.1).ok_or(e),
    }
}
fn version_in(text: &str) -> Option<String> {
    let t = text.replace("\\/", "/");
    let i = t.find("/s/player/")? + 10;
    let id: String = t[i..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    (id.len() >= 8).then_some(id)
}
fn stamp_in(script: &str) -> Option<u64> {
    ["signatureTimestamp", "sts"].iter().flat_map(|k| script.match_indices(k).map(|(i, _)| &script[i + k.len()..])).find_map(|rest| {
        let rest = rest.trim_start().strip_prefix(':')?.trim_start();
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        (5..=8).contains(&n.len()).then(|| n.parse().ok()).flatten()
    })
}

/// The player script, boiled down; the first time per version that takes a while.
pub async fn player(app: &App, edition: Edition) -> Result<Player> {
    static ONE: tokio::sync::Mutex<Option<(crate::clock::Since, String)>> = tokio::sync::Mutex::const_new(None);
    if !possible(app) { bail!("no JavaScript engine"); }
    let id = current(app).await?;
    let dir = app.data.join("ytplayer");
    let name = |id: &str| format!("{id}-{edition:?}-");
    let have = |id: &str| -> Option<Player> {
        std::fs::read_dir(&dir).ok()?.flatten().find_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            Some(Player { sts: n.strip_prefix(&name(id))?.strip_suffix(".js")?.parse().ok()?, file: e.path() })
        })
    };
    if let Some(p) = have(&id) { return Ok(p); }
    let mut failed = ONE.lock().await;
    if let Some(p) = have(&id) { return Ok(p); }
    if let Some((at, why)) = &*failed { if at.elapsed() < Duration::from_secs(600) { bail!("{why}"); } }
    let made = async {
        let t = Instant::now();
        let script = app.http.get(format!("{}/s/player/{id}/{}", base(), edition.path())).timeout(Duration::from_secs(60)).again().await?.error_for_status().map_err(|e| e.without_url())?.text().await?;
        let sts = stamp_in(&script).ok_or_else(|| anyhow!("YouTube's player script looks different"))?;
        let v = run(app, &json!({ "type": "player", "player": script, "requests": [], "output_preprocessed": true })).await?;
        let small = v["preprocessed_player"].as_str().ok_or_else(|| anyhow!("YouTube's player script looks different"))?;
        std::fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{}{sts}.js", name(&id)));
        let part = dir.join(format!("part-{edition:?}"));
        std::fs::write(&part, small)?;
        std::fs::rename(&part, &file)?;
        // The versions before this one aren't needed any more.
        for e in std::fs::read_dir(&dir)?.flatten() { if !e.file_name().to_string_lossy().starts_with(&id) { let _ = std::fs::remove_file(e.path()); } }
        println!("  YouTube's player script {id} ({edition:?}) is ready ({:.1} s)", t.elapsed().as_secs_f32());
        anyhow::Ok(Player { sts, file })
    }.await;
    *failed = made.as_ref().err().map(|e| (crate::clock::Since::now(), e.to_string()));
    made
}

/// Gets the script ready ahead of time, so the first video doesn't wait for it.
pub fn prepare(app: &App, edition: Edition) {
    if !possible(app) { return; }
    let app = app.clone();
    tokio::spawn(async move { if let Err(e) = player(&app, edition).await { eprintln!("  YouTube's player script: {e}"); } });
}

/// The answers to the n-th question.
fn answers(v: &Value, n: usize) -> Result<HashMap<String, String>> {
    let r = &v["responses"][n];
    if r["type"] != "result" { bail!("a link's puzzle couldn't be solved: {}", r["error"].as_str().unwrap_or("?").lines().next().unwrap_or("").chars().take(160).collect::<String>()); }
    Ok(r["data"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
}

/// Puts the links in a player answer right (`streamingData`'s formats): every format then has a plain "url".
pub async fn unlock(app: &App, p: &Player, answer: &mut Value) -> Result<()> {
    struct Link { url: String, sig: Option<(String, String)>, n: Option<String> }
    let read = |f: &Value| -> Option<Link> {
        let (url, sig) = match (f["url"].as_str(), f["signatureCipher"].as_str().or(f["cipher"].as_str())) {
            (Some(u), _) => (u.to_string(), None),
            (None, Some(c)) => {
                let q: HashMap<String, String> = reqwest::Url::parse(&format!("http://x/?{c}")).ok()?.query_pairs().into_owned().collect();
                (q.get("url")?.clone(), Some((q.get("sp").cloned().unwrap_or_else(|| "signature".into()), q.get("s")?.clone())))
            }
            _ => return None,
        };
        let n = reqwest::Url::parse(&url).ok()?.query_pairs().find(|q| q.0 == "n").map(|q| q.1.into_owned());
        Some(Link { url, sig, n })
    };
    let lists = ["formats", "adaptiveFormats"];
    let mut sigs: Vec<String> = vec![];
    let mut ns: Vec<String> = vec![];
    for l in lists {
        for k in answer["streamingData"][l].as_array().into_iter().flatten().filter_map(read) {
            if let Some((_, s)) = k.sig { if !sigs.contains(&s) { sigs.push(s); } }
            if let Some(n) = k.n { if !ns.contains(&n) { ns.push(n); } }
        }
    }
    if sigs.is_empty() && ns.is_empty() { return Ok(()); }
    let v = run(app, &json!({ "type": "preprocessed", "preprocessed_player": std::fs::read_to_string(&p.file)?, "requests": [
        { "type": "n", "challenges": ns }, { "type": "sig", "challenges": sigs } ] })).await?;
    let n_for = if ns.is_empty() { HashMap::new() } else { answers(&v, 0)? };
    let sig_for = if sigs.is_empty() { HashMap::new() } else { answers(&v, 1)? };
    for l in lists {
        for f in answer["streamingData"][l].as_array_mut().into_iter().flatten() {
            let Some(k) = read(f) else { continue };
            let Ok(mut u) = reqwest::Url::parse(&k.url) else { continue };
            let mut q: Vec<(String, String)> = u.query_pairs().into_owned().collect();
            if let Some((_, n)) = q.iter_mut().find(|q| q.0 == "n") { match n_for.get(n.as_str()) { Some(x) => *n = x.clone(), None => continue } }
            if let Some((name, s)) = &k.sig { match sig_for.get(s) { Some(x) => q.push((name.clone(), x.clone())), None => continue } }
            u.query_pairs_mut().clear().extend_pairs(q);
            f["url"] = json!(u.to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A script built like YouTube's: a class for links whose method scrambles "n", and a function that sets "alr".
    pub const SCRIPT: &str = r#"var _yt_player={};(function(g){'use strict';var x={signatureTimestamp:20812};
function U(u,k,s){this.m={};if(s)this.m[k]=decodeURIComponent(s).split("").reverse().join("")}
U.prototype.set=function(k,v){this.m[k]=v};U.prototype.get=function(k){return this.m[k]};U.prototype.clone=function(){return this};
U.prototype.T=function(){if(this.m.n)this.m.n="ok"+this.m.n.split("").reverse().join("")};
g.Q=function(a,b,c){a=new U(a,b,c);a.set("alr","yes");return a};
})(_yt_player);"#;

    #[test]
    fn reads_version_and_stamp() {
        assert_eq!(version_in(r#"var s = 'https:\/\/www.youtube.com\/s\/player\/0004de42\/www-widgetapi.vflset\/www-widgetapi.js';"#).as_deref(), Some("0004de42"));
        assert_eq!(version_in("nothing"), None);
        assert_eq!(stamp_in(SCRIPT), Some(20812));
        assert_eq!(stamp_in("a.sts:x,b={sts:20555001}"), Some(20555001));
    }

    /// Needs a JavaScript engine: LUMEN_NODE=node (or LUMEN_QJS_TEST=qjs).
    #[tokio::test]
    async fn solves_links() {
        if std::env::var_os("LUMEN_NODE").is_none() { eprintln!("skipped: set LUMEN_NODE to test this"); return; }
        let app = crate::test_app();
        let v = run(&app, &json!({ "type": "player", "player": SCRIPT, "requests": [], "output_preprocessed": true })).await.unwrap();
        let file = app.data.join("p.js");
        std::fs::write(&file, v["preprocessed_player"].as_str().unwrap()).unwrap();
        let mut a = json!({ "streamingData": { "formats": [], "adaptiveFormats": [
            { "itag": 1, "signatureCipher": "s=abc%3D%3D&sp=sig&url=https%3A%2F%2Fx.googlevideo.com%2Fvideoplayback%3Fclen%3D5%26n%3Dqwerty" },
            { "itag": 2, "url": "https://x.googlevideo.com/videoplayback?n=qwerty&clen=7" },
            { "itag": 3, "url": "https://x.googlevideo.com/videoplayback?clen=9" } ] } });
        unlock(&app, &Player { sts: 1, file }, &mut a).await.unwrap();
        let u = |n: usize| a["streamingData"]["adaptiveFormats"][n]["url"].as_str().unwrap().to_string();
        assert_eq!(u(0), "https://x.googlevideo.com/videoplayback?clen=5&n=okytrewq&sig=%3D%3Dcba");
        assert_eq!(u(1), "https://x.googlevideo.com/videoplayback?n=okytrewq&clen=7");
        assert_eq!(u(2), "https://x.googlevideo.com/videoplayback?clen=9");
    }
}

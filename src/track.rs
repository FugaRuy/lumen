//! Tracking: keep AniList, MyAnimeList and Trakt up to date with what you watch and read.
//!
//! You make your own (free) app key on each site and paste it in Settings → Advanced → Tracking.
//! Manga and anime are *linked* to an entry on AniList / MyAnimeList (like Mihon); after that,
//! reading a chapter or watching an episode moves your progress forward there. Trakt needs no
//! linking: movies and episodes with an IMDb id are added to your Trakt history.
//! Everything waits in a queue while you're offline and is sent when you're back online.
use crate::{db::now, App};
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::{sync::OnceLock, time::Duration};

pub const SERVICES: &[(&str, &str)] = &[("anilist", "AniList"), ("mal", "MyAnimeList"), ("trakt", "Trakt")];
/// The services' addresses. LUMEN_TRACK_MOCK points them all at a test server instead.
fn base(which: &str) -> String {
    if let Ok(m) = std::env::var("LUMEN_TRACK_MOCK") { return format!("{}/{which}", m.trim_end_matches('/')); }
    match which {
        "anilist" => "https://graphql.anilist.co", "anilist-web" => "https://anilist.co",
        "mal" => "https://api.myanimelist.net/v2", "mal-web" => "https://myanimelist.net",
        _ => "https://api.trakt.tv",
    }.to_string()
}

pub fn init(app: &App) {
    let c = app.db.conn();
    let _ = c.execute_batch(
        "CREATE TABLE IF NOT EXISTS track_links(
            id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, season INTEGER NOT NULL DEFAULT -1,
            service TEXT NOT NULL, kind TEXT NOT NULL, remote_id INTEGER NOT NULL,
            title TEXT NOT NULL DEFAULT '', cover TEXT NOT NULL DEFAULT '', url TEXT NOT NULL DEFAULT '',
            total INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT '', progress REAL NOT NULL DEFAULT 0,
            score REAL NOT NULL DEFAULT 0, dirty INTEGER NOT NULL DEFAULT 0, synced_at INTEGER NOT NULL DEFAULT 0,
            error TEXT NOT NULL DEFAULT '', UNIQUE(source_id, service, season));
         CREATE TABLE IF NOT EXISTS trakt_queue(item_id INTEGER PRIMARY KEY, watched_at INTEGER NOT NULL);",
    );
}

// ---------------- accounts & keys ----------------

fn acct(app: &App, svc: &str) -> Value {
    app.db.kv(&format!("track:{svc}")).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({}))
}
fn save_acct(app: &App, svc: &str, v: &Value) { app.db.set_kv(&format!("track:{svc}"), &v.to_string()); }
fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
pub fn connected(app: &App, svc: &str) -> bool { !s(&acct(app, svc), "token").is_empty() }

/// (On a phone: a link that opens Lumen. The browser stays in front meanwhile, and Android puts Lumen to sleep after a few
/// seconds, so an address of Lumen itself often didn't answer any more.)
pub fn redirect(app: &App, svc: &str) -> String { if cfg!(target_os = "android") { format!("lumen://track/{svc}") } else { format!("http://localhost:{}/api/track/{svc}/callback", app.port) } }
/// What came back that way: "lumen://track/anilist#access_token=…" or "lumen://track/mal?code=…&state=…". Gives the name of the
/// service and of your account.
pub async fn returned(app: &App, link: &str) -> Result<(String, String)> {
    let rest = link.strip_prefix("lumen://track/").ok_or_else(|| anyhow!("not a sign-in"))?;
    let (svc, said) = rest.split_once(['#', '?']).unwrap_or((rest, ""));
    let svc = svc.trim_matches('/');
    let get = |k: &str| said.split(['&', '#', '?']).find_map(|p| p.split_once('=').filter(|x| x.0 == k)).map(|x| crate::reader::percent_decode(x.1)).unwrap_or_default();
    if !get("error").is_empty() { bail!("{} didn't let Lumen in: {}", name(svc), match get("error").as_str() { "access_denied" => "you said no there".into(), e => e.to_string() }); }
    // Any web page can open such an address: only when you went to sign in there yourself, a moment ago.
    let asked = app.db.kv("track:asked").unwrap_or_default();
    if !asked.split_once(':').is_some_and(|(s, t)| s == svc && (0..1800).contains(&(now() - t.parse::<i64>().unwrap_or(0)))) { bail!("Lumen didn't ask for that. Sign in from Settings → Accounts"); }
    app.db.set_kv("track:asked", "");
    let user = match svc { "anilist" => anilist_token(app, &get("access_token")).await?, "mal" => mal_callback(app, &get("code"), &get("state")).await?, _ => bail!("not a sign-in") };
    Ok((name(svc).into(), user))
}

/// What Settings shows (never the keys or tokens themselves).
pub fn services(app: &App) -> Value {
    Value::Array(SERVICES.iter().map(|(id, name)| {
        let a = acct(app, id);
        json!({ "id": id, "name": name, "has_keys": !s(&a, "client_id").is_empty(), "has_secret": !s(&a, "client_secret").is_empty(),
                "connected": !s(&a, "token").is_empty(), "user": s(&a, "user"), "redirect": if *id == "trakt" { "urn:ietf:wg:oauth:2.0:oob".to_string() } else { redirect(app, id) },
                "error": s(&a, "error") })
    }).collect())
}

/// The app key (client ID) saved for a service ("" if none). Secrets and tokens are never given out.
pub fn client_id(app: &App, svc: &str) -> String { s(&acct(app, svc), "client_id") }

pub fn set_keys(app: &App, svc: &str, id: &str, secret: &str) -> Result<()> {
    if !SERVICES.iter().any(|x| x.0 == svc) { bail!("Unknown service"); }
    let mut a = acct(app, svc);
    if s(&a, "client_id") != id.trim() { a = json!({}); } // new app = sign in again
    a["client_id"] = json!(id.trim());
    if !secret.trim().is_empty() { a["client_secret"] = json!(secret.trim()); }
    save_acct(app, svc, &a);
    Ok(())
}

pub fn disconnect(app: &App, svc: &str) {
    let mut a = acct(app, svc);
    for k in ["token", "refresh", "expires", "user", "error"] { a.as_object_mut().map(|o| o.remove(k)); }
    save_acct(app, svc, &a);
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    let _ = getrandom::fill(&mut b);
    crate::auth::hex(&b)
}

/// Start signing in. AniList / MAL: a page to open in the browser. Trakt: a code to type at trakt.tv/activate.
pub async fn connect(app: &App, svc: &str) -> Result<Value> {
    let a = acct(app, svc);
    let id = s(&a, "client_id");
    if id.is_empty() { bail!("Paste your app's Client ID first"); }
    app.db.set_kv("track:asked", &format!("{svc}:{}", now()));
    match svc {
        "anilist" => Ok(json!({ "url": format!("{}/api/v2/oauth/authorize?client_id={}&response_type=token", base("anilist-web"), enc(&id)) })),
        "mal" => {
            let state = random_hex(12);
            let verifier = random_hex(48); // 96 characters, plain PKCE (what MAL supports)
            // (kept in the library: Android may close Lumen while the browser is open)
            app.db.set_kv("track:pending", &format!("{state}:{verifier}:{}", now()));
            Ok(json!({ "url": format!("{}/v1/oauth2/authorize?response_type=code&client_id={}&state={state}&code_challenge={verifier}&code_challenge_method=plain&redirect_uri={}", base("mal-web"), enc(&id), enc(&redirect(app, "mal"))) }))
        }
        "trakt" => {
            if s(&a, "client_secret").is_empty() { bail!("Trakt also needs the Client Secret"); }
            let r: Value = app.http.post(format!("{}/oauth/device/code", base("trakt"))).json(&json!({ "client_id": id })).send().await
                .context("Couldn't reach Trakt")?.error_for_status().context("Trakt didn't accept that Client ID")?.json().await?;
            let app2 = app.clone();
            let dc = s(&r, "device_code");
            let every = r["interval"].as_u64().unwrap_or(5).max(1);
            let until = now() + r["expires_in"].as_i64().unwrap_or(600);
            tokio::spawn(async move { trakt_poll(app2, dc, every, until).await; });
            Ok(json!({ "code": r["user_code"], "url": r["verification_url"] }))
        }
        _ => bail!("Unknown service"),
    }
}

async fn trakt_poll(app: App, device_code: String, mut every: u64, until: i64) {
    let a = acct(&app, "trakt");
    while now() < until {
        tokio::time::sleep(Duration::from_secs(every)).await;
        let r = app.http.post(format!("{}/oauth/device/token", base("trakt")))
            .json(&json!({ "code": device_code, "client_id": s(&a, "client_id"), "client_secret": s(&a, "client_secret") })).send().await;
        let Ok(r) = r else { continue };
        match r.status().as_u16() {
            200 => {
                let t: Value = r.json().await.unwrap_or_default();
                let mut a = acct(&app, "trakt");
                a["token"] = t["access_token"].clone();
                a["refresh"] = t["refresh_token"].clone();
                a["expires"] = json!(t["created_at"].as_i64().unwrap_or(now()) + t["expires_in"].as_i64().unwrap_or(86400));
                a.as_object_mut().map(|o| o.remove("error"));
                save_acct(&app, "trakt", &a);
                if let Ok(u) = trakt_get(&app, "/users/settings").await { a["user"] = u["user"]["username"].clone(); save_acct(&app, "trakt", &a); }
                let _ = trakt_pull(&app).await;
                return;
            }
            400 => {} // still waiting for you
            429 => every += 1,
            _ => { let mut a = acct(&app, "trakt"); a["error"] = json!("Trakt sign-in was refused or expired. Try Connect again"); save_acct(&app, "trakt", &a); return; }
        }
    }
}

/// AniList hands the token to the page in the address (#access_token=…); the page posts it here.
pub async fn anilist_token(app: &App, token: &str) -> Result<String> {
    if token.trim().is_empty() { bail!("No token"); }
    let mut a = acct(app, "anilist");
    a["token"] = json!(token.trim());
    a["expires"] = json!(now() + 360 * 86400);
    save_acct(app, "anilist", &a);
    let v = match anilist(app, "query{Viewer{id name}}", json!({})).await {
        Ok(v) => v,
        Err(e) => { disconnect_with(app, "anilist", "AniList didn't accept the sign-in. Press Connect again"); return Err(e); }
    };
    a["user"] = v["Viewer"]["name"].clone();
    a.as_object_mut().map(|o| o.remove("error"));
    save_acct(app, "anilist", &a);
    Ok(s(&a, "user"))
}

pub async fn mal_callback(app: &App, code: &str, state: &str) -> Result<String> {
    let kept = app.db.kv("track:pending").unwrap_or_default();
    let verifier = match kept.split(':').collect::<Vec<_>>()[..] {
        [st, v, at] if st == state && now() - at.parse::<i64>().unwrap_or(0) < 1800 => v.to_string(),
        _ => bail!("This sign-in link is old. Press Connect again in Lumen"),
    };
    app.db.set_kv("track:pending", "");
    let a = acct(app, "mal");
    let mut form = vec![("client_id", s(&a, "client_id")), ("grant_type", "authorization_code".into()), ("code", code.to_string()),
                        ("redirect_uri", redirect(app, "mal")), ("code_verifier", verifier)];
    if !s(&a, "client_secret").is_empty() { form.push(("client_secret", s(&a, "client_secret"))); }
    let r = app.http.post(format!("{}/v1/oauth2/token", base("mal-web"))).form(&form).send().await.context("Couldn't reach MyAnimeList")?;
    let st = r.status();
    let t: Value = r.json().await.unwrap_or_default();
    if !st.is_success() { bail!("MyAnimeList refused the sign-in: {}", t["message"].as_str().or(t["error"].as_str()).unwrap_or("unknown error")); }
    let mut a = a;
    a["token"] = t["access_token"].clone();
    a["refresh"] = t["refresh_token"].clone();
    a["expires"] = json!(now() + t["expires_in"].as_i64().unwrap_or(2_592_000));
    save_acct(app, "mal", &a);
    let u = mal_req(app, reqwest::Method::GET, "/users/@me", None).await?;
    a["user"] = u["name"].clone();
    a.as_object_mut().map(|o| o.remove("error"));
    save_acct(app, "mal", &a);
    Ok(s(&a, "user"))
}

fn enc(x: &str) -> String { crate::jobs::urlenc(x) }

// ---------------- talking to the services ----------------

async fn anilist(app: &App, query: &str, vars: Value) -> Result<Value> {
    let tok = s(&acct(app, "anilist"), "token");
    let mut rq = app.http.post(base("anilist")).json(&json!({ "query": query, "variables": vars })).header("Accept", "application/json");
    if !tok.is_empty() { rq = rq.bearer_auth(tok); }
    let r = rq.send().await.context("Couldn't reach AniList")?;
    let code = r.status();
    let v: Value = r.json().await.unwrap_or_default();
    if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
        if code.as_u16() == 401 || e["status"].as_i64() == Some(401) { disconnect_with(app, "anilist", "AniList signed you out. Press Connect again"); }
        bail!("AniList: {}", e["message"].as_str().unwrap_or("error"));
    }
    if !code.is_success() { bail!("AniList doesn't work right now ({code}). Try again later"); }
    Ok(v["data"].clone())
}

fn disconnect_with(app: &App, svc: &str, msg: &str) {
    disconnect(app, svc);
    let mut a = acct(app, svc);
    a["error"] = json!(msg);
    save_acct(app, svc, &a);
}

/// Is it time for a new token? Trakt's last a day, MyAnimeList's a month (and when that's over you'd have to sign in again,
/// so a new one is asked for long before).
fn wants_new(a: &Value, svc: &str) -> bool {
    let left = a["expires"].as_i64().unwrap_or(i64::MAX).saturating_sub(now());
    !s(a, "refresh").is_empty() && left < if svc == "mal" { 15 * 86400 } else { 3600 }
}
async fn refresh_if_needed(app: &App, svc: &str) -> Result<()> {
    if s(&acct(app, svc), "token").is_empty() { bail!("{} isn't connected", name(svc)); }
    if !wants_new(&acct(app, svc), svc) { return Ok(()); }
    // One at a time: a token can only be exchanged once, and the second to try would sign you out.
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let a = acct(app, svc);
    if s(&a, "token").is_empty() { bail!("{} isn't connected", name(svc)); }
    if !wants_new(&a, svc) { return Ok(()); }
    let still_good = a["expires"].as_i64().unwrap_or(0) > now() + 60;
    match new_token(app, svc, a).await { Err(e) if still_good && !e.to_string().contains("signed you out") => { eprintln!("tracking: no new token yet: {}", crate::words::once(&e.to_string())); Ok(()) } r => r }
}
async fn new_token(app: &App, svc: &str, a: Value) -> Result<()> {
    let r = match svc {
        "mal" => {
            let mut form = vec![("client_id", s(&a, "client_id")), ("grant_type", "refresh_token".into()), ("refresh_token", s(&a, "refresh"))];
            if !s(&a, "client_secret").is_empty() { form.push(("client_secret", s(&a, "client_secret"))); }
            app.http.post(format!("{}/v1/oauth2/token", base("mal-web"))).form(&form).send().await?
        }
        "trakt" => app.http.post(format!("{}/oauth/token", base("trakt"))).json(&json!({ "refresh_token": s(&a, "refresh"), "client_id": s(&a, "client_id"),
            "client_secret": s(&a, "client_secret"), "redirect_uri": "urn:ietf:wg:oauth:2.0:oob", "grant_type": "refresh_token" })).send().await?,
        _ => return Ok(()),
    };
    if r.status().as_u16() == 400 || r.status().as_u16() == 401 {
        disconnect_with(app, svc, &format!("{} signed you out. Press Connect again", name(svc)));
        bail!("{} signed you out", name(svc));
    }
    let t: Value = r.error_for_status()?.json().await?;
    let mut a = a;
    a["token"] = t["access_token"].clone();
    if t["refresh_token"].is_string() { a["refresh"] = t["refresh_token"].clone(); }
    a["expires"] = json!(now() + t["expires_in"].as_i64().unwrap_or(86400));
    save_acct(app, svc, &a);
    Ok(())
}

fn name(svc: &str) -> &'static str { SERVICES.iter().find(|x| x.0 == svc).map(|x| x.1).unwrap_or("Tracker") }

async fn mal_req(app: &App, method: reqwest::Method, path: &str, form: Option<Vec<(&str, String)>>) -> Result<Value> {
    refresh_if_needed(app, "mal").await?;
    let a = acct(app, "mal");
    let mut rq = app.http.request(method, format!("{}{path}", base("mal"))).bearer_auth(s(&a, "token"));
    if let Some(f) = form { rq = rq.form(&f); }
    let r = rq.send().await.context("Couldn't reach MyAnimeList")?;
    let st = r.status();
    if st.as_u16() == 401 { disconnect_with(app, "mal", "MyAnimeList signed you out. Press Connect again"); bail!("MyAnimeList signed you out"); }
    if st.as_u16() == 404 { return Ok(Value::Null); }
    let v: Value = r.json().await.unwrap_or_default();
    if !st.is_success() { bail!("MyAnimeList: {}", v["message"].as_str().or(v["error"].as_str()).unwrap_or("error")); }
    Ok(v)
}

async fn trakt_req(app: &App, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value> {
    refresh_if_needed(app, "trakt").await?;
    let a = acct(app, "trakt");
    let mut rq = app.http.request(method, format!("{}{path}", base("trakt"))).bearer_auth(s(&a, "token"))
        .header("trakt-api-version", "2").header("trakt-api-key", s(&a, "client_id"));
    if let Some(b) = body { rq = rq.json(&b); }
    let r = rq.send().await.context("Couldn't reach Trakt")?;
    let st = r.status();
    if st.as_u16() == 401 { disconnect_with(app, "trakt", "Trakt signed you out. Press Connect again"); bail!("Trakt signed you out"); }
    if !st.is_success() { bail!("Trakt doesn't work right now ({st}). Try again later"); }
    Ok(r.json().await.unwrap_or_default())
}
async fn trakt_get(app: &App, path: &str) -> Result<Value> { trakt_req(app, reqwest::Method::GET, path, None).await }

/// Statuses, the same words for every service: current, completed, paused, dropped, planning, repeating.
fn to_anilist(st: &str) -> &'static str {
    match st { "completed" => "COMPLETED", "paused" => "PAUSED", "dropped" => "DROPPED", "planning" => "PLANNING", "repeating" => "REPEATING", _ => "CURRENT" }
}
fn from_anilist(st: &str) -> &'static str {
    match st { "COMPLETED" => "completed", "PAUSED" => "paused", "DROPPED" => "dropped", "PLANNING" => "planning", "REPEATING" => "repeating", "CURRENT" => "current", _ => "" }
}
fn to_mal(st: &str, manga: bool) -> &'static str {
    match (st, manga) {
        ("completed", _) => "completed", ("paused", _) => "on_hold", ("dropped", _) => "dropped",
        ("planning", true) => "plan_to_read", ("planning", false) => "plan_to_watch",
        (_, true) => "reading", (_, false) => "watching",
    }
}
fn from_mal(st: &str) -> &'static str {
    match st { "completed" => "completed", "on_hold" => "paused", "dropped" => "dropped", "plan_to_read" | "plan_to_watch" => "planning", "reading" | "watching" => "current", _ => "" }
}

/// Search a service. kind: "manga" or "anime".
pub async fn search(app: &App, svc: &str, kind: &str, q: &str) -> Result<Value> {
    let q = q.trim();
    if q.is_empty() { return Ok(json!([])); }
    let manga = kind == "manga";
    match svc {
        "anilist" => {
            let v = anilist(app, "query($q:String,$t:MediaType){Page(perPage:15){media(search:$q,type:$t,sort:SEARCH_MATCH){id synonyms title{romaji english native} format episodes chapters status coverImage{medium} startDate{year} siteUrl}}}",
                json!({ "q": q, "t": if manga { "MANGA" } else { "ANIME" } })).await?;
            Ok(Value::Array(v["Page"]["media"].as_array().cloned().unwrap_or_default().iter().map(|m| json!({
                "id": m["id"], "title": m["title"]["english"].as_str().filter(|x| !x.is_empty()).or(m["title"]["romaji"].as_str()).unwrap_or(""),
                "alt": m["title"]["romaji"], "names": [m["title"]["native"], m["synonyms"]], "format": m["format"], "total": if manga { m["chapters"].clone() } else { m["episodes"].clone() },
                "cover": m["coverImage"]["medium"], "year": m["startDate"]["year"], "url": m["siteUrl"], "state": m["status"] })).collect()))
        }
        "mal" => {
            let q: String = q.chars().take(60).collect();
            let q = if q.chars().count() < 3 { format!("{q}   ") } else { q };
            let v = mal_req(app, reqwest::Method::GET, &format!("/{kind}?q={}&limit=15&fields=num_episodes,num_chapters,media_type,start_date,status,alternative_titles", enc(&q)), None).await?;
            Ok(Value::Array(v["data"].as_array().cloned().unwrap_or_default().iter().map(|d| {
                let n = &d["node"];
                json!({ "id": n["id"], "title": n["alternative_titles"]["en"].as_str().filter(|x| !x.is_empty()).or(n["title"].as_str()).unwrap_or(""), "alt": n["title"], "names": [n["alternative_titles"]["ja"], n["alternative_titles"]["synonyms"]],
                    "format": n["media_type"], "total": if manga { n["num_chapters"].clone() } else { n["num_episodes"].clone() }, "cover": n["main_picture"]["medium"],
                    "year": n["start_date"].as_str().and_then(|x| x.get(..4)).and_then(|x| x.parse::<i64>().ok()),
                    "url": format!("https://myanimelist.net/{kind}/{}", n["id"]), "state": n["status"] })
            }).collect()))
        }
        _ => bail!("{} doesn't have a search here", name(svc)),
    }
}

#[derive(Default, Debug, Clone)]
pub struct Entry { pub status: String, pub progress: f64, pub score: f64, pub total: i64 }

async fn get_entry(app: &App, svc: &str, kind: &str, id: i64) -> Result<Entry> {
    match svc {
        "anilist" => {
            let v = anilist(app, "query($id:Int){Media(id:$id){episodes chapters mediaListEntry{status progress score(format:POINT_10_DECIMAL)}}}", json!({ "id": id })).await?;
            let m = &v["Media"];
            let e = &m["mediaListEntry"];
            Ok(Entry { status: from_anilist(e["status"].as_str().unwrap_or("")).into(), progress: e["progress"].as_f64().unwrap_or(0.0), score: e["score"].as_f64().unwrap_or(0.0),
                       total: if kind == "manga" { m["chapters"].as_i64() } else { m["episodes"].as_i64() }.unwrap_or(0) })
        }
        "mal" => {
            let v = mal_req(app, reqwest::Method::GET, &format!("/{kind}/{id}?fields=my_list_status,num_episodes,num_chapters"), None).await?;
            let l = &v["my_list_status"];
            Ok(Entry { status: from_mal(l["status"].as_str().unwrap_or("")).into(),
                progress: if kind == "manga" { l["num_chapters_read"].as_f64() } else { l["num_episodes_watched"].as_f64() }.unwrap_or(0.0),
                score: l["score"].as_f64().unwrap_or(0.0),
                total: if kind == "manga" { v["num_chapters"].as_i64() } else { v["num_episodes"].as_i64() }.unwrap_or(0) })
        }
        _ => bail!("not linkable"),
    }
}

async fn save_entry(app: &App, svc: &str, kind: &str, id: i64, e: &Entry) -> Result<()> {
    match svc {
        "anilist" => {
            anilist(app, "mutation($id:Int,$s:MediaListStatus,$p:Int,$sc:Int){SaveMediaListEntry(mediaId:$id,status:$s,progress:$p,scoreRaw:$sc){id}}",
                json!({ "id": id, "s": to_anilist(&e.status), "p": e.progress.floor() as i64, "sc": (e.score * 10.0).round() as i64 })).await?;
        }
        "mal" => {
            let manga = kind == "manga";
            let mut f = vec![("status", to_mal(&e.status, manga).to_string()), ("score", (e.score.round() as i64).clamp(0, 10).to_string()),
                             (if manga { "num_chapters_read" } else { "num_watched_episodes" }, (e.progress.floor() as i64).to_string())];
            if e.status == "repeating" { f.push((if manga { "is_rereading" } else { "is_rewatching" }, "true".into())); }
            mal_req(app, reqwest::Method::PATCH, &format!("/{kind}/{id}/my_list_status"), Some(f)).await?;
        }
        _ => bail!("not linkable"),
    }
    Ok(())
}

// ---------------- links ----------------

#[derive(Debug, Clone)]
pub struct Link { pub id: i64, pub source_id: i64, pub season: i64, pub service: String, pub kind: String, pub remote_id: i64, pub total: i64, pub status: String, pub progress: f64, pub score: f64 }

fn link_row(r: &rusqlite::Row) -> rusqlite::Result<Link> {
    Ok(Link { id: r.get(0)?, source_id: r.get(1)?, season: r.get(2)?, service: r.get(3)?, kind: r.get(4)?, remote_id: r.get(5)?, total: r.get(6)?, status: r.get(7)?, progress: r.get(8)?, score: r.get(9)? })
}
const LINK_COLS: &str = "id, source_id, season, service, kind, remote_id, total, status, progress, score";

fn link(app: &App, id: i64) -> Option<Link> {
    app.db.conn().query_row(&format!("SELECT {LINK_COLS} FROM track_links WHERE id=?1"), params![id], link_row).optional().ok().flatten()
}

pub fn links_json(app: &App, source_id: i64) -> Value {
    let c = app.db.conn();
    let Ok(mut st) = c.prepare("SELECT id, season, service, kind, remote_id, title, cover, url, total, status, progress, score, dirty, synced_at, error FROM track_links WHERE source_id=?1 ORDER BY service, season") else { return json!([]) };
    let v: Vec<Value> = st.query_map(params![source_id], |r| Ok(json!({
        "id": r.get::<_, i64>(0)?, "season": r.get::<_, i64>(1)?, "service": r.get::<_, String>(2)?, "kind": r.get::<_, String>(3)?, "remote_id": r.get::<_, i64>(4)?,
        "title": r.get::<_, String>(5)?, "cover": r.get::<_, String>(6)?, "url": r.get::<_, String>(7)?, "total": r.get::<_, i64>(8)?, "status": r.get::<_, String>(9)?,
        "progress": r.get::<_, f64>(10)?, "score": r.get::<_, f64>(11)?, "waiting": r.get::<_, i64>(12)? > 0, "synced_at": r.get::<_, i64>(13)?, "error": r.get::<_, String>(14)?,
    }))).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default();
    Value::Array(v)
}

/// What a source is, for tracking: "manga", "anime" (shows, incl. anime) or "movie".
pub fn source_kind(app: &App, source_id: i64) -> &'static str {
    let Some(s) = app.db.source(source_id) else { return "anime" };
    if app.db.source_section(source_id) == "manga" { "manga" } else if s.url.starts_with("movie:") || s.kind == "movie" { "movie" } else { "anime" }
}

fn insert_link(app: &App, source_id: i64, season: i64, svc: &str, remote: &Value) -> Result<i64> {
    if !connected(app, svc) { bail!("Connect {} first (Settings → Accounts)", name(svc)); }
    let kind = if source_kind(app, source_id) == "manga" { "manga" } else { "anime" };
    let rid = remote["id"].as_i64().ok_or_else(|| anyhow!("Pick an entry"))?;
    {
        let c = app.db.conn();
        c.execute("INSERT INTO track_links(source_id, season, service, kind, remote_id, title, cover, url, total) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
                   ON CONFLICT(source_id, service, season) DO UPDATE SET remote_id=excluded.remote_id, title=excluded.title, cover=excluded.cover, url=excluded.url, total=excluded.total, status='', progress=0, score=0, error=''",
            params![source_id, season, svc, kind, rid, remote["title"].as_str().unwrap_or(""), remote["cover"].as_str().unwrap_or(""), remote["url"].as_str().unwrap_or(""), remote["total"].as_i64().unwrap_or(0)])?;
    }
    let lid: i64 = app.db.conn().query_row("SELECT id FROM track_links WHERE source_id=?1 AND service=?2 AND season=?3", params![source_id, svc, season], |r| r.get(0))?;
    Ok(lid)
}
/// Link a manga / show (or one season of a show) to an entry. Pulls your progress from there too.
pub async fn add_link(app: &App, source_id: i64, season: i64, svc: &str, remote: &Value) -> Result<Value> {
    let lid = insert_link(app, source_id, season, svc, remote)?;
    let _ = app.db.conn().execute("DELETE FROM settings WHERE key=?1", params![format!("kv:nolink:{source_id}:{svc}")]);
    let pulled = refresh_link(app, lid, true).await?;
    Ok(json!({ "id": lid, "marked": pulled }))
}

pub fn remove_link(app: &App, id: i64) {
    // (and Lumen doesn't put it back by itself)
    if let Some(l) = link(app, id) { app.db.set_kv(&format!("nolink:{}:{}", l.source_id, l.service), "1"); }
    let _ = app.db.conn().execute("DELETE FROM track_links WHERE id=?1", params![id]);
}

/// Letters and digits only: "Re:Zero − Chapter 1!" and "re zero chapter 1" are the same.
fn plain(t: &str) -> String { t.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect() }
/// Of what a search found: the one that has exactly this name, in any language it's known by. A novel only for a novel.
pub fn same_name<'a>(title: &str, found: &'a [Value]) -> Option<&'a Value> {
    let want = plain(title);
    if want.is_empty() { return None; }
    let is = |v: &Value| -> bool { match v { Value::String(s) => plain(s) == want, Value::Array(a) => a.iter().any(|x| matches!(x, Value::String(s) if plain(s) == want) || matches!(x, Value::Array(b) if b.iter().any(|y| y.as_str().is_some_and(|s| plain(s) == want)))), _ => false } };
    let fits: Vec<&Value> = found.iter().filter(|m| is(&m["title"]) || is(&m["alt"]) || is(&m["names"])).collect();
    let novel = |m: &Value| m["format"].as_str().unwrap_or("").to_lowercase().contains("novel");
    fits.iter().find(|m| !novel(m)).or(fits.first()).copied()
}
/// A manga you read, or an anime you watch, is found by itself on AniList and MyAnimeList when it has the very same name there.
/// Everything else you point out yourself.
pub async fn find_itself(app: &App, source_id: i64) {
    let Some(src) = app.db.source(source_id) else { return };
    let kind = source_kind(app, source_id);
    let japanese = ["kitsu:", "mal:", "anilist:"].iter().any(|p| src.url.contains(p));
    if kind == "movie" || kind == "anime" && !japanese { return; }
    for svc in ["anilist", "mal"] {
        if !connected(app, svc) || app.db.kv(&format!("nolink:{source_id}:{svc}")).is_some() { continue; }
        if links_json(app, source_id).as_array().is_some_and(|l| l.iter().any(|x| x["service"] == svc)) { continue; }
        // (one try a week)
        let key = format!("linktry:{source_id}:{svc}");
        if app.db.kv(&key).and_then(|t| t.parse::<i64>().ok()).is_some_and(|t| crate::clock::ago(t) < 7 * 86400) { continue; }
        let Ok(found) = search(app, svc, kind, &src.title).await else { continue };
        app.db.set_kv(&key, &now().to_string());
        let list = found.as_array().cloned().unwrap_or_default();
        if let Some(m) = same_name(&src.title, &list) {
            if let Err(e) = add_link_quietly(app, source_id, svc, m).await { eprintln!("tracking: {}", crate::words::once(&e.to_string())); }
        }
    }
}
/// (what you read elsewhere isn't marked here by it: only when you link it yourself)
async fn add_link_quietly(app: &App, source_id: i64, svc: &str, remote: &Value) -> Result<()> {
    let id = insert_link(app, source_id, -1, svc, remote)?;
    refresh_link(app, id, false).await.map(|_| ())
}

/// Items of a source in order with their numbers: (id, season, number, watched).
fn numbered_items(app: &App, l: &Link) -> Vec<(i64, i64, f64, bool)> {
    let c = app.db.conn();
    let manga = l.kind == "manga";
    let sql = if manga { "SELECT id, 0, chap_num, watched, idx FROM items WHERE source_id=?1 ORDER BY idx, id" }
              else { "SELECT id, COALESCE(season, 1), episode, watched, idx FROM items WHERE source_id=?1 ORDER BY COALESCE(season, 1), COALESCE(episode, idx), idx, id" };
    let Ok(mut st) = c.prepare(sql) else { return vec![] };
    let rows: Vec<(i64, i64, Option<f64>, bool)> = st.query_map(params![l.source_id], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<f64>>(2)?, r.get::<_, i64>(3)? == 1)))
        .map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default();
    let mut rows: Vec<(i64, i64, Option<f64>, bool)> = rows.into_iter().filter(|r| if manga || l.season < 0 { manga || r.1 != 0 } else { r.1 == l.season }).collect();
    let seasons: std::collections::BTreeSet<i64> = rows.iter().map(|r| r.1).collect();
    // A link for the whole show with several seasons counts episodes straight through (1, 2, … 24).
    let absolute = !manga && l.season < 0 && seasons.len() > 1;
    let mut out = vec![];
    for (n, r) in rows.drain(..).enumerate() {
        let num = if absolute { (n + 1) as f64 } else { r.2.filter(|x| *x > 0.0).unwrap_or((n + 1) as f64) };
        out.push((r.0, r.1, num, r.3));
    }
    out
}

pub fn local_progress(app: &App, l: &Link) -> f64 {
    numbered_items(app, l).iter().filter(|x| x.3).map(|x| x.2).fold(0.0, f64::max)
}

/// Fetch the entry's state; with `pull`, chapters/episodes you finished elsewhere are marked here too.
/// Then push local progress if it's further along. Returns how many were marked read/watched.
pub async fn refresh_link(app: &App, id: i64, pull: bool) -> Result<usize> {
    let l = link(app, id).ok_or_else(|| anyhow!("Not linked"))?;
    let res = sync_one(app, &l, pull).await;
    if let Err(e) = &res {
        let _ = app.db.conn().execute("UPDATE track_links SET error=?2 WHERE id=?1", params![id, e.to_string()]);
    }
    res
}

async fn sync_one(app: &App, l: &Link, pull: bool) -> Result<usize> {
    let remote = get_entry(app, &l.service, &l.kind, l.remote_id).await?;
    let mut marked = 0;
    if pull && remote.progress > 0.0 {
        let ids: Vec<i64> = numbered_items(app, l).into_iter().filter(|x| !x.3 && x.2 <= remote.progress).map(|x| x.0).collect();
        if !ids.is_empty() { app.db.set_watched(&ids, true); marked = ids.len(); }
    }
    let local = local_progress(app, l);
    let total = if remote.total > 0 { remote.total } else { l.total };
    let mut e = remote.clone();
    if local > remote.progress {
        e.progress = local;
        e.status = if total > 0 && local >= total as f64 { "completed".into() }
            else if remote.status.is_empty() || remote.status == "planning" || remote.status == "paused" || remote.status == "dropped"
                || remote.status == "completed" { "current".into() } // (there's more of it now than when you finished it)
            else { remote.status.clone() };
        save_entry(app, &l.service, &l.kind, l.remote_id, &e).await?;
    } else if remote.status.is_empty() {
        // Linking something new: put it on your list.
        e.status = if local > 0.0 { "current".into() } else { "planning".into() };
        save_entry(app, &l.service, &l.kind, l.remote_id, &e).await?;
    }
    // (you may have read on while it was being sent: then it goes once more)
    let more = local_progress(app, l) > local.max(remote.progress);
    let _ = app.db.conn().execute("UPDATE track_links SET status=?2, progress=?3, score=?4, total=?5, dirty=?7, synced_at=?6, error='' WHERE id=?1",
        params![l.id, e.status, e.progress, e.score, total, now(), more as i64]);
    Ok(marked)
}

/// You changed status / progress / score yourself in the tracking dialog.
pub async fn edit(app: &App, id: i64, status: Option<&str>, progress: Option<f64>, score: Option<f64>) -> Result<()> {
    let l = link(app, id).ok_or_else(|| anyhow!("Not linked"))?;
    let mut e = Entry { status: l.status.clone(), progress: l.progress, score: l.score, total: l.total };
    if let Some(st) = status { e.status = st.into(); }
    if let Some(p) = progress { e.progress = p.max(0.0); }
    if let Some(sc) = score { e.score = sc.clamp(0.0, 10.0); }
    let _ = app.db.conn().execute("UPDATE track_links SET status=?2, progress=?3, score=?4 WHERE id=?1", params![id, e.status, e.progress, e.score]);
    if let Err(err) = save_entry(app, &l.service, &l.kind, l.remote_id, &e).await {
        // Offline: remember it and try again later. (Progress is re-sent from your library anyway.)
        let _ = app.db.conn().execute("UPDATE track_links SET dirty=dirty|2, error=?2 WHERE id=?1", params![id, err.to_string()]);
        return Err(err);
    }
    let _ = app.db.conn().execute("UPDATE track_links SET dirty=dirty&1, synced_at=?2, error='' WHERE id=?1", params![id, now()]);
    Ok(())
}

// ---------------- what happens when you watch / read ----------------

/// Call after items were marked watched/read: moves trackers forward (now if online, later if not).
pub fn watched(app: &App, ids: &[i64]) {
    if ids.is_empty() { return; }
    let mut sources = std::collections::HashSet::new();
    let trakt = connected(app, "trakt");
    for id in ids {
        let Some(it) = app.db.item(*id) else { continue };
        if !it.watched { continue; }
        if let Some(s) = it.source_id { sources.insert(s); }
        if trakt && it.section.is_empty() && it.meta_id.as_deref().is_some_and(|m| m.starts_with("tt")) {
            let _ = app.db.conn().execute("INSERT OR IGNORE INTO trakt_queue(item_id, watched_at) VALUES(?1, ?2)", params![id, now()]);
        }
    }
    if connected(app, "anilist") || connected(app, "mal") {
        let (app, l) = (app.clone(), sources.iter().copied().collect::<Vec<_>>());
        tokio::spawn(async move { for s in l { find_itself(&app, s).await; } });
    }
    let mut any = trakt;
    for s in sources {
        any |= app.db.conn().execute("UPDATE track_links SET dirty=dirty|1 WHERE source_id=?1", params![s]).unwrap_or(0) > 0;
    }
    if any {
        let app = app.clone();
        tokio::spawn(async move { tokio::time::sleep(Duration::from_secs(3)).await; flush(&app).await; });
    }
}

fn flushing() -> &'static tokio::sync::Mutex<()> { static F: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new(); F.get_or_init(Default::default) }

/// Send everything waiting. Safe to call often; does nothing when there's nothing to send.
pub async fn flush(app: &App) {
    let Ok(_g) = flushing().try_lock() else { return };
    let dirty: Vec<(i64, i64)> = {
        let c = app.db.conn();
        let mut st = match c.prepare("SELECT id, dirty FROM track_links WHERE dirty>0") { Ok(s) => s, Err(_) => return };
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|m| m.filter_map(|x| x.ok()).collect()).unwrap_or_default();
        v
    };
    for (id, kind) in dirty {
        let Some(l) = link(app, id) else { continue };
        if !connected(app, &l.service) { continue; }
        // (what you changed by hand while offline, then what you watched since)
        let mut res = Ok(());
        if kind & 2 != 0 {
            res = save_entry(app, &l.service, &l.kind, l.remote_id, &Entry { status: l.status.clone(), progress: l.progress, score: l.score, total: l.total }).await
                .map(|_| { let _ = app.db.conn().execute("UPDATE track_links SET dirty=dirty&1, error='' WHERE id=?1", params![id]); });
        }
        if kind & 1 != 0 && res.is_ok() { res = sync_one(app, &l, false).await.map(|_| ()); }
        if let Err(e) = res {
            let _ = app.db.conn().execute("UPDATE track_links SET error=?2 WHERE id=?1", params![id, e.to_string()]);
            if is_offline(&e) { break; }
        }
    }
    if connected(app, "trakt") { let _ = trakt_flush(app).await; }
}

fn is_offline(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_connect() || r.is_timeout()))
}

/// Turn queued Lumen items into one Trakt history update.
pub fn trakt_body(items: &[(String, i64)], when: &[i64]) -> Value {
    let iso = |t: i64| chrono::DateTime::from_timestamp(t, 0).map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)).unwrap_or_default();
    let mut movies = vec![];
    let mut shows: std::collections::BTreeMap<String, std::collections::BTreeMap<i64, Vec<Value>>> = Default::default();
    for ((mid, _), t) in items.iter().zip(when) {
        let parts: Vec<&str> = mid.split(':').collect();
        match parts.as_slice() {
            _ if !mid.starts_with("tt") => {}
            [imdb] => movies.push(json!({ "ids": { "imdb": imdb }, "watched_at": iso(*t) })),
            [imdb, se, ep] => if let (Ok(se), Ok(ep)) = (se.parse::<i64>(), ep.parse::<i64>()) {
                shows.entry(imdb.to_string()).or_default().entry(se).or_default().push(json!({ "number": ep, "watched_at": iso(*t) }));
            },
            _ => {}
        }
    }
    let shows: Vec<Value> = shows.into_iter().map(|(imdb, seasons)| json!({ "ids": { "imdb": imdb },
        "seasons": seasons.into_iter().map(|(n, eps)| json!({ "number": n, "episodes": eps })).collect::<Vec<_>>() })).collect();
    json!({ "movies": movies, "shows": shows })
}

async fn trakt_flush(app: &App) -> Result<usize> {
    let rows: Vec<(i64, i64, String)> = {
        let c = app.db.conn();
        let mut st = c.prepare("SELECT q.item_id, q.watched_at, CASE WHEN i.watched=1 THEN COALESCE(i.meta_id,'') ELSE '' END FROM trakt_queue q LEFT JOIN items i ON i.id=q.item_id LIMIT 500")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.filter_map(|x| x.ok()).collect();
        v
    };
    if rows.is_empty() { return Ok(0); }
    let items: Vec<(String, i64)> = rows.iter().map(|r| (r.2.clone(), r.0)).collect();
    let when: Vec<i64> = rows.iter().map(|r| r.1).collect();
    // (something you unmarked again meanwhile doesn't go)
    let body = trakt_body(&items, &when);
    if ["movies", "shows"].iter().any(|k| body[*k].as_array().is_some_and(|l| !l.is_empty())) { trakt_req(app, reqwest::Method::POST, "/sync/history", Some(body)).await?; }
    let c = app.db.conn();
    for r in &rows { let _ = c.execute("DELETE FROM trakt_queue WHERE item_id=?1", params![r.0]); }
    Ok(rows.len())
}

/// Mark here what you've watched according to Trakt (movies and episodes with IMDb ids).
pub async fn trakt_pull(app: &App) -> Result<usize> {
    let mut seen: std::collections::HashSet<String> = Default::default();
    for m in trakt_get(app, "/sync/watched/movies").await?.as_array().cloned().unwrap_or_default() {
        if let Some(id) = m["movie"]["ids"]["imdb"].as_str() { seen.insert(id.to_string()); }
    }
    for sh in trakt_get(app, "/sync/watched/shows").await?.as_array().cloned().unwrap_or_default() {
        let Some(id) = sh["show"]["ids"]["imdb"].as_str() else { continue };
        for se in sh["seasons"].as_array().into_iter().flatten() {
            for ep in se["episodes"].as_array().into_iter().flatten() {
                seen.insert(format!("{id}:{}:{}", se["number"], ep["number"]));
            }
        }
    }
    let ids: Vec<i64> = {
        let c = app.db.conn();
        let mut st = c.prepare("SELECT id, meta_id FROM items WHERE watched=0 AND meta_id LIKE 'tt%'")?;
        let v: Vec<(i64, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|x| x.ok()).collect();
        v.into_iter().filter(|(_, m)| seen.contains(m)).map(|x| x.0).collect()
    };
    app.db.set_watched(&ids, true);
    // Films and episodes that aren't in the library: their page shows them as watched too, and goes on where you were.
    app.db.also_seen(&seen);
    Ok(ids.len())
}

/// "Sync now": sends what waits, and marks here what you finished somewhere else. How many were marked.
pub async fn everything(app: &App) -> Result<usize> {
    flush(app).await;
    let mut marked = 0;
    let mut wrong = None;
    let ids: Vec<(i64, String)> = { let c = app.db.conn(); let mut st = c.prepare("SELECT id, service FROM track_links ORDER BY synced_at LIMIT 200")?; let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|x| x.ok()).collect(); v };
    let many = ids.len() > 20;
    for (id, svc) in ids {
        if !connected(app, &svc) { continue; }
        match refresh_link(app, id, true).await { Ok(n) => marked += n, Err(e) => { let stop = is_offline(&e) || e.to_string().to_lowercase().contains("too many"); wrong = Some(e); if stop { break; } } }
        // (they allow some thirty questions a minute)
        if many { tokio::time::sleep(Duration::from_millis(if svc == "anilist" { 2100 } else { 500 })).await; }
    }
    if connected(app, "trakt") { match trakt_pull(app).await { Ok(n) => marked += n, Err(e) => wrong = Some(e) } }
    match wrong { Some(e) if marked == 0 => Err(e), _ => Ok(marked) }
}

/// Every few minutes: send whatever waited while offline.
pub async fn sync_loop(app: App) {
    loop {
        tokio::time::sleep(Duration::from_secs(120)).await;
        flush(&app).await;
        // (a token that isn't used for a month would mean signing in again)
        if wants_new(&acct(&app, "mal"), "mal") { let _ = refresh_if_needed(&app, "mal").await; }
    }
}

pub fn waiting(app: &App) -> i64 {
    let c = app.db.conn();
    let a: i64 = c.query_row("SELECT COUNT(*) FROM track_links WHERE dirty>0", [], |r| r.get(0)).unwrap_or(0);
    let b: i64 = c.query_row("SELECT COUNT(*) FROM trakt_queue", [], |r| r.get(0)).unwrap_or(0);
    a + b
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A web page can open "lumen://track/…" as well: nothing happens unless you were signing in.
    #[tokio::test]
    async fn only_when_you_were_signing_in() {
        let app = crate::test_app();
        let no = |r: Result<(String, String)>| r.unwrap_err().to_string();
        assert!(no(returned(&app, "lumen://track/anilist#access_token=theirs").await).starts_with("Lumen didn't ask"));
        set_keys(&app, "mal", "id", "").unwrap();
        connect(&app, "mal").await.unwrap();
        assert!(no(returned(&app, "lumen://track/anilist#access_token=theirs").await).starts_with("Lumen didn't ask"));
        assert!(!no(returned(&app, "lumen://track/mal?code=a&state=unknown").await).starts_with("Lumen didn't ask"));
        assert!(no(returned(&app, "lumen://track/mal?code=a&state=unknown").await).starts_with("Lumen didn't ask"), "once");
    }

    #[test]
    fn statuses_round_trip() {
        for st in ["current", "completed", "paused", "dropped", "planning", "repeating"] {
            assert_eq!(from_anilist(to_anilist(st)), st);
        }
        for st in ["current", "completed", "paused", "dropped", "planning"] {
            assert_eq!(from_mal(to_mal(st, true)), st);
            assert_eq!(from_mal(to_mal(st, false)), st);
        }
        assert_eq!(to_mal("planning", true), "plan_to_read");
        assert_eq!(to_mal("current", false), "watching");
    }
    #[test]
    fn the_very_same_name() {
        let l = [json!({ "id": 1, "title": "Winter Garden: Side Story", "alt": "Fuyu no Niwa Gaiden", "format": "MANGA" }), json!({ "id": 2, "title": "Winter Garden", "alt": "Fuyu no Niwa", "format": "NOVEL" }),
            json!({ "id": 3, "title": "The Garden", "alt": "Fuyu no Niwa", "names": ["冬の庭", ["Winter Garden", "WG"]], "format": "MANGA" })];
        let id = |t: &str| same_name(t, &l).and_then(|m| m["id"].as_i64());
        assert_eq!((id("winter garden!"), id("Fuyu no Niwa"), id("冬の庭"), id("Winter Garden Side Story"), id("Winter"), id("")), (Some(3), Some(3), Some(3), Some(1), None, None));
    }

    #[test]
    fn trakt_history_body() {
        let items = vec![("tt0111161".to_string(), 1), ("tt0944947:1:2".to_string(), 2), ("tt0944947:1:3".to_string(), 3), ("tt0944947:2:1".to_string(), 4), ("kitsu:1:1".to_string(), 5)];
        let b = trakt_body(&items, &[0, 0, 0, 0, 0]);
        assert_eq!(b["movies"][0]["ids"]["imdb"], "tt0111161");
        assert_eq!(b["shows"].as_array().unwrap().len(), 1);
        assert_eq!(b["shows"][0]["seasons"][0]["episodes"].as_array().unwrap().len(), 2);
        assert_eq!(b["shows"][0]["seasons"][1]["number"], 2);
        assert_eq!(b["movies"][0]["watched_at"], "1970-01-01T00:00:00Z");
    }
}

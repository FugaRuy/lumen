//! The YouTube accounts you signed in with. You sign in on Google's own page (the phone app shows it in a window of its
//! own); what stays here are the cookies YouTube gives to a browser that's signed in. They're kept in Lumen's own folder
//! on this device, sent to YouTube only, never part of a backup, and never handed to the screens (those get names).
//!
//! One sign-in counts for both YouTube and YouTube Music. Each can also use another account, or none.

use crate::App;
use anyhow::{bail, Context, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, time::{Duration, SystemTime, UNIX_EPOCH}};

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Account {
    pub id: String,
    pub name: String,
    /// "@handle" or e-mail, whatever YouTube shows under the name.
    pub detail: String,
    pub photo: String,
    cookies: Vec<(String, String)>,
    /// For a channel that isn't the account's own (a "brand account").
    page: Option<String>,
    index: String,
    /// YouTube doesn't accept it anymore: sign in again.
    #[serde(default)] pub ended: bool,
}
// (so it can't end up in a log by accident)
impl std::fmt::Debug for Account { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Account({})", self.id) } }

#[derive(Serialize, Deserialize, Clone, Default)]
struct Accounts { list: Vec<Account>, youtube: String, music: String }

static LOCK: Mutex<()> = Mutex::new(());
fn file(app: &crate::Inner) -> PathBuf { app.data.join("yt-accounts.json") }
fn load(app: &crate::Inner) -> Accounts { std::fs::read(file(app)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn save(app: &App, a: &Accounts) -> Result<()> {
    let (f, part) = (file(app), app.data.join("yt-accounts.part"));
    {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); }
        std::io::Write::write_all(&mut o.open(&part)?, &serde_json::to_vec(a)?)?;
    }
    std::fs::rename(part, f)?;
    Ok(())
}
fn change(app: &App, f: impl FnOnce(&mut Accounts)) -> Result<()> { let _g = LOCK.lock(); let mut a = load(app); f(&mut a); save(app, &a) }

/// The account used for YouTube, or for YouTube Music.
pub fn current(app: &crate::Inner, music: bool) -> Option<Account> {
    let a = load(app);
    let id = if music { &a.music } else { &a.youtube };
    a.list.iter().find(|x| &x.id == id && !x.ended).cloned()
}

/// For the screens: who's there, and who's used for what. No cookies.
pub fn list(app: &App) -> Value {
    let a = load(app);
    json!({
        "youtube": a.youtube, "music": a.music, "same": a.youtube == a.music,
        "accounts": a.list.iter().map(|x| json!({ "id": x.id, "name": x.name, "detail": x.detail, "photo": x.photo, "ended": x.ended })).collect::<Vec<_>>(),
    })
}

/// Uses an account for "youtube", "music" or "both"; "" = none.
pub fn choose(app: &App, what: &str, id: &str) -> Result<()> {
    if !id.is_empty() && !load(app).list.iter().any(|x| x.id == id) { bail!("That account isn't signed in"); }
    change(app, |a| {
        if what != "music" { a.youtube = id.into(); }
        if what != "youtube" { a.music = id.into(); }
    })?;
    crate::yt::other_account();
    Ok(())
}

pub fn sign_out(app: &App, id: &str) -> Result<()> {
    change(app, |a| {
        a.list.retain(|x| x.id != id);
        // Whoever is left takes over? No: signing out means no account, until you pick one.
        for w in [&mut a.youtube, &mut a.music] { if w == id { w.clear(); } }
    })?;
    let _ = std::fs::remove_file(app.data.join(format!("yt-cookies-{id}.txt")));
    crate::yt::other_account();
    Ok(())
}

/// "a=1; b=2" as a browser gives it.
fn parse(cookies: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for (k, v) in cookies.split(';').filter_map(|c| c.trim().split_once('=')) {
        if k.is_empty() || v.is_empty() || out.iter().any(|x| x.0 == k) { continue; }
        out.push((k.to_string(), v.to_string()));
    }
    out
}
/// Do these belong to someone who's signed in?
pub fn signed_in(cookies: &str) -> bool {
    let c = parse(cookies);
    let has = |n: &str| c.iter().any(|x| x.0 == n);
    has("LOGIN_INFO") && (has("SAPISID") || has("__Secure-3PAPISID"))
}

/// A new sign-in, for "youtube", "music" or "both". Asks YouTube who it is.
pub async fn add(app: &App, cookies: &str, what: &str) -> Result<Value> {
    if !signed_in(cookies) { bail!("The sign-in didn't finish"); }
    let mut acc = Account { cookies: parse(cookies), index: "0".into(), ..Default::default() };
    // Which channel is it (a Google account can have several), and does YouTube accept it?
    let page = app.http.get(format!("{}/", crate::yt::api_base("https://www.youtube.com"))).header("User-Agent", crate::yt::UA).header("Accept-Language", "en")
        .header("Cookie", acc.jar()).timeout(Duration::from_secs(20)).send().await.context("Couldn't reach YouTube")?.text().await.unwrap_or_default();
    if page.contains("\"LOGGED_IN\":false") { bail!("YouTube didn't accept the sign-in. Try it once more."); }
    acc.page = between(&page, "\"DELEGATED_SESSION_ID\":\"");
    acc.index = between(&page, "\"SESSION_INDEX\":\"").or_else(|| between(&page, "\"SESSION_INDEX\":")).filter(|i| i.chars().all(|c| c.is_ascii_digit()) && !i.is_empty()).unwrap_or_else(|| "0".into());
    let who = crate::yt::who(app, &acc).await.unwrap_or(Value::Null);
    let t = |k: &str| who[k].as_str().unwrap_or("").to_string();
    (acc.name, acc.detail, acc.photo) = (t("name"), t("detail"), t("photo"));
    if acc.name.is_empty() { acc.name = "YouTube account".into(); }
    let (id, back) = put(app, acc)?;
    // Signed in again where it had run out: it goes on where it was used, and doesn't push away who's there now.
    if !back { choose(app, what, &id)?; } else { crate::yt::other_account(); }
    let name = load(app).list.iter().find(|x| x.id == id).map(|x| x.name.clone()).unwrap_or_default();
    Ok(json!({ "id": id, "name": name }))
}
/// Keeps an account. The same channel again replaces what was there (in its place); true when that had run out and is in use.
fn put(app: &App, mut acc: Account) -> Result<(String, bool)> {
    let mut out = (String::new(), false);
    change(app, |a| {
        // (YouTube didn't say who it is: then it's the one that had to sign in again, if there's just one)
        let gone: Vec<usize> = (0..a.list.len()).filter(|i| a.list[*i].ended).collect();
        let at = a.list.iter().position(|x| !acc.detail.is_empty() && x.detail == acc.detail && x.name == acc.name)
            .or_else(|| (acc.detail.is_empty() && gone.len() == 1).then(|| gone[0]));
        match at {
            Some(i) => {
                let old = a.list[i].clone();
                acc.id = old.id.clone();
                if acc.detail.is_empty() { (acc.name, acc.detail, acc.photo) = (old.name, old.detail, old.photo); }
                out = (acc.id.clone(), old.ended && (a.youtube == old.id || a.music == old.id));
                a.list[i] = acc;
            }
            None => {
                acc.id = format!("{:x}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis());
                out.0 = acc.id.clone();
                a.list.push(acc);
            }
        }
    })?;
    Ok(out)
}
fn between(s: &str, start: &str) -> Option<String> {
    let i = s.find(start)? + start.len();
    let v: String = s[i..].chars().take_while(|c| !matches!(c, '"' | ',' | '}')).collect();
    (!v.is_empty() && v.len() < 64).then_some(v)
}

impl Account {
    pub fn jar(&self) -> String { self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ") }
    fn get(&self, n: &str) -> Option<&str> { self.cookies.iter().find(|c| c.0 == n).map(|c| c.1.as_str()) }
    /// The headers that go with a question asked as this account from `origin`.
    pub fn headers(&self, origin: &str) -> Vec<(&'static str, String)> {
        let third = self.get("__Secure-3PAPISID");
        let auth = [("SAPISIDHASH", self.get("SAPISID").or(third)), ("SAPISID1PHASH", self.get("__Secure-1PAPISID")), ("SAPISID3PHASH", third)]
            .into_iter().filter_map(|(scheme, id)| Some(crate::yt::sid_hash(scheme, id?, origin))).collect::<Vec<_>>().join(" ");
        let mut h = vec![("Cookie", self.jar()), ("Authorization", auth), ("X-Origin", origin.to_string()), ("X-Goog-AuthUser", self.index.clone())];
        if let Some(p) = &self.page { h.push(("X-Goog-PageId", p.clone())); }
        h
    }
}

/// YouTube renews some of the cookies now and then: keep the newest ones, or the sign-in would run out.
pub fn keep(app: &App, id: &str, answer: &reqwest::header::HeaderMap) {
    let new: Vec<(String, String)> = answer.get_all("set-cookie").iter().filter_map(|v| {
        let (pair, rest) = v.to_str().ok()?.split_once(';')?;
        let (k, v) = pair.trim().split_once('=')?;
        // (an empty value or one long past its date means "throw it away": the page does that on its own when needed)
        (!v.is_empty() && v != "EXPIRED" && !rest.to_lowercase().contains("max-age=0;") && !rest.contains("1970")).then(|| (k.to_string(), v.to_string()))
    }).collect();
    if new.is_empty() { return; }
    let _g = LOCK.lock();
    let mut a = load(app);
    let Some(x) = a.list.iter_mut().find(|x| x.id == id) else { return };
    let mut changed = false;
    for (k, v) in new {
        if let Some(c) = x.cookies.iter_mut().find(|c| c.0 == k) { if c.1 != v { c.1 = v; changed = true; } }
    }
    if changed { let _ = save(app, &a); }
}

/// YouTube says this one isn't signed in (any more). The screens hear it, so they can say so instead of just showing less.
pub fn ended(app: &App, id: &str) {
    let mut news = false;
    let _ = change(app, |a| if let Some(x) = a.list.iter_mut().find(|x| x.id == id) { news = !x.ended; x.ended = true; });
    if news { if let Some(tell) = TELL.get() { tell(); } }
}
static TELL: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();
pub fn when_ended(f: impl Fn() + Send + Sync + 'static) { let _ = TELL.set(Box::new(f)); }

/// The same cookies as a file for yt-dlp (downloads), only on this device.
pub fn for_ytdlp(app: &crate::Inner) -> Option<PathBuf> {
    let a = current(app, false).or_else(|| current(app, true))?;
    let f = app.data.join(format!("yt-cookies-{}.txt", a.id));
    let until = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() + 180 * 86400;
    let text = a.cookies.iter().fold("# Netscape HTTP Cookie File\n".to_string(), |t, (k, v)| t + &format!(".youtube.com\tTRUE\t/\tTRUE\t{until}\t{k}\t{v}\n"));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); }
    std::io::Write::write_all(&mut o.open(&f).ok()?, text.as_bytes()).ok()?;
    Some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JAR: &str = "VISITOR_INFO1_LIVE=vis; SAPISID=sap/1; __Secure-1PAPISID=one; __Secure-3PAPISID=three; LOGIN_INFO=AFm:x==; SIDCC=old; PREF=";

    #[tokio::test]
    async fn accounts() {
        let app = crate::test_app();
        assert!(signed_in(JAR) && !signed_in("SAPISID=x; PREF=y") && !signed_in("LOGIN_INFO=x"));
        let mk = |id: &str| Account { id: id.into(), name: format!("Name {id}"), detail: format!("@{id}"), cookies: parse(JAR), index: "0".into(), ..Default::default() };
        change(&app, |a| { a.list = vec![mk("a"), mk("b")]; }).unwrap();
        // One counts for both, and each can have its own.
        choose(&app, "both", "a").unwrap();
        assert_eq!((current(&app, false).unwrap().id, current(&app, true).unwrap().id), ("a".into(), "a".into()));
        choose(&app, "music", "b").unwrap();
        assert_eq!((current(&app, false).unwrap().id, current(&app, true).unwrap().id), ("a".into(), "b".into()));
        assert!(choose(&app, "music", "nobody").is_err());
        // The screens never see a cookie.
        let shown = list(&app).to_string();
        assert!(!shown.contains("sap/1") && !shown.contains("AFm") && shown.contains("Name a"));
        assert!(!format!("{:?}", current(&app, true)).contains("sap/1"));
        // What goes along with a question.
        let h = current(&app, false).unwrap().headers("https://www.youtube.com");
        let auth = &h.iter().find(|x| x.0 == "Authorization").unwrap().1;
        assert!(auth.starts_with("SAPISIDHASH ") && auth.contains(" SAPISID1PHASH ") && auth.contains(" SAPISID3PHASH "));
        // Renewed cookies are kept, thrown-away ones aren't touched, unknown ones aren't added.
        let mut m = reqwest::header::HeaderMap::new();
        for c in ["SIDCC=new; expires=Fri, 24-Dec-2027 00:00:00 GMT; path=/", "LOGIN_INFO=; expires=Thu, 01-Jan-1970 00:00:00 GMT", "YSC=x; path=/"] { m.append("set-cookie", c.parse().unwrap()); }
        keep(&app, "a", &m);
        let jar = current(&app, false).unwrap().jar();
        assert!(jar.contains("SIDCC=new") && jar.contains("LOGIN_INFO=AFm:x==") && !jar.contains("YSC"));
        // Not accepted any more: signed in again it's used where it was, at the same place, and the other one stays.
        ended(&app, "b");
        assert!(current(&app, true).is_none());
        let again = |detail: &str| Account { detail: detail.into(), name: if detail.is_empty() { "YouTube account".into() } else { "Name b".into() }, cookies: parse(JAR), index: "0".into(), ..Default::default() };
        assert_eq!(put(&app, again("@b")).unwrap(), ("b".into(), true));
        assert_eq!((current(&app, false).unwrap().id, current(&app, true).unwrap().id), ("a".into(), "b".into()));
        ended(&app, "b");
        assert_eq!(put(&app, again("")).unwrap(), ("b".into(), true), "YouTube didn't say who it is");
        assert_eq!((current(&app, true).unwrap().name, load(&app).list.len()), ("Name b".into(), 2));
        assert_eq!(put(&app, again("@b")).unwrap(), ("b".into(), false), "it hadn't run out");
        let new = put(&app, again("@c")).unwrap();
        assert!(!new.1 && load(&app).list.len() == 3);
        sign_out(&app, &new.0).unwrap();
        // Signed out.
        sign_out(&app, "a").unwrap();
        assert!(current(&app, false).is_none() && !std::fs::read_to_string(file(&app)).unwrap().contains("Name a"));
    }
}

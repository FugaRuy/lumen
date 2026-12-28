//! Manga sources that run inside Lumen — no Java, no Android, no code downloaded from the internet.
//!
//! A source is a small JSON file of *rules*: where a site keeps its lists, its chapter list and the
//! pictures of a chapter. Lumen reads the site's pages (HTML or JSON) with those rules.
//! Because a source is only data, installing one can't run anything on your PC.
//!
//! Rule language, in short (see sources/README.md for the full guide):
//! * a *field* is a string `"css selector@attribute"`, a JSON path `"$.data[*].title"`, a constant
//!   `"=text {var}"`, or a pipeline `["css:div.item", "attr:href", "regex:id=(\\d+)"]`;
//!   `{"any": [field, field]}` takes the first one that finds something.
//! * a request has `url` (template with {base} {q} {page} {url} … or a list, one per page),
//!   optional `method`, `form`, `body`, `headers`, `type` (html | json | text).
//! * `popular` / `latest` / `search`: request + `list` + `item {title,url,cover}` + `next`.
//! * `manga`: request + `title author artist description genres status cover`.
//! * `chapters`: request + `list` + `item {name,url,number,date,scanlator}` + `next` + `order`.
//! * `pages`: request + `images` (or `list` + `image`) + `next`.
use crate::again::Again;
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use parking_lot::Mutex;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Sources that come with Lumen.
const BUILTIN: &[&str] = &[include_str!("../sources/webtoons.json")];

/// Layouts many sites share. "Add a site" recognises them and fills in the address.
const TEMPLATES: &[(&str, &str, &str)] = &[
    ("madara", "Madara (WordPress manga theme)", include_str!("../sources/templates/madara.json")),
    ("mangathemesia", "MangaThemesia (WordPress manga theme)", include_str!("../sources/templates/mangathemesia.json")),
    ("foolslide", "FoOlSlide (scanlation reader)", include_str!("../sources/templates/foolslide.json")),
    ("mmrcms", "My Manga Reader CMS", include_str!("../sources/templates/mmrcms.json")),
];

pub fn template_names() -> Vec<(&'static str, &'static str)> {
    TEMPLATES.iter().map(|(k, n, _)| (*k, *n)).collect()
}

// ======================= sources =======================

#[derive(Clone, Debug, Serialize)]
pub struct Src {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base: String,
    pub nsfw: bool,
    pub version: u32,
    /// builtin | site | pasted | <repo url>
    pub origin: String,
    pub template: String,
    /// Suggested reading mode: "" | webtoon | rtl | ltr
    pub reading: String,
    pub icon: String,
    pub has_latest: bool,
    pub has_search: bool,
    pub has_popular: bool,
    #[serde(skip)]
    pub def: Value,
}

pub fn builtins() -> Vec<Value> {
    BUILTIN.iter().filter_map(|s| serde_json::from_str(s).ok()).collect()
}

fn template_json(name: &str) -> Option<Value> {
    TEMPLATES.iter().find(|t| t.0 == name).and_then(|t| serde_json::from_str(t.2).ok())
}

/// Objects merge key by key; anything else in `b` replaces `a`.
fn merge(a: Value, b: Value) -> Value {
    match (a, b) {
        (Value::Object(mut x), Value::Object(y)) => {
            for (k, v) in y {
                let old = x.remove(&k).unwrap_or(Value::Null);
                x.insert(k, merge(old, v));
            }
            Value::Object(x)
        }
        (_, b) => b,
    }
}

/// "site-example.com" (with the port when there is one) — the id of a site added by its address.
pub fn site_id(base: &str) -> String {
    let port = reqwest::Url::parse(base).ok().and_then(|u| u.port()).map(|p| format!("-{p}")).unwrap_or_default();
    format!("site-{}{port}", host_of(base))
}

pub fn host_of(url: &str) -> String {
    reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default()
}

/// Turn a rule file into a usable source (a template-based one gets its template's rules first).
pub fn build(def: &Value, origin: &str) -> Result<Src> {
    let mut def = def.clone();
    let template = def.get("template").and_then(Value::as_str).unwrap_or("").to_string();
    if !template.is_empty() {
        let t = template_json(&template).ok_or_else(|| anyhow!("Unknown layout “{template}”"))?;
        def = merge(t, def);
    }
    let base = def["base"].as_str().unwrap_or("").trim().trim_end_matches('/').to_string();
    if !base.starts_with("http://") && !base.starts_with("https://") { bail!("The source has no web address (base)"); }
    def["base"] = json!(base);
    let host = host_of(&base);
    let id = def["id"].as_str().map(str::to_string).filter(|s| !s.is_empty()).unwrap_or_else(|| site_id(&base));
    let id: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c.to_ascii_lowercase() } else { '-' }).collect();
    let name = def["name"].as_str().map(str::to_string).filter(|s| !s.trim().is_empty()).unwrap_or(host.clone());
    if def.get("chapters").is_none_or(Value::is_null) || def.get("pages").is_none_or(Value::is_null) {
        bail!("The source is missing its chapter or page rules");
    }
    let has = |k: &str| def.get(k).is_some_and(|v| v.is_object() || v.is_array());
    Ok(Src {
        id,
        name,
        lang: def["lang"].as_str().unwrap_or("en").to_string(),
        nsfw: def["nsfw"].as_bool().unwrap_or(false),
        version: def["version"].as_u64().unwrap_or(1) as u32,
        origin: origin.to_string(),
        template,
        reading: def["reading"].as_str().unwrap_or("").to_string(),
        icon: def["icon"].as_str().unwrap_or("").to_string(),
        has_latest: has("latest"),
        has_search: has("search"),
        has_popular: has("popular"),
        base,
        def,
    })
}

// ======================= HTTP =======================

fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .expect("http client")
    })
}

/// Cookies sites set (age gates, sessions), kept per site while Lumen runs.
fn jar() -> &'static Mutex<HashMap<String, Vec<(String, String)>>> {
    static J: OnceLock<Mutex<HashMap<String, Vec<(String, String)>>>> = OnceLock::new();
    J.get_or_init(Default::default)
}

/// Sites you passed a "verify you're human" check for, in Lumen's own window: their cookies and
/// the browser identity they were given to (Cloudflare wants both to match). Saved on disk.
fn passed() -> &'static Mutex<HashMap<String, (Vec<(String, String)>, String)>> {
    static P: OnceLock<Mutex<HashMap<String, (Vec<(String, String)>, String)>>> = OnceLock::new();
    P.get_or_init(Default::default)
}
static PASSED_FILE: OnceLock<std::path::PathBuf> = OnceLock::new();

/// Load the saved site checks (call once at start-up).
pub fn load_passed(file: std::path::PathBuf) {
    if let Ok(t) = std::fs::read_to_string(&file) {
        if let Ok(v) = serde_json::from_str::<HashMap<String, (Vec<(String, String)>, String)>>(&t) { *passed().lock() = v; }
    }
    let _ = PASSED_FILE.set(file);
}

/// The window reports a passed check: remember the cookies and browser identity for this host
/// (and the site's sub-domains).
pub fn site_passed(url: &str, cookies: Vec<(String, String)>, ua: &str) {
    let host = host_of(url);
    if host.is_empty() || cookies.is_empty() { return; }
    {
        let mut p = passed().lock();
        p.insert(host.clone(), (cookies, ua.to_string()));
        if let Some(f) = PASSED_FILE.get() { let _ = crate::write_whole(f, serde_json::to_string(&*p).unwrap_or_default()); }
    }
    forget_host(&host);
}

/// "img.one.com" → "one.com": the site an address belongs to. Not "co.uk", and not "github.io": what's in front of those are
/// different people, and one never gets the cookies of the other.
fn site_of(host: &str) -> String {
    const SHARED: [&str; 16] = ["github.io", "gitlab.io", "pages.dev", "workers.dev", "netlify.app", "vercel.app", "web.app", "firebaseapp.com", "herokuapp.com", "onrender.com", "blogspot.com", "wordpress.com", "tumblr.com", "weebly.com", "neocities.org", "duckdns.org"];
    if host.parse::<std::net::IpAddr>().is_ok() { return host.to_string(); }
    let parts: Vec<&str> = host.split('.').collect();
    let last = |n: usize| parts[parts.len().saturating_sub(n)..].join(".");
    let two = parts.len() > 2 && (SHARED.contains(&last(2).as_str()) || parts[parts.len() - 1].len() == 2 && ["co", "com", "net", "org", "gov", "edu", "ac", "or", "ne", "go", "gob", "web", "info", "biz", "in"].contains(&parts[parts.len() - 2]));
    last(if two { 3 } else { 2 })
}

/// (cookies, user agent) saved for this host or its parent site.
fn passed_for(host: &str) -> Option<(Vec<(String, String)>, String)> {
    let p = passed().lock();
    p.get(host).cloned().or_else(|| p.iter().find(|(h, _)| site_of(h) == site_of(host)).map(|x| x.1.clone()))
}

pub fn has_passed(url: &str) -> bool { passed_for(&host_of(url)).is_some() }

fn forget_host(host: &str) {
    let mut c = cache().lock();
    c.retain(|e| !e.0.contains(host));
}

fn cookie_header(host: &str, extra: &str) -> String {
    let j = jar().lock();
    let mut parts: Vec<String> = extra.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if let Some(list) = j.get(host) {
        for (k, v) in list {
            if !parts.iter().any(|p| p.split('=').next() == Some(k.as_str())) { parts.push(format!("{k}={v}")); }
        }
    }
    drop(j);
    if let Some((list, _)) = passed_for(host) {
        for (k, v) in list {
            if !parts.iter().any(|p| p.split('=').next() == Some(k.as_str())) { parts.push(format!("{k}={v}")); }
        }
    }
    parts.join("; ")
}

fn keep_cookies(host: &str, res: &reqwest::Response) {
    let mut j = jar().lock();
    let list = j.entry(host.to_string()).or_default();
    for v in res.headers().get_all(reqwest::header::SET_COOKIE) {
        let Ok(s) = v.to_str() else { continue };
        let Some((k, val)) = s.split(';').next().and_then(|kv| kv.split_once('=')) else { continue };
        let (k, val) = (k.trim().to_string(), val.trim().to_string());
        list.retain(|(a, _)| *a != k);
        if !val.is_empty() && !s.to_ascii_lowercase().contains("max-age=0") { list.push((k, val)); }
    }
}

/// Be gentle: a pause between requests to the same site.
async fn wait_turn(key: &str, gap_ms: u64) {
    static LAST: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let wait = {
        let mut m = LAST.get_or_init(Default::default).lock();
        let now = Instant::now();
        let next = m.get(key).map(|t| *t + Duration::from_millis(gap_ms)).unwrap_or(now).max(now);
        m.insert(key.to_string(), next);
        next - now
    };
    if !wait.is_zero() { tokio::time::sleep(wait).await; }
}

#[derive(Clone, Debug)]
struct Req {
    method: String,
    url: String,
    body: Option<String>,
    ctype: Option<String>,
    headers: Vec<(String, String)>,
    kind: String,
}

/// Short-lived cache, so a manga page read for its details isn't fetched again for its chapters.
fn cache() -> &'static Mutex<Vec<(String, crate::clock::Since, String, String)>> {
    static C: OnceLock<Mutex<Vec<(String, crate::clock::Since, String, String)>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Read a site fresh next time (a refresh must see new chapters, not a copy from a minute ago).
pub fn forget(url: &str) {
    let host = host_of(url);
    cache().lock().retain(|e| host_of(e.0.split('\n').nth(1).unwrap_or("")) != host);
}

async fn fetch(src: &Src, r: &Req) -> Result<(String, String)> { fetch_from(&src.id, src.def["rate_ms"].as_u64().unwrap_or(250), r).await }
async fn fetch_from(who: &str, rate: u64, r: &Req) -> Result<(String, String)> {
    let key = format!("{}\n{}\n{}", r.method, r.url, r.body.as_deref().unwrap_or(""));
    {
        let mut c = cache().lock();
        c.retain(|e| e.1.elapsed() < Duration::from_secs(90));
        if let Some(e) = c.iter().find(|e| e.0 == key) { return Ok((e.2.clone(), e.3.clone())); }
    }
    let host = host_of(&r.url);
    wait_turn(who, rate).await;
    let method = reqwest::Method::from_bytes(r.method.as_bytes()).unwrap_or(reqwest::Method::GET);
    let mut h = reqwest::header::HeaderMap::new();
    let mut put = |k: &str, v: &str| {
        if let (Ok(k), Ok(v)) = (reqwest::header::HeaderName::from_bytes(k.as_bytes()), reqwest::header::HeaderValue::from_str(v)) { h.insert(k, v); }
    };
    put("Accept", if r.kind == "json" { "application/json, text/plain, */*" } else { "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8" });
    put("Accept-Language", "en-US,en;q=0.9");
    if let Some(ct) = &r.ctype { put("Content-Type", ct); }
    let mut extra_cookie = String::new();
    for (k, v) in &r.headers {
        if k.eq_ignore_ascii_case("cookie") { extra_cookie = v.clone(); } else { put(k, v); }
    }
    let ck = cookie_header(&host, &extra_cookie);
    if !ck.is_empty() { put("Cookie", &ck); }
    if let Some((_, ua)) = passed_for(&host).filter(|x| !x.1.is_empty()) { put("User-Agent", &ua); }
    let mut rb = client().request(method, &r.url).headers(h);
    if let Some(b) = &r.body { rb = rb.body(b.clone()); }
    let res = rb.again().await.map_err(|e| anyhow!("Couldn't reach {host}: {}", short_err(&e)))?;
    keep_cookies(&host, &res);
    let status = res.status();
    let final_url = res.url().to_string();
    let cf = res.headers().contains_key("cf-mitigated") || res.headers().get("server").and_then(|v| v.to_str().ok()).is_some_and(|s| s.contains("cloudflare"));
    // (in the letters the page says it's in: old sites don't say it in the answer itself)
    let said = res.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|v| v.to_lowercase().contains("charset"));
    let text = if said || r.kind != "html" { crate::again::UpTo::text_up_to(res, 40 << 20).await.unwrap_or_default() } else { crate::again::UpTo::up_to(res, 40 << 20).await.map(|b| crate::reader::text_of(&b)).unwrap_or_default() };
    if !status.is_success() {
        if (status.as_u16() == 403 || status.as_u16() == 503 || status.as_u16() == 429) && (cf || text.contains("challenge-platform") || text.contains("Just a moment")) {
            bail!("{host} wants to check {}that you're a person. Open its page, pass the check there, and come back [check:{}]", if has_passed(&r.url) { "again " } else { "" }, origin_of(&r.url));
        }
        if status.as_u16() == 404 { bail!("{host} says this page doesn't exist (404). The site may have moved it"); }
        bail!("{host} answered with an error ({status})");
    }
    let mut c = cache().lock();
    c.push((key, crate::clock::Since::now(), final_url.clone(), text.clone()));
    if c.len() > 40 { c.remove(0); }
    Ok((final_url, text))
}

/// Any page of a site, the way sources ask for one: one after the other, with its cookies and the check you passed there.
/// Gives the address it came from, and the text.
pub async fn page(url: &str) -> Result<(String, String)> {
    let host = host_of(url);
    fetch_from(&format!("page:{host}"), 350, &Req { method: "GET".into(), url: url.into(), body: None, ctype: None, headers: vec![], kind: "html".into() }).await
}

fn short_err(e: &reqwest::Error) -> String {
    if e.is_timeout() { "it took too long to answer".into() } else if e.is_connect() { "no connection".into() } else { e.to_string().chars().take(160).collect() }
}

// ======================= the rule engine =======================

#[derive(Clone)]
enum V<'a> {
    E(ElementRef<'a>),
    J(&'a Value),
    O(Value),
    S(String),
}

fn jstr(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text of an element with a line break where block elements (p, div, li, br…) start.
fn block_text(e: ElementRef) -> String {
    let mut out = String::new();
    for n in e.descendants() {
        match n.value() {
            scraper::Node::Text(t) => out.push_str(t),
            scraper::Node::Element(el) => {
                if matches!(el.name(), "p" | "div" | "br" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "section" | "article" | "blockquote" | "ul" | "ol") { out.push('\n'); }
            }
            _ => {}
        }
    }
    out
}

impl<'a> V<'a> {
    /// Like text(), but paragraphs stay apart ("One.\n\nTwo.").
    fn paras(&self) -> String {
        match self {
            V::E(e) => block_text(*e).lines().map(norm).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n\n"),
            other => other.text(),
        }
    }
    fn text(&self) -> String {
        match self {
            V::E(e) => norm(&block_text(*e)),
            V::J(v) => jstr(v),
            V::O(v) => jstr(v),
            V::S(s) => s.clone(),
        }
    }
    fn is_node(&self) -> bool {
        matches!(self, V::E(_)) || matches!(self, V::J(v) if v.is_object() || v.is_array()) || matches!(self, V::O(v) if v.is_object() || v.is_array())
    }
}

struct Cx<'v> {
    /// The page these values came from (relative links are resolved against it).
    url: &'v str,
    vars: &'v HashMap<String, String>,
}

fn re_cached(pat: &str) -> Option<Regex> {
    static C: OnceLock<Mutex<HashMap<String, Regex>>> = OnceLock::new();
    let mut m = C.get_or_init(Default::default).lock();
    if let Some(r) = m.get(pat) { return Some(r.clone()); }
    let r = Regex::new(pat).ok()?;
    if m.len() > 500 { m.clear(); }
    m.insert(pat.to_string(), r.clone());
    Some(r)
}

fn sel_cached(s: &str) -> Option<Selector> {
    static C: OnceLock<Mutex<HashMap<String, Selector>>> = OnceLock::new();
    let mut m = C.get_or_init(Default::default).lock();
    if let Some(r) = m.get(s) { return Some(r.clone()); }
    let r = Selector::parse(s).ok()?;
    if m.len() > 500 { m.clear(); }
    m.insert(s.to_string(), r.clone());
    Some(r)
}

/// "{name}" → value. Braces that aren't a known name are left alone (JSON bodies have braces too).
pub fn fill(tpl: &str, vars: &HashMap<String, String>) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\{([A-Za-z_][A-Za-z0-9_]*)\}").unwrap());
    re.replace_all(tpl, |c: &regex::Captures| vars.get(&c[1]).cloned().unwrap_or_else(|| c[0].to_string())).into_owned()
}

/// The short forms: "$.path", "=constant", "selector@attr", "@attr", "selector".
fn shorthand(s: &str) -> Vec<String> {
    let s = s.trim();
    if s.starts_with('$') { return vec![format!("json:{s}")]; }
    if let Some(c) = s.strip_prefix('=') { return vec![format!("const:{c}")]; }
    let (sel, attr) = match s.rfind('@') {
        Some(i) if !s[i..].contains(']') => (s[..i].trim(), Some(s[i + 1..].trim())),
        _ => (s, None),
    };
    let mut steps = vec![];
    if !sel.is_empty() { steps.push(format!("css:{sel}")); }
    if let Some(a) = attr {
        match a {
            "text" | "own" | "html" | "outer" | "img" => steps.push(a.to_string()),
            x if x.starts_with("abs:") => { steps.push(format!("attr:{}", &x[4..])); steps.push("abs".into()); }
            x => steps.push(format!("attr:{x}")),
        }
    }
    steps
}

fn eval<'a>(f: &Value, input: &[V<'a>], cx: &Cx) -> Vec<V<'a>> {
    match f {
        Value::Null => vec![],
        Value::String(s) => run(&shorthand(s), input, cx),
        Value::Array(a) => {
            let steps: Vec<String> = a.iter().filter_map(|x| x.as_str().map(String::from)).collect();
            run(&steps, input, cx)
        }
        Value::Object(o) => {
            if let Some(Value::Array(alts)) = o.get("any") {
                for alt in alts {
                    let r = eval(alt, input, cx);
                    if r.iter().any(|v| v.is_node() || !v.text().trim().is_empty()) { return r; }
                }
                return vec![];
            }
            if let Some(Value::Array(all)) = o.get("all") {
                return all.iter().flat_map(|x| eval(x, input, cx)).collect();
            }
            vec![]
        }
        Value::Bool(b) => vec![V::S(b.to_string())],
        Value::Number(n) => vec![V::S(n.to_string())],
    }
}

fn run<'a>(steps: &[String], input: &[V<'a>], cx: &Cx) -> Vec<V<'a>> {
    let mut cur: Vec<V<'a>> = input.to_vec();
    for s in steps {
        let (name, arg) = match s.split_once(':') {
            Some((n, a)) if STEP_NAMES.contains(&n) => (n, a),
            _ => (s.as_str(), ""),
        };
        cur = step(name, arg, cur, cx);
    }
    cur
}

const STEP_NAMES: &[&str] = &[
    "css", "attr", "json", "regex", "match", "nomatch", "replace", "index", "split", "join", "prefix", "suffix",
    "default", "const", "tpl", "date", "slice",
];

/// The best picture address on an <img> (lazy-loading sites hide it in data-* attributes).
fn img_of(e: ElementRef) -> String {
    let e = if e.value().name() == "img" { e } else {
        match sel_cached("img").and_then(|s| e.select(&s).next()) { Some(i) => i, None => e }
    };
    let v = e.value();
    for a in ["data-src", "data-lazy-src", "data-lzl-src", "data-cfsrc", "data-manga-src", "data-original", "data-url", "data-srcset", "srcset", "src"] {
        if let Some(x) = v.attr(a).map(str::trim).filter(|x| !x.is_empty() && !x.starts_with("data:")) {
            if a.ends_with("srcset") {
                // largest candidate
                let best = x.split(',').map(|c| c.trim()).filter_map(|c| {
                    let mut it = c.split_whitespace();
                    let u = it.next()?;
                    let w = it.next().and_then(|d| d.trim_end_matches(['w', 'x']).parse::<f64>().ok()).unwrap_or(1.0);
                    Some((u.to_string(), w))
                }).max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                if let Some((u, _)) = best { return u; }
                continue;
            }
            return x.to_string();
        }
    }
    String::new()
}

fn first_el(html: &str) -> Option<(Html, bool)> {
    let h = Html::parse_fragment(html);
    let has = h.root_element().children().any(|c| c.value().is_element());
    Some((h, has))
}

fn step<'a>(name: &str, arg: &str, cur: Vec<V<'a>>, cx: &Cx) -> Vec<V<'a>> {
    let strings = |cur: Vec<V<'a>>, f: &dyn Fn(String) -> Vec<String>| -> Vec<V<'a>> {
        cur.into_iter().flat_map(|v| f(v.text())).map(V::S).collect()
    };
    match name {
        "css" => {
            let Some(sel) = sel_cached(arg.trim()) else { return vec![] };
            let mut out = vec![];
            for v in cur {
                match v {
                    V::E(e) => out.extend(e.select(&sel).map(V::E)),
                    other => {
                        // text that holds HTML (e.g. a JSON answer with an "html" field)
                        let h = Html::parse_fragment(&other.text());
                        out.extend(h.select(&sel).map(|e| V::S(e.html())));
                    }
                }
            }
            out
        }
        "attr" => cur.into_iter().filter_map(|v| match v {
            V::E(e) => e.value().attr(arg).map(|s| V::S(s.trim().to_string())),
            V::J(j) => j.get(arg).map(|x| V::S(jstr(x))),
            V::O(j) => j.get(arg).map(|x| V::S(jstr(x))),
            V::S(s) => {
                let (h, ok) = first_el(&s)?;
                if !ok { return None; }
                let e = h.root_element().children().filter_map(ElementRef::wrap).next()?;
                e.value().attr(arg).map(|x| V::S(x.trim().to_string()))
            }
        }).collect(),
        "img" => cur.into_iter().filter_map(|v| match v {
            V::E(e) => Some(V::S(img_of(e))),
            V::S(s) => {
                let (h, _) = first_el(&s)?;
                let e = h.root_element().children().filter_map(ElementRef::wrap).next()?;
                Some(V::S(img_of(e)))
            }
            other => Some(V::S(other.text())),
        }).filter(|v| !v.text().is_empty()).collect(),
        "text" => cur.into_iter().map(|v| V::S(v.text())).collect(),
        "own" => cur.into_iter().map(|v| match v {
            V::E(e) => V::S(norm(&e.children().filter_map(|c| c.value().as_text().map(|t| t.to_string())).collect::<String>())),
            other => V::S(other.text()),
        }).collect(),
        "html" => cur.into_iter().map(|v| match v { V::E(e) => V::S(e.inner_html()), o => V::S(o.text()) }).collect(),
        "outer" => cur.into_iter().map(|v| match v { V::E(e) => V::S(e.html()), o => V::S(o.text()) }).collect(),
        // The element right after / around this one (label + value layouts: <dt>Author</dt><dd>…</dd>).
        "next" => cur.into_iter().filter_map(|v| match v { V::E(e) => e.next_siblings().find_map(ElementRef::wrap).map(V::E), _ => None }).collect(),
        "parent" => cur.into_iter().filter_map(|v| match v { V::E(e) => e.parent().and_then(ElementRef::wrap).map(V::E), _ => None }).collect(),
        "json" => {
            let mut out = vec![];
            let (root_only, path) = match arg.trim().strip_prefix("$$") { Some(p) => (true, format!("${p}")), None => (false, arg.trim().to_string()) };
            let _ = root_only;
            for v in cur {
                match v {
                    V::J(j) => out.extend(jpath(j, &path).into_iter().map(V::J)),
                    V::O(j) => out.extend(jpath(&j, &path).into_iter().cloned().map(V::O)),
                    other => {
                        let t = other.text();
                        if let Ok(j) = serde_json::from_str::<Value>(t.trim()) {
                            out.extend(jpath(&j, &path).into_iter().cloned().map(V::O));
                        }
                    }
                }
            }
            out
        }
        "regex" => {
            let Some(re) = re_cached(arg) else { return vec![] };
            strings(cur, &|s| re.captures_iter(&s).map(|c| c.get(1).or_else(|| c.get(0)).map(|m| m.as_str().to_string()).unwrap_or_default()).collect())
        }
        "match" => {
            let Some(re) = re_cached(arg) else { return vec![] };
            cur.into_iter().filter(|v| re.is_match(&v.text())).collect()
        }
        "nomatch" => {
            let Some(re) = re_cached(arg) else { return cur };
            cur.into_iter().filter(|v| !re.is_match(&v.text())).collect()
        }
        "replace" => {
            let (pat, rep) = arg.split_once("=>").unwrap_or((arg, ""));
            let Some(re) = re_cached(pat) else { return cur };
            strings(cur, &|s| vec![re.replace_all(&s, rep).into_owned()])
        }
        "trim" => strings(cur, &|s| vec![s.trim().to_string()]),
        "lower" => strings(cur, &|s| vec![s.to_lowercase()]),
        "upper" => strings(cur, &|s| vec![s.to_uppercase()]),
        "abs" => strings(cur, &|s| vec![absolute(cx.url, &s)]),
        "first" => cur.into_iter().find(|v| v.is_node() || !v.text().trim().is_empty()).into_iter().collect(),
        "last" => cur.into_iter().rev().find(|v| v.is_node() || !v.text().trim().is_empty()).into_iter().collect(),
        "index" => {
            let n: i64 = arg.trim().parse().unwrap_or(0);
            let i = if n < 0 { cur.len() as i64 + n } else { n };
            if i >= 0 { cur.into_iter().nth(i as usize).into_iter().collect() } else { vec![] }
        }
        "slice" => {
            let (a, b) = arg.split_once(',').unwrap_or((arg, ""));
            let a: usize = a.trim().parse().unwrap_or(0);
            let b: usize = b.trim().parse().unwrap_or(usize::MAX);
            cur.into_iter().skip(a).take(b.saturating_sub(a)).collect()
        }
        "reverse" => { let mut c = cur; c.reverse(); c }
        "unique" => {
            let mut seen = HashSet::new();
            cur.into_iter().filter(|v| seen.insert(v.text())).collect()
        }
        "split" => {
            let sep = if arg.is_empty() { "," } else { arg };
            strings(cur, &|s| s.split(sep).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
        }
        "join" => {
            let t: Vec<String> = cur.iter().map(V::text).filter(|s| !s.trim().is_empty()).collect();
            if t.is_empty() { vec![] } else { vec![V::S(t.join(arg))] }
        }
        "prefix" => strings(cur, &|s| vec![format!("{arg}{s}")]),
        "suffix" => strings(cur, &|s| vec![format!("{s}{arg}")]),
        "default" => {
            if cur.iter().any(|v| v.is_node() || !v.text().trim().is_empty()) { cur } else { vec![V::S(fill(arg, cx.vars))] }
        }
        "const" => vec![V::S(fill(arg, cx.vars))],
        "tpl" => cur.into_iter().map(|v| V::S(tpl(arg, &v, cx))).collect(),
        "num" => strings(cur, &|s| parse_num(&s).map(|n| vec![fmt_num(n)]).unwrap_or_default()),
        "date" => strings(cur, &|s| parse_date(&s, if arg.is_empty() { None } else { Some(arg) }).map(|d| vec![d.to_string()]).unwrap_or_default()),
        "status" => {
            let t: Vec<String> = cur.iter().map(V::text).collect();
            t.iter().find_map(|s| map_status(s)).map(|s| vec![V::S(s.to_string())]).unwrap_or_default()
        }
        "b64" => strings(cur, &|s| {
            use base64::Engine;
            let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
            base64::engine::general_purpose::STANDARD.decode(clean.as_bytes())
                .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(clean.as_bytes()))
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(clean.trim_end_matches('=').as_bytes()))
                .map(|b| vec![String::from_utf8_lossy(&b).into_owned()]).unwrap_or_default()
        }),
        "urldecode" => strings(cur, &|s| vec![crate::reader::percent_decode(&s.replace('+', " "))]),
        "unescape" => strings(cur, &|s| vec![Html::parse_fragment(&s).root_element().text().collect::<String>()]),
        "count" => vec![V::S(cur.len().to_string())],
        _ => cur,
    }
}

/// "https://x/{$.id}/{$.cover.file}.jpg" — {$…} is read from the current value, {name} from the variables.
fn tpl(t: &str, v: &V, cx: &Cx) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\{(\$[^{}]*|\.)\}").unwrap());
    let out = re.replace_all(t, |c: &regex::Captures| {
        let p = &c[1];
        if p == "." { return v.text(); }
        match v {
            V::J(j) => jpath(j, p).first().map(|x| jstr(x)).unwrap_or_default(),
            V::O(j) => jpath(j, p).first().map(|x| jstr(x)).unwrap_or_default(),
            other => serde_json::from_str::<Value>(&other.text()).ok().and_then(|j| jpath(&j, p).first().map(|x| jstr(x))).unwrap_or_default(),
        }
    });
    fill(&out, cx.vars)
}

fn origin_of(url: &str) -> String {
    reqwest::Url::parse(url).map(|u| u.origin().ascii_serialization()).unwrap_or_default()
}

pub fn absolute(base: &str, href: &str) -> String {
    let h = href.trim();
    if h.is_empty() || h.starts_with("data:") { return h.to_string(); }
    if h.starts_with("//") { return format!("https:{h}"); }
    reqwest::Url::parse(base).and_then(|b| b.join(h)).map(|u| u.to_string()).unwrap_or_else(|_| h.to_string())
}

/// A small JSON path: $.a.b, [0], [-1], [*], .*, ..name, ['key'], [?key=value], [?key!=value], [?key].
pub fn jpath<'a>(root: &'a Value, path: &str) -> Vec<&'a Value> {
    let p = path.trim();
    let p = p.strip_prefix('$').unwrap_or(p);
    let b = p.as_bytes();
    let mut cur: Vec<&Value> = vec![root];
    let mut i = 0;
    let read_name = |i: usize| -> (String, usize) {
        let mut j = i;
        while j < b.len() && b[j] != b'.' && b[j] != b'[' { j += 1; }
        (p[i..j].to_string(), j)
    };
    let children = |cur: Vec<&'a Value>| -> Vec<&'a Value> {
        cur.into_iter().flat_map(|x| match x {
            Value::Array(a) => a.iter().collect::<Vec<_>>(),
            Value::Object(o) => o.values().collect(),
            _ => vec![],
        }).collect()
    };
    fn descend<'b>(v: &'b Value, name: &str, out: &mut Vec<&'b Value>) {
        match v {
            Value::Object(o) => {
                if let Some(x) = o.get(name) { out.push(x); }
                for c in o.values() { descend(c, name, out); }
            }
            Value::Array(a) => for c in a { descend(c, name, out); },
            _ => {}
        }
    }
    while i < b.len() {
        match b[i] {
            b'.' if i + 1 < b.len() && b[i + 1] == b'.' => {
                let (name, j) = read_name(i + 2);
                i = j;
                let mut out = vec![];
                for x in cur { descend(x, &name, &mut out); }
                cur = out;
            }
            b'.' => {
                let (name, j) = read_name(i + 1);
                i = j;
                if name == "*" { cur = children(cur); } else if !name.is_empty() { cur = cur.into_iter().filter_map(|x| x.get(name.as_str())).collect(); }
            }
            b'[' => {
                // find the closing bracket (quotes may hold brackets)
                let mut j = i + 1;
                let mut q: Option<u8> = None;
                while j < b.len() {
                    match (q, b[j]) {
                        (None, b'\'' | b'"') => q = Some(b[j]),
                        (Some(c), x) if x == c => q = None,
                        (None, b']') => break,
                        _ => {}
                    }
                    j += 1;
                }
                let inner = p[i + 1..j.min(p.len())].trim().to_string();
                i = (j + 1).min(b.len());
                if inner == "*" {
                    cur = children(cur);
                } else if let Some(cond) = inner.strip_prefix('?') {
                    let cond = cond.trim().trim_start_matches('(').trim_end_matches(')').trim_start_matches("@.");
                    let (key, op, val) = if let Some((k, v)) = cond.split_once("!=") { (k, "!=", Some(v)) }
                        else if let Some((k, v)) = cond.split_once("==") { (k, "=", Some(v)) }
                        else if let Some((k, v)) = cond.split_once('=') { (k, "=", Some(v)) }
                        else { (cond, "?", None) };
                    let key = key.trim().trim_start_matches("@.").to_string();
                    let val = val.map(|v| v.trim().trim_matches(['\'', '"']).to_string());
                    cur = children(cur).into_iter().filter(|x| {
                        let got = jpath(x, &format!("$.{key}"));
                        match (op, &val) {
                            ("?", _) => got.first().is_some_and(|g| !g.is_null() && *g != &Value::Bool(false)),
                            ("=", Some(v)) => got.iter().any(|g| jstr(g) == *v),
                            ("!=", Some(v)) => !got.iter().any(|g| jstr(g) == *v),
                            _ => false,
                        }
                    }).collect();
                } else if (inner.starts_with('\'') || inner.starts_with('"')) && inner.len() >= 2 {
                    let k = inner[1..].strip_suffix(['\'', '"']).unwrap_or(&inner[1..]);
                    cur = cur.into_iter().filter_map(|x| x.get(k)).collect();
                } else if let Ok(n) = inner.parse::<i64>() {
                    cur = cur.into_iter().filter_map(|x| {
                        let a = x.as_array()?;
                        let idx = if n < 0 { a.len() as i64 + n } else { n };
                        if idx < 0 { None } else { a.get(idx as usize) }
                    }).collect();
                } else if let Some((a, z)) = inner.split_once(':') {
                    let a: i64 = a.trim().parse().unwrap_or(0);
                    cur = cur.into_iter().flat_map(|x| {
                        let arr = x.as_array().map(|v| v.as_slice()).unwrap_or(&[]);
                        let len = arr.len() as i64;
                        let s = if a < 0 { (len + a).max(0) } else { a.min(len) } as usize;
                        let e = z.trim().parse::<i64>().map(|e| if e < 0 { (len + e).max(0) } else { e.min(len) } as usize).unwrap_or(arr.len());
                        arr[s.min(e)..e].iter().collect::<Vec<_>>()
                    }).collect();
                } else {
                    cur = cur.into_iter().filter_map(|x| x.get(inner.as_str())).collect();
                }
            }
            _ => {
                let (name, j) = read_name(i);
                i = j.max(i + 1);
                if name == "*" { cur = children(cur); } else if !name.is_empty() { cur = cur.into_iter().filter_map(|x| x.get(name.as_str())).collect(); }
            }
        }
    }
    cur
}

pub fn parse_num(s: &str) -> Option<f64> {
    static KEY: OnceLock<Regex> = OnceLock::new();
    static ANY: OnceLock<Regex> = OnceLock::new();
    let key = KEY.get_or_init(|| Regex::new(r"(?i)(?:chapter|chapitre|capitulo|capítulo|chap|ch|episode|ep|#)\.?\s*(\d+(?:[.,]\d+)?)").unwrap());
    let any = ANY.get_or_init(|| Regex::new(r"(\d+(?:\.\d+)?)").unwrap());
    let m = key.captures(s).and_then(|c| c.get(1)).or_else(|| any.captures(s).and_then(|c| c.get(1)))?;
    m.as_str().replace(',', ".").parse().ok()
}

fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 { format!("{}", n as i64) } else { let s = format!("{n:.3}"); s.trim_end_matches('0').trim_end_matches('.').to_string() }
}

/// Dates as sites write them: "2 hours ago", "Yesterday", "January 5, 2024", "05/01/2024", ISO, or a timestamp.
pub fn parse_date(s: &str, fmt: Option<&str>) -> Option<i64> {
    use chrono::{NaiveDate, NaiveDateTime, TimeZone, Utc};
    let t = s.trim();
    if t.is_empty() { return None; }
    let now = crate::db::now();
    let digits = t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.matches('.').count() <= 1;
    // 2024.03.05 / 2024-03-05 / 2024/3/5
    static YMD: OnceLock<Regex> = OnceLock::new();
    if let Some(c) = YMD.get_or_init(|| Regex::new(r"^(\d{4})[./-](\d{1,2})[./-](\d{1,2})$").unwrap()).captures(t) {
        if let Some(d) = NaiveDate::from_ymd_opt(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?) { return d.and_hms_opt(0, 0, 0).map(|x| Utc.from_utc_datetime(&x).timestamp()); }
    }
    match fmt {
        Some("ms") => return t.parse::<f64>().ok().map(|x| (x / 1000.0) as i64),
        Some("s") => return t.parse::<f64>().ok().map(|x| x as i64),
        Some(f) => {
            if let Ok(d) = NaiveDateTime::parse_from_str(t, f) { return Some(Utc.from_utc_datetime(&d).timestamp()); }
            if let Ok(d) = NaiveDate::parse_from_str(t, f) { return d.and_hms_opt(0, 0, 0).map(|x| Utc.from_utc_datetime(&x).timestamp()); }
        }
        None => {}
    }
    if digits {
        let n = t.parse::<f64>().ok()? as i64;
        return Some(if n > 100_000_000_000 { n / 1000 } else { n });
    }
    let low = t.to_lowercase();
    if low.contains("just now") || low == "now" || low.starts_with("today") || low.starts_with("hoy") || low.starts_with("hoje") || low.contains("new") && low.len() < 6 { return Some(now); }
    if low.starts_with("yesterday") || low.starts_with("ayer") || low.starts_with("ontem") { return Some(now - 86_400); }
    static REL: OnceLock<Regex> = OnceLock::new();
    let rel = REL.get_or_init(|| Regex::new(r"(?i)\b(\d+|an?|one)\s*(seconds?|secs?|s|minutes?|mins?|m|hours?|hrs?|h|days?|d|weeks?|wks?|w|months?|mos?|years?|yrs?|y)\b").unwrap());
    if low.contains("ago") || low.contains("hace") || low.contains("há") || low.ends_with(" ago") {
        if let Some(c) = rel.captures(&low) {
            let n: i64 = c[1].parse().unwrap_or(1);
            let u = &c[2];
            let secs = match u.chars().next().unwrap_or('d') {
                's' => 1,
                'm' if u.starts_with("mo") => 30 * 86_400,
                'm' => 60,
                'h' => 3600,
                'd' => 86_400,
                'w' => 7 * 86_400,
                'y' => 365 * 86_400,
                _ => 86_400,
            };
            return Some(now - n * secs);
        }
    }
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(t) { return Some(d.timestamp()); }
    if let Ok(d) = chrono::DateTime::parse_from_rfc2822(t) { return Some(d.timestamp()); }
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(t, f) { return Some(Utc.from_utc_datetime(&d).timestamp()); }
    }
    // tidy: "Jan. 5th, 2024" → "Jan 5 2024"
    static ORD: OnceLock<Regex> = OnceLock::new();
    let ord = ORD.get_or_init(|| Regex::new(r"(\d)(st|nd|rd|th)\b").unwrap());
    let c = ord.replace_all(t, "$1").replace(['.', ','], " ").replace(" - ", " ");
    let c = norm(&c);
    for f in ["%B %d %Y", "%b %d %Y", "%d %B %Y", "%d %b %Y", "%Y %B %d", "%m/%d/%Y", "%d/%m/%Y", "%Y/%m/%d", "%Y-%m-%d", "%d-%m-%Y", "%m-%d-%Y", "%m/%d/%y", "%d/%m/%y", "%b %d %y", "%d %m %Y", "%Y %m %d"] {
        if let Ok(d) = NaiveDate::parse_from_str(&c, f) { return d.and_hms_opt(0, 0, 0).map(|x| Utc.from_utc_datetime(&x).timestamp()); }
    }
    // a date inside other text, e.g. "Released: 2024-01-05"
    static ISO: OnceLock<Regex> = OnceLock::new();
    let iso = ISO.get_or_init(|| Regex::new(r"(\d{4})-(\d{2})-(\d{2})").unwrap());
    if let Some(m) = iso.find(t) { if let Ok(d) = NaiveDate::parse_from_str(m.as_str(), "%Y-%m-%d") { return d.and_hms_opt(0, 0, 0).map(|x| Utc.from_utc_datetime(&x).timestamp()); } }
    None
}

pub fn map_status(s: &str) -> Option<&'static str> {
    let l = s.to_lowercase();
    static END: OnceLock<Regex> = OnceLock::new();
    let end = END.get_or_init(|| Regex::new(r"\b(end|ended|fin)\b").unwrap());
    let has = |w: &[&str]| w.iter().any(|x| l.contains(x));
    if has(&["cancel", "dropped", "discontinued", "abandon", "annulé", "cancelado"]) { return Some("Cancelled"); }
    if has(&["hiatus", "on hold", "on-hold", "paused", "pausado", "en pause"]) { return Some("On hiatus"); }
    if has(&["complete", "completed", "finished", "concluído", "concluido", "completado", "finalizado", "terminé", "achevé", "完结", "tamamlandı"]) || end.is_match(&l) { return Some("Completed"); }
    if has(&["ongoing", "on going", "on-going", "updating", "publishing", "releasing", "en curso", "em andamento", "en cours", "in corso", "连载", "devam ediyor", "em lançamento", "emision", "emisión", "up every", "every "]) { return Some("Ongoing"); }
    None
}

fn first_text(v: &[V]) -> String {
    v.iter().map(V::text).map(|s| s.trim().to_string()).find(|s| !s.is_empty()).unwrap_or_default()
}

fn all_text(v: &[V]) -> Vec<String> {
    let mut seen = HashSet::new();
    v.iter().map(V::text).map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && seen.insert(s.clone())).collect()
}

fn truthy(v: &[V]) -> bool {
    v.iter().any(|x| x.is_node() || { let t = x.text(); let t = t.trim(); !t.is_empty() && t != "false" && t != "0" && t != "null" })
}

enum Doc {
    H(Html),
    J(Value),
    T(String),
}

fn make_doc(body: &str, kind: &str, extract: Option<&Value>, url: &str, vars: &HashMap<String, String>) -> Doc {
    let body = match extract.filter(|e| !e.is_null()) {
        Some(ex) => {
            let cx = Cx { url, vars };
            first_text(&eval(ex, &[V::S(body.to_string())], &cx))
        }
        None => body.to_string(),
    };
    let t = body.trim_start();
    match kind {
        "json" => Doc::J(serde_json::from_str(t).unwrap_or(Value::Null)),
        "text" => Doc::T(body),
        "html" => Doc::H(Html::parse_document(&body)),
        _ if t.starts_with('{') || t.starts_with('[') => match serde_json::from_str(t) {
            Ok(j) => Doc::J(j),
            Err(_) => Doc::H(Html::parse_document(&body)),
        },
        _ => Doc::H(Html::parse_document(&body)),
    }
}

impl Doc {
    fn root(&self) -> V<'_> {
        match self {
            Doc::H(h) => V::E(h.root_element()),
            Doc::J(j) => V::J(j),
            Doc::T(s) => V::S(s.clone()),
        }
    }
}

// ======================= what sources give back =======================

#[derive(Clone, Debug, Serialize, Default)]
pub struct Card {
    pub url: String,
    pub title: String,
    pub cover: String,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Info {
    pub title: String,
    pub author: String,
    pub artist: String,
    pub description: String,
    pub genres: Vec<String>,
    pub status: String,
    pub cover: String,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Chap {
    pub url: String,
    pub name: String,
    pub number: Option<f64>,
    pub date: i64,
    pub scanlator: String,
}

fn base_vars(src: &Src) -> HashMap<String, String> {
    let mut v = HashMap::new();
    if let Some(o) = src.def.get("vars").and_then(Value::as_object) {
        for (k, x) in o { if let Some(s) = x.as_str() { v.insert(k.clone(), s.to_string()); } }
    }
    v.insert("base".into(), src.base.clone());
    v.insert("host".into(), host_of(&src.base));
    v.insert("lang".into(), src.lang.clone());
    use chrono::Datelike;
    let wd = chrono::Utc::now().weekday();
    v.insert("weekday".into(), ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"][wd.num_days_from_monday() as usize].into());
    v.insert("year".into(), chrono::Utc::now().year().to_string());
    v
}

fn url_vars(src: &Src, url: &str, d: &Value) -> HashMap<String, String> {
    let mut v = base_vars(src);
    v.insert("url".into(), url.to_string());
    v.insert("url_slash".into(), if url.ends_with('/') { url.to_string() } else { format!("{url}/") });
    let path = reqwest::Url::parse(url).map(|u| { let mut p = u.path().to_string(); if let Some(q) = u.query() { p.push('?'); p.push_str(q); } p }).unwrap_or_else(|_| url.to_string());
    v.insert("path".into(), path);
    if let Some(o) = d.get("vars").and_then(Value::as_object) {
        let fixed = v.clone();
        let cx = Cx { url, vars: &fixed };
        for (k, f) in o {
            let r = first_text(&eval(f, &[V::S(url.to_string())], &cx));
            v.insert(k.clone(), r);
        }
    }
    v
}

fn make_req(src: &Src, d: &Value, vars: &HashMap<String, String>, page: u32, default_url: &str) -> Option<Req> {
    let url_t = match d.get("url") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a.get(page.saturating_sub(1) as usize)?.as_str()?.to_string(),
        _ => default_url.to_string(),
    };
    let mut url = fill(&url_t, vars);
    if url.is_empty() { return None; }
    if !url.starts_with("http://") && !url.starts_with("https://") { url = absolute(&format!("{}/", src.base), &url); }
    let method = d["method"].as_str().unwrap_or("GET").to_uppercase();
    let (mut body, mut ctype) = (None, None);
    if let Some(form) = d.get("form").and_then(Value::as_object) {
        let parts: Vec<String> = form.iter().map(|(k, v)| format!("{}={}", crate::jobs::urlenc(k), crate::jobs::urlenc(&fill(&jstr(v), vars)))).collect();
        body = Some(parts.join("&"));
        ctype = Some("application/x-www-form-urlencoded; charset=UTF-8".to_string());
    } else if let Some(b) = d.get("body").and_then(Value::as_str) {
        let b = fill(b, vars);
        if b.trim_start().starts_with(['{', '[']) { ctype = Some("application/json".into()); }
        body = Some(b);
    } else if method == "POST" {
        body = Some(String::new());
    }
    let mut headers = vec![];
    for h in [src.def.get("headers"), d.get("headers")].into_iter().flatten() {
        if let Some(o) = h.as_object() {
            for (k, v) in o {
                headers.retain(|(a, _): &(String, String)| !a.eq_ignore_ascii_case(k));
                headers.push((k.clone(), fill(&jstr(v), vars)));
            }
        }
    }
    Some(Req { method, url, body, ctype, headers, kind: d["type"].as_str().unwrap_or("auto").to_string() })
}

fn parse_cards(body: &str, final_url: &str, d: &Value, vars: &HashMap<String, String>, kind: &str) -> (Vec<Card>, bool) {
    let doc = make_doc(body, kind, d.get("extract"), final_url, vars);
    let cx = Cx { url: final_url, vars };
    let root = doc.root();
    let nodes = eval(&d["list"], std::slice::from_ref(&root), &cx);
    let item = &d["item"];
    let mut seen = HashSet::new();
    let mut out = vec![];
    for n in nodes {
        let one = [n];
        let url = absolute(final_url, &first_text(&eval(&item["url"], &one, &cx)));
        if url.is_empty() || !seen.insert(url.clone()) { continue; }
        let mut title = first_text(&eval(&item["title"], &one, &cx));
        if title.is_empty() { title = url.trim_end_matches('/').rsplit('/').next().unwrap_or("").replace(['-', '_'], " "); }
        let cover = absolute(final_url, &first_text(&eval(&item["cover"], &one, &cx)));
        out.push(Card { url, title, cover });
    }
    let has_next = match d.get("next") {
        Some(n) if !n.is_null() => truthy(&eval(n, &[root], &cx)),
        _ => d["per_page"].as_u64().is_some_and(|p| out.len() as u64 >= p && p > 0),
    };
    (out, has_next)
}

fn clean_people(v: Vec<String>) -> String {
    let skip = ["updating", "n/a", "-", "unknown", "none", "?"];
    let mut out: Vec<String> = vec![];
    for s in v {
        for part in s.split([',', '\n']) {
            let p = part.trim().trim_start_matches(':').trim();
            if p.is_empty() || skip.contains(&p.to_lowercase().as_str()) || out.iter().any(|x| x.eq_ignore_ascii_case(p)) { continue; }
            out.push(p.to_string());
        }
    }
    out.join(", ")
}

fn parse_info(body: &str, final_url: &str, d: &Value, vars: &HashMap<String, String>, kind: &str) -> Info {
    let doc = make_doc(body, kind, d.get("extract"), final_url, vars);
    let cx = Cx { url: final_url, vars };
    let root = [doc.root()];
    let f = |k: &str| eval(&d[k], &root, &cx);
    let status_v = f("status");
    let status = all_text(&status_v).iter().find_map(|s| map_status(s)).map(str::to_string)
        .unwrap_or_else(|| first_text(&status_v).chars().take(30).collect());
    let mut seen_d = HashSet::new();
    let desc = f("description").iter().map(V::paras).filter(|s| !s.trim().is_empty() && seen_d.insert(s.clone())).collect::<Vec<_>>().join("\n\n");
    let mut genres: Vec<String> = vec![];
    for g in all_text(&f("genres")) {
        for p in g.split(',') { let p = p.trim(); if !p.is_empty() && !genres.iter().any(|x| x.eq_ignore_ascii_case(p)) { genres.push(p.to_string()); } }
    }
    Info {
        title: first_text(&f("title")),
        author: clean_people(all_text(&f("author"))),
        artist: clean_people(all_text(&f("artist"))),
        description: desc.chars().take(6000).collect(),
        genres,
        status,
        cover: absolute(final_url, &first_text(&f("cover"))),
    }
}

fn parse_chapters(body: &str, final_url: &str, d: &Value, vars: &HashMap<String, String>, kind: &str) -> (Vec<Chap>, Option<String>) {
    let doc = make_doc(body, kind, d.get("extract"), final_url, vars);
    let cx = Cx { url: final_url, vars };
    let root = doc.root();
    let nodes = eval(&d["list"], std::slice::from_ref(&root), &cx);
    let item = &d["item"];
    let mut out = vec![];
    for n in nodes {
        let one = [n];
        let url = absolute(final_url, &first_text(&eval(&item["url"], &one, &cx)));
        if url.is_empty() || url.starts_with("javascript:") || url == final_url && !item.get("url").is_some_and(|u| u.as_str() == Some("=")) { continue; }
        let name = first_text(&eval(&item["name"], &one, &cx));
        let number = item.get("number").filter(|x| !x.is_null()).map(|f| first_text(&eval(f, &one, &cx))).and_then(|s| s.parse::<f64>().ok().or_else(|| parse_num(&s)));
        let date_raw = first_text(&eval(&item["date"], &one, &cx));
        let date_fmt = d.get("date_format").and_then(Value::as_str);
        let date = parse_date(&date_raw, date_fmt).unwrap_or(0);
        let scanlator = first_text(&eval(&item["scanlator"], &one, &cx));
        out.push(Chap { name: if name.is_empty() { "Chapter".into() } else { name }, url, number, date, scanlator });
    }
    let next = d.get("next").filter(|n| !n.is_null()).map(|n| first_text(&eval(n, &[root], &cx))).filter(|s| !s.is_empty()).map(|s| absolute(final_url, &s));
    (out, next)
}

fn parse_pages(body: &str, final_url: &str, d: &Value, vars: &HashMap<String, String>, kind: &str) -> (Vec<String>, Option<String>) {
    let doc = make_doc(body, kind, d.get("extract"), final_url, vars);
    let cx = Cx { url: final_url, vars };
    let root = doc.root();
    let mut imgs: Vec<String> = vec![];
    if let Some(list) = d.get("list").filter(|x| !x.is_null()) {
        for n in eval(list, std::slice::from_ref(&root), &cx) {
            let one = [n.clone()];
            let u = match d.get("image") { Some(f) if !f.is_null() => first_text(&eval(f, &one, &cx)), _ => match &n { V::E(e) => img_of(*e), o => o.text() } };
            if !u.is_empty() { imgs.push(u); }
        }
    } else if let Some(f) = d.get("images") {
        imgs = eval(f, std::slice::from_ref(&root), &cx).iter().map(V::text).collect();
    }
    let mut seen = HashSet::new();
    let imgs: Vec<String> = imgs.into_iter().map(|u| absolute(final_url, u.trim())).filter(|u| u.starts_with("http") && seen.insert(u.clone())).collect();
    let next = d.get("next").filter(|n| !n.is_null()).map(|n| first_text(&eval(n, &[root], &cx))).filter(|s| !s.is_empty()).map(|s| absolute(final_url, &s));
    (imgs, next)
}

fn page_vars(body: &str, final_url: &str, map: &Value, vars: &HashMap<String, String>) -> HashMap<String, String> {
    let doc = make_doc(body, "auto", None, final_url, vars);
    let cx = Cx { url: final_url, vars };
    let root = [doc.root()];
    let mut out = HashMap::new();
    if let Some(o) = map.as_object() {
        for (k, f) in o { out.insert(k.clone(), first_text(&eval(f, &root, &cx))); }
    }
    out
}

fn defs(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.iter().filter(|x| x.is_object()).cloned().collect(),
        Some(o @ Value::Object(_)) => vec![o.clone()],
        _ => vec![],
    }
}

// ======================= the operations =======================

/// One page of a source's Popular / Latest / Search list.
pub async fn browse(src: &Src, mode: &str, q: &str, page: u32) -> Result<(Vec<Card>, bool)> {
    let mode = if mode == "search" && q.trim().is_empty() { if src.has_popular { "popular" } else { "latest" } } else { mode };
    let d = src.def.get(mode).filter(|v| v.is_object()).cloned().ok_or_else(|| anyhow!(match mode {
        "latest" => "This source has no “Latest” list",
        "search" => "This source can't search",
        _ => "This source has no “Popular” list",
    }))?;
    let page = page.max(1);
    let mut vars = base_vars(src);
    let per = d["per_page"].as_u64().unwrap_or(20);
    vars.insert("q".into(), crate::jobs::urlenc(q.trim()));
    vars.insert("qraw".into(), q.trim().to_string());
    vars.insert("page".into(), page.to_string());
    vars.insert("page0".into(), (page - 1).to_string());
    vars.insert("per_page".into(), per.to_string());
    vars.insert("offset".into(), ((page as u64 - 1) * per).to_string());
    vars.insert("wppage".into(), if page > 1 { format!("page/{page}/") } else { String::new() });
    let Some(req) = make_req(src, &d, &vars, page, "") else { return Ok((vec![], false)) };
    let (fu, body) = fetch(src, &req).await?;
    let (cards, mut next) = parse_cards(&body, &fu, &d, &vars, &req.kind);
    if let Some(Value::Array(a)) = d.get("url") { next = next || (page as usize) < a.len(); }
    if cards.is_empty() { next = false; }
    Ok((cards, next))
}

/// A manga's own page: title, author, summary, genres, status, cover.
pub async fn details(src: &Src, url: &str) -> Result<Info> {
    let d = src.def.get("manga").cloned().unwrap_or(json!({}));
    let vars = url_vars(src, url, &d);
    let req = make_req(src, &d, &vars, 1, "{url}").ok_or_else(|| anyhow!("Bad manga address"))?;
    let (fu, body) = fetch(src, &req).await?;
    Ok(parse_info(&body, &fu, &d, &vars, &req.kind))
}

/// Every chapter, oldest first (reading order).
pub async fn chapters(src: &Src, url: &str) -> Result<Vec<Chap>> {
    let list = defs(src.def.get("chapters"));
    if list.is_empty() { bail!("This source has no chapter rules"); }
    let mut last_err = None;
    for d in &list {
        match chapters_one(src, url, d).await {
            Ok(v) if !v.is_empty() => return Ok(v),
            Ok(_) => {}
            Err(e) => last_err = Some(e),
        }
    }
    match last_err { Some(e) => Err(e), None => Ok(vec![]) }
}

async fn chapters_one(src: &Src, url: &str, d: &Value) -> Result<Vec<Chap>> {
    let mut vars = url_vars(src, url, d);
    if let Some(pv) = d.get("page_vars").filter(|v| v.is_object()) {
        let r = make_req(src, &json!({}), &vars, 1, "{url}").ok_or_else(|| anyhow!("Bad manga address"))?;
        let (fu, body) = fetch(src, &r).await?;
        let got = page_vars(&body, &fu, pv, &vars);
        if got.values().any(String::is_empty) { return Ok(vec![]); }
        vars.extend(got);
    }
    let per = d["per_page"].as_u64();
    let url_t = d["url"].as_str().unwrap_or("");
    let paged = per.is_some() && (url_t.contains("{page}") || url_t.contains("{offset}") || url_t.contains("{page0}"));
    let mut all: Vec<Chap> = vec![];
    let mut seen = HashSet::new();
    let mut page = 1u32;
    let mut req = {
        if paged { set_page(&mut vars, page, per.unwrap_or(20)); }
        make_req(src, d, &vars, 1, "{url}").ok_or_else(|| anyhow!("Bad manga address"))?
    };
    for _ in 0..300 {
        let (fu, body) = fetch(src, &req).await?;
        let (chs, next) = parse_chapters(&body, &fu, d, &vars, &req.kind);
        let got = chs.len();
        let before = all.len();
        for c in chs { if seen.insert(c.url.clone()) { all.push(c); } }
        if all.len() == before { break; }
        if paged {
            if (got as u64) < per.unwrap_or(20) { break; }
            page += 1;
            set_page(&mut vars, page, per.unwrap_or(20));
            match make_req(src, d, &vars, page, "{url}") { Some(r) => req = r, None => break }
        } else {
            match next {
                Some(n) if n != req.url => { req = Req { url: n, method: "GET".into(), body: None, ctype: None, ..req }; }
                _ => break,
            }
        }
    }
    if d["order"].as_str() != Some("asc") { all.reverse(); }
    // numbers: from the rule, else from the name; nothing found at all → 1, 2, 3…
    if d["numbers"].as_str() == Some("index") { for c in all.iter_mut() { c.number = None; } }
    else { for c in all.iter_mut() { if c.number.is_none() { c.number = parse_num(&c.name); } } }
    if all.iter().all(|c| c.number.is_none()) {
        for (i, c) in all.iter_mut().enumerate() { c.number = Some((i + 1) as f64); }
    }
    Ok(all)
}

fn set_page(vars: &mut HashMap<String, String>, page: u32, per: u64) {
    vars.insert("page".into(), page.to_string());
    vars.insert("page0".into(), (page - 1).to_string());
    vars.insert("per_page".into(), per.to_string());
    vars.insert("offset".into(), ((page as u64 - 1) * per).to_string());
}

/// The picture addresses of a chapter, in order.
pub async fn pages(src: &Src, chapter_url: &str) -> Result<Vec<String>> {
    let list = defs(src.def.get("pages"));
    let mut last_err = None;
    for d in &list {
        let vars = url_vars(src, chapter_url, d);
        let Some(mut req) = make_req(src, d, &vars, 1, "{url}") else { continue };
        let mut imgs: Vec<String> = vec![];
        let mut visited = HashSet::new();
        let mut ok = true;
        for _ in 0..400 {
            visited.insert(req.url.clone());
            let (fu, body) = match fetch(src, &req).await { Ok(x) => x, Err(e) => { last_err = Some(e); ok = false; break } };
            let (got, next) = parse_pages(&body, &fu, d, &vars, &req.kind);
            let before = imgs.len();
            for g in got { if !imgs.contains(&g) { imgs.push(g); } }
            match next {
                Some(n) if !visited.contains(&n) && imgs.len() > before => { req = Req { url: n, method: "GET".into(), body: None, ctype: None, ..req }; }
                _ => break,
            }
        }
        if ok && !imgs.is_empty() { return Ok(imgs); }
    }
    match last_err { Some(e) => Err(e), None => bail!("No pages were found in this chapter. It may be locked or need a login on the site") }
}

/// Headers pictures need (most sites refuse pictures without the right Referer).
pub fn image_headers(src: &Src, chapter_url: &str) -> Vec<(String, String)> {
    let mut vars = base_vars(src);
    vars.insert("url".into(), chapter_url.to_string());
    let h = src.def.get("image_headers").cloned().filter(|v| v.is_object()).unwrap_or(json!({ "Referer": "{base}/" }));
    let mut out: Vec<(String, String)> = vec![];
    if let Some(o) = src.def.get("headers").and_then(Value::as_object) {
        for (k, v) in o { out.push((k.clone(), fill(&jstr(v), &vars))); }
    }
    for (k, v) in h.as_object().into_iter().flatten() {
        out.retain(|(a, _)| !a.eq_ignore_ascii_case(k));
        out.push((k.clone(), fill(&jstr(v), &vars)));
    }
    out
}

pub fn sniff_mime(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xFF, 0xD8]) { Some("image/jpeg") }
    else if b.starts_with(&[0x89, b'P', b'N', b'G']) { Some("image/png") }
    else if b.starts_with(b"GIF8") { Some("image/gif") }
    else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" { Some("image/webp") }
    else if b.len() > 12 && &b[4..8] == b"ftyp" && (&b[8..12] == b"avif" || &b[8..12] == b"avis") { Some("image/avif") }
    else if b.starts_with(b"<svg") || b.starts_with(b"<?xml") { Some("image/svg+xml") }
    else { None }
}

pub fn ext_for(mime: &str) -> &'static str {
    match mime { "image/png" => "png", "image/gif" => "gif", "image/webp" => "webp", "image/avif" => "avif", _ => "jpg" }
}

/// Download one picture with the headers its site wants.
pub async fn fetch_image(headers: &[(String, String)], url: &str) -> Result<(Vec<u8>, String)> {
    let host = host_of(url);
    let mut h = reqwest::header::HeaderMap::new();
    let mut put = |k: &str, v: &str| {
        if let (Ok(k), Ok(v)) = (reqwest::header::HeaderName::from_bytes(k.as_bytes()), reqwest::header::HeaderValue::from_str(v)) { h.insert(k, v); }
    };
    put("Accept", "image/avif,image/webp,image/apng,image/*,*/*;q=0.8");
    let mut extra_cookie = String::new();
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("cookie") { extra_cookie = v.clone(); } else { put(k, v); }
    }
    let ck = cookie_header(&host, &extra_cookie);
    if !ck.is_empty() { put("Cookie", &ck); }
    if let Some((_, ua)) = passed_for(&host).filter(|x| !x.1.is_empty()) { put("User-Agent", &ua); }
    let mut last = None;
    for attempt in 0..3 {
        if attempt > 0 { tokio::time::sleep(Duration::from_millis(700 * attempt)).await; }
        match client().get(url).headers(h.clone()).timeout(Duration::from_secs(60)).send().await {
            Ok(res) if res.status().is_success() => {
                let ct = res.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                let b = crate::again::UpTo::up_to(res, 120 << 20).await?;
                let mime = sniff_mime(&b).map(str::to_string).unwrap_or(ct);
                if !mime.starts_with("image/") { bail!("{host} sent something that isn't a picture"); }
                return Ok((b, mime));
            }
            Ok(res) => {
                let s = res.status();
                last = Some(anyhow!("{host} refused the picture ({s})"));
                if s.as_u16() == 404 || s.as_u16() == 403 { break; }
            }
            Err(e) => last = Some(anyhow!("Couldn't reach {host}: {}", short_err(&e))),
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("Couldn't get the picture")))
}

// ======================= adding a site by its address =======================

#[derive(Serialize, Debug, Clone)]
pub struct Detected {
    pub template: String,
    pub layout: String,
    pub base: String,
    pub name: String,
    pub icon: String,
    pub vars: Map<String, Value>,
}

/// Look at a site's home page and recognise its layout.
pub async fn detect(url: &str) -> Result<Detected> {
    let mut url = url.trim().to_string();
    if !url.starts_with("http") { url = format!("https://{url}"); }
    let u = reqwest::Url::parse(&url).map_err(|_| anyhow!("That doesn't look like a web address"))?;
    let home = u.origin().ascii_serialization();
    let probe = Src { id: format!("probe-{}", site_id(&home)), name: String::new(), lang: "en".into(), base: home.clone(), nsfw: false, version: 1, origin: String::new(), template: String::new(), reading: String::new(), icon: String::new(), has_latest: false, has_search: false, has_popular: false, def: json!({}) };
    let req = Req { method: "GET".into(), url: format!("{home}/"), body: None, ctype: None, headers: vec![], kind: "html".into() };
    let (fu, body) = fetch(&probe, &req).await?;
    let base = reqwest::Url::parse(&fu).ok().map(|u| u.origin().ascii_serialization()).unwrap_or(home);
    recognise(&body, &base)?.ok_or_else(|| anyhow!("Lumen doesn't recognise how this site is built yet. You can still paste links to manga pages from it"))
}

pub fn recognise(body: &str, base: &str) -> Result<Option<Detected>> {
    let low = body.to_lowercase();
    let doc = Html::parse_document(body);
    let pick = |sel: &str, attr: &str| -> String {
        sel_cached(sel).and_then(|s| doc.select(&s).next()).map(|e| if attr == "text" { norm(&e.text().collect::<String>()) } else { e.value().attr(attr).unwrap_or("").to_string() }).unwrap_or_default()
    };
    let mut name = pick("meta[property='og:site_name']", "content");
    if name.is_empty() {
        let t = pick("title", "text");
        name = t.split(['|', '–', '—']).next().unwrap_or(&t).split(" - ").next().unwrap_or("").trim().to_string();
    }
    if name.is_empty() { name = host_of(base); }
    let icon = absolute(&format!("{base}/"), &{ let i = pick("link[rel~='icon']", "href"); if i.is_empty() { "/favicon.ico".to_string() } else { i } });
    let template = if low.contains("wp-manga") || low.contains("/themes/madara") || low.contains("madara-core") || low.contains("manga_get_chapters") {
        "madara"
    } else if low.contains("/themes/mangareader") || low.contains("ts_reader") || (low.contains("class=\"bsx\"") && low.contains("listupd")) || low.contains("mangathemesia") {
        "mangathemesia"
    } else if low.contains("foolslide") || (low.contains("/directory/") && low.contains("class=\"group\"")) {
        "foolslide"
    } else if low.contains("latest-release") && (low.contains("/uploads/manga/") || low.contains("manga-item") || low.contains("advanced-search")) {
        "mmrcms"
    } else {
        return Ok(None);
    };
    if template == "foolslide" {
        // FoOlSlide often lives in a folder (https://site/slide/directory/): that folder is {dir}.
        let re = Regex::new(&format!(r#"{}(/[A-Za-z0-9_-]+)?/(?:directory|latest)/"#, regex::escape(base))).unwrap();
        let dir = re.captures(body).and_then(|c| c.get(1)).map(|m| m.as_str().to_string()).unwrap_or_default();
        let mut vars = Map::new();
        vars.insert("dir".into(), json!(dir));
        let layout = template_names().into_iter().find(|t| t.0 == template).map(|t| t.1.to_string()).unwrap_or_default();
        return Ok(Some(Detected { template: template.into(), layout, base: base.to_string(), name, icon, vars }));
    }
    // Which folder holds the series (manga/, series/, comic/…)? The most linked one wins.
    let mut counts: HashMap<String, usize> = HashMap::new();
    if let Some(s) = sel_cached("a[href]") {
        let re = Regex::new(&format!(r"^{}/([a-z0-9-]+)/[^/?#]+/?$", regex::escape(base))).unwrap();
        for a in doc.select(&s) {
            let h = absolute(&format!("{base}/"), a.value().attr("href").unwrap_or(""));
            if let Some(c) = re.captures(&h) {
                let dir = c[1].to_string();
                if ["manga", "series", "comic", "comics", "webtoon", "webtoons", "manhwa", "manhua", "title", "read", "komik", "manga-list", "serie", "obra", "titles", "novel"].contains(&dir.as_str()) {
                    *counts.entry(dir).or_default() += 1;
                }
            }
        }
    }
    let dir = counts.into_iter().max_by_key(|x| x.1).map(|x| x.0).unwrap_or_else(|| "manga".into());
    let mut vars = Map::new();
    vars.insert("dir".into(), json!(dir));
    let layout = template_names().into_iter().find(|t| t.0 == template).map(|t| t.1.to_string()).unwrap_or_default();
    Ok(Some(Detected { template: template.into(), layout, base: base.to_string(), name, icon, vars }))
}

/// The rule file for a recognised site.
pub fn site_def(d: &Detected) -> Value {
    json!({ "lumen": 1, "id": site_id(&d.base), "name": d.name, "base": d.base, "template": d.template, "icon": d.icon, "vars": d.vars, "lang": "en", "version": 1 })
}

/// A quick look at whether a rule file is usable (and every selector and pattern in it is valid).
pub fn check(def: &Value) -> Result<()> {
    let s = build(def, "check")?;
    if !s.has_popular && !s.has_latest && !s.has_search { bail!("The source has no lists (popular, latest or search)"); }
    fn walk(v: &Value, errs: &mut Vec<String>) {
        match v {
            Value::String(s) => {
                if let Some(c) = s.strip_prefix("css:") { if Selector::parse(c).is_err() { errs.push(format!("bad selector: {c}")); } }
                if let Some(r) = s.strip_prefix("regex:").or_else(|| s.strip_prefix("match:")).or_else(|| s.strip_prefix("nomatch:")) { if Regex::new(r).is_err() { errs.push(format!("bad pattern: {r}")); } }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, errs)),
            Value::Object(o) => o.values().for_each(|x| walk(x, errs)),
            _ => {}
        }
    }
    let mut errs = vec![];
    walk(&s.def, &mut errs);
    if let Some(e) = errs.first() { bail!("{e}"); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(def: Value) -> Src { build(&def, "test").unwrap() }

    #[test]
    fn json_paths() {
        let v: Value = serde_json::from_str(r#"{"data":[{"id":"a","rel":[{"type":"cover","f":"x.jpg"},{"type":"author","name":"Ann"}]},{"id":"b","rel":[]}],"total":2}"#).unwrap();
        assert_eq!(jpath(&v, "$.data[*].id").len(), 2);
        assert_eq!(jstr(jpath(&v, "$.data[0].rel[?type=cover].f")[0]), "x.jpg");
        assert_eq!(jstr(jpath(&v, "$.data[-1].id")[0]), "b");
        assert_eq!(jpath(&v, "$..name").len(), 1);
        assert_eq!(jstr(jpath(&v, "$['total']")[0]), "2");
    }

    #[test]
    fn whose_cookies() {
        for (a, b, same) in [("img.one.com", "www.one.com", true), ("one.com", "img.one.com", true), ("one.co.uk", "two.co.uk", false), ("img.one.co.uk", "one.co.uk", true), ("one.github.io", "two.github.io", false), ("192.168.1.5", "10.0.1.5", false), ("one.com.br", "two.com.br", false), ("a.one.to", "b.one.to", true), ("one.to", "two.to", false)] {
            assert_eq!(site_of(a) == site_of(b), same, "{a} and {b}");
        }
    }
    #[test]
    fn dates_and_numbers() {
        let now = crate::db::now();
        assert!((parse_date("2 hours ago", None).unwrap() - (now - 7200)).abs() < 5);
        assert!(parse_date("January 5, 2024", None).is_some());
        assert_eq!(parse_date("2024-01-05", None), parse_date("Jan 5th, 2024", None));
        assert_eq!(parse_date("1700000000000", None), Some(1_700_000_000));
        assert_eq!(parse_num("Vol.2 Chapter 15.5 - The end"), Some(15.5));
        assert_eq!(parse_num("Episode 3"), Some(3.0));
        assert_eq!(map_status("OnGoing"), Some("Ongoing"));
        assert_eq!(map_status("Completed"), Some("Completed"));
        assert_eq!(map_status("Legend of the weekend"), None);
    }

    #[test]
    fn madara_like_page() {
        let s = src(json!({"base": "https://example.test", "template": "madara", "name": "Ex"}));
        let list = r#"<html><body><div class="page-item-detail"><div class="item-thumb"><a href="https://example.test/manga/one/"><img data-src="https://example.test/c1.jpg" src="data:image/gif;base64,R0"></a></div><div class="post-title"><h3><a href="https://example.test/manga/one/">One Story</a></h3></div></div>
            <div class="page-item-detail"><div class="post-title"><h3><a href="/manga/two/">Two</a></h3></div><img srcset="/a-110.jpg 110w, /a-350.jpg 350w"></div><div class="nav-previous"><a href="/page/2">Older</a></div></body></html>"#;
        let d = s.def["popular"].clone();
        let (cards, next) = parse_cards(list, "https://example.test/manga/", &d, &base_vars(&s), "auto");
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].title, "One Story");
        assert_eq!(cards[0].cover, "https://example.test/c1.jpg");
        assert_eq!(cards[1].url, "https://example.test/manga/two/");
        assert_eq!(cards[1].cover, "https://example.test/a-350.jpg");
        assert!(next);
        let page = r#"<div class="post-title"><h1><span class="manga-title-badges">HOT</span>One Story</h1></div><div class="summary_image"><img data-src="/cov.jpg"></div>
            <div class="author-content"><a>Ann</a></div><div class="genres-content"><a>Action</a>, <a>Drama</a></div>
            <div class="post-status"><div class="summary-content">2024</div><div class="summary-content">OnGoing</div></div>
            <div class="description-summary"><div class="summary__content"><p>Hello.</p><p>World.</p></div></div>
            <ul><li class="wp-manga-chapter"><a href="https://example.test/manga/one/chapter-2/">Chapter 2</a><span class="chapter-release-date"><i>March 3, 2024</i></span></li>
            <li class="wp-manga-chapter"><a href="https://example.test/manga/one/chapter-1/">Chapter 1</a><span class="chapter-release-date"><a title="2 days ago">new</a></span></li></ul>"#;
        let info = parse_info(page, "https://example.test/manga/one/", &s.def["manga"], &base_vars(&s), "auto");
        assert_eq!(info.title, "One Story");
        assert_eq!(info.author, "Ann");
        assert_eq!(info.genres, vec!["Action", "Drama"]);
        assert_eq!(info.status, "Ongoing");
        assert_eq!(info.cover, "https://example.test/cov.jpg");
        assert!(info.description.contains("Hello."));
        let cd = defs(s.def.get("chapters"))[0].clone();
        let (chs, _) = parse_chapters(page, "https://example.test/manga/one/", &cd, &base_vars(&s), "auto");
        assert_eq!(chs.len(), 2);
        assert!(chs[0].date > 0 && chs[1].date > 0);
        let reader = r#"<div class="reading-content"><div class="page-break"><img data-src=" https://cdn.test/1.jpg "></div><div class="page-break"><img src="https://cdn.test/2.jpg"></div></div>"#;
        let pd = defs(s.def.get("pages"))[0].clone();
        let (p, _) = parse_pages(reader, "https://example.test/manga/one/chapter-1/", &pd, &base_vars(&s), "auto");
        assert_eq!(p, vec!["https://cdn.test/1.jpg", "https://cdn.test/2.jpg"]);
    }

    #[test]
    fn themesia_script_pages() {
        let s = src(json!({"base": "https://ts.test", "template": "mangathemesia"}));
        let html = r#"<html><body><div id="readerarea"></div><script>ts_reader.run({"prevUrl":"","sources":[{"source":"Server 1","images":["https:\/\/ts.test\/a.jpg","https:\/\/ts.test\/b.jpg"]}]});</script></body></html>"#;
        let ds = defs(s.def.get("pages"));
        let mut got = vec![];
        for d in &ds { let (p, _) = parse_pages(html, "https://ts.test/ch-1/", d, &base_vars(&s), "auto"); if !p.is_empty() { got = p; break; } }
        assert_eq!(got, vec!["https://ts.test/a.jpg", "https://ts.test/b.jpg"]);
    }

    #[test]
    fn json_source_and_templates() {
        let s = src(json!({
            "base": "https://api.test", "name": "Api",
            "search": {"url": "/manga?title={q}&offset={offset}", "per_page": 2, "list": "$.data[*]", "item": {"title": "$.attributes.title.en", "url": ["tpl:{base}/title/{$.id}"], "cover": ["tpl:https://img.test/{$.id}/{$.rel[?type=cover].file}"]}},
            "chapters": {"url": "/feed/{id}", "vars": {"id": ["regex:title/([a-z0-9]+)"]}, "list": "$.data[*]", "item": {"name": "$.t", "url": ["tpl:{base}/chapter/{$.id}"], "number": "$.n", "date": "$.at"}, "order": "asc"},
            "pages": {"images": ["json:$.pages[*]", "tpl:https://img.test/p/{.}"]}
        }));
        let body = r#"{"data":[{"id":"m1","attributes":{"title":{"en":"Moon"}},"rel":[{"type":"cover","file":"c.png"}]},{"id":"m2","attributes":{"title":{"en":"Sun"}},"rel":[]}]}"#;
        let mut vars = base_vars(&s);
        vars.insert("q".into(), "x".into());
        let (cards, next) = parse_cards(body, "https://api.test/manga?title=x", &s.def["search"], &vars, "auto");
        assert_eq!(cards[0].url, "https://api.test/title/m1");
        assert_eq!(cards[0].cover, "https://img.test/m1/c.png");
        assert!(next, "a full page means there may be more");
        let d = defs(s.def.get("chapters"))[0].clone();
        let v = url_vars(&s, "https://api.test/title/m1", &d);
        assert_eq!(v["id"], "m1");
        let (chs, _) = parse_chapters(r#"{"data":[{"id":"c1","t":"Ch. 1","n":"1","at":"2024-01-05T10:00:00+00:00"}]}"#, "https://api.test/feed/m1", &d, &v, "auto");
        assert_eq!(chs[0].url, "https://api.test/chapter/c1");
        assert_eq!(chs[0].number, Some(1.0));
        let (p, _) = parse_pages(r#"{"pages":["a.jpg","b.jpg"]}"#, "https://api.test/chapter/c1", &defs(s.def.get("pages"))[0], &v, "auto");
        assert_eq!(p, vec!["https://img.test/p/a.jpg", "https://img.test/p/b.jpg"]);
        for b in builtins() { check(&b).unwrap(); }
        for (t, _, _) in TEMPLATES { check(&json!({"base": "https://x.test", "template": t})).unwrap(); }
    }

    #[test]
    fn recognises_sites() {
        let m = recognise(r#"<html><head><meta property="og:site_name" content="Demo Scans"><link rel='stylesheet' href='https://d.test/wp-content/themes/madara/style.css'></head><body><a href="https://d.test/series/abc/">x</a><a href="https://d.test/series/def/">y</a></body></html>"#, "https://d.test").unwrap().unwrap();
        assert_eq!(m.template, "madara");
        assert_eq!(m.name, "Demo Scans");
        assert_eq!(m.vars["dir"], "series");
        assert!(recognise("<html><body>hello</body></html>", "https://n.test").unwrap().is_none());
    }

    #[test]
    fn foolslide_and_mmrcms() {
        let f = src(json!({"base": "https://fs.test", "template": "foolslide", "name": "FS", "vars": {"dir": "/slide"}}));
        assert!(f.def["popular"]["url"].as_str().unwrap().contains("{dir}/directory/"));
        let list = r#"<div class="group"><div class="title"><a href="https://fs.test/slide/series/alpha/" title="Alpha">Alpha</a></div><img src="https://fs.test/t.jpg"></div><div class="next"><a href="/slide/directory/2/">Next</a></div>"#;
        let (cards, next) = parse_cards(list, "https://fs.test/slide/directory/1/", &f.def["popular"], &base_vars(&f), "auto");
        assert_eq!((cards[0].title.as_str(), cards[0].url.as_str(), next), ("Alpha", "https://fs.test/slide/series/alpha/", true));
        let page = r#"<h1 class="title">Alpha</h1><div class="thumbnail"><img src="/c.jpg"></div><div class="info"><b>Author</b>: Ann<br><b>Artist</b>: Bob<br><b>Synopsis</b>: A tale.<br>Second line.</div>
            <div class="list"><div class="group"><div class="element"><div class="title"><a href="https://fs.test/slide/read/alpha/en/0/2/" title="Chapter 2">Chapter 2</a></div><div class="meta_r">by Team, 2024.03.05</div></div>
            <div class="element"><div class="title"><a href="https://fs.test/slide/read/alpha/en/0/1/" title="Chapter 1">Chapter 1</a></div><div class="meta_r">by Team, 2024.03.01</div></div></div></div>"#;
        let info = parse_info(page, "https://fs.test/slide/series/alpha/", &f.def["manga"], &base_vars(&f), "auto");
        assert_eq!((info.title.as_str(), info.author.as_str(), info.artist.as_str()), ("Alpha", "Ann", "Bob"));
        assert!(info.description.starts_with("A tale."), "{}", info.description);
        let (chs, _) = parse_chapters(page, "https://fs.test/slide/series/alpha/", &defs(f.def.get("chapters"))[0], &base_vars(&f), "auto");
        assert_eq!(chs.len(), 2);
        assert!(chs[0].date > 0, "{:?}", chs[0]);
        let reader = r#"<script>var pages = [{"id":1,"url":"https:\/\/fs.test\/content\/1.jpg"},{"id":2,"url":"https:\/\/fs.test\/content\/2.jpg"}];</script>"#;
        let (p, _) = parse_pages(reader, &chs[0].url, &defs(f.def.get("pages"))[0], &base_vars(&f), "auto");
        assert_eq!(p, vec!["https://fs.test/content/1.jpg", "https://fs.test/content/2.jpg"]);

        let m = src(json!({"base": "https://mm.test", "template": "mmrcms", "name": "MM"}));
        let list = r#"<div class="media"><h5 class="media-heading"><a href="https://mm.test/manga/beta">Beta</a></h5></div><ul class="pagination"><a rel="next" href="?page=2">2</a></ul>"#;
        let (cards, next) = parse_cards(list, "https://mm.test/filterList?page=1", &m.def["popular"], &base_vars(&m), "auto");
        assert_eq!((cards[0].title.as_str(), cards[0].cover.as_str(), next), ("Beta", "https://mm.test/uploads/manga/beta/cover/cover_250x350.jpg", true));
        let (cards, _) = parse_cards(r#"{"suggestions":[{"value":"Beta","data":"beta"}]}"#, "https://mm.test/search?query=be", &m.def["search"], &base_vars(&m), "json");
        assert_eq!(cards[0].url, "https://mm.test/manga/beta");
        let page = r#"<h2 class="widget-title">Beta</h2><div class="row"><img class="img-responsive" src="/c.jpg"><dl class="dl-horizontal"><dt>Author(s)</dt><dd><a>Cat</a></dd><dt>Status</dt><dd><span>Ongoing</span></dd><dt>Categories</dt><dd><a>Action</a>, <a>Comedy</a></dd></dl><div class="well"><h5>Summary</h5><p>Story here.</p></div></div>
            <ul class="chapters"><li><h5 class="chapter-title-rtl"><a href="https://mm.test/manga/beta/2">Beta 2</a> : <em>Two</em></h5><div class="date-chapter-title-rtl">05 Mar. 2024</div></li></ul>"#;
        let info = parse_info(page, "https://mm.test/manga/beta", &m.def["manga"], &base_vars(&m), "auto");
        assert_eq!((info.title.as_str(), info.author.as_str(), info.status.as_str()), ("Beta", "Cat", "Ongoing"));
        assert_eq!(info.genres, vec!["Action", "Comedy"]);
        assert_eq!(info.description, "Story here.");
        let (chs, _) = parse_chapters(page, "https://mm.test/manga/beta", &defs(m.def.get("chapters"))[0], &base_vars(&m), "auto");
        assert_eq!(chs[0].url, "https://mm.test/manga/beta/2");
        let (p, _) = parse_pages(r#"<div id="all"><img class="img-responsive" data-src=" https://mm.test/u/1.jpg "><img class="img-responsive" data-src="https://mm.test/u/2.jpg"></div>"#, &chs[0].url, &defs(m.def.get("pages"))[0], &base_vars(&m), "auto");
        assert_eq!(p.len(), 2);
        let d = recognise(r#"<html><head><title>FS Reader</title></head><body><a href="https://fs.test/slide/directory/">All</a> Powered by FoOlSlide</body></html>"#, "https://fs.test").unwrap().unwrap();
        assert_eq!((d.template.as_str(), d.vars["dir"].as_str().unwrap()), ("foolslide", "/slide"));
        let d = recognise(r#"<html><body><a href="/latest-release">Latest</a><img src="/uploads/manga/x/cover/cover_250x350.jpg"></body></html>"#, "https://mm.test").unwrap().unwrap();
        assert_eq!(d.template, "mmrcms");
    }

    #[test]
    fn passed_checks_send_cookies() {
        site_passed("https://www.cf.test/manga/x", vec![("cf_clearance".into(), "abc".into())], "Mozilla/5.0 Edg/140");
        assert!(cookie_header("www.cf.test", "adult=1").contains("cf_clearance=abc"));
        assert!(cookie_header("img.cf.test", "").contains("cf_clearance=abc"), "sub-domains of the same site too");
        assert!(!cookie_header("other.test", "").contains("cf_clearance"));
        assert_eq!(passed_for("www.cf.test").unwrap().1, "Mozilla/5.0 Edg/140");
        assert!(has_passed("https://www.cf.test/"));
    }

    #[test]
    fn webtoons_rules() {
        let s = builtins().into_iter().map(|d| build(&d, "builtin").unwrap()).find(|s| s.id == "webtoons-en").unwrap();
        let list = r#"<ul class="webtoon_list"><li><a href="https://www.webtoons.com/en/fantasy/tower-of-god/list?title_no=95"><img src="https://webtoon-phinf.pstatic.net/a.jpg"><strong class="title">Tower of God</strong></a></li></ul>"#;
        let (cards, _) = parse_cards(list, "https://www.webtoons.com/en/ranking/trending", &s.def["popular"], &base_vars(&s), "auto");
        assert_eq!(cards[0].title, "Tower of God");
        let d = defs(s.def.get("chapters"))[0].clone();
        let v = url_vars(&s, &cards[0].url, &d);
        assert_eq!(v["tid"], "95");
        assert_eq!(v["kind"], "webtoon");
        let body = r#"{"result":{"episodeList":[{"episodeTitle":"Ep. 1","viewerLink":"/en/fantasy/tower-of-god/ep-1/viewer?title_no=95&episode_no=1","exposureDateMillis":1700000000000},{"episodeTitle":"Ep. 2","viewerLink":"/en/fantasy/tower-of-god/ep-2/viewer?title_no=95&episode_no=2","exposureDateMillis":1700600000000}]}}"#;
        let (chs, _) = parse_chapters(body, "https://m.webtoons.com/api/v1/webtoon/95/episodes?pageSize=99999", &d, &v, "auto");
        assert_eq!(chs.len(), 2);
        assert_eq!(chs[0].url, "https://www.webtoons.com/en/fantasy/tower-of-god/ep-1/viewer?title_no=95&episode_no=1");
        assert_eq!(chs[0].date, 1_700_000_000);
        let pg = r#"<div id="_imageList"><img data-url="https://webtoon-phinf.pstatic.net/1.jpg?type=q90" src="x"><img data-url="https://webtoon-phinf.pstatic.net/2.jpg?type=q90"></div>"#;
        let (p, _) = parse_pages(pg, &chs[0].url, &defs(s.def.get("pages"))[0], &v, "auto");
        assert_eq!(p.len(), 2);
    }
}

//! "Pick for me": a wheel of things to watch, read or listen to. Some are already yours, some are like what you play, and some
//! are pure chance. The app spins through them and stops at one.
//!
//! What makes it differ every time:
//! - Every wheel asks in other ways (a genre you like, one you never touch, a year, far down a list, …), and at another depth
//!   of the lists. How deep a list goes is learned on the way (`Depths`).
//! - What came by is remembered (table `picked`): a card stays away for three weeks, one the wheel stopped at for a year, and
//!   "Not for me" for good. Your own things come back sooner. When there's too little left, the longest ago comes first.
use crate::{addons, api::ApiErr, App};
use axum::{extract::{Query, State}, Json};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Real chance (from the phone itself, not from the clock): good enough to shuffle a list.
pub struct Dice(u64);
impl Default for Dice {
    fn default() -> Self {
        Self::new()
    }
}

impl Dice {
    pub fn new() -> Self { use std::hash::{BuildHasher, Hasher}; Dice(std::collections::hash_map::RandomState::new().build_hasher().finish()) }
    fn next(&mut self) -> u64 { self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15); let mut z = self.0; z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9); z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb); z ^ (z >> 31) }
    pub fn to(&mut self, n: usize) -> usize { if n == 0 { 0 } else { ((self.next() >> 11) % n as u64) as usize } }
    fn part(&mut self) -> f64 { (self.next() >> 11) as f64 / (1u64 << 53) as f64 }
    pub fn shuffle<T>(&mut self, v: &mut [T]) { for i in (1..v.len()).rev() { let j = self.to(i + 1); v.swap(i, j); } }
    fn one<'a, T>(&mut self, v: &'a [T]) -> Option<&'a T> { v.get(self.to(v.len())) }
    /// One of these, the heavy ones more often.
    fn weighed(&mut self, w: &[f64]) -> Option<usize> {
        let all: f64 = w.iter().sum();
        if all <= 0.0 { return None; }
        let mut at = self.part() * all;
        for (i, x) in w.iter().enumerate() { if *x > 0.0 { if at < *x { return Some(i); } at -= x; } }
        w.iter().rposition(|x| *x > 0.0)
    }
}

/// "1 h 52 min", "142 min", "45m" → minutes.
pub fn minutes(s: &str) -> Option<i64> {
    let (mut all, mut n, mut any) = (0i64, 0i64, false);
    let mut digits = false;
    for c in s.to_lowercase().chars() {
        if let Some(d) = c.to_digit(10) { n = if digits { n * 10 + d as i64 } else { d as i64 }; digits = true; any = true; continue; }
        if c == 'h' && n > 0 { all += n * 60; n = 0; } else if c == 'm' && n > 0 { all += n; n = 0; }
        digits = false;
    }
    (any && all + n > 0).then_some(all + n)
}
fn length(m: i64) -> String { if m >= 60 { format!("{} h{}", m / 60, if m % 60 > 0 { format!(" {} min", m % 60) } else { String::new() }) } else { format!("{m} min") } }
fn card(title: &str, sub: String, poster: &str, why: &str, because: String, open: Value) -> Value { json!({ "title": title, "sub": sub, "poster": poster, "why": why, "because": because, "open": open }) }
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

/// What may come up (the sheet under the button at the top), and the time there is.
#[derive(Clone, Debug, Default, PartialEq)]
struct Want { minutes: i64, from: String, what: String, genre: String, rating: f64, years: (i64, i64) }
impl Want {
    fn of(q: &HashMap<String, String>) -> Want {
        let t = |k: &str| q.get(k).cloned().unwrap_or_default();
        let years = match t("years").split_once('-') { Some((a, b)) => (a.parse().unwrap_or(0), b.parse().unwrap_or(0)), None => (0, 0) };
        Want { minutes: t("minutes").parse().unwrap_or(0), from: t("from"), what: t("what"), genre: t("genre"), rating: t("rating").parse().unwrap_or(0.0), years }
    }
    fn mine(&self) -> bool { self.from != "new" }
    fn new(&self) -> bool { self.from != "mine" }
    /// Does it leave a lot out? (Then more is asked for.)
    fn strict(&self) -> bool { self.rating > 0.0 || self.years != (0, 0) || self.minutes > 0 }
    /// Only for titles where it's known: with "rated 7 or higher" one without a rating doesn't come up.
    fn fits(&self, year: i64, rating: f64) -> bool { (self.rating <= 0.0 || rating >= self.rating) && (self.years == (0, 0) || (self.years.0..=self.years.1).contains(&year)) }
    fn time(&self, run: Option<i64>) -> bool { self.minutes == 0 || run.is_none_or(|r| r <= self.minutes + self.minutes / 8) }
}
/// The first year in "2019–2023", "2019", "19 May 2019".
fn year(v: &Value) -> i64 { let t = v["releaseInfo"].as_str().or(v["year"].as_str()).map(String::from).unwrap_or_else(|| v["year"].as_i64().map(|y| y.to_string()).unwrap_or_default()); crate::re!(r"(?:18|19|20)\d\d").find(&t).and_then(|m| m.as_str().parse().ok()).unwrap_or(0) }
fn rating(v: &Value) -> f64 { v["imdbRating"].as_str().and_then(|r| r.parse().ok()).or(v["imdbRating"].as_f64()).unwrap_or(0.0) }
fn big(t: &str) -> String { let mut c = t.chars(); c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default() }

// ---------------------------------------------------------------- what came by before

const NEVER: i64 = i64::MAX / 4;
/// key → (when it was on the wheel, when the wheel stopped at it).
struct Memory(HashMap<i64, (i64, i64)>);
/// What a card is called, whichever add-on or source it's from. Only a number is kept, not the name.
fn key(kind: &str, c: &Value) -> i64 {
    let who = if kind == "listen" { crate::taste::first_artist(s(c, "sub")) } else { String::new() };
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for ch in format!("{kind}|{}|{who}", s(c, "title")).to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == '|') { for b in ch.to_string().bytes() { h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3); } }
    (h >> 1) as i64
}
impl Memory {
    fn read(app: &App, kind: &str) -> Memory {
        let c = app.db.conn();
        Memory(c.prepare("SELECT key, shown, landed FROM picked WHERE kind=?1").and_then(|mut q| q.query_map([kind], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?)))).map(|r| r.flatten().collect())).unwrap_or_default())
    }
    fn never(&self, k: i64) -> bool { self.0.get(&k).is_some_and(|m| m.1 >= NEVER) }
    fn last(&self, k: i64) -> i64 { self.0.get(&k).map_or(0, |m| m.0.max(m.1)) }
    fn landed(&self, k: i64) -> i64 { self.0.get(&k).map_or(0, |m| m.1) }
    /// Long enough ago to be new again?
    fn fresh(&self, k: i64, mine: bool) -> bool {
        const DAY: i64 = crate::clock::DAY;
        let Some((shown, landed)) = self.0.get(&k) else { return true };
        let (a, b) = if mine { (DAY, 14 * DAY) } else { (21 * DAY, 365 * DAY) };
        crate::clock::ago(*shown) > a && (*landed == 0 || crate::clock::ago(*landed) > b)
    }
}
/// The wheel stopped: these were on it, and this is where. `never`: "Not for me".
fn came(app: &App, kind: &str, shown: &[i64], landed: Option<i64>, never: bool) {
    let c = app.db.conn();
    let t = crate::db::now();
    let one = |k: i64, l: i64| { let _ = c.execute("INSERT INTO picked(key,kind,shown,landed) VALUES(?1,?2,?3,?4) ON CONFLICT(key) DO UPDATE SET shown=excluded.shown, landed=MAX(landed, excluded.landed)", rusqlite::params![k, kind, t, l]); };
    for k in shown { one(*k, 0); }
    if let Some(k) = landed { one(k, if never { NEVER } else { t }); }
    let _ = c.execute("DELETE FROM picked WHERE landed<?1 AND key NOT IN (SELECT key FROM picked ORDER BY MAX(shown, landed) DESC LIMIT 6000)", [NEVER]);
}

/// Fills the wheel from the piles (cards, how many at most). What hasn't come by lately goes first; when that's too little,
/// what came by the longest ago fills it up.
fn wheel(kind: &str, piles: Vec<(Vec<Value>, usize)>, mem: &Memory, d: &mut Dice) -> Vec<Value> {
    const FULL: usize = 9;
    let (mut out, mut spare, mut old) = (vec![], vec![], vec![]);
    let mut names = HashSet::new();
    for (mut pile, max) in piles {
        d.shuffle(&mut pile);
        let mut n = 0;
        for mut c in pile {
            let k = key(kind, &c);
            if s(&c, "title").is_empty() || mem.never(k) || !names.insert(k) { continue; }
            c["key"] = json!(k);
            if !mem.fresh(k, c["why"] == "mine") { old.push(c); } else if n < max { n += 1; out.push(c); } else { spare.push(c); }
        }
    }
    d.shuffle(&mut spare);
    let more = FULL.saturating_sub(out.len());
    // Of what the wheel stopped at the longest ago (two thirds of it), what was on it the longest ago: other faces, other winners.
    let of = |c: &Value| c["key"].as_i64().unwrap_or(0);
    old.sort_by_key(|c| mem.landed(of(c)));
    old.truncate((old.len() * 2).div_ceil(3).max(more));
    old.sort_by_key(|c| mem.last(of(c)));
    out.extend(spare.into_iter().chain(old).take(more));
    d.shuffle(&mut out);
    out
}
/// How many of yours go on it: a few titles are spread over the evening, not all of them on the first wheel.
fn share(own: &[Value]) -> usize { own.len().div_ceil(3).clamp(1, 5) }
/// Where it stops: anywhere, only never at the one of a moment ago when there's little else.
fn stop(l: &[Value], mem: &Memory, d: &mut Dice) -> usize {
    let at = |i: usize| l[i]["key"].as_i64().unwrap_or(0);
    let mut may: Vec<usize> = (0..l.len()).filter(|i| mem.fresh(at(*i), l[*i]["why"] == "mine")).collect();
    if may.is_empty() { may = (0..l.len()).collect(); may.sort_by_key(|i| mem.landed(at(*i))); may.truncate(l.len().div_ceil(2)); }
    d.one(&may).copied().unwrap_or(0)
}

/// All of them at the same time. Once half have answered, the slow ones get two more seconds: a wheel with a few cards less is
/// better than a wheel you wait for. (None: too slow.)
async fn most<T>(all: Vec<impl std::future::Future<Output = T>>) -> Vec<Option<T>> {
    use futures::StreamExt;
    let n = all.len();
    let mut out: Vec<Option<T>> = (0..n).map(|_| None).collect();
    let mut busy: futures::stream::FuturesUnordered<_> = all.into_iter().enumerate().map(|(i, f)| async move { (i, f.await) }).collect();
    let mut until: Option<tokio::time::Instant> = None;
    let mut done = 0;
    loop {
        let next = match until { None => busy.next().await, Some(t) => match tokio::time::timeout_at(t, busy.next()).await { Ok(x) => x, Err(_) => break } };
        let Some((i, x)) = next else { break };
        out[i] = Some(x); done += 1;
        if done * 2 >= n && until.is_none() { until = Some(tokio::time::Instant::now() + Duration::from_secs(2)); }
    }
    out
}

// ---------------------------------------------------------------- how deep the lists go

/// For every list (and genre): how much is on a page, and how far down there was still something.
struct Depths(HashMap<String, (usize, usize)>);
impl Depths {
    fn read(app: &App) -> Depths { Depths(app.db.kv("pick_depth").and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()) }
    fn keep(mut self, app: &App) { if self.0.len() > 1500 { self.0.clear(); } if let Ok(t) = serde_json::to_string(&self.0) { app.db.set_kv("pick_depth", &t); } }
    /// A place in it, in whole pages. `near`: more often close to the top.
    fn place(&self, k: &str, near: bool, d: &mut Dice) -> usize {
        let (page, end) = self.0.get(k).copied().unwrap_or((100, 800));
        let p = d.part();
        let pages = end.div_ceil(page.max(1)).max(1);
        ((if near { p * p } else { p }) * pages as f64) as usize * page
    }
    /// There were `n` things at `at`.
    fn learn(&mut self, k: &str, at: usize, n: usize) {
        let e = self.0.entry(k.into()).or_insert((n.clamp(10, 100), 800));
        if n == 0 { e.1 = e.1.min(at).max(1); return; }
        if at == 0 && n >= 10 { e.0 = n.min(100); }
        // Still something close to where it was thought to end: next time a bit further.
        if at + n >= e.1 && n >= 10 { e.1 = (at + n + 4 * e.0).min(6000); }
    }
}

// ---------------------------------------------------------------- watching

/// What's known of a title: its name, genres, year, rating.
type About = (String, Vec<String>, i64, f64);
async fn learn(app: App, mut have: HashMap<String, About>, todo: Vec<(String, String)>) -> HashMap<String, About> {
    let got = futures::future::join_all(todo.iter().map(|x| tokio::time::timeout(Duration::from_secs(5), addons::meta(&app, &x.0, &x.1)))).await;
    for (x, m) in todo.iter().zip(got) {
        let Ok(Ok(m)) = m else { continue };
        let g = m["genres"].as_array().or(m["genre"].as_array()).into_iter().flatten().filter_map(|g| g.as_str().map(String::from)).collect();
        have.insert(x.1.clone(), (s(&m, "name").to_string(), g, year(&m), rating(&m)));
    }
    if let Ok(t) = serde_json::to_string(&have) { app.db.set_kv("pick_titles", &t); }
    have
}
/// What you played, follow and have, with their genres. Learned a few at a time, and kept.
async fn known(app: &App, d: &mut Dice) -> (HashMap<String, About>, Vec<String>) {
    let mut have: HashMap<String, About> = app.db.kv("pick_titles").and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let ids: Vec<(String, String, i64)> = {
        let c = app.db.conn();
        let r = c.prepare("SELECT meta_type, meta_id, MAX(last_played) FROM items WHERE meta_id!='' AND section='' GROUP BY meta_type, meta_id UNION ALL SELECT meta_type, meta_id, added_at FROM follows").and_then(|mut q| q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))).map(|r| r.flatten().collect::<Vec<_>>())).unwrap_or_default();
        let mut one: HashMap<String, (String, i64)> = HashMap::new();
        for (t, i, at) in r { let e = one.entry(addons::split_video_id(&i).0).or_insert((if t == "episode" { "series".into() } else { t }, 0)); e.1 = e.1.max(at); }
        let mut v: Vec<_> = one.into_iter().map(|(i, (t, at))| (t, i, at)).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.2));
        v
    };
    have.retain(|k, _| ids.iter().any(|x| x.1 == *k));
    // The last played first, then any.
    let mut todo: Vec<&(String, String, i64)> = ids.iter().filter(|x| !have.contains_key(&x.1)).collect();
    if todo.len() > 12 { let mut rest = todo.split_off(8); d.shuffle(&mut rest); todo.extend(rest.into_iter().take(4)); }
    if !todo.is_empty() {
        let todo: Vec<(String, String)> = todo.into_iter().map(|x| (x.0.clone(), x.1.clone())).collect();
        // (the first time that's worth waiting for; later it goes on while you look at the wheel)
        if have.len() < 5 { have = learn(app.clone(), have, todo).await; } else { tokio::spawn(learn(app.clone(), have.clone(), todo)); }
    }
    (have, ids.into_iter().filter(|x| x.2 > 0).map(|x| x.1).collect())
}

/// When you last saw it, or since when it's waiting: "Not played since March".
fn since(word: &str, t: i64) -> Option<String> {
    let days = crate::clock::ago(t) / crate::clock::DAY;
    if t <= 0 || days < 45 { return None; }
    let (then, now) = (crate::clock::here(t), crate::clock::here(crate::db::now()));
    let m = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"].get(then.month as usize - 1)?;
    Some(if then.year == now.year || days < 300 { format!("{word} {m}") } else { format!("{word} {m} {}", then.year) })
}

/// The next thing to see of every show and movie you have. `here`: only what's on the phone.
fn mine(app: &App, w: &Want, about: &HashMap<String, About>, here: bool) -> Vec<Value> {
    let c = app.db.conn();
    let Ok(mut q) = c.prepare(&format!("SELECT i.id, i.source_id, i.title, i.season, i.episode, i.duration, i.meta_type, s.title, s.kind, s.thumb, i.position, i.meta_id, i.added_at, (SELECT MAX(last_played) FROM items p WHERE p.source_id=i.source_id), MIN(i.idx)
        FROM items i JOIN sources s ON s.id=i.source_id WHERE i.section='' AND i.is_audio=0 AND i.watched=0 AND s.section='' AND (i.meta_type!='' OR s.kind IN ('movie','show','torrent') OR s.url LIKE 'local:%'){} GROUP BY i.source_id", if here { " AND i.status='done'" } else { "" })) else { return vec![] };
    // (one row of each show: the first episode you haven't seen)
    let rows = q.query_map([], |r| Ok(((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, Option<i64>>(4)?, r.get::<_, Option<f64>>(5)?, r.get::<_, String>(6).unwrap_or_default()),
        (r.get::<_, String>(7)?, r.get::<_, String>(8)?, r.get::<_, Option<String>>(9)?.unwrap_or_default(), r.get::<_, f64>(10).unwrap_or(0.0), r.get::<_, String>(11).unwrap_or_default(), r.get::<_, i64>(12).unwrap_or(0), r.get::<_, Option<i64>>(13)?.unwrap_or(0)))));
    let Ok(rows) = rows else { return vec![] };
    rows.flatten().filter_map(|((id, src, title, season, ep, dur, mtype), (show, kind, thumb, pos, meta, added, played))| {
        let movie = mtype == "movie" || (mtype.is_empty() && kind == "movie");
        if (w.what == "movie" && !movie) || (w.what == "series" && movie) { return None; }
        let a = about.get(&addons::split_video_id(&meta).0);
        if (w.rating > 0.0 || w.years != (0, 0)) && !a.is_some_and(|a| w.fits(a.2, a.3)) { return None; }
        if !w.genre.is_empty() && !a.is_some_and(|a| a.1.iter().any(|g| g.eq_ignore_ascii_case(&w.genre))) { return None; }
        let left = dur.filter(|d| *d > 60.0).map(|d| (((d - if pos < d - 60.0 { pos } else { 0.0 }) / 60.0).round() as i64).max(1));
        if !w.time(left) { return None; }
        let episode = match (season, ep) { (Some(s), Some(e)) => Some(format!("Season {s}, episode {e}")), _ => None };
        let name = if show.is_empty() || show.starts_with("lumen:") { title.clone() } else { show };
        let sub = [episode, left.map(|l| if pos > 60.0 { format!("{} left", length(l)) } else { length(l) })].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let because = if pos > 60.0 { since("Half watched, and waiting since", played).unwrap_or("You were in the middle of this".into()) }
            else if played > 0 { since("Not watched since", played).unwrap_or("Next in a show you watch".into()) } else { since("Yours, and not started since", added).unwrap_or("In your library".into()) };
        Some(card(&name, sub, &thumb, "mine", because, json!({ "to": "source", "id": src, "item": id, "cover": format!("/api/cover/s/{src}") })))
    }).collect()
}

fn title_card(m: &Value, w: &Want, why: &str, because: String, known: &HashSet<String>) -> Option<Value> {
    let (id, name) = (s(m, "id"), s(m, "name"));
    if id.is_empty() || name.is_empty() || known.contains(id) || !w.fits(year(m), rating(m)) { return None; }
    let run = minutes(s(m, "runtime"));
    // Not known is fine for a show (an episode is short), not for a movie when there's little time.
    if !w.time(run) || (run.is_none() && w.minutes > 0 && w.minutes < 100 && m["type"] == "movie") { return None; }
    let year = m["releaseInfo"].as_str().or(m["year"].as_str()).unwrap_or("");
    let kind = if m["type"] == "movie" { "Movie" } else { "Show" };
    let sub = [Some(kind.to_string()), (!year.is_empty()).then(|| year.to_string()), run.map(|r| if kind == "Show" { format!("{} an episode", length(r)) } else { length(r) }), m["imdbRating"].as_str().filter(|r| !r.is_empty()).map(|r| format!("★ {r}"))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    Some(card(name, sub, s(m, "poster"), why, because, json!({ "to": "show", "type": m["type"], "id": id, "name": name, "poster": m["poster"] })))
}

fn is_year(g: &str) -> bool { g.len() == 4 && g.chars().all(|c| c.is_ascii_digit()) }
/// One page of a list. (Err: it didn't answer.)
async fn ask(app: &App, list: &Value, genre: &str, skip: usize) -> anyhow::Result<Vec<Value>> {
    let v = tokio::time::timeout(Duration::from_secs(9), addons::raw_page(app, s(list, "key"), genre, skip)).await.map_err(|_| anyhow::anyhow!("too slow"))??;
    Ok(v["metas"].as_array().cloned().unwrap_or_default())
}
/// A page at that place, or closer to the top when the list isn't that long. Also: what it found out about the list.
async fn reach(app: &App, list: &Value, genre: &str, mut at: usize, page: usize) -> (anyhow::Result<Vec<Value>>, Vec<(usize, usize)>) {
    let mut found = vec![];
    if list["skip"] != true { at = 0; }
    let closer = |at: usize| at / 4 / page.max(1) * page.max(1);
    let mut places = vec![at, closer(at), 0]; places.dedup();
    let last = places.len() - 1;
    for (n, at) in places.into_iter().enumerate() {
        match ask(app, list, genre, at).await {
            Ok(m) if m.is_empty() && n < last => found.push((at, 0)),
            Ok(m) => { found.push((at, m.len())); return (Ok(m), found); }
            // (a page that gives an error far down is the end of many lists)
            Err(_) if n < last => {}
            Err(e) => return (Err(e), found),
        }
    }
    (Ok(vec![]), found)
}
/// One question for a list: which one, for what genre, close to the top or anywhere, and the words for the cards.
struct Ask { list: usize, genre: String, near: bool, why: &'static str, because: String, gem: bool }

/// (cards, could nothing be reached?)
async fn watch(app: &App, w: &Want, mem: &Memory, d: &mut Dice) -> (Vec<Value>, bool) {
    let l: Vec<Value> = addons::lists(app).into_iter().filter(|l| match s(l, "type") { "movie" => w.what != "series", "series" | "anime" => w.what != "movie", _ => false }).collect();
    let (about, played) = if l.is_empty() { Default::default() } else { known(app, d).await };
    let yours = |here| if w.mine() { mine(app, w, &about, here) } else { vec![] };
    if l.is_empty() || !w.new() { return (wheel("watch", vec![(yours(false), 20)], mem, d), false); }
    let not: HashSet<String> = { let c = app.db.conn(); c.prepare("SELECT DISTINCT meta_id FROM items WHERE meta_id!='' UNION SELECT meta_id FROM seen").and_then(|mut q| q.query_map([], |r| r.get::<_, String>(0)).map(|r| r.flatten().map(|i| addons::split_video_id(&i).0).collect())).unwrap_or_default() };

    // What you like: every genre of what you played, the ones you see most the heaviest (but never the only ones).
    let mut love: HashMap<String, (f64, String)> = HashMap::new();
    for (i, (name, gs, ..)) in played.iter().take(80).enumerate().filter_map(|(i, id)| Some((i, about.get(id)?))) { for g in gs { let e = love.entry(g.clone()).or_default(); e.0 += if i < 15 { 1.5 } else { 1.0 }; if e.1.is_empty() || d.to(3) == 0 { e.1 = name.clone(); } } }
    let genres = |l: &Value| -> Vec<String> { l["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()).filter(|g| !is_year(g)).map(String::from).collect() };
    let of = |g: &str| -> Vec<usize> { (0..l.len()).filter(|i| l[*i]["genres"].as_array().is_some_and(|x| x.iter().any(|x| x == g))).collect() };
    let mut years: Vec<String> = l.iter().flat_map(|l| l["genres"].as_array().into_iter().flatten()).filter_map(|g| g.as_str()).filter(|g| is_year(g)).map(String::from).collect();
    years.sort(); years.dedup();
    if w.years != (0, 0) { years.retain(|y| y.parse().is_ok_and(|y: i64| (w.years.0..=w.years.1).contains(&y))); }
    let mut all: Vec<String> = l.iter().flat_map(genres).collect(); all.sort(); all.dedup();

    let mut asks: Vec<Ask> = vec![];
    let fast = w.minutes > 0 && w.minutes < 60;
    let pick = |v: Vec<usize>, d: &mut Dice| -> Option<usize> { let shows: Vec<usize> = v.iter().copied().filter(|i| l[*i]["type"] != "movie").collect(); d.one(if fast && !shows.is_empty() { &shows } else { &v }).copied() };
    if !w.genre.is_empty() {
        for n in 0..if w.strict() { 9 } else { 6 } { if let Some(i) = pick(of(&w.genre), d) { asks.push(Ask { list: i, genre: w.genre.clone(), near: n < 2, why: if n < 2 { "like" } else { "chance" }, because: if n < 2 { format!("{}, as you asked", big(&w.genre)) } else { format!("Pure chance · {}", w.genre) }, gem: false }); } }
    } else {
        let mut left: Vec<(String, f64, String)> = love.iter().filter(|(g, _)| all.contains(g)).map(|(g, x)| (g.clone(), x.0.sqrt(), x.1.clone())).collect();
        left.sort_by(|a, b| a.0.cmp(&b.0));
        for _ in 0..3 {
            let Some(n) = d.weighed(&left.iter().map(|x| x.1).collect::<Vec<_>>()) else { break };
            let (g, x, like) = left.swap_remove(n);
            let Some(i) = pick(of(&g), d) else { continue };
            asks.push(Ask { list: i, because: if x > 2.4 && d.to(2) == 0 || like.is_empty() { format!("You often watch {}", g.to_lowercase()) } else { format!("{}, like {like}", big(&g)) }, genre: g, near: true, why: "like", gem: false });
        }
        // A genre you don't look at.
        let odd: Vec<&String> = all.iter().filter(|g| !love.contains_key(*g)).collect();
        if !love.is_empty() { if let Some((i, g)) = d.one(&odd).map(|g| g.to_string()).and_then(|g| Some((pick(of(&g), d)?, g))) { asks.push(Ask { list: i, because: format!("Something you never watch: {}", g.to_lowercase()), genre: g, near: true, why: "chance", gem: false }); } }
        // A year: first which ten years, so that old ones come up as often as new ones.
        for _ in 0..if w.years != (0, 0) { 4 } else { 1 } {
            let mut tens: Vec<&str> = years.iter().map(|y| &y[..3]).collect(); tens.dedup();
            let Some(t) = d.one(&tens).copied() else { break };
            let of_ten: Vec<&String> = years.iter().filter(|y| y.starts_with(t)).collect();
            if let Some((i, y)) = d.one(&of_ten).map(|y| y.to_string()).and_then(|y| Some((pick(of(&y), d)?, y))) { asks.push(Ask { list: i, because: format!("Out of {y}"), genre: y, near: false, why: "chance", gem: false }); }
        }
        // Anywhere in any list. One of them only for what's rated high while it's far down.
        let n = if w.strict() { 6 } else { 3 } + if love.is_empty() { 2 } else { 0 };
        for k in 0..n {
            let any: Vec<usize> = (0..l.len()).filter(|i| k > 0 || l[*i]["skip"] == true).collect();
            let Some(i) = pick(any, d) else { continue };
            let gs = genres(&l[i]);
            let g = if gs.is_empty() { l[i]["genres"].as_array().filter(|_| l[i]["needs"] == true).and_then(|g| d.one(g).and_then(|g| g.as_str().map(String::from))).unwrap_or_default() } else if l[i]["needs"] == true || d.to(4) > 0 { d.one(&gs).cloned().unwrap_or_default() } else { String::new() };
            asks.push(Ask { list: i, because: if g.is_empty() { "Pure chance".into() } else { format!("Pure chance · {g}") }, genre: g, near: false, why: "chance", gem: k == 0 });
        }
    }
    let mut depths = Depths::read(app);
    let id = |a: &Ask| format!("{}|{}", s(&l[a.list], "key"), a.genre);
    let places: Vec<(usize, usize)> = asks.iter().map(|a| { let k = id(a); (depths.place(&k, a.near, d), depths.0.get(&k).map_or(100, |x| x.0)) }).collect();
    let got = most(asks.iter().zip(&places).map(|(a, p)| reach(app, &l[a.list], &a.genre, p.0, p.1)).collect()).await;
    let lost = !asks.is_empty() && got.iter().all(|g| g.as_ref().is_none_or(|g| g.0.is_err()));
    let (mut like, mut chance) = (vec![], vec![]);
    let each = if w.strict() { 8 } else { 4 };
    for (a, got) in asks.iter().zip(got) {
        let Some((metas, found)) = got else { continue };
        let k = id(a);
        let far = found.last().is_some_and(|f| f.0 >= 200);
        for (at, n) in found { depths.learn(&k, at, n); }
        let Ok(mut metas) = metas else { continue };
        d.shuffle(&mut metas);
        let gem = |m: &Value| a.gem && far && rating(m) >= 7.4;
        if a.gem && metas.iter().any(gem) { metas.retain(gem); }
        let cards = metas.iter().filter_map(|m| { let mut m = m.clone(); if m["type"].is_null() { m["type"] = l[a.list]["type"].clone(); } title_card(&m, w, a.why, if gem(&m) { format!("Far down the list, but rated {}", s(&m, "imdbRating")) } else { a.because.clone() }, &not) });
        // (what came by before doesn't take the place of what didn't)
        let (new, old): (Vec<Value>, Vec<Value>) = cards.partition(|c| mem.fresh(key("watch", c), false));
        let pile = if a.why == "like" { &mut like } else { &mut chance };
        pile.extend(new.into_iter().take(each)); if pile.len() < 4 { pile.extend(old.into_iter().take(each)); }
    }
    depths.keep(app);
    let own = yours(lost);
    let n = if like.is_empty() { 14 } else { 8 };
    (wheel("watch", vec![{ let n = share(&own); (own, n) }, (like, 7), (chance, n)], mem, d), lost)
}

// ---------------------------------------------------------------- reading

/// Words for the free books. (Two of them, each at its own place in what they give.)
const HAT: &str = "sea ghost island detective moon dragon journey secret castle murder machine wolf garden pirate winter star tower forest king desert adventure mystery witch time \
    river mountain storm shadow silver gold crown sword ship captain sailor treasure map lost hidden strange haunted house door window mirror clock letter diary stranger traveller train railway road bridge \
    city village farm mill inn church school doctor lawyer judge thief spy soldier war battle queen prince princess knight giant fairy goblin monster vampire beast tiger lion elephant horse dog cat bird \
    whale fish bear fox snake spider rose flower tree root stone fire flame ice snow rain wind cloud sun night midnight dawn morning summer autumn spring christmas love marriage widow orphan brother sister \
    father mother daughter son uncle aunt child boy girl friend enemy neighbour dream sleep death life grave ruin jungle valley lake cave mine underground planet mars invisible invention airship balloon submarine \
    circus theatre music violin painter poet philosophy magic curse prophecy legend myth saga folk tales india china japan egypt rome greece arctic africa mexico paris london venice scotland ireland";

async fn read(app: &App, w: &Want, mem: &Memory, d: &mut Dice) -> (Vec<Value>, bool) {
    let yours = |here: bool| -> Vec<Value> {
        if !w.mine() { return vec![]; }
        let c = app.db.conn();
        let only = match w.what.as_str() { "manga" => " AND i.section IN ('manga','comic')", "book" => " AND i.section IN ('novel','book')", _ => "" };
        c.prepare(&format!("SELECT i.id, i.source_id, i.title, i.section, s.title, s.url, i.added_at, i.position, (SELECT MAX(last_played) FROM items p WHERE p.source_id=i.source_id), MIN(COALESCE(i.chap_num, 0)*1000000.0+i.idx) FROM items i JOIN sources s ON s.id=i.source_id
              WHERE i.section IN ('manga','novel','book','comic') AND i.watched=0 AND (i.section!='manga' OR s.in_library=1 OR i.status='done'){only}{} GROUP BY CASE WHEN s.url LIKE 'lumen:%' THEN -i.id ELSE i.source_id END", if here { " AND i.status='done'" } else { "" }))
            .and_then(|mut q| q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, i64>(6).unwrap_or(0), r.get::<_, f64>(7).unwrap_or(0.0), r.get::<_, Option<i64>>(8)?.unwrap_or(0)))).map(|r| r.flatten().collect::<Vec<_>>())).unwrap_or_default().into_iter()
            .map(|(id, src, title, section, show, url, added, pos, last)| {
                let shelf = url.starts_with("lumen:");
                let because = if pos > 0.0 { "You were in the middle of this".to_string() } else if last > 0 && !shelf { since("Not read since", last).unwrap_or("Next in something you read".into()) } else { since("Yours, and not opened since", added).unwrap_or(if shelf { "On your shelf".into() } else { "In your library".into() }) };
                if shelf { card(&title, "Book".into(), "", "mine", because, json!({ "to": "read", "id": id, "cover": format!("/api/cover/i/{id}") })) }
                else { card(&show, title, "", "mine", because, json!({ "to": "read", "id": id, "cover": if section == "manga" { format!("/api/manga/cover/{src}") } else { format!("/api/cover/s/{src}") } })) }
            }).collect()
    };
    if !w.new() { return (wheel("read", vec![(yours(false), 20)], mem, d), false); }
    let (manga, books) = (w.what != "book", w.what != "manga");
    // Manga: some of your sources, each at a page of its own; what's popular there or what's new.
    let mut src: Vec<crate::msrc::Src> = if manga { crate::manga::all_sources(app).into_iter().filter(|s| (s.has_popular || s.has_latest) && !s.nsfw).collect() } else { vec![] };
    d.shuffle(&mut src); src.truncate(if books { 4 } else { 6 });
    let mut depths = Depths::read(app);
    let pages: Vec<(&'static str, usize)> = src.iter().enumerate().map(|(i, s)| {
        let mode = if s.has_latest && (!s.has_popular || d.to(4) == 0) { "latest" } else { "popular" };
        let deep = depths.0.get(&format!("m:{}:{mode}", s.id)).map_or(14, |x| x.1.max(1));
        (mode, 1 + d.to(if i == 0 { deep.min(3) } else { deep }))
    }).collect();
    let page = |s: &crate::msrc::Src, mode: &'static str, n: usize| { let (app, s) = (app.clone(), s.clone()); async move {
        let mut end = None;
        for n in [n, (n / 4).max(1), 1] {
            match tokio::time::timeout(Duration::from_secs(12), crate::manga::cards(&app, &s, mode, n as u32)).await {
                Ok(Ok(l)) if !l.is_empty() || n == 1 => return (Ok(l), n, end),
                Err(_) => return (Err(()), n, end),
                Ok(Err(_)) if n == 1 => return (Err(()), n, end),
                _ => end = Some(n - 1),
            }
        }
        (Ok(vec![]), n, end)
    } };
    let from_sources = most(src.iter().zip(&pages).map(|(s, p)| page(s, p.0, p.1)).collect());
    // Free books by words out of a hat, and a walk through the shelves of your own book servers.
    let words: Vec<&str> = HAT.split_whitespace().collect();
    let hat: Vec<(&str, usize)> = if books { (0..if manga && !src.is_empty() { 2 } else { 4 }).map(|_| (words[d.to(words.len())], 25 * d.to(5))).collect() } else { vec![] };
    let free = most(hat.iter().map(|(q, at)| async move {
        for at in [*at, 0] { match tokio::time::timeout(Duration::from_secs(12), crate::books::gutenberg(app, q, at)).await { Ok(Ok(l)) if !l.is_empty() => return Ok(l), Ok(Ok(_)) if at > 0 => {}, Ok(Ok(_)) => return Ok(vec![]), _ => return Err(()) } }
        Ok(vec![])
    }).collect());
    let mut servers: Vec<crate::db::Catalog> = app.db.catalogs().into_iter().filter(|c| !c.builtin).collect();
    d.shuffle(&mut servers); servers.truncate(if books { 2 } else { 0 });
    let turns: Vec<[usize; 4]> = servers.iter().map(|_| [d.to(1 << 20), d.to(1 << 20), d.to(1 << 20), d.to(1 << 20)]).collect();
    let shelves = most(servers.iter().zip(&turns).map(|(c, t)| async move { tokio::time::timeout(Duration::from_secs(14), walk(app, &c.url, t)).await.unwrap_or(Err(())) }).collect());
    let (from_sources, free, shelves) = tokio::join!(from_sources, free, shelves);
    let from_sources: Vec<_> = from_sources.into_iter().zip(&pages).map(|(x, p)| x.unwrap_or((Err(()), p.1, None))).collect();
    let (free, shelves): (Vec<_>, Vec<_>) = (free.into_iter().map(|x| x.unwrap_or(Err(()))).collect(), shelves.into_iter().map(|x| x.unwrap_or(Err(()))).collect());
    let asked = src.len() + hat.len() + servers.len();
    let failed = from_sources.iter().filter(|x| x.0.is_err()).count() + free.iter().filter(|x| x.is_err()).count() + shelves.iter().filter(|x| x.is_err()).count();
    let lost = asked > 0 && failed == asked;

    let (mut like, mut chance) = (vec![], vec![]);
    let put = |pile: &mut Vec<Value>, l: Vec<Value>, n: usize, d: &mut Dice| { let mut l = l; d.shuffle(&mut l); let (new, old): (Vec<Value>, Vec<Value>) = l.into_iter().partition(|c| mem.fresh(key("read", c), false)); let few = new.is_empty(); pile.extend(new.into_iter().take(n)); if few { pile.extend(old.into_iter().take(n)); } };
    for ((s0, p), (l, n, end)) in src.iter().zip(&pages).zip(from_sources) {
        let k = format!("m:{}:{}", s0.id, p.0);
        let e = depths.0.entry(k).or_insert((1, 14));
        // (without internet no page is the last one)
        if l.as_ref().is_ok_and(|l| !l.is_empty()) { if let Some(end) = end { e.1 = end.max(1); } else if n + 1 >= e.1 { e.1 = (n + 6).min(300); } }
        let top = p.0 == "popular" && n <= 2;
        let because = if top { format!("Popular on {}", s0.name) } else if p.0 == "latest" { format!("New on {}", s0.name) } else { format!("Pure chance · page {n} of {}", s0.name) };
        let l = l.unwrap_or_default().into_iter().map(|c| card(s(&c, "title"), format!("Manga · {}", s0.name), s(&c, "cover"), if top { "like" } else { "chance" }, because.clone(),
            json!({ "to": "manga-new", "src": s0.id, "url": c["url"], "title": c["title"], "cover_src": c["cover_src"], "id": c["id"] }))).collect();
        put(if top { &mut like } else { &mut chance }, l, 5, d);
    }
    depths.keep(app);
    let book = |b: &Value, first: &str, because: String| card(s(b, "title"), [first.to_string(), s(b, "author").to_string()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "), s(b, "thumb"), "chance", because, json!({ "to": "find-book", "q": b["title"] }));
    for ((q, _), l) in hat.iter().zip(free) { put(&mut chance, l.unwrap_or_default().iter().map(|b| book(b, "Free book", format!("Drawn from a hat: “{q}”"))).collect(), if manga { 4 } else { 5 }, d); }
    for (c, l) in servers.iter().zip(shelves) { if let Ok((shelf, l)) = l { put(&mut chance, l.iter().map(|b| book(b, "Book", if shelf.is_empty() { format!("On {}", c.title) } else { format!("On {}, under “{shelf}”", c.title) })).collect(), 4, d); } }
    let own = yours(lost);
    (wheel("read", vec![{ let n = share(&own); (own, n) }, (like, 5), (chance, 10)], mem, d), lost)
}
/// Into a book server: any shelf, any shelf in that one, until there are books. (the shelf, its books)
async fn walk(app: &App, url: &str, turns: &[usize; 4]) -> Result<(String, Vec<Value>), ()> {
    let (mut url, mut shelf) = (url.to_string(), String::new());
    for (n, t) in turns.iter().enumerate() {
        let f = match crate::books::opds_open(app, &url).await { Ok(f) => f, Err(_) if n > 0 => break, Err(_) => return Err(()) };
        let all = f["entries"].as_array().cloned().unwrap_or_default();
        let (books, folders): (Vec<Value>, Vec<Value>) = all.into_iter().filter(|e| e["shut"] != true).partition(|e| e["nav"].is_null() || e["files"].as_array().is_some_and(|f| !f.is_empty()));
        if !books.is_empty() && (folders.is_empty() || n + 1 == turns.len()) { return Ok((shelf, books)); }
        let Some(f) = folders.get(t % folders.len().max(1)) else { break };
        shelf = s(f, "title").to_string(); url = s(f, "nav").to_string();
    }
    Ok((shelf, vec![]))
}

// ---------------------------------------------------------------- listening

async fn listen(app: &App, w: &Want, mem: &Memory, d: &mut Dice) -> (Vec<Value>, bool) {
    let song = |v: &Value, why: &str, because: String| card(s(v, "title"), s(v, "artist").to_string(), s(v, "thumb"), why, because, json!({ "to": "song", "v": v }));
    // Everything you ever played, not only the last ones.
    let mut own: Vec<Value> = crate::yt::listen_again(app, 600);
    let taste = crate::taste::taste(app);
    let no = |k: &str| -> HashSet<String> { taste[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(|x| x.to_lowercase())).collect() };
    let (no_songs, no_artists) = (no("no_songs"), no("no_artists"));
    let ok = |v: &Value| !no_songs.contains(&s(v, "id").to_lowercase()) && !no_artists.contains(&crate::taste::first_artist(s(v, "artist")).to_lowercase());
    own.retain(&ok);
    d.shuffle(&mut own);
    let seeds: Vec<Value> = own.iter().filter(|v| !s(v, "id").is_empty()).take(2).cloned().collect();
    let yours = |here: bool| -> Vec<Value> {
        if !w.mine() { return vec![]; }
        own.iter().filter_map(|v| { let i = v["item"].as_i64().and_then(|i| app.db.item(i)); if here && !i.as_ref().is_some_and(|i| i.status == "done") { return None; } Some(song(v, "mine", i.and_then(|i| since("Not played since", i.last_played)).unwrap_or("You played it before".into()))) }).collect()
    };
    if !w.new() { return (wheel("listen", vec![(yours(false), 20)], mem, d), false); }
    let (n1, n2, t1, t2) = (d.to(1 << 20), d.to(1 << 20), d.to(1 << 20), d.to(1 << 20));
    let radio = futures::future::join_all(seeds.iter().map(|v| crate::yt::music_radio(app, s(v, "id"))));
    let chance = async {
        let m = crate::collection::moods(app).await.map_err(|_| ())?;
        if m.is_empty() { return Ok(vec![]); }
        let mut two = vec![(m[n1 % m.len()].clone(), t1)];
        if n2 % m.len() != n1 % m.len() { two.push((m[n2 % m.len()].clone(), t2)); }
        Ok::<_, ()>(futures::future::join_all(two.into_iter().map(|(m, t)| async move { (s(&m, "title").to_string(), from_mood(app, s(&m, "params"), t).await) })).await)
    };
    let (radio, chance, fits) = tokio::join!(radio, chance, crate::taste::for_you(app, false));
    let lost = chance.is_err() && radio.iter().all(|r| r.is_err());
    let mut like: Vec<Value> = fits.ok().and_then(|v| v["songs"].as_array().cloned()).unwrap_or_default().iter().filter(|v| ok(v)).map(|v| song(v, "like", "Fits what you listen to".into())).collect();
    d.shuffle(&mut like); like.truncate(8);
    for (from, l) in seeds.iter().zip(radio) { let mut l: Vec<Value> = l.unwrap_or_default().into_iter().filter(|v| v["id"] != from["id"] && ok(v)).collect(); d.shuffle(&mut l); like.extend(l.iter().take(10).map(|v| song(v, "like", format!("Goes with {}", s(from, "title"))))); }
    let chance: Vec<Value> = chance.unwrap_or_default().into_iter().flat_map(|(mood, (list, mut l))| { l.retain(&ok); d.shuffle(&mut l); l.truncate(14); l.iter().map(|v| song(v, "chance", if list.is_empty() { format!("Pure chance · {mood}") } else { format!("Pure chance · {mood}, from “{list}”") })).collect::<Vec<_>>() }).collect();
    let own = yours(lost);
    (wheel("listen", vec![{ let n = share(&own); (own, n) }, (like, 7), (chance, 8)], mem, d), lost)
}
/// Songs out of any playlist of a mood: (the playlist, its songs).
async fn from_mood(app: &App, params: &str, turn: usize) -> (String, Vec<Value>) {
    let p = crate::yt::music_mood(app, params).await.unwrap_or(Value::Null);
    let all: Vec<Value> = p["shelves"].as_array().into_iter().flatten().flat_map(|sh| sh["items"].as_array().cloned().unwrap_or_default()).collect();
    let (songs, lists): (Vec<Value>, Vec<Value>) = all.into_iter().filter(|v| !s(v, "id").is_empty()).partition(|v| matches!(s(v, "kind"), "song" | "video"));
    let lists: Vec<&Value> = lists.iter().filter(|v| matches!(s(v, "kind"), "playlist" | "album")).collect();
    if lists.is_empty() || (!songs.is_empty() && turn % 3 == 0) { return (String::new(), songs); }
    let l = lists[turn / 3 % lists.len()];
    match crate::yt::music_part(app, s(l, "id")).await { Ok(v) if v["songs"].as_array().is_some_and(|x| !x.is_empty()) => (s(l, "title").to_string(), v["songs"].as_array().cloned().unwrap_or_default()), _ => (String::new(), songs) }
}

// ---------------------------------------------------------------- asked by the app

const KINDS: [&str; 3] = ["watch", "read", "listen"];
fn kind(k: Option<&str>) -> &'static str { KINDS.iter().find(|x| Some(**x) == k).copied().unwrap_or("watch") }

pub async fn get(State(app): State<App>, Query(mut q): Query<HashMap<String, String>>) -> std::result::Result<Json<Value>, ApiErr> {
    let kind = kind(q.get("kind").map(String::as_str));
    // What may come up stays as you left it (the time you have doesn't: that's another one every evening).
    let at = format!("pick_want_{kind}");
    if q.contains_key("from") {
        let keep: HashMap<&String, &String> = q.iter().filter(|(k, v)| ["from", "what", "genre", "rating", "years"].contains(&k.as_str()) && !v.is_empty()).collect();
        app.db.set_kv(&at, &serde_json::to_string(&keep).unwrap_or_default());
    } else if let Some(old) = app.db.kv(&at).and_then(|t| serde_json::from_str::<HashMap<String, String>>(&t).ok()) { for (k, v) in old { q.entry(k).or_insert(v); } }
    let w = Want::of(&q);
    let mut d = Dice::new();
    let mem = Memory::read(&app, kind);
    let (l, lost) = match kind { "read" => read(&app, &w, &mem, &mut d).await, "listen" => listen(&app, &w, &mem, &mut d).await, _ => watch(&app, &w, &mem, &mut d).await };
    let genres: Vec<String> = if kind == "watch" {
        let mut n: HashMap<String, usize> = HashMap::new();
        for l in addons::lists(&app).iter().filter(|l| matches!(s(l, "type"), "movie" | "series" | "anime")) { for g in l["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()).filter(|g| !is_year(g) && g.chars().count() < 20) { *n.entry(g.to_string()).or_default() += 1; } }
        let mut v: Vec<_> = n.into_iter().collect(); v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0))); v.truncate(30); let mut v: Vec<String> = v.into_iter().map(|x| x.0).collect(); v.sort(); v
    } else { vec![] };
    let past: i64 = app.db.conn().query_row("SELECT COUNT(*) FROM picked WHERE kind=?1", [kind], |r| r.get(0)).unwrap_or(0);
    let one = stop(&l, &mem, &mut d);
    Ok(Json(json!({ "cards": l, "pick": one, "lost": lost, "genres": genres, "past": past,
        "want": { "from": w.from, "what": w.what, "genre": w.genre, "rating": q.get("rating").cloned().unwrap_or_default(), "years": q.get("years").cloned().unwrap_or_default() } })))
}
/// {"kind", "shown": [keys], "landed": key, "never": bool}: the wheel stopped. {"kind", "forget": true}: start over.
pub async fn post(State(app): State<App>, Json(b): Json<Value>) -> Json<Value> {
    let kind = kind(b["kind"].as_str());
    if b["forget"] == true { let _ = app.db.conn().execute("DELETE FROM picked WHERE kind=?1", [kind]); return Json(json!({ "ok": true })); }
    let shown: Vec<i64> = b["shown"].as_array().into_iter().flatten().filter_map(|k| k.as_i64()).take(100).collect();
    if b["undo"] == true { if let Some(k) = b["landed"].as_i64() { let _ = app.db.conn().execute("UPDATE picked SET landed=?1 WHERE key=?2", [crate::db::now(), k]); } return Json(json!({ "ok": true })); }
    came(&app, kind, &shown, b["landed"].as_i64(), b["never"] == true);
    Json(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times() {
        assert_eq!((minutes("142 min"), minutes("1h 52min"), minutes("2 h"), minutes("45m"), minutes(""), minutes("N/A")), (Some(142), Some(112), Some(120), Some(45), None, None));
        assert_eq!((length(45), length(120), length(142)), ("45 min".into(), "2 h".into(), "2 h 22 min".into()));
    }
    #[test]
    fn fits_the_time() {
        let m = json!({ "id": "tt1", "type": "movie", "name": "Long One", "runtime": "142 min", "releaseInfo": "1999", "imdbRating": "7.1" });
        let k = HashSet::new();
        let w = |minutes, rating, years| Want { minutes, rating, years, ..Default::default() };
        let t = |m: &Value, w: Want, k: &HashSet<String>| title_card(m, &w, "like", String::new(), k);
        assert!(t(&m, w(40, 0.0, (0, 0)), &k).is_none());
        assert_eq!(t(&m, w(0, 0.0, (0, 0)), &k).unwrap()["sub"], "Movie · 1999 · 2 h 22 min · ★ 7.1");
        assert!(t(&json!({ "id": "tt2", "type": "series", "name": "Short" }), w(40, 0.0, (0, 0)), &k).is_some());
        assert!(t(&m, w(0, 0.0, (0, 0)), &HashSet::from(["tt1".to_string()])).is_none());
        // rated and from when you asked for; what isn't known doesn't fit
        assert!(t(&m, w(0, 7.0, (1980, 1999)), &k).is_some() && t(&m, w(0, 8.0, (0, 0)), &k).is_none() && t(&m, w(0, 0.0, (2000, 2009)), &k).is_none());
        assert!(t(&json!({ "id": "tt2", "type": "series", "name": "Short" }), w(0, 7.0, (0, 0)), &k).is_none());
        assert_eq!((year(&json!({ "releaseInfo": "2019–2023" })), year(&json!({ "year": 1987 })), year(&json!({}))), (2019, 1987, 0));
    }
    #[test]
    fn real_chance() {
        let mut d = Dice::new(); let mut v: Vec<i32> = (0..50).collect(); d.shuffle(&mut v); let mut w = v.clone(); w.sort(); assert!(v != w && w == (0..50).collect::<Vec<_>>());
        // two that start at the same moment don't do the same
        assert_ne!((0..8).map(|_| d.to(1000)).collect::<Vec<_>>(), { let mut e = Dice::new(); (0..8).map(|_| e.to(1000)).collect::<Vec<_>>() });
        // every number as often; a heavy one more often, one that weighs nothing never
        let mut n = [0; 6]; for _ in 0..60_000 { n[d.to(6)] += 1; } assert!(n.iter().all(|x| (9_500..10_500).contains(x)), "{n:?}");
        let mut n = [0; 3]; for _ in 0..40_000 { n[d.weighed(&[1.0, 0.0, 3.0]).unwrap()] += 1; } assert!(n[1] == 0 && (9_400..10_600).contains(&n[0]), "{n:?}");
        assert_eq!((d.weighed(&[]), d.weighed(&[0.0])), (None, None));
    }
    #[test]
    fn a_big_library() {
        let app = crate::test_app();
        // 300 shows of 60 episodes, of which the first two are seen: every show is there, with its third
        { let c = app.db.conn(); c.execute_batch("BEGIN").unwrap();
          for s in 1..=300 { c.execute("INSERT INTO sources(id,url,title,kind) VALUES(?1,?2,?3,'show')", rusqlite::params![s, format!("http://x/{s}"), format!("Show {s}")]).unwrap();
            for e in (1..=60).rev() { c.execute("INSERT INTO items(source_id,url,title,idx,season,episode,watched,meta_type) VALUES(?1,?2,?3,?4,1,?4,?5,'series')", rusqlite::params![s, format!("http://x/{s}/{e}"), format!("E{e}"), e, (e < 3) as i64]).unwrap(); } }
          c.execute_batch("COMMIT").unwrap(); }
        let l = mine(&app, &Want::default(), &HashMap::new(), false);
        assert_eq!(l.len(), 300); assert!(l.iter().all(|c| s(c, "sub").starts_with("Season 1, episode 3")), "{:?}", l[0]);
    }
    #[test]
    fn learns_how_deep() {
        let mut p = Depths(HashMap::new()); let mut d = Dice::new();
        p.learn("a", 0, 40); assert_eq!(p.0["a"], (40, 800));
        assert!((0..300).all(|_| { let x = p.place("a", false, &mut d); x % 40 == 0 && x < 800 }));
        p.learn("a", 400, 0); assert_eq!(p.0["a"].1, 400); assert!((0..300).all(|_| p.place("a", false, &mut d) < 400));
        p.learn("a", 360, 40); assert_eq!(p.0["a"].1, 560); // (there was something at the end after all: further next time)
        p.learn("b", 0, 3); assert!((0..50).all(|_| p.place("b", true, &mut d) < 800));
        // close to the top comes up more often, but not only that
        let near: Vec<usize> = (0..4000).map(|_| p.place("c", true, &mut d)).collect();
        assert!(near.iter().filter(|x| **x < 200).count() > 1700 && near.iter().any(|x| *x >= 700));
    }
    #[test]
    fn nothing_twice() {
        let mut d = Dice::new();
        let now = crate::db::now();
        let c = |i: usize, why: &str| card(&format!("Title {i}"), String::new(), "", why, String::new(), Value::Null);
        // A big supply: a hundred spins and never the same one, not even on the wheel.
        let mut mem = Memory(HashMap::new());
        for _ in 0..100 {
            let l = wheel("watch", vec![((0..3000).map(|i| c(i, "chance")).collect(), 14)], &mem, &mut d);
            assert_eq!(l.len(), 14);
            for x in &l { assert!(!mem.0.contains_key(&x["key"].as_i64().unwrap())); }
            let at = stop(&l, &mem, &mut d);
            for (i, x) in l.iter().enumerate() { mem.0.insert(x["key"].as_i64().unwrap(), (now, if i == at { now } else { 0 })); }
        }
        // A small one: all of them come by before one does again.
        let mut mem = Memory(HashMap::new()); let mut order = vec![];
        for n in 0..12 {
            let l = wheel("watch", vec![((0..4).map(|i| c(i, "mine")).collect(), 5)], &mem, &mut d);
            assert_eq!(l.len(), 4);
            let at = stop(&l, &mem, &mut d); let k = l[at]["key"].as_i64().unwrap(); order.push(k);
            for x in &l { let e = mem.0.entry(x["key"].as_i64().unwrap()).or_insert((0, 0)); e.0 = now - 1000 + n; } mem.0.get_mut(&k).unwrap().1 = now - 1000 + n;
        }
        assert!(order.windows(2).all(|w| w[0] != w[1]) && order.iter().collect::<HashSet<_>>().len() == 4, "{order:?}");
        // Twenty-seven songs are all there is: it goes round, and one of the last eight never comes back.
        let mut mem = Memory(HashMap::new()); let mut order: Vec<i64> = vec![];
        for n in 0..120 {
            let l = wheel("listen", vec![((0..27).map(|i| c(i, "mine")).collect(), 5)], &mem, &mut d);
            let at = stop(&l, &mem, &mut d); let k = l[at]["key"].as_i64().unwrap();
            assert!(!order.iter().rev().take(8).any(|x| *x == k), "{n}: {k} {order:?}"); order.push(k);
            for x in &l { mem.0.entry(x["key"].as_i64().unwrap()).or_insert((0, 0)).0 = now - 1000 + n; } mem.0.get_mut(&k).unwrap().1 = now - 1000 + n;
        }
        assert_eq!(order.iter().collect::<HashSet<_>>().len(), 27);
        // "Not for me" never comes back, not even when nothing else is left.
        mem.0.insert(key("watch", &c(0, "mine")), (now, NEVER));
        assert_eq!(wheel("watch", vec![((0..4).map(|i| c(i, "mine")).collect(), 5)], &mem, &mut d).len(), 3);
        mem.0.clear(); mem.0.insert(key("watch", &c(0, "mine")), (now, NEVER));
        // Yours come back sooner than others.
        let k = key("watch", &c(1, "mine")); mem.0.insert(k, (now - 2 * 86_400, 0));
        assert!(mem.fresh(k, true) && !mem.fresh(k, false));
        // the same title from another add-on is the same one; the same song by somebody else isn't
        assert_eq!(key("watch", &json!({ "title": "Tide Tables" })), key("watch", &json!({ "title": "Tide  tables!" })));
        assert_ne!(key("listen", &json!({ "title": "Copper", "sub": "A" })), key("listen", &json!({ "title": "Copper", "sub": "B" })));
    }
}

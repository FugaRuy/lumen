//! "Pick for me": a handful of things to watch, read or listen to. Some of them are already yours, some are like what you
//! play a lot, and some are pure chance. The app spins through them and stops at one.
use crate::{addons, api::ApiErr, App};
use axum::{extract::{Query, State}, Json};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Chance without a library: good enough to shuffle a list.
pub struct Dice(u64);
impl Default for Dice {
    fn default() -> Self {
        Self::new()
    }
}

impl Dice {
    pub fn new() -> Self { let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1); Dice(t ^ 0x9e37_79b9_7f4a_7c15) }
    pub fn to(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; if n == 0 { 0 } else { ((self.0 >> 11) % n as u64) as usize } }
    pub fn shuffle<T>(&mut self, v: &mut [T]) { for i in (1..v.len()).rev() { let j = self.to(i + 1); v.swap(i, j); } }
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

// ---------------------------------------------------------------- watching

/// The next thing to see of every show and movie you have.
fn mine(app: &App, max: i64) -> Vec<Value> {
    let c = app.db.conn();
    let Ok(mut q) = c.prepare("SELECT i.id, i.source_id, i.title, i.season, i.episode, i.duration, i.meta_type, s.title, s.kind, s.thumb, i.position, i.last_played
        FROM items i JOIN sources s ON s.id=i.source_id WHERE i.section='' AND i.is_audio=0 AND i.watched=0 AND s.section='' AND (i.meta_type!='' OR s.kind IN ('movie','show','torrent') OR s.url LIKE 'local:%') ORDER BY i.source_id, i.idx LIMIT 5000") else { return vec![] };
    let mut seen = HashSet::new();
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, Option<i64>>(4)?, r.get::<_, Option<f64>>(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, String>(7)?, r.get::<_, String>(9)?, r.get::<_, f64>(10)?)));
    let Ok(rows) = rows else { return vec![] };
    rows.flatten().filter(|r| seen.insert(r.1)).filter_map(|(id, src, title, season, ep, dur, _, show, thumb, pos)| {
        let left = dur.filter(|d| *d > 60.0).map(|d| (((d - if pos < d - 60.0 { pos } else { 0.0 }) / 60.0).round() as i64).max(1));
        if max > 0 && left.is_some_and(|l| l > max + max / 8) { return None; }
        let episode = match (season, ep) { (Some(s), Some(e)) => Some(format!("Season {s}, episode {e}")), _ => None };
        let name = if show.is_empty() || show.starts_with("lumen:") { title.clone() } else { show };
        let sub = [episode, left.map(|l| if pos > 60.0 { format!("{} left", length(l)) } else { length(l) })].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        Some(card(&name, sub, if thumb.is_empty() { "" } else { &thumb }, "mine", "In your library".into(), json!({ "to": "source", "id": src, "item": id, "cover": format!("/api/cover/s/{src}") })))
    }).collect()
}

/// A list of an add-on that can be asked for a genre: (its base and path, type, genres, can skip).
type List = ((String, String), String, Vec<String>, bool);
fn lists(app: &App) -> Vec<List> {
    let mut out = vec![];
    for a in app.db.addons() {
        for c in a.manifest["catalogs"].as_array().into_iter().flatten() {
            let typ = s(c, "type").to_string();
            if !matches!(typ.as_str(), "movie" | "series" | "anime") { continue; }
            let extra: Vec<&Value> = c["extra"].as_array().into_iter().flatten().collect();
            if extra.iter().any(|e| e["isRequired"] == true && e["name"] != "genre") { continue; }
            let genres: Vec<String> = extra.iter().find(|e| e["name"] == "genre").and_then(|e| e["options"].as_array()).into_iter().flatten().filter_map(|g| g.as_str()).filter(|g| !g.chars().all(|c| c.is_ascii_digit())).map(String::from).collect();
            out.push(((a.base.clone(), format!("catalog/{}/{}", crate::words::enc(&typ), crate::words::enc(s(c, "id")))), typ, genres, extra.iter().any(|e| e["name"] == "skip")));
        }
    }
    out
}
async fn ask(app: &App, list: &List, genre: &str, skip: usize) -> Vec<Value> {
    let mut x = vec![];
    if !genre.is_empty() { x.push(format!("genre={}", crate::words::enc(genre))); }
    if skip > 0 && list.3 { x.push(format!("skip={skip}")); }
    let (base, path) = &list.0;
    let url = addons::at(base, &if x.is_empty() { format!("{path}.json") } else { format!("{path}/{}.json", x.join("&")) });
    addons::cached(app, &url).await.ok().and_then(|v| v["metas"].as_array().cloned()).unwrap_or_default()
}
/// What you watch most: genres of the last things you played.
async fn genres(app: &App) -> Vec<String> {
    let ids: Vec<(String, String)> = {
        let c = app.db.conn();
        let r = c.prepare("SELECT DISTINCT meta_type, meta_id FROM items WHERE meta_id!='' AND last_played>0 ORDER BY last_played DESC LIMIT 60").and_then(|mut q| q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map(|r| r.flatten().collect::<Vec<_>>())).unwrap_or_default();
        let mut seen = HashSet::new();
        r.into_iter().map(|(t, i)| (if t == "episode" { "series".into() } else { t }, addons::split_video_id(&i).0)).filter(|x| seen.insert(x.1.clone())).take(8).collect()
    };
    let metas = futures::future::join_all(ids.iter().map(|(t, i)| addons::meta(app, t, i))).await;
    let mut n: HashMap<String, usize> = HashMap::new();
    for m in metas.into_iter().flatten() { for g in m["genres"].as_array().or(m["genre"].as_array()).into_iter().flatten().filter_map(|g| g.as_str()) { *n.entry(g.to_string()).or_default() += 1; } }
    let mut v: Vec<(String, usize)> = n.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter().map(|x| x.0).take(4).collect()
}
fn title_card(m: &Value, max: i64, why: &str, because: String, known: &HashSet<String>) -> Option<Value> {
    let (id, name) = (s(m, "id"), s(m, "name"));
    if id.is_empty() || name.is_empty() || known.contains(id) { return None; }
    let run = minutes(s(m, "runtime"));
    // Not known is fine for a show (an episode is short), not for a movie when there's little time.
    if max > 0 && run.map_or(m["type"] == "movie" && max < 100, |r| r > max + max / 8) { return None; }
    let year = m["releaseInfo"].as_str().or(m["year"].as_str()).unwrap_or("");
    let kind = if m["type"] == "movie" { "Movie" } else { "Show" };
    let sub = [Some(kind.to_string()), (!year.is_empty()).then(|| year.to_string()), run.map(|r| if kind == "Show" { format!("{} an episode", length(r)) } else { length(r) }), m["imdbRating"].as_str().filter(|r| !r.is_empty()).map(|r| format!("★ {r}"))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    Some(card(name, sub, s(m, "poster"), why, because, json!({ "to": "show", "type": m["type"], "id": id, "name": name, "poster": m["poster"] })))
}
async fn watch(app: &App, max: i64, d: &mut Dice) -> Vec<Value> {
    let mut own = mine(app, max);
    d.shuffle(&mut own); own.truncate(4);
    let l = lists(app);
    if l.is_empty() { return own; }
    let known: HashSet<String> = { let c = app.db.conn(); c.prepare("SELECT DISTINCT meta_id FROM items WHERE meta_id!=''").and_then(|mut q| q.query_map([], |r| r.get::<_, String>(0)).map(|r| r.flatten().map(|i| addons::split_video_id(&i).0).collect())).unwrap_or_default() };
    let love = genres(app).await;
    let mut asks: Vec<(usize, String, usize, bool)> = vec![];
    for g in &love { let fit: Vec<usize> = (0..l.len()).filter(|i| l[*i].2.iter().any(|x| x == g)).collect(); if !fit.is_empty() { asks.push((fit[d.to(fit.len())], g.clone(), 0, true)); } }
    for _ in 0..3 { let i = d.to(l.len()); let g = if l[i].2.is_empty() { String::new() } else { l[i].2[d.to(l[i].2.len())].clone() }; asks.push((i, g, 100 * d.to(4), false)); }
    let got = futures::future::join_all(asks.iter().map(|a| ask(app, &l[a.0], &a.1, a.2))).await;
    let mut names: HashSet<String> = own.iter().map(|c| s(c, "title").to_lowercase()).collect();
    let (mut like, mut chance) = (vec![], vec![]);
    for (a, mut metas) in asks.iter().zip(got) {
        d.shuffle(&mut metas);
        let because = if a.3 { format!("You often watch {}", a.1.to_lowercase()) } else if a.1.is_empty() { "Pure chance".into() } else { format!("Pure chance · {}", a.1) };
        for m in metas.iter().filter_map(|m| title_card(m, max, if a.3 { "like" } else { "chance" }, because.clone(), &known)).filter(|c| names.insert(s(c, "title").to_lowercase())).take(3) { if a.3 { like.push(m) } else { chance.push(m) } }
    }
    d.shuffle(&mut like); like.truncate(5); d.shuffle(&mut chance); chance.truncate(if like.is_empty() { 8 } else { 4 });
    own.into_iter().chain(like).chain(chance).collect()
}

// ---------------------------------------------------------------- reading

async fn read(app: &App, d: &mut Dice) -> Vec<Value> {
    let mut own: Vec<Value> = {
        let c = app.db.conn();
        let mut seen = HashSet::new();
        c.prepare("SELECT i.id, i.source_id, i.title, i.section, s.title, s.url FROM items i JOIN sources s ON s.id=i.source_id WHERE i.section IN ('manga','novel','book','comic') AND i.watched=0 AND (i.section!='manga' OR s.in_library=1 OR i.status='done') ORDER BY i.source_id, i.chap_num, i.idx LIMIT 20000")
            .and_then(|mut q| q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?))).map(|r| r.flatten().collect::<Vec<_>>())).unwrap_or_default().into_iter()
            .filter(|r| r.5.starts_with("lumen:") || seen.insert(r.1))
            .map(|(id, src, title, section, show, url)| if url.starts_with("lumen:") { card(&title, "Book".into(), "", "mine", "On your shelf".into(), json!({ "to": "read", "id": id, "cover": format!("/api/cover/i/{id}") })) }
                else { card(&show, title, "", "mine", "In your library".into(), json!({ "to": "read", "id": id, "cover": if section == "manga" { format!("/api/manga/cover/{src}") } else { format!("/api/cover/s/{src}") } })) }).collect()
    };
    d.shuffle(&mut own); own.truncate(5);
    let mut names: HashSet<String> = own.iter().map(|c| s(c, "title").to_lowercase()).collect();
    let mut src: Vec<crate::msrc::Src> = crate::manga::all_sources(app).into_iter().filter(|s| s.has_popular && !s.nsfw).collect();
    d.shuffle(&mut src); src.truncate(3);
    let pages: Vec<(u32, bool)> = src.iter().enumerate().map(|(i, _)| if i == 0 { (1, true) } else { (2 + d.to(12) as u32, false) }).collect();
    let got = futures::future::join_all(src.iter().zip(&pages).map(|(s, p)| async move { tokio::time::timeout(std::time::Duration::from_secs(12), crate::manga::cards(app, s, p.0)).await.unwrap_or_default() })).await;
    for ((s0, p), mut l) in src.iter().zip(&pages).zip(got) {
        d.shuffle(&mut l);
        own.extend(l.into_iter().filter(|c| names.insert(s(c, "title").to_lowercase())).take(4).map(|c| card(s(&c, "title"), format!("Manga · {}", s0.name), s(&c, "cover"), if p.1 { "like" } else { "chance" }, if p.1 { format!("Popular on {}", s0.name) } else { "Pure chance".into() },
            json!({ "to": "manga-new", "src": s0.id, "url": c["url"], "title": c["title"], "cover_src": c["cover_src"], "id": c["id"] }))));
    }
    // Free books, by a word drawn from a hat.
    const HAT: [&str; 24] = ["sea", "ghost", "island", "detective", "moon", "dragon", "journey", "secret", "castle", "murder", "machine", "wolf", "garden", "pirate", "winter", "star", "tower", "forest", "king", "desert", "adventure", "mystery", "witch", "time"];
    let w = HAT[d.to(HAT.len())];
    if let Ok(Ok(v)) = tokio::time::timeout(std::time::Duration::from_secs(12), crate::books::gutenberg(app, w)).await {
        let mut v = v; d.shuffle(&mut v);
        own.extend(v.into_iter().filter(|b| !s(b, "title").is_empty() && names.insert(s(b, "title").to_lowercase())).take(if src.is_empty() { 6 } else { 3 }).map(|b| card(s(&b, "title"), ["Free book".to_string(), s(&b, "author").to_string()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "), s(&b, "thumb"), "chance", "Pure chance".into(), json!({ "to": "find-book", "q": b["title"] }))));
    }
    own
}

// ---------------------------------------------------------------- listening

async fn listen(app: &App, d: &mut Dice) -> Vec<Value> {
    let song = |v: &Value, why: &str, because: &str| card(s(v, "title"), s(v, "artist").to_string(), s(v, "thumb"), why, because.into(), json!({ "to": "song", "v": v }));
    let mut own: Vec<Value> = crate::yt::music_recent(app, 40);
    d.shuffle(&mut own);
    let mut out: Vec<Value> = own.iter().take(3).map(|v| song(v, "mine", "You played it before")).collect();
    if let Ok(v) = crate::taste::for_you(app, false).await { let mut l = v["songs"].as_array().cloned().unwrap_or_default(); d.shuffle(&mut l); out.extend(l.iter().take(5).map(|v| song(v, "like", "Fits what you listen to"))); }
    if let Ok(m) = crate::collection::moods(app).await {
        if !m.is_empty() {
            let m = &m[d.to(m.len())];
            if let Ok(p) = crate::yt::music_mood(app, s(m, "params")).await {
                let mut l: Vec<Value> = p["shelves"].as_array().or(p.as_array()).into_iter().flatten().flat_map(|sh| sh["items"].as_array().cloned().unwrap_or_default()).collect();
                d.shuffle(&mut l);
                out.extend(l.iter().take(4).map(|v| card(s(v, "title"), s(v, "artist").to_string(), s(v, "thumb"), "chance", format!("Pure chance · {}", s(m, "title")), json!({ "to": "song", "v": v }))));
            }
        }
    }
    let mut names = HashSet::new();
    out.retain(|c| !s(c, "title").is_empty() && names.insert(format!("{}{}", s(c, "title"), s(c, "sub")).to_lowercase()));
    out
}

pub async fn get(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> std::result::Result<Json<Value>, ApiErr> {
    let mut d = Dice::new();
    let max = q.get("minutes").and_then(|m| m.parse().ok()).unwrap_or(0);
    let mut l = match q.get("kind").map(String::as_str) { Some("read") => read(&app, &mut d).await, Some("listen") => listen(&app, &mut d).await, _ => watch(&app, max, &mut d).await };
    d.shuffle(&mut l);
    // Yours, something like it, or chance: each as likely, however long their lists are.
    let mut kinds: Vec<&str> = l.iter().map(|c| s(c, "why")).collect(); kinds.sort(); kinds.dedup();
    let one = if kinds.is_empty() { 0 } else { let k = kinds[d.to(kinds.len())]; let of: Vec<usize> = (0..l.len()).filter(|i| l[*i]["why"] == k).collect(); of[d.to(of.len())] };
    Ok(Json(json!({ "cards": l, "pick": one })))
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
        let m = json!({ "id": "tt1", "type": "movie", "name": "Long One", "runtime": "142 min", "releaseInfo": "1999" });
        let k = HashSet::new();
        assert!(title_card(&m, 40, "like", String::new(), &k).is_none());
        assert_eq!(title_card(&m, 0, "like", String::new(), &k).unwrap()["sub"], "Movie · 1999 · 2 h 22 min");
        assert!(title_card(&json!({ "id": "tt2", "type": "series", "name": "Short" }), 40, "like", String::new(), &k).is_some());
        assert!(title_card(&m, 0, "like", String::new(), &HashSet::from(["tt1".to_string()])).is_none());
        let mut d = Dice::new(); let mut v: Vec<i32> = (0..50).collect(); d.shuffle(&mut v); let mut w = v.clone(); w.sort(); assert!(v != w && w == (0..50).collect::<Vec<_>>());
    }
}

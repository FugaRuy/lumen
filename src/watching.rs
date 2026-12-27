//! "Continue watching": one line for everything you're in the middle of. The episode you stopped in, or, when you finished
//! one, the next: from your library, or for a show you stream from an add-on the one its list says comes next.
use crate::addons::{aired, meta, split_video_id};
use crate::db::{now, Item, ItemQuery};
use crate::App;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Going {
    /// What it's about, for "take it out": "t:tt123" (a title), "s:5" (something from your library) or "i:9" (one video).
    pub key: String,
    /// Half watched, or the next one of a show that's in the library.
    pub item: Option<Item>,
    /// The next episode of a show you stream: { typ, base, vid, season, episode, name, show, poster, thumb }.
    pub ahead: Option<Value>,
    /// The one before it is finished; this one isn't started.
    pub next: bool,
    pub at: i64,
}

/// Which show, film or list something belongs to.
pub fn key_of(it: &Item, kind: &str) -> String {
    match (&it.meta_id, it.source_id) {
        (Some(m), _) if !m.is_empty() => format!("t:{}", split_video_id(m).0),
        // (episodes of a show and videos of a playlist follow each other; what a channel makes doesn't)
        (_, Some(s)) if follows(it, kind) || kind == "podcast" => format!("s:{s}"),
        _ => format!("i:{}", it.id),
    }
}
fn follows(it: &Item, kind: &str) -> bool { matches!(kind, "show" | "series") || kind == "playlist" || it.episode.is_some() && !matches!(kind, "feed" | "podcast" | "channel") }

fn hidden(app: &App) -> HashMap<String, i64> { app.db.kv("continue.out").and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }
/// "Take it out of Continue watching": until you watch something of it again.
pub fn hide(app: &App, key: &str, back: bool) {
    let mut h = hidden(app);
    if back { h.remove(key); } else { h.insert(key.into(), now()); }
    // (what's been out for a year is gone from the row by itself)
    h.retain(|_, t| now() - *t < 366 * 86_400);
    app.db.set_kv("continue.out", &json!(h).to_string());
}

/// These are gone from here: nothing says they were taken out either.
pub fn unhide(app: &App, keys: &[String]) {
    let mut h = hidden(app);
    let n = h.len();
    h.retain(|k, _| !keys.contains(k));
    if h.len() != n { app.db.set_kv("continue.out", &json!(h).to_string()); }
}

/// Everything you're in the middle of, the latest first. Of shows in the second list the next episode isn't known yet
/// (or not any more): `look_up` asks, and then this has it.
pub fn going(app: &App, limit: usize) -> (Vec<Going>, Vec<(String, String)>) {
    let mut ask = vec![];
    let items = app.db.items(&ItemQuery { status: Some("played".into()), sort: Some("played".into()), limit: Some(1500), ..Default::default() }).unwrap_or_default();
    let kinds: HashMap<i64, String> = app.db.sources().unwrap_or_default().into_iter().map(|s| (s.id, s.kind)).collect();
    let (out, mut seen, mut list) = (hidden(app), HashSet::new(), vec![]);
    for it in items {
        if list.len() >= limit { break; }
        let kind = it.source_id.and_then(|s| kinds.get(&s)).map(String::as_str).unwrap_or("");
        let key = key_of(&it, kind);
        if !it.watched && it.position <= 5.0 { continue; } // (only looked at: what you were in before it still counts)
        if !seen.insert(key.clone()) || out.get(&key).is_some_and(|t| it.last_played <= *t) { continue; }
        let at = it.last_played;
        if !it.watched { list.push(Going { key, item: Some(it), ahead: None, next: false, at }); continue; }
        if !follows(&it, kind) && it.meta_type.as_deref().is_none_or(|t| t == "movie") { continue; }
        let streamed = it.meta_id.as_deref().filter(|m| split_video_id(m).2.is_some());
        let g = |item, ahead| Going { key: key.clone(), item, ahead, next: true, at };
        match streamed.map(|vid| known(app, it.meta_type.as_deref().unwrap_or("series"), vid, &mut ask)) {
            Some(Known::Next(v)) => match app.db.items_for_title(v["vid"].as_str().unwrap_or("")).into_iter().find(|i| i.meta_id.as_deref() == v["vid"].as_str()) {
                Some(i) => list.push(g(Some(i), None)),
                None => list.push(g(None, Some(v))),
            },
            Some(Known::Last) => {}
            // No add-on says what comes next: the next one you have.
            _ => if let Some(i) = after(app, &it) { list.push(g(Some(i), None)); },
        }
    }
    (list, ask)
}
/// Asks what comes next in these shows; true when there's something new.
pub async fn look_up(app: &App, shows: Vec<(String, String)>) -> bool {
    let mut set = tokio::task::JoinSet::new();
    for (typ, vid) in shows.into_iter().take(12) { let app = app.clone(); set.spawn(async move { find_next(&app, &typ, &vid).await }); }
    let mut any = false;
    while let Some(r) = set.join_next().await { any |= r.unwrap_or(false); }
    any
}

/// The first one after this that you haven't seen, in your library.
fn after(app: &App, it: &Item) -> Option<Item> {
    let l = app.db.items(&ItemQuery { source: it.source_id, sort: Some("order".into()), limit: Some(100_000), ..Default::default() }).ok()?;
    let n = l.iter().position(|x| x.id == it.id)?;
    l.into_iter().skip(n + 1).find(|x| !x.watched)
}

enum Known { Next(Value), Last, Asked }
/// What comes after this episode, as the add-ons said before.
fn known(app: &App, typ: &str, vid: &str, ask: &mut Vec<(String, String)>) -> Known {
    let base = split_video_id(vid).0;
    let v: Value = app.db.kv(&format!("next:{base}")).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let old = crate::clock::ago(v["at"].as_i64().unwrap_or(0)) > 6 * 3600;
    if v["after"] == vid {
        if v["vid"].is_string() { return Known::Next(v); }
        if !old { return Known::Last; }
    }
    ask.push((typ.into(), vid.into()));
    if v["after"] == vid { Known::Last } else { Known::Asked }
}

/// You finished an episode: which one is next is looked up right away, so it's there when you come back to Watch.
pub async fn find_next(app: &App, typ: &str, vid: &str) -> bool {
    let base = split_video_id(vid).0;
    static BUSY: parking_lot::Mutex<Option<HashSet<String>>> = parking_lot::const_mutex(None);
    if !BUSY.lock().get_or_insert_default().insert(base.clone()) { return false; }
    let mut new = false;
    if let Ok(m) = meta(app, typ, &base).await {
        let have = app.db.items_for_title(&base);
        let mut watched: HashSet<String> = have.iter().filter(|i| i.watched).filter_map(|i| i.meta_id.clone()).collect();
        watched.extend(app.db.seen(&base));
        let v = match pick_next(&m, vid, &watched) {
            Some(e) => json!({ "after": vid, "at": now(), "typ": typ, "base": base, "vid": e["id"], "season": e["season"], "episode": e["episode"], "name": e["title"].as_str().or(e["name"].as_str()).unwrap_or(""), "show": m["name"], "poster": m["poster"], "thumb": e["thumbnail"] }),
            None if m["videos"].as_array().is_some_and(|v| !v.is_empty()) => json!({ "after": vid, "at": now() }),
            None => Value::Null,
        };
        if !v.is_null() { new = v["vid"].is_string(); app.db.set_kv(&format!("next:{base}"), &v.to_string()); }
    }
    BUSY.lock().get_or_insert_default().remove(&base);
    new
}

/// The first episode after this one that's out and that you haven't seen (specials come along only among specials).
fn pick_next(m: &Value, vid: &str, watched: &HashSet<String>) -> Option<Value> {
    let n = |v: &Value, k: &str| v[k].as_i64().unwrap_or(0);
    let mut eps: Vec<&Value> = m["videos"].as_array()?.iter().collect();
    let special = eps.iter().find(|v| v["id"] == vid).is_some_and(|v| n(v, "season") == 0);
    eps.retain(|v| (n(v, "season") == 0) == special);
    eps.sort_by_key(|v| (n(v, "season"), n(v, "episode")));
    let at = eps.iter().position(|v| v["id"] == vid)?;
    eps.into_iter().skip(at + 1).find(|v| aired(v, None) && !watched.contains(v["id"].as_str().unwrap_or(""))).cloned()
}

/// Where to go on in a list of episodes or chapters, in their order: the one you're in, else the first new one after what
/// you saw last, else the first new one. (Starting at season 3 doesn't mean season 1 is next.)
/// Each: (finished, started, when you last opened it).
pub fn go_on(l: &[(bool, bool, i64)]) -> Option<usize> {
    if let Some((i, _)) = l.iter().enumerate().filter(|(_, x)| !x.0 && x.1).max_by_key(|(i, x)| (x.2, std::cmp::Reverse(*i))) { return Some(i); }
    let last = l.iter().enumerate().filter(|(_, x)| x.0 && x.2 > 0).max_by_key(|(i, x)| (x.2, *i)).map(|x| x.0).or_else(|| l.iter().rposition(|x| x.0));
    last.and_then(|n| (n + 1..l.len()).find(|i| !l[*i].0)).or_else(|| l.iter().position(|x| !x.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn where_you_go_on() {
        let (seen, new, half) = (|t| (true, false, t), (false, false, 0), |t| (false, true, t));
        assert_eq!(go_on(&[new, new]), Some(0));
        assert_eq!(go_on(&[seen(1), seen(2), new, new]), Some(2));
        // started at the fourth: the fifth is next, not the first
        assert_eq!(go_on(&[new, new, new, seen(9), new]), Some(4));
        // half watched wins; of two, the last one you were in
        assert_eq!(go_on(&[half(3), seen(5), half(4), new]), Some(2));
        // marked as watched by hand, and the last of a season seen: what's left before it
        assert_eq!(go_on(&[seen(0), new, seen(0)]), Some(1));
        assert_eq!(go_on(&[seen(1), seen(2)]), None);
        assert_eq!(go_on(&[]), None);
    }
    #[test]
    fn next_of_a_show() {
        let m = json!({ "videos": [
            { "id": "tt1:0:1", "season": 0, "episode": 1 }, { "id": "tt1:1:2", "season": 1, "episode": 2 }, { "id": "tt1:1:1", "season": 1, "episode": 1 },
            { "id": "tt1:2:1", "season": 2, "episode": 1 }, { "id": "tt1:2:2", "season": 2, "episode": 2, "released": "2999-01-01T00:00:00.000Z" }] });
        let id = |after: &str, seen: &[&str]| pick_next(&m, after, &seen.iter().map(|s| s.to_string()).collect()).map(|v| v["id"].as_str().unwrap().to_string());
        assert_eq!(id("tt1:1:1", &[]).as_deref(), Some("tt1:1:2"));
        assert_eq!(id("tt1:1:1", &["tt1:1:2"]).as_deref(), Some("tt1:2:1"));
        assert_eq!(id("tt1:2:1", &[]), None); // not out yet
        assert_eq!(id("tt1:0:1", &[]), None);
        assert_eq!(id("tt1:9:9", &[]), None);
    }
}

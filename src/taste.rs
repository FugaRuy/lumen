//! Music that fits you: songs picked from what you play and the artists you said you like, instead of
//! YouTube Music's general charts. Built from its "radio" of a few songs of yours, minus what you turned down.

use crate::{yt, App};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

fn low(s: &str) -> String { s.trim().to_lowercase() }
/// The first artist of "A, B & C" (a song with guests still counts as theirs).
pub fn first_artist(s: &str) -> String { low(s.split([',', '&', '•', '·']).next().unwrap_or(s).split(" feat").next().unwrap_or(s)) }

/// {"likes": [names], "no_songs": [ids], "no_artists": [names]}
pub fn taste(app: &App) -> Value {
    let v: Value = app.db.kv("music_taste").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(json!({}));
    let l = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    json!({ "likes": l("likes"), "no_songs": l("no_songs"), "no_artists": l("no_artists") })
}

/// `what`: like | unlike | no_song | no_artist | yes_artist | reset
pub fn change(app: &App, what: &str, value: &str) -> Value {
    let mut t = taste(app);
    let value = value.trim();
    let (key, on) = match what { "like" => ("likes", true), "unlike" => ("likes", false), "no_song" => ("no_songs", true), "no_artist" => ("no_artists", true), "yes_artist" => ("no_artists", false), "reset" => { t = json!({ "likes": [], "no_songs": [], "no_artists": [] }); ("", false) } _ => return t };
    if !key.is_empty() && !value.is_empty() {
        let l = t[key].as_array_mut().expect("made above");
        l.retain(|x| low(x.as_str().unwrap_or("")) != low(value));
        if on { l.push(json!(value)); }
        // Liking an artist takes back an earlier "not this artist", and the other way round.
        if on && key != "no_songs" { if let Some(o) = t[if key == "likes" { "no_artists" } else { "likes" }].as_array_mut() { o.retain(|x| low(x.as_str().unwrap_or("")) != low(value)); } }
    }
    app.db.set_kv("music_taste", &t.to_string());
    // Songs already picked: what was turned down goes at once; another taste means a new list.
    let mut kept: Value = app.db.kv("music_foryou").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    match (what, kept["songs"].as_array_mut()) {
        ("no_song", Some(l)) => l.retain(|s| low(s["id"].as_str().unwrap_or("")) != low(value)),
        ("no_artist", Some(l)) => l.retain(|s| first_artist(s["artist"].as_str().unwrap_or("")) != first_artist(value)),
        _ => kept = Value::Null,
    }
    app.db.set_kv("music_foryou", &if kept.is_null() { String::new() } else { kept.to_string() });
    t
}

/// The songs to show. `fresh`: new ones, otherwise the last ones (at once, also without internet) if they aren't old.
pub async fn for_you(app: &App, fresh: bool) -> Result<Value> {
    let t = taste(app);
    let recent = yt::music_recent(app, 40);
    let reply = |songs: Value| json!({ "songs": songs, "recent": yt::listen_again(app, 12), "likes": t["likes"], "empty": recent.is_empty() && t["likes"].as_array().is_none_or(|l| l.is_empty()) });
    let kept: Value = app.db.kv("music_foryou").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let have = kept["songs"].as_array().is_some_and(|s| !s.is_empty());
    // (older ones too, with a sign that it's time for others: something to play at once is better than an empty page)
    if !fresh && have {
        let mut r = reply(kept["songs"].clone());
        r["old"] = json!(crate::db::now() - kept["at"].as_i64().unwrap_or(0) > 12 * 3600);
        return Ok(r);
    }
    let seeds = seeds(app, &t, &recent).await;
    if seeds.is_empty() { return Ok(reply(json!([]))); }
    let mixes: Vec<Vec<Value>> = futures::future::join_all(seeds.iter().map(|s| yt::music_radio(app, s))).await.into_iter().filter_map(|r| r.ok()).collect();
    let songs = pick(&mixes, &t, &recent, 24);
    if songs.is_empty() { return Ok(reply(if have { kept["songs"].clone() } else { json!([]) })); }
    app.db.set_kv("music_foryou", &json!({ "at": crate::db::now(), "songs": songs }).to_string());
    Ok(reply(json!(songs)))
}

fn shuffled<T>(mut v: Vec<T>) -> Vec<T> {
    let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
    for i in (1..v.len()).rev() { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; v.swap(i, (seed % (i as u64 + 1)) as usize); }
    v
}

/// Up to five songs to start from: some you played, some of artists you like.
async fn seeds(app: &App, t: &Value, recent: &[Value]) -> Vec<String> {
    let no: HashSet<String> = t["no_artists"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(first_artist).collect();
    let mut seen = HashSet::new();
    let played: Vec<String> = shuffled(recent.iter().take(25).collect()).into_iter()
        .filter(|s| { let a = first_artist(s["artist"].as_str().unwrap_or("")); !no.contains(&a) && seen.insert(a) })
        .filter_map(|s| s["id"].as_str().map(String::from)).collect();
    let likes: Vec<String> = shuffled(t["likes"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect());
    let n_likes = if played.is_empty() { 5 } else { 3 };
    let found = futures::future::join_all(likes.iter().take(n_likes).map(|name| async move {
        let songs = yt::music_search(app, name, "songs").await.unwrap_or_default();
        let own: Vec<&Value> = songs.iter().filter(|s| low(s["artist"].as_str().unwrap_or("")).contains(&low(name))).take(8).collect();
        shuffled(own).first().or(songs.iter().collect::<Vec<_>>().first()).and_then(|s| s["id"].as_str().map(String::from))
    })).await;
    let mut out: Vec<String> = found.into_iter().flatten().collect();
    let room = 5 - out.len().min(5);
    out.extend(played.into_iter().take(room));
    out
}

/// Mixes the lists: mostly artists you know, some new ones, nothing you turned down, no artist over and over.
fn pick(mixes: &[Vec<Value>], t: &Value, recent: &[Value], n: usize) -> Vec<Value> {
    let set = |k: &str| -> HashSet<String> { t[k].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(low).collect() };
    let (no_songs, no_artists, mut known) = (set("no_songs"), set("no_artists"), set("likes"));
    known.extend(recent.iter().map(|s| first_artist(s["artist"].as_str().unwrap_or(""))));
    let just_played: HashSet<&str> = recent.iter().take(5).filter_map(|s| s["id"].as_str()).collect();
    let (mut old, mut new) = (vec![], vec![]);
    let mut seen = HashSet::new();
    for i in 0..mixes.iter().map(Vec::len).max().unwrap_or(0) {
        for m in mixes {
            let Some(s) = m.get(i) else { continue };
            let (id, artist) = (s["id"].as_str().unwrap_or(""), s["artist"].as_str().unwrap_or(""));
            let a = first_artist(artist);
            if id.is_empty() || just_played.contains(id) || no_songs.contains(&low(id)) || no_artists.contains(&a) { continue; }
            if !seen.insert(id.to_string()) || !seen.insert(format!("{}|{a}", low(s["title"].as_str().unwrap_or("")))) { continue; }
            if known.contains(&a) { old.push(s.clone()) } else { new.push(s.clone()) }
        }
    }
    let mut out: Vec<Value> = vec![];
    let mut per: HashMap<String, usize> = HashMap::new();
    let (mut old, mut new) = (old.into_iter(), new.into_iter());
    let mut turn = 0;
    while out.len() < n {
        let next = if turn % 3 < 2 { old.next().or_else(|| new.next()) } else { new.next().or_else(|| old.next()) };
        turn += 1;
        let Some(s) = next else { break };
        let c = per.entry(first_artist(s["artist"].as_str().unwrap_or(""))).or_default();
        if *c >= 3 { continue; }
        *c += 1;
        out.push(s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, artist: &str) -> Value { json!({ "kind": "song", "id": id, "title": format!("t {id}"), "artist": artist }) }

    #[test]
    fn picks_what_fits() {
        let mixes = vec![
            vec![song("a1", "Mila, Guest"), song("a2", "Mila"), song("a3", "Mila"), song("a4", "Mila"), song("x", "Bad Band")],
            vec![song("n1", "New One"), song("a1", "Mila, Guest"), song("no", "Fine"), song("n2", "New Two"), song("just", "Mila")],
        ];
        let t = json!({ "likes": ["mila"], "no_songs": ["no"], "no_artists": ["Bad Band"] });
        let ids: Vec<String> = pick(&mixes, &t, &[song("just", "Mila")], 10).iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, ["a1", "a2", "n1", "a3", "n2"], "two you know, one new; no more than three of one artist; nothing turned down or just played");
    }

    #[tokio::test]
    async fn remembers_taste() {
        let dir = std::env::temp_dir().join(format!("lumen-taste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = crate::boot(dir.clone(), 0).await.unwrap().0;
        change(&app, "like", " Mila ");
        change(&app, "like", "mila");
        assert_eq!(taste(&app)["likes"], json!(["mila"]));
        let t = change(&app, "no_artist", "Mila");
        assert_eq!((&t["likes"], &t["no_artists"]), (&json!([]), &json!(["Mila"])));
        assert_eq!(for_you(&app, false).await.unwrap()["empty"], true, "nothing to go by: ask what you like");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

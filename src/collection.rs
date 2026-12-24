//! What Music shows besides songs: your artists with their photos, their albums, and moods. Kept in the database, so
//! the pages are there at once, also without internet.

use crate::{taste, yt, App};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

fn kept(app: &App, key: &str) -> Value { app.db.kv(key).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null) }
fn age(v: &Value) -> i64 { crate::db::now() - v["at"].as_i64().unwrap_or(0) }
const DAY: i64 = 24 * 3600;

/// The artists you said you like, then the ones you play most (at least twice), 14 at most: (name, liked).
fn names(app: &App) -> Vec<(String, bool)> {
    let t = taste::taste(app);
    let list = |k: &str| t[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>();
    let no: HashSet<String> = list("no_artists").iter().map(|a| taste::first_artist(a)).collect();
    let mut out: Vec<(String, bool)> = list("likes").into_iter().map(|a| (a, true)).collect();
    let mut seen: HashSet<String> = out.iter().map(|a| taste::first_artist(&a.0)).collect();
    let mut plays: HashMap<String, (usize, usize, String)> = HashMap::new();
    for (i, s) in yt::music_recent(app, 200).iter().enumerate() {
        let who = s["artist"].as_str().unwrap_or("").split([',', '&', '•']).next().unwrap_or("").trim().to_string();
        let e = plays.entry(taste::first_artist(&who)).or_insert((0, i, who));
        e.0 += 1;
    }
    let mut most: Vec<_> = plays.into_iter().filter(|(k, v)| v.0 >= 2 && !k.is_empty() && !no.contains(k)).collect();
    // most played first, then the latest
    most.sort_by_key(|(_, v)| (std::cmp::Reverse(v.0), v.1));
    for (k, v) in most { if seen.insert(k) { out.push((v.2, false)); } }
    out.truncate(14);
    out
}

/// Your artists: {"name", "id", "thumb", "liked"}. One whose page can't be found is there without id.
pub async fn artists(app: &App) -> Vec<Value> {
    let names = names(app);
    let mut known = kept(app, "music_artists");
    if !known.is_object() { known = json!({}); }
    let missing: Vec<String> = names.iter().map(|n| n.0.clone()).filter(|n| known[n.to_lowercase()].is_null() || age(&known[n.to_lowercase()]) > 30 * DAY).collect();
    let found = futures::future::join_all(missing.iter().map(|n| async move {
        let l = yt::music_search(app, n, "artists").await.ok()?;
        let all: Vec<&Value> = l.iter().filter(|x| x["kind"] == "artist").collect();
        let a = all.iter().find(|x| x["title"].as_str().is_some_and(|t| t.eq_ignore_ascii_case(n))).or(all.first())?;
        Some((n.to_lowercase(), json!({ "id": a["id"], "thumb": a["thumb"], "at": crate::db::now() })))
    })).await;
    let mut new = false;
    for (k, v) in found.into_iter().flatten() { known[k] = v; new = true; }
    if new { app.db.set_kv("music_artists", &known.to_string()); }
    names.into_iter().map(|(n, liked)| { let k = &known[n.to_lowercase()]; json!({ "name": n, "id": k["id"], "thumb": k["thumb"], "liked": liked }) }).collect()
}

/// Albums of your artists, taking turns.
pub async fn albums(app: &App, fresh: bool) -> Result<Vec<Value>> {
    let who: Vec<Value> = artists(app).await.into_iter().filter(|a| a["id"].is_string()).take(8).collect();
    let sig = json!(who.iter().map(|a| &a["id"]).collect::<Vec<_>>());
    let old = kept(app, "music_albums");
    let list = |v: &Value| v["albums"].as_array().cloned().unwrap_or_default();
    if !fresh && old["of"] == sig && age(&old) < 2 * DAY && !list(&old).is_empty() { return Ok(list(&old)); }
    let pages = futures::future::join_all(who.iter().map(|a| async move { (a, yt::music_browse(app, a["id"].as_str().unwrap_or("")).await) })).await;
    let mut err = None;
    let mut per: Vec<Vec<Value>> = vec![];
    for (a, p) in pages {
        match p {
            Ok(p) => per.push(p["shelves"].as_array().into_iter().flatten().flat_map(|s| s["items"].as_array().cloned().unwrap_or_default()).filter(|x| x["kind"] == "album").map(|mut x| {
                // "Album • 2021" or only "2021" on an artist's page: whose it is says more.
                let year = x["artist"].as_str().unwrap_or("").split(" • ").find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit())).unwrap_or("").to_string();
                x["year"] = json!(year);
                x["artist"] = a["name"].clone();
                x
            }).take(8).collect()),
            Err(e) => err = Some(e),
        }
    }
    let mut seen = HashSet::new();
    let out: Vec<Value> = (0..8).flat_map(|i| per.iter().filter_map(move |l| l.get(i).cloned())).filter(|x| seen.insert(x["id"].to_string())).take(30).collect();
    if out.is_empty() { return match err { Some(e) if list(&old).is_empty() => Err(e), _ => Ok(list(&old)) }; }
    app.db.set_kv("music_albums", &json!({ "at": crate::db::now(), "of": sig, "albums": out }).to_string());
    Ok(out)
}

/// Moods and genres of YouTube Music; they hardly ever change.
pub async fn moods(app: &App) -> Result<Vec<Value>> {
    let old = kept(app, "music_moods");
    let list = |v: &Value| v["moods"].as_array().cloned().unwrap_or_default();
    if age(&old) < 7 * DAY && !list(&old).is_empty() { return Ok(list(&old)); }
    match yt::music_moods(app).await {
        Ok(l) if !l.is_empty() => { app.db.set_kv("music_moods", &json!({ "at": crate::db::now(), "moods": l }).to_string()); Ok(l) }
        Ok(_) => Ok(list(&old)),
        Err(e) => if list(&old).is_empty() { Err(e) } else { Ok(list(&old)) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn liked_songs() {
        let dir = std::env::temp_dir().join(format!("lumen-liked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = crate::boot(dir.clone(), 0).await.unwrap().0;
        let song = |n: usize| yt::item_for(&app, &json!({ "id": format!("abcdefghij{n}"), "title": format!("Song {n}"), "artist": "Mila", "channel": "Mila", "thumb": format!("http://x/{}.jpg", n % 5), "audio": true })).unwrap();
        let ids: Vec<i64> = (0..7).map(song).collect();
        assert!(app.db.liked_playlist().is_none() && !app.db.is_liked(ids[0]));
        app.db.like(ids[0], false).unwrap();
        assert!(app.db.liked_playlist().is_none(), "nothing liked yet, so no empty list");
        for i in &ids { app.db.like(*i, true).unwrap(); }
        app.db.like(ids[1], true).unwrap();
        app.db.like(ids[0], false).unwrap();
        let p = app.db.liked_playlist().unwrap();
        assert_eq!(app.db.playlist_items(p).iter().map(|i| i.id).collect::<Vec<_>>(), ids[1..]);
        assert_eq!(app.db.playlist_covers(p).len(), 4, "four different pictures");
        // Deleted, then something is liked again: a new list.
        app.db.playlist_delete(p);
        assert!(!app.db.is_liked(ids[2]) && app.db.liked_playlist().is_none());
        app.db.like(ids[2], true).unwrap();
        assert!(app.db.is_liked(ids[2]));
        // Artists: the ones you like, then those you play more than once.
        crate::taste::change(&app, "like", "Juno");
        app.db.conn().execute("UPDATE items SET last_played=id", []).unwrap();
        assert_eq!(names(&app), [("Juno".to_string(), true), ("Mila".to_string(), false)]);
        crate::taste::change(&app, "no_artist", "mila");
        assert_eq!(names(&app).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

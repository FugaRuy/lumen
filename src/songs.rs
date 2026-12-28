//! A song's name, artist, album and cover as you want them. What it was before is kept, so it can be put back.
//! Files are never changed: the names go along when a song is exported.
use crate::{api::ApiErr, db::{now, Item}, App};
use axum::{extract::{Path, State}, http::header, response::{IntoResponse, Response}, Json};
use serde_json::{json, Value};
use std::path::PathBuf;

type R = std::result::Result<Json<Value>, ApiErr>;

/// The picture you chose for a song.
pub fn own_cover(app: &App, id: i64) -> Option<PathBuf> { let p = app.data.join("covers").join("own").join(format!("{id}.img")); p.is_file().then_some(p) }
fn was(app: &App, id: i64) -> Option<Value> { app.db.kv(&format!("song-was:{id}")).and_then(|s| serde_json::from_str(&s).ok()).filter(|v: &Value| v.is_object()) }

/// ffmpeg's words for the new names (none when nothing was changed).
pub fn names(app: &App, it: &Item) -> Vec<String> {
    if was(app, it.id).is_none() { return vec![]; }
    [("title", &it.title), ("artist", &it.artist), ("album", &it.album)].iter().flat_map(|(k, v)| ["-metadata".to_string(), format!("{k}={v}")]).collect()
}

fn about(app: &App, it: &Item) -> Value { json!({ "id": it.id, "title": it.title, "artist": if it.artist.is_empty() { &it.uploader } else { &it.artist }, "album": it.album, "edited": was(app, it.id).is_some(), "thumb": it.thumb }) }
pub async fn get(State(app): State<App>, Path(id): Path<i64>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("That song isn't in your library any more"))?;
    Ok(Json(about(&app, &it)))
}
/// {title, artist, album, cover: a picture's path (optional)} or {reset: true}.
pub async fn set(State(app): State<App>, Path(id): Path<i64>, Json(b): Json<Value>) -> R {
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("That song isn't in your library any more"))?;
    let old = was(&app, id);
    let mine = app.data.join("covers").join("own");
    if b["reset"] == true {
        if let Some(o) = old {
            let s = |k: &str| o[k].as_str().unwrap_or("").to_string();
            app.db.rename_item(id, &s("title")); app.db.set_item_meta(id, &s("artist"), &s("album")); app.db.set_thumb(id, &s("thumb"));
            app.db.set_kv(&format!("song-was:{id}"), "");
            let _ = std::fs::remove_file(mine.join(format!("{id}.img")));
        }
    } else {
        let s = |k: &str| b[k].as_str().unwrap_or("").trim().chars().take(300).collect::<String>();
        if s("title").is_empty() { return Err(anyhow::anyhow!("A song needs a title").into()); }
        let picture = match b["cover"].as_str().filter(|c| !c.is_empty()) {
            Some(p) => { let d = std::fs::read(p)?; if crate::reader::image_kind(&d).is_none() { return Err(anyhow::anyhow!("That file isn't a picture Lumen can use. Choose a JPG, PNG or WebP").into()); } if d.len() > 20_000_000 { return Err(anyhow::anyhow!("That picture is too big (more than 20 MB)").into()); } Some(d) }
            None => None,
        };
        if old.is_none() { app.db.set_kv(&format!("song-was:{id}"), &json!({ "title": it.title, "artist": it.artist, "album": it.album, "thumb": it.thumb }).to_string()); }
        app.db.rename_item(id, &s("title")); app.db.set_item_meta(id, &s("artist"), &s("album"));
        if let Some(d) = picture {
            std::fs::create_dir_all(&mine)?;
            crate::write_whole(&mine.join(format!("{id}.img")), d)?;
            // (a new address each time, so no old picture is shown)
            app.db.set_thumb(id, &format!("/api/own-cover/{id}/{}", now()));
        }
    }
    let it = app.db.item(id).ok_or_else(|| anyhow::anyhow!("That song isn't in your library any more"))?;
    Ok(Json(about(&app, &it)))
}
pub async fn cover(State(app): State<App>, Path((id, _)): Path<(i64, i64)>) -> Response {
    match own_cover(&app, id).and_then(|p| std::fs::read(p).ok()) {
        Some(b) => ([(header::CONTENT_TYPE, format!("image/{}", crate::reader::image_kind(&b).unwrap_or("jpeg")))], b).into_response(),
        None => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn there_and_back() {
        let app = crate::test_app();
        let sid = app.db.upsert_section_source("music", "lumen:songs", "Songs", "shelf", "", "", "").unwrap();
        let (id, _) = app.db.insert_item(sid, &crate::db::Entry { url: "https://x/1".into(), title: "old name".into(), ..Default::default() }).unwrap();
        let png = app.data.join("a.png"); std::fs::write(&png, b"\x89PNG\r\n\x1a\nxxxx").unwrap();
        let v = set(State(app.clone()), Path(id), Json(json!({ "title": " New ", "artist": "Me", "album": "Best", "cover": png }))).await.ok().unwrap().0;
        assert_eq!((v["title"].as_str(), v["edited"].as_bool()), (Some("New"), Some(true)));
        assert!(v["thumb"].as_str().unwrap().starts_with("/api/own-cover/") && own_cover(&app, id).is_some());
        assert_eq!(names(&app, &app.db.item(id).unwrap())[1], "title=New");
        assert!(set(State(app.clone()), Path(id), Json(json!({ "title": "" }))).await.is_err());
        let v = set(State(app.clone()), Path(id), Json(json!({ "reset": true }))).await.ok().unwrap().0;
        assert_eq!((v["title"].as_str(), v["edited"].as_bool()), (Some("old name"), Some(false)));
        assert!(own_cover(&app, id).is_none() && names(&app, &app.db.item(id).unwrap()).is_empty());
    }
}

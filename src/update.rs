//! Is there a newer Lumen? The APKs are on the project's page on GitHub. Lumen only tells you, and helps with the backup:
//! installing is up to you.
use crate::{api::R, App};
use anyhow::{bail, Result};
use axum::{extract::State, routing::get, Json, Router};
use serde_json::{json, Value};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/FugaRuy/lumen/releases/tags/android-latest";
/// What this version was built from ("" = built at home).
pub fn build() -> &'static str { option_env!("GITHUB_SHA").unwrap_or("") }
/// What's new in this version, one line each.
pub fn news() -> Vec<String> { lines(include_str!("../WHATSNEW.md")) }
fn lines(t: &str) -> Vec<String> { t.lines().filter_map(|l| l.trim().strip_prefix("- ")).map(|l| l.trim().to_string()).collect() }

/// The commit in "Built automatically from commit 0807b0e…".
fn commit(notes: &str) -> String { notes.split("commit ").nth(1).unwrap_or("").chars().take_while(|c| c.is_ascii_hexdigit()).collect() }

fn read(v: &Value, own: &str) -> Value {
    let notes = v["body"].as_str().unwrap_or("");
    let sha = commit(notes);
    let apk = v["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(".apk"))).cloned().unwrap_or(Value::Null);
    json!({
        "newer": own.len() >= 7 && sha.len() >= 7 && !own.starts_with(&sha) && !sha.starts_with(own) && apk["browser_download_url"].is_string(),
        "at": apk["updated_at"], "size": apk["size"], "url": apk["browser_download_url"], "news": lines(notes),
    })
}

pub async fn look(app: &App) -> Result<Value> {
    let own = std::env::var("LUMEN_BUILD").unwrap_or_else(|_| build().to_string());
    if own.is_empty() { return Ok(json!({ "newer": false })); }
    let at = std::env::var("LUMEN_LATEST").unwrap_or_else(|_| LATEST.into());
    let r = app.http.get(at).header("User-Agent", "Lumen").timeout(Duration::from_secs(15)).send().await?;
    if !r.status().is_success() { bail!("GitHub answered {}", r.status().as_u16()); }
    Ok(read(&r.json().await?, &own))
}

pub fn routes() -> Router<App> { Router::new().route("/api/update", get(|State(app): State<App>| async move { let v: R = Ok(Json(look(&app).await?)); v })) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn newer_or_not() {
        let v = json!({ "body": "Built automatically from commit 0807b0e612e1. On your phone: download it.\n\n- One new thing\n- Another", "assets": [{ "name": "Lumen.apk", "size": 5, "updated_at": "2026-12-24T16:55:18Z", "browser_download_url": "https://x/Lumen.apk" }] });
        assert_eq!(read(&v, "0807b0e612e1cdc87fa4")["newer"], false);
        let n = read(&v, "98ce0a0aaaaa");
        assert_eq!((n["newer"].as_bool(), n["news"][1].as_str(), n["url"].as_str()), (Some(true), Some("Another"), Some("https://x/Lumen.apk")));
        assert_eq!(read(&json!({ "body": "" }), "98ce0a0aaaaa")["newer"], false);
        assert!(!news().is_empty());
    }
}

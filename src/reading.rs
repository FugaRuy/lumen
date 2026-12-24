//! What a reader keeps with a book: bookmarks, marked sentences and notes; finding words in it; and what a word means.

use crate::App;
use serde_json::{json, Value};

type R = std::result::Result<axum::Json<Value>, crate::api::ApiErr>;

fn all(app: &App, item: i64) -> Vec<Value> { app.db.kv(&format!("marks:{item}")).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default() }
fn keep(app: &App, item: i64, v: &[Value]) { app.db.set_kv(&format!("marks:{item}"), &serde_json::to_string(v).unwrap_or_else(|_| "[]".into())); }

/// In reading order. A mark: {id, kind: "bookmark"|"mark", ch, block, from, to (bytes in the block's text), text, note, color, at}.
pub fn marks(app: &App, item: i64) -> Vec<Value> {
    let mut v = all(app, item);
    v.sort_by_key(|m| (m["ch"].as_i64().unwrap_or(0), m["block"].as_i64().unwrap_or(0), m["from"].as_i64().unwrap_or(0)));
    v
}
/// Adds one, or changes the one with the same id.
pub fn set_mark(app: &App, item: i64, m: &Value) -> Value {
    let cut = |k: &str, n: usize| m[k].as_str().unwrap_or("").chars().take(n).collect::<String>();
    let num = |k: &str| m[k].as_i64().unwrap_or(0).max(0);
    let mut v = all(app, item);
    let id = m["id"].as_i64().filter(|i| *i > 0).unwrap_or_else(|| v.iter().filter_map(|x| x["id"].as_i64()).max().unwrap_or(0) + 1);
    let new = json!({ "id": id, "kind": if m["kind"] == "bookmark" { "bookmark" } else { "mark" }, "ch": num("ch"), "block": num("block"), "from": num("from"), "to": num("to"),
        "text": cut("text", 2000), "note": cut("note", 10_000), "color": num("color").min(3), "chapter": cut("chapter", 200), "at": m["at"].as_i64().unwrap_or_else(crate::db::now) });
    match v.iter_mut().find(|x| x["id"] == id) { Some(x) => *x = new.clone(), None => v.push(new.clone()) }
    if v.len() > 5000 { v.remove(0); }
    keep(app, item, &v);
    new
}
pub fn drop_mark(app: &App, item: i64, id: i64) { let mut v = all(app, item); v.retain(|x| x["id"] != id); keep(app, item, &v); }

pub async fn marks_get(axum::extract::State(app): axum::extract::State<App>, axum::extract::Path(id): axum::extract::Path<i64>) -> R { Ok(axum::Json(json!(marks(&app, id)))) }
pub async fn marks_set(axum::extract::State(app): axum::extract::State<App>, axum::extract::Path(id): axum::extract::Path<i64>, axum::Json(b): axum::Json<Value>) -> R { Ok(axum::Json(set_mark(&app, id, &b))) }
pub async fn marks_drop(axum::extract::State(app): axum::extract::State<App>, axum::extract::Path((id, m)): axum::extract::Path<(i64, i64)>) -> R { drop_mark(&app, id, m); Ok(axum::Json(json!({ "ok": true }))) }

// ---------------------------------------------------------------- finding words

/// Letters as people type them: small, and without accents.
fn plain(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a', 'ç' | 'Ç' => 'c', 'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i', 'ñ' | 'Ñ' => 'n', 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => 'o', 'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
        '’' | '‘' => '\'', '“' | '”' => '"', '–' | '—' => '-', '\u{a0}' | '\n' => ' ',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}
/// Where `what` is in a text (bytes). One letter stays one letter, so the places fit the text itself.
pub fn places(text: &str, what: &str) -> Vec<(usize, usize)> {
    let w: Vec<char> = what.trim().chars().map(plain).collect();
    if w.is_empty() { return vec![]; }
    let t: Vec<(usize, char)> = text.char_indices().map(|(i, c)| (i, plain(c))).collect();
    let end = |k: usize| t.get(k).map(|x| x.0).unwrap_or(text.len());
    let (mut out, mut i) = (vec![], 0);
    while i + w.len() <= t.len() { if t[i..i + w.len()].iter().zip(&w).all(|(a, b)| a.1 == *b) { out.push((end(i), end(i + w.len()))); i += w.len(); } else { i += 1; } }
    out
}

/// Every place in a book, with the words around it (300 at most).
pub fn find(path: &std::path::Path, title: &str, what: &str) -> anyhow::Result<Vec<Value>> {
    let kind = crate::reader::kind_of(path);
    let (spine, toc): (Vec<String>, Vec<Value>) = if kind == "epub" { let i = crate::reader::epub_info(path)?; (serde_json::from_value(i["spine"].clone())?, i["toc"].as_array().cloned().unwrap_or_default()) } else { (vec![String::new()], vec![]) };
    let mut out = vec![];
    for (ch, f) in spine.iter().enumerate() {
        let html = match kind {
            "epub" => String::from_utf8_lossy(&crate::reader::zip_read(path, f).unwrap_or_default()).into_owned(),
            "text" => crate::reader::text_to_html(title, &String::from_utf8_lossy(&std::fs::read(path)?)),
            _ => String::from_utf8_lossy(&std::fs::read(path)?).into_owned(),
        };
        let c = crate::reader::blocks(&html, "", "");
        // Where each line of the contents begins, to say in which part a place is.
        let parts: Vec<((usize, usize), &str)> = toc.iter().filter_map(|t| { let i = t["index"].as_u64()? as usize; let m = t["mark"].as_str().unwrap_or(""); Some(((i, if i == ch && !m.is_empty() { c.anchors.iter().find(|a| a.0 == m).map(|a| a.1).unwrap_or(0) } else { 0 }), t["title"].as_str()?)) }).collect();
        for (block, (k, t)) in c.blocks.iter().enumerate() {
            if matches!(*k, "img" | "hr") { continue; }
            let name = parts.iter().filter(|p| p.0 <= (ch, block)).max_by_key(|p| p.0).map(|p| p.1).unwrap_or("");
            for (from, to) in places(t, what) {
                let a: String = { let s: Vec<char> = t[..from].chars().rev().take(48).collect(); let whole = t[..from].chars().count() <= 48; let s: String = s.into_iter().rev().collect(); if whole { s } else { format!("…{}", s.split_once(' ').map(|x| x.1.to_string()).unwrap_or(s)) } };
                let b: String = t[to..].chars().take(90).collect();
                out.push(json!({ "ch": ch, "block": block, "from": from, "to": to, "before": a, "hit": &t[from..to], "after": b, "chapter": name }));
                if out.len() >= 300 { return Ok(out); }
            }
        }
    }
    Ok(out)
}
pub async fn find_get(axum::extract::State(app): axum::extract::State<App>, axum::extract::Path(id): axum::extract::Path<i64>, axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>) -> R {
    let it = app.db.item(id).filter(|i| !i.file.is_empty()).ok_or_else(|| anyhow::anyhow!("This book isn't on your phone"))?;
    let what = q.get("q").cloned().unwrap_or_default();
    let v = tokio::task::spawn_blocking(move || find(std::path::Path::new(&it.file), &it.title, &what)).await??;
    Ok(axum::Json(json!(v)))
}

// ---------------------------------------------------------------- what a word means (Wiktionary)

fn clean(html: &str) -> String {
    let d = scraper::Html::parse_fragment(html);
    let mut o = String::new();
    for n in d.root_element().descendants() {
        if let scraper::Node::Text(t) = n.value() {
            if n.ancestors().any(|a| matches!(a.value(), scraper::Node::Element(e) if matches!(e.name(), "style" | "script" | "ol" | "ul" | "dl"))) { continue; }
            o.push_str(t);
        }
    }
    o.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// "plural of run" → "run": the word itself has the real meaning.
fn whose(html: &str) -> Option<String> {
    let d = scraper::Html::parse_fragment(html);
    let s = scraper::Selector::parse(".form-of-definition-link a").ok()?;
    let a = d.select(&s).next()?;
    let t = a.text().collect::<String>();
    (!t.trim().is_empty()).then(|| t.trim().to_string())
}
/// [{word, lang, kind, means: [..], of}] with the book's own language first.
pub fn meanings(v: &Value, word: &str, lang: &str) -> Vec<Value> {
    let lang = lang.split('-').next().unwrap_or("").to_lowercase();
    let mut keys: Vec<&String> = v.as_object().map(|o| o.keys().collect()).unwrap_or_default();
    keys.sort_by_key(|k| (**k != lang, *k != "en"));
    let mut out = vec![];
    for k in keys.into_iter().take(3) {
        for u in v[k].as_array().into_iter().flatten().take(5) {
            let defs: Vec<&str> = u["definitions"].as_array().into_iter().flatten().filter_map(|d| d["definition"].as_str()).collect();
            let means: Vec<String> = defs.iter().map(|d| clean(d)).map(|d| d.trim_end_matches(':').to_string()).filter(|d| !d.is_empty()).take(4).collect();
            if means.is_empty() { continue; }
            out.push(json!({ "word": word, "code": k, "lang": u["language"], "kind": u["partOfSpeech"], "means": means, "of": defs.iter().find_map(|d| whose(d)) }));
        }
    }
    out
}
async fn ask(app: &App, word: &str) -> anyhow::Result<Value> {
    let base = std::env::var("LUMEN_WORDS_API").unwrap_or_else(|_| "https://en.wiktionary.org".into());
    let r = app.http.get(format!("{base}/api/rest_v1/page/definition/{}?redirect=true", crate::jobs::urlenc(word).replace('+', "%20")))
        .header("User-Agent", "Lumen (https://github.com/FugaRuy/lumen)").timeout(std::time::Duration::from_secs(10)).send().await.map_err(|_| anyhow::anyhow!("Couldn't reach the dictionary. Is there internet?"))?;
    if r.status().as_u16() == 404 { return Ok(Value::Null); }
    Ok(r.error_for_status().map_err(|e| anyhow::anyhow!("The dictionary said {}", e.status().map(|s| s.as_u16()).unwrap_or(0)))?.json().await?)
}
pub async fn word(app: &App, w: &str, lang: &str) -> anyhow::Result<Vec<Value>> {
    static KNOWN: parking_lot::Mutex<Vec<(String, Vec<Value>)>> = parking_lot::Mutex::new(Vec::new());
    let w = w.trim().trim_matches(|c: char| !c.is_alphanumeric()).replace('’', "'");
    let w = w.strip_suffix("'s").unwrap_or(&w).to_string();
    if w.is_empty() || w.chars().count() > 60 { return Ok(vec![]); }
    let key = format!("{w}|{lang}");
    if let Some(v) = KNOWN.lock().iter().find(|k| k.0 == key) { return Ok(v.1.clone()); }
    // At the start of a sentence a word has a capital it doesn't have in a dictionary; names do.
    let low = w.to_lowercase();
    let mut out = meanings(&ask(app, &low).await?, &low, lang);
    if out.is_empty() && low != w { out = meanings(&ask(app, &w).await?, &w, lang); }
    // "running" is a form of "run": that one too.
    if let Some(of) = out.first().and_then(|m| m["of"].as_str()).filter(|o| *o != low && *o != w).map(String::from) {
        let code = out[0]["code"].as_str().unwrap_or("en").to_string();
        if let Ok(v) = ask(app, &of).await { let mut more: Vec<Value> = meanings(&v, &of, &code).into_iter().filter(|m| m["code"] == code.as_str()).collect(); let at = out.iter().position(|m| m["code"] != code.as_str()).unwrap_or(out.len()); let rest = out.split_off(at); out.append(&mut more); out.extend(rest); }
    }
    let mut k = KNOWN.lock(); if k.len() > 200 { k.remove(0); } k.push((key, out.clone()));
    Ok(out)
}
pub async fn word_get(axum::extract::State(app): axum::extract::State<App>, axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>) -> R {
    let g = |k: &str| q.get(k).cloned().unwrap_or_default();
    Ok(axum::Json(json!(word(&app, &g("w"), &g("lang")).await?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_as_typed() {
        let t = "The Café’s door. A café, said “René”.";
        assert_eq!(places(t, "cafe").len(), 2);
        let p = places(t, "cafe's"); assert_eq!(&t[p[0].0..p[0].1], "Café’s");
        assert_eq!(places(t, "\"rene\"").len(), 1);
        assert!(places(t, " ").is_empty());
    }
    #[test]
    fn reads_wiktionary() {
        let v = json!({ "nl": [{ "partOfSpeech": "Noun", "language": "Dutch", "definitions": [{ "definition": "<a>run</a> (in cricket)" }] }],
            "en": [{ "partOfSpeech": "Verb", "language": "English", "definitions": [{ "definition": "<span class=\"form-of-definition use-with-mention\">present participle of <span class=\"form-of-definition-link\"><i><a href=\"./run\">run</a></i></span></span>" }, { "definition": "" }] }] });
        let m = meanings(&v, "running", "en");
        assert_eq!((m[0]["code"].as_str(), m[0]["of"].as_str(), m[0]["means"][0].as_str()), (Some("en"), Some("run"), Some("present participle of run")));
        assert_eq!(meanings(&v, "running", "nl-BE")[0]["lang"], "Dutch");
        assert!(meanings(&Value::Null, "x", "en").is_empty());
    }
}
/// What the dictionary really answers (the live check in the build).
#[cfg(test)]
pub async fn live(app: &App) {
    for w in ["running", "Lighthouse", "obstreperous", "fiets"] { match word(app, w, "en").await { Ok(m) => println!("YT-LIVE word {w}: {}", serde_json::to_string(&m).unwrap().chars().take(400).collect::<String>()), Err(e) => println!("YT-LIVE word {w}: {e}") } }
}

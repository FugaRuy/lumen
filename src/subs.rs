//! Subtitles that aren't in the video itself: files next to it or in its torrent, the ones a subtitle source has, and a file of
//! your own. The player gets them as files it can read: old Russian, Greek or Polish ones are rewritten (the phone's player
//! only knows today's way of writing letters).
use crate::again::Again;
use crate::db::Item;
use crate::{torrent, App};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const EXT: [&str; 7] = ["srt", "vtt", "ass", "ssa", "sub", "smi", "idx"];
/// Short code, the longer ones, name in English, its own name.
pub const LANGS: [(&str, &str, &str, &str); 44] = [
    ("en", "eng", "English", "english"), ("nl", "nld dut", "Dutch", "nederlands"), ("fr", "fra fre", "French", "français francais"), ("de", "deu ger", "German", "deutsch"),
    ("es", "spa esp", "Spanish", "español espanol castellano latino"), ("it", "ita", "Italian", "italiano"), ("pt", "por pob ptbr", "Portuguese", "português portugues brazilian"), ("pl", "pol", "Polish", "polski"),
    ("sv", "swe", "Swedish", "svenska"), ("da", "dan", "Danish", "dansk"), ("no", "nor nob nb", "Norwegian", "norsk"), ("fi", "fin", "Finnish", "suomi"), ("cs", "ces cze", "Czech", "cestina čeština"),
    ("hu", "hun", "Hungarian", "magyar"), ("ro", "ron rum", "Romanian", "romana română"), ("el", "ell gre", "Greek", "ελληνικά"), ("tr", "tur", "Turkish", "türkçe turkce"), ("ru", "rus", "Russian", "русский"),
    ("uk", "ukr", "Ukrainian", "українська"), ("ar", "ara", "Arabic", "العربية"), ("he", "heb iw", "Hebrew", "עברית"), ("hi", "hin", "Hindi", "हिन्दी"), ("id", "ind", "Indonesian", "indonesia"), ("vi", "vie", "Vietnamese", "việt viet"),
    ("th", "tha", "Thai", "ไทย"), ("ja", "jpn jp", "Japanese", "日本語"), ("ko", "kor kr", "Korean", "한국어"), ("zh", "zho chi chs cht zht zhe cn", "Chinese", "中文 简体 繁體 simplified traditional"),
    ("bg", "bul", "Bulgarian", "български"), ("hr", "hrv scr", "Croatian", "hrvatski"), ("sr", "srp scc", "Serbian", "srpski"), ("sk", "slk slo", "Slovak", "slovencina"), ("sl", "slv", "Slovenian", "slovenscina"),
    ("et", "est", "Estonian", "eesti"), ("lv", "lav", "Latvian", "latviesu"), ("lt", "lit", "Lithuanian", "lietuviu"), ("fa", "fas per", "Persian", "farsi فارسی"), ("ms", "msa may", "Malay", "melayu"),
    ("tl", "tgl fil", "Filipino", "tagalog"), ("ca", "cat", "Catalan", "catala català"), ("is", "isl ice", "Icelandic", "islenska"), ("bs", "bos", "Bosnian", "bosanski"), ("mk", "mkd mac", "Macedonian", "македонски"), ("bn", "ben", "Bengali", "বাংলা"),
];
/// The two letters of a language, from "eng", "English", "pt-BR", "2_English"…: "" when it says nothing about one.
pub fn code(said: &str) -> &'static str {
    let low = said.to_lowercase();
    if let Some(l) = LANGS.iter().find(|l| l.0 == low || l.1.split(' ').any(|x| x == low) || l.2.eq_ignore_ascii_case(&low)) { return l.0; }
    let words: Vec<&str> = low.split(|c: char| !c.is_alphabetic() && !('\u{300}'..='\u{36f}').contains(&c) && !('\u{900}'..='\u{e7f}').contains(&c)).filter(|w| !w.is_empty()).collect();
    // Whole names first: "Hi" in "English HI" isn't Hindi.
    let by = |f: &dyn Fn(&(&'static str, &'static str, &'static str, &'static str), &str) -> bool| words.iter().find_map(|w| LANGS.iter().find(|l| f(l, w)).map(|l| l.0));
    by(&|l, w| l.2.eq_ignore_ascii_case(w) || l.3.split(' ').any(|x| x == w)).or_else(|| by(&|l, w| w != "hi" && (l.0 == w || l.1.split(' ').any(|x| x == w)))).or_else(|| by(&|l, w| l.0 == w)).unwrap_or("")
}
/// "forced" (only what's said in another language) and "sdh" (with sounds and who speaks).
fn kind(said: &str) -> &'static str {
    let low = said.to_lowercase();
    let has = |w: &str| low.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
    if has("forced") || has("signs") || has("foreign") { "only foreign lines" } else if has("sdh") || has("cc") || has("hi") && !matches!(code(said), "" | "hi") { "with sounds described" } else { "" }
}

/// Your languages, the first one first.
pub fn wanted(app: &App) -> Vec<&'static str> {
    let mut v: Vec<&str> = app.settings().sub_langs.split(',').map(|l| code(l.trim().trim_end_matches(".*"))).filter(|l| !l.is_empty()).collect();
    if v.is_empty() { v.push("en"); }
    let mut seen = vec![];
    v.retain(|l| !seen.contains(l) && { seen.push(*l); true });
    v
}

// ---------------------------------------------------------------- the files next to a video

fn ext(p: &str) -> String { Path::new(p).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default() }
fn stem(p: &str) -> String { Path::new(p).file_stem().map(|e| e.to_string_lossy().to_string()).unwrap_or_default() }
fn dir(p: &str) -> &str { p.rfind('/').map_or("", |i| &p[..i]) }
fn number(p: &str) -> Option<(Option<i64>, i64)> { let (s, e) = crate::media::episode_of(p); e.map(|e| (s, e)) }

/// Which of these files are subtitles for this video: (which, language, what kind). "Film.en.srt", "Subs/2_English.srt" and
/// "Subs/Show.S01E02/English.srt" are; "Episode 10.srt" isn't for "Episode 1.mkv".
pub fn belongs(video: &str, all: &[String]) -> Vec<(usize, &'static str, &'static str)> {
    let (d, st) = (dir(video), stem(video).to_lowercase());
    let film = |p: &str| crate::protect::classify(p, "").0 == "video";
    let alone = all.iter().filter(|p| film(p) && dir(p) == d && !stem(p).to_lowercase().contains("sample")).count() <= 1;
    let ep = number(&stem(video));
    let mut out = vec![];
    for (i, p) in all.iter().enumerate() {
        let e = ext(p);
        if !EXT.contains(&e.as_str()) || e == "sub" && all.iter().any(|x| ext(x) == "idx" && stem(x) == stem(p) && dir(x) == dir(p)) { continue; }
        let Some(inner) = (if d.is_empty() { Some(p.as_str()) } else { p.strip_prefix(d).and_then(|r| r.strip_prefix('/')) }) else { continue };
        let name = stem(p).to_lowercase();
        // What's left of the name after the video's own.
        let tail = |n: &str| n.strip_prefix(st.as_str()).filter(|r| r.is_empty() || !r.starts_with(char::is_alphanumeric)).map(String::from);
        let same_ep = |n: &str| ep.is_some() && number(n) == ep;
        let parts: Vec<&str> = inner.split('/').collect();
        let rest = match parts.len() {
            1 => match tail(&name) { Some(t) => t, None if alone && !code(&name).is_empty() && name.split(|c: char| !c.is_alphanumeric()).count() < 4 => name, None if same_ep(&name) && first_word(&name) == first_word(&st) => after_number(&name), _ => continue },
            _ if !crate::re!(r"(?i)^(vob)?(sub|subs|subtitle|subtitles|srt|captions?)$").is_match(parts[0]) => continue,
            2 => match tail(&name) { Some(t) => t, None if same_ep(&name) => after_number(&name), None if alone && (ep.is_none() || number(&name).is_none()) => name, _ => continue },
            _ => { let f = parts[parts.len() - 2].to_lowercase(); if f == st || same_ep(&f) { name } else { continue } }
        };
        out.push((i, code(&rest), kind(&rest)));
    }
    out
}
fn first_word(n: &str) -> String { n.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or("").to_string() }
fn after_number(n: &str) -> String { crate::re!(r"(?i)s\d{1,2}[ ._-]?e\d{1,3}|\d{1,2}x\d{1,3}|\b(?:e|ep|episode)[ ._-]?\d{1,3}| - \d{1,4}").find(n).map_or(String::new(), |m| n[m.end()..].to_string()) }

/// The same for a video on the phone.
pub fn beside(video: &Path) -> Vec<(PathBuf, &'static str, &'static str)> {
    let Some(d) = video.parent() else { return vec![] };
    let mut all: Vec<String> = vec![];
    let mut dirs = vec![(d.to_path_buf(), 0)];
    while let Some((at, deep)) = dirs.pop() {
        for e in std::fs::read_dir(&at).into_iter().flatten().flatten().take(5000) {
            let (p, n) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
            if p.is_dir() { if deep == 1 || deep == 0 && (n.starts_with("sub") || matches!(n.as_str(), "srt" | "vobsub" | "vobsubs" | "captions" | "caption")) { dirs.push((p, deep + 1)); } }
            else { all.push(p.to_string_lossy().to_string()); }
        }
    }
    all.sort_by_key(|p| torrent::natural_key(p));
    belongs(&video.to_string_lossy(), &all).into_iter().map(|(i, l, k)| (PathBuf::from(&all[i]), l, k)).collect()
}

// ---------------------------------------------------------------- letters

/// Text in whatever way of writing letters it was saved. `lang` helps to tell those apart that look alike.
pub fn letters(b: &[u8], lang: &str) -> String {
    if let Some((e, skip)) = encoding_rs::Encoding::for_bom(b) { return e.decode_without_bom_handling(&b[skip..]).0.into_owned(); }
    if let Ok(t) = std::str::from_utf8(b) { if !t.contains('\0') { return t.to_string(); } }
    // Two bytes for every letter, without saying so: half of it is empty.
    let start = &b[..b.len().min(4000)];
    let zeros = |odd: usize| start.iter().skip(odd).step_by(2).filter(|x| **x == 0).count();
    if zeros(1) > start.len() / 5 { return encoding_rs::UTF_16LE.decode_without_bom_handling(b).0.into_owned(); }
    if zeros(0) > start.len() / 5 { return encoding_rs::UTF_16BE.decode_without_bom_handling(b).0.into_owned(); }
    // One broken letter in a file that is otherwise fine stays one broken letter.
    let lossy = String::from_utf8_lossy(b);
    let broken = lossy.matches('\u{fffd}').count();
    if broken * 20 < lossy.chars().filter(|c| !c.is_ascii()).count() { return lossy.into_owned(); }
    // (what the language's country uses: a hint for short files)
    let land = match lang { "ru" => "ru", "uk" => "ua", "bg" => "bg", "sr" => "rs", "mk" => "mk", "pl" => "pl", "cs" => "cz", "sk" => "sk", "hu" => "hu", "ro" => "ro", "hr" | "bs" => "hr", "sl" => "si", "el" => "gr", "tr" => "tr", "he" => "il", "ar" => "eg", "fa" => "ir", "th" => "th", "vi" => "vn", "ja" => "jp", "ko" => "kr", "zh" => "cn", "lt" => "lt", "lv" => "lv", "et" => "ee", _ => "" };
    let mut d = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    d.feed(b, true);
    d.guess((!land.is_empty()).then_some(land.as_bytes()), chardetng::Utf8Detection::Deny).decode_without_bom_handling(b).0.into_owned()
}
fn is_text(p: &Path) -> bool { !matches!(ext(&p.to_string_lossy()).as_str(), "idx") && std::fs::metadata(p).is_ok_and(|m| m.len() < 20 << 20) }
/// The file itself if the player can read its letters, else a copy it can.
fn readable(app: &App, p: &Path, lang: &str) -> PathBuf {
    if !is_text(p) { return p.into(); }
    let Ok(b) = std::fs::read(p) else { return p.into() };
    if std::str::from_utf8(&b).is_ok_and(|t| !t.contains('\0')) || b.starts_with(&[0, 0, 1, 0xba]) { return p.into(); }
    let to = folder(app).join(format!("letters-{}.{}", mark(&p.to_string_lossy()), ext(&p.to_string_lossy())));
    match crate::write_whole(&to, letters(&b, lang)) { Ok(()) => to, Err(_) => p.into() }
}
fn folder(app: &App) -> PathBuf { let d = app.data.join("subs"); let _ = std::fs::create_dir_all(&d); d }
fn mark(s: &str) -> String { use sha2::Digest; crate::auth::hex(&sha2::Sha256::digest(s.as_bytes()))[..12].to_string() }

// ---------------------------------------------------------------- what the player asks for

/// What's kept for this video: files gotten or chosen for it, and which of them was on.
fn kept(app: &App, id: i64) -> Value { app.db.kv(&format!("subs:{id}")).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or(json!({ "list": [], "on": "", "late": 0.0 })) }
fn keep(app: &App, id: i64, v: &Value) { app.db.set_kv(&format!("subs:{id}"), &v.to_string()); }

/// The ones that are there already: next to the video, that came with its link, and those you got before. `on`: the one you
/// had on for this video (its path), `late`: how you put it right.
pub fn here(app: &App, it: &Item) -> Value {
    let k = kept(app, it.id);
    let mut list: Vec<Value> = vec![];
    let mut on = String::new();
    for x in k["list"].as_array().into_iter().flatten() {
        let f = folder(app).join(x["file"].as_str().unwrap_or("?"));
        if !f.is_file() { continue; }
        if x["file"] == k["on"] { on = f.to_string_lossy().into(); }
        list.push(json!({ "path": f, "lang": x["lang"], "title": x["title"], "kept": true }));
    }
    for x in crate::addons::direct(app, it.id).and_then(|d| d["subs"].as_array().cloned()).unwrap_or_default() {
        let said = x["lang"].as_str().unwrap_or("");
        list.push(json!({ "path": x["path"], "lang": match code(said) { "" => said, c => c }, "title": kind(said) }));
    }
    if it.status == "done" {
        for (p, l, t) in crate::media::sidecars(it).into_iter().filter(|x| x.0.is_file()) { list.push(json!({ "path": readable(app, &p, &l), "lang": l, "title": t })); }
    }
    let mut seen = std::collections::HashSet::new();
    list.retain(|x| seen.insert(x["path"].to_string()));
    json!({ "list": list, "on": on, "late": k["late"].as_f64().unwrap_or(0.0) })
}

/// The ones in the torrent that's being watched. Only in your languages: each has to be fetched first.
pub async fn inside(app: &App, it: &Item) -> Vec<Value> {
    let Some((hash, idx)) = it.url.strip_prefix("torrent:").filter(|_| it.status != "done").and_then(|r| r.split_once('/')).and_then(|(h, i)| Some((h, i.parse::<usize>().ok()?))) else { return vec![] };
    let files = torrent::names(app, hash);
    let Some(video) = files.get(idx) else { return vec![] };
    let want = wanted(app);
    let mut l = belongs(video, &files);
    l.retain(|x| want.contains(&x.1) || x.1.is_empty());
    l.sort_by_key(|x| (want.iter().position(|w| *w == x.1).unwrap_or(9), !x.2.is_empty()));
    let mut out = vec![];
    for (i, lang, title) in l.into_iter().take(3) {
        // (a page in the player's own reader, so it comes in before the film does)
        let get = async { anyhow::Ok(app.http.get(app.here(&format!("/torrent/{hash}/{i}"))).again().await?.error_for_status()?.bytes().await?) };
        let Ok(Ok(b)) = tokio::time::timeout(Duration::from_secs(40), get).await else { continue };
        match store(app, it.id, &files[i], &b, lang, title, false) { Ok(v) => out.push(v), Err(e) => eprintln!("subtitles: {}: {e}", files[i]) }
    }
    out
}

/// What the subtitle sources have for it, the best first: [{url, lang, by, title, exact}].
pub async fn online(app: &App, it: &Item) -> Result<Vec<Value>> {
    let (Some(t), Some(id)) = (it.meta_type.as_deref().filter(|t| !t.is_empty()), it.meta_id.as_deref().filter(|t| !t.is_empty())) else { bail!("Lumen doesn't know which movie or episode this is, so it can't look for its subtitles. Pick a file instead.") };
    // The file's name and its fingerprint: the source puts the ones that were made for it first.
    let d = crate::addons::direct(app, it.id).unwrap_or_default();
    let mut said: Vec<(&str, String)> = vec![];
    if it.status == "done" {
        let p = PathBuf::from(&it.file);
        let (q, len) = (p.clone(), std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0));
        if let Some(h) = tokio::task::spawn_blocking(move || fingerprint(&q)).await.ok().flatten() { said.push(("videoHash", h)); }
        if len > 0 { said.push(("videoSize", len.to_string())); }
        if let Some(n) = p.file_name() { said.push(("filename", n.to_string_lossy().into())); }
    } else if let Some((h, i)) = it.url.strip_prefix("torrent:").and_then(|r| r.split_once('/')) {
        if let Some(n) = i.parse::<usize>().ok().and_then(|i| torrent::names(app, h).get(i).cloned()) { said.push(("filename", n.rsplit('/').next().unwrap_or("").into())); }
    } else { for k in ["videoHash", "videoSize", "filename"] { if let Some(v) = d[k].as_str() { said.push((k, v.into())); } } }
    let l = crate::addons::all_subtitles(app, t, id, &said).await?;
    Ok(l.into_iter().map(|x| { let (l, by) = (x["lang"].as_str().unwrap_or(""), x["by"].clone()); let own = ["title", "name", "label"].iter().find_map(|k| x[k].as_str().filter(|t| !t.trim().is_empty())).unwrap_or(""); json!({ "url": x["url"], "lang": match code(l) { "" => l, c => c }, "title": own, "by": by, "id": mark(x["url"].as_str().unwrap_or("")), "exact": x["m"] == "h" }) }).collect())
}

/// Gets one of those and keeps it with the video.
pub async fn take(app: &App, id: i64, url: &str, lang: &str, title: &str, on: bool) -> Result<Value> {
    if !url.starts_with("http") { bail!("That isn't a link"); }
    let r = app.http.get(url).timeout(Duration::from_secs(30)).again().await?.error_for_status()?;
    if r.content_length().is_some_and(|n| n > 20 << 20) { bail!("That's too big for subtitles"); }
    let b = crate::again::UpTo::up_to(r, 20 << 20).await?;
    store(app, id, url, &b, code(lang), title, on)
}
/// A file of your own.
pub fn own(app: &App, id: i64, file: &Path) -> Result<Value> {
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if std::fs::metadata(file)?.len() > 20 << 20 { bail!("“{name}” is too big for subtitles"); }
    let b = std::fs::read(file)?;
    store(app, id, &name, &b, code(&stem(&name)), &stem(&name), true)
}
/// The best one in your first language, when the video has none.
pub async fn best(app: &App, it: &Item) -> Result<Option<Value>> {
    if !app.settings().auto_subs { return Ok(None); }
    let l = online(app, it).await?;
    for w in wanted(app) {
        for x in l.iter().filter(|x| x["lang"] == w).take(3) {
            match take(app, it.id, x["url"].as_str().unwrap_or(""), w, "", false).await { Ok(v) => return Ok(Some(v)), Err(e) => eprintln!("subtitles: {}", crate::words::once(&e.to_string())) }
        }
    }
    Ok(None)
}
/// Which one is on now (its path), or none of the kept ones; and how much later it was put.
pub fn chosen(app: &App, id: i64, path: Option<&str>, late: Option<f64>) {
    let mut k = kept(app, id);
    if let Some(p) = path { k["on"] = json!(k["list"].as_array().into_iter().flatten().filter_map(|x| x["file"].as_str()).find(|f| p.ends_with(*f)).unwrap_or("")); }
    if let Some(l) = late { k["late"] = json!((l * 100.0).round() / 100.0); }
    if k["list"].as_array().is_some_and(|l| l.is_empty()) && k["late"].as_f64().unwrap_or(0.0) == 0.0 { if app.db.kv(&format!("subs:{id}")).is_none() { return; } }
    keep(app, id, &k);
}

fn store(app: &App, id: i64, from: &str, b: &[u8], lang: &str, title: &str, on: bool) -> Result<Value> {
    let (b, name) = unpack(b, from)?;
    let e = ext(&name);
    // Subtitles that are pictures come as two files; one of them alone is nothing.
    if b.starts_with(&[0, 0, 1, 0xba]) || e == "idx" { bail!("These subtitles are pictures in two files. Put both next to the video, with its name."); }
    let text = letters(&b, lang);
    let e = shape(&text).ok_or_else(|| anyhow!("There are no subtitles in it"))?;
    let lang = if lang.is_empty() { code(&stem(&name)) } else { lang };
    let file = format!("kept-{id}-{}.{e}", mark(from));
    crate::write_whole(&folder(app).join(&file), &text)?;
    let mut k = kept(app, id);
    let title = crate::links::one_line(title);
    let mut l = k["list"].as_array().cloned().unwrap_or_default();
    l.retain(|x| x["file"] != file.as_str());
    l.insert(0, json!({ "file": file, "lang": lang, "title": title }));
    for old in l.drain(l.len().min(8)..) { if let Some(f) = old["file"].as_str() { let _ = std::fs::remove_file(folder(app).join(f)); } }
    k["list"] = json!(l);
    if on { k["on"] = json!(file); k["late"] = json!(0.0); }
    keep(app, id, &k);
    Ok(json!({ "path": folder(app).join(&file), "lang": lang, "title": title, "kept": true }))
}
/// Which kind of subtitles this is, by what's in it; None: none at all.
fn shape(t: &str) -> Option<&'static str> {
    let start = t.trim_start_matches(['\u{feff}', ' ', '\r', '\n']);
    let low = start.get(..start.len().min(300)).or_else(|| start.char_indices().nth(100).map(|x| &start[..x.0])).unwrap_or(start).to_lowercase();
    if low.starts_with("webvtt") { return Some("vtt"); }
    if low.contains("[script info]") { return Some(if t.contains("[V4+ Styles]") { "ass" } else { "ssa" }); }
    if low.contains("<sami") { return Some("smi"); }
    if low.starts_with("<!doctype") || low.starts_with("<html") { return None; }
    if crate::re!(r"\d{1,2}:\d{2}:\d{2}[,.:]\d{1,3}\s*-->").is_match(t) || crate::re!(r"\d{1,2}:\d{2}\.\d{3}\s*-->").is_match(t) { return Some("srt"); }
    if crate::re!(r"(?m)^\{\d+\}\{\d*\}").is_match(t) { return Some("sub"); }
    None
}
/// Out of a zip or gz, if it came in one.
fn unpack(b: &[u8], name: &str) -> Result<(Vec<u8>, String)> {
    use std::io::Read;
    if b.starts_with(&[0x1f, 0x8b]) { let mut o = vec![]; flate2::read::GzDecoder::new(b).take(20 << 20).read_to_end(&mut o)?; return Ok((o, name.trim_end_matches(".gz").into())); }
    if !b.starts_with(b"PK\x03\x04") { return Ok((b.to_vec(), name.into())); }
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b))?;
    let mut best: Option<(u64, usize, String)> = None;
    for i in 0..z.len().min(500) {
        let f = z.by_index(i)?;
        let n = f.name().to_string();
        if EXT.contains(&ext(&n).as_str()) && !n.contains("__MACOSX") && best.as_ref().is_none_or(|x| f.size() > x.0) { best = Some((f.size(), i, n)); }
    }
    let (_, i, n) = best.ok_or_else(|| anyhow!("There are no subtitles in that zip"))?;
    let mut o = vec![];
    z.by_index(i)?.take(20 << 20).read_to_end(&mut o)?;
    Ok((o, n))
}

/// OpenSubtitles' fingerprint of a video: its size, and its first and last 64 kB added up.
fn fingerprint(p: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    if len < 65536 * 2 { return None; }
    let mut sum = len;
    let mut b = vec![0u8; 65536];
    for at in [0, len - 65536] {
        f.seek(SeekFrom::Start(at)).ok()?;
        f.read_exact(&mut b).ok()?;
        for w in b.chunks_exact(8) { sum = sum.wrapping_add(u64::from_le_bytes(w.try_into().ok()?)); }
    }
    Some(format!("{sum:016x}"))
}

/// A download is finished: subtitles along with it, so they're there without internet too.
pub fn after_download(app: &App, id: i64) {
    let app = app.clone();
    tokio::spawn(async move {
        let Some(it) = app.db.item(id).filter(|i| i.status == "done" && !i.is_audio && i.meta_id.as_deref().is_some_and(|m| !m.is_empty())) else { return };
        let want = wanted(&app);
        let mine = |l: &str| want.first() == Some(&code(l));
        if here(&app, &it)["list"].as_array().into_iter().flatten().any(|x| mine(x["lang"].as_str().unwrap_or("")) && x["title"] != "only foreign lines") { return; }
        let info = crate::media::probe(&app, &it.file).await.unwrap_or_default();
        // (a track that doesn't say its language is most likely the one)
        if info["subs"].as_array().into_iter().flatten().any(|s| s["forced"] != true && (mine(s["lang"].as_str().unwrap_or("")) || matches!(s["lang"].as_str().unwrap_or(""), "" | "und"))) { return; }
        if let Err(e) = best(&app, &it).await { eprintln!("subtitles: {}", crate::words::once(&e.to_string())); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages() {
        for (said, is) in [("eng", "en"), ("English", "en"), ("pt-BR", "pt"), ("2_English", "en"), ("en.hi", "en"), ("English (SDH)", "en"), ("hi", "hi"), ("hindi", "hi"), ("Русский", "ru"), ("zh-Hans", "zh"), ("brazilian portuguese", "pt"), ("track", ""), ("", ""), ("한국어", "ko"), ("हिन्दी", "hi")] { assert_eq!(code(said), is, "{said}"); }
        assert_eq!((kind("en.forced"), kind("en.hi"), kind("hi"), kind("English SDH"), kind("nl")), ("only foreign lines", "with sounds described", "", "with sounds described", ""));
    }

    #[test]
    fn which_file_goes_with_which() {
        let b = |v: &str, l: &[&str]| { let l: Vec<String> = l.iter().map(|x| x.to_string()).collect(); belongs(v, &l).into_iter().map(|(i, c, k)| format!("{} {c} {k}", l[i]).trim().to_string()).collect::<Vec<_>>() };
        assert_eq!(b("F/Film.2020.mkv", &["F/Film.2020.mkv", "F/Film.2020.srt", "F/film.2020.EN.srt", "F/Film.2020.nl.forced.ass", "F/Film.2020.txt", "G/Film.2020.srt", "F/Film.20201.srt"]),
            ["F/Film.2020.srt", "F/film.2020.EN.srt en", "F/Film.2020.nl.forced.ass nl only foreign lines"]);
        assert_eq!(b("Ep 1.mkv", &["Ep 1.mkv", "Ep 10.mkv", "Ep 1.srt", "Ep 10.srt"]), ["Ep 1.srt"]);
        assert_eq!(b("M/Movie.mp4", &["M/Movie.mp4", "M/Subs/2_English.srt", "M/Subs/3_French.srt", "M/Subs/x.idx", "M/Subs/x.sub", "M/Extras/English.srt", "M/English.srt"]),
            ["M/Subs/2_English.srt en", "M/Subs/3_French.srt fr", "M/Subs/x.idx", "M/English.srt en"]);
        let show = ["S/Show.S01E01.x.mkv", "S/Show.S01E02.x.mkv", "S/Subs/Show.S01E01.x/2_English.srt", "S/Subs/Show.S01E02.x/2_English.srt", "S/Subs/Show.S01E02.x/3_Dutch.srt", "S/show.s01e01.srt", "S/Other.S01E02.srt"];
        assert_eq!(b("S/Show.S01E02.x.mkv", &show), ["S/Subs/Show.S01E02.x/2_English.srt en", "S/Subs/Show.S01E02.x/3_Dutch.srt nl"]);
        assert_eq!(b("S/Show.S01E01.x.mkv", &show), ["S/Subs/Show.S01E01.x/2_English.srt en", "S/show.s01e01.srt"]);
    }

    #[test]
    fn old_letters() {
        let text = |t: &str| (1..6).map(|i| format!("{i}\r\n00:00:0{i},000 --> 00:00:0{i},900\r\n{t}\r\n\r\n")).collect::<String>();
        for (enc, lang, t) in [(encoding_rs::WINDOWS_1251, "ru", "Привет, как дела? Всё хорошо."), (encoding_rs::WINDOWS_1250, "pl", "Zażółć gęślą jaźń, proszę."), (encoding_rs::WINDOWS_1253, "el", "Καλημέρα, τι κάνεις σήμερα;"), (encoding_rs::WINDOWS_1254, "tr", "Teşekkür ederim, iyi günler dilerim. Işık açık."),
            (encoding_rs::WINDOWS_1256, "ar", "مرحبا، كيف حالك اليوم؟"), (encoding_rs::SHIFT_JIS, "ja", "おはようございます。元気ですか。"), (encoding_rs::EUC_KR, "ko", "안녕하세요. 잘 지내세요?"), (encoding_rs::GBK, "zh", "你好，今天怎么样？我很好。"), (encoding_rs::WINDOWS_1252, "fr", "“Ça va très bien”, répondit-elle… où étais-tu ?")] {
            let s = text(t);
            assert_eq!(letters(&enc.encode(&s).0, lang), s, "{lang}");
            assert_eq!(letters(&enc.encode(&s).0, ""), s, "{lang} without being told");
        }
        let s = text("Hello there");
        let wide: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(letters(&wide, "en"), s);
        assert_eq!(letters(s.as_bytes(), "en"), s);
    }

    #[test]
    fn what_kind() {
        assert_eq!((shape("\u{feff}1\r\n00:00:01,000 --> 00:00:02,000\r\nHi"), shape("WEBVTT\n\n00:01.000 --> 00:02.000\nHi"), shape("[Script Info]\n[V4+ Styles]"), shape("{0}{25}Hi"), shape("<!DOCTYPE html><p>404"), shape("nothing")), (Some("srt"), Some("vtt"), Some("ass"), Some("sub"), None, None));
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        use std::io::Write;
        for (n, t) in [("readme.txt", "x".repeat(900)), ("a/Film.srt", "1\n00:00:01,000 --> 00:00:02,000\nHi".into())] { z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap(); z.write_all(t.as_bytes()).unwrap(); }
        let (b, n) = unpack(&z.finish().unwrap().into_inner(), "x.zip").unwrap();
        assert_eq!((shape(&letters(&b, "")), n.as_str()), (Some("srt"), "a/Film.srt"));
    }
}

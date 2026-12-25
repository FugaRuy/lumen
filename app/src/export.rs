//! "Export": turns downloads into normal files in the phone's Downloads/Lumen folder. The engine
//! converts (a job in Downloads); this shows the choices and starts it.

use crate::{AppWindow, ExportKind, ExportState};
use lumen::db::{Item, ItemQuery};
use serde_json::json;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

thread_local! {
    /// What's waiting for a choice in the sheet.
    static WHAT: RefCell<Vec<Item>> = const { RefCell::new(Vec::new()) };
}

const VIDEO: &[(&str, &str, &str)] = &[
    ("original", "Original file", "Exactly as downloaded, subtitles next to it. The quickest."),
    ("phone", "MP4 for any device", "Up to 1080p, subtitles inside. Converting can take a while."),
    ("phone-small", "Small MP4 (720p)", "About a third of the size. Converting can take a while."),
    ("fit", "Fit in so many MB", "For Discord, an e-mail… You choose the size."),
    ("windows", "MKV with everything", "Every audio track and subtitle, for PC and TV."),
    ("mp3", "Sound only (MP3)", "For listening without the picture."),
];
/// "Fit in so many MB".
const SIZES: &[(&str, &str, &str)] = &[("8", "8 MB", ""), ("10", "10 MB", "Discord"), ("16", "16 MB", ""), ("25", "25 MB", "Most e-mail"), ("50", "50 MB", ""), ("100", "100 MB", ""), ("200", "200 MB", ""), ("500", "500 MB", ""), ("1000", "1 GB", "")];
const AUDIO: &[(&str, &str, &str)] = &[
    ("original", "Original file", "Exactly as downloaded. The quickest."),
    ("mp3", "MP3 (320 kbps)", "Works on everything, with cover and tags."),
    ("m4a", "M4A (256 kbps)", "Smaller than MP3 at the same quality."),
    ("opus", "Opus", "The smallest files that still sound good."),
    ("flac", "FLAC", "Loses nothing from the file you have. Big files."),
];

fn is_read(i: &Item) -> bool { matches!(i.section.as_str(), "manga" | "book" | "novel" | "comic") }
fn ready(i: &Item) -> bool { i.status == "done" && !i.file.is_empty() && std::path::Path::new(&i.file).exists() }

/// Opens the choices for these items (only what's downloaded counts).
pub fn open(ui: &AppWindow, items: Vec<Item>, title: &str) {
    let items: Vec<Item> = items.into_iter().filter(ready).collect();
    if items.is_empty() { crate::toast(ui.as_weak(), "Download it first — then you can export it".into()); return; }
    let n = items.len();
    let kinds: Vec<(&str, &str, &str)> = if items.iter().all(is_read) {
        let kind = |k: &str| items.iter().all(|i| lumen::reader::kind_of(std::path::Path::new(&i.file)) == k);
        let one = if n == 1 { "One file" } else { "One file per title, with everything in it" };
        let mut v = vec![];
        if kind("images") { v.push(("cbz", "CBZ (comic file)", one)); if !items.iter().all(|i| i.file.to_lowercase().ends_with(".pdf")) { v.push(("pdf", "PDF", one)); } }
        else if items.iter().all(|i| matches!(lumen::reader::kind_of(std::path::Path::new(&i.file)), "html" | "text")) { v.push(("epub", "EPUB (e-book)", one)); }
        v.push(("original", "Original files", "Exactly as downloaded"));
        v
    } else if items.iter().all(lumen::export::is_audio_item) { AUDIO.to_vec() } else { VIDEO.iter().filter(|k| k.0 != "fit" || n == 1).copied().collect() };
    let es = ui.global::<ExportState>();
    es.set_title(title.into());
    es.set_sub(format!("{}Goes to Downloads → Lumen", if n == 1 { String::new() } else { format!("{n} downloaded files · ") }).into());
    es.set_kinds(ModelRc::from(Rc::new(VecModel::from(kinds.into_iter().map(|(k, a, b)| ExportKind { key: k.into(), name: a.into(), hint: b.into() }).collect::<Vec<_>>()))));
    es.set_open(true);
    WHAT.with(|w| *w.borrow_mut() = items);
}

/// Which size: the ones this video can be made into, and how sharp it will be.
fn sizes(ui: &AppWindow) {
    let Some(i) = WHAT.with(|w| w.borrow().first().cloned()) else { return };
    let (now, long) = (std::fs::metadata(&i.file).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0), i.duration.unwrap_or(0.0).max(1.0));
    let kinds: Vec<ExportKind> = SIZES.iter().filter_map(|(k, name, what)| {
        let mb: f64 = k.parse().ok()?;
        if now > 0.0 && mb >= now { return None; }
        let (_, _, h) = lumen::clips::plan(mb, long, 0, true)?;
        Some(ExportKind { key: format!("fit:{k}").into(), name: (*name).into(), hint: format!("{}About {h}p{}", if what.is_empty() { String::new() } else { format!("{what} · ") }, if h <= 240 { ", so quite blurry" } else { "" }).into() })
    }).collect();
    let es = ui.global::<ExportState>();
    es.set_sub(if kinds.is_empty() { "It's too long for a small file. A clip of the best part does fit: three dots in the player → Make a clip.".into() } else { format!("It's {} now. Converting can take a while.", crate::downloads::size((now * 1e6) as u64)).into() });
    es.set_kinds(ModelRc::from(Rc::new(VecModel::from(kinds))));
    es.set_open(true);
}

pub fn open_ids(ui: &AppWindow, ids: &[i64], title: &str) {
    let Some(e) = crate::ENGINE.get() else { return };
    open(ui, ids.iter().filter_map(|i| e.app.db.item(*i)).collect(), title);
}

/// Everything downloaded of one kind: "video", "music" or "read".
pub fn all_of(what: &str) -> Vec<Item> {
    let Some(e) = crate::ENGINE.get() else { return vec![] };
    let mut v = e.app.db.items(&ItemQuery { status: Some("downloaded".into()), section: Some("*".into()), limit: Some(1_000_000), ..Default::default() }).unwrap_or_default();
    v.retain(|i| ready(i) && match what { "read" => is_read(i), "music" => !is_read(i) && lumen::export::is_audio_item(i), _ => !is_read(i) && !lumen::export::is_audio_item(i) });
    v
}

pub fn wire(ui: &AppWindow) {
    let _ = lumen::export::SAVE.set(|file, folder, name| crate::jvm::save_to_downloads(file, folder, name));
    let w = ui.as_weak();
    ui.global::<ExportState>().on_pick(move |kind| {
        if kind == "fit" { if let Some(ui) = w.upgrade() { sizes(&ui); } return; }
        if let Some(mb) = kind.strip_prefix("fit:") {
            let Some(i) = WHAT.with(|x| x.borrow_mut().pop()) else { return };
            crate::clip::start(w.clone(), json!({ "id": i.id, "mb": mb.parse::<f64>().unwrap_or(10.0) }), "video");
            return;
        }
        let items = WHAT.with(|x| std::mem::take(&mut *x.borrow_mut()));
        let Some(engine) = crate::ENGINE.get().cloned() else { return };
        let (w, kind) = (w.clone(), kind.to_string());
        if items.first().is_some_and(is_read) { crate::rt().spawn(read(engine, items, kind, w)); return; }
        let ids: Vec<i64> = items.iter().map(|i| i.id).collect();
        crate::rt().spawn(async move {
            match engine.call("POST", "/api/export", Some(json!({ "ids": ids, "profile": kind }))).await {
                Ok(r) => crate::toast(w, format!("Exporting {} — see Downloads", match r["count"].as_i64() { Some(1) | None => "1 file".to_string(), Some(n) => format!("{n} files") })),
                Err(e) => crate::toast(w, format!("Couldn't export: {e}")),
            }
        });
    });
}

/// Manga, comics, novels and books: one file per title (or the originals), then into Downloads.
async fn read(engine: std::sync::Arc<lumen::Embedded>, items: Vec<Item>, kind: String, w: slint::Weak<AppWindow>) {
    let mut groups: Vec<(String, Vec<Item>)> = vec![];
    for i in items {
        let t = i.source_title.clone();
        match groups.iter_mut().find(|g| g.0 == t && !t.is_empty()) { Some(g) => g.1.push(i), None => groups.push((t, vec![i])) }
    }
    crate::toast(w.clone(), "Exporting…".into());
    let app = engine.app.clone();
    let staged = PathBuf::from(app.settings().media_dir).join("Exports");
    let (mut done, mut failed) = (0, String::new());
    for (title, g) in groups {
        // Originals stay separate files, in a folder per title; a folder of pictures becomes a zip.
        let parts: Vec<Vec<i64>> = if kind == "original" { g.iter().map(|i| vec![i.id]).collect() } else { vec![g.iter().map(|i| i.id).collect()] };
        let folder = if parts.len() > 1 { lumen::tools::safe_name(&title) } else { String::new() };
        for ids in parts {
            let r = async {
                let p = lumen::books::export(&app, &ids, &kind, "").await?;
                let (staged, folder) = (staged.clone(), folder.clone());
                tokio::task::spawn_blocking(move || {
                    let r = crate::jvm::save_to_downloads(&p, &folder, &p.file_name().unwrap_or_default().to_string_lossy());
                    if p.starts_with(&staged) { let _ = std::fs::remove_file(&p); }
                    r
                }).await?
            }.await;
            match r { Ok(()) => done += 1, Err(e) => failed = e.to_string() }
        }
    }
    let files = if done == 1 { "1 file".to_string() } else { format!("{done} files") };
    crate::toast(w, match (done, failed.as_str()) { (_, "") => format!("Saved {files} in Downloads → Lumen"), (0, e) => format!("Couldn't export: {e}"), (_, e) => format!("Saved {files}; some didn't work: {e}") });
}

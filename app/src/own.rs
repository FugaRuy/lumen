//! Settings → My files: folders of videos and music on the phone (they stay where they are),
//! and books, novels, comics and audiobooks chosen from anywhere (copied in).

use crate::settings::{action, header, info, local};
use crate::{AppWindow, SetRow, SettingsState};
use serde_json::json;
use slint::{ComponentHandle, Weak};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use parking_lot::Mutex;

type Folders = BTreeMap<PathBuf, Vec<PathBuf>>;
/// What was found on the phone, per kind; None until you ask to see it.
static FOUND: Mutex<[Option<Folders>; 2]> = Mutex::new([None, None]);
/// Waiting for the phone's "Allow Lumen to…?" for this kind.
static ASKING: Mutex<Option<String>> = Mutex::new(None);

fn n_of(kind: &str) -> usize { if kind == "music" { 1 } else { 0 } }
fn added() -> Vec<(String, PathBuf)> {
    local()["own_folders"].as_array().into_iter().flatten().filter_map(|x| x.as_str()?.split_once(':').map(|(k, p)| (k.to_string(), PathBuf::from(p)))).collect()
}
/// How many folders you added, and whether Lumen has been able to look in them since it started.
pub fn folders(kind: &str) -> usize { added().iter().filter(|x| x.0 == kind).count() }
pub fn seen(kind: &str) -> bool { FOUND.lock()[n_of(kind)].is_some() }
fn save_added(v: &[(String, PathBuf)]) {
    crate::settings::keep("own_folders", json!(v.iter().map(|(k, p)| format!("{k}:{}", p.display())).collect::<Vec<_>>()));
}

/// The phone's files per folder, without Lumen's own.
fn scan(kind: &str) -> Folders {
    let mine = crate::ENGINE.get().map(|e| PathBuf::from(e.app.settings().media_dir));
    let mut f = Folders::new();
    for p in crate::jvm::media_list(kind) {
        if mine.as_ref().is_some_and(|m| p.starts_with(m)) || p.to_string_lossy().contains("/Download/Lumen/") { continue; }
        if let Some(d) = p.parent() { f.entry(d.to_path_buf()).or_default().push(p.clone()); }
    }
    f
}

/// "/storage/emulated/0/Movies/Dune" → "Movies/Dune".
fn short(p: &Path) -> String { p.strip_prefix("/storage/emulated/0").unwrap_or(p).display().to_string() }
fn count(n: usize, kind: &str) -> String {
    let w = if kind == "music" { "song" } else { "video" };
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

pub fn rows(v: &mut Vec<SetRow>) {
    let have = added();
    let found = FOUND.lock();
    for (kind, title, what) in [("video", "Videos on this phone", "videos"), ("music", "Music on this phone", "music")] {
        v.push(header(title));
        let Some(f) = &found[n_of(kind)] else {
            let n = have.iter().filter(|x| x.0 == kind).count();
            v.push(action(&format!("own-scan:{kind}"), "Choose folders", &if n == 0 { if kind == "music" { "Your music stays where it is".into() } else { "Your videos stay where they are".into() } } else { format!("{n} added. New files show up by themselves.") }, "Show", false));
            continue;
        };
        let is_in = |d: &PathBuf| have.iter().any(|x| x.0 == kind && x.1 == *d);
        let mut list: Vec<(&PathBuf, usize)> = f.iter().map(|(d, x)| (d, x.len())).collect();
        // A folder you added stays listed when it's empty or gone, so it can be removed.
        list.extend(have.iter().filter(|x| x.0 == kind && !f.contains_key(&x.1)).map(|x| (&x.1, 0)));
        if list.is_empty() { v.push(info(&format!("No {what} found"), "Files Lumen downloaded are already in your library")); }
        if list.len() > 1 && list.iter().any(|x| !is_in(x.0)) { v.push(action(&format!("own-all:{kind}"), "Everything", &count(list.iter().map(|x| x.1).sum(), kind), "Add all", false)); }
        // Added ones first; camera and chat folders last.
        let last = |d: &Path| { let s = short(d).to_lowercase(); s.starts_with("dcim") || s.contains("whatsapp") || s.contains("telegram") || s.contains("screen") };
        list.sort_by_key(|(d, n)| (!is_in(d), last(d), std::cmp::Reverse(*n)));
        for (d, n) in list {
            let name = d.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            let on = is_in(d);
            v.push(action(&format!("{}:{kind}:{}", if on { "own-del" } else { "own-add" }, d.display()), &name, &format!("{} · {}", count(n, kind), short(d)), if on { "Remove" } else { "Add" }, on));
        }
    }
    v.push(header("Books and comics"));
    for (k, t, s) in [("book", "Books", "EPUB, Kindle (MOBI, AZW3), PDF, TXT"), ("novel", "Light novels", "EPUB, Kindle (MOBI, AZW3), TXT"), ("manga", "Manga and comics", "CBZ, CBR, CB7, ZIP. Chapters of one series are put together."), ("audiobook", "Audiobooks", "MP3, M4B, M4A and more")] {
        v.push(action(&format!("own-pick:{k}"), t, s, "Choose", false));
    }
    v.push(info("Copied into Lumen", "So they still open when the original moves. You can choose several at once."));
}

/// A button on the page.
pub fn act(ui: &AppWindow, key: &str) {
    if let Some(k) = key.strip_prefix("own-pick:") { crate::jvm::pick_files(k, true); return; }
    if let Some(k) = key.strip_prefix("own-scan:") { crate::jvm::ask_media(k); *ASKING.lock() = Some(k.to_string()); return; }
    if let Some(k) = key.strip_prefix("own-all:") {
        let dirs = FOUND.lock()[n_of(k)].as_ref().map(|f| f.keys().cloned().collect()).unwrap_or_default();
        add(ui, k, dirs);
        return;
    }
    let Some((what, rest)) = key.split_once(':') else { return };
    let Some((kind, dir)) = rest.split_once(':') else { return };
    let dir = PathBuf::from(dir);
    if what == "own-add" { add(ui, kind, vec![dir]); return; }
    // (with "Undo": where you were in them would be gone otherwise)
    let (w, kind) = (ui.as_weak(), kind.to_string());
    let d = dir.clone();
    crate::rt().spawn(async move {
        crate::undo::around(w, move |app| lumen::own::remove_folder(app, &d).map(|_| "Out of your library. The files are still on your phone.".to_string()), move |ui| {
            let Some(e) = crate::ENGINE.get() else { return };
            let mut a = added();
            a.retain(|x| !(x.0 == kind && x.1 == dir));
            if lumen::own::has(&e.app, &dir) { a.push((kind.clone(), dir.clone())); }
            save_added(&a);
            shown(ui);
        }).await;
    });
}

/// A video or song another app wants to play with Lumen, waiting for the phone's "Allow Lumen to…?".
static OPENING: Mutex<Option<PathBuf>> = Mutex::new(None);
/// "video:/storage/emulated/0/Movies/x.mkv": plays it, from where it is.
pub fn open_media(ui: &AppWindow, what: &str) {
    let Some((kind, path)) = what.split_once(':') else { return };
    let (kind, path) = (kind.to_string(), PathBuf::from(path));
    if std::fs::File::open(&path).is_err() {
        *OPENING.lock() = Some(path);
        crate::jvm::ask_media(&kind);
        *ASKING.lock() = Some(kind);
        return;
    }
    play_file(ui, kind, path, false);
}
/// `copy`: it's in Lumen's cache, and has to go somewhere it can stay.
pub fn play_file(ui: &AppWindow, kind: String, path: PathBuf, copy: bool) {
    let Some(e) = crate::ENGINE.get().cloned() else { return };
    let w = ui.as_weak();
    crate::rt().spawn(async move {
        let r = async {
            let path = if copy { let (e, k) = (e.clone(), kind.clone()); tokio::task::spawn_blocking(move || lumen::own::keep_copy(&e.app, &k, &path)).await?? } else { path };
            lumen::own::add_one(&e.app, &kind, &path).await
        }.await;
        let _ = w.upgrade_in_event_loop(move |ui| match r {
            Ok(id) => { crate::watch::refresh(ui.as_weak()); crate::music::refresh(&ui); crate::open_item(&ui, id); }
            Err(e) => crate::toast(ui.as_weak(), format!("Couldn't open that: {e}")),
        });
    });
}

fn shown(ui: &AppWindow) { crate::settings::reload(ui.as_weak()); crate::watch::refresh(ui.as_weak()); crate::music::refresh(ui); }

fn add(ui: &AppWindow, kind: &str, dirs: Vec<PathBuf>) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let found = FOUND.lock()[n_of(kind)].clone().unwrap_or_default();
    let mut a = added();
    for d in &dirs { if !a.iter().any(|x| x.0 == kind && x.1 == *d) { a.push((kind.to_string(), d.clone())); } }
    save_added(&a);
    let total: usize = dirs.iter().filter_map(|d| found.get(d)).map(|f| f.len()).sum();
    ui.global::<SettingsState>().set_busy(true);
    crate::toast(ui.as_weak(), format!("Adding {}…{}", count(total, kind), if total > 100 { " This takes a few minutes; you can go on." } else { "" }));
    let (w, kind) = (ui.as_weak(), kind.to_string());
    crate::rt().spawn(async move {
        let (mut n, mut bad) = (0, String::new());
        for d in dirs {
            let Some(f) = found.get(&d) else { continue };
            match lumen::own::add_folder(&engine.app, &kind, &d, f).await { Ok(x) => n += x, Err(e) => bad = e.to_string() }
        }
        crate::toast(w.clone(), if bad.is_empty() { format!("Added {} to your library", count(n, &kind)) } else { format!("Couldn't add everything: {bad}") });
        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { shown(&ui); } });
    });
}

/// Called regularly: did the phone's "Allow…?" get an answer?
pub fn poll(ui: &AppWindow) {
    let mut asking = ASKING.lock();
    let Some(kind) = asking.clone() else { return };
    let Some(may) = crate::jvm::media_answer() else { return };
    let yes = may != crate::jvm::May::No;
    *asking = None;
    drop(asking);
    let file = OPENING.lock().take();
    if let Some(f) = &file {
        if yes && std::fs::File::open(f).is_ok() { return play_file(ui, kind, f.clone(), false); }
        // (just this one, then: the app that gave it lets Lumen read it)
        return crate::jvm::copy_last();
    }
    if !yes {
        let what = if kind == "music" { "music" } else { "videos" };
        crate::backup::ask(ui, "own-allow", &format!("Lumen can't see your {what}"), &format!("To add {what} from this phone, allow it in the phone's settings: Permissions → {}.", if kind == "music" { "Music and audio" } else { "Photos and videos" }), "Open settings");
        return;
    }
    if may == crate::jvm::May::Some { crate::toast_with(ui.as_weak(), "Lumen sees only the videos you chose. All of them: Permissions → Photos and videos".into(), "Open", |_| crate::jvm::app_settings()); }
    let w = ui.as_weak();
    ui.global::<SettingsState>().set_busy(true);
    crate::rt().spawn_blocking(move || {
        let f = scan(&kind);
        FOUND.lock()[n_of(&kind)] = Some(f);
        crate::settings::reload(w);
    });
}

/// Files came back from the picker for a section. `open`: from another app, with "Open with Lumen": then you want to read it.
pub fn chosen(ui: &AppWindow, section: String, files: Vec<PathBuf>, open: bool) {
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    let w = ui.as_weak();
    ui.global::<SettingsState>().set_busy(true);
    crate::rt().spawn(async move {
        // The preview's files are the originals: work on copies, as the phone does.
        let files = if cfg!(target_os = "android") { files } else {
            let d = std::env::temp_dir().join("lumen-picked"); let _ = std::fs::create_dir_all(&d);
            files.iter().map(|f| { let t = d.join(f.file_name().unwrap_or_default()); let _ = std::fs::copy(f, &t); t }).collect()
        };
        let r = lumen::own::add_books(&engine.app, &section, &files).await;
        crate::settings::reload(w.clone());
        let r = match r { Ok(r) => r, Err(e) => { eprintln!("adding files to {section}: {e:#}"); return crate::toast(w, format!("Couldn't add it: {e}")); } };
        eprintln!("added to {section}: {} new, {} there, {} not for here, {} broken", r.new, r.items.len(), r.bad.len(), r.broken.len());
        let mut no = vec![];
        if !r.bad.is_empty() { no.push(format!("Lumen can't open {}", r.bad.join(", "))); }
        match r.broken.as_slice() { [] => {} [one] => no.push(one.1.clone()), l => no.push(format!("Couldn't open {}", l.iter().map(|b| b.0.as_str()).collect::<Vec<_>>().join(", "))) }
        let no = no.join(". ");
        if let (&[one], true) = (r.items.as_slice(), no.is_empty()) {
            let w2 = w.clone();
            let _ = w.upgrade_in_event_loop(move |ui| {
                if ui.get_tab() == crate::TAB_READ { crate::read::refresh(&ui); }
                if open { return crate::open_item(&ui, one); }
                let name = engine.app.db.item(one).map(|i| i.title).unwrap_or_default();
                crate::toast_with(w2, format!("“{name}” {}", if r.new == 0 { "was in your library already" } else { "added" }), "Open", move |ui| crate::open_item(ui, one));
            });
            return;
        }
        let _ = w.upgrade_in_event_loop(|ui| if ui.get_tab() == crate::TAB_READ { crate::read::refresh(&ui); });
        crate::toast(w, match (r.new, no.is_empty()) {
            (0, true) => "Already in your library".to_string(),
            (n, true) => format!("Added {n} files: see Read"),
            (0, false) => no,
            (n, false) => format!("Added {n}. {no}"),
        });
    });
}

/// At start, and when you come back to Lumen: what's new in the folders you added shows up by itself, and what you
/// deleted goes.
pub fn refresh(w: Weak<AppWindow>, start: bool) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    if added().is_empty() || LAST.lock().is_some_and(|t| t.elapsed().as_secs() < 60) { return; }
    *LAST.lock() = Some(std::time::Instant::now());
    let Some(engine) = crate::ENGINE.get().cloned() else { return };
    crate::rt().spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(if start { 8 } else { 1 })).await;
        let before = lumen::own::mark(&engine.app);
        for kind in ["video", "music"] {
            let dirs: Vec<PathBuf> = added().into_iter().filter(|x| x.0 == kind).map(|x| x.1).collect();
            if dirs.is_empty() { continue; }
            let Ok(found) = tokio::task::spawn_blocking(move || scan(kind)).await else { continue };
            if found.is_empty() { continue; } // (Lumen may not look any more, or there's nothing at all)
            for d in dirs { let _ = match found.get(&d) { Some(f) => lumen::own::add_folder(&engine.app, kind, &d, f).await, None => lumen::own::emptied(&engine.app, &d) }; }
        }
        if lumen::own::mark(&engine.app) != before { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { crate::watch::refresh(ui.as_weak()); crate::music::refresh(&ui); } }); }
    });
}

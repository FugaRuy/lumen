//! Your own files on this device: folders of videos and music stay where they are and show up in
//! the library; books and comics you choose are copied in. Taking a folder out of the library
//! never touches the files.
use crate::App;
use anyhow::{bail, Result};
use rusqlite::params;
use std::path::{Path, PathBuf};

/// Adds a folder's files ("video" or "music"). Files already there are left as they are; ones that
/// are gone from the folder leave the library. Returns how many are new.
pub async fn add_folder(app: &App, kind: &str, dir: &Path, files: &[PathBuf]) -> Result<usize> {
    if files.is_empty() { return Ok(0); } // an empty answer may just mean Lumen can't look
    let r = if kind == "music" { crate::music::import_files(app, dir, files).await? } else { crate::media::import_files(app, dir, files).await? };
    let gone: Vec<i64> = in_folder(app, dir)?.into_iter().filter(|(_, p)| !files.contains(p) && !p.exists()).map(|x| x.0).collect();
    drop_items(app, &gone)?;
    Ok(r["added"].as_u64().unwrap_or(0) as usize)
}

/// One video or song that another app opened with Lumen: it stays where it is and is in the library from now on.
pub async fn add_one(app: &App, kind: &str, file: &Path) -> Result<i64> {
    let url = format!("file:{}", file.display());
    if let Some(id) = app.db.item_by_url(&url) { return Ok(id); }
    let dir = file.parent().unwrap_or(file);
    add_folder(app, kind, dir, &[file.to_path_buf()]).await?;
    app.db.item_by_url(&url).ok_or_else(|| anyhow::anyhow!("Lumen can't play this file"))
}

/// The same for one that only the other app could reach (a copy of it, in Lumen's cache): it gets a place of its own.
pub fn keep_copy(app: &App, kind: &str, file: &Path) -> Result<PathBuf> {
    let dir = PathBuf::from(app.settings().media_dir).join("My files").join(if kind == "music" { "Music" } else { "Videos" });
    std::fs::create_dir_all(&dir)?;
    let (stem, ext) = (file.file_stem().unwrap_or_default().to_string_lossy().to_string(), file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
    let to = (1..).map(|n| dir.join(if n == 1 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") })).find(|p| !p.exists()).unwrap();
    crate::move_file(file, &to)?;
    Ok(to)
}

/// What kind of file it is, by what's in it: the ending it should have. (Some apps hand over a file without its name.)
pub fn ending(f: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut b = vec![];
    std::fs::File::open(f).ok()?.take(64 << 10).read_to_end(&mut b).ok()?;
    let has = |at: usize, x: &[u8]| b.get(at..at + x.len()) == Some(x);
    let in_it = |x: &[u8], within: usize| b[..b.len().min(within)].windows(x.len()).any(|w| w == x);
    Some(if has(0, b"PK\x03\x04") {
        let z = zip::ZipArchive::new(std::fs::File::open(f).ok()?).ok()?;
        let names: Vec<&str> = z.file_names().take(5000).collect();
        if names.contains(&"META-INF/container.xml") { "epub" } else if names.contains(&"AndroidManifest.xml") { "apk" }
        else if names.iter().any(|n| crate::reader::is_image(n)) && !names.contains(&"library.db") { "cbz" } else { "zip" }
    } else if has(0, b"Rar!\x1a\x07") { "cbr" } else if has(0, b"7z\xbc\xaf\x27\x1c") { "cb7" } else if has(60, b"BOOKMOBI") { "mobi" }
    else if in_it(b"%PDF", 1024) { "pdf" } else if has(0, &[0x1f, 0x8b]) { "tachibk" }
    else if has(4, b"ftyp") { if has(8, b"M4B") { "m4b" } else if has(8, b"M4A") { "m4a" } else { "mp4" } }
    else if has(0, &[0x1a, 0x45, 0xdf, 0xa3]) { "mkv" } else if has(0, b"OggS") { "ogg" } else if has(0, b"fLaC") { "flac" } else if has(0, b"RIFF") && has(8, b"WAVE") { "wav" }
    else if has(0, b"ID3") || b.len() > 2 && b[0] == 0xff && matches!(b[1] & 0xfe, 0xfa | 0xf2) { "mp3" }
    else if let Some(k) = crate::reader::image_kind(&b) { k }
    else if has(0, b"#EXTM3U") { "m3u8" } else if crate::torrent::looks_like_one(&b) { "torrent" } else if in_it(b"<opml", 4096) { "opml" }
    else if !b.is_empty() && !b.contains(&0) && String::from_utf8_lossy(&b).chars().filter(|c| *c == char::REPLACEMENT_CHARACTER).count() < 3 { if in_it(b"<html", 4096) || in_it(b"<!DOCTYPE html", 4096) { "html" } else { "txt" } }
    else { return None })
}
/// The same file with an ending that says what it is, if it had none that Lumen knows.
pub fn with_ending(f: PathBuf) -> PathBuf {
    const OTHERS: [&str; 12] = ["apk", "torrent", "tachibk", "gz", "zip", "opml", "xml", "m3u", "m3u8", "csv", "tsv", "json"];
    let e = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if crate::reader::kind_of(&f) != "unknown" || !kind_of(&f).is_empty() || OTHERS.contains(&e.as_str()) || ["srt", "vtt", "ass", "ssa", "sub", "ttml", "lrc"].contains(&e.as_str()) { return f; }
    let Some(e) = ending(&f) else { return f };
    let mut n = f.file_name().unwrap_or_default().to_os_string(); n.push("."); n.push(e);
    // (on a computer it's the file itself: that one keeps its name)
    let to = if cfg!(target_os = "android") { f.with_file_name(n) } else { let d = std::env::temp_dir().join("lumen-named"); let _ = std::fs::create_dir_all(&d); d.join(n) };
    let r = if cfg!(target_os = "android") { std::fs::rename(&f, &to) } else { crate::copy_file(&f, &to).map(|_| ()) };
    if r.is_ok() { to } else { f }
}

/// "video", "music" or "" by a file's name.
pub fn kind_of(f: &Path) -> &'static str {
    let e = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if crate::media::VIDEO_EXT.contains(&e.as_str()) { "video" } else if ["mp3", "m4a", "m4b", "aac", "flac", "ogg", "opus", "wav", "wma", "aiff", "alac"].contains(&e.as_str()) { "music" } else { "" }
}

/// A folder where nothing is found any more: what you deleted leaves the library. (Not when its memory card is out.)
pub fn emptied(app: &App, dir: &Path) -> Result<usize> {
    let card = dir.ancestors().filter(|a| a.parent().is_some_and(|p| p == Path::new("/storage"))).last();
    if card.is_some_and(|c| !c.exists()) { return Ok(0); }
    let gone: Vec<i64> = in_folder(app, dir)?.into_iter().filter(|x| !x.1.exists()).map(|x| x.0).collect();
    drop_items(app, &gone)?;
    Ok(gone.len())
}

/// Takes a folder out of the library. The files stay.
pub fn remove_folder(app: &App, dir: &Path) -> Result<usize> {
    let ids: Vec<i64> = in_folder(app, dir)?.into_iter().map(|x| x.0).collect();
    drop_items(app, &ids)?;
    Ok(ids.len())
}

/// Whether there's anything of this folder in the library.
pub fn has(app: &App, dir: &Path) -> bool { in_folder(app, dir).is_ok_and(|v| !v.is_empty()) }

/// Something that's different once files of yours came or went.
pub fn mark(app: &App) -> (i64, i64) { app.db.conn().query_row("SELECT COUNT(*), COALESCE(MAX(id), 0) FROM items WHERE url LIKE 'file:%'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or_default() }

/// Your own files that are directly in a folder: (item, file).
fn in_folder(app: &App, dir: &Path) -> Result<Vec<(i64, PathBuf)>> {
    let c = app.db.conn();
    let mut q = c.prepare("SELECT id, substr(url, 6) FROM items WHERE url LIKE 'file:%'")?;
    let v = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, PathBuf::from(r.get::<_, String>(1)?))))?.filter_map(|x| x.ok()).filter(|x| x.1.parent() == Some(dir)).collect();
    Ok(v)
}

fn drop_items(app: &App, ids: &[i64]) -> Result<()> {
    let mut c = app.db.conn();
    let tx = c.transaction()?;
    for id in ids {
        tx.execute("DELETE FROM playlist_items WHERE item_id=?1", params![id])?;
        tx.execute("DELETE FROM items WHERE id=?1", params![id])?;
    }
    tx.execute("DELETE FROM sources WHERE url LIKE 'local:%' AND NOT EXISTS (SELECT 1 FROM items WHERE source_id=sources.id)", [])?;
    tx.commit()?;
    Ok(())
}

/// "One Piece - Chapter 12" → "One Piece": what files of one series have in common.
pub fn series_of(stem: &str) -> String {
    let t = stem.replace('_', " ");
    // A word for chapter or volume decides; else the first number after the name.
    let word = crate::re!(r"(?i)^(.*?)[\s\-–,.(\[]*\b(?:chapter|chap|ch|volume|vol|v|c|part|book|issue|no)[\s.#]*\d.*$");
    let number = crate::re!(r"^(.*?)[\s\-–,.(\[#]*\b\d+(?:[.\-]\d+)?(?:\D.*)?$");
    let s = word.captures(&t).or_else(|| number.captures(&t)).map(|c| c[1].to_string()).unwrap_or(t);
    s.trim().trim_end_matches(['-', ' ', '.', ',', '#']).to_string()
}

/// Copies chosen books or comics into Lumen's folder and adds them. `section`: book, novel, manga or audiobook.
/// Returns how many are new and the names that can't be opened.
/// `new`: how many weren't there yet. `items`: all of them, also those that were. `bad`: can't be read here. `broken`: which,
/// and what's wrong with it.
#[derive(Default, Debug)]
pub struct Books { pub new: usize, pub items: Vec<i64>, pub bad: Vec<String>, pub broken: Vec<(String, String)> }
/// What's wrong with a book, if something is. (An empty file, or half a download, was "added" and only failed when you opened it.)
fn trouble(f: &Path, kind: &str) -> Option<String> {
    if !std::fs::metadata(f).is_ok_and(|m| m.len() > 0) { return Some("There's nothing in that file".into()); }
    match kind {
        "epub" => crate::reader::book_info(f, "").err().map(|e| { let e = e.to_string(); if e.starts_with("This ") { e } else { "That file is damaged, or it isn't a book".into() } }),
        "pdf" => { use std::io::Read; let mut b = vec![]; let ok = std::fs::File::open(f).is_ok_and(|f| f.take(1024).read_to_end(&mut b).is_ok()) && b.windows(4).any(|w| w == b"%PDF"); (!ok).then(|| "That file is damaged, or it isn't a PDF".into()) }
        _ => None,
    }
}
pub async fn add_books(app: &App, section: &str, files: &[PathBuf]) -> Result<Books> {
    let name = match section { "book" => "Books", "novel" => "Novels", "manga" => "Comics", "audiobook" => "Audiobooks", _ => bail!("Unknown section") };
    let root = PathBuf::from(app.settings().media_dir).join("My files").join(name);
    std::fs::create_dir_all(&root)?;
    let (mut r, mut back, mut placed) = (Books::default(), 0, vec![]);
    for f in files {
        let file = f.file_name().unwrap_or_default().to_string_lossy().to_string();
        let kind = crate::reader::kind_of(f);
        let ok = match section { "audiobook" => kind == "audio", "manga" => kind == "images" || kind == "pdf", _ => ["epub", "pdf", "text", "html", "images"].contains(&kind) };
        if !ok { r.bad.push(file); let _ = std::fs::remove_file(f); continue; }
        let (f2, k) = (f.clone(), kind.to_string());
        if let Some(why) = tokio::task::spawn_blocking(move || trouble(&f2, &k)).await? { r.broken.push((file, why)); let _ = std::fs::remove_file(f); continue; }
        // Chapters of one series go in a folder together, which becomes one title.
        let mut dir = root.clone();
        if section == "manga" || section == "audiobook" {
            let s = series_of(f.file_stem().unwrap_or_default().to_string_lossy().as_ref());
            dir = dir.join(crate::tools::safe_name(if s.is_empty() { "Other" } else { &s }));
        }
        std::fs::create_dir_all(&dir)?;
        let to = dir.join(&file);
        // One that was in the library but whose file was gone: it's there again, with your place in it.
        if !to.exists() && app.db.has_url(&format!("file:{}", to.display())) { back += 1; }
        crate::move_file(f, &to)?;
        placed.push(to);
    }
    if placed.is_empty() { return Ok(r); }
    r.new = crate::books::import_folder(app, section, &root.to_string_lossy()).await?["added"].as_u64().unwrap_or(0) as usize + back;
    r.items = placed.iter().filter_map(|p| app.db.item_by_url(&format!("file:{}", p.display()))).collect();
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_names() {
        for (a, b) in [("One Piece - Chapter 12", "One Piece"), ("One_Piece_ch.012.5", "One Piece"), ("Naruto v03", "Naruto"), ("Berserk Vol. 1 (2003) [scan]", "Berserk"),
            ("Dune - 01 - Beginning", "Dune"), ("Akira", "Akira"), ("Batman #12", "Batman"), ("012", ""), ("Vinland Saga 7", "Vinland Saga"), ("Mob Psycho 100 - Chapter 3", "Mob Psycho 100")] {
            assert_eq!(series_of(a), b, "{a}");
        }
    }

    #[test]
    fn a_file_without_its_name() {
        let d = std::env::temp_dir().join(format!("lumen-named-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let zip = |names: &[&str]| { let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![])); for n in names { z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap(); } z.finish().unwrap().into_inner() };
        let mut mobi = vec![0u8; 60]; mobi.extend(b"BOOKMOBI");
        for (b, e) in [(zip(&["mimetype", "META-INF/container.xml"]), "epub"), (zip(&["001.jpg", "002.png"]), "cbz"), (zip(&["AndroidManifest.xml", "res/a.png"]), "apk"), (zip(&["library.db", "files/a.jpg"]), "zip"),
            (b"%PDF-1.7 ...".to_vec(), "pdf"), (b"Rar!\x1a\x07\x01\x00".to_vec(), "cbr"), (mobi, "mobi"), (b"\0\0\0\x20ftypM4B ".to_vec(), "m4b"), (b"ID3\x04".to_vec(), "mp3"), (b"#EXTM3U\n".to_vec(), "m3u8"),
            (b"<?xml version='1.0'?><opml version='2.0'>".to_vec(), "opml"), (b"Chapter 1\nIt was a caf\xc3\xa9.".to_vec(), "txt"), (b"<html><body>Hi".to_vec(), "html"), (vec![0, 1, 2, 3, 0, 0], "")] {
            let f = d.join("file"); std::fs::write(&f, b).unwrap();
            assert_eq!(ending(&f).unwrap_or(""), e);
        }
        std::fs::write(d.join("a.txt"), "%PDF").unwrap();
        assert_eq!(with_ending(d.join("a.txt")), d.join("a.txt"), "one with a name keeps it");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn folders_come_and_go() {
        let dir = std::env::temp_dir().join(format!("lumen-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = crate::boot(dir.join("data"), 0).await.unwrap().0;
        let show = dir.join("Show");
        std::fs::create_dir_all(&show).unwrap();
        let f: Vec<PathBuf> = ["Show S01E01.mkv", "Show S01E02.mkv"].iter().map(|n| show.join(n)).collect();
        for p in &f { std::fs::write(p, b"x").unwrap(); }
        assert_eq!(add_folder(&app, "video", &show, &f).await.unwrap(), 2);
        assert_eq!(add_folder(&app, "video", &show, &f).await.unwrap(), 0, "the second time nothing is new");
        let one = app.db.item_by_url(&format!("file:{}", f[0].display())).unwrap();
        app.db.set_progress(one, 5.0, None);
        // One file is deleted by another app: only that one goes.
        std::fs::remove_file(&f[1]).unwrap();
        add_folder(&app, "video", &show, &f[..1]).await.unwrap();
        assert!(app.db.item_by_url(&format!("file:{}", f[1].display())).is_none());
        assert_eq!(app.db.item(one).unwrap().position, 5.0);
        // No answer (no permission) changes nothing.
        add_folder(&app, "video", &show, &[]).await.unwrap();
        assert!(app.db.item(one).is_some());
        assert_eq!(emptied(&app, &show).unwrap(), 0, "it's still there");
        assert_eq!(remove_folder(&app, &show).unwrap(), 1);
        assert!(f[0].exists(), "your file is never deleted");
        assert!(app.db.sources().unwrap().iter().all(|s| !s.url.starts_with("local:")));
        // Books: chosen files move in, others are reported.
        let c = dir.join("My Manga - Chapter 1.cbz");
        { let mut z = zip::ZipWriter::new(std::fs::File::create(&c).unwrap()); z.start_file("1.png", zip::write::SimpleFileOptions::default()).unwrap(); z.finish().unwrap(); }
        let bad = dir.join("setup.exe"); std::fs::write(&bad, b"x").unwrap();
        let r = add_books(&app, "manga", &[c, bad]).await.unwrap();
        assert_eq!((r.new, r.items.len(), r.bad, r.broken.len()), (1, 1, vec!["setup.exe".to_string()], 0));
        // A book; the same again; a file with nothing in it, and one that only has the name of a book.
        let (good, empty, fake) = (dir.join("good.txt"), dir.join("empty.epub"), dir.join("fake.epub"));
        std::fs::write(&good, "Once upon a time.").unwrap();
        std::fs::write(&empty, "").unwrap();
        std::fs::write(&fake, "no book").unwrap();
        let r = add_books(&app, "book", &[good.clone(), empty, fake]).await.unwrap();
        assert_eq!((r.new, r.items.len(), r.broken.iter().map(|b| b.0.as_str()).collect::<Vec<_>>()), (1, 1, vec!["empty.epub", "fake.epub"]));
        assert!(r.broken[0].1.contains("nothing in") && r.broken[1].1.contains("damaged"), "{:?}", r.broken);
        std::fs::write(&good, "Once upon a time.").unwrap();
        let again = add_books(&app, "book", &[good]).await.unwrap();
        assert_eq!((again.new, again.items), (0, r.items), "it opens the one that's there");
        assert!(app.db.shelves("manga").iter().any(|s| s["title"] == "My Manga"), "{:?}", app.db.shelves("manga"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

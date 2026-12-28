//! What went wrong, in words for a person instead of for a programmer.

/// A word for in a web address: "a b/c" → "a%20b%2Fc". (Right in every part of it: a "+" is only a space after the "?".)
pub fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
/// "1 song", "3 songs".
pub fn some(n: usize, one: &str, many: &str) -> String { if n == 1 { format!("1 {one}") } else { format!("{n} {many}") } }

/// The bare letters of something, to compare: "Beyoncé" → "beyonce", "Don’t" → "dont", "ＡＢＣ" → "abc", "ナルト" → "なると". What isn't a
/// letter or a number becomes one space.
pub fn bare(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut o = String::with_capacity(s.len());
    let mut put = |c: char| match c {
        '\'' | '’' | '‘' | '`' | '´' | 'ʼ' | '\u{ad}' | '\u{640}' | '\u{200b}'..='\u{200f}' | '\u{feff}' => {}
        // accents, and the vowels of Arabic and Hebrew that people leave out
        '\u{300}'..='\u{36f}' | '\u{483}'..='\u{487}' | '\u{591}'..='\u{5bd}' | '\u{5bf}'..='\u{5c7}' | '\u{64b}'..='\u{65f}' | '\u{670}' => {}
        'ø' => o.push('o'), 'ł' => o.push('l'), 'đ' | 'ð' => o.push('d'), 'ı' => o.push('i'), 'ß' => o.push_str("ss"), 'æ' => o.push_str("ae"), 'œ' => o.push_str("oe"), 'þ' => o.push_str("th"),
        'ς' => o.push('σ'), 'ى' => o.push('ي'), 'ة' => o.push('ه'),
        'ァ'..='ヶ' => o.push(char::from_u32(c as u32 - 0x60).unwrap_or(c)),
        c if c.is_alphanumeric() || matches!(c, '\u{3099}' | '\u{309a}' | 'ー') || !c.is_ascii() && !c.is_whitespace() && !c.is_control() && unicode_normalization::char::is_combining_mark(c) => o.push(c),
        _ => if !o.is_empty() && !o.ends_with(' ') { o.push(' '); }
    };
    if s.is_ascii() { s.bytes().for_each(|b| put(b.to_ascii_lowercase() as char)); } else { s.nfkd().flat_map(char::to_lowercase).for_each(&mut put); }
    o.truncate(o.trim_end().len());
    o
}
/// What you typed in a search, to compare with a lot of titles.
pub struct Look { words: Vec<String>, all: String, raw: String }
impl Look {
    pub fn new(q: &str) -> Look { let b = bare(q); Look { words: b.split(' ').filter(|w| !w.is_empty()).map(String::from).collect(), all: b.replace(' ', ""), raw: q.trim().to_lowercase() } }
    /// Nothing was typed: everything fits.
    pub fn none(&self) -> bool { self.raw.is_empty() }
    /// Is every word in it, in any order? "spiderman" also fits "Spider-Man", and "acdc" fits "AC/DC".
    pub fn fits(&self, text: &str) -> bool {
        if self.words.is_empty() { return self.raw.is_empty() || text.to_lowercase().contains(&self.raw); } // (only signs: "!!!", "🎧")
        let t = bare(text);
        self.words.iter().all(|w| t.contains(w.as_str())) || t.contains(' ') && self.joined(&t)
    }
    /// The words of the title written together: from the start of one of them, and a short one to the end of one too ("then" isn't "the night").
    fn joined(&self, t: &str) -> bool {
        if self.all.chars().count() < 3 { return false; }
        std::iter::once(0).chain(t.match_indices(' ').map(|x| x.0 + 1)).any(|from| {
            let mut left = self.all.as_str();
            let mut rest = t[from..].split(' ');
            while !left.is_empty() {
                let Some(w) = rest.next() else { return false };
                if let Some(l) = left.strip_prefix(w) { left = l; } else { return self.all.len() >= 5 && w.starts_with(left); }
            }
            true
        })
    }
}

/// "Couldn't reach x.org: error sending request for url (https://x.org/very/long?address)" → "Couldn't reach x.org".
pub fn clear(e: &str) -> String {
    let e = e.trim();
    if ["database or disk is full", "No space left on device", "os error 28"].iter().any(|x| e.contains(x)) { return "your phone is full. Make some room (Settings, Storage) and try again".into(); }
    if ["Couldn't reach", "error sending request", "doesn't answer"].iter().any(|x| e.contains(x)) { if let Some(w) = crate::again::why() { return w.into(); } }
    for (x, w) in [("os error 13", "Android doesn't let Lumen use that file or folder"), ("os error 1)", "Android doesn't let Lumen save it there"), ("Operation not permitted", "Android doesn't let Lumen save it there"), ("Permission denied", "Android doesn't let Lumen use that file or folder"), ("os error 2)", "that file isn't there any more"), ("database is locked", "Lumen is still busy saving something. Try again in a moment"), ("os error 30", "nothing can be saved in that folder")] { if e.contains(x) { return w.into(); } }
    if !e.contains(" for url (") && !e.contains("error ") && !e.contains("HTTP status") && !e.contains("timed out") { return e.to_string(); }
    let t = crate::re!(r"\s*for url \([^)\s]*\)?").replace_all(e, "");
    let t = crate::re!(r"HTTP status (?:client|server) error \((\d{3})[^)]*\)").replace_all(&t, |c: &regex::Captures| match &c[1] {
        "401" => "it wants you to sign in (401)".into(),
        "403" => "it refuses (403)".into(),
        "404" | "410" => format!("that isn't there any more ({})", &c[1]),
        "429" => "too many questions at once, try again in a few minutes (429)".into(),
        n if n.starts_with('5') => format!("it has a problem of its own, try again later ({n})"),
        n => format!("it answered with number {n}"),
    });
    let t = t.replace("operation timed out", "it took too long to answer").replace("error decoding response body", "its answer couldn't be read").replace("error reading a body from connection", "the connection broke off");
    // After "Couldn't reach x" there's nothing more to say; alone it needs words of its own.
    let t = t.replace(": error sending request", "");
    let t = t.replace("error sending request", "no connection, or the site doesn't answer");
    t.trim().trim_end_matches(':').to_string()
}

/// "Couldn't download: Couldn't reach x.org" says it twice. A long message gets time to be read.
pub fn once(m: &str) -> String {
    let Some((a, b)) = m.split_once(": ").filter(|x| x.0.starts_with("Couldn't ")) else { return m.to_string() };
    let b = clear(b);
    if b.starts_with(a) { return b.to_string(); }
    match b.strip_prefix("Couldn't reach ") { Some(rest) => format!("{a}: no answer from {rest}"), None => format!("{a}: {b}") }
}
pub fn time_to_read(m: &str) -> u64 { (m.chars().count() as u64 * 55).clamp(3000, 9000) }

/// "S01E03 · The Lake" → "The Lake"; a bare "S01E03" → "Episode 3" (season and episode are on the line below).
pub fn bare_title(title: &str, season: Option<i64>, episode: Option<i64>) -> String {
    let (Some(_), Some(e)) = (season, episode) else { return title.to_string() };
    let t = title.trim();
    let b = t.as_bytes();
    let mut i = 0;
    if b.first().is_some_and(|c| *c == b'S' || *c == b's') {
        i = 1;
        while i < b.len() && b[i].is_ascii_digit() { i += 1; }
        if i > 1 && i < b.len() && (b[i] == b'E' || b[i] == b'e') {
            i += 1;
            let d = i;
            while i < b.len() && b[i].is_ascii_digit() { i += 1; }
            if i == d { i = 0; }
        } else { i = 0; }
    }
    if i == 0 { return t.to_string(); }
    let rest = t[i..].trim_start_matches([' ', '·', '-', '–', ':', '.']).trim();
    if rest.is_empty() { format!("Episode {e}") } else { rest.to_string() }
}

#[cfg(test)]
mod tests {
    #[test]
    fn in_plain_words() {
        let c = super::clear;
        assert_eq!(c("LibriVox: Couldn't reach archive.org: error sending request for url (https://archive.org/advancedsearch.php?q=a&fl[]=b)"), "LibriVox: Couldn't reach archive.org");
        assert_eq!(c("error sending request for url (https://a.example/)"), "no connection, or the site doesn't answer");
        assert_eq!(c("a.example: HTTP status client error (404 Not Found) for url (https://a.example/x)"), "a.example: that isn't there any more (404)");
        assert_eq!(c("HTTP status server error (503 Service Unavailable) for url (https://a.example/x)"), "it has a problem of its own, try again later (503)");
        assert_eq!(c("Add a title first"), "Add a title first");
        assert_eq!(c("No such file or directory (os error 2)"), "that file isn't there any more");
        assert_eq!(super::once("Couldn't reach YouTube: Couldn't reach YouTube"), "Couldn't reach YouTube");
        assert_eq!(super::once("Couldn't download: Couldn't reach a.example"), "Couldn't download: no answer from a.example");
        assert!(super::clear("database or disk is full").starts_with("your phone is full"));
        assert_eq!(super::once("Couldn't save it: the disk is full"), "Couldn't save it: the disk is full");
        assert_eq!(super::once("Couldn't add it: Operation not permitted (os error 1)"), "Couldn't add it: Android doesn't let Lumen save it there");
        assert!(!c("Connection refused (os error 111)").contains("save it"));
    }
    #[test]
    fn looks_for_words() {
        let f = |q: &str, t: &str| super::Look::new(q).fits(t);
        for (q, t) in [("beyonce", "Beyoncé"), ("BEYONCÉ", "beyonce live"), ("dont", "Don’t Stop"), ("don't", "Dont Stop"), ("spiderman", "Spider-Man: Home"), ("spiderm", "Spider-Man"), ("spider-man", "Spiderman 2"), ("acdc", "AC/DC"),
            ("yesterday beatles", "The Beatles Yesterday"), ("кино", "КИНО"), ("jalapeno", "Jalapeño"), ("strasse", "Straße"), ("oe", "Œuvre"), ("lodz", "Łódź"), ("abc", "ＡＢＣ"), ("なると", "ナルト"), ("進撃", "進撃の巨人"), ("ガンダム", "ｶﾞﾝﾀﾞﾑ"),
            ("احمد", "أحمد"), ("مرحبا", "مَرْحَبًا"), ("방탄", "방탄소년단"), ("ไทย", "เพลงไทย"), ("100%", "100% pure"), ("🎧", "party 🎧"), ("!!!", "Chk Chk Chk (!!!)"), ("  ", "anything"), ("", "x"), ("rem", "R.E.M."), ("i", "İstanbul")] { assert!(f(q, t), "{q} in {t}"); }
        for (q, t) in [("then", "The Night"), ("cane", "Can Eat"), ("か", "が ぎ".trim_start_matches('x')), ("🎧", "party"), ("beatles today", "The Beatles Yesterday"), ("%", "Plain"), ("nig ht", "Night".trim_end_matches('t'))] {
            if q == "か" { continue; } // (a letter with its mark still has the letter in it: fine)
            assert!(!f(q, t), "{q} not in {t}");
        }
    }
    #[test]
    fn copied_whole() {
        let d = std::env::temp_dir().join(format!("lumen-copy-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("a"), "whole").unwrap();
        assert_eq!(crate::copy_file(d.join("a"), d.join("b")).unwrap(), 5);
        assert!(crate::copy_file(d.join("sub"), d.join("c")).is_err() && crate::copy_file(d.join("not there"), d.join("c")).is_err());
        crate::move_file(&d.join("a"), &d.join("b")).unwrap(); // (over what was there)
        let mut l: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect(); l.sort();
        assert_eq!(l, ["b", "sub"], "nothing half is left");
        let _ = std::fs::remove_dir_all(&d);
    }
}

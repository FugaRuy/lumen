//! "Something wrong?" (shake the phone, or Settings → About): a picture of the screen and a note with the version, the
//! phone and Lumen's last messages, handed to Android's share sheet. No sign-ins, no links, no names of your things.

use crate::{AppWindow, ReportState};
use slint::ComponentHandle;
use std::collections::VecDeque;

static HEARD: parking_lot::Mutex<VecDeque<String>> = parking_lot::Mutex::new(VecDeque::new());
/// Everything Lumen prints passes here; the last lines are kept for a report.
pub fn heard(line: &str) { let mut h = HEARD.lock(); if h.len() >= 250 { h.pop_front(); } h.push_back(format!("{} {}", &lumen::clock::stamp()[5..], line.chars().take(400).collect::<String>())); }

/// Takes out what's nobody's business: addresses keep only the site, and long codes, mails, quoted titles and folders go.
fn tidy(l: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static R: LazyLock<[(Regex, &str); 5]> = LazyLock::new(|| [
        (Regex::new(r#"(?i)\b([a-z][a-z0-9+.-]*://)(?:[^/\s"'@]*@)?([^/\s"'?#:]+)[^\s"']*"#).unwrap(), "$1$2/…"),
        (Regex::new(r"[\w.+-]+@[\w-]+\.[\w.]+").unwrap(), "(mail)"),
        (Regex::new(r#"[“"][^”"]{3,}[”"]"#).unwrap(), "“…”"),
        (Regex::new(r"(/(?:storage|data|sdcard)/)[^\s:]*").unwrap(), "$1…"),
        (Regex::new(r"\b[A-Za-z0-9_-]{25,}\b").unwrap(), "…"),
    ]);
    R.iter().fold(l.to_string(), |s, (r, to)| r.replace_all(&s, *to).into_owned())
}

fn text(ui: &AppWindow, words: &str) -> String {
    let l = crate::settings::local();
    let mut t = format!("What went wrong: {}\n\nLumen {} (build {})\n{}\nScreen: {} x {}, internet: {}\n", if words.trim().is_empty() { "(nothing written)" } else { words.trim() }, env!("CARGO_PKG_VERSION"), lumen::update::build().get(..7).unwrap_or("own"), crate::jvm::phone(), ui.window().size().width, ui.window().size().height, if crate::net::off() { "no" } else if lumen::jobs::METERED.load(std::sync::atomic::Ordering::Relaxed) { "mobile data" } else { "Wi-Fi" });
    if let Some(e) = crate::ENGINE.get() {
        let s = e.app.settings();
        let d = crate::smooth::told(); if !d.is_empty() { t += &format!("{d}\n"); }
        t += &format!("Settings: wifi only {}, at night only {}, VPN only {}, decoding {}, ahead {}\n", s.wifi_only, s.night_only, s.killswitch, l["decoding"].as_str().unwrap_or("standard"), l["ahead"].as_str().unwrap_or("standard"));
        t += &format!("Library: {} entries, {} add-ons, {} sources, {} downloads going\n", e.app.db.sources().map(|s| s.len()).unwrap_or(0), e.app.db.addons().len(), lumen::probe::list(&e.app).len(), e.app.jobs.snapshot().iter().filter(|j| j.finished == 0).count());
        if let Ok(p) = std::fs::read_to_string(e.app.data.join("last-problem.txt")) { if !p.trim().is_empty() { t += &format!("\nLast crash:\n{}\n", tidy(&p)); } }
    }
    t += "\nLast messages:\n";
    for x in HEARD.lock().iter() { t += &tidy(x); t.push('\n'); }
    t
}

pub fn open(ui: &AppWindow) {
    let r = ui.global::<ReportState>();
    if r.get_open() { return; }
    match ui.window().take_snapshot() { Ok(p) => { r.set_picture(slint::Image::from_rgba8(p)); r.set_has_picture(true); } Err(e) => { eprintln!("report: {e}"); r.set_has_picture(false); } }
    // (from the private space only when you say so yourself)
    r.set_with_picture(!crate::space::inside());
    r.set_words("".into());
    r.set_about("Along with it goes a note: Lumen's version, your kind of phone, a few settings and Lumen's last messages. No sign-ins or passwords, and links and titles are cut out. You choose where it goes; a copy stays in Downloads → Lumen → Reports.".into());
    ui.invoke_focus_keys();
    r.set_open(true);
}

fn send(ui: &AppWindow) {
    let r = ui.global::<ReportState>();
    let note = text(ui, &r.get_words());
    let pic = if r.get_has_picture() && r.get_with_picture() { r.get_picture().to_rgba8() } else { None };
    r.set_open(false);
    let w = ui.as_weak();
    crate::rt().spawn_blocking(move || {
        let dir = std::env::temp_dir().join("report");
        let done = (|| -> anyhow::Result<bool> {
            std::fs::create_dir_all(&dir)?;
            let when = lumen::clock::stamp();
            let t = dir.join(format!("Lumen report {when}.txt"));
            std::fs::write(&t, note)?;
            let mut l = vec![t];
            if let Some(p) = pic { let f = dir.join(format!("Lumen screen {when}.png")); image::save_buffer(&f, p.as_bytes(), p.width(), p.height(), image::ColorType::Rgba8)?; l.insert(0, f); }
            Ok(crate::jvm::share_files(&l.iter().map(|x| x.as_path()).collect::<Vec<_>>()))
        })();
        match done { Ok(true) => {} Ok(false) => crate::toast(w, format!("Saved in {}", dir.display())), Err(e) => crate::toast(w, format!("Couldn't make the report: {e}")) }
    });
}

pub fn wire(ui: &AppWindow) {
    let r = ui.global::<ReportState>();
    let w = ui.as_weak();
    r.on_close(move || { if let Some(ui) = w.upgrade() { ui.global::<ReportState>().set_open(false); ui.invoke_focus_keys(); } });
    let w = ui.as_weak();
    r.on_send(move || { if let Some(ui) = w.upgrade() { send(&ui); } });
}

#[cfg(test)]
mod tests {
    #[test]
    fn says_nothing_private() {
        let t = super::tidy(r#"GET https://me:pw@site.example.org/watch?v=abc&token=x failed for "A Film Title" by me@mail.com, key AbCdEf0123456789AbCdEf0123456789, /storage/emulated/0/Lumen/A Film.mkv: 403"#);
        for no in ["pw", "token", "Film Title", "mail.com", "0123456789", "emulated"] { assert!(!t.contains(no), "{t}"); }
        assert!(t.contains("https://site.example.org/…") && t.contains("403"), "{t}");
    }
}

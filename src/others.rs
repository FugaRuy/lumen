//! What Nuvio inside Lumen keeps (android/nuvio-in-lumen), for Lumen's backup: it has no backup of its own, and all of it goes when Lumen is
//! uninstalled. Add-ons, library, how far you are, collections and settings go along; keys of connected services don't, as with Lumen's own.
use std::path::{Path, PathBuf};

/// Its settings files that go along. (Android keeps them in one folder for the whole app; NuvioRoom.java puts "nuvio." before their names.)
const KEPT: [&str; 34] = [
    "nuvio_auth", // (without an account: that you chose that)
    "nuvio_profile_cache", "nuvio_addons", "nuvio_library", "nuvio_library_display_settings", "nuvio_watch_progress", "nuvio_watched", "nuvio_collections",
    "nuvio_collection_mobile_settings", "nuvio_continue_watching_preferences", "nuvio_home_catalog_settings", "nuvio_player_settings", "nuvio_player_track_preferences",
    "nuvio_theme_settings", "nuvio_poster_card_style", "nuvio_card_depth_style", "nuvio_season_view_mode", "nuvio_meta_screen_settings", "nuvio_stream_badge_settings",
    "nuvio_autosync_settings", "nuvio_audio_sync_settings", "nuvio_episode_release_notifications", "nuvio_plugins", "nuvio_search_history", "nuvio_resume_prompt",
    "nuvio_custom_poster_url", "nuvio_discover_selection", "nuvio_trakt_settings", "nuvio_tmdb_settings", "nuvio_mdblist_settings", "nuvio_debrid_settings", "torrent_settings",
    "episode_shuffle", "app_icon_settings",
];
const MAX: usize = 32 << 20;
/// Where they were before a backup was put back.
pub const OLD: &str = "before-restore-nuvio";

/// Lumen's own things are in files/lumen of the app's folder.
fn folder(data: &Path) -> Option<PathBuf> { if !cfg!(any(target_os = "android", test)) { return None; } Some(data.parent()?.parent()?.join("shared_prefs")) }
pub fn file(n: &str) -> bool { n.strip_prefix("nuvio.").and_then(|n| n.strip_suffix(".xml")).is_some_and(|n| KEPT.contains(&n)) }

/// Without what opens somebody's account somewhere: `<string name="debrid_x_api_key_1">...</string>` is left out.
fn without_keys(xml: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(xml.len()), xml);
    while let Some(i) = rest.find("<string name=\"") {
        let name = &rest[i + 14..];
        let Some((name, end)) = name.find('"').map(|n| &name[..n]).zip(rest[i..].find("</string>").map(|e| i + e + 9)) else { break };
        let l = name.to_ascii_lowercase();
        out.push_str(&rest[..i]);
        if !["api_key", "apikey", "token", "secret", "password", "credential", "cookie", "authorization"].iter().any(|w| l.contains(w)) { out.push_str(&rest[i..end]); }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}
/// Only what Android itself writes: a list of simple values.
fn sound(xml: &str) -> bool { xml.trim_start().starts_with("<?xml") && xml.contains("<map") && !xml.contains("<!") }

/// (name, what's in it)
pub fn pack(data: &Path) -> Vec<(String, String)> {
    let Some(d) = folder(data) else { return vec![] };
    KEPT.iter().filter_map(|n| { let n = format!("nuvio.{n}.xml"); let t = std::fs::read_to_string(d.join(&n)).ok()?; (t.len() < MAX && sound(&t)).then(|| (n, without_keys(&t))) }).collect()
}
/// Puts back what a backup had. What was there goes to `OLD`. (Its process isn't running: Lumen has only just started, and ends it before it starts again.)
pub fn put(data: &Path, from: &Path) {
    let Some(d) = folder(data) else { return };
    let new: Vec<(String, String)> = std::fs::read_dir(from).into_iter().flatten().flatten().filter_map(|e| { let n = e.file_name().to_string_lossy().to_string(); let t = std::fs::read_to_string(e.path()).ok()?; (file(&n) && sound(&t)).then_some((n, t)) }).collect();
    if new.is_empty() { return; }
    let old = data.join(OLD);
    let _ = std::fs::remove_dir_all(&old);
    let _ = std::fs::create_dir_all(&old);
    let _ = std::fs::create_dir_all(&d);
    for n in KEPT { let n = format!("nuvio.{n}.xml"); let _ = std::fs::rename(d.join(&n), old.join(&n)); let _ = std::fs::remove_file(d.join(format!("{n}.bak"))); } // (.bak: Android takes that one, when it was interrupted)
    for (n, t) in new { if let Err(e) = std::fs::write(d.join(&n), t) { eprintln!("restore: {n}: {e}"); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_keys_go_along() {
        let x = "<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<map>\n    <string name=\"addons_1\">[&quot;https://a.example/manifest.json&quot;]</string>\n    <string name=\"debrid_real_debrid_api_key_1\">SECRET</string>\n    <boolean name=\"on\" value=\"true\" />\n    <string name=\"simkl_access_token\">SECRET\nSECRET</string>\n    <string name=\"last\"></string>\n</map>";
        let y = without_keys(x);
        assert!(!y.contains("SECRET") && y.contains("a.example") && y.contains("name=\"on\"") && y.ends_with("<string name=\"last\"></string>\n</map>"), "{y}");
        assert_eq!(without_keys("<map />"), "<map />");
        assert!(sound(x) && !sound("<html>") && !sound("<?xml?><!DOCTYPE x [<!ENTITY a \"b\">]><map/>"));
        assert!(file("nuvio.nuvio_addons.xml") && ["nuvio_addons.xml", "nuvio.nuvio_simkl_auth.xml", "nuvio.nuvio_servers.xml", "nuvio.../x.xml", "app.xml"].iter().all(|n| !file(n)));
    }
}

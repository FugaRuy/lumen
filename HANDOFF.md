# Lumen — handoff

Last updated: 23 Dec 2026. For the next person (or Claude session) picking this up. Read this
before touching anything.

## What Lumen is

Ruy's personal all-in-one media app, written in Rust. It watches, downloads and keeps
movies/shows (via Stremio add-ons such as Torrentio), YouTube, YouTube Music, music, podcasts,
manga, books and novels, with everything playable offline.

- Repo: `FugaRuy/lumen` (**public** since 23 Dec 2026: never commit anything personal). Pushing to `main` builds the Android app on GitHub Actions.
- **Android is the focus right now.** It must be a 100% native Rust app: Slint UI, no WebView,
  no web pages, Material 3 / Android look. The phone is a Samsung Galaxy S24+ on Android 14.
- The Windows app keeps its web-UI window for now. Don't work on it unless asked.
- One thing at a time: finish and verify before starting something else.

## How Ruy wants things (rules)

- Never leave out standard features people expect (pause/resume/cancel on downloads, Back
  everywhere, filters, etc.). If YouTube or Stremio has it, Lumen should too.
- Simple and cozy on the surface, with categories inside categories for anything detailed
  (Settings → Advanced → Torrents, and so on). No long cluttered lists.
- yt-dlp runs **only** when downloading. Never for playback or background checks.
- Never block the phone's own controls: control-center brightness and volume, the
  back/home gestures, the volume keys.
- He tests on his phone and reports with screenshots. Assume he is right that something is
  broken; find the cause in code rather than arguing.
- Plain-language updates: what changed, what to do, what's not verified.

## Hard limits (keep these)

- Never commit or upload the Android signing key. It lives at `/root/lumen-signing` in the old
  session (`lumen-release.jks` plus `pw.txt`, alias `lumen`). Ruy still has to add the GitHub
  secrets `ANDROID_KEYSTORE_PASSWORD` and `ANDROID_KEYSTORE_B64` himself (he got a file with
  both). Until he does, CI signs with a temporary key, so he may have to uninstall before
  updating. Once he confirms, delete the copy in `/root/lumen-signing`.
- Never type passwords or keys into anything. He enters them himself.
- Don't use or commit his YouTube cookies file. The app may send his YouTube cookies (stored by
  the PC sign-in) to YouTube only.
- No live testing against piracy or manga sites. Use mock servers.
- Manga sources are rule files only and never run code.
- Only Lumen's own downloads may be deleted, never imported files.
- Tracker keys and tokens are never returned to the UI.

## Layout

| Path | What |
|---|---|
| `src/` | The engine (crate `lumen`): axum API, DB, jobs, torrents (librqbit, patched in `patches/`), add-ons, YouTube (`yt.rs`), music, manga, tracking |
| `src/yt.rs` | YouTube and YouTube Music through the InnerTube API, without yt-dlp. Covers search, home, channels, playlists, watch page, streams (ANDROID_VR → IOS → ANDROID clients), SponsorBlock, Music home/browse/radio/search, and the **stream relay** (`proxied` / `proxy_serve`) |
| `app/` | `lumen-app`: the Slint 1.19 native app. `app/ui/*.slint` for screens, `app/src/*.rs` for the logic of each screen |
| `app/src/jvm.rs` | Android calls through JNI (Sys.java). Uses the **real Activity** (`set_activity` in `android.rs`), not the ndk-context Application |
| `android/` | Gradle project. Java helpers: `LumenActivity`, `Sys`, `Playback` (MediaSession), `KeepAlive`. Also `emulator-test.sh` |
| `.github/workflows/build.yml` | Three jobs: Linux tests (plus a live YouTube check), Windows, and Android (build, emulator test on API 34, publish) |

The engine runs inside the Android app (`lumen::Embedded`): API calls go in-process via
`engine.call()`. A loopback listener serves only `/api/`, `/stream/`, `/torrent/`, `/media/`
and `/subs/` so mpv can read streams.

Playback uses libmpv (`dev.jdtech.mpv:libmpv:1.0.0` from Maven), driven from Rust
(`app/src/mpv.rs`). The video is drawn under the Slint UI in the same GL context. Music uses a
second mpv instance with no video.

## Build and test

- Engine tests: `cargo test --release --no-default-features` (62 pass).
- Desktop preview of the phone UI:
  - Start a virtual screen: `Xvfb :9 -screen 0 1080x1300x24`
  - Run: `SLINT_SCALE_FACTOR=1 target/debug/lumen-preview --data /tmp/sdata`
  - Drive it with `xdotool`; capture with `import -window root -crop 412x915+0+0`.
  - Mock Stremio add-on: `/tmp/mockaddon/server.py` on port 7811. It gives Torrentio-style
    sources with direct links, so the sources list can be played locally.
- CI:
  - Every push to `main` builds Android, except pushes that only change `.md` files. Windows builds only
    from Run workflow with "Also build Lumen.exe for Windows" ticked. **A new push cancels the running build**, so wait for the
    Android job to finish before pushing again.
  - Android job: about 35 min. It runs `android/emulator-test.sh` and prints screenshots as
    base64 between `SHOT-BEGIN` and `SHOT-END` markers in the log.
  - Fetch the log with `gh api repos/FugaRuy/lumen/actions/jobs/<id>/logs`. `gh run view` is
    blocked; use the REST `gh api` calls.
  - On success the Android job publishes `Lumen.apk` to the `android-latest` release:
    https://github.com/FugaRuy/lumen/releases/tag/android-latest
- The workspace can't reach youtube.com, Torrentio or OpenSubtitles. YouTube is only tested on
  CI, through `LUMEN_LIVE_YT=1 cargo test --lib yt::tests::live_youtube` (`YT-LIVE` lines).
  GitHub's machines get YouTube's robot check when actually playing, so playback can't be
  checked on the emulator. Only Ruy's phone shows real playback.

## State on 22 Dec 2026 (latest first)

All of this is pushed.

1. **Phone controls never blocked** (commit 0af2f1c). **Needs Ruy to confirm.**
   - Swipes that start at the screen edges (top 56 px, bottom 48 px, sides 28 px) are left to
     the phone.
   - The brightness override is dropped when the window loses focus (control center opened)
     and when the player closes.
   - mpv volume is forced to 100 so the phone's volume rules.
   - Volume keys were never swallowed (Slint leaves them unhandled).
2. **Sources (add-ons)** is its own top-level Settings page. It has one-tap Torrentio
   (`https://torrentio.strem.fun/manifest.json`), "Paste a link" (reads the clipboard) and
   "Type a link". Add a link and links shared to Lumen also accept `manifest.json` and
   `stremio://` links. **Needs Ruy to confirm adding Torrentio works on his network.** Belgian
   providers may block it; if so, the error text will say so.
3. **YouTube and YouTube Music playback goes through the engine** (40810c2).
   - Before, mpv got "loading failed" on the phone when it opened googlevideo links itself.
   - Now `/stream/yt/{random token}` fetches the file in 4 MB ranges with the engine's own HTTP
     client and serves Range requests to mpv.
   - Tested with a fake host (unit test) and live: a whole song in about 90 ms.
   - **Needs Ruy to confirm on his phone.**
4. **Sources list on title pages** (293a41d).
   - Movies show every stream: quality badge, release name, size, seeders, site, tags, with
     filter chips (All, 4K, 1080p, 720p, SD, Dual audio). "Best match" is what Play picks.
   - Tapping an episode opens a sheet with that episode's sources; a downloaded episode just
     plays.
   - With no source add-on, the page shows "Add Torrentio".
5. **Settings split into categories:** Playback, Sources, Stream quality, Subtitles, Downloads
   (with Storage), YouTube, Music, Reading, Accounts & sync, Appearance, Advanced (Torrents,
   Speed limits, Tools), About.
6. **Android 14 crash fixed** (e7ac247). JNI was passing the Application where an Activity was
   needed. That also made full screen, rotation, PiP and clipboard work for the first time, so
   any "new" behaviour there is real behaviour now.
7. **YouTube tab and Music tab built:** home, subscriptions, history, search, channels,
   playlists, watch page with related videos, SponsorBlock, Listen, Download, and a Music home
   with about 10 shelves (home, mix from the last song, Explore, charts).

## GitHub Actions billing block (22-23 Dec 2026)

Runs 51084598665 (0af2f1c) and 51084916916 never started: the private repo had hit its billing or
spending limit. Ruy made the repo public on 23 Dec 2026, because standard runners are free for
public repos. If a run fails within seconds with no steps, check its annotations for the same
billing message.

## Work of 23 Dec 2026

- **Backup and restore** (`src/backup.rs`, `app/src/backup.rs`, Settings → Backup). One zip in the phone's
  Downloads/Lumen (MediaStore, so it survives an uninstall), plus a weekly automatic one. Sign-ins are
  scrubbed from the copy. A restore is prepared in `restore/` and swapped in at the next start; the old
  library stays as `before-restore.db` for Undo. No HTTP route on purpose.
- **Wi-Fi only downloads** (Settings → Downloads → Only on Wi-Fi). `jobs::METERED` is set by the phone app.
  Torrents wait too, except one that's being watched (`torrent::watch`).
- Preferred quality: the PC saves "1080p", the phone "1080"; both are understood now.
- New Java for this is in `Sys.java` (`pickFile`, `pickedFile`, `saveToDownloads`, `restart`, `metered`).
  Reuse the first three for import and export.
- **Signing key: Ruy chose to skip it (23 Dec).** Don't ask him again. Every APK has a temporary key, so he
  uninstalls before each update. Backup → Restore brings his library and sources back; say so when it helps.
- Preview needs `libmpv-dev xvfb xdotool imagemagick`. `LUMEN_PICK` = the file the picker returns,
  `LUMEN_DOWNLOADS` = the Downloads folder, `LUMEN_METERED` = a file that, when it exists, means mobile data.

## Plan (Ruy said yes to all of it, 23 Dec 2026; one at a time, each verified)

1. Finish what's half done (the engine has most of it, the phone has no buttons):
   - [x] Export videos, music and books as normal files. `app/src/export.rs` shows the sheet; the engine
     converts, then `export::SAVE` moves the result to Downloads/Lumen (`Sys.saveToDownloads`)
   - [x] Import own files (Settings → Your own files; `src/own.rs`, `app/src/own.rs`). Video and music folders
     come from MediaStore with READ_MEDIA_VIDEO / AUDIO and stay in place; books and comics are picked and
     copied to `My files` in Lumen's folder. Subtitle files next to own videos aren't readable that way
   - [x] Podcast search by name: a row in the Watch search. Opening one adds its feed; `detail::close` takes it
     out again if nothing was followed, played or downloaded. Pages of library entries also got Remove.
     Podcasts and audiobooks play in the music player with their place, speed and skips (`music::is_talk`).
     `LUMEN_PODCAST_API` points the search at a pretend service
   - [x] Manga: Mihon backup import, categories, add sources, move a series to another source, search all
     sources (`app/src/manga.rs`; settings pages whose keys start with `manga-`). Test with
     `tests/manga_mock.py` (sites on 127.0.0.1:9941 and 127.0.0.2:9942)
   - [x] VPN protection for torrents (Settings → Advanced → Torrents). `vpn_adapter` = "auto": the phone asks
     Android every 2 s which VPN Lumen goes through (`Sys.vpn`, `protect::set_phone_vpn`) and sockets are tied
     to that network with `android_setsocknetwork` (`patches/librqbit-dualstack-sockets`). No VPN = no torrents,
     never an unprotected fallback. Preview: `LUMEN_VPN` = a file holding "adapter handle", e.g. "lo 1".
     Tested here with a pretend VPN and a real local torrent; NOT yet on a phone with a real VPN
   - [x] Songs list includes songs played from YouTube Music (`db::music_items`), with "On this phone" and
     "Remove from Songs" (`yt::forget_song`: never deletes a file, stays in playlists)
2. Better offline:
   - [x] Backup and restore
   - [x] Wi-Fi only downloads
   - [x] Notifications for new episodes, podcasts, videos and chapters (`src/news.rs`, `app/src/news.rs`, Settings →
     Notifications, the bell on Watch). Every check adds to the `news` table; `news::flush` shows what's new.
     While Lumen is closed Android runs `Checker.java` (JobScheduler) → `news::check_closed`, which opens the library
     without starting the engine; downloads are only queued. Podcast feeds are read in Rust now, so background
     checks need no yt-dlp (other followed sites still do, only while Lumen is open). Test: `lumen-preview --check`,
     `LUMEN_NEWS`, `LUMEN_TAP`, `LUMEN_YT_FEED`
   - [ ] "Get me ready for offline": next episodes, chapters and songs, up to a chosen size
3. Comfort: [ ] one search for everything, [ ] PDF reader, [ ] equalizer and smoother song changes,
   [ ] release calendar, [ ] statistics
4. Bigger: [ ] cast to TV, [ ] widgets, [ ] read aloud for novels, [ ] phone and PC sync,
   [ ] new Windows app that matches the phone app

## Known problems and open work

- **Ruy's last complaints were gestures and phone controls** (fixed, unconfirmed) **and adding
  sources** (fixed, unconfirmed). Ask him to try exactly these first.
- "App can't handle gestures" was vague. If it's still bad, get a screen recording, or ask
  which gesture (player swipes, Back, scrolling lists).
- The VPN protection has not met a real VPN yet: ask Ruy to turn on "Only with a VPN" and tap Check.
- Without YouTube sign-in, the Home feeds are built from history, subscriptions and public
  pages. Signing in on the PC gives his personal feed.
- YouTube may ask "not a robot" on VPNs and data-centre IPs. The app says to turn off the VPN.
- Windows web UI: untouched by this Android work. Leave it unless asked.

## Next steps

1. Check that the first build after going public finished, then check the emulator screenshots.
2. Ask Ruy to test in this order:
   1. Play a YouTube video and a Music song.
   2. Settings → Sources → Torrentio → Add, then open a movie and look at Sources.
   3. Play a movie source.
   4. In the player, pull down the control center and use its brightness and volume.
3. Fix whatever he reports, one thing at a time. Verify in the desktop preview, push, and wait
   for the APK.

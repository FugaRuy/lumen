# Lumen — handoff

Last updated: 26 Dec 2026. For the next person (or Claude session) picking this up. Read this
before touching anything.

## What Lumen is

Ruy's personal all-in-one media app, written in Rust. It watches, downloads and keeps
movies/shows (via Stremio add-ons), YouTube, YouTube Music, music, podcasts,
manga, books and novels, with everything playable offline.

- Repo: `FugaRuy/lumen` (**public** since 23 Dec 2026: never commit anything personal). Pushing to `main` builds the Android app on GitHub Actions.
- **Android is the focus right now.** It must be a 100% native Rust app: Slint UI, no WebView,
  no web pages (two exceptions, both because Ruy asked for what needs them: Google's sign-in page, and a site's own page when it
  wants to check that he's a person, `SiteCheck.kt`), Material 3 / Android look. The phone is a Samsung Galaxy S24+ (notes said Android 14; his screenshots look like 15 or 16).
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
- Concrete, never vague (24 Dec): in the app's texts and in messages to him. Say the number, the setting, the name.
- Everything has to look good on his S24+ in QHD+ (1440 x 3120 = 384 x 832 dp). A colour for each tab. Settings as rows of three
  icons with captions, grouped by purpose. Music has to feel like music, not like a library.

## Hard limits (keep these)

- Never commit or upload an Android signing key. Ruy chose to go without one (23 Dec 2026): don't bring it up again.
- Never type passwords or keys into anything. He enters them himself.
- Don't use or commit his YouTube cookies file. The app may send his YouTube cookies (from signing in on the phone, or
  stored by the PC sign-in) to YouTube only.
- No live testing against piracy or manga sites. Use mock servers.
- Lumen comes without any store or source filled in, and nothing for pirate sites goes in the app or the repo: no links, no
  rules, no tuning. Ruy adds sources himself. (He agrees: "not something that should be added to the app or repo".)
- Lumen's own manga sources are rule files that never run code. Since 24 Dec 2026 Ruy wants sources made for Mihon (.apk) too:
  those are programs, so each one runs in a closed box (`android/sources`: an isolated Android process without files, internet or
  rights), only when he installed it, only when signed by the store it comes from. He asked for that on 24 Dec: "cut it off so it
  only comunnicates to give me what i need and never give naything to the soruces". Everything a source gets goes through the
  gate (`Gate.kt`); never give it more than it needs for that. Never install one without him asking.
- A "verify you're human" page is shown to him and passed by him. Never solved, skipped or faked.
- Only Lumen's own downloads may be deleted, never imported files.
- Tracker keys, tokens and passwords typed in a source's settings are never returned to the UI.

## Layout

| Path | What |
|---|---|
| `src/` | The engine (crate `lumen`): axum API, DB, jobs, torrents (librqbit, patched in `patches/`), add-ons, YouTube (`yt.rs`), music, manga, tracking |
| `src/yt.rs` | YouTube and YouTube Music through the InnerTube API, without yt-dlp. Covers search, home, channels, playlists, watch page, streams (your account, VISIONOS, TV, ANDROID, IOS clients), which size to play (`choose`, `device`), SponsorBlock, Music home/browse/radio/search, and the **stream relay** (`proxied` / `proxy_serve`) |
| `src/ytaccount.rs`, `src/ytjs.rs` | The YouTube sign-ins; YouTube's player script for links with a puzzle (solver in `src/ejs`) |
| `app/` | `lumen-app`: the Slint 1.19 native app. `app/ui/*.slint` for screens, `app/src/*.rs` for the logic of each screen |
| `src/taste.rs`, `src/collection.rs` | Music: songs that fit what he plays and the artists he likes; their photos, their albums, moods |
| `app/src/look.rs` | The colours: a palette for each tab and from any cover, the change between them, the drawn record and wave |
| `app/src/tunes.rs` | What the Music tab shows (`music.rs` plays) |
| `app/src/get.rs` | The one-tap download buttons, and the one place that tells how a download stands (`States`) |
| `app/src/keep.rs`, `KeepAlive.java` | The background service with the progress notification: only while something downloads |
| `app/src/jvm.rs` | Android calls through JNI (Sys.java). Uses the **real Activity** (`set_activity` in `android.rs`), not the ndk-context Application |
| `src/ext.rs`, `android/sources` | Sources made for Mihon: stores, installing with the signature checked, updates (engine); the Kotlin part that loads and runs the .apk files in the process `:sources` and answers over a unix socket (`README.md` there) |
| `src/connect.rs`, `app/src/connect.rs`, `app/ui/sources.slint` | "Add a source": tells what any link is, tries it, adds it in the right place |
| `android/sources`: `Gate.kt`, `BoxService.kt`, `Outside.kt`, `Kept.kt` | The closed boxes: a source's file runs in an isolated process and only gets lines to servers and its own small notes, both through the gate |
| `app/src/tester.rs` | My sources: tests every source (movies, manga, books, stores), says how fast or what's wrong |
| `app/src/welcome.rs`, `src/update.rs`, `WHATSNEW.md` | First start (backup back or fresh), "Welcome back", the card about a newer Lumen. WHATSNEW: one line per new thing, newest version only; it's in the app and on the download page |
| `src/cast/`, `app/src/cast.rs`, `app/ui/cast.slint` | Playing on a TV or speaker |
| `app/src/playmenu.rs`, `app/ui/playpanel.slint` | The panels in the video player (sleep timer, speed, picture, subtitles, episodes, …) |
| `app/src/menu.rs`, `undo.rs`, `past.rs`, `net.rs`, `report.rs` | The sheet after holding something, Undo in the message at the bottom, past searches, no internet, the report with a picture of the screen |
| `src/links.rs` | What a pasted link is (YouTube, a podcast's feed, a plain file), looked up without yt-dlp |
| `src/safe.rs` | A damaged library: repaired, or the copy of yesterday (`library.safe.db`), or empty, with a sentence about it |
| `src/clock.rs`, `src/measure.rs` | Days and times by the phone's own clock (`day`, `recent`, `out`, `comes`); sizes, speeds, counts and lengths. Nothing else formats those |
| `src/subs.rs`, `app/src/subs.rs` | Subtitles from outside the video: online, next to it, a file of your own; which one is chosen is kept |
| `app/src/rows.rs` | The pictures of long song lists: only of rows you see, at most 240 kept |
| `app/src/places.rs` | Where every tab, list and settings page was left |
| `app/src/tracking.rs`, `app/ui/track.slint` | The tracking sheet of a manga or show |
| `Loading.java` | Downloads in the background on Android 14 and later (a data transfer you started). `KeepAlive` for older phones and when Android refuses |
| `src/watching.rs` | Continue watching: one line per show, with the next episode when you finished one |
| `src/covers.rs`, `app/src/covers.rs`, `src/pics.rs` | The picture of anything in the library (inside the file, beside it, looked up, or a frame out of the video), and pictures from the web kept in `data/pics` (250 MB, what's needed for downloads always stays) |
| `app/src/again.rs` | Going on where you were after Android closed Lumen (`where.json`, `queue.json`, `queue-at`) |
| `tests/ui/` | Drives the preview by what's written on the screen: `ui.py` (the driver), `monkey.py SEED SECONDS` (random fingers, `DEEP=1` for inner pages), `leak.py` (memory), `e2e.sh` (manga, export and tracking tests against pretend sites), small pretend servers |
| `app/src/night.rs`, `Night.java`, `KeepAlive.java` | Big downloads only at night: an alarm starts the engine without a window |
| `app/src/check.rs`, `SiteCheck.kt` | A site that wants to see a person: errors end with `[check:URL]`, the screen offers "Open the site" |
| `android/testsource`, `tests/sources_mock.py`, `tests/sources_phone.py` | A made-up source, its made-up site and store, and a pretend `:sources` process for the preview |
| `android/` | Gradle project. Java helpers: `LumenActivity`, `Sys`, `Playback` (MediaSession), `KeepAlive`. Also `emulator-test.sh` |
| `.github/workflows/build.yml` | Three jobs: Linux tests (plus a live YouTube check), Windows, and Android (build, emulator test on API 34, publish) |

The engine runs inside the Android app (`lumen::Embedded`): API calls go in-process via
`engine.call()`. A loopback listener serves only `/api/`, `/stream/`, `/torrent/`, `/media/`
and `/subs/` so mpv can read streams, and only behind a random key that's new at every start: every app on a phone can
reach that port. Make such an address with `app.here(path)`, never by hand. Tests get in without the key when
`debug.lumen.open` is `yes` (adb only) and always in the preview.

Playback uses libmpv (`dev.jdtech.mpv:libmpv:1.0.0` from Maven), driven from Rust
(`app/src/mpv.rs`). The video is drawn under the Slint UI in the same GL context. Music uses a
second mpv instance with no video.

## Build and test

- Engine tests: `cargo test --release --no-default-features` (84 pass); app tests: `cd app && cargo test --lib`.
- Desktop preview of the phone UI:
  - Start a virtual screen: `Xvfb :9 -screen 0 1080x1300x24`
  - Run: `SLINT_SCALE_FACTOR=1 target/debug/lumen-preview --data /tmp/sdata`
  - Drive it with `xdotool`; capture with `import -window root -crop 412x915+0+0`.
  - Mock Stremio add-on: `/tmp/mockaddon/server.py` on port 7811. It gives torrent-style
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
- The workspace can't reach youtube.com or OpenSubtitles. YouTube is only tested on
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
2. **Sources (add-ons)** is its own top-level Settings page. It has "Paste a link" (reads the clipboard) and
   "Type a link". Add a link and links shared to Lumen also accept `manifest.json` and
   `stremio://` links. Belgian providers may block some; if so, the error text
   will say so. (No add-on for torrents is named or linked anywhere in Lumen: he adds those himself.)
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
   - With no source add-on, the page shows "Add an add-on".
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

### Evening of 23 Dec: Ruy's bug reports and what was behind them

- **"A movie from the sources crashes the app"**: librqbit's web client checked certificates with
  rustls-platform-verifier, which isn't set up in a native app and panics at the first https tracker; with
  `panic = "abort"` that closed everything. Now the certificates are built in (`patches/librqbit/src/session.rs`) and
  `panic = "unwind"`. The emulator test starts a movie from a torrent with an https tracker and fails if the app closes.
- **YouTube slow to start.** Certain: the app waited for SponsorBlock (up to 5 s) and the page details, and asked one
  client after the other. Likely: YouTube's "fake buffering" (it holds the video back for about as long as its ad).
  The player request now says `isInlinePlaybackNoAd`, as uBlock Origin's filters do; several clients are asked side by
  side. NOT confirmed on his phone: Settings → YouTube → Test shows how long each way takes.
- **Wrong song played**: the slower of two taps won. `player::TURN` and `music::turn` make the last tap win.
- **Music home** is built around his taste; YouTube Music's own shelves moved to Explore.
- **Movies and episodes from sources were never marked as downloaded** (looked up under the torrent, not the title).
- **A tapped notification only opened the app**: `sharedLink` threw the tap away.
- The background service ran all day; Android 15 allows 6 hours and then kills the app. See `keep.rs`.
- The picture cache could grow past 1 GB; it's limited by size now (`images.rs`).
- If a screen fails, Lumen opens again and says so; Settings → About → Last problem has the details. Locks are
  `parking_lot` ones, which stay usable after a failure.

### Night of 24 Dec: he tested that build and hardly anything worked (what was behind it)

The lesson: a tiny test movie and a friendly pretend YouTube prove nothing. Rehearse with something like the real thing
(a 3 GB movie from a dozen slow people, a YouTube that refuses, leaving the app) before saying it's fixed.

- **Sound but no picture until he left and came back.** Android takes the window away when you go to another app or the
  screen turns off. mpv's drawing goes with it, and mpv then switches the video track OFF for good. Now
  `player::window_gone` / `window_back` / `revive_picture`: the movie waits while you're away, the track is selected again,
  and if that fails twice the file is opened again at the same place. The emulator test (10-bit HEVC in MKV) goes to the
  home screen and back and measures the brightness; its log says "the picture was off, switching it on".
  Preview: `LUMEN_NO_WINDOW=/tmp/nowin`; while that file exists there's no window.
- **"Loading…" for ages, then "loading failed".** librqbit gave each piece to one person. With 8 MB pieces and slow people
  the first one took up to a minute, which is mpv's limit. Now the ~16 MB a video waits for are shared out in 16 KB
  parts over everyone, and whoever is fast gets more (`piece_tracker.rs`, `chunk_tracker.rs`, `live/mod.rs`,
  `live/peer/mod.rs` in `patches/librqbit`). Measured with 12 people of 30 to 2000 KB/s: first data in 2 to 4 s (was 2 to
  58), a jump in 0.4 to 3 s (was 22). The screen says how many people and how fast (`torrent::waiting_for`).
- **"Finding the best stream…" forever.** If nobody answers for a source, the next one is asked too after 7 s and the first
  that answers plays (`discover::play_best`, `/api/discover/ready`). A source he picks himself: after 20 to 30 s with
  almost nothing coming in, "Pick another source".
- mpv's `network-timeout` must stay under 2147 (ffmpeg counts in microseconds in an int).
- **YouTube: "Sign in to confirm you're not a bot"** on his network, for VISIONOS. IOS and ANDROID answer, but their
  separate picture and sound links give 403 (they need a proof token). So: one visitor id is kept and sent like a browser
  does (`yt::visitor`); a link only counts as working when real data comes from its start and its middle (`yt::opens`); a
  refused kind of client rests for 10 minutes; ANDROID's one small file with picture and sound (itag 18, 360p) is the
  fallback for videos, songs and downloads; the relay reports a refusal instead of sending an empty file; both players
  look a video up again once by themselves; the error has a "YouTube app" button. Not done on purpose: making proof tokens
  or changing the visitor id to look like someone new.
- Known since then (yt-dlp, Dec 2026): ANDROID_VR is dead, default clients are `tv_samsung` (needs JavaScript) and
  `visionos`; signed in: `tv_downgraded`, `web` (cookies and JavaScript).
- mpv 0.37's scaling tables contain leftovers from memory; when those are "not a number" the whole picture is black.
  `profile=fast` doesn't use them, so it's on everywhere now, the preview included.
- ⋮ → Video info in the player: ask for a screenshot of that when a video misbehaves.

### 24 Dec, after he confirmed that movies, YouTube and songs play

- **The picture froze after a jump, the sound went on** (movies and YouTube, until he left and came back). First fix (a fresh
  start for the video decoder with every jump) was wrong and didn't help; the real cause is in the next section.
- **Bottom bar, his order: Music, YouTube, Watch, Read, Settings** (`TAB_*` in `app/src/lib.rs`). The app opens on Music.
  Settings is a tab (`SettingsState.open` is only for a page over another screen); Downloads is a page behind the button at the
  top right of every tab (`DownloadsButton`), with the number that's still going.

### 24 Dec, 04:30: his next report, and what was behind it

- **The freeze after a jump: the sound output.** mpv times the pictures by the sound's clock. On Samsung phones AAudio
  reports wrong times after a jump or a pause, so mpv held the next picture back for a moment that never came. (Known:
  mpv-android issue 1283; Findroid, with the same libmpv, avoids AAudio on Samsung.) Both players use **AudioTrack** now
  (`player::SOUND`), as mpv-android does; never put `aaudio` first again. A jump is a plain `seek` again. The guard
  `player::keep_moving` goes by real time, not by the player's clocks (it trusted the broken clock before): no new picture
  for 1.5 s while playing → sound output and decoder start again, then another sound output, then the file again. Video
  info shows both clocks. The phone test fails if the sound goes through AAudio; it can't show the Samsung bug itself.
- **Movies downloaded completely while he watched.** Now only what's watched is fetched: `watch_only` files in the patched
  librqbit (`Wanted` in `live/mod.rs`): pieces in a window of 32 MB from each reading position, nothing else, nothing while
  paused or after leaving (a torrent nobody watches goes to sleep after 30 s, `torrent::sync_loop`, "idle"). What was
  played stays on the phone; the download button (or Downloads → the arrow) gets the rest (`torrent::get_rest`). Per file,
  so one episode of a season can be watched and another downloaded. Kept in the DB (`torrents.watch_only`). While
  watching, at most 100 KB/s goes back to others. The player loads 1 minute ahead (`cache-secs`, Settings → Playback:
  30 s to 10 min). Direct links of movies and shows aren't saved while watching either (`api::watched_only`); nothing of
  those stays. Idle people stay connected (`read_buf.rs`: silence is fine when nothing was asked).
  Measured with a 3 GB movie: 143 MB after 40 s of playing (it was "everything as fast as possible"), +0 MB while paused.
- **YouTube refused him on 5G as every kind of client.** Now: sign in on Google's own page (`SignIn.java`, the only web page
  in the app; Ruy asked for the login), the question appears on the Music and YouTube tabs (`account.rs`, `account.slint`)
  and as a button on the error. The cookies go to `src/ytaccount.rs` (own file, 0600, never in a backup, never to the UI,
  only to YouTube, and to yt-dlp for downloads). One account counts for both; each can have its own. Videos are then asked for
  as a TV with the account; those links have puzzles that YouTube's player script solves: `src/ytjs.rs` runs it in QuickJS
  with yt-dlp's solver (once per script version ~5 s, then ~0.5 s per video). Signed out there's a TV client too now.
  The error lists what each kind of client was told, for screenshots.
  Try here: `LUMEN_SIGNIN=file` (its text = cookies), `LUMEN_NODE=node`, the pretend YouTube.
  Confirmed on GitHub's machines with the real YouTube (24 Dec): the script of that day is solved, and a video asked for as a
  TV (signed out) opens up to 2160p. On the emulator QuickJS needs 6 s for a new script; Google's page opens in the app.
  Not confirmed: signing in with a real account (can't be done from here), and playing with it.

### 24 Dec, noon: "everything works", now make it beautiful

He found the theme boring and colourless and the Music tab "a boring library". Done (rules and reasons in `android/DESIGN.md`):

- A colour for each tab from OKLCH, colours from covers, a heading font (Gabarito), a light at the top of every page.
- Music from scratch: `app/ui/music.slint`, `app/src/tunes.rs`, `src/collection.rs`. New: Liked songs (a playlist known by its
  number, kv `liked_songs`, so it's in backups; the heart does **not** like on the YouTube account), mixes, moods, albums by
  artists he likes, artists with their pages, playlists and albums of the signed-in account (`yt::music_account`), order and
  search in Songs, going back page by page (`Spot`), swiping the small player, playlists longer than 100 songs.
- Watch: the big card and the catalogs (`discover::popular`). Settings: icons in groups, captions with the real values.
- Covers never had round corners in some places: see the note on `clip` in `DESIGN.md`.
- Pictures from Google come in the size they're shown (`images::sharp`); lists gave 120 dots, on QHD that was a blur.
- Not confirmed: the account's playlists, albums and shelves with a real account (only against a pretend YouTube Music).

- Publishing failed once: GitHub's token may not make a release for a commit whose workflow files differ from the newest ones
  (a change to `build.yml` was pushed while the build ran). The old release was already deleted, so there was no download for
  an hour. Now the old APK stays until the new one is up, and `publish.yml` (Actions → Publish an APK → run number) publishes
  a finished build. Don't push workflow changes while a build runs.
- Seen on the test phone (Android 14): all tabs on its small screen, Music Home with the room of an S24+. The other tabs at
  1440 x 3120 only in the preview on the computer (the test pressed Back once too often; fixed for the next build).

Try here: `tests/ytmock.py` + `tests/covers.py` (pretend YouTube Music with made-up covers), `tests/catmock.py` (pretend add-on with catalogs).

### 24 Dec, afternoon: sources like in Mihon, any link, and videos apart from music

- **Sources made for Mihon** (his words: "Make it so i can add sources that are like apk like in mihon"). Mihon's interface 1.6;
  older ones (1.4) are refused with the reason. Stores: `index.pb` (the new form), `index.min.json` with `repo.json`,
  `tachiyomi://` and `mihon://` links. Installed files are read-only in `lumen/exts`; an update must have the same signature or it
  isn't taken, and a failing one puts the old one back. A backup holds the list, `ext::bring_back` gets the files again.
  Checked on a test phone with the made-up source, and with the real Suwayomi and Kavita sources (they load, with filters and
  settings; no server was connected). Quick test without the app: push to the branch `sources-test` (~8 min).
- **Kotlin needs Google's and Maven's servers, which the workspace can't reach**: it only compiles on GitHub.
- **Add a source**: one box for any link (`src/connect.rs`, test `every_kind`). Refused with the reason: Aniyomi, CloudStream and
  LNReader lists, magnet searches, add-ons that need setting up first, things that need a password.
- **Books from catalogs** (OPDS) have screens now: Read → Books → Browse. **PDFs open in the reader** (`Pdf.java`: Android draws
  the pages; the engine treats a PDF as a stack of pages, `reader::PDF`). Kindle files (MOBI, AZW) can't be opened.
- **Open with Lumen** for EPUB, PDF, CBZ and CBR in any app of the phone.
- **Listening to a video, podcast or audiobook** has its own screen in the colour of its tab, with "Back to the video"
  (`app/ui/listen.slint`). A video he listens to stays a video: not in Music's "Listen again", and the music he had on waits
  (`music::WAITING`). Those listed wrongly before are taken out once (`yt::videos_out_of_music`).

### 24 Dec, evening: sources in closed boxes, and the first group of picks

- **Closed boxes** (his words are under Hard limits). `BoxService` is `isolatedProcess`: no internet, no files, no other apps.
  `Gate.kt` opens it, hands it connected sockets for servers on the internet (never the phone itself or the home network, unless
  he typed that address in the source's own settings), and keeps its settings and cookies apart from every other source.
  `Nosy.kt` in the test source tries 18 ways out; all fail on the test phone. Settings → Manga → Manga sources → a source lists the sites it
  went to. A box has no screen, so sources that need a web browser of their own say so and don't work.
  What a source still learns: what he searches, opens and fills in there; the site sees his internet address.
- A movie from a direct link is queued only after it's known to be a movie (`addons::take`), or it wouldn't wait for the night.
- Search in Watch shows what he has first ("In your library"), without waiting for the add-ons.
- The published APK is for arm64 only; the test phone uses the universal one from the same build.
- The preview skips the first-start question with `LUMEN_NO_WELCOME=1`; `LUMEN_OFFLINE=file` and `LUMEN_SHAKE=file` pretend.

### 24 Dec, late: the second group

- **Subtitles on YouTube** (`yt::captions`, `yt::caption`): from the player's answer, English by YouTube's translation when there is
  none. The language he chooses stays on (`yt_subs`). Not checked against the real YouTube yet.
- **Skip intro, recap, ending** (`src/skip.rs`): chapters in the file first, then AniSkip (anime; MyAnimeList number from Kitsu),
  SkipDB and TheIntroDB. The services' answers are written from their documentation, not tried for real. Settings → Playback:
  With a button, By itself, Never.
- **Chapters** as gaps in the bar, with a list. **Night sound** (`dynaudnorm`) and **"Subtitles too early or too late?"** under More.
- **Comments** with answers (Hide answers closes them), **Later** (kv `yt_later`), **Play next / Put it in line** (hold a video),
  search **filters**: `src/ytmore.rs`, `yt::search_params`. **Calmer titles** (DeArrow) and **dislikes** (Return YouTube Dislike), both
  named in Settings → YouTube. A feed picture waits at most 250 ms for its calmer one, then it's swapped later.
- **Picture while dragging** (`player::peek`): YouTube's own sheets, or ffmpeg for a file on the phone.
- Autoplay doesn't go back to what was just played (two finished videos could keep starting each other). When something ends
  earlier than its length said, that length is corrected, else it would go on at its end next time.
- **Scrolling** (his words, 23 Dec: "slugging… doesn't work well with my 120 hz display"; 25 Dec: "There is stil scrolling lag! you really
  havent fixed anything"). He was right: the first round (120 Hz asked for, cheaper background, shared icons) made drawing lighter, and
  drawing wasn't it. **It was the touch.** Slint holds a press back for 100 ms from whatever is inside a part that scrolls or can be
  pulled; pull to refresh around every tab made that all lists, a shelf in a page always had it. Measured with a thumb in a test
  (`patches/touch-test`), before → after: a flick under 0.1 s: nothing → scrolls from the first 8 ms; a longer one: 108 ms nothing, then a
  jump of 57 to 154 dp → no jump; sideways on a shelf with the arc of a thumb: nothing → scrolls; a tap on a gliding list: opened what
  passed by → stops it; a finger that rested half a second: stuck → scrolls. The preview never showed it: a mouse isn't a finger to Slint
  (a `ListView` doesn't even move for one), so **test scrolling with real touches** (below).
  - `patches/slint.py` makes changed copies of three Slint crates for the Android build (`touch`, `beat`, icons and list edges), each change
    with its reason. `android/beat.rs`: one picture per beat of the screen (Choreographer), with the beat's time for everything that moves;
    before, every touch message, timer and answer gave its own picture. It also puts the drawing thread first in line (Android does that only
    for an app's own two threads) and tells Android how much work a picture is (Performance Hint), for a fast core. `android/fingers.rs`:
    where the finger is at that moment (a finger that moves evenly gave steps of 5 to 10 dp, now 10.0 each); `Sys.quickTouch` asks for every
    measurement. Background threads: `smooth::calm`.
  - A list's edge between two pixels gave everything that crosses it a shader of its own, compiled while scrolling: on whole pixels now. The
    other kinds are drawn once at the start, behind the bottom bar (`warm.slint`). He uninstalls for every update, so his phone learns them
    each time.
  - Pictures go to the screen without a copy (`images::Pixels`): a webtoon page was copied (up to 60 MB) on the drawing thread.
  - To check `patches/android/*` without the NDK: copies of android-activity/ndk/the backend with `target_os = "android"` replaced by
    `"linux"`, `cargo check`. To look for slow pictures: the preview with `LUMEN_FRAMES=1`, `--features slint/renderer-skia-opengl`,
    `SLINT_BACKEND=winit-skia-opengl`, the copies of `patches/slint.py` as `[patch]`, and `is_from_touch` in i-slint-core made to always say
    true (then the mouse is a finger). `GALLIUM_NOOP=1` leaves out the drawing itself, so only our own work is measured.
  - Not measured on his phone. After a scroll the log (and a shake report) says: Drawing: … pictures, … % late.
- **Internal name** (`applicationId`): `io.github.fugaruy.lumenapp` since 25 Dec 2026; the code stays in `io.github.fugaruy.lumen`, so an
  activity is `io.github.fugaruy.lumenapp/io.github.fugaruy.lumen.LumenActivity`. Why: his S24+ showed the logo of the first versions (orange
  play button) for a file that only holds the new one, first in My Files, then in Android's own "Install this app?" window, with nothing
  installed. A new file name and version number (96, 98) didn't help, so the phone goes by this name. What on the phone remembers it isn't
  known. Backups don't hold paths of the app, so one from the old name restores in the new one.
- **Icon**: `design/crew.py` (flat, his final choice: "perfect thats the logo") on the iris of `design/mk.py`. `design/phone.py` makes everything from it: `ic_lumen` (background, foreground, one-colour for "Apply palette to app icons"), `ic_notif`, and `Icons.lumen` inside the app (start screen, About). A new drawing needs a new resource name, else launchers keep the old one.
- Don't have the preview open while building: together they run out of memory.

### 24 Dec, night: the reading group (third), and a black video that the phone test caught

- **`app/src/book.rs`**: which word is under a finger. Slint can't tell, so two hidden texts (`AppWindow.measure`, `measure-wide`)
  measure pieces of the paragraph, and a search over those finds the line and the word. The colours behind words come from the same.
- **`src/reading.rs`**: marks (kv `marks:{item}`), finding (folds accents and quotes), meanings (Wiktionary, book's language first,
  "running" also gives "run"). **`src/kindle.rs`**: MOBI and KF8 into an EPUB copy (like RAR comics); locked books say so. Tested with
  libmobi's sample files (`LUMEN_KINDLE=folder cargo test kindle -- --nocapture`), not with a newer AZW3-only book.
- `reader::blocks` moved from the app to the engine (finding needs the same paragraphs) and knows where marks (#id) are.
- Two pages, cut borders, auto-scroll and auto-turn: `reader.slint` (`Rolling`), `reader.rs` (`pair`, `without_borders`).
- **Run 51666949652 failed rightly**: the shared icons of `patches/slint.py` outlived the window they were made in; Skia then threw
  them out of the next window's memory, and the video's pictures with them (black after going to another app and back). Fixed: they
  go together with Slint's own (`clear_graphics_caches`).
- The interface is so big now that building the preview needs more than 8 GB: add swap first
  (`fallocate -l 6G /swapf && chmod 600 /swapf && mkswap /swapf && swapon /swapf`).

**Published 24 Dec 23:28** (`13915c2`, groups 2 and 3, every phone check passed). The build's live check asked the real services:
comments, answers, search filters, subtitles, storyboards, DeArrow, dislikes, AniSkip, Kitsu, SkipDB and Wiktionary all answer as
expected. TheIntroDB refuses GitHub's machines (403), and YouTube asked for a pause on a translated subtitle there.

### 24 Dec, late night: the fourth group

- **The phone's libmpv has no filters at all** (`--disable-filters`): anything with `af`/`vf` works on a computer and does nothing on
  the phone. Night sound and reverb are done by Android itself: `Sound.java` (DynamicsProcessing, EnvironmentalReverb) on a sound
  number that mpv is told to use (`audiotrack-session-id`, `player::own_sound`). Slowed/sped up is mpv's speed with
  `audio-pitch-correction=no`. Not heard on a real phone yet.
- **Pick for me**: `src/pick.rs` chooses the cards *and* the one it stops at (yours / like it / chance equally likely), `app/ui/pick.slint`
  only shows the strip. **Same story**: `src/story.rs` (AniList, AnimeThemes, Wikidata, YouTube Music; kept 14 days).
- **Editing songs**: `src/songs.rs`; the names before are kept (`song-was:{id}`), files are never changed, exports get the new names.

### 25 Dec, night: the fifth group (clips, fit in MB, the private space)

- **Clips** (`src/clips.rs`, `app/src/clip.rs`, `app/ui/clip.slint`): `POST /api/clip {id, from, to, kind: mp4|gif|mp3, mb, title}` → an export job (`preset` = `clip:{…}`), saved in Downloads/Lumen/Clips. `from = to = 0` is the whole video ("Fit in so many MB" in the export sheet). With a size: `plan` works out bitrate and lines, two passes, and once or twice more with less when it's still too big. The input is the file, the torrent address, or YouTube's own streams through `yt::proxied` (no yt-dlp). Conversions run at a low priority (`tools::calmly`). In the player the piece plays over and over (`ab-loop-a/b`) and the picture makes room for the panel (`video-margin-ratio-*`, works without filters). Export jobs' `out` now ends with the file's name, so Downloads can share it (`Sys.shareSaved`).
- **The private space** (`src/space.rs`, `app/src/space.rs`, `app/ui/space.slint`): a second data folder `files/lumen-private` next to `files/lumen`, with its own database, media folder, everything. Only one engine runs at a time: the right code writes `files/lumen/open-private` and restarts Lumen; `space::pick` uses that mark up, so **every other start is the normal library**. `lock.json`: a random key, sealed with the code (PBKDF2 600,000 rounds, AES-256-GCM); the key itself is there too, for backups without asking the code. So the code guards the app's door and the backup, not the phone's storage (Android does that). Never say it's encrypted on the phone.
  - New space = `VACUUM INTO` of the library, emptied except settings and (if wanted) sources; from `app-settings.json` only the keys in `HOW` go along (the first version took the search history with it).
  - Backups: `create` puts it in as `private.json` + `private.bin` (sealed). After restoring it waits as `private.bin` in the space's folder until the code is given once (`unpack`).
  - Moving titles: `carry` copies rows and files to the other side in one transaction, `forget` takes away what else mentions them, then the normal removal. **What removal would delete must have been copied**: a download saved outside the media folder counts too (that lost a test file once; it's in the test).
  - In it: no notifications, "Lumen" instead of titles on the lock screen, no picture in recent apps (`hideRecents`), no automatic backup, no question to sign in, covered the moment Lumen leaves the screen and the code again after 60 s (`left`/`returned`, from Stop/Start in android.rs).
- Same story: AniList's staff has to be asked by relevance and picked by role (it called an assistant the author); songs come from graphql.animethemes.moe (its older address and Jikan are gone).
- The white haze at the top of title pages: a picture coloured with something fully see-through is drawn in its own colours. `Glow` hides itself at strength 0.

### 25 Dec, night: English subtitles written by the phone (first of the sixth group)

- `src/ears.rs`, `native/ears.c` (a C layer over sherpa-onnx's C API, header in `native/`, opened with dlopen), `app/src/ears.rs`. `POST /api/ears {id, at, track, url}` → an export job (`preset` = `ears:{…}`), `GET /api/ears/{id}` = the text so far. Silero finds where someone speaks, Whisper small (int8, 375 MB from Hugging Face, sizes and SHA-256 in `FILES`) writes it in English (`task = translate`). Whisper base was tried and repeats itself on Japanese; small is about the least that works. No timestamps from Whisper: each piece of speech is a line.
- From where you are to the end, then the part before; `heard-ID.json` keeps lines and parts so it can go on later, `heard-ID.srt` is what mpv reads (`sub-reload` every time it changes). The language is found by vote over the first 8 pieces. `clean` throws out what Whisper makes up. The files are shared by the normal library and the private space (`files/ears`).
- `libonnxruntime.so` and `libsherpa-onnx-c-api.so` come from sherpa-onnx's release (`android/fetch-tools.sh`, +10 MB).
- To try it here: `LUMEN_EARS` (folder with the four files), `LUMEN_EARS_LIB` (libsherpa-onnx-c-api.so for Linux), `LUMEN_EARS_WAV`; the build does that too (report only), and the phone test with the real model.

### 25 Dec, night: manga pages in English (second of the sixth group)

- `src/eyes.rs`, `app/src/translate.rs`, "English" in the reader. Four open models through ONNX Runtime (`ort`, opened with dlopen, the same `libonnxruntime.so` as for listening): bubbles (ascon-bubble), reading (Baberu OCR: one look, then character by character), Japanese → English (LFM2-350M-ENJP-MT). 612 MB in `files/eyes`, sizes and SHA-256 in `FILES`. Only Japanese for now; Baberu also reads Chinese, but the translator doesn't.
- A page is cut into squares as wide as itself, bubbles found twice count once, sound effects outside bubbles stay. On plain paper only the letters go (`letters`: blobs that don't touch the edge), so a bubble keeps its line. Font: Comic Neue. Results are kept in `pages-en`. The models close 3 minutes after the last page.
- The sandbox can't reach Hugging Face: try changes with the workflow **Manga** (Actions, by hand; about 3 minutes; the page comes back in the log as SHOT-BEGIN). `tests/manga_page.py` draws the page.

### The basics of a video player (Ruy asked to study them, 24 Dec; Lumen checked against them)

| Basic | How it should be | Lumen |
| --- | --- | --- |
| One clock | The sound leads; pictures are held or dropped to match it. So the sound output's clock must be right | mpv does this, over AudioTrack (AAudio's clock is wrong on Samsung) |
| A jump | Start at a key frame, decode up to the exact spot; fast taps add up and only the last jump counts | `jump_by`, one thread, the newest target wins |
| Decoder after a jump | Must be told to forget what it had; chips that can't do that get a new decoder | mpv; `go_to_fresh` when nothing comes |
| Noticing a stall | New pictures against real time, not the player's own clocks | `keep_moving`, `revive_picture`, `check_picture` |
| Buffer | Start with little, continue with more after it ran dry, stop at a limit that fits the phone's memory | `memory()`, `cache-pause-wait` |
| Size | What screen, chip and connection can carry; go down before it stalls | `yt::choose`, `keep_up` |
| The window goes | Let go of the decoder and the surface, wait, come back at the same spot | `window_gone` / `window_back` |
| Sound of others | Ask for the sound, wait for a call, pause when the headphones go | `Watching.java`, `keep_manners` (music: `Playback.java`) |
| Screen | On while it plays, not while it's paused | `keep_manners` |
| Errors | Try again once by itself, then say why with a way out | `show_error`, `play_best` |

Not done: telling Android the video's frame rate (`ANativeWindow_setFrameRate`; smoother pans at 24 fps on a 120 Hz screen,
but the controls share the surface, so only while they're hidden), a small preview picture while dragging, sound that
fades instead of stopping. Sources: developer.android.com (scrubbing mode, frame rate, MediaCodec), Amazon's
multimedia app requirements, Chromium's `CodecNeedsFlushWorkaround`.

### Video on slow connections and simple phones

- YouTube, Automatic: the biggest size up to the preferred quality that the screen can show and the measured connection
  can carry (`yt::choose`, speed from the relay). While playing, `player::keep_up` goes to a smaller size when the video
  stands still or the phone skips a quarter of the pictures. You can pick a size in the player; the list shows data use.
- mpv: `profile=fast`, memory for buffering by the phone's RAM, 2.5 s in store after running dry.
- Settings → Playback → Video decoding → Direct skips copying each picture. Not tried on a phone, so it's a choice.
- Sources in AV1 or HEVC rank lower when the phone's chip can't decode them (`Sys.codecs`).
- Try it here: `LUMEN_YT_API` points at a pretend YouTube, `LUMEN_SCREEN=1080` pretends a bigger screen.

### What good media apps do (read up on 23 Dec 2026; keep to it)

- The library on the device is the truth; screens read that, never the network directly. The app opens and works offline.
- Sources are separate add-ons or rule files, so one that breaks doesn't take the app along.
- Ads: don't ask for them, and don't load trackers. Lumen opens no web pages (except Google's sign-in and a site's own check), so there's nothing to filter afterwards.
- Start playing with a few seconds in store, get the next one ready early, prefer formats the phone's chip decodes.
- Long downloads: a notification with progress, only while needed. Android's "user-initiated data transfer" jobs are the
  successor of the current service (no 6-hour limit); worth doing if Ruy's phone moves to Android 15.
- Touch targets of at least 48 dp; the main action within reach of a thumb (Lumen's download button: 56 to 64 dp).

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
3. Comfort: [ ] one search for everything, [x] PDF reader (pages as pictures), [ ] equalizer and smoother song changes,
   [ ] release calendar, [ ] statistics
4. Bigger: [ ] cast to TV, [ ] widgets, [ ] read aloud for novels, [ ] phone and PC sync,
   [ ] new Windows app that matches the phone app

## Known problems and open work

- His report of slow scrolling (24 Dec, 19:58) is worked on in the second APK; wait for what he says about it.
- Not confirmed on his phone: night downloads, shaking, sharing a report, PDFs, music home, gestures and brightness, a real VPN.
- GitHub's machines get YouTube's robot check in the emulator, so real playback only shows on his phone.
- `LUMEN_VERSION_CODE` is probably always 1 (the checkout on GitHub has no history).
- Followed sites without a feed still use yt-dlp for checks, only while the app is open.
- Without YouTube sign-in, the YouTube home is built from history, subscriptions and public pages.
- Windows web UI: untouched by this Android work. Leave it unless asked.

## Next steps: what Ruy picked on 24 Dec (evening)

Numbers are from the ideas list in the chat. Each APK means reinstalling for him, so picks go out in a few APKs, in this order.
Every item is tested in the preview (and on the test phone where it can be) before it goes in.

1. **Start and sources (built 24 Dec, evening):** a "Welcome back" screen after a reinstall with Restore my backup (3); a sources tester: every source he
   added, does it work, how fast, and why not (4, his words: "sources tester and probing"); watched by itself from 80 %, he can
   change the number, and marking it himself (10); undo after deleting, pull down to refresh, a second tap on a tab goes to the
   top, past searches (12); no internet: every tab shows what's on the phone by itself (30); big downloads only at night on
   Wi-Fi, watched episodes deleted after a week, both optional (35); a report file with what went wrong, the version and the
   screen, without sign-ins (39). Also: an APK for his kind of phone only (half the size).
   Published 24 Dec 19:48 (`fa9fc4c`); every check on the test phone passed, also a download at night with Lumen closed.
2. **YouTube and the video player** (all built, pushed 24 Dec 22:05): subtitles while streaming, with YouTube's English translation (1); skip intro and ending
   (2; AniSkip, TheIntroDB, chapters in the file); comments, Watch later, play next, search by length and date (8); chapters on
   the bar (9); a picture while dragging (13); night sound (14); subtitles that run early or late put right (15); calmer titles
   and pictures (DeArrow) and dislikes as an estimate (16). (38, notes with a time in a video: "skip 38 i dont need that".)
3. **Reading** (built 24 Dec, night; goes in the same APK as 2): contents, bookmarks and search in books (11); auto-scroll (25); hold a word for its meaning, mark sentences,
   notes (26); two pages side by side, white borders cut off (27); Kindle files (28).
4. **Surprise and more** (built 24 Dec, 23:15): a wheel that picks something to watch, read or play so he doesn't have to choose: some of what he likes,
   some he might like, some totally random, also "I have 40 minutes" (19); an anime's page with its manga, novel and opening song,
   a film's with its book and soundtrack (6); slowed + reverb or sped up (7); title, artist and cover of a saved song (23).
5. **Private and tools** (built 25 Dec, night): a separate place for private things with a lock, that keeps its own "continue watching / reading"
   (34); clip maker (36); "make it fit" in so many MB (37).
6. **The two big ones** (built 25 Dec, night): English subtitles written by the phone for videos that have none (40), manga pages translated (43).

All six groups are published (25 Dec 03:07, run 51700058176, every check on the test phone passed). Not checked on a real phone: how fast
listening and translating are on his S24+, the fingerprint, night sound and reverb by ear. Next: light novel plugins.

Promised before: light novel plugins (LNReader), then Aniyomi, then CloudStream; Standard Ebooks and the Internet Archive next to
Project Gutenberg. Still on the older plan: get me ready for offline, one search for everything, equalizer and smooth song changes,
release calendar, statistics, cast, widgets, read aloud, PC app and sync.
TikTok was asked about and scrapped the same evening (24 Dec: "scrap that idea").
He said some of his own sources "dont work" but hasn't sent which: ask for the link and what Lumen says.

## Clean-up of 25 Dec 2026 (six rounds: "fix bugs and clear clutter")
- **Errors** go through `src/words.rs` (`clear`: no web addresses or reqwest words; `once`: not the same thing twice). `Embedded::call` gives the words without the number in front: don't strip a first word.
- **Settings**: no typed numbers; `AMOUNTS`/`amount()` in `settings.rs` make the lists. Subtitle languages by name (`sub_lang_1/2` → `sub_langs`). Trackers each have a page (`track-<id>`). `Dialog` scrolls when it's longer than the screen.
- **Empty pages** have a button (`EmptyState.action`). `HoldArea` counts six ticks of 70 ms, so a hiccup never opens a menu while scrolling.
- **Player**: a new title gets `aid`/`sid` auto with `alang`/`slang` from what you chose (`CHOSEN`) or the settings; the same video again (`from`) keeps everything. `Track.kind == "step"`: a row with − and +.
- **Music**: `Player.radio` keeps a mix going (`add_radio` near its end); `passes_over()` stops after five songs that won't play. Cover files have the turn in their name: Android only looks at a name it hasn't seen.
- **Downloads**: `Jobs.going` holds a job until its last run has really stopped.
- **Add-ons**: `addons::normalize` takes the set-up page, Stremio's own page and a key behind "?"; `addons::at` builds every address. Direct links keep what they need in `kv:direct:<item>` (headers, subtitles; not in backups) and never go through yt-dlp.
- **Books**: `books::sniff` says what a file is; its extension follows that.
- `re!("…")`: a pattern made once.
- **Numbers**: `versionCode` = 1000 + the run's number, the file is `Lumen-<run>.apk` (and `Lumen.apk`, for old links). Until 25 Dec every APK had versionCode 1 (a shallow clone counts one commit), and Ruy's file manager showed the old icon for the new file. Always give him the numbered link.

## 25 Dec, evening: watching a movie (his report: status bar over it, Fit/Fill/Stretch, subtitles, the slider's picture)
- **Status bar:** a tap called `immersive(false)`, and when the buttons faded by themselves nothing hid it again. The phone test's own screenshots showed it too; nobody looked. Now `player::layout` (every 250 ms) calls `hide_bars(!page)`: hidden for as long as a video fills the screen, with or without buttons. Android gives the bar back when the window loses focus: `Sys.hidden` + `onWindowFocusChanged` hide it again. Nothing else may call `jvm::immersive` for videos.
- **Fit/Fill/Stretch (`app/src/fit.rs`):** his movie had its black bars *in* the video (2560 x 1072 in a 16:9 frame). mpv only knows the frame, so Fit fitted the bars and panscan/keepaspect kept them. Now the bars are looked for in the drawn picture (`look`: 14 columns and 9 rows with `glReadPixels`, every 0.3 s, then every 2.5 s once nothing new is seen; three pictures have to agree, five in Fill/Stretch; only shapes from 0.5 to 2.8 count, so a strip of light at night doesn't) and `scale` works out `video-scale-x/y`. A movie that goes full-frame for some scenes: out at once, and after the second time it stays uncropped. Settings → Playback → Black bars in a movie (`black_bars` in app-settings.json).
- **Subtitles:** sideways (and upright in Fill/Stretch) they go by the screen (`sub-use-margins`), upright in Fit, on a watch page and beside the clip panel by the picture. Their size, outline and margin are worked out in `fit::apply` for a fixed size on the screen, because mpv/libass draw text in 720ths of "the frame made to fit the window" and that differs per shape and mode (don't turn `sub-scale-with-window` on again). `fit::lift` raises picture subtitles (PGS, DVD) when the frame's bottom is off the screen, and text out of the bar when it goes by the frame. While sliding they're off (the little picture is there).
- **The slider's picture stayed:** Slint sends one more `move` to a TouchArea right after `up` (`handle_mouse_grab` in i-slint-core). `SeekBar` took every `move` for sliding, also without a finger: `seek-preview` was set again, so the picture stayed, the time stood still and the buttons never faded. Only `move` while `pressed` counts, `cancel` lets go, and `seek-preview` ends when the buttons go.
- **Preview:** `LUMEN_TAP` with `{"to":"play","id":…}`; a sideways phone is a 3120 x 1440 window at `SLINT_SCALE_FACTOR=3.75`.
- **Phone test:** "over a movie nothing stays" (status bar after the buttons fade, and after sliding), and a wide movie with bars, looked at sideways in Fit, Fill and Stretch (25b to 25e).

## 25 Dec, late evening: downloads took 15 to 20 seconds to start (`src/fetch.rs`)
- **Why:** every download started yt-dlp: Python translating the whole program out of its zip again (seconds on a phone), then asking YouTube everything a second time and solving its puzzle in QuickJS. The player already had the same links in about a second.
- **Now:** `jobs::run_download` asks `fetch::run` first: YouTube videos and songs, Spotify entries (found on YouTube Music), and links that are simply a file (add-ons, podcasts). `Ok(None)` or an error = yt-dlp's turn, as before: other sites, live videos, only the 360p file on offer, presets with other arguments than Lumen's own, servers that can't give pieces.
- Pieces of 4 MB, four at a time (one while something from YouTube plays: `yt::device::watching`), straight to their place in the file. `data/getting/<item>/*.json` notes how much of each piece is there (also written when the future is dropped: pause), so it goes on after a pause, a restart or a new network (`yt::renew` for a link that stopped working). A plain file comes in as `.lumen-<item>.part` in its own folder. `fetch::clean` on cancel, `fetch::tidy` at the start.
- ffmpeg puts it together without encoding: H.264 + AAC in an MP4, chapters (from `watch_next`), tags, sponsors cut out with the concat demuxer like yt-dlp does (subtitles and chapters move along), subtitles as .vtt next to it. Songs: MP3 320, M4A (YouTube's AAC as it is), Opus (as it is), FLAC, with the cover.
- The queue wakes up at once (`Jobs::wake`) instead of looking every 0.6 s.
- yt-dlp and gallery-dl are unpacked once per version (`tools::unpack`, `yt-dlp.d` next to the .pyz): Python then keeps its translation and starts in less than half the time.
- **Tests:** `python3 tests/fetch_e2e.py target/debug/lumen` (a pretend YouTube: quality, chapters, cut, tags, covers, a new network halfway, pause + restart, cancel, plain files, nothing left behind). The phone test runs the same pretend YouTube (`--serve`, `debug.lumen.ytapi`) and fails when a download takes more than 5 s to begin.

## 26 Dec, night: the sources list "gone again", and a new player

**The sources list** (Ruy, 00:21: "the bunch of torrent selection is gone again! How do previous bugs keep coming back!"). There were two pages for one
movie: `discover::open_title` (from search and Discover: sources, filters) and `detail::open` (from the library, Downloads, notifications: only what you
had started). Now `detail::open` looks whether everything in that source belongs to one title (`title_of`/`one_title`, by `meta_type`/`meta_id`) and opens
the title's page (`discover::open_from_library`). What was only on the other page came along: trash (`detail::in_library`: every source of that title), move
to the private space, progress. A movie that no add-on describes still gets its sources. A show that no add-on describes, your own files, and everything
without internet use `detail::open_library`; `net::changed` opens the full page once the internet is back.
**Guards**: `detail::tests::what_the_library_has_leads_to_its_title`, and the phone test opens a movie from the library with a pretend add-on
(`tests/catmock.py`) and **stops the build** when `page: N sources to choose from for zzm0` isn't in the log.
Found on the way: `addons::split_video_id` took "zz12:1:2" for number 1 of the site "zz12"; "download the next episode" asked add-ons for "kitsu" instead of "kitsu:1376".

**The player** (23:52: "its ugly and just so 2010 and its missing some key features"). `app/ui/player.slint` is new, the panels are in `app/ui/playpanel.slint`
(beside the picture sideways, from the bottom upright: tiles, chips, steps, switches, episodes) and `app/src/playmenu.rs` (`player::menu`: what's in them
and what they do). Places, upright: middle of the bar H−128 dp, groups at the bottom H−41 dp (lock x 38, fit 84, turn W−38), ±10 s 77 dp left and right of the
middle; sideways: groups H−37 dp, lock x 48, fit 94. The phone test taps there.
- New: previous/next (also from the add-on's list of episodes: `menu::around`, `go`), sleep timer (`nap`), repeat, screenshot (`video::SHOOT`, `player::keep_shot`),
  picture, louder (mpv `volume` up to 300), subtitle look, "Ends at", clock and battery, small window by itself (`Sys.smallWindow`, `small_window` in the local settings,
  not in the private space), headphone buttons (`Watching.now`), replay at the end.
- mpv `keep-open-pause=no`: its own pause at the end was sometimes still there in the next episode, which then stood still at 0:00. The end is handled once
  (`NOW.loaded = false` right after asking for the next one), or every tick starts the search for the next one again.
- **The button for speakers and TVs on the music card is Android's**, drawn on every media card with a MediaSession; an app can't take only that button away.
  Settings → Playback → "Speaker and TV button on the music card" (`output_button`, off = `Playback.plain`: an ordinary notification with the same buttons).

## 26 Dec, later that night: casting (`src/cast/`, `app/src/cast.rs`, `app/ui/cast.slint`)

Ruy: "i want to be able to enable or disable casting so i dont have to see that button on the media i watch or listen to". Settings → Playback → "Cast to a TV
or speaker" (`casting` in the local settings), **off by default**: no button anywhere. Never tried on a real TV: only his can confirm that.
- `find.rs`: Chromecasts by mDNS (asked from a port of its own, so the answers come straight back and no multicast lock is needed), other TVs by SSDP.
- `chrome.rs`: CASTV2 by hand (TLS on 8009, seven protobuf fields), Google's own "Default Media Receiver". `dlna.rs`: AVTransport, RenderingControl, ConnectionManager.
- `serve.rs`: a door on the Wi-Fi with a random address for each thing, open **only to that TV's address** and only while it plays. Links and headers of sources never leave the phone: it fetches and passes on.
- `make.rs`: `ways` = AsIs → Wrap (new container, stereo AAC or AC-3) → Remake (H.264). When a TV refuses one, the next is tried and remembered for that TV.
  What's made on the way can't be jumped in: a jump starts it again from there (at a keyframe, with the subtitles moved along).
- `mod.rs`: the session; saves how far you are, goes on with the next episode (`alone(true)`: the app decides, for a queue of songs or a sleep timer).
- The app: `player::remote` makes the player the remote control (mpv stops), `open_as` sends whatever is opened to the TV while one is on, `music.rs` does the same for songs.
  `Playback.tv`: the phone's volume keys go to the TV, a call doesn't pause it, and Wi-Fi and processor stay awake.
- Subtitles inside a movie only go along once it's downloaded (else all of it would have to be read first).
- **Tests**: `python3 tests/cast_e2e.py target/debug/lumen` (pretend Chromecast, speaker and TV in `tests/cast_mock.py`; also in every build). By hand: `LUMEN_CAST_HERE=1
  LUMEN_CAST_MDNS=9853 LUMEN_CAST_SSDP=9819` for the preview, with `python3 tests/cast_mock.py` running.
- Settings on this phone (`settings::local()`) can only be read once the engine runs: apply them next to `apply_look` in lib.rs, not in a `wire`.

### 26 Dec, 02:27: "Pick for me" over the movie
The player is see-through (the picture is drawn underneath it), so every page has to be hidden while it's open. Each did that by itself, and `PickScreen` didn't. Now all
pages are in **one box** in `app.slint` with `visible: !PlayerState.open`; a new page goes in there. Guards: the test `no_page_lies_over_a_video` (app/src/lib.rs) and the
phone test (a video over Pick for me, big and in the small window). For tests: `{"to":"pick"}`, `{"to":"play","id":…,"over":true}` (leaves what's open open), `{"to":"panel","page":"cast"}`.
Chapter names that are only a time: `player::chapter_name`.

## 26 Dec, day: 20 rounds of testing the whole app ("test about every nook and cranny")

He asked for 20 rounds, and then 5 sets of 20 more (120 in all). After every round he gets: which round, how long it took, at
what time it finished, what was wrong and is fixed. After every set a new version is built. What to keep to from now on:

- **Back**: `BACK` in `app/src/lib.rs` is the one list of what Back closes, top page first. A test checks it against the order in
  which `app.slint` draws. Every question (a `Dialog`) is opened with `Boxes.open = "name"`, never with a property of its own: then
  Back closes it (test `back_closes_every_question`).
- **Settings of the app** (`app-settings.json`) are only written with `settings::keep` / `keep_with`: one lock, a new file and then
  a rename. Nothing else writes that file.
- **No internet**: say it with `Net.failed(note)`, which gives the page a "Try again" and tries by itself (`app/src/net.rs`).
  Downloads wait and try again after 5, 20 and 60 seconds; songs and chapters go on after a restart.
- **Text over more lines** in a book or a list: `Lines`. Long chapters are cut in parts, long strips in pieces of a texture's size.
- **One search bar** (`SearchBar` in `components.slint`), own things first, `can-hold` on rows so that a slow tap counts.
- **Own files**: `kept_here` (`src/export.rs`) says whether a file is Lumen's. Own files are never deleted and counted apart.
- **Private space**: moving a title goes through `src/space.rs` `carry`, which also takes away its traces (next up, story, pictures).
- **On its side** the players (`FullPlayer`, `ListenScreen`) have a wide layout; look at both when you change them.
- **Memory**: on Stop and LowMemory the decoded pictures are let go (`images::let_go`, `android.rs` `lighter`).

## 26 Dec, evening: rounds 21 to 40 (version after 107)

What to keep to from now on:

- **Long lists** have no hidden end (`ItemQuery.limit: None` is everything). On the screen only blocks of 12 or 16 rows near what
  you see are made (`for block in ceil(n / 12)` in `music.slint`, `detail.slint`), and a page with more than 300 things is read in
  `spawn_blocking` (`detail::open_library`). Never load a picture for every row: `rows.rs`, or a `seen` callback.
- **What lies under a page isn't drawn**: `covered` / `over` in `app.slint`. A new page goes in there (a test checks).
- **Numbers of deleted things are never used again** (`db::NEXT_ITEM`, `NEXT_SOURCE`, kept in `kv:top:*`): a new row in `items` or
  `sources` always takes its number from there.
- **YouTube's home and the songs** show what was kept first, then what's new. Names go through `links::one_line` and `tidy_names`.
- **Tools** (yt-dlp, ffmpeg) are unpacked in the background after the window is there; `crate::mark()` writes down how long opening takes.
- **Books**: `Run` / `with_look` in `src/reader.rs` (slanted, bold, links), `book.rs` `follow` / `trail` for footnotes and the way back.
- **Subtitles**: mpv's own search is off (`sub-auto=no`); everything goes through `src/subs.rs`.
- **Torrents**: `patches/librqbit` picks up pieces a stopped video left behind (it stood still at 99 %).
- **Downloads** run in lanes (`jobs::Lanes`): one small one next to the limit, one conversion. `NO_ROOM` below 150 MB.
- **Battery**: timers that don't have to run off the screen ask `smooth::on_screen()`. `move_with_music` ticks 30 times a second only
  while music plays on the screen.
- **Signing in** to AniList and MyAnimeList comes back through `lumen://track/<service>`, only when you asked for it in the last 30 minutes.
- **Pictures** are decoded with `images::decode`: big ones one at a time, none above 120 megapixels.
- **On its side** (`root.sideways` in `app.slint`): the tabs are a rail at the left, YouTube shows rows.
- **Test tools**: `tests/slow_server.py` (one file, slowly), `/tmp`-only helpers for another time of day (LD_PRELOAD) aren't kept.

## 26 Dec, night: rounds 41 to 60

- **Size** (`app/src/size.rs`): one factor for everything, on top of the phone's density. It follows Android's text size, or the choice
  in Settings → Colours, size (local key `size`). `patches/android/zoom.rs` + `patches/slint.py` put it in Slint's Android part. Pages
  have to work from 300 dp wide: `BASE=3.75 python3 r41.py 4.6875` (the test script) shows them all at the biggest size.
- **Playing isn't downloading**: `cache_on_play` is off by default, and was put off once for everybody (`kv:play_only_plays`).
- **Mihon backups** (`src/mihon.rs`): the format is Mihon's own (`data/backup/models` in its code). AniList's score is 0 to 100 there.
  The stores in it are only added after a yes, and so are the sources (`/api/ext/waiting`, `manga::offer_sources`).
- **Casting**: `Now.picture` says whether there's a screen; a video opened while a speaker plays, plays here (`cast::makes_way`).
- **Asked again** (`src/again.rs`): `.again()` on a request that broke off. Not where there's a loop of its own (msrc.rs, pictures).
- **Taps** (`patches/slint.py`): a finger that moved more than 24 dp doesn't tap. The manga pager moves with the finger (`turn/there/rest`).
- **The small player** stands under every page: the `pages` container in app.slint gives `bar/foot/under`. A new page belongs in there, in
  `covered` and in `BACK` (three tests look at that).
- **Another order** (music.slint `Sorter`): it lies over the right edge of the list, so a quick pull moves the song and doesn't scroll.
  Use `Touch.tick()` there: `Touch.felt()` ends the touch on purpose (for sheets). `Player` keeps `queue` in step with `order` (`in_step`).
- **After the last song** (`goes_on`): songs like it, local key `music_goes_on`; not on mobile data after downloaded songs.
- **What's here** (`export::here`, `/api/storage/here`): everything on the phone by show. Files you brought in have `own: false`: no bin.
- **On its side** (`Room.low` in components.slint, 384 dp high): TopBar takes the page's `words` instead of its title; small player 54 dp.
- **Pictures of a list**: `images::several` (six at a time, stops when its page is gone). Don't write a loop that waits for each one.
- **Time**: `lumen::clock::Since`, not `Instant`, for anything longer than a moment: `Instant` stands still while the phone sleeps. The
  private space, links of films and videos, and lists that get old go by it.
- **Back after a while** (`again::left/returned`): after half an hour the tab looks again; the YouTube list after an hour (three when
  you're halfway down it).
- **Subtitles under the picture** (`fit.rs` `under/up`): margins of the screen plus `sub-pos`; the ones with a look of their own stay.
- **Books**: `epub_info` keeps the last four books; never open the zip per chapter. `own::add_books` tells what's wrong with a file.
- **Building here**: rustc for the app needs almost 6 GB, more than there is room for. `codegen-units=256`, no overflow checks and no
  debug info get it through. The generated Slint code is 44 MB: a component used in many places makes it bigger everywhere.

## 26 and 27 Dec: rounds 61 to 80 (version after 111)

What each round was about, what it changed, and what to know when you touch it again. Checks are in `tests/` and `tests/ui/`.

- **61** "Still" when Android's animations are off (`Reduced`), touch areas of at least 44 dp.
- **62 Lists in and out** (`src/lists.rs`, `app/src/lists.rs`): CSV, M3U, text, ZIP, Spotify and YouTube Music links. A song that isn't YouTube's
  has the address `spotify:<id>|<artist> - <title>` until `real()` finds it on YouTube Music: when played, or one by one (`later`, not on mobile data).
- **63 Podcasts**: Find, Not heard, On this phone, Oldest first, several at once, chapters, OPML in and out.
- **64 The small video** (`player::make_small/make_big`, `PlayerState.small`): Back on a YouTube page keeps it playing in the bar. Setting `yt_small`.
- **65** A backup is compared row by row; `addons::new_link` when a film's link has run out (`tests/new_link.py`).
- **66 Slow add-ons** (`addons::all_of`, `?quick=1`): 2.5 s patience once one has answered; the rest comes as "5 more found". `get_json` asks one address once.
- **67 Tracking** (`src/track.rs`): one refresh of a token at a time, only what changed is sent (dirty bits 1 progress, 2 score), `everything` = Sync now.
  `tests/track_e2e.sh`, `tests/ui/tracking.py`.
- **68 Downloads under pressure**: one job per item at work, `made.txt` in the item's desk says what it is about to make, `stop_for`, `settled`.
  `tests/many_downloads.py` (random, with a seed).
- **69 The page reader**: `pager.zoom-to`, `sharpen`, comics by their content (`packed`, `repack`), odd pictures through Android (`OTHER_PICTURES`, Pdf.java).
- **70 Novels** (`src/webnovel.rs`): list in pages and in any order (`in_order`), a chapter as clean XHTML, drawings beside it. `tests/ui/novels.py`.
- **71 Clocks** (`clock::ago`: a moment in the future is long ago; `db.no_future`), and a lost connection is tried again after half an hour.
- **72 Casting and YouTube**: the page and what comes next stay while the TV plays (`youtube::page_on_tv`, `next_on_tv`). Lists that change while you look
  are changed row by row (`downloads::update_rows`): a new list loses the tap that's under your finger. `tests/ui/cast_youtube.py`.
- **73 Settings**: search (`settings::find`, other words in `ALSO`), `mobile_quality` (`Settings::lines`), `delete_read_days`. `tests/ui/find_setting.py`.
- **74 Speed**: `tests/ui/scroll_cost.py` (work per picture), `tests/ui/at_rest.py` (nothing may keep moving). `read::follow_check` follows the check for new chapters.
- **75 Memory**: `tests/ui/leak.py`. glibc looks like a leak (a pool per thread); it sets one pool.
- **76 Late answers**: `detail::number()` is the page that's open; an answer for another one is thrown away. Do this for every new page. `tests/ui/late_answer.py`.
- **77 Private space**: `space::is_private(&app.data)` in the engine; a TV and a clip only get "Lumen". `tests/ui/private_new.py`. No titles in `println!`.
- **78 Offline**: `net::off()` in the app, `jobs::NO_NET` in the engine; say it at once, don't wait for a timeout. `tests/ui/offline_new.py`.
- **79** `crate::model(vec)` makes a list for the screen.
- **80** Everything once more, and the version.

## 27 Dec: rounds 81 to 86 (version after 113)
- **The wall** (his report, 27 Dec 20:59: a movie played inside the page of a YouTube video). Cause: a small YouTube video set `STAYS`, and
  `discover::play_best` → `show_loading` opened the movie small as well; tapping the bar then opened it as a watch page. Now every way to
  open a video goes through `wall(ui, yt)` in `app/src/player.rs` (`show_loading`, `open_as`, `remote`). In `player.slint` `page`, `small`
  and `can-shrink` are `out` properties that follow from `yt`: they can't be true for a movie. Crossing the wall empties the other side
  (`youtube::gone`) and the player (speed, delays, loops, tracks); picture and loudness settings and Fit/Fill/Stretch are kept per side.
  Checks: `lib.rs` test `a_movie_never_plays_on_youtubes_page`, and `tests/ui/wall.py` (every state × every way to open).
  `{"to":"state"}` prints what the player thinks.
- Music without a gap: `music::hand_over` gives mpv the next song 20 s before the end (`Player.ahead`); `load_current` sees `on` and only
  changes the screen. Equalizer: `Sound.java tones`, `music::colour`, `PRESETS`. Lyrics: component `Lyrics`, `lrc_line`, engine `own_lyrics`,
  `same_version`.
- Manga by more groups: `src/versions.rs`, column `items.twin`. Choosing several: `read::choose`, `choose_manga`, `ChosenTop`, `ChosenBar`.
- Slider: `bar-held`, `of` (see `tests/ui/slider_held.py`); a jump while the size changes: `LATER`, `going_to`.

## 28 Dec: rounds 87 to 100 (version after 114)
- **Books**: `how_long_a_book_still_is`; notes are kept with Back; whole words in Find. **Audiobooks**: what's left of all parts, a bit back
  after a break.
- **Storage** says the same everywhere (`space.rs`, `export::here`); a full phone: `torrent::NO_ROOM`, `look_for_room`, `jobs::LOW`.
- **Also in** (`Elsewhere`/`AlsoIn` in `components.slint`, `past::elsewhere`, `youtube::find`): the strip at the bottom of every search. It has
  to be solid behind its buttons. YouTube links: `yt::place`, `is_page`, `go_to`. A `%` or `_` in a search is just a sign: `db::like` + ESCAPE.
- **Torrents**: every torrent has a folder of its own (`folder_for`, `others_in`); names: `clean_name`, `season_in`, `numbered`; `.torrent`
  files: `as_text`, `magnet_of`, `addlink::file`; one change to a torrent at a time (`torrent::turn`); failed or searching ones in Downloads
  (`loose`, `once_more`, `never_mind`). Test with `tests/torrents_mock.py` and `tests/torrents.py`.
- **Backups**: `Settings::read` takes settings one by one, so one odd value doesn't reset the rest. Test `from_the_first_version`.
- **Speed**: `page_rows` in `manga.rs` is shared, not copied; app settings are kept in memory (`KEPT`). Check: `tests/ui/open_big.py`.
- **Readable**: `tests/ui/contrast.py` measures every word on 35 pages. Slint can't talk to TalkBack on Android yet.
- **Errors**: `again::why` (date of the phone, certificate), `words::clear`, `probe::plain`. Check: `tests/what_it_says.py`.
- **Killed in the middle**: everything that's written goes through `lumen::write_whole`. Checks: `tests/killed.py`, `tests/killed_restoring.py`.
- **Android**: `READ_MEDIA_VISUAL_USER_SELECTED` (`May::Some`), `Sys.copyLast`, `Playback.post`. In the emulator test a file from "another app"
  is a `file://` out of Lumen's own media folder.
- **Security**: `again::UpTo` puts a maximum on every answer (`up_to`, `text_up_to`, `json_up_to`); `reader::ONE_FILE`; `Sys.key` marks Lumen's
  own notifications (`debug.lumen.open` lets the emulator test in). `msrc::site_of`: neighbours on co.uk or github.io are different sites.
  Known and left as it is: a Chromecast's own certificate can't be checked (`AsItComes`), `http://` sources are allowed, and add-on links
  with a key in them are part of a backup (the page says so).
- **One of each**: `lumen::words::enc` for words in an address, `words::some` ("3 songs"), `crate::engine()` in the app (`start_engine` starts it).
- **Files on the phone's shared storage** (found by the emulator test, 28 Dec): `std::fs::copy` also gives the copy the rights of the original,
  which Android may refuse there. The emulator's real reason was another one: an app that hands over a file without its name ("file"), so
  Lumen didn't know what it was; `own::ending` now looks inside. Still, always use `lumen::copy_file` and
  `lumen::move_file`. Check: `tests/ui/shared_storage.py` (pretends such a storage with an `LD_PRELOAD`).
- **Notification about downloads** (round 101): `src/card.rs` says what's in it as JSON, `KeepAlive.note` / `paused`, `Sys.downloaded`; its
  buttons go through `Night.onReceive` → `Night.press` → `keep::press`. Checks: `tests/ui/downloads_card.py`, and on the emulator `press`.
- **Comparing words** (round 103): `words::Look` everywhere, `has(text, words)` in SQL (`db::teach`). No LIKE for what somebody typed.

## 28 Dec: rounds 104 to 120 (version after 117)
What to keep to from now on:

- **Book servers with a password** (`src/signin.rs`): Basic and Digest (Calibre). It asks before sending one over http. `books::login`, `not_let_in`.
- **Little room** (split screen, sideways): `Room.short`, `Room.squat`; every vertical `Flickable` has `content-width: self.width`. Check:
  `tests/ui/split_screen.py W H`, `new_big.py`.
- **YouTube account**: Google is asked twice before Lumen says you're signed out (`ytaccount::ended`, `AccountState.ran-out`). Check: `accounts.py`.
- **Look around** (`app/src/explore.rs`): the lists of the add-ons with their genres and pages (`addons::lists`, `list_page`). Check: `look_around.py`.
- **What's really new**: `news::only_new` (podcasts, by guid or name and date), `manga::moved` (chapters whose address changed).
- **Mobile data** (`jobs.rs`): what Lumen starts by itself goes through `enqueue_by_itself` / `by_itself` and waits for Wi-Fi, whatever "Only on
  Wi-Fi" says; what you tap on goes through `enqueue_download`. `over_mobile` + `net::mobile`: the message with "Wait for Wi-Fi". `Job.size`. Check:
  `mobile_data.py`.
- **Answers come packed**: reqwest's `gzip`. A file that's downloaded has to be asked for with `again::AsItIs::as_it_is`, or how big it is isn't known.
- **Podcast feeds**: `jobs::feed` with ETag / Last-Modified (`feed:<source>` = address, tag, date; only when its episodes are here).
- **Sites that are down** are asked once instead of four times for 20 seconds (`again::DOWN`); a download takes the quick add-ons first (`grab`).
- **Clips** (`src/clips.rs`): `Want.sound`, `Want.sub`, `letters` (subtitles drawn by ffmpeg's libass with a font from `font`), `media::smaller` (short side,
  even numbers, HDR to ordinary colours), `AGAIN` for a lost connection. The phone's ffmpeg has libass, zscale and tonemap. Check: `clips.py`, test
  `as_you_saw_it`.
- **Private space**: `space::sweep` after a move (list of downloads, VACUUM, checkpoint). `undo::remove` takes the empty folder of a title with it. Check:
  `private_move.py` searches every file for the name.
- **Before the first picture** `player::blank` makes the screen black: mpv shows the last picture of the one before for a moment. Check: `other_picture.py`.
- **Everything Ruy ever reported** in one check: `his_reports.py`. Add what he reports next.
- A bad connection: `bash slow.sh on 300 800 3`, then `slow_net.py` and `slow_tap.py`; `bash slow.sh off`.

## 28 Dec: what came from Flud and webtor.app (version after 118)
He asked to compare Lumen with both. Flud's code isn't public (features only); webtor.app is `karmugilen/torrent-player` (MIT, Rust engine of its own). Nothing was copied,
only ideas:
- **Watch now** for a magnet or a .torrent: `torrent::watch_now`, button in `addlink.slint`. **Feeds with torrents** (RSS): `news::torrent_of`, addresses `tor:<link>`
  (`news::TORRENT`) until `lists::real` → `torrent::from_feed` gives them their real one; the link stays in `magnet:<hash>` (that's how the feed knows it again).
- **What was only watched goes by itself** (`streamed_days`, 3 days; sooner below 2 GB free): `torrent::tidy_streamed`, `goes_at`. The item stays, `again` looks it up.
- **Parts that are here** on the bar: `parts_here` in the patched librqbit → `torrent::parts` → `PlayerState.parts`.
- **The next episode** is got ready 4 minutes before the end (`playmenu::prepare_next`, `torrent::prime`); not on mobile data.
- **Sharing** never over mobile data; **"Not when the battery is low"** (`jobs::LOW_BATTERY`, `tired`); **hold and slide** for the speed (`held_speed`); hold a torrent in
  Downloads for how it is and its link (`torrent::about`, `link`).
- Left out, and why: 24 public trackers for every torrent (tells them your address), WebRTC (the same), a map of countries (8 MB for a picture), encryption (a VPN does it),
  opening in another player (then other apps could read what Lumen plays), moving files.
- Checks: `watch_link.py`, `next_ready.py`, `torrent_feed.py` (with `python3 tests/torrents_mock.py /tmp/tor 6970 700`).

## 28 Dec: "Pick for me" really random (version after 118)
He kept getting the same ones. Why: genre lists were always asked from the top (page 1), only for the 4 genres he saw most, only 4 pages deep for "chance"; the same few titles of
his own were on every wheel; nothing remembered what came by; a library with more than 8,000 unseen episodes (20,000 chapters) was cut off, so the newest never came up.
Measured with the pretend add-on (25 spins): 19 different before with his own 3 titles on all 25 wheels; now 60 of 60 different and 868 different cards.
- `src/pick.rs`: `Dice` (seeded by the system, SplitMix), `Memory` (table `picked`: only a number per title; on a wheel = 3 weeks away, landed = a year, yours 1 / 14 days,
  `NEVER` = "Not for me"), `Depths` (kv `pick_depth`: how deep every list goes, learned), `wheel` + `stop` (when there's little left: the longest ago first), `known`/`learn`
  (kv `pick_titles`: genres, year and rating of what he watched), `most` (slow add-ons don't hold it up).
- Ways: a genre he likes (weighted, all genres), one he never watches, a year (first the ten years, then the year), far down a list but rated 7.4+, anywhere; reading: any page of
  popular/new of his sources, two words out of a hat for free books, a walk through his own book servers; listening: everything ever played, radio of a random song, a random
  playlist of a random mood.
- The sheet "What may come up" (kept per kind: kv `pick_want_<kind>`), "Not for me" with Undo, the one before, no internet. `POST /api/pick` = what came by / forget / undo.
- Check: `tests/ui/pick_for_me.py` (about 6 minutes).

## 28 Dec, evening: more lines to one server (version after 119)
He asked for what download managers do: several lines to a server that limits the speed of each.
- `src/lines.rs`: `Grow` (how many: doubles while that's at least 12 % faster, goes back when not, `refused` = no more than work, much later one more), `Line` (never more than
  `MOST` = 16 to one server, of everything together), `helped`/`start_with` (what helped at a server, only in memory), `after_moving` (a key or cookie only goes to the first server).
- **Downloads** (`fetch.rs::get_all`): `Board` gives every line a run of 4 MB pieces (about ten seconds of work), at the end half of what the busiest still has to do.
  A link that is a file starts with 4 and grows to 16; YouTube stays at 4, piece by piece. Reqwest has no HTTP/2 here (no such feature), so every line really is a connection.
- **Lists of small pieces** (m3u8, yt-dlp): `--concurrent-fragments` 8 (was one by one). Not with a speed limit.
- **Watching a direct link** (`lines::watch`, `serve`, `/stream/film/<token>`; `fast` next to `url` in the answer of `/api/items/{id}/source`): one line as long as that carries the
  film (`needed`: size / length * 2.5), else 2, 4, 8, each fetching 2 MB ahead (at most 32 MB in memory). Anything odd (a list, no ranges, refused): 307 to the link itself, so the
  player does it as before. A TV gets the link. m3u8 isn't done here: the player reads those itself, one piece at a time.
- While you watch, downloads go on over one line (`lines::watching`); the others stop at once, in the middle of a piece.
- Forty seconds without internet (a tunnel): the film and the download wait and go on (`PATIENCE`).
- Setting `lines` (0 = automatic) in Settings, Downloads; the row says "11 MB/s over 16 lines"; the player's Video info "a direct link, over 8 lines".
- Checks: `tests/lines_e2e.py target/debug/lumen [part]` (about 7 minutes: a limit a line, a full connection, turned away with 403/429/503, breaking off, moving, pausing, two at
  once, watching, lists), `tests/ui/more_lines.py` (needs /tmp/big/long.mkv of 7 minutes at 9 Mbit/s).
- Building the app here takes 6 GB now: make a swap file of 4 GB first, or it's killed.

## 29 Dec: Limusic inside Lumen (version after 121)
He asked for [Limusic](https://github.com/SimoHypers/limusic-android) in place of Lumen's music, inside the app, not rewritten and not edited ("DONT EDIT ANYHTHING"). So it's the
real one: the button starts Limusic's own `MainActivity`. This is the second exception to "100 % Rust" (the first: what runs .apk sources), on his word.
- **Where it is**: `android/limusic` is its own repository (submodule, fixed commit, GPL-3.0). `android/music` builds its app module as a library inside Lumen's (`README.md` there says
  what is different, `prepare.sh` puts it in before Gradle runs). Every workflow that builds the Android side needs `submodules: true`, JDK 21, Gradle 9.8.1 and `prepare.sh`.
- **Apart**: everything that isn't Lumen's own gets `android:process=":music"` in the merged manifest (`MusicApart` in `android/app/build.gradle`). A crash there leaves Lumen alone.
- **Changes in its code, and no more than these** (`patches/lumen.patch`): XML with xmlutil 1.0 (Mihon's sources need that, ktor wants 0.91); no
  `WebPoTokenMinter` (the hidden web view that redoes YouTube's bot check until it's accepted: stays out, he was told why, and that the complete app can be installed next to
  Lumen and chosen for the button). Songs play without it, over the next client (VISIONOS). Its own update check is as it was: it offers the separate app.
- **Two libraries with one name**: its quickjs-kt has a `libquickjs.so`, and so do Mihon's sources: `rename-quickjs.py` makes it `libquickjx.so`. ffmpeg-kit is replaced by
  `android/ffmpegkit`, which runs Lumen's ffmpeg.
- **R8 is on now** (`android/app/proguard-rules.pro`): as in Limusic's own release, or its lists would be slow. Everything Lumen's Rust side and Mihon's sources call by name is kept whole.
  A new library for sources has to be added there too. No renaming, so crash messages stay readable.
- **What opens them**: the panels of the YouTube tab (`app/src/hub.rs`, see "29 Dec, evening").
- **Backup**: Lumen's doesn't have Limusic's library (its files hold its sign-in). The texts send him to Limusic's own: Settings, Data, Backup / Auto backup (Downloads → Limusic).
- Checks: `android/music/test.sh` (quick build: push to the branch `limusic`, workflow Music, 25 minutes), the start of `android/emulator-test.sh`, `tests/ui/hub.py`.

## 29 Dec: Aeri next to Limusic (version after 123)
"Add this one too": [Aeri](https://github.com/grapedjuice/aeri-mobile) v0.0.2, GPL-3.0, the same way as Limusic. `android/aeri` is the submodule, `android/aeri-in-lumen` builds it
(its `README.md` says how and what's different).
- **Start**: `Parts.java` (AppComponentFactory, Android 9 and newer) gives each process its own Application: Limusic in `:music`, Aeri in `:aeri`, a plain one for Lumen. That made the
  change to Limusic's Application unnecessary. On Android 8 the two aren't offered (`Sys.present`).
- **Room**: `room.gradle` changes Aeri's compiled classes (ASM, after compiling), `Room.java` / `RoomApp.java` answer for its folders, settings and databases. An Application's base has
  to stay the real one (Android casts it when a receiver runs), so `RoomApp` passes everything on.
- **One change in its code**: its lyrics service isn't asked; its maker pays for it and allows only Aeri's own releases. Better Lyrics, BiniLyrics, QQ Music and KuGou come through that.
- **One name, two libraries**: `colours.py` (com.materialkolor 6 for Aeri next to 5 for Limusic), `libaeriqjs.so` (yt-dlp has a `libqjs.so`). Compose and Material 3 have Limusic's
  versions: Limusic breaks with newer ones (its libs.versions.toml says so).
- **Headset**: the player library's own receiver throws when there are two players in one app; `HeadsetButtons.java` starts the one you opened last.
- R8 stops the build when a class is missing after a new version of either: that's how the colours were found. It doesn't see missing *methods*: look at the test phone's pictures.
- The two apps in one task: Back goes from Aeri or Limusic to Lumen. Notification ids, job ids and channels are shared by everything in one app (1001 is Aeri's player and also Limusic's
  "download finished": the last one shows).

## 29 Dec, evening: apps in the tabs (version after 124)
His idea: "every aspect of the app has something and you can select more than one", YouTube and YouTube Music in one tab "with a fancy ui", Stremio and Nuvio to watch.
- **The bar has four buttons**: YouTube, Watch, Read, Settings. The numbers of the tabs inside stayed (0 music, 1 YouTube, 2 watch, 3 read, 4 settings); 5, 6 and 7 are the panels of YouTube,
  Watch and Read (`lib.rs`). `app/src/hub.rs` has all of it: which apps there are (`GROUPS`), which are ticked, what a button does (`press`, `held`), Back (`back`), the page in Settings (`rows`).
- **One ticked**: the button opens it at once. **More**: panels (`app/ui/hub.slint`), next to each other when the phone is on its side. The ones for YouTube Music share a panel, with a pill
  each; the panel itself opens the one you had last (`music_pick`). In one of Lumen's own parts the button first goes to the top, then to the panels. Back: own part, its panels, YouTube, out.
- **Settings kept** (app-settings.json): `hub` {"youtube": [ids], "watch": [], "read": []}; `hub_more` the apps he added from the phone, for each tab; `music_pick`. The old `music_app` is read once.
- **On the panels**: the cover of the last song, the last videos with how far he is, posters, books, and "Go on: ...". Another app: its own icon and its colours (`Sys.appIcon`). Kept from the last
  time (`KEPT`), so nothing is empty when he comes back to a tab. They only move when they come in or are touched: at rest nothing is drawn.
- **Stremio and Nuvio** were the apps on his phone in version 126 (a tap opened their Play Store page when they weren't there). Since then they're inside: below.
- Checks: `tests/ui/hub.py` (needs `LUMEN_APPS`, a file that stands for the apps on the phone), the start of `android/emulator-test.sh`. `ui.py`: `tab()` goes to a part, `bar()` taps a button.

## 29 Dec, night: Stremio inside Lumen (version after 126)
"i can also use stremio and nuvio like what you did with the music apps". Stremio's Android app isn't open; its web version is, and its computer apps are that same site with a program around
it that plays the video with mpv (stremio-shell-ng). So here Lumen is that program. **Nothing of the site is changed**, and it isn't in this repository: `web.stremio.com`, opened when he opens it.
- **`Stremio.java`**: a window and a task of its own, with the site in a web view (a room of its own for what it keeps: `setProfile`; signing in to YouTube empties the other one) over a
  SurfaceView. The site is see-through where the video goes. The site knows its program by `window.chrome.webview` (a script before the page's own; only for its own address).
- **`app/src/stremio.rs`**: the messages between site and program, answered with mpv on a thread of its own ("stremio asks"), so the app never waits for a video chip. A page may only change what
  playing needs (`allowed`, `address`).
- **`app/src/canvas.rs`**: draws the film on the surface, on a thread of its own (vo=libmpv, as Lumen's own player, but without Slint). With mpv's own way for a surface (vo=gpu) the decoder is
  taken down each time the surface goes (another app, the lock), and on the test phone the film then never came back. `tests/picture.py` takes the window away and gives it back.
- **`src/stremio.rs`**: what Stremio calls its streaming server, on 127.0.0.1:11470 while it's open. The original is closed; this answers the same questions: torrents (with Lumen's engine,
  `borrow…` in torrent.rs: apart from the library, folder Torrents/Stremio, 2 GB kept unless he chooses otherwise in Stremio's settings, the VPN rule holds), videos that need a header,
  subtitles. Only Stremio's own sites get an answer. The Stremio app open at the same time has that address already: then that one answers.
- **Not in it**: Chromecast from the player (the site asks for a part of Chrome that web views don't have). His add-ons and account are Stremio's own; Lumen doesn't see them.
- **Links** `stremio://…` from a browser come here, as the site's own addresses. An add-on for Lumen's own Movies and shows is still added in Settings, Add a source.
- **Checks**: `tests/stremio.py SITE PREVIEW` (the real site, built from github.com/Stremio/stremio-web, with a made-up add-on and torrents, in a browser on a computer); on the test phone
  `stremio_test` in `android/test-inside.sh`: part of emulator-test.sh, and by itself with a push to the branch `quick` (35 minutes; what's in it: `android/quick-parts`).

## 30 Dec, night: Nuvio inside Lumen (version after 127)
Nuvio is open source (github.com/NuvioMedia/NuvioMobile, GPL-3.0). `android/nuvio-in-lumen/README.md` says how it's made and what differs; in short:
- **Why it isn't among Lumen's own code, as Limusic and Aeri are**: it has newer versions of much that Limusic has. So it's a complete app of its own, `assets/nuvio.apk` in Lumen, and its
  process (`:nuvio`) gets its classes from there: `Parts.instantiateClassLoader`, `Nuvio.java`. The first time (and after every update) that file is copied out: under half a second. Android 11 or newer.
- **Its build is a workflow of its own** (`nuvio.yml`, 17 minutes), used by `build.yml` and `quick.yml`; what comes out is kept until something in `android/nuvio-in-lumen` or the commit of
  `android/nuvio` changes.
- **What Android starts by itself for an installed app** (content providers, androidx.startup) is started by `NuvioApp`, from a list its build makes (`manifest.py`). When its loading screen stays:
  look there first. That was it the first time: a part for "is the app on the screen" said no.
- **No account**: signing in to Nuvio, Trakt and Simkl need keys that only its maker has. He chooses "Continue Without Account".
- **Lumen's backup** has Nuvio's settings files (`src/others.rs`, a list of names; keys of connected services are left out). Not what was downloaded with Nuvio.
- **First time**: "Continue Without Account", "Manage Profiles", "Add Profile", a name, "Create Profile" (at the bottom). That's how Nuvio begins without an account; its backup in Lumen's brings it back.
- **Check**: `nuvio_test` in `android/test-inside.sh`, which goes through it by the words on its screen: a made-up add-on, a film, leaving, opening it again, away and back from Lumen's backup. Also done on
  Android 15 and 16 (quick.yml), with Stremio's.
- **build.yml has building and testing apart now** (30 Dec): `android` builds, `phone` tests Lumen on two kinds of pretend phone at once, `phone-nuvio` does Nuvio, `publish` puts it on the download page
  when Nuvio's passed and at least one of the two got to the end. These pretend phones stop by themselves now and then ("Failed to find ColorBuffer", then "device not found"): build 128 was lost that way.
  Always look why the other one didn't get there. A test alone can be done again: `gh run rerun RUN --failed`.
- **Quick test without building**: the number of an earlier Quick run in `android/quick-again`, then push to `quick` or `quick2`: 6 minutes. Empty: everything is built.


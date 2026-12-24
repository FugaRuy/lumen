# Lumen for Android — design brief

The Android app is a real Android app: every screen is drawn natively in Rust (Slint), with no web
pages (section 9 has the two exceptions). It follows Material 3 (Android's own design system) using the exact sizes from
Google's Material 3 component source (androidx `compose/material3/tokens`) and the Android design
guides. When something here and a habit from the old web UI disagree, this file wins.

## 1. Rules everything follows

- **Edge to edge.** The app draws behind the status bar and the gesture bar (Android 15 enforces this). Content
  is padded by the system insets; no button sits under the gesture bar or a camera cutout. Keep the
  gesture bar transparent; never an opaque system bar.
- **Touch targets ≥ 48 dp**, at least 8 dp apart. Icons are 24 dp.
- **8 dp grid** for layout, **4 dp** for icons/type. Screen side margins 16 dp.
- **Dark first.** Default theme dark; optional pure-black (OLED) surface. All colours come from the
  roles in §3 — no one-off hex values in screens.
- **One action, one place.** No duplicated controls, no walls of buttons. Secondary actions go in an
  overflow menu (⋮) or a bottom sheet.
- **Native behaviour.** Back gesture works everywhere (closes a sheet → leaves the player → goes up a
  screen). Long-press = selection mode (with a contextual top bar), never a browser menu. No text
  selection on UI labels, no pinch-zoom of screens, no rubber-banding pages, no horizontal scrolling
  of whole screens.
- **Fast.** Lists and grids are virtualised; images are decoded at display size and cached; screen
  changes take ≤ 300 ms; scrolling stays at the display's refresh rate (120 Hz on the S24+).
- **Every basic feature people expect is there** (pause/resume/cancel on downloads, resume position,
  background play, etc.). Missing a standard feature is a bug.

## 2. Structure

**Navigation bar** (bottom): 64 dp tall, 24 dp icons (outlined, filled when active), pill 56×32 dp. Every tab keeps its own
colour here, also while it isn't open. Order (Ruy's): Music, YouTube, Watch, Read, Settings. Downloads is a page behind the
button at the top right of every tab.

| Tab | Parts (big words under the title, `WordTabs`) | Contains |
|---|---|---|
| **Music** | Home, Songs, Playlists, Albums | §8 |
| **YouTube** | Home, Subscriptions, History | Feed with wide cards |
| **Watch** | none | A big card (`Hero`: go on watching, or something popular), your shelves, then the add-ons' catalogs |
| **Read** | Manga, Books, Novels, Audiobooks | Manga has chips for Library, Updates, History, Browse |
| **Settings** | none | Rows of three icons in five groups (`tiles` in `app/src/settings.rs`). The caption says what is set now ("1080p, dual audio on"), never a vague description |

**Top app bar**: 64 dp, title in the heading font (28 dp, 22 dp with a back arrow), no ground of its own: the tab's light
shines through. **Search** is a 56 dp field, fully round.

**Mini player**: a 60 dp card above the navigation bar in the colours of the cover. Tap: the big player. Swipe: next, previous.

## 3. Colour (`app/src/look.rs`)

Worked out in OKLCH, where the same lightness looks equally bright in every hue (HSL doesn't do that).

| Tab | Hue | Goes with | Why |
|---|---|---|---|
| Music | 314 violet | 356 pink | night, a club's lights |
| YouTube | 25 red | 48 orange | its own colour, warmed |
| Watch | 80 gold | 52 orange | cinema; Lumen's old orange is next to it |
| Read | 160 green | 190 teal | the calmest |
| Settings | 248 blue | 276 | tools |

- The five go once around the wheel in the order of the bar, at least 50° apart (a test checks it). Inside a tab only
  neighbouring hues (45° at most) with different lightness: people like those pairs best (Schloss & Palmer 2011).
- About 60 % very dark neutral with a trace of the hue, 30 % deep versions of it, 10 % bright, and only things to press or
  read are bright.
- Dark yellow looks like olive, so shades of yellow lean to orange (`shade`).
- Text has at least 4.5:1 on every ground, headings 7:1, icons 3:1. `readable_in_every_colour` checks all hues.
- Moods in Music: yellow and orange for joy and energy, red for love, blue for calm, greyish blue for sad. People around the
  world link these much the same (Jonauskaite et al. 2020).
- A page about one song, album, playlist, film or book has the colours of its cover (`look::page`, `look::cover`); without
  one, its tab's. Changing over takes 320 ms.
- Settings → Colours: one colour for everything (Lumen's orange), colours from covers off, pure black.
- Screens use the roles in `theme.slint`, never raw values. New: `vivid` / `vivid2` / `on-vivid` for big coloured cards,
  `glow` / `glow2` for the light at the top (`Page`, `Glow`).
- Errors are orange-red, a colour no tab has.

## 4. Type

Headings (tab titles, section names, titles of pages and dialogs) in **Gabarito Bold** (OFL, `Theme.display`): 28 titles, 21
sections, 18 groups. Everything else in Roboto: 16 list titles, 14 text, 13 second lines, 11 to 12 labels.

**Words**: concrete. Say what is there, how many, what it's set to. Not "Colours, pure black" but "One per tab"; not "Your
songs gather here" but "No songs yet".

**QHD**: the S24+ in QHD+ is 384 × 832 dp at 3.75 dots per dp. Check every screen at that size (`/tmp/w/q.sh` style: Xvfb
1440x3120, `SLINT_SCALE_FACTOR=3.75`, `LUMEN_BARS=1`); the phone test looks at every tab with the same room (886 x 1920 at 369 dpi). Pictures are asked for in the size they're
shown (`images::sharp`).

## 5. Shapes, sizes, motion

- Corners: 10 (small covers) · 12 to 16 (thumbnails, list highlights) · 20 to 22 (tiles) · 28 to 30 (big cards, sheets, dialogs)
  · full (buttons, chips, search bar).
- Badges (new chapters, "3 new", lengths, sizes) are circles or pills, never squares (Ruy, 24 Dec).
- `clip: true` on a component only cuts round when the component itself sets `border-radius`. A radius given where it's used
  rounds the ground, not the picture. So covers have their own property (`corner` in `SquareArt` and `Thumb`).
- Buttons 40 dp tall, label large, 16 dp side padding. Icon buttons 40 dp (48 dp touch area);
  player centre buttons 56–72 dp. FAB 56 dp, corner 16.
- List items: one line 56 dp, two lines 72 dp, three lines 88 dp; 16 dp side padding; leading
  thumbnail 56×56 (square art) or 114×64 (video).
- Chips 36 dp, round, filled. Switch 52×32. Slider track 16 dp (seek bar in player: thin 4 dp line that grows on touch).
  Linear progress 4 dp.
- Bottom sheets: `surfaceContainerHigh`, 28 dp top corners, drag handle 32×4 dp, dismiss by swipe or back.
- Snackbars 48 dp, for "Added", "Download failed — Retry".
- Motion: standard easing cubic-bezier(0.2, 0, 0, 1); emphasised decelerate (0.05, 0.7, 0.1, 1) for
  things entering; durations 150 ms (small), 250–300 ms (screens, sheets), 450–500 ms (player open).
  Screen changes: fade-through between tabs, shared-axis (slide + fade) into details; predictive back.

## 6. Grids and cards

- **Posters** (movies, shows, books, manga): 2:3, corner 12, 3 columns on the phone in portrait
  (≈ 120 dp wide, 12 dp gaps), title under the poster (Title Small, 2 lines max) + one meta line.
  Progress bar 4 dp at the poster's bottom edge when started; round badges (Downloaded ✓, count of new).
- **Video thumbnails** (YouTube, episodes): 16:9, corner 12, duration badge bottom-right.
- **Album art**: 1:1, corner 12, 2 columns.
- Covers are the real ones (see `src/covers.rs`); placeholders are a tinted surface with an icon,
  never a broken image.
- Home rows are horizontal carousels (one row = one shelf: Continue, Shows, Movies, Channels…),
  each with a "See all ›" header.

## 7. Video player (the most important screen)

Full-screen and **immersive**: system bars hidden while playing (tap reveals them), landscape when
the video is wide (rotation lock button), screen stays on, picture extends into the cutout.
Playback by **libmpv** (hardware decoding, every container/codec, ASS/SRT/PGS subtitles, audio tracks)
rendered through Slint — no repackaging, no transcoding.

Controls (fade in/out 150 ms, auto-hide after 3 s of no touch, over top & bottom gradient scrims):
- Top: back, title + episode, (right) subtitles, audio, ⋮ (speed, aspect, sleep timer, info).
- Centre: previous / −10 s / **play-pause (72 dp)** / +10 s / next.
- Bottom: current time — **seek bar (full width, buffered range shown, chapter ticks)** — time left;
  below it: lock, aspect (fit / fill / zoom), speed, PiP, Next episode.

Gestures (as MX/VLC/Next Player):
- Single tap: show/hide controls. Double tap left/right third: −/+ 10 s (stacking, with ripple + "+30 s").
- Horizontal swipe: seek with preview time ("+1:20 · 42:10"). Vertical swipe: left = brightness,
  right = volume, with a side HUD. Pinch: zoom/fill. Long-press: 2× speed while held.
- Lock mode ignores all touches except an unlock button.

Behaviour: resumes where you stopped; marks watched at 90 %; "Next episode" card in the last 30 s
(auto-play countdown); PiP when you leave the app while playing; background audio optional;
hardware volume keys; headphone unplug pauses. Track pickers are bottom sheets (subtitle size, delay,
online subtitle search, audio track, speed).

## 8. Music, reading, downloads

- **The record** is Music's own thing, and the only decoration: your mix on Home is a record you put on, albums stand in
  sleeves with their (coloured) vinyl looking out, an album's record slides out and turns while it plays, moods have its rings.
  The other one is the sound wave: under the name of the part you're in, and as the played part of the seek bar.
- What moves only moves while music plays and the app is on the screen (`look::move_with_music`: 30 steps a second, none when
  no frames are drawn).
- **Music Home**: the mix (24 songs), Listen again, Songs for you (pages of four), your artists, the account's shelves, moods,
  New releases and charts. **Songs**: Shuffle, Play, Find, On this phone, three orders. **Playlists**: Liked songs, On this phone,
  Played lately, a mix for each artist, your own, the account's. **Albums**: yours, the account's, those by artists you like.
- **Full player**: the cover (steps back when paused) over its own colours, heart, download, seek wave, shuffle / previous /
  play-pause (84 dp, round when paused) / next / repeat, Up next, Lyrics, sleep timer. Tap the artist for their page.
- **Reader** (books/manga): full-screen immersive; tap zones (left/right/centre), paged L→R, R→L,
  vertical and webtoon modes, page slider in the bottom bar, brightness and keep-screen-on.
- **Downloads**: one list item per job (thumbnail, title, state line, 4 dp progress), trailing
  pause/resume and cancel; swipe to remove; failed jobs keep a Retry. Storage page as a simple list
  with sizes and "Free up" actions.

## 9. What is not Rust (and why)

All screens and all app logic are Rust. Android only lets a few system hooks be written in Java, so
a small Java shim exists only for: the background (foreground) service that keeps downloads alive,
the media session for lock-screen/notification controls, asking the system things (files, network, headphones), and drawing the
pages of a PDF. Sources made for Mihon are Android programs in Kotlin, so the part that runs them (`android/sources`) is Kotlin too,
in a process of its own. Web pages appear in two places only, each in a window of its own: Google's sign-in page, and a site's
own page when it wants to check that you're a person.

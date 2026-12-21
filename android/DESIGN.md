# Lumen for Android — design brief

The Android app is a real Android app: every screen is drawn natively in Rust (Slint), with no web
pages or WebView. It follows Material 3 (Android's own design system) using the exact sizes from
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

**Navigation bar** (bottom, Material 3 flexible): 64 dp tall, 4 destinations, 24 dp icons
(outlined when inactive, filled when active), active pill 56×32 dp (fully rounded, `secondaryContainer`),
labels in Label Medium (12 sp). Tapping the active tab scrolls to top. Tabs keep their own scroll state.

| Tab | Contains |
|---|---|
| **Watch** | Continue watching, shows, movies, channels & podcasts; Discover (search Cinemeta/add-ons) |
| **Music** | Albums, playlists, songs, artists; search YouTube Music / SoundCloud |
| **Read** | Books, manga & comics, novels, audiobooks; Mihon-style library / updates / browse |
| **Downloads** | Active, finished, failed; storage |

Settings open from the ⋮ / avatar in each tab's top bar.

**Top app bar**: 64 dp (small) with title, search, overflow. Detail pages (show, album, book) use the
large flexible bar (120 dp) that collapses to 64 dp on scroll, over a blurred cover backdrop.
**Search** is a full-width search bar (56 dp, fully rounded) that expands into a search view.

**Mini player** (music, audiobooks, podcasts): docked above the navigation bar, 64 dp, 48 dp artwork,
title + artist, play/pause + next, 2 dp progress line along its top. Tap or swipe up → full player.

## 3. Colour (Material 3 dark scheme, seeded from Lumen orange #F0A35E, tonal spot)

| Role | Hex | Use |
|---|---|---|
| primary | #F2BC8F | key actions, active slider, progress |
| onPrimary | #5C3816 | text/icons on primary |
| primaryContainer / on | #714A26 / #FFDDC3 | FAB, selected chips |
| secondaryContainer / on | #4D3723 / #DBB99E | nav-bar pill, tonal buttons |
| tertiary | #FFFADC | rare accents (new badge) |
| surface | #130D09 | screen background (OLED option: #000000) |
| surfaceContainerLow | #19120C | cards on surface |
| surfaceContainer | #201811 | navigation bar, mini player |
| surfaceContainerHigh | #271E16 | bottom sheets, menus, dialogs |
| surfaceContainerHighest | #2F241A | text fields, inactive slider track |
| onSurface / onSurfaceVariant | #F7E2D3 / #BAA89A | primary / secondary text |
| outline / outlineVariant | #827267 / #53453B | borders / dividers |
| error / onError | #F97758 / #450900 | failures |

State layers on press: onSurface at 10 % (8 % hover, 10 % focus). Scrim behind sheets: black 32 %.

## 4. Type (Roboto, sizes in sp — follow the phone's font-size setting)

| Style | Size / line | Use |
|---|---|---|
| Headline Small | 24 / 32 | big screen titles |
| Title Large | 22 / 28 | top-bar titles |
| Title Medium | 16 / 24, medium weight | card & list titles |
| Body Large / Medium / Small | 16/24, 14/20, 12/16 | text |
| Label Large / Medium / Small | 14/20, 12/16, 11/16, medium weight | buttons, nav labels, chips, tags |

## 5. Shapes, sizes, motion

- Corners: 4 (extra small: snackbars, list highlights) · 8 (chips, thumbnails) · 12 (cards) ·
  16 (FAB, large cards) · 28 (sheets top, dialogs) · full (buttons, search bar, pills).
- Buttons 40 dp tall, label large, 16 dp side padding. Icon buttons 40 dp (48 dp touch area);
  player centre buttons 56–72 dp. FAB 56 dp, corner 16.
- List items: one line 56 dp, two lines 72 dp, three lines 88 dp; 16 dp side padding; leading
  thumbnail 56×56 (square art) or 114×64 (video).
- Chips 32 dp. Switch 52×32. Slider track 16 dp (seek bar in player: thin 4 dp line that grows on touch).
  Linear progress 4 dp.
- Bottom sheets: `surfaceContainerHigh`, 28 dp top corners, drag handle 32×4 dp, dismiss by swipe or back.
- Snackbars 48 dp, for "Added", "Download failed — Retry".
- Motion: standard easing cubic-bezier(0.2, 0, 0, 1); emphasised decelerate (0.05, 0.7, 0.1, 1) for
  things entering; durations 150 ms (small), 250–300 ms (screens, sheets), 450–500 ms (player open).
  Screen changes: fade-through between tabs, shared-axis (slide + fade) into details; predictive back.

## 6. Grids and cards

- **Posters** (movies, shows, books, manga): 2:3, corner 12, 3 columns on the phone in portrait
  (≈ 120 dp wide, 12 dp gaps), title under the poster (Title Small, 2 lines max) + one meta line.
  Progress bar 4 dp at the poster's bottom edge when started; small badges (Downloaded ✓, count of new).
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

- **Music full player**: big art (blurred art as background), title/artist, seek bar with times,
  shuffle / previous / play-pause (72 dp) / next / repeat, queue + lyrics as sheets. Media
  notification and lock-screen controls; Bluetooth/headset buttons.
- **Reader** (books/manga): full-screen immersive; tap zones (left/right/centre), paged L→R, R→L,
  vertical and webtoon modes, page slider in the bottom bar, brightness and keep-screen-on.
- **Downloads**: one list item per job (thumbnail, title, state line, 4 dp progress), trailing
  pause/resume and cancel; swipe to remove; failed jobs keep a Retry. Storage page as a simple list
  with sizes and "Free up" actions.

## 9. What is not Rust (and why)

All screens and all app logic are Rust. Android only lets a few system hooks be written in Java, so
a small Java shim exists only for: the background (foreground) service that keeps downloads alive,
and the media session for lock-screen/notification controls. No WebView anywhere.

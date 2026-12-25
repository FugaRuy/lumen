# Lumen

Your own Stremio-style hub for learning videos and podcasts. It's one small Rust program with yt-dlp, gallery-dl and ffmpeg built in. It runs on your PC, and your phone uses it over Wi-Fi.

## Get it (Windows)

Download **Lumen.exe** from the repository's **Releases → Latest build** page and put it wherever you like, for example `D:\Tools\Lumen\`. Double-click it.

Lumen opens in its own window. Closing the window keeps it running in the tray next to the clock (downloads continue); right-click the tray icon → **Quit Lumen** to exit. Starting it again just brings the window back.

Building it yourself (optional): install Rust, then run `build.bat`. GitHub Actions builds the Android app on every push to `main`. For a tested Windows build, use Actions → Build → Run workflow and tick "Also build Lumen.exe for Windows".

## Where things are stored

Everything goes in a `lumen-data` folder next to the program: your library, settings and the unpacked tools. Downloads also go there by default. You can pick a different download folder anytime in **Settings → Download folder** (e.g. `X:\Media\Lumen`).

## Use it on your phone (Android)

1. Keep Lumen running on your PC.
2. On your phone, on the same Wi-Fi, open the address shown in the Lumen window and in **Settings** (something like `http://192.168.1.20:8686`).
3. Open Chrome's menu and tap **Add to Home screen**. Now it opens like an app.
4. If it doesn't load, Windows Firewall is blocking it. Allow Lumen on **Private networks** (Windows asks you the first time you run it).

To keep a file on the phone itself, open a downloaded video's **⋯** menu and choose **Save to this device**.

## What it does

- **Add anything yt-dlp supports**: a video, playlist, whole YouTube channel, course page, series, or podcast RSS feed. Choose exactly which items you want: all, the first N, or a range such as 5–20.
- **Bulk download** in any quality preset, including audio-only for podcasts. Subtitles and SponsorBlock are included.
- **Follow** channels and podcasts. New uploads show up on their own, and the newest N are downloaded automatically.
- **Plays instantly**: anything you play is also saved to disk. When the offline copy is ready, the player switches to it at the same spot, so rewatching never reloads.
- **Progress tracking**: resume where you stopped, watched marks, a progress bar per course, and a "Continue watching" row.
- **Player**: speeds from 0.75× to 3× (your choice is remembered), subtitles, auto-play of the next episode, and phone lock-screen controls.
- **Podcasts by name**: search a show's name, or paste a Spotify show link, and Lumen finds the show's free public feed.
- **Images and galleries**: switch the Add page to *gallery-dl*.

Player keys: `Space` play/pause · `←/→` 5 s · `J/L` −10/+30 s · `[` `]` speed · `F` fullscreen · `N` next · `Esc` close.

## Discover (Stremio addons)

The **Discover** tab works with Stremio addons. Paste an addon's `manifest.json` link under **Discover → Addons**:
- **Catalog addons** (for example Cinemeta) give you titles to browse and search, with seasons and episodes.
- **Stream addons** give you things to play.

Pick a stream, then **Play** or **Download**. Torrent streams run through Lumen's torrent engine, so the kill switch, risky-file blocking and virus scanning all apply. Direct and YouTube streams go through the normal downloader.

## Music

Open **Music** in the sidebar.

- **Search** YouTube Music (songs or albums) or SoundCloud. Click a song to play it right away, ＋ to keep it, ⬇ to download it.
- **Paste a link** to a song, album, playlist or artist page from YouTube Music, YouTube, SoundCloud or Bandcamp — or a **Spotify** playlist, album or song. Spotify doesn't allow downloading its audio, so Lumen reads the track list and finds each song on YouTube Music (like spotDL).
- **Import my music folder** (on the PC) lists the music you already have. Files stay where they are.
- **Formats:** MP3 320, M4A, Opus or FLAC. Pick a default in Settings → Music, or choose per download. Songs are saved as `Music/<Album>/01 Artist - Title.ext` with artist, album, track number and cover art written into the file.
- **Player:** keeps playing while you browse, with a queue, shuffle, repeat, synced lyrics (from LRCLIB) and media keys / lock-screen controls.
- **Playlists:** ⋯ → Add to playlist on any song or album. Download a whole playlist in one click.

## Read: books, manga & comics, novels, audiobooks

Open **Read** in the sidebar. Each kind has its own tab.

- **Books:** search Project Gutenberg and Open Library's free books, or paste a link to an EPUB/PDF. **Catalogs** adds any OPDS catalog (Calibre, Standard Ebooks with your Patrons Circle email, Komga, Kavita…) — they work like addons for books.
- **Manga & comics** work like Mihon, built into Lumen:
  - **Library** with your own categories as tabs, filters (unread, downloaded, started, completed), sorting, unread/downloaded badges, a "continue reading" button on every cover, and long-press / right-click to select several.
  - **Updates** checks your library for new chapters on a timer (or when you press Update) and can download them by themselves. **History** lists what you read with "Continue" / "Next" buttons.
  - **Browse** has the sources: the built-in **Webtoons** (official, free), the **Local folder** (one folder per manga in `Local manga` in your download folder), and any site you add. **Search every source** at once, or paste a link to a manga from any site.
  - **Sources made for Mihon** (phone app): *Add a source*, paste the link of a store (it ends in `index.pb` or `index.min.json`) or pick an .apk file, and install the sources you want. Lumen runs them itself, with their filters, settings and updates; Mihon isn't needed. Lumen comes without any store. These are small programs by other people, so each one runs in a closed box: it can't open Lumen's files, your library or your sign-ins, can't see other sources, and only reaches the internet through Lumen. What it does learn is what you search for, open and fill in in it.
  - **Add a site:** paste a manga site's address. Lumen recognises the common site layouts (Madara, MangaThemesia) and turns it into a source with Popular, Latest, Search, chapters and downloads. These are rule files, not programs, so they can't run code. You can also add **source lists** or paste rules for a site Lumen doesn't know (see [sources/README.md](sources/README.md)).
  - **Manga page:** chapters with read / bookmark / download state, filter and sort, select (shift-click for a range), "Download next 5 / 10 / 25 / unread / all", mark everything before as read, auto-download new chapters for that manga, and **Migrate** to another source (read chapters, bookmarks and categories come along).
  - **Downloads** are CBZ files with ComicInfo.xml (like Mihon's), saved under `Manga & comics`, with pause / resume / cancel / retry in Downloads. Options: download ahead while reading, delete after reading (bookmarks are kept), folders instead of CBZ.
  - **Reader:** right-to-left, left-to-right, vertical pages, long strip, long strip with gaps (saved per manga; tall webtoon pages pick long strip automatically). Two pages side by side on wide screens, split wide pages on phones, fit screen / width / height / original, crop borders, tap zones (L-shaped, Kindle-ish, edges, left & right, off, inverted), swipe, double-tap or Ctrl+wheel to zoom, page number, keep screen on, chapter list, bookmark. Chapters you haven't downloaded are read online through a picture cache.
  - Old manga added by pasting a link (gallery-dl) or by importing folders are in the library too.
- **Novels:** paste a web novel's chapter list or its first chapter. Lumen saves each chapter (just the story text), follows "Next chapter" links, and with **Follow** picks up new chapters by itself. Export the whole thing as one EPUB.
- **Audiobooks:** search LibriVox's free audiobooks, or paste a link (YouTube, a podcast, an MP3). They play with speed control and remember where you stopped.
- **Add a source** (phone app): one box for any link. Lumen tells what it is (Stremio add-on, Mihon store, manga site, book catalog, podcast, web novel, book), tries it, and puts it in the right place. When it can't be used, it says why.
- **Import my files** (on the PC) brings in what you already have; files stay where they are.
- **Book reader:** EPUB, PDF, TXT and HTML. Dark / black / sepia / light, text size, font, spacing, width. Your place is saved and shows under "Continue reading".
- **Export:** comics → CBZ or PDF, novels → EPUB, anything → its original file or a ZIP. Saved to `Exports` in your download folder.

Kindle files (MOBI/AZW) can't be opened yet: get or make an EPUB first.

## Android app (phone)

The same Lumen, running on the phone itself: download, watch, listen and read offline, no PC needed.
- Get the APK (**Lumen-** and a number) from the *Latest Android build* release on your phone and open it (Android asks once to allow installing from your browser).
- It runs Lumen's engine in the background (a small "Lumen" notification; *Quit* there stops it). Downloads go to `Android/media/io.github.fugaruy.lumenapp/Lumen`, which the Files app can see.
- Tools come along: Python with yt-dlp and gallery-dl, ffmpeg/ffprobe, and QuickJS for YouTube — pinned versions, see `android/fetch-tools.sh`.
- Share a link from any app to Lumen, or tap a magnet link, and it opens on *Add*.
- Open an EPUB, PDF, CBZ or CBR from any app with *Open with Lumen*.
- To import music or videos already on the phone, Lumen asks for "all files" access the first time.
- Built and tested on an Android emulator by the GitHub build (download through yt-dlp, export through ffmpeg).

## Manga extras

- **Coming from Mihon / Tachiyomi?** Manga → ⋯ → *Import a Mihon backup* (or Settings → Manga & comics): your library, categories, read and bookmarked chapters, history and AniList/MyAnimeList links. Manga from a site Lumen already has a source for work right away; the rest keep their read marks and show a *Migrate now* button once you've added that site.
- **CBR and CB7 comics** open like CBZ (a readable copy is made once; your file is never changed).
- **Sites with an “are you human?” check (Cloudflare):** press *Pass the check* in the error. The site opens in a small Lumen window; pass it once and Lumen reads the site with the same browser identity afterwards. On the phone the button is *Open the site*.
- **Site layouts recognised by “Add a site”:** Madara, MangaThemesia, FoOlSlide and My Manga Reader CMS.

## Export, storage and your own files

- **Import a folder** (Library → 📁 Import a folder): videos you already have. Files stay where they are and Lumen never deletes them; `S01E02`-style names become episodes.
- **Export** (⋯ on a video or song, or ⤓ Export in a list): makes a copy that plays anywhere — *Phone (MP4)*, *Phone, small (720p)*, *Windows & TV (MKV, all tracks)*, or *MP3 / M4A / Opus / FLAC* for sound. Uses your NVIDIA/Intel/AMD graphics card when it can. Exports are normal downloads (progress, pause, cancel, retry) and land in `Exports` (or a folder you choose in Advanced → Downloads & formats). On the phone, tap *Save to this device* when it's done.
- **Storage** (Downloads → Storage): free space, what each section uses, biggest downloads, and one-tap clean-ups (watched videos, read chapters, caches, exports).
- Failed downloads stay in Downloads after a restart, so you can still retry them.

## Tracking (AniList, MyAnimeList, Trakt)

Advanced → Tracking. Each site needs a free app key you make yourself (the page shows the steps and the exact address to paste). Then:
- **AniList / MyAnimeList:** on a manga page (◎ button) or a show's page (◎ Tracking), link the title once. Reading chapters / watching episodes moves your progress forward (never backwards); finishing marks it completed. Linking also marks here what you already read there.
- **Trakt:** movies and episodes from Discover go into your Trakt history automatically; *Mark what I watched on Trakt* does the reverse.
- Offline? Updates wait and are sent when you're back online.

## Torrents & protection

The **Torrents** tab takes a magnet link, a .torrent link or file, or an info hash. You see the full file list *before* anything downloads, then pick files, download, or **Download & play**. Videos stream while they download, and finished files show up in your Library like a course, sorted Lecture 1, 2 … 10.

On your PC, click **Open magnet links with Lumen** once. After that, clicking a magnet link on any website opens it in Lumen.

Protection, in Torrents → Protection:
- **Risky files are blocked.** Programs and scripts (.exe, .bat, .scr, .lnk, .js …) are never downloaded, and any leftovers are deleted. Torrents that are named like a video but hold only programs or archives are flagged as fake.
- **Virus scan.** Finished files are scanned with Microsoft Defender (ClamAV on Linux). Threats are moved to quarantine or deleted. *Test the scanner* uses the standard harmless EICAR test file.
- **VPN kill switch.** Pick your VPN's network adapter. Torrents (and torrent streaming) only run while it's connected. If the VPN drops, everything pauses within about 2 seconds and resumes when it's back. *Check my IP* shows what peers see.
- **Sharing rules.** Stop sharing when done (the default), share up to a ratio, or keep sharing. Speed limits are optional.
- **Advanced.** A SOCKS5 proxy for peer connections, a peer IP blocklist, and UPnP (off by default).
- **Security log.** Everything that was blocked, quarantined or paused is listed.

**About the VPN:** Lumen can't *be* a VPN. A VPN needs a server elsewhere for your traffic to come out of. Use a VPN app that allows P2P, then switch on the kill switch here.

## Good to know

- **Spotify can't be downloaded** (it's copy-protected). Most shows also have a free feed, which Lumen uses instead. Spotify-only exclusives won't work.
- **The tools are frozen** at the versions from your build. If YouTube downloads start failing, delete `vendor\windows\yt-dlp.exe` and run `build.bat` again. That fetches the newest yt-dlp and rebuilds.
- The quality presets are plain yt-dlp options, so you can edit them or add your own in Settings.

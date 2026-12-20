# Lumen

Your own Stremio-style hub for learning videos and podcasts. It's one small Rust program with yt-dlp, gallery-dl and ffmpeg built in. It runs on your PC, and your phone uses it over Wi-Fi.

## Get it (Windows)

Download **Lumen.exe** from the repository's **Releases → Latest build** page and put it wherever you like, for example `D:\Tools\Lumen\`. Double-click it.

Lumen opens in its own window. Closing the window keeps it running in the tray next to the clock (downloads continue); right-click the tray icon → **Quit Lumen** to exit. Starting it again just brings the window back.

Building it yourself (optional): install Rust, then run `build.bat`. Every push to `main` is built and tested on Windows by GitHub Actions automatically.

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
- **Manga & comics:** paste a link to a series or chapter (gallery-dl reads it; English chapters are preferred), browse your own comic server through Catalogs, or import CBZ files and folders of pictures.
- **Novels:** paste a web novel's chapter list or its first chapter. Lumen saves each chapter (just the story text), follows "Next chapter" links, and with **Follow** picks up new chapters by itself. Export the whole thing as one EPUB.
- **Audiobooks:** search LibriVox's free audiobooks, or paste a link (YouTube, a podcast, an MP3). They play with speed control and remember where you stopped.
- **Import my files** (on the PC) brings in what you already have; files stay where they are.
- **Reader:** EPUB, PDF, TXT, CBZ and picture folders. Dark / black / sepia / light, text size, font, spacing, width; comics as a long strip or page by page, left-to-right or right-to-left (manga). Your place is saved and shows under "Continue reading".
- **Export:** comics → CBZ or PDF, novels → EPUB, anything → its original file or a ZIP. Saved to `Exports` in your download folder.

CBR/RAR comics and Kindle (MOBI/AZW) files can't be opened yet — convert them to CBZ/EPUB first.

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

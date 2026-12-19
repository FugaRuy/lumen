# Lumen

Your own Stremio-style hub for learning videos and podcasts. It's one small Rust program with yt-dlp, gallery-dl and ffmpeg built in. It runs on your PC, and your phone uses it over Wi-Fi.

## Build it (Windows)

1. Install Rust from https://rustup.rs and accept the Visual Studio Build Tools it offers.
   *To keep C: clean, first set two user environment variables, `RUSTUP_HOME = D:\Tools\rust\rustup` and `CARGO_HOME = D:\Tools\rust\cargo`, then install Rust.*
2. Double-click **build.bat**. It downloads yt-dlp, gallery-dl and ffmpeg, then builds `dist\Lumen.exe`.
3. Move `Lumen.exe` wherever you like (e.g. `D:\Tools\Lumen\`) and double-click it. Your browser opens the app.

Linux: run `./build.sh`, then `dist/lumen`.

The first start takes a few seconds while the built-in tools unpack. Later starts are instant.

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

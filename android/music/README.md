# Limusic in Lumen

The Music button opens [Limusic for Android](https://github.com/SimoHypers/limusic-android), by SimoHypers, built on SimpMusic by
maxrave-dev. Licence: GPL-3.0 (`android/limusic/LICENSE`).

- `android/limusic` is its own repository, at a fixed commit (a git submodule). Its code isn't copied into this one.
- It runs as a program of its own, in a process of its own (`:music`), with its own screens and its own data. Lumen only opens it.
- `patches/lumen.patch` is everything that is different, and `prepare.sh` puts it in. Those changes, and this folder and
  `android/ffmpegkit`, are GPL-3.0 as well:
  1. it only starts in its own process;
  2. it reads XML with version 1.0 of the same library, which the manga sources need;
  3. it doesn't run YouTube's bot check in a hidden web view until it's accepted. The next way to play a song is used.
- Everything else is as its maker has it, its own update check too: that one offers Limusic as an app of its own, next to Lumen.
- `android/ffmpegkit` stands in for ffmpeg-kit: saving songs uses the ffmpeg that's in Lumen already (two sets of the same libraries
  don't fit in one app).

To take a newer Limusic: `git -C android/limusic fetch --depth 1 origin <commit> && git -C android/limusic checkout <commit>`, then
`bash android/music/prepare.sh`, and commit the submodule.

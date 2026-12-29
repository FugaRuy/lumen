# Aeri in Lumen

[Aeri for Android](https://github.com/grapedjuice/aeri-mobile), by grapedjuice, next to Limusic (../music): hold the Music button, or choose it in
Settings, Music. Licence: GPL-3.0 (`android/aeri/LICENSE`).

- `android/aeri` is its own repository, at the commit of a release (a git submodule). Its code isn't copied into this one.
- It runs as a program of its own, in a process of its own (`:aeri`, started by `Parts.java`), with its own screens. Lumen only opens it.
- `patches/lumen.patch` is the only change to its code, and `prepare.sh` puts it in: its maker pays for the lyrics service `lyrics.aerimusic.app`
  himself, and asks that nothing but Aeri's own releases uses it. So here it isn't asked (that's Better Lyrics, BiniLyrics, QQ Music and KuGou). Unison,
  LRCLib, YouTube Music and NetEase stay. With a key and permission from him: `LYRICS_KEY_MASKED` and `LYRICS_KEY_PAD` in `build.gradle`.
- `room.gradle` gives its compiled classes a room of their own (`Room.java`, `RoomApp.java`): folder `aeri` in Lumen's data, settings called `aeri.…`,
  and "open the app" opens Aeri. Without that its backup would take Lumen's and Limusic's settings along, and a restore would put them back.
  The numbers in `expected` say how many classes there are to change: a newer Aeri that differs stops the build until someone has looked.
- `colours.py`: it makes its colours with version 6 of a library that Limusic needs version 5 of, so it gets that under another name.
- `solver/Android.mk`: its JavaScript library is called `libaeriqjs.so`, because yt-dlp has a `libqjs.so`.
- Its own updates can't be installed over Lumen: "automatic" is off the first time (`RoomApp`). Last.fm needs a key that only its releases have.
- The build files here are its own ones, with Limusic's versions of the Android and Kotlin plugins and of Compose: one build has one of each.
- All of this folder is GPL-3.0 as well.

To take a newer Aeri: `git -C android/aeri fetch --tags && git -C android/aeri checkout v…`, compare its `*/build.gradle.kts` and manifests with the ones
here, `bash android/aeri-in-lumen/prepare.sh`, and push to the branch `aeri` (workflow Music).

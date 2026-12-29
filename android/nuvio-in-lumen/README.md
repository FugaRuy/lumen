# Nuvio in Lumen

[Nuvio](https://github.com/NuvioMedia/NuvioMobile), by NuvioMedia, one of the panels under Watch. Licence: GPL-3.0 (`android/nuvio/LICENSE`).

- `android/nuvio` is its own repository, at the commit of a release (a git submodule). Its code isn't copied into this one, and no file of it is changed.
- It runs as a program of its own, in a process (`:nuvio`) and a task of its own, with its own screens. Lumen only opens it.
- It's built by its own build (`build.sh`, workflow Nuvio): a complete app. That goes into Lumen as a file (`assets/nuvio.apk`), its libraries in a zip next to
  it, because it has newer versions of much that Limusic has. `Nuvio.java` in Lumen puts the file in place the first time and starts its process from there;
  `Parts.java` hands Android its classes. Its pictures and texts have numbers of their own (0x7e…). That takes Android 11.
- `lumen.init.gradle` tells its build what's different, and changes these places in the compiled classes. The numbers in `want` say how many there are: a newer
  Nuvio that differs stops the build until someone has looked.
  1. its name for Android is Lumen's, and it finds its own files, settings and databases in the folder `nuvio` of Lumen's data (`NuvioRoom.java`);
  2. the small pictures in its notifications go along as pictures (Android would look for their number in Lumen);
  3. it doesn't look for a new version of itself: that would be another app next to Lumen. It's renewed with Lumen;
  4. its background work has services of its own (`work.py`), Limusic has the same library.
- What needs a key that only its maker has isn't in it: a Nuvio account and what that keeps in
  step between devices, Trakt and Simkl, and its crash reports (so none
  are sent). Lumen has no such keys.
- Usenet runs as a program of its own (`libnuvio_usenet.so`), as in Nuvio.
- `manifest.py` compares its manifest with Lumen's: whatever Nuvio has there stands in Lumen's too, or the build stops.
- All of this folder is GPL-3.0 as well.

To take a newer Nuvio: `git -C android/nuvio fetch --depth 1 origin <commit> && git -C android/nuvio checkout <commit>`, commit, and push to the branch `nuvio`.

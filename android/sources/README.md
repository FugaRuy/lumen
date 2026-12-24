# What runs the sources made for Mihon

Lumen itself is Rust. Sources made for Mihon are Android programs (.apk) that expect Mihon's own interface around them, so
this small part is Kotlin. It answers questions from `src/ext.rs` over a socket only Lumen can open.

**Sources are cut off from Lumen.** Two kinds of processes:

- `:sources`, the *gate* (`Gate`): only Lumen's own code. It reads who signed a file, keeps each source's settings and
  cookies apart (`Kept`, one file per source in `files/boxes`), and opens lines to servers. It runs no code of a source.
- `:box`, one for each source file (`BoxService`, at most 5 at a time, closed after two quiet minutes): an Android
  *isolated* process. Its user has no files, no internet and no permissions, and can't see other apps or other boxes.
  The gate hands it the source's file and what that source kept, as open files; the classes are loaded from memory
  (`SourceLoader`). All it can do is answer questions and use its door (`Outside`): ask for a line to a server, ask for the
  cookies you got on a site's own page for this source, and hand over settings and cookies to keep.

The gate writes down which servers a source goes to (shown on its page in Lumen), and doesn't let it reach the phone itself
or the home network unless you typed that address in the source's settings. The secure connection (TLS) is made inside the
box, so the gate only passes bytes on. What a source does learn: what you search for, open and fill in in it.

What can't work in a box: sources that open a web browser (WebView) of their own. `Host.problem` says so.

- `src/main/mihon`: the interface sources are written against, from [Mihon](https://github.com/mihonapp/mihon)
  (commit f0c8cca, Apache License 2.0: `LICENSE-mihon.txt`). Unchanged, except: `NetworkHelper`, `AndroidCookieJar`,
  `AppInfo` and `ImageDecoder` are Lumen's own, with the same members; `FilterList` and `JavaScriptEngine` lost Mihon's build marks.
- `src/main/java`: Lumen's part. In the gate: `SourcesService`, `Gate`, `Kept`, `ApkReader` and `SiteCheck` (a site's own
  page, when it wants to see a person). In a box: `BoxService`, `Host` (answers the questions), `SourceLoader`, `Outside`.
  `Talk` is what the two say to each other, `Link` starts it all from Lumen's side.

Lumen comes without any store or source. Stores, installing, signatures: `src/ext.rs`.

Test: push to the branch `sources-test` (`.github/workflows/sources.yml`). `android/testsource` is a made-up source for the
made-up site in `tests/sources_mock.py`; its `Nosy` part tries every way out of the box we could think of.

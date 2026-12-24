# What runs the sources made for Mihon

Lumen itself is Rust. Sources made for Mihon are Android programs (.apk) that expect Mihon's own interface around them, so
this small part is Kotlin: it loads such a file and answers questions from `src/ext.rs` over a socket only Lumen can open.
It runs in a process of its own (`:sources`), started when a source is needed and stopped a few minutes later.

- `src/main/mihon`: the interface sources are written against, from [Mihon](https://github.com/mihonapp/mihon)
  (commit f0c8cca, Apache License 2.0: `LICENSE-mihon.txt`). Unchanged, except: `NetworkHelper`, `AppInfo` and
  `ImageDecoder` are Lumen's own, with the same members; `FilterList` and `JavaScriptEngine` lost Mihon's build marks.
- `src/main/java`: Lumen's part. `Loader` reads and loads the file, `Host` answers the questions, `SourcesService` is the
  process, `SiteCheck` shows a site's own page when it wants to see a person, `Link` starts it all from Lumen's side.

Lumen comes without any store or source. Stores, installing, signatures: `src/ext.rs`.

Test: push to the branch `sources-test` (`.github/workflows/sources.yml`). `android/testsource` is a made-up source for the
made-up site in `tests/sources_mock.py`.

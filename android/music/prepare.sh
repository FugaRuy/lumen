#!/usr/bin/env bash
# Limusic comes from its own repository (android/limusic, a submodule at a fixed commit). Nothing of it is copied into Lumen's.
# This makes it ready to be built along with Lumen: two small changes (patches/lumen.patch, README.md), and one file that stays out.
set -euo pipefail
cd "$(dirname "$0")/../limusic"
git checkout -q -- . && git clean -qfd
git apply --whitespace=nowarn ../music/patches/lumen.patch
# The hidden web view that runs YouTube's bot check again and again until it's accepted. Songs play without it, over the next client.
rm core/service/kotlinYtmusicScraper/src/androidMain/kotlin/com/simohypers/limusic/kotlinytmusicscraper/extractor/WebPoTokenMinter.kt
# (Its name as a word for Android: not used by its code, and Aeri has one that is.)
rm androidApp/src/main/res/values/app_name.xml
# Its quickjs has a library with the same file name as the one Mihon's sources need: this one gets another name.
python3 ../music/rename-quickjs.py "$(sed -n 's/^quickjs *= *"\(.*\)"/\1/p' gradle/libs.versions.toml)" ../music/build/quickjs
echo "Limusic $(sed -n 's/^version-name *= *"\(.*\)"/\1/p' gradle/libs.versions.toml) is ready."

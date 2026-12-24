#!/usr/bin/env bash
# Puts the phone's tools in place for the Android build:
#  - Python 3.12, ffmpeg/ffprobe and QuickJS for Android, from youtubedl-android at a pinned commit
#  - yt-dlp (the Python zip app), checked against its published SHA-256
#  - gallery-dl.pyz, built from pinned, hash-checked wheels
#  - sherpa-onnx with ONNX Runtime (writes subtitles by listening), checked against a pinned SHA-256
set -euo pipefail
cd "$(dirname "$0")"
YTDL_ANDROID_COMMIT=d725d5c9a18c3a99a13ee0308bf78275dc310760   # youtubedl-android 0.18.1
YTDLP_VERSION=2026.12.12
YTDLP_SHA256=64dc23fcd1838b1c085d20b4e60c63add7d8847f93348f58f28dc91ddf9a07cf
ABIS="${ABIS:-arm64-v8a x86_64}"
SHERPA_VERSION=2.0.3
SHERPA_SHA256=2a30b222abae6d5cf544df4a1c27944279449c25dbb9c755097189cb45db1df0

work=$(mktemp -d)
git -C "$work" init -q ytdl && git -C "$work/ytdl" remote add origin https://github.com/yausername/youtubedl-android
git -C "$work/ytdl" fetch -q --depth 1 origin "$YTDL_ANDROID_COMMIT"
git -C "$work/ytdl" checkout -q FETCH_HEAD
test "$(git -C "$work/ytdl" rev-parse HEAD)" = "$YTDL_ANDROID_COMMIT"
for abi in $ABIS; do
  dst=app/src/main/jniLibs/$abi; mkdir -p "$dst"
  cp "$work/ytdl/library/src/main/jniLibs/$abi/"{libpython.so,libpython.zip.so,libqjs.so} "$dst/"
  cp "$work/ytdl/ffmpeg/src/main/jniLibs/$abi/"{libffmpeg.so,libffmpeg.zip.so,libffprobe.so} "$dst/"
done

mkdir -p app/src/main/assets
curl -fsSL -o "$work/yt-dlp" "https://github.com/yt-dlp/yt-dlp/releases/download/$YTDLP_VERSION/yt-dlp"
echo "$YTDLP_SHA256  $work/yt-dlp" | sha256sum -c -
cp "$work/yt-dlp" app/src/main/assets/yt-dlp.pyz
echo "$YTDLP_VERSION" > app/src/main/assets/yt-dlp.version

python3 -m pip download -q --require-hashes --only-binary=:all: --no-deps --python-version 3.12 --platform any --implementation py \
  -r gallery-dl-requirements.txt -d "$work/wheels"
mkdir -p "$work/gdl"
for w in "$work"/wheels/*.whl; do python3 -c "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])" "$w" "$work/gdl"; done
printf 'import sys\nfrom gallery_dl import main\nsys.exit(main())\n' > "$work/gdl/__main__.py"
python3 -m zipapp "$work/gdl" -o app/src/main/assets/gallery-dl.pyz
curl -fsSL -o "$work/sherpa.tar.bz2" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v$SHERPA_VERSION/sherpa-onnx-v$SHERPA_VERSION-android.tar.bz2"
echo "$SHERPA_SHA256  $work/sherpa.tar.bz2" | sha256sum -c -
mkdir "$work/sherpa" && tar -C "$work/sherpa" --no-same-owner -xjf "$work/sherpa.tar.bz2"
for abi in $ABIS; do cp "$work/sherpa/jniLibs/$abi/"{libonnxruntime.so,libsherpa-onnx-c-api.so} "app/src/main/jniLibs/$abi/"; done
rm -rf "$work"
echo "Android tools ready."

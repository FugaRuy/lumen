#!/usr/bin/env bash
# Builds Lumen for Linux with yt-dlp, gallery-dl and ffmpeg packed inside.
set -euo pipefail
cd "$(dirname "$0")"
command -v cargo >/dev/null || { echo "Install Rust first: https://rustup.rs"; exit 1; }

V=vendor/linux
mkdir -p "$V"
gh=https://github.com
[ -f "$V/yt-dlp" ] || { echo "Downloading yt-dlp…"; curl -L --fail -o "$V/yt-dlp" "$gh/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux"; }
if [ ! -f "$V/gallery-dl" ]; then
  echo "Downloading gallery-dl…"
  curl -L --fail -o "$V/gallery-dl" "https://codeberg.org/mikf/gallery-dl/releases/download/v1.32.22/gallery-dl.bin" \
    || { rm -f "$V/gallery-dl"; echo "  (no standalone gallery-dl build found — Lumen will use a gallery-dl on your PATH instead: pipx install gallery-dl)"; }
fi
if [ ! -f "$V/ffmpeg" ]; then
  echo "Downloading ffmpeg…"
  tmp=$(mktemp -d)
  curl -L --fail -o "$tmp/ff.tar.xz" "$gh/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz"
  tar -xJf "$tmp/ff.tar.xz" -C "$tmp"
  cp "$tmp"/ffmpeg-*/bin/ffmpeg "$tmp"/ffmpeg-*/bin/ffprobe "$V/"
  rm -rf "$tmp"
fi
chmod +x "$V"/* || true

echo "Compiling…"
cargo build --release
mkdir -p dist
cp target/release/lumen dist/lumen
echo
echo "Done: $(pwd)/dist/lumen  — run it and open http://localhost:8686"

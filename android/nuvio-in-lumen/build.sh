#!/usr/bin/env bash
# Nuvio comes from its own repository (android/nuvio, a submodule at a fixed commit) and is built by its own build. What comes out is made ready to go
# inside Lumen, in build/out: assets/nuvio.apk (the app itself, without its libraries), jniLibs/<abi>/libnuvio_libs.so (its libraries, in a zip of their own: Lumen
# has some with the same names) and libnuvio_usenet.so (a program of its own), and manifest.txt (what's in its manifest).
set -euo pipefail
export NUVIO_IN_LUMEN="$(cd "$(dirname "$0")" && pwd)" ; cd "$NUVIO_IN_LUMEN/../nuvio" ; MADE="${NUVIO_IN_LUMEN:?}/build" ; OUT="$MADE/out"
git checkout -q -- . ; mkdir -p "$MADE/maven" ; TMP=$(mktemp -d)
mkdir -p "$OUT/assets"
V=$(sed -n 's/^androidx-work *= *"\(.*\)"/\1/p' gradle/libs.versions.toml) ; export NUVIO_WORK="$V-lumen" NUVIO_WORK_KTX="$V"
M=https://dl.google.com/dl/android/maven2/androidx/work/work-runtime/$V/work-runtime-$V
curl -fsSL -o "$TMP/work.aar" "$M.aar" ; curl -fsSL -o "$TMP/work.pom" "$M.pom"
python3 -I "$NUVIO_IN_LUMEN/work.py" "$TMP/work.aar" "$TMP/work.pom" "$MADE/maven" "$V" "$NUVIO_WORK"
# (nothing of the maker's keys: signing in to a Nuvio account, Trakt and Simkl need those)
echo "sdk.dir=${ANDROID_HOME:-$ANDROID_SDK_ROOT}" > local.properties
./gradlew --no-daemon --no-configuration-cache --init-script "$NUVIO_IN_LUMEN/lumen.init.gradle" -Pnuvio.android.distribution=full \
  -Dorg.gradle.jvmargs="-Xmx9g -XX:MaxMetaspaceSize=2g" -Pkotlin.compiler.execution.strategy=in-process :androidApp:assembleFullRelease
B=$(ls -d "${ANDROID_HOME:-$ANDROID_SDK_ROOT}"/build-tools/* | sort -V | tail -1)
R=androidApp/build/outputs/apk/full/release ; ls -la $R/
for abi in arm64-v8a x86_64; do
  L="$OUT/jniLibs/$abi" ; mkdir -p "$L" "$TMP/$abi"
  unzip -q -o $R/*$abi*.apk "lib/$abi/*" -d "$TMP/$abi" ; mv "$TMP/$abi/lib/$abi/libnuvio_usenet.so" "$L/"
  # (its own build takes the names for finding faults out of them, if the tool for that is there; on GitHub it's another version of it)
  "${ANDROID_NDK_LATEST_HOME:?}"/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip --strip-unneeded "$TMP/$abi/lib/$abi"/*.so
  (cd "$TMP/$abi" && ls -la lib/$abi && zip -q -0 -r "$TMP/$abi.zip" lib) ; "$B/zipalign" -f -P 16 4 "$TMP/$abi.zip" "$L/libnuvio_libs.so"
done
cp $R/*arm64-v8a*.apk "$TMP/a.apk" ; zip -q -d "$TMP/a.apk" 'lib/*' ; "$B/zipalign" -f 4 "$TMP/a.apk" "$OUT/assets/nuvio.apk"
"$B/aapt2" dump xmltree --file AndroidManifest.xml "$OUT/assets/nuvio.apk" > "$OUT/manifest.txt"
python3 -I "$NUVIO_IN_LUMEN/manifest.py" "$OUT/manifest.txt" "$NUVIO_IN_LUMEN/../app/src/main/AndroidManifest.xml" "$OUT/assets/nuvio-start.txt"
"$B/aapt2" dump packagename "$OUT/assets/nuvio.apk" ; "$B/aapt2" dump resources "$OUT/assets/nuvio.apk" | head -3 || true
"$B/dexdump" -l plain "$OUT/assets/nuvio.apk" 2>/dev/null | grep -E "Class descriptor.*(fugaruy/lumen|nuvio/app/(MainActivity|NuvioApplication))|Superclass.*(NuvioApp|NuvioRoom)" | head -20 || true
cp "$OUT/manifest.txt" "$MADE/manifest.txt"

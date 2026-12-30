#!/usr/bin/env bash
# On the test phone, only what's being worked on: see quick.yml. Which parts: the second word, or else android/quick-parts. (build.yml does Nuvio with it.)
set -u
APK=$1; PKG=io.github.fugaruy.lumenapp; MAIN=$PKG/io.github.fugaruy.lumen.LumenActivity; SHOTS=dist/shots; mkdir -p $SHOTS /tmp/www; BAD=0
ok() { echo "ok   $*"; } ; bad() { echo "::error::$*"; BAD=1; } ; warn() { echo "::warning::$*"; }
# (also in the log, small, to be looked at without downloading anything)
shot() { timeout 40 adb exec-out screencap -p > $SHOTS/$1.png; ffmpeg -loglevel error -y -i $SHOTS/$1.png -vf "scale='if(gt(iw,ih),640,360)':-1" -q:v 6 /tmp/shot.jpg && echo "SHOT-BEGIN $1 $(base64 -w0 /tmp/shot.jpg) SHOT-END"; }
tap() { timeout 30 adb shell input touchscreen swipe $1 $2 $1 $2 90; }
top() { timeout 30 adb shell dumpsys activity activities | grep -E "topResumedActivity|mResumedActivity" | head -1; }
part() { timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"tab\",\"n\":$1}'" >/dev/null; }
. android/test-inside.sh
ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=1280x720:rate=24:duration=120 -f lavfi -i sine=duration=120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac /tmp/www/film.mkv
python3 android/range_server.py 9960 /tmp/www >/tmp/www.log 2>&1 & WEB=$!
trap 'kill $WEB 2>/dev/null' EXIT
timeout 300 adb install -r "$APK" || { bad install; exit 1; }
timeout 30 adb shell pm grant $PKG android.permission.POST_NOTIFICATIONS 2>/dev/null
timeout 30 adb shell setprop debug.lumen.ask no ; timeout 30 adb shell setprop debug.lumen.open yes ; timeout 30 adb shell setprop debug.lumen.mpvlog /sdcard/Android/media/$PKG/mpv.log
timeout 30 adb shell dumpsys webviewupdate | grep -i "current webview" ; timeout 30 adb logcat -c ; timeout 30 adb logcat -G 8M
timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 14
read W H <<<"$(timeout 30 adb shell wm size | tail -1 | sed 's/.*: //; s/x/ /')"; DPI=$(timeout 30 adb shell wm density | tail -1 | sed 's/.*: //' | tr -d '\r')
# "Been here before?": Start fresh
tap $((W / 2)) $((H - 84 * DPI / 160)) ; sleep 4 ; shot 1-after-welcome
for p in ${2:-$(cat android/quick-parts)}; do echo "=== $p"; case $p in stremio) stremio_test http://10.0.2.2:9960/film.mkv ;; nuvio) nuvio_test http://10.0.2.2:9960 /tmp/www ;; esac; done
timeout 30 adb shell pidof $PKG >/dev/null && ok "Lumen is still there" || bad "Lumen closed"
echo "--- what was said"; timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E chromium:* DEBUG:* | grep -v s_glBind | tail -160 | cut -c1-260
echo "--- what Android said about Nuvio"; timeout 30 adb logcat -d | grep -iE "nuvio" | grep -vE " (Lumen|AndroidRuntime|DEBUG) *:" | tail -80 | cut -c1-260
[ $BAD = 0 ] && echo "ALL GOOD" ; exit $BAD

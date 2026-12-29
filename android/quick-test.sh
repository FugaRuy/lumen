#!/usr/bin/env bash
# On the test phone: Stremio inside Lumen. Its real site opens, knows the program around it, and plays a video with Lumen's player.
set -u
APK=$1; PKG=io.github.fugaruy.lumenapp; CODE=io.github.fugaruy.lumen; SHOTS=dist/shots; mkdir -p $SHOTS /tmp/www; BAD=0
ok() { echo "ok   $*"; } ; bad() { echo "::error::$*"; BAD=1; }
# (also in the log, small, to be looked at without downloading anything)
shot() { timeout 40 adb exec-out screencap -p > $SHOTS/$1.png; ffmpeg -loglevel error -y -i $SHOTS/$1.png -vf "scale='if(gt(iw,ih),640,360)':-1" -q:v 6 /tmp/shot.jpg && echo "SHOT-BEGIN $1 $(base64 -w0 /tmp/shot.jpg) SHOT-END"; }
top() { timeout 30 adb shell dumpsys activity activities | grep -E "topResumedActivity|mResumedActivity" | head -1; }
said() { timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E chromium:* | grep -E "$1"; }
bright() { ffmpeg -loglevel error -i "$SHOTS/$1.png" -vf "crop=iw*0.4:ih*0.4,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-" -f null - 2>/dev/null | sed -n 's/.*YAVG=\([0-9]*\).*/\1/p' | head -1; }
ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=1280x720:rate=24:duration=120 -f lavfi -i sine=duration=120 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac /tmp/www/film.mkv
python3 android/range_server.py 9960 /tmp/www >/tmp/www.log 2>&1 & W=$!
trap 'kill $W 2>/dev/null' EXIT
timeout 300 adb install -r "$APK" || { bad install; exit 1; }
timeout 30 adb shell pm grant $PKG android.permission.POST_NOTIFICATIONS 2>/dev/null
timeout 30 adb shell setprop debug.lumen.ask no ; timeout 30 adb shell setprop debug.lumen.open yes
timeout 30 adb shell dumpsys webviewupdate | grep -i "current webview" ; timeout 30 adb logcat -c
timeout 60 adb shell am start -W -n $PKG/$CODE.LumenActivity >/dev/null ; sleep 14 ; shot 1-start
BACKS=2 ; for n in $(seq $BACKS); do timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 2 ; done ; shot 1-after-back
read W_ H_ <<<"$(timeout 30 adb shell wm size | tail -1 | sed 's/.*: //; s/x/ /')"; DPI=$(timeout 30 adb shell wm density | tail -1 | sed 's/.*: //' | tr -d '\r')
timeout 60 adb shell am start -W -n $PKG/$CODE.LumenActivity >/dev/null ; sleep 4
timeout 60 adb shell "am start -W -n $PKG/$CODE.LumenActivity -a news --es news '{\"to\":\"tab\",\"n\":6}'" >/dev/null ; sleep 4 ; shot 2-watch
timeout 30 adb shell input tap $((W_ / 4)) $((H_ * 45 / 100)) ; sleep 25 ; shot 3-stremio
case "$(top)" in *.Stremio*) ok "the panel opens Stremio" ;; *) bad "the panel doesn't open Stremio: $(top)"; timeout 60 adb shell am start -W -n $PKG/$CODE.Stremio ; sleep 25 ; shot 3-stremio-again ;; esac
said "stremio: hello" >/dev/null && ok "its site knows the program around it" || bad "its site didn't say hello"
FILM=$(python3 - <<'P'
import base64, json, urllib.parse, zlib
print(urllib.parse.quote(base64.b64encode(zlib.compress(json.dumps({"url": "http://10.0.2.2:9960/film.mkv", "name": "Test", "behaviorHints": {}}).encode())).decode(), safe=""))
P
)
timeout 60 adb shell "am start -W -a android.intent.action.VIEW -d 'stremio:///player/$FILM' $PKG" ; sleep 10 ; shot 4-film-early ; sleep 14 ; shot 4-film
said "stremio: plays" | tail -2 ; said "stremio: plays" >/dev/null && ok "a film plays" || bad "no film plays"
b=$(bright 4-film); echo "brightness of the film: ${b:-?}"; [ "${b:-0}" -gt 40 ] && ok "and there's a picture" || bad "no picture"
timeout 30 adb shell dumpsys window displays | grep -oE "cur=[0-9]+x[0-9]+" | head -1
timeout 30 adb shell input tap $((H_ / 2)) $((W_ / 2)) ; sleep 1 ; shot 5-buttons
timeout 30 adb shell dumpsys media_session | grep -E "Stremio|state=PlaybackState" | head -4 | cut -c1-160
timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 5 ; shot 6-small-window
timeout 30 adb shell dumpsys activity activities | grep -iE "mode=pinned|windowingMode=pinned" | head -1 | cut -c1-120
timeout 60 adb shell am start -W -n $PKG/$CODE.Stremio >/dev/null ; sleep 5 ; shot 7-back-in-it
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 4 ; shot 8-out-of-the-film
case "$(top)" in *.Stremio*) ok "Back leaves the film, not Stremio" ;; *) bad "Back from the film ends at: $(top)" ;; esac
for n in 1 2 3; do case "$(top)" in *LumenActivity*) break ;; esac ; timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 3 ; done
case "$(top)" in *LumenActivity*) ok "Back goes to Lumen" ;; *) bad "Back from Stremio ends at: $(top)" ;; esac
shot 9-lumen ; sleep 2
timeout 60 adb shell am start -W -n $PKG/$CODE.Stremio >/dev/null ; sleep 12 ; shot 10-again
said "stremio: hello" | wc -l
timeout 30 adb shell pidof $PKG >/dev/null && ok "Lumen is still there" || bad "Lumen closed"
echo "--- what was said"; timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E chromium:* DEBUG:* | grep -v s_glBind | tail -80 | cut -c1-260
[ $BAD = 0 ] && echo "ALL GOOD" ; exit $BAD

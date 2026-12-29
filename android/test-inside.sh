# The apps inside Lumen on the test phone: part of quick-test.sh and emulator-test.sh, which have ok, bad, shot, tap, top, part and W, H, DPI, PKG, MAIN.
CODE=io.github.fugaruy.lumen
said() { timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E chromium:* | grep -E "$1"; }
bright() { ffmpeg -loglevel error -i "$SHOTS/$1.png" -vf "crop=iw*0.4:ih*0.4,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-" -f null - 2>/dev/null | sed -n 's/.*YAVG=\([0-9]*\).*/\1/p' | head -1; }
key() { timeout 30 adb shell input keyevent "$1"; }
back_to_lumen() { for n in 1 2 3 4; do case "$(top)" in *LumenActivity*) break ;; esac ; key KEYCODE_BACK ; sleep 3 ; done ; case "$(top)" in *LumenActivity*) ok "Back goes from $1 to Lumen" ;; *) bad "Back from $1 ends at: $(top)" ;; esac ; }

# Stremio (Stremio.java): its real site opens, knows the program around it, and plays a film with Lumen's player. $1: where the film is.
stremio_test() {
  part 6 ; sleep 4 ; shot in-watch
  tap $((W / 4)) $((H * 45 / 100)) ; sleep 25 ; shot in-stremio
  case "$(top)" in *.Stremio*) ok "the panel opens Stremio" ;; *) bad "the panel doesn't open Stremio: $(top)"; timeout 60 adb shell am start -W -n $PKG/$CODE.Stremio ; sleep 25 ; shot in-stremio-again ;; esac
  said "stremio: hello" >/dev/null && ok "its site knows the program around it" || bad "its site didn't say hello"
  FILM=$(python3 -c 'import base64, json, sys, urllib.parse, zlib; print(urllib.parse.quote(base64.b64encode(zlib.compress(json.dumps({"url": sys.argv[1], "name": "Test", "behaviorHints": {}}).encode())).decode(), safe=""))' "$1")
  timeout 60 adb shell "am start -W -a android.intent.action.VIEW -d 'stremio:///player/$FILM' $PKG" ; sleep 24 ; shot in-stremio-film
  said "stremio: plays" | tail -2 ; said "stremio: plays" >/dev/null && ok "a film plays in Stremio" || bad "no film plays in Stremio"
  b=$(bright in-stremio-film); echo "brightness of the film: ${b:-?}"; [ "${b:-0}" -gt 40 ] && ok "and there's a picture" || bad "no picture"
  tap $((H / 2)) $((W / 2)) ; sleep 1 ; shot in-stremio-buttons
  timeout 30 adb shell dumpsys media_session | grep -E "Stremio|state=PlaybackState" | head -4 | cut -c1-160
  key KEYCODE_HOME ; sleep 5 ; shot in-stremio-small
  timeout 30 adb shell dumpsys activity activities | grep -iE "mode=pinned|windowingMode=pinned" | head -1 | cut -c1-120
  timeout 60 adb shell am start -W -n $PKG/$CODE.Stremio >/dev/null ; sleep 5
  key KEYCODE_BACK ; sleep 4 ; shot in-stremio-after-film
  case "$(top)" in *.Stremio*) ok "Back leaves the film, not Stremio" ;; *) bad "Back from the film ends at: $(top)" ;; esac
  back_to_lumen Stremio
}

# Nuvio (Nuvio.java, nuvio-in-lumen): opens from its own file in a process of its own, with its own texts and pictures.
nuvio_test() {
  part 6 ; sleep 8 ; shot in-watch-nuvio
  tap $((W / 4)) $((H * 77 / 100)) ; sleep 8 ; shot in-nuvio-early ; sleep 20 ; shot in-nuvio
  case "$(top)" in *com.nuvio.*) ok "the panel opens Nuvio" ;; *) bad "the panel doesn't open Nuvio: $(top)" ;; esac
  timeout 30 adb shell pidof $PKG:nuvio >/dev/null && ok "Nuvio runs in a process of its own" || bad "Nuvio has no process"
  said "Nuvio" | tail -12 | cut -c1-240
  timeout 30 adb shell run-as $PKG ls 2>/dev/null | head -3
  back_to_lumen Nuvio
}

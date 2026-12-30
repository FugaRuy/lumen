# The apps inside Lumen on the test phone: part of quick-test.sh and emulator-test.sh, which have ok, bad, shot, tap, top, part and W, H, DPI, PKG, MAIN.
CODE=io.github.fugaruy.lumen
timeout 30 adb shell settings put secure immersive_mode_confirmations confirmed # (Android's own "Viewing full screen", once for every phone)
said() { timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E chromium:* | grep -E "$1"; }
bright() { ffmpeg -loglevel error -i "$SHOTS/$1.png" -vf "crop=iw*0.4:ih*0.4,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-" -f null - 2>/dev/null | sed -n 's/.*YAVG=\([0-9]*\).*/\1/p' | head -1; }
key() { timeout 30 adb shell input keyevent "$1"; }
back_to_lumen() { for n in 1 2 3 4 5 6 7 8; do case "$(top)" in *LumenActivity*) break ;; esac ; key KEYCODE_BACK ; sleep 3 ; done ; case "$(top)" in *LumenActivity*) ok "Back goes from $1 to Lumen" ;; *) bad "Back from $1 ends at: $(top)" ;; esac ; }

# Where every thread is, when the player doesn't let go of its picture.
stuck() {
  said "stremio: no place" | tail -1 | cut -c1-200
  said "hasn't let go" >/dev/null || return 0
  bad "the player doesn't let go of its picture"
  timeout 30 adb root >/dev/null 2>&1 ; sleep 3 ; timeout 40 adb shell "debuggerd -b \$(pidof $PKG)" > /tmp/threads.txt 2>&1
  python3 -I - <<'P'
import re
for x in re.split(r"\n(?=\")", open("/tmp/threads.txt", errors="replace").read()):
    name = x.split("\n")[0]
    if not re.search(r"libmpv|MediaCodec|libEGL|BLAST|stremio", x) or re.match(r'"(lua|log|mpv-events|Thread-)', name): continue
    print(name)
    for l in x.split("\n")[1:26]: print("   ", re.sub(r" \(BuildId.*", "", re.sub(r"#\d+ pc 0*(\S+)\s+\S*/([^/\s]+)", r"\2+\1", l.strip()))[:170])
P
  echo "--- the player's own notes" ; timeout 30 adb shell "tail -n 90 /sdcard/Android/media/$PKG/mpv.log-stremio" | cut -c1-220
}

# Stremio (Stremio.java): its real site opens, knows the program around it, and plays a film with Lumen's player. $1: where the film is.
stremio_test() {
  # (the first time, Android sometimes begins the screen again: its colours come after it's started)
  part 6 ; sleep 10 ; shot in-watch
  tap $((W / 4)) $((H * 45 / 100)) ; sleep 25 ; shot in-stremio
  case "$(top)" in *.Stremio*) ok "the panel opens Stremio" ;; *) bad "the panel doesn't open Stremio: $(top)"; timeout 60 adb shell am start -W -n $PKG/$CODE.Stremio ; sleep 25 ; shot in-stremio-again ;; esac
  said "stremio: hello" >/dev/null && ok "its site knows the program around it" || bad "its site didn't say hello"
  FILM=$(python3 -c 'import base64, json, sys, urllib.parse, zlib; print(urllib.parse.quote(base64.b64encode(zlib.compress(json.dumps({"url": sys.argv[1], "name": "Test", "behaviorHints": {}}).encode())).decode(), safe=""))' "$1")
  timeout 60 adb shell "am start -W -a android.intent.action.VIEW -d 'stremio:///player/$FILM' $PKG" ; sleep 24 ; shot in-stremio-film
  said "stremio: plays" | tail -2 ; said "stremio: plays" >/dev/null && ok "a film plays in Stremio" || bad "no film plays in Stremio"
  b=$(bright in-stremio-film); echo "brightness of the film: ${b:-?}"; [ "${b:-0}" -gt 40 ] && ok "and there's a picture" || bad "no picture"
  # Home while it plays: a small window. Then back in it, paused, and Home again: no small window, and it's still there after that.
  key KEYCODE_HOME ; sleep 6 ; shot in-stremio-small
  timeout 30 adb shell dumpsys activity activities | grep -qE "mode=pinned|mWindowingMode=pinned|windowingMode=pinned" && ok "Home makes a small window of it" || warn "no small window"
  timeout 60 adb shell am start -W -n $PKG/$CODE.Stremio >/dev/null ; sleep 5
  tap $((H / 2)) $((W / 2)) ; sleep 1 ; shot in-stremio-buttons
  timeout 30 adb shell dumpsys media_session | grep -E "Stremio|state=PlaybackState" | head -4 | cut -c1-160
  key KEYCODE_HOME ; sleep 6 ; stuck
  timeout 60 adb shell am start -W -n $PKG/$CODE.Stremio >/dev/null ; sleep 7 ; shot in-stremio-back ; stuck
  b=$(bright in-stremio-back); echo "brightness after coming back: ${b:-?}"; [ "${b:-0}" -gt 40 ] && ok "the picture is there again" || bad "no picture after coming back"
  key KEYCODE_BACK ; sleep 4 ; shot in-stremio-after-film
  case "$(top)" in *.Stremio*) ok "Back leaves the film, not Stremio" ;; *) bad "Back from the film ends at: $(top)" ;; esac
  back_to_lumen Stremio
}

# What stands on the screen, and pressing something by its words (for apps that are made of Android's own parts).
screen() { for n in 1 2 3; do timeout 30 adb shell "uiautomator dump /data/local/tmp/ui.xml" 2>&1 | grep -q "dumped" && break ; sleep 2 ; done ; timeout 20 adb shell cat /data/local/tmp/ui.xml > /tmp/ui.xml 2>/dev/null
  python3 -I -c 'import re,html; print("on the screen:", " | ".join(html.unescape(a or b) for a,b in re.findall(r"<node [^>]*?text=\"([^\"]*)\"[^>]*?content-desc=\"([^\"]*)\"", open("/tmp/ui.xml",errors="replace").read()) if a or b)[:700])' ; }
find_words() { python3 -I - "$1" <<'P'
import re, sys, html
for m in re.finditer(r"<node [^>]*>", open("/tmp/ui.xml", errors="replace").read()):
    g = lambda k: html.unescape((re.search(k + r'="([^"]*)"', m[0]) or [0, ""])[1])
    if re.fullmatch(sys.argv[1], g("text") or g("content-desc")): b = [int(x) for x in re.findall(r"\d+", g("bounds"))]; print((b[0] + b[2]) // 2, (b[1] + b[3]) // 2); break
P
}
# The keyboard away, when it's there.
keys_away() { timeout 30 adb shell dumpsys input_method | grep -q 'mInputShown=true' && key KEYCODE_BACK ; sleep 2 ; }
# (further down too, when it isn't there; not over the keyboard, which writes a word then)
press() {
  for n in 1 2 3; do
    P=$(find_words "$1") ; [ -n "$P" ] && { echo "presses $1 at $P" ; tap $P ; return 0 ; }
    [ $n = 3 ] || { timeout 30 adb shell input touchscreen swipe $((W / 2)) $((H * 52 / 100)) $((W / 2)) $((H * 22 / 100)) 400 ; sleep 2 ; screen >/dev/null ; }
  done
  echo "not on the screen: $1" ; return 1
}

# An add-on with one film. $1: its address on the phone, $2: the folder that is there, with film.mkv in it.
addon() {
  D=$2
  mkdir -p $D/addon/catalog/movie $D/addon/meta/movie $D/addon/stream/movie
  ffmpeg -loglevel error -y -f lavfi -i color=c=0x3060a0:size=300x450 -frames:v 1 $D/addon/p.jpg
  F='"id":"lt1","type":"movie","name":"Quiet Harbour","poster":"'$1'/addon/p.jpg","description":"A test film."'
  echo '{"id":"lumen.test","version":"1.0.0","name":"Lantern films","description":"For a test","resources":["catalog","meta","stream"],"types":["movie"],"idPrefixes":["lt"],"catalogs":[{"type":"movie","id":"lanterns","name":"Lanterns"}]}' > $D/addon/manifest.json
  echo '{"metas":[{'$F'}]}' > $D/addon/catalog/movie/lanterns.json ; echo '{"meta":{'$F'}}' > $D/addon/meta/movie/lt1.json
  echo '{"streams":[{"name":"Lantern","title":"Lantern 720p","url":"'$1'/film.mkv"}]}' > $D/addon/stream/movie/lt1.json
}

# Back, until Lumen is there.
leave_nuvio() {
  # (its first page asks whether you really want to go)
  for n in 1 2 3 4 5 6 7 8; do
    case "$(top)" in *LumenActivity*) break ;; esac
    key KEYCODE_BACK ; sleep 2 ; screen >/dev/null ; P=$(find_words "Yes") ; [ -n "$P" ] && { shot in-nuvio-leave ; tap $P ; sleep 3 ; }
  done
  case "$(top)" in *LumenActivity*) ok "Back goes from Nuvio to Lumen" ;; *) bad "Back from Nuvio ends at: $(top)" ;; esac
}

# Nuvio (Nuvio.java, nuvio-in-lumen): opens from its own file in a process of its own, with its own texts and pictures, and plays a film with its own player.
# $1, $2: as for addon.
nuvio_test() {
  addon "$1" "$2"
  part 6 ; sleep 10 ; shot in-watch-nuvio
  tap $((W / 4)) $((H * 77 / 100)) ; sleep 6 ; shot in-nuvio-early ; sleep 12 ; shot in-nuvio
  case "$(top)" in *com.nuvio.*) ok "the panel opens Nuvio" ;; *) bad "the panel doesn't open Nuvio: $(top)" ;; esac
  timeout 30 adb shell pidof $PKG:nuvio >/dev/null && ok "Nuvio runs in a process of its own" || bad "Nuvio has no process"
  screen ; press "Continue Without Account" && ok "Nuvio starts: it asks who you are" || bad "Nuvio doesn't come to its first question"
  sleep 10 ; shot in-nuvio-2 ; screen
  # (without an account there's nobody yet: that's how Nuvio begins)
  press "Manage Profiles" ; sleep 2 ; screen ; press "Add Profile" ; sleep 4 ; shot in-nuvio-3 ; screen
  press "Profile name" ; sleep 2 ; timeout 30 adb shell input text Harbour ; sleep 1 ; keys_away ; screen ; press "Create Profile" ; sleep 5 ; shot in-nuvio-3b ; screen
  press "Harbour" ; sleep 12 ; shot in-nuvio-3c ; screen
  press "Settings|Profile" ; sleep 4 ; shot in-nuvio-4 ; screen
  press "Content & Discovery" ; sleep 3 ; shot in-nuvio-5 ; screen
  press "Addons" ; sleep 4 ; shot in-nuvio-6 ; screen
  press "Addon URL|.*manifest.*|https://.*|Enter.*URL.*" ; sleep 2 ; timeout 30 adb shell input text "$1/addon/manifest.json" ; sleep 1 ; keys_away ; shot in-nuvio-7 ; screen
  press "Install Addon|Install|Add" ; sleep 6 ; shot in-nuvio-8 ; screen
  timeout 30 adb shell am start -W -n $PKG/com.nuvio.app.launcher.AppIconDefault -a android.intent.action.MAIN -c android.intent.category.LAUNCHER >/dev/null ; sleep 2
  key KEYCODE_BACK ; sleep 2 ; key KEYCODE_BACK ; sleep 2 ; screen ; press "Home" ; sleep 5 ; shot in-nuvio-9 ; screen
  press "Quiet Harbour" ; sleep 5 ; shot in-nuvio-10 ; screen
  press "Play|Watch|Watch now" ; sleep 6 ; shot in-nuvio-11 ; screen
  press "Lantern|.*Lantern 720p.*" ; sleep 14 ; shot in-nuvio-film
  b=$(bright in-nuvio-film); echo "brightness: ${b:-?}"; [ "${b:-0}" -gt 40 ] && timeout 30 adb shell dumpsys media_session | grep -qE "state=PlaybackState \{state=(PLAYING|3)" && ok "a film plays in Nuvio" || bad "no film in Nuvio"
  timeout 30 adb shell dumpsys media_session | grep -E "state=PlaybackState" | head -4 | cut -c1-160
  timeout 30 adb logcat -d | grep -iE "$PKG:nuvio|nuvio" | grep -E " [EF] " | tail -30 | cut -c1-240
  timeout 30 adb logcat -d -s AndroidRuntime:E | tail -40 | cut -c1-240
  leave_nuvio
  shot in-nuvio-after ; tap $((W / 4)) $((H * 77 / 100)) ; sleep 10 ; shot in-nuvio-again ; screen
  [ -n "$(find_words "Quiet Harbour")" ] && ok "open again: everything is still there" || bad "open again: it isn't as it was"
  leave_nuvio
  # Its add-ons go along in Lumen's backup.
  timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"settings\",\"page\":\"backup\"}'" >/dev/null ; sleep 4
  tap $((W - 39 * DPI / 160)) $((142 * DPI / 160)) ; sleep 10 ; shot in-nuvio-backup
  Z=$(timeout 30 adb shell 'ls /sdcard/Download/Lumen/*backup*.zip' | tr -d '\r' | tail -1) ; timeout 60 adb pull "$Z" /tmp/backup.zip >/dev/null
  python3 -I - <<'P' && ok "Nuvio's add-ons are in Lumen's backup" || bad "Nuvio isn't in Lumen's backup"
import zipfile
z = zipfile.ZipFile("/tmp/backup.zip"); n = [x for x in z.namelist() if x.startswith("nuvio/")]; print(n)
assert b"/addon/manifest.json" in z.read("nuvio/nuvio.nuvio_addons.xml")
P
  # And they come back from it: everything of Nuvio's away, the backup opened with Lumen.
  timeout 30 adb root >/dev/null 2>&1 ; sleep 3
  timeout 30 adb shell "kill \$(pidof $PKG:nuvio) 2>/dev/null; rm -rf /data/data/$PKG/shared_prefs/nuvio.* /data/data/$PKG/nuvio; ls /data/data/$PKG/shared_prefs | tr '\n' ' '" ; echo
  I=$(timeout 30 adb shell "content query --uri content://media/external/file --projection _id:_display_name" | tr -d '\r' | grep -i "Lumen backup" | tail -1 | sed 's/.*_id=\([0-9]*\).*/\1/') ; echo "the backup is number ${I:-?}"
  timeout 60 adb shell "am start -W -n $MAIN -a android.intent.action.VIEW -t application/zip -d content://media/external/file/$I --grant-read-uri-permission" | tail -1 ; sleep 6 ; shot in-nuvio-restore
  tap $((W * 745 / 1000)) $((H * 63 / 100)) ; sleep 16 ; shot in-nuvio-restored   # ("Restore")
  timeout 30 adb shell "ls /data/data/$PKG/shared_prefs | tr '\n' ' '" ; echo
  part 6 ; sleep 8 ; tap $((W / 4)) $((H * 77 / 100)) ; sleep 14 ; shot in-nuvio-back-again ; screen
  [ -n "$(find_words "Quiet Harbour")" ] && ok "Nuvio is back from the backup, with its add-on" || bad "Nuvio isn't back from the backup"
  leave_nuvio
}

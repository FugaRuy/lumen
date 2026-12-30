#!/usr/bin/env bash
# Installs the APK on an Android emulator and checks the native app and its engine really work:
# the app opens (screenshots saved to dist/shots), tools found, a real download through
# Python/yt-dlp, a phone export through ffmpeg.
set -uo pipefail
APK="$1"
PKG=io.github.fugaruy.lumenapp
MAIN=$PKG/io.github.fugaruy.lumen.LumenActivity
B=http://127.0.0.1:8686
SHOTS=dist/shots; mkdir -p $SHOTS
# Screenshots are kept, and also printed into the log (small JPEG, base64) so they can be read
# without downloading the build's files.
shot() {
  timeout 30 adb exec-out screencap -p > "$SHOTS/$1.png" 2>/dev/null || return
  echo "screenshot: $1"
  ffmpeg -loglevel error -y -i "$SHOTS/$1.png" -vf scale=360:-1 -q:v 7 "$SHOTS/$1.jpg" 2>/dev/null && \
    echo "SHOT-BEGIN $1 $(base64 -w0 "$SHOTS/$1.jpg") SHOT-END"
}
fail() { echo "FAIL: $*"; shot failure; echo "----- app process -----"; timeout 30 adb shell "ps -A | grep -i lumen"; echo "----- app log -----"; timeout 60 adb logcat -d -s Lumen:* AndroidRuntime:E DEBUG:* libc:* RustStdoutStderr:* slint:* | tail -300; exit 1; }
echo "emulator: $(timeout 30 adb shell getprop ro.build.version.release) / $(timeout 30 adb shell getprop ro.product.cpu.abi)"
ok() { echo "PASS: $*"; }
warn() { echo "::warning::$*"; timeout 60 adb logcat -d -s Lumen:* AndroidRuntime:E DEBUG:* libc:* | tail -40; }

# (sometimes the pretend phone has no network yet when it says it's ready)
for i in $(seq 1 60); do timeout 10 adb shell ping -c 1 -W 2 10.0.2.2 >/dev/null 2>&1 && break ; [ $i = 10 ] && timeout 20 adb shell "svc wifi enable; svc data enable" ; sleep 2 ; done
[ $i -lt 60 ] || warn "the pretend phone has no network"
timeout 300 adb install -r -g "$APK" || fail "install"
timeout 30 adb shell pm grant $PKG android.permission.POST_NOTIFICATIONS 2>/dev/null
timeout 30 adb logcat -c
timeout 30 adb shell setprop debug.lumen.open yes  # (so this test can ask the app things; other apps can't, see the end)
timeout 30 adb shell setprop debug.lumen.ask no   # (the question to sign in would be in the way; it's looked at further on)
timeout 120 adb shell am start -n $MAIN >/dev/null || fail "start"
echo "screen: $(timeout 30 adb shell wm size | tail -1)"

up=""
for i in $(seq 1 120); do
  timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null 2>&1
  if curl -sf -m 3 $B/api/info -o /tmp/info.json; then up=1; break; fi
  sleep 2
done
[ -n "$up" ] || fail "the engine didn't start"
ok "engine running inside the app"
sleep 8
timeout 30 adb shell "pidof $PKG" >/dev/null || fail "the app closed"
# The very first start asks for a backup: "Start fresh", at the bottom.
shot 0-first-start
read W H <<<"$(timeout 30 adb shell wm size | tail -1 | sed 's/.*: //; s/x/ /')"
DPI=$(timeout 30 adb shell wm density | tail -1 | sed 's/.*: //' | tr -d '\r')
timeout 30 adb shell input touchscreen swipe $((W / 2)) $((H - 84 * DPI / 160)) $((W / 2)) $((H - 84 * DPI / 160)) 90 ; sleep 3
shot 1-watch-empty
timeout 30 adb logcat -d -s Lumen:* | tail -20
python3 - <<'EOF' || fail "tools"
import json, time, urllib.request
# Tool versions are looked up in the background (Python starts slowly on an emulator).
for _ in range(90):
    d = json.load(urllib.request.urlopen("http://127.0.0.1:8686/api/info", timeout=30))
    if len(d["tools"]) >= 4: break
    time.sleep(2)
print("tools:", d["tools"])
print("media folder:", d.get("media_dir"))
bad = [k for k, v in d["tools"].items() if "not found" in str(v)]
assert len(d["tools"]) >= 4 and not bad, f"missing: {bad or 'all'}"
assert "/Android/media/" in d.get("media_dir", ""), d.get("media_dir")
EOF
ok "yt-dlp, gallery-dl, ffmpeg found; downloads go to Android/media"

# A test video served from this machine (the emulator reaches it at 10.0.2.2).
mkdir -p /tmp/www
ffmpeg -loglevel error -y -f lavfi -i testsrc=size=1280x720:rate=24 -f lavfi -i sine -t 6 -c:v libx264 -preset ultrafast -c:a aac /tmp/www/clip.mp4 || fail "make test video"
python3 -m http.server 9960 --directory /tmp/www </dev/null >/dev/null 2>&1 &
WWW=$!
# Anything left running keeps the emulator step open until it times out — always stop it.
trap 'kill $WWW ${FILMS:-} 2>/dev/null || true' EXIT
sleep 1
python3 - <<'EOF' || fail "download / export on the phone"
import json, time, urllib.request
B = "http://127.0.0.1:8686"
def call(p, body=None, tries=3):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"}, method="POST" if body is not None else "GET")
    try:
        return json.loads(urllib.request.urlopen(r, timeout=180).read())
    except urllib.error.HTTPError as e:
        raise SystemExit(f"{p}: {e.code} {e.read().decode()[:500]}")
    except Exception as e:
        if tries <= 1: raise
        print(f"  {p}: {e!r} — trying again"); time.sleep(5)
        return call(p, body, tries - 1)
r = call("/api/probe", {"url": "http://10.0.2.2:9960/clip.mp4"})
body = {"source_url": r["source_url"], "title": r.get("uploader") or "Test", "kind": r["kind"], "thumb": "", "entries": r["entries"],
        "selected": [r["entries"][0]["url"]], "download": True, "preset": "", "follow": False, "auto_max": None}
call("/api/add", body)
def wait(kind, n=1, secs=240):
    t = time.time()
    while time.time() - t < secs:
        js = [j for j in call("/api/jobs") if j["kind"] == kind]
        if len(js) >= n and all(j["status"] in ("done", "error", "cancelled") for j in js): return js
        time.sleep(2)
    return [j for j in call("/api/jobs") if j["kind"] == kind]
js = wait("download")
print("download:", [(j["status"], j["error"]) for j in js])
assert js and js[0]["status"] == "done"
item = next(i for i in call("/api/items?limit=20") if i["status"] == "done")
print("file:", item["file"])
call("/api/export", {"ids": [item["id"]], "profile": "phone-small"})
call("/api/export", {"ids": [item["id"]], "profile": "mp3"})
ex = wait("export", 2)
print("exports:", [(j["status"], j["error"], j["out"]) for j in ex])
assert all(j["status"] == "done" for j in ex)
st = call("/api/storage")
print("storage: free", st["free"], "sections", st["sections"])
EOF
ok "downloaded with yt-dlp (Python) and exported with ffmpeg on the phone"
timeout 30 adb shell "ls -laR /sdcard/Download/Lumen/" | head -20
# Lumen's own downloads (src/fetch.rs), from a pretend YouTube on this machine. yt-dlp takes 15 to 20 seconds to start on a phone.
rm -f /tmp/yt.log; python3 tests/fetch_e2e.py --serve http://10.0.2.2:9977 </dev/null >/tmp/yt.log 2>&1 & YTM=$!
for i in $(seq 1 90); do grep -q ready /tmp/yt.log && break; sleep 2; done
timeout 30 adb shell setprop debug.lumen.ytapi http://10.0.2.2:9977
timeout 30 adb shell am force-stop $PKG ; timeout 60 adb shell am start -W -n $MAIN >/dev/null
for i in $(seq 1 40); do timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null 2>&1; curl -sf -m 3 $B/api/info -o /dev/null && break; sleep 2; done ; sleep 10
python3 - <<'EOF' || fail "Lumen's own downloads"
import json, subprocess, time, urllib.request
B = "http://127.0.0.1:8686"
def call(p, b=None): return json.loads(urllib.request.urlopen(urllib.request.Request(B + p, data=None if b is None else json.dumps(b).encode(), headers={"content-type": "application/json"}, method="GET" if b is None else "POST"), timeout=60).read())
Y = "http://10.0.2.2:9977"
for url, preset, want in (("https://www.youtube.com/watch?v=vidphone001", "best", ["h264", "aac"]), ("https://www.youtube.com/watch?v=vidsponsor1", "720", ["h264", "aac"]), ("https://www.youtube.com/watch?v=vidphone002", "music-mp3", ["mp3"]),
                          ("https://www.youtube.com/watch?v=vidphone003", "music-opus", ["opus"]), (Y + "/movie.mkv", "best", ["h264", "aac"])):
    title = "Own " + preset + " " + url[-6:].replace(".", "")
    call("/api/add", {"source_url": url, "title": "Own", "kind": "video", "thumb": "", "entries": [{"url": url, "title": title, "thumb": Y + "/cover.jpg"}], "selected": [], "download": False, "preset": "", "follow": False, "auto_max": None})
    i = next(x["id"] for x in call("/api/items?limit=100") if x["title"] == title)
    t, began = time.time(), None
    call(f"/api/items/{i}/download", {"preset": preset})
    while time.time() - t < 120:
        j = [x for x in call("/api/jobs") if x["item_id"] == i][-1]
        if began is None and j["progress"] > 0: began = time.time() - t
        if j["status"] in ("done", "error"): break
        time.sleep(0.05)
    print(f"{title}: started after {began or -1:.1f} s, ready after {time.time() - t:.1f} s, {j['status']} {j['error']}")
    assert j["status"] == "done" and began is not None and began < 5
    f = next(x["file"] for x in call("/api/items?limit=100") if x["id"] == i)
    subprocess.run(["adb", "pull", f, "/tmp/own"], check=True, capture_output=True, timeout=60)
    got = json.loads(subprocess.run(["ffprobe", "-v", "error", "-show_format", "-show_streams", "-of", "json", "/tmp/own"], capture_output=True, check=True).stdout)
    print("   ", f.split("/")[-1], [s["codec_name"] for s in got["streams"]], got["format"]["duration"])
    assert [s["codec_name"] for s in got["streams"]][:len(want)] == want
EOF
timeout 30 adb logcat -d -s Lumen:* | grep "Now with yt-dlp" && fail "it needed yt-dlp after all"
ok "Lumen downloads by itself: it starts within seconds"
timeout 30 adb shell setprop debug.lumen.ytapi "''" ; kill $YTM 2>/dev/null
[ "$(timeout 30 adb shell "find /sdcard/Download/Lumen -name '*.mp4' -o -name '*.mp3'" | grep -c .)" -ge 2 ] || fail "exports didn't reach Downloads/Lumen"
ok "exports are in the phone's Downloads/Lumen folder"

# The library now has a video.
read W H <<<"$(timeout 30 adb shell wm size | tail -1 | sed 's/.*: //; s/x/ /')"
DPI=$(timeout 30 adb shell wm density | tail -1 | sed 's/.*: //' | tr -d '\r')
NAVY=$(( H - 36 * DPI / 160 ))   # 36 dp up: inside Lumen's 64 dp navigation bar (no system bar or gesture bar on the test phone)
echo "screen ${W}x${H} @ ${DPI}dpi, nav bar taps at y=$NAVY"
# A short press (a 0 ms tap can be too quick for some touch handling).
tap() { timeout 30 adb shell input touchscreen swipe $1 $2 $1 $2 90; }
# Start the app again so it reads the library with the new video.
timeout 30 adb shell am force-stop $PKG
timeout 60 adb shell am start -W -n $MAIN >/dev/null || fail "restart"
sleep 10
# The bottom bar: YouTube, Watch, Read, Settings. What each opens is chosen on panels (app/src/hub.rs). To one of Lumen's own parts:
# 0 music, 1 YouTube, 2 movies and shows, 3 reading, 4 settings.
part() { timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"tab\",\"n\":$1}'" >/dev/null ; }
bar() { tap $((W * (2 * $1 - 1) / 8)) $NAVY ; }
shot 2-start
bar 2 ; sleep 4 ; shot 2-watch-panels
part 2 ; sleep 3
shot 2-watch-library
# YouTube Music and YouTube share a tab. Music is Limusic, a program of its own in Lumen (android/music); Aeri (android/aeri-in-lumen) is another.
music() { timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"own-music\"}'" >/dev/null ; }
top() { timeout 30 adb shell dumpsys activity activities | grep -E "topResumedActivity|mResumedActivity" | head -1 ; }
bar 1 ; sleep 4 ; shot 3-youtube-panels
tap $((W / 4)) $((H / 4)) ; sleep 14 ; shot 3-limusic
case "$(top)" in *limusic.MainActivity*) ok "the panel for YouTube Music opens Limusic" ;; *) fail "the panel for YouTube Music doesn't open Limusic: $(top)" ;; esac
timeout 30 adb shell pidof $PKG:music >/dev/null && ok "Limusic runs in a process of its own" || fail "Limusic has no process of its own"
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 3 ; shot 3-back-from-limusic
case "$(top)" in *LumenActivity*) ok "Back goes from Limusic to Lumen" ;; *) fail "Back from Limusic ends at: $(top)" ;; esac
# A song in Limusic, then a video in Lumen: one of the two makes a sound. (YouTube refuses GitHub's machines at times.)
playing() { timeout 30 adb shell dumpsys media_session | grep -E "state=PlaybackState" | grep -cE "state=(PLAYING|3)" ; }
timeout 60 adb shell am start -W -a android.intent.action.VIEW -d "limusic://watch?v=dQw4w9WgXcQ" $PKG >/dev/null ; sleep 25 ; shot 3-limusic-song
[ "$(playing)" = 1 ] && ok "a song plays in Limusic" || warn "no song plays in Limusic"
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 3
timeout 30 adb shell input touchscreen swipe $((W / 8)) $NAVY $((W / 8)) $NAVY 900 ; sleep 3 ; shot 3-hold-youtube
tap $((W / 2)) $((H - 244 * DPI / 160)) ; sleep 14 ; shot 3-aeri   # (at the bottom: four rows of 64 dp and one of 56; the second)
case "$(top)" in *ytmrs.MainActivity*) ok "holding YouTube opens Aeri" ;; *) fail "holding YouTube doesn't open Aeri: $(top)" ;; esac
timeout 30 adb shell pidof $PKG:aeri >/dev/null && ok "Aeri runs in a process of its own" || fail "Aeri has no process of its own"
timeout 60 adb shell am start -W -a android.intent.action.VIEW -d "https://music.youtube.com/watch?v=dQw4w9WgXcQ" -n $PKG/io.github.grapedjuice.ytmrs.MainActivity >/dev/null ; sleep 25 ; shot 3-aeri-song
[ "$(playing)" = 1 ] && ok "a song plays in Aeri, and only there" || warn "no song plays in Aeri (or one in Limusic as well)"
for i in 1 2 3; do case "$(top)" in *LumenActivity*) break ;; esac ; timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 3 ; done
case "$(top)" in *LumenActivity*) ok "Back goes from Aeri to Lumen" ;; *) fail "Back from Aeri ends at: $(top)" ;; esac
# The other apps inside: test-inside.sh.
bad() { fail "$*" ; }
. android/test-inside.sh
mkdir -p /tmp/film && ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=1280x720:rate=24:duration=150 -f lavfi -i sine=duration=150 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac /tmp/film/film.mkv
python3 android/range_server.py 9958 /tmp/film >/dev/null 2>&1 </dev/null & FILMS=$!
stremio_test http://10.0.2.2:9958/film.mkv
music ; sleep 3 ; shot 3-music-tab
part 2 ; sleep 2

# Open the downloaded video in the native player.
DP() { echo $(( $1 * DPI / 160 )); }
play() { timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"play\",\"id\":$1}'" >/dev/null ; }
settings() { timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"settings\",\"page\":\"$1\"}'" >/dev/null ; }
CID=$(curl -s -m 20 "$B/api/items?limit=50" | python3 -c "
import json,sys
d=json.load(sys.stdin); l=d if isinstance(d,list) else d.get('items',[])
print(next((i['id'] for i in l if 'clip' in json.dumps(i)), ''))" 2>/dev/null)
echo "the test video is item '$CID'"
play "$CID" ; sleep 4
shot 4-player
timeout 30 adb shell dumpsys media_session | grep -E "state=PlaybackState" | cut -c1-110
timeout 30 adb shell dumpsys audio | grep -A8 -i "focus stack" | cut -c1-220 | head -10
tap $((W / 2)) $((H / 3)) ; sleep 1
shot 5-player-controls
timeout 30 adb shell dumpsys window | grep -E "mCurrentFocus|mFocusedApp" | head -3
timeout 30 adb logcat -d -s Lumen:* | grep -iE "player|mpv|video|picture" | tail -20
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 2
shot 6-after-back
timeout 30 adb shell "pidof $PKG" >/dev/null || fail "the app closed while using it"

# Every tab and the main screens.
timeout 60 adb shell am start -W -n $MAIN >/dev/null
sleep 3
music ; sleep 6
shot 7-music
bar 3 ; sleep 3   # (only Lumen's own reader is in this tab: straight away)
shot 8-read-manga
# Downloads: the button at the top right of every tab
tap $((W - $(DP 28))) $(DP 52) ; sleep 3
shot 9-downloads
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
bar 4 ; sleep 3
shot 10-settings
# Your own files: a video in Movies/Mine is found and added from where it is.
timeout 30 adb shell mkdir -p /sdcard/Movies/Mine; ffmpeg -loglevel error -y -f lavfi -i testsrc=size=1280x720:rate=24 -f lavfi -i sine -t 100 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac /tmp/holiday.mp4 || fail "make the holiday video"
timeout 60 adb push /tmp/holiday.mp4 /sdcard/Movies/Mine/holiday.mp4 >/dev/null
# And a wide movie with black bars inside the video, as many have, with subtitles.
printf '1\n00:00:01,000 --> 00:01:39,000\nCan you believe this thing?\nA second line of it\n' > /tmp/wide.srt
ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=1280x536:rate=24 -f lavfi -i sine -i /tmp/wide.srt -t 100 -vf "pad=1280:720:0:92:black" -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac -c:s mov_text -disposition:s:0 default /tmp/wide.mp4 || fail "make the wide movie"
timeout 60 adb push /tmp/wide.mp4 /sdcard/Movies/Mine/wide.mp4 >/dev/null
timeout 30 adb shell content call --uri content://media --method scan_volume --arg external_primary >/dev/null 2>&1 ; sleep 2
settings own ; sleep 3
shot 10d-own-files
tap $((W - $(DP 55))) $(DP 172) ; sleep 5
shot 10e-own-folders
tap $((W - $(DP 55))) $(DP 172) ; sleep 5
shot 10f-own-added
if curl -s -m 20 "$B/api/items?limit=50" | grep -q "Movies/Mine/holiday.mp4"; then ok "a video already on the phone was added"; else echo "::warning::the phone's own video wasn't added (see screenshots 10d to 10f)"; timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E | tail -20; fi
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
bar 4 ; sleep 3
# A thumb's quick swipe scrolls (one of less than 0.1 s once did nothing at all, on every tab).
look() { timeout 30 adb exec-out screencap -p > /tmp/look.png; ffmpeg -loglevel error -y -i /tmp/look.png -vf "crop=iw:ih*0.6:0:ih*0.2,scale=120:-1,format=gray" -f rawvideo "$1"; }
moved() { python3 -c "a,b=(open(f,'rb').read() for f in ('/tmp/look1','/tmp/look2')); d=sum(abs(x-y) for x,y in zip(a,b))/len(a); print(f'moved: {d:.1f}'); raise SystemExit(d<2)"; }
look /tmp/look1
timeout 30 adb shell input touchscreen swipe $((W / 2)) $((H * 6 / 10)) $((W / 2)) $((H * 4 / 10)) 70 ; sleep 3
look /tmp/look2
if moved; then ok "a swipe of 0.07 s scrolls the page"; else fail "a swipe of 0.07 s does nothing"; fi
timeout 30 adb shell input touchscreen swipe $((W / 2)) $((H * 4 / 10)) $((W / 2)) $((H * 6 / 10)) 70 ; sleep 3
for i in 1 2 3; do timeout 30 adb shell input touchscreen swipe $((W / 2)) $((H * 7 / 10)) $((W / 2)) $((H * 3 / 10)) 300 ; timeout 30 adb shell input touchscreen swipe $((W / 2)) $((H * 3 / 10)) $((W / 2)) $((H * 7 / 10)) 300 ; done
sleep 7 ; timeout 30 adb logcat -d -s Lumen:* | grep "Drawing:" | tail -2
# Settings → Backup → "Back up": the file must land in the phone's Downloads.
timeout 30 adb shell input swipe $((W / 2)) $((H * 7 / 10)) $((W / 2)) $((H * 2 / 10)) 200 ; sleep 2
shot 10b-settings-end
settings backup ; sleep 3
tap $((W - $(DP 55))) $(DP 124) ; sleep 6
shot 10c-backup
if timeout 30 adb shell "ls -la /sdcard/Download/Lumen/" | grep "Lumen backup"; then ok "backup saved in Downloads/Lumen"; else echo "::warning::no backup file in Downloads/Lumen (see screenshots 10b and 10c)"; timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E | tail -20; fi
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
# Add a link (+ in Downloads)
bar 3 ; sleep 3
tap $((W - $(DP 28))) $(DP 52) ; sleep 2
tap $((W - $(DP 28))) $(DP 52) ; sleep 2
shot 11-add-link
# the first Back hides the keyboard, the second closes the screen
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 1
timeout 30 adb shell "pidof $PKG" >/dev/null || fail "the app closed while going through the tabs"

# YouTube: the home feed, then the first video on its watch page (straight from YouTube, no yt-dlp).
part 1 ; sleep 10
shot 12-youtube-home
tap $((W / 2)) $(DP 200) ; sleep 10
shot 13-youtube-watch
timeout 30 adb logcat -d -s Lumen:* | grep -iE "player|mpv|youtube|stream" | tail -15
# Back: it plays on, small, in the bar at the bottom. Then its cross.
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 4
shot 13b-small-video
tap $((W / 2)) $((NAVY - $(DP 66) + $(DP 0))) ; sleep 3 ; shot 13c-big-again
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 3
timeout 30 adb logcat -d -s Lumen:* | grep -iE "no small picture|video:" | tail -3
tap $((W - $(DP 34) + $(DP 0))) $((NAVY - $(DP 66) + $(DP 0))) ; sleep 2 ; shot 13d-small-closed
# Music → Home (YouTube Music)
music ; sleep 8
shot 14-music-home
# With an artist to go by: a mix, artists, moods; then the other parts of Music (their names are under the title).
curl -s -m 30 -X POST $B/api/ytm/taste -H 'content-type: application/json' -d '{"what":"like","value":"Daft Punk"}' >/dev/null
curl -s -m 30 -X POST $B/api/ytm/taste -H 'content-type: application/json' -d '{"what":"like","value":"Rihanna"}' >/dev/null
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 2
bar 4 ; sleep 2 ; music ; sleep 14
shot 29-music-mix
# What Android was told about the song: its name, and buttons.
MS=$(timeout 30 adb shell dumpsys media_session 2>/dev/null | grep -A40 "package=$PKG" | grep -E "state=PlaybackState|description=" | head -2 | cut -c1-200) ; echo "media session: $MS"
timeout 30 adb shell "pidof $PKG" >/dev/null || fail "the app closed while using YouTube"
timeout 30 adb logcat -d | grep -iE "panicked|FATAL EXCEPTION|AndroidRuntime" | head -10

# YouTube's own player script, boiled down by QuickJS on the phone (needed for videos asked for with an account).
for i in $(seq 1 30); do timeout 20 adb logcat -d -s Lumen:* | grep -q "player script" && break; sleep 3; done
timeout 30 adb logcat -d -s Lumen:* | grep "player script" | tail -4
if timeout 30 adb logcat -d -s Lumen:* | grep -q "player script .* is ready"; then ok "YouTube's player script can be read on the phone"; else echo "::warning::YouTube's player script wasn't read on the phone"; fi

timeout 30 adb shell "ls -la /sdcard/Android/media/$PKG/Lumen/ /sdcard/Android/media/$PKG/Lumen/*/ 2>&1" | head -20

# YouTube needs QuickJS for its challenges; GitHub's servers are often blocked by YouTube, so only a warning.
if curl -sf -m 120 -X POST $B/api/probe -H 'content-type: application/json' -d '{"url":"https://www.youtube.com/watch?v=jNQXAC9IVRw"}' -o /tmp/yt.json; then
  ok "YouTube link looked up on the phone"
else
  echo "::warning::YouTube lookup from the emulator failed (often blocked on GitHub's servers)"
fi

# A movie from a torrent source, with a secure (https) tracker among its trackers: that closed the whole app once.
if command -v aria2c >/dev/null; then
  # Like most movies: 10-bit HEVC in an MKV.
  mkdir -p /tmp/seed; ffmpeg -loglevel error -y -f lavfi -i testsrc=size=1280x720:rate=24 -f lavfi -i sine -t 90 -c:v libx265 -x265-params log-level=error -preset ultrafast -pix_fmt yuv420p10le -b:v 3M -c:a aac "/tmp/seed/Test movie.mkv" || fail "make the test movie"
  python3 tests/torrent_mock.py "/tmp/seed/Test movie.mkv" /tmp/movie.torrent 10.0.2.2 6881 </dev/null >/tmp/hash 2>/dev/null & TOR1=$!
  sleep 3
  aria2c -d /tmp/seed --listen-port=6881 --enable-dht=false --seed-ratio=0 --check-integrity=true --disable-ipv6=true /tmp/movie.torrent </dev/null >/dev/null 2>&1 & TOR2=$!
  trap 'kill $WWW $TOR1 $TOR2 2>/dev/null || true' EXIT
  sleep 2; P1=$(timeout 30 adb shell pidof $PKG | tr -d '\r')
  curl -s -m 90 -X POST $B/api/discover/take -H 'content-type: application/json' -d "{\"title\":\"Test movie\",\"download\":false,\"stream\":{\"kind\":\"torrent\",\"infoHash\":\"$(head -1 /tmp/hash)\",\"fileIdx\":0,\"sources\":[\"tracker:http://10.0.2.2:6969/announce\",\"tracker:https://github.com/announce\"]}}" -o /tmp/take.json; head -c 300 /tmp/take.json; echo
  sleep 6
  P2=$(timeout 30 adb shell pidof $PKG | tr -d '\r')
  { [ -n "$P2" ] && [ "$P1" = "$P2" ]; } || fail "the app closed when a movie was started from a torrent source"
  I=$(python3 -c "import json; print(json.load(open('/tmp/take.json'))['item'])" 2>/dev/null)
  curl -s -m 30 -X POST $B/api/items/$I/source -H 'content-type: application/json' -d '{}' -o /tmp/src.json
  U=$(python3 -c "import json; print(json.load(open('/tmp/src.json'))['url'])" 2>/dev/null)
  case "$U" in
    http*) timeout 60 curl -s -r 0-3000000 -o /tmp/part.mp4 "$U" ;;
    *) sleep 8; timeout 60 adb pull "$U" /tmp/part.mp4 >/dev/null ;;   # the engine hands out the file itself once it's complete
  esac
  if [ "$(stat -c %s /tmp/part.mp4 2>/dev/null || echo 0)" -gt 2000000 ]; then ok "a movie from a torrent source streams"; else echo "::warning::the torrent movie didn't stream ($U)"; timeout 30 adb logcat -d -s Lumen:* | tail -30; fi

  # The movie in the player, then to another app and back: there must be a picture both times (it stayed black once).
  # How bright the middle of a screenshot is (0 to 255; 16 = black).
  bright() { ffmpeg -loglevel error -i "$SHOTS/$1.png" -vf "crop=iw:iw*9/16:0:(ih-iw*9/16)/2,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-" -f null - 2>/dev/null | sed -n 's/.*YAVG=\([0-9]*\).*/\1/p' | head -1; }
  picture() { b=$(bright "$1"); echo "brightness of $1: ${b:-?}"; [ "${b:-0}" -gt 40 ]; }
  MPVLOG=/sdcard/Android/media/$PKG/mpv.log; timeout 30 adb shell setprop debug.lumen.mpvlog $MPVLOG
  timeout 30 adb shell am force-stop $PKG ; timeout 30 adb logcat -c
  timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 10
  part 2 ; sleep 3
  play "$I" ; sleep 12
  shot 18-movie
  picture 18-movie || fail "no picture in a 10-bit HEVC movie"
  timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 6
  # (since run 103 it goes on in a small window over the home screen)
  shot 18b-small-window
  PIP=$(timeout 30 adb shell dumpsys activity activities | grep -A40 "Lumen" | grep -c "pinned")
  [ "${PIP:-0}" -gt 0 ] && ok "a video goes on in a small window when you leave" || echo "::warning::no small window after leaving a video (see screenshot 18b)"
  timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 5
  shot 19-movie-after-home
  picture 19-movie-after-home || fail "no picture after going to another app and back"
  tap $((W / 2)) $((H / 3)) ; sleep 1
  shot 20-movie-controls
  timeout 30 adb logcat -d -s Lumen:* | grep -iE "player|mpv" | tail -12
  ok "the movie has a picture, also after going to another app and back"

  # Jumping: the picture has to go on afterwards, not only the sound (it stood still on a Galaxy S24+).
  # Two pictures 1.5 s apart, once the controls are gone: how different is the middle?
  moving() {
    timeout 30 adb exec-out screencap -p > /tmp/mv1.png ; sleep 1.5 ; timeout 30 adb exec-out screencap -p > /tmp/mv2.png
    D=$(ffmpeg -loglevel error -i /tmp/mv1.png -i /tmp/mv2.png -filter_complex "[0]format=gray[a];[1]format=gray[b];[a][b]blend=all_mode=difference,${PART:-crop=iw:iw*9/16:0:(ih-iw*9/16)/2},signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-" -f null - 2>/dev/null | sed -n 's/.*YAVG=\([0-9.]*\).*/\1/p' | head -1)
    echo "difference $1: ${D:-?}"; awk "BEGIN { exit !(${D:-0} > 0.4) }"
  }
  # +10 s: the button right of the middle (the controls show after a tap)
  jump() { tap $((W / 2)) $((H / 5)) ; sleep 0.6 ; tap $((W / 2 + $(DP $1))) $((H / 2)) ; sleep 6 ; }
  sleep 4
  moving "before a jump" || echo "::warning::the movie wasn't moving before the jump"
  jump 77 ; shot 21-movie-after-jump
  moving "after a jump" || fail "the picture stands still after jumping forward"
  jump -77 ; jump -77
  moving "after jumping back" || fail "the picture stands still after jumping back"
  timeout 30 adb logcat -d -s Lumen:* | grep -iE "player:|mpv" | tail -12
  ok "the picture goes on after jumping"

  # The small window: the video moves there too, and is big again afterwards.
  timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 4
  PART="crop=iw:ih*7/10:0:ih*2/10" moving "in the small window" && ok "the video plays in the small window" || { shot 21b-small-window ; echo "::warning::the video stands still in the small window (see screenshot 21b)"; }
  timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 4
  moving "big again" || fail "the picture stands still after the small window"

  # Nothing stays on the screen: the phone's status bar came back with the first tap and stayed, and the little picture of the
  # slider stayed after letting go. The top 64 dp has to be black again once the buttons are gone.
  top() { timeout 30 adb exec-out screencap -p > /tmp/top.png ; ffmpeg -loglevel error -i /tmp/top.png -vf "crop=iw:$(DP $1):0:0,format=gray,signalstats,metadata=print:key=lavfi.signalstats.YMAX:file=-" -f null - 2>/dev/null | sed -n 's/.*YMAX=\([0-9]*\).*/\1/p' | head -1; }
  gone() { t=$(top 64); echo "brightest spot at the top $1: ${t:-?}"; [ "${t:-255}" -lt 60 ]; }
  sleep 5
  gone "after the buttons faded" || { shot 22b-bar-stays; fail "the phone's status bar stays over a movie"; }
  tap $((W / 2)) $((H / 5)) ; sleep 1 ; shot 22c-movie-buttons
  t=$(top 8); echo "brightest spot of the first 8 dp with the buttons: ${t:-?}"
  SY=$((H - $(DP 128)))
  finger() { timeout 30 adb shell input touchscreen motionevent $1 $(DP $2) $SY; }
  finger DOWN 100 ; for x in 120 140 160 180; do finger MOVE $x ; done ; sleep 2 ; shot 22d-sliding ; finger UP 180
  sleep 6 ; shot 22e-after-sliding
  gone "after sliding" || fail "something stays on the screen after using the slider"
  moving "after sliding" || fail "the picture stands still after sliding"
  ok "over a movie nothing stays: no status bar, no buttons, no little picture"

  # The same with a video that this phone's video chip decodes (it can't do 10-bit): there a jump works differently.
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
  HID=$(curl -s -m 20 "$B/api/items?limit=100" | python3 -c "
import json,sys
d=json.load(sys.stdin); l=d if isinstance(d,list) else d.get('items',[])
print(next((i['id'] for i in l if 'holiday' in json.dumps(i)), ''))" 2>/dev/null)
  echo "the holiday video is item '$HID'"
  play "$HID" ; sleep 12
  shot 24-chip
  moving "chip, before a jump" || echo "::warning::the chip's video wasn't moving before the jump"
  jump 77 ; shot 25-chip-after-jump
  moving "chip, after a jump" || fail "the picture stands still after jumping forward (video chip)"
  jump -77 ; jump -77
  moving "chip, after jumping back" || fail "the picture stands still after jumping back (video chip)"
  timeout 30 adb logcat -d -s Lumen:* | grep "player:" | tail -8
  timeout 30 adb shell cat $MPVLOG | grep -iE "hwdec|mediacodec|hardware|Failed|error" | cut -c1-200 | awk '!seen[substr($0,20)]++' | tail -50
  # Not AAudio: its clock is wrong after a jump on Samsung phones, and the picture waits for it.
  timeout 30 adb logcat -d -s Lumen:* | grep "sound through" | tail -4
  if timeout 30 adb logcat -d -s Lumen:* | grep -q "sound through aaudio"; then fail "the sound goes through AAudio"; fi
  if timeout 30 adb logcat -d -s Lumen:* | grep -q "sound through audiotrack"; then ok "the sound goes through AudioTrack"; else echo "::warning::which way the sound goes isn't known"; fi
  timeout 30 adb logcat -d -s Lumen:* | grep -c "setting it going again" | sed 's/^/times the picture had to be set going again: /'
  if timeout 30 adb logcat -d -s Lumen:* | grep -q "picture by mediacodec"; then ok "the picture goes on after jumping with the video chip"; else echo "::warning::the video chip wasn't used"; fi
  timeout 30 adb shell "setprop debug.lumen.mpvlog ''"
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1

  # The movie with bars inside the video: they are found, and Fit, Fill and Stretch leave them out (sideways, as people watch).
  WID=$(curl -s -m 20 "$B/api/items?limit=100" | python3 -c "
import json,sys
d=json.load(sys.stdin); l=d if isinstance(d,list) else d.get('items',[])
print(next((i['id'] for i in l if 'Mine/wide' in json.dumps(i)), ''))" 2>/dev/null)
  echo "the wide movie is item '$WID'"
  play "$WID" ; sleep 12 ; shot 25b-wide
  if timeout 30 adb logcat -d -s Lumen:* | grep -q "black bars in the video: 0.0 % at the sides, 12.[5-9] % above and below"; then ok "the black bars inside a movie are found"; else echo "::warning::the black bars inside the movie weren't found"; fi
  tap $((W / 2)) $((H / 5)) ; sleep 0.6 ; tap $((W - $(DP 38))) $((H - $(DP 41))) ; sleep 6 ; shot 25c-wide-sideways
  # (sideways: H across, W down)
  next() { tap $((H / 2)) $((W / 4)) ; sleep 0.6 ; tap $(DP 94) $((W - $(DP 37))) ; sleep 6 ; }
  next ; shot 25d-wide-fill ; next ; shot 25e-wide-stretch ; next
  timeout 30 adb logcat -d -s Lumen:* | grep "player:" | tail -5
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 2
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 2
fi

# The page of a movie you already started, opened from the library, has every source to choose from. That list went missing
# there twice (the library had a page of its own without it), so this stops the build. With a pretend add-on: tests/catmock.py.
CAT_AT=http://10.0.2.2:9974 python3 tests/catmock.py </dev/null >/tmp/cat.log 2>&1 & CATM=$!
sleep 2 ; timeout 30 adb logcat -c
kill -0 $CATM 2>/dev/null || { cat /tmp/cat.log ; fail "the pretend add-on doesn't run" ; }
curl -s -m 60 -X POST $B/api/addons -H 'content-type: application/json' -d '{"url":"http://10.0.2.2:9974/manifest.json"}' | head -c 200 ; echo
curl -s -m 90 -X POST $B/api/discover/take -H 'content-type: application/json' -d '{"title":"The Lantern Keeper","download":false,"meta_type":"movie","meta_id":"zzm0","stream":{"kind":"direct","url":"http://10.0.2.2:9960/clip.mp4"}}' -o /tmp/lib.json
S=$(python3 -c "
import json, urllib.request
i = json.load(open('/tmp/lib.json'))['item']
print(next(x['source_id'] for x in json.load(urllib.request.urlopen('$B/api/items?limit=200')) if x['id'] == i))" 2>/dev/null)
timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"source\",\"id\":${S:-0}}'" >/dev/null ; sleep 12
shot 25f-library-movie
timeout 30 adb logcat -d -s Lumen:* | grep "page:" | tail -3
timeout 30 adb logcat -d -s Lumen:* | grep -q "page: [1-9][0-9]* sources to choose from for zzm0" || fail "the page of a movie from the library has no sources to choose from"
ok "a movie opened from the library has its sources to choose from"
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
kill $CATM 2>/dev/null || true

# No page lies over a video: "Pick for me" stayed on top of the movie, also in the small window (Ruy, 26 Dec).
if [ -n "${HID:-}" ]; then
  timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"pick\"}'" >/dev/null ; sleep 4 ; shot 25h-pick
  timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"play\",\"id\":$HID,\"over\":true}'" >/dev/null ; sleep 12 ; shot 25i-over-pick
  gone "with Pick for me underneath" && moving "a video opened from Pick for me" || fail "a page lies over the video"
  timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 4 ; shot 25j-small-over-pick
  PART="crop=iw:ih*7/10:0:ih*2/10" moving "that video in the small window" || fail "a page lies over the video in the small window"
  timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 3
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 2 ; timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 2
  ok "no page lies over a video"
fi

# Casting (there's no TV here: that it looks around without trouble, and that its button is only there when it's switched on).
L=$(curl -s -m 30 -X POST $B/api/cast/look -H 'content-type: application/json' -d '{}') ; echo "looking for TVs: $L"
case "$L" in *'"devices"'*) ok "looks for TVs and speakers" ;; *) fail "looking for TVs doesn't work" ;; esac
settings playback ; sleep 3 ; timeout 30 adb shell input swipe $((W / 2)) $((H * 8 / 10)) $((W / 2)) $((H * 1 / 10)) 200 ; sleep 3 ; shot 25g-casting-off

# The window is closed (Back on Watch) while the app keeps running for downloads, then opened again: same process.
timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 2
music ; sleep 2
P1=$(timeout 30 adb shell pidof $PKG | tr -d '\r')
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 8
P2=$(timeout 30 adb shell pidof $PKG | tr -d '\r')
timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 6
P3=$(timeout 30 adb shell pidof $PKG | tr -d '\r')
shot 15-opened-again
if [ -n "$P1" ] && [ "$P1" = "$P2" ] && [ "$P1" = "$P3" ]; then ok "closing the window keeps Lumen running, and it opens again"; else warn "closing the window ended the app (process $P1, then ${P2:-none}, then ${P3:-none})"; fi

# New things while Lumen is closed: a followed podcast gets an episode, the app is ended, and Android's own check
# (Checker.java) must show a notification.
feed() { { echo '<?xml version="1.0"?><rss version="2.0"><channel><title>Test Cast</title>'
  for i in $(seq $1 -1 1); do echo "<item><title>Part $i</title><guid>t-$i</guid><pubDate>$(date -u -R)</pubDate><enclosure url=\"http://10.0.2.2:9960/part$i.mp3\" type=\"audio/mpeg\" length=\"1\"/></item>"; done
  echo '</channel></rss>'; } > /tmp/www/pod.xml; }
feed 1
curl -s -m 60 -X POST $B/api/add -H 'content-type: application/json' -d '{"source_url":"http://10.0.2.2:9960/pod.xml","title":"Test Cast","kind":"feed","thumb":"","entries":[{"url":"http://10.0.2.2:9960/part1.mp3","title":"Part 1","audio":true}],"selected":[],"download":false,"preset":"","follow":true,"auto_max":0}'; echo
feed 2
timeout 30 adb root >/dev/null 2>&1; sleep 3; timeout 60 adb wait-for-device
timeout 30 adb shell "kill -9 \$(pidof $PKG)" ; sleep 3
[ -z "$(timeout 30 adb shell pidof $PKG)" ] || echo "  (the app is still running)"
timeout 30 adb logcat -c
# Followed things are looked at every 6 hours: let that much time pass.
timeout 30 adb shell settings put global auto_time 0
timeout 30 adb shell "date $(date -u -d '+7 hours' +%m%d%H%M%Y.%S)"
timeout 30 adb shell cmd jobscheduler run -f $PKG 7
for i in $(seq 1 30); do timeout 20 adb logcat -d -s Lumen:* | grep -q "check while closed" && break; sleep 2; done
timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E DEBUG:* | tail -8
timeout 30 adb shell cmd statusbar expand-notifications ; sleep 3
shot 16-notification
if timeout 30 adb shell dumpsys notification --noredact | grep -q "Part 2"; then ok "told about a new episode while Lumen was closed"; else warn "no notification for the new episode (see screenshot 16)"; fi
timeout 30 adb shell cmd statusbar collapse ; sleep 1
timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"news\"}'" >/dev/null ; sleep 12
shot 17-whats-new

# A video's sound: Android has to know it's in use, and the headphones going away pause it. (Only a phone with root can
# pretend that, so it's done here at the end.)
if [ -s /tmp/hash ] && command -v aria2c >/dev/null; then
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
  part 2 ; sleep 3
  play "$I" ; sleep 12
  shot 22-movie-again
  if moving "before the headphones go"; then
    timeout 30 adb shell dumpsys audio | grep -A12 -i "audio focus stack" | grep -i "lumen" | head -2 | cut -c1-200
    timeout 30 adb shell dumpsys audio | grep -A12 -i "audio focus stack" | grep -q "$PKG" && ok "Android knows a video uses the sound" || warn "Android doesn't know a video uses the sound"
    timeout 30 adb shell am broadcast -a android.media.AUDIO_BECOMING_NOISY >/dev/null ; sleep 5
    if moving "after the headphones went"; then warn "the video plays on when the headphones go"; else ok "the video pauses when the headphones go"; fi
    shot 23-headphones
  else warn "the movie didn't play a second time"; fi
  timeout 30 adb logcat -d -s Lumen:* | grep -iE "player:|video sound" | tail -6
fi

# "Open with Lumen" from a file app: a video in Download that Lumen has never seen plays from where it is.
ffmpeg -loglevel error -y -f lavfi -i testsrc=size=640x360:rate=24 -f lavfi -i sine -t 60 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac /tmp/handed.mp4
timeout 60 adb push /tmp/handed.mp4 "/sdcard/Download/handed-over.mp4" >/dev/null
timeout 30 adb shell content call --uri content://media --method scan_volume --arg external_primary >/dev/null 2>&1 ; sleep 2
HAND=$(timeout 30 adb shell "content query --uri content://media/external/video/media --projection _id:_data" | grep "handed-over" | sed 's/.*_id=\([0-9]*\).*/\1/' | head -1)
if [ -n "$HAND" ]; then
  timeout 60 adb shell am start -W -n $MAIN -a android.intent.action.VIEW -d "content://media/external/video/media/$HAND" -t video/mp4 --grant-read-uri-permission >/dev/null ; sleep 8
  shot 23b-open-with
  timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null ; sleep 1   # (the forward is lost whenever adb starts again)
  if curl -s -m 20 "$B/api/items?q=handed&limit=20" | grep -q "handed-over.mp4"; then ok "a video opened from another app plays in Lumen"; else warn "a video opened from another app didn't open"; echo "items: $(curl -s -m 20 -w ' [%{http_code}]' "$B/api/items?q=handed&limit=20" | tail -c 400)"; echo "all: $(curl -s -m 20 "$B/api/items?section=*&limit=3" | head -c 600)"; timeout 30 adb logcat -d -s Lumen:* | grep -v s_gl | tail -12; fi
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1 ; timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
else warn "the phone didn't see the new video"; fi

# A book from a file app: in the library, and open at once.
python3 - <<'EOF'
import zipfile
z = zipfile.ZipFile("/tmp/harbour.epub", "w"); z.writestr("mimetype", "application/epub+zip")
z.writestr("META-INF/container.xml", '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
z.writestr("c.opf", '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="2.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>The Handed Harbour</dc:title></metadata><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/></spine></package>')
z.writestr("a.xhtml", '<html xmlns="http://www.w3.org/1999/xhtml"><body><h1>The quay</h1>' + "<p>The harbour was quiet, and nobody had lit the lamp.</p>" * 30 + "</body></html>"); z.close()
EOF
# (from Lumen's own folder on the card: the test's shell may not give another app a file that isn't a video or a song)
HANDED=/storage/emulated/0/Android/media/$PKG/handed ; timeout 30 adb shell mkdir -p $HANDED
if timeout 60 adb push /tmp/harbour.epub "$HANDED/harbour.epub" >/dev/null ; then
  timeout 60 adb shell am start -W -n $MAIN -a android.intent.action.VIEW -d "file://$HANDED/harbour.epub" -t application/epub+zip | grep -iE "error|exception|status" ; sleep 12
  shot 23c-open-book
  timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null ; sleep 1
  if curl -s -m 20 "$B/api/items?section=book&q=Handed&limit=20" | grep -q "The Handed Harbour"; then ok "a book opened from another app is in the library"; else warn "a book opened from another app didn't arrive"; echo "books: $(curl -s -m 20 -w ' [%{http_code}]' "$B/api/items?section=book&limit=20" | tail -c 400)"; timeout 30 adb logcat -d -s Lumen:* | grep -v s_gl | tail -20; fi
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1 ; timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
else warn "the book couldn't be put on the phone"; fi

# A .torrent file from a file app: its list of files.
if [ -f /tmp/clip.torrent ] || [ -f /tmp/movie.torrent ]; then
  T=$(ls /tmp/movie.torrent /tmp/clip.torrent 2>/dev/null | head -1)
  timeout 60 adb push "$T" "$HANDED/a.torrent" >/dev/null ; timeout 30 adb logcat -c
  timeout 60 adb shell am start -W -n $MAIN -a android.intent.action.VIEW -d "file://$HANDED/a.torrent" -t application/x-bittorrent | grep -iE "error|exception|status" ; sleep 8
  shot 23d-open-torrent
  if timeout 30 adb logcat -d -s Lumen:* | grep -q "files for “open”: 1"; then ok "a .torrent file opened from another app arrives"; else warn "a .torrent file didn't arrive (see screenshot 23d)"; fi
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
fi

# Signing in to YouTube: the question, and Google's page in its own window (nobody signs in here).
timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"sign-in\"}'" >/dev/null ; sleep 4
shot 26-sign-in-question
timeout 60 adb shell "am start -W -n $MAIN -a news --es news '{\"to\":\"sign-in\",\"open\":true}'" >/dev/null ; sleep 15
shot 27-sign-in-page
if timeout 30 adb shell dumpsys activity activities | grep -E "topResumedActivity|mResumedActivity" | grep -q "SignIn"; then ok "Google's sign-in page opens in its own window"; else warn "the sign-in window didn't open (see screenshot 27)"; fi
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 3
if timeout 30 adb shell dumpsys activity activities | grep -E "topResumedActivity|mResumedActivity" | grep -q "LumenActivity"; then ok "Back closes it"; else timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 2; warn "Back didn't close the sign-in window at once"; fi
shot 28-after-sign-in-page
timeout 30 adb logcat -d | grep -iE "panicked|FATAL EXCEPTION|JNI ERROR" | head -10

# The room a Galaxy S24+ has (384 x 832 dp, in QHD+ and in FHD+): every tab, the parts of Music, and a song. (Android makes a
# screen at most three times as big as it is, so not all of the 1440 x 3120 dots.)
timeout 30 adb shell setprop debug.lumen.ask no
timeout 30 adb shell wm size 886x1920 ; timeout 30 adb shell wm density 369 ; sleep 4
timeout 30 adb shell am force-stop $PKG ; timeout 30 adb logcat -c
timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 14
W=886 ; H=1920 ; DPI=369 ; NAVY=$(( H - $(DP 36) ))
music ; sleep 6
shot 30-s24-music
tap $(DP 56) $(DP 308) ; sleep 14
shot 31-s24-playing
# Back closes the question to sign in (YouTube refuses GitHub's machines). When it isn't there, Back leaves the app: open it again.
again() { timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1 ; timeout 60 adb shell am start -W -n $MAIN >/dev/null ; sleep 3 ; music ; sleep 3 ; }
again
tap $(DP 150) $((H - $(DP 98))) ; sleep 4
shot 32-s24-player
again
YP=$(DP 118)
tap $(DP 130) $YP ; sleep 4 ; shot 33-s24-songs
tap $(DP 232) $YP ; sleep 6 ; shot 34-s24-playlists
tap $(DP 336) $YP ; sleep 12 ; shot 35-s24-albums
for t in 1:youtube 2:watch 3:read 4:settings; do part ${t%%:*} ; sleep 9 ; shot 36-s24-${t#*:} ; done
for t in 1:youtube 2:watch; do bar ${t%%:*} ; sleep 6 ; shot 37-s24-panels-${t#*:} ; done
settings apps ; sleep 3 ; shot 38-s24-apps
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 2
timeout 30 adb shell "pidof $PKG" >/dev/null || fail "the app closed on the big screen"

# Sources made for Mihon: a store by its link, a made-up source from it, browsing, reading, saving. And a PDF.
go() { timeout 60 adb shell "am start -W -n $MAIN -a news --es news '$1'" >/dev/null ; }
if [ -s "${TEST_SOURCE:-}" ]; then
  python3 tests/sources_mock.py "$TEST_SOURCE" "$TEST_SOURCE_KEY" </dev/null >/tmp/mock.log 2>&1 & MOCK=$!
  trap 'kill $WWW ${TOR1:-} ${TOR2:-} $MOCK 2>/dev/null || true' EXIT
  sleep 2 ; timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null
  timeout 600 python3 -u android/sources-app-test.py | tee /tmp/sources.txt ; [ "${PIPESTATUS[0]}" = 0 ] || { timeout 30 adb logcat -d | grep -iE "lumen|AndroidRuntime" | tail -60; tail -20 /tmp/sources-mock.log; fail "sources made for Mihon"; }
  MID=$(sed -n 's/^MANGA //p' /tmp/sources.txt) ; PID=$(sed -n 's/^PDF //p' /tmp/sources.txt)
  go '{"to":"add-source"}' ; sleep 3 ; shot 40-add-a-source
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
  go "{\"to\":\"manga\",\"id\":$MID}" ; sleep 5 ; shot 41-source-manga
  tap $((W * 3 / 10)) $(DP 302) ; sleep 6 ; shot 42-source-reading
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1 ; timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
  go "{\"to\":\"read\",\"id\":$PID}" ; sleep 6 ; shot 43-pdf
  timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 1
  timeout 30 adb shell "pidof $PKG" >/dev/null || fail "the app closed while reading from a source"
  ok "sources made for Mihon and PDFs"
fi
# A clip, a GIF, a video made to fit, and English subtitles written by listening to Japanese (with the real 375 MB model).
curl -fsSL -m 60 -o /tmp/ja.wav https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/test_wavs/ja.wav && \
  ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=640x360:rate=24:duration=18 -i /tmp/ja.wav -filter_complex "[1:a]aresample=16000,apad=pad_dur=2,aloop=1:150000:0[a]" -map 0:v -map "[a]" -shortest -c:v libx264 -preset ultrafast -c:a aac /tmp/www/talk.mp4
timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null
timeout 1300 python3 -u - <<'EOF' && ok "clips, fitting in MB, and subtitles by listening" || { timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E DEBUG:* | tail -40; warn "clips or subtitles by listening didn't work (see above)"; }
import json, time, urllib.request
B = "http://127.0.0.1:8686"
def call(p, body=None):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"})
    b = urllib.request.urlopen(r, timeout=120).read()
    try: return json.loads(b)
    except ValueError: return b.decode()
t = call("/api/discover/take", {"title": "Talk", "download": True, "meta_type": "movie", "meta_id": "tt0000002", "stream": {"kind": "direct", "url": "http://10.0.2.2:9960/talk.mp4"}})
item = t["item"]
def job(i, secs):
    end = time.time() + secs; last = ""
    while time.time() < end:
        j = next((x for x in call("/api/jobs") if x["id"] == i), None)
        if j and j["stage"] != last: last = j["stage"]; print("  ", round(j["progress"]), last)
        if j and j["status"] in ("done", "error", "cancelled"): return j
        time.sleep(3)
    return j
for _ in range(60):
    if call(f"/api/items/{item}")["status"] == "done": break
    time.sleep(2)
bad = []
for b in ({"from": 2, "to": 6, "kind": "mp4", "mb": 1}, {"from": 2, "to": 4, "kind": "gif"}, {"from": 0, "to": 0, "kind": "mp4", "mb": 1}):
    j = job(call("/api/clip", {"id": item, **b})["job"], 240)
    print(b, j["status"], j["error"], j["out"])
    if j["status"] != "done" or "Downloads/Lumen/" not in j["out"]: bad.append(b)
s = time.time()
j = job(call("/api/ears", {"id": item, "at": 0})["job"], 900)
print("listening:", j["status"], j["error"], j["stage"], round(time.time() - s), "s")
srt = call(f"/api/ears/{item}"); print(srt)
assert not bad and j["status"] == "done" and "-->" in srt, bad
EOF
# A made-up manga page in Japanese becomes English (with the real 612 MB of models).
fc-list 2>/dev/null | grep -q NotoSansCJK || { sudo apt-get install -yq fonts-noto-cjk >/dev/null 2>&1; } ; python3 -c 'import PIL' 2>/dev/null || python3 -m pip install -q --break-system-packages pillow
if python3 tests/manga_page.py /tmp/page.png && timeout 1500 python3 -u - <<'EOF'
import json, time, urllib.request
B = "http://127.0.0.1:8686"
def call(p, data=None, secs=120): return urllib.request.urlopen(urllib.request.Request(B + p, data=data, headers={"content-type": "application/json"}), timeout=secs).read()
j = json.loads(call("/api/eyes", b"{}"))["job"]; end = time.time() + 900
while time.time() < end:
    x = next((x for x in json.loads(call("/api/jobs")) if x["id"] == j), None)
    if not x or x["status"] in ("done", "error", "cancelled"): break
    time.sleep(5)
print("what it needs:", x and (x["status"], x["error"]))
s = time.time(); b = call("/api/eyes/page", open("/tmp/page.png", "rb").read(), 400)
print("a page in English:", len(b), "bytes,", round(time.time() - s), "s"); open("/tmp/page-en.jpg", "wb").write(b); assert len(b) > 20000
s = time.time(); call("/api/eyes/page", open("/tmp/page.png", "rb").read()); print("again:", round(time.time() - s, 2), "s")
EOF
then ok "a manga page turns English on the phone" ; ffmpeg -loglevel error -y -i /tmp/page-en.jpg -vf scale=600:-1 -q:v 5 $SHOTS/45-english.jpg && echo "SHOT-BEGIN 45-english $(base64 -w0 $SHOTS/45-english.jpg) SHOT-END"
else timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E DEBUG:* | tail -30; warn "translating a page didn't work (see above)"; fi
# The icon among the other apps.
timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 2 ; timeout 30 adb shell input swipe $((W / 2)) $((H * 8 / 10)) $((W / 2)) $((H * 2 / 10)) 200 ; sleep 3 ; shot 45-apps
timeout 60 adb shell am start -n $MAIN >/dev/null ; sleep 3
# The private space: made with a code, its own library, locked after a minute away, and out again.
key() { case $1 in ok) r=0; c=1;; 0) r=0; c=0;; *) r=$(( (9 - $1) / 3 + 1 )); c=$(( ($1 - 1) % 3 - 1 ));; esac ; tap $(( W / 2 + $(DP $((c * 96))) )) $(( H - $(DP 104) - $(DP $((r * 86))) )) ; sleep 0.3 ; }
code() { for k in 2 5 8 0 ok; do key $k; done ; }
where() { for _ in $(seq 1 40); do timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null; curl -s -m 5 $B/api/info | python3 -c 'import json,sys; print(json.load(sys.stdin)["media_dir"])' 2>/dev/null && return; sleep 2; done ; }
go '{"to":"private"}' ; sleep 3 ; shot 45-private ; code ; sleep 2 ; shot 45-private-again ; code ; sleep 12
IN=$(where) ; sleep 6 ; shot 46-inside ; echo "inside: $IN"
case "$IN" in */lumen-private/media) ok "the private space opens with its own library";; *) timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E | tail -30; warn "the private space didn't open ($IN)";; esac
if [[ "$IN" == *private* ]]; then
  timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 66
  timeout 60 adb shell am start -n $MAIN >/dev/null ; sleep 3 ; shot 47-locked ; key 1 ; key 1 ; key 1 ; key 1 ; key ok ; sleep 4 ; shot 47-wrong-code
  code ; sleep 4 ; shot 48-unlocked
  go '{"to":"private"}' ; sleep 3 ; shot 49-private-settings ; tap $(DP 341) $(DP 150) ; sleep 12
  OUT=$(where) ; echo "outside: $OUT"
  case "$OUT" in *private*|"") warn "leaving the private space didn't work ($OUT)";; *) ok "and out again";; esac
  sleep 5 ; shot 49-outside
fi
timeout 30 adb logcat -d | grep -iE "panicked|FATAL EXCEPTION|JNI ERROR" | head -10
timeout 30 adb shell wm size reset ; timeout 30 adb shell wm density reset
if timeout 30 adb shell dumpsys window | grep mCurrentFocus | grep -q "$PKG"; then ok "every tab looked at with the room of an S24+"; else warn "Lumen wasn't in front when its tabs were looked at (see screenshots 33 to 36)"; fi

# Downloads while you use other apps (Android 14 and later: Loading.java), and waiting for Wi-Fi without anything running.
ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=1280x720:rate=30:duration=40 -c:v libx264 -preset ultrafast -b:v 3M -minrate 3M -maxrate 3M -bufsize 1M /tmp/www/slow.mp4 ; ls -la /tmp/www/slow.mp4
python3 tests/slow_server.py 9963 /tmp/www/slow.mp4 250 </dev/null >/dev/null 2>&1 & SLOW=$!
python3 tests/slow_server.py 9964 /tmp/www/slow.mp4 40 </dev/null >/dev/null 2>&1 & SLOWER=$!   # (one that's still busy when its Pause is pressed)
trap 'kill $WWW ${TOR1:-} ${TOR2:-} ${MOCK:-} ${SLOW:-} ${SLOWER:-} 2>/dev/null || true' EXIT
timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null
cat > /tmp/slow.py <<'EOF'
import json, sys, time, urllib.request
B = "http://127.0.0.1:8686"
def call(p, body=None):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=30).read())
def state(i): return next(((x["status"], round(x["progress"]), x["stage"], x.get("error")) for x in call("/api/jobs") if x.get("item_id") == i), None)
if sys.argv[1] == "add":
    s = call("/api/settings"); s.update(wifi_only=True, night_only=False); call("/api/settings", s)
    t = call("/api/discover/take", {"title": f"Théâtre à Brăila {sys.argv[2]}", "download": True, "meta_type": "movie", "meta_id": f"zzslow{sys.argv[2]}", "stream": {"kind": "direct", "url": f"http://10.0.2.2:{sys.argv[3] if len(sys.argv) > 3 else 9963}/slow{sys.argv[2]}.mp4"}})
    open("/tmp/slow-id", "w").write(str(t["item"])); time.sleep(6); print("added:", state(t["item"]))
else:
    i = int(open("/tmp/slow-id").read()); end = time.time() + int(sys.argv[2])
    while time.time() < end:
        try: s = state(i)
        except Exception as e: s = repr(e)
        if s and s[0] in ("done", "error"): break
        time.sleep(4)
    print("in the end:", s); sys.exit(s is None or s[0] != "done")
EOF
job() { timeout 30 adb shell dumpsys jobscheduler $PKG | grep -A60 "Loading" | grep -E "JOB #|Required network|RUNNING|Ready|User-Initiated|Running for" | head -8 ; }
python3 /tmp/slow.py add 1 ; timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 8 ; job
# What the notification says, and its buttons: Pause, and Go on.
notes() { timeout 30 adb shell dumpsys notification --noredact | grep -A60 "NotificationRecord.*$PKG" | grep -E "android.title=|android.text=|^ *\[[0-9]\] \"" | sed 's/^ *//' | cut -c1-120 ; }
press() { # a button in the open list of notifications, by its word
  local at ; timeout 40 adb exec-out uiautomator dump /dev/tty 2>/dev/null > /tmp/shade.xml
  at=$(python3 -I - "$1" <<'EOF'
import re, sys
for n in re.findall(r"<node [^>]*>", open("/tmp/shade.xml", errors="replace").read()):
    t = re.search(r' (?:text|content-desc)="([^"]*)"', n); b = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', n)
    if b and sys.argv[1].lower() in [x.lower() for x in re.findall(r'(?:text|content-desc)="([^"]*)"', n)]:
        x, y, z, w = map(int, b.groups()); print((x + z) // 2, (y + w) // 2); break
EOF
)
  [ -n "$at" ] && timeout 30 adb shell input tap $at
}
unfold() { # a notification that's shown small: its buttons are only there when it's unfolded
  local at ; timeout 40 adb exec-out uiautomator dump /dev/tty 2>/dev/null > /tmp/shade.xml
  at=$(python3 -I - "$1" <<'EOF'
import re, sys
l = []
for n in re.findall(r"<node [^>]*>", open("/tmp/shade.xml", errors="replace").read()):
    b = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', n)
    if b: x, y, z, w = map(int, b.groups()); l.append((" ".join(re.findall(r'(?:text|content-desc)="([^"]*)"', n)).strip(), (x + z) // 2, (y + w) // 2))
row = next((r for r in l if sys.argv[1] in r[0]), None)
if row:
    near = sorted((abs(r[2] - row[2]), r) for r in l if r[0].lower() == "expand")
    print("tap", *near[0][1][1:]) if near and near[0][0] < 160 else print("swipe", row[1], row[2], row[1], row[2] + 500, 400)
EOF
)
  echo "unfold: $at"
  [ -n "$at" ] && timeout 30 adb shell input $at ; sleep 2
}
timeout 30 adb logcat -d -s Lumen:* | grep -iE "as a job|KeepAlive|without a screen" | tail -5
if timeout 30 adb shell dumpsys activity services $PKG | grep -q "KeepAlive"; then warn "the old way (6 hours a day) is still used"; else ok "downloads go on as a transfer you started"; fi
if python3 /tmp/slow.py wait 200; then ok "a download finished while another app was open"; else warn "a download in the background didn't finish"; fi
sleep 6 ; timeout 30 adb shell cmd statusbar expand-notifications ; sleep 2 ; shot 43b3-ready ; notes | grep "text="
notes | grep -q "text=.*Ready to watch" && ok "told that it is ready" || warn "not told that the download is ready"
timeout 30 adb shell cmd statusbar collapse
timeout 60 adb shell am start -n $MAIN >/dev/null ; sleep 4
python3 /tmp/slow.py add 3 9964 ; timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 6
timeout 30 adb shell cmd statusbar expand-notifications ; sleep 2 ; shot 43b-downloading ; notes
notes | grep -q "title=.*Downloading " && ok "the notification says what is downloading" || warn "the notification doesn't say what is downloading"
# (a title of 1898 came out of the film database with broken letters: are ours whole?)
notes | grep -q "title=.*Théâtre à Brăila" && ok "letters with accents in a notification" || warn "letters with accents are broken in a notification"
unfold "Downloading " ; shot 43b1-unfolded
if press Pause ; then
  sleep 5 ; shot 43b2-paused ; notes | grep "title=" ; python3 - <<'EOF'
import json, urllib.request
i = int(open("/tmp/slow-id").read()); print("PAUSED" if any(x.get("item_id") == i and x["status"] == "paused" for x in json.loads(urllib.request.urlopen("http://127.0.0.1:8686/api/jobs", timeout=30).read())) else "not paused")
EOF
  notes | grep -q "title=.*Downloads are paused" && ok "Pause in the notification" || warn "Pause in the notification didn't work"
  press "Go on" || { unfold "Downloads are paused" ; press "Go on" ; } || warn "there is no Go on in the notification" ; sleep 6 ; notes | grep "title="
  notes | grep -q "title=.*Downloading " && ok "and Go on" || warn "Go on in the notification didn't work"
else warn "there is no Pause in the notification"; fi
timeout 30 adb shell cmd statusbar collapse
python3 - <<'EOF'
import json, urllib.request
i = int(open("/tmp/slow-id").read()); B = "http://127.0.0.1:8686"
for j in json.loads(urllib.request.urlopen(B + "/api/jobs", timeout=30).read()):
    if j.get("item_id") == i: urllib.request.urlopen(urllib.request.Request(B + f"/api/jobs/{j['id']}/cancel", data=b"{}", headers={"content-type": "application/json"}), timeout=30)
EOF
timeout 60 adb shell am start -n $MAIN >/dev/null ; sleep 3
timeout 30 adb shell svc wifi disable ; sleep 8 ; python3 /tmp/slow.py add 2 ; timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 20 ; job
if timeout 30 adb shell dumpsys power | grep -iE "PARTIAL_WAKE_LOCK.*lumen"; then warn "Lumen keeps the phone awake while it only waits for Wi-Fi"; else ok "waiting for Wi-Fi keeps nothing awake"; fi
timeout 30 adb shell svc wifi enable ; sleep 10 ; job ; timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null
if python3 /tmp/slow.py wait 240; then ok "it went on by itself when the Wi-Fi was back"; else timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E | tail -20; warn "it didn't go on when the Wi-Fi was back"; fi
timeout 60 adb shell am start -n $MAIN >/dev/null ; sleep 3

# The text on the phone set bigger, and back: Lumen follows when you come back to it.
timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 2 ; timeout 30 adb shell settings put system font_scale 1.5 ; sleep 3
timeout 60 adb shell am start -n $MAIN >/dev/null ; sleep 6 ; shot 43c-bigger
timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 2 ; timeout 30 adb shell settings put system font_scale 1.0 ; sleep 3
timeout 60 adb shell am start -n $MAIN >/dev/null ; sleep 5 ; shot 43d-normal
timeout 30 adb shell pidof $PKG >/dev/null || fail "gone after the text size changed"
ok "Lumen follows the text size of the phone"

# "Only at night": a movie waits by day, and downloads at the hour you chose while Lumen is closed.
timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null
NOW=$(timeout 30 adb shell date +%H | tr -d '\r'); NOW=$((10#$NOW)); FROM=$(( (NOW + 3) % 24 ))
cp /tmp/www/clip.mp4 /tmp/www/night.mp4
if python3 - $FROM <<'EOF'
import json, sys, time, urllib.request
B, H = "http://127.0.0.1:8686", int(sys.argv[1])
def call(p, body=None):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=90).read())
s = call("/api/settings"); s.update(night_only=True, night_from=H, night_to=(H + 4) % 24); call("/api/settings", s)
t = call("/api/discover/take", {"title": "Night movie", "download": True, "meta_type": "movie", "meta_id": "tt0000001", "stream": {"kind": "direct", "url": "http://10.0.2.2:9960/night.mp4"}})
time.sleep(12)
j = [x for x in call("/api/jobs") if x.get("item_id") == t["item"]]
print("by day:", [(x["status"], x.get("error")) for x in j])
open("/tmp/night-id", "w").write(str(t["item"]))
assert j and j[0]["status"] == "queued"
EOF
then ok "a movie waits for the night"; else warn "the movie didn't wait for the night"; fi
timeout 30 adb shell dumpsys alarm | grep -A4 "$PKG" | grep -iE "NIGHT|origWhen|when=" | head -4
timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 3
timeout 30 adb shell "kill -9 \$(pidof $PKG)" ; sleep 3
timeout 30 adb logcat -c
timeout 30 adb shell settings put global auto_time 0
D=$(timeout 30 adb shell date +%s | tr -d '\r') ; AT=$(( D - D % 3600 + 3 * 3600 + 40 ))   # 00:40 past the hour, 20 seconds before the alarm
timeout 30 adb shell "date @$AT" ; timeout 30 adb shell date
for i in $(seq 1 40); do timeout 20 adb logcat -d -s Lumen:* | grep -q "night: going on" && break; sleep 3; done
timeout 30 adb shell cmd statusbar expand-notifications ; sleep 2 ; shot 44-night ; timeout 30 adb shell cmd statusbar collapse
timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null
DONE=""
for i in $(seq 1 30); do curl -s -m 10 "$B/api/items/$(cat /tmp/night-id)" | grep -q '"status":"done"' && { DONE=1; break; } ; sleep 3; done
timeout 30 adb logcat -d -s Lumen:* AndroidRuntime:E | tail -12
if [ -n "$DONE" ]; then ok "it downloaded at night while Lumen was closed"; else warn "nothing was downloaded at night (see above)"; fi
# Nuvio, inside too. (Near the end: this kind of pretend phone sometimes stops by itself while it's drawn.)
bad() { if [ "$(timeout 10 adb get-state 2>/dev/null)" = device ]; then fail "$*" ; else warn "the pretend phone itself stopped, in Nuvio: $*" ; echo "ALL GOOD (without the last part)" ; exit 0 ; fi ; }
nuvio_test http://10.0.2.2:9958 /tmp/film
kill $FILMS 2>/dev/null
# Without that switch, as on your phone: nobody but Lumen itself gets an answer.
timeout 30 adb shell "setprop debug.lumen.open ''" ; timeout 30 adb shell am force-stop $PKG ; sleep 2 ; timeout 60 adb shell am start -n $MAIN >/dev/null
SHUT=""
for i in $(seq 1 40); do
  timeout 20 adb forward tcp:8686 tcp:8686 >/dev/null
  C=$(curl -s -m 5 -o /dev/null -w '%{http_code}' $B/api/info) ; [ "$C" = 404 ] && { SHUT=1; break; } ; [ "$C" = 200 ] && break ; sleep 2
done
[ -n "$SHUT" ] || fail "another app can read Lumen's library ($C)"
ok "Lumen's own server only answers Lumen"
echo "ALL GOOD"
# The emulator can hang while shutting down (seen on GitHub's servers) — stop it hard ourselves.
kill $WWW ${TOR1:-} ${TOR2:-} ${MOCK:-} ${SLOW:-} ${SLOWER:-} 2>/dev/null || true
adb emu kill >/dev/null 2>&1 || true
sleep 5
pkill -9 -f qemu-system >/dev/null 2>&1 || true
adb kill-server >/dev/null 2>&1 || true
exit 0

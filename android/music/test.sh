#!/usr/bin/env bash
# Limusic in Lumen, on a test phone: does it start, is it on its own, does a song play?
PKG=io.github.fugaruy.lumenapp ; BAD=0
ok() { echo "PASS: $*" ; } ; warn() { echo "##[warning]$*" ; } ; fail() { echo "FAIL: $*" ; BAD=1 ; }
shot() { timeout 30 adb exec-out screencap -p > /tmp/$1.png 2>/dev/null ; convert /tmp/$1.png -resize 540x -quality 70 /tmp/$1.jpg 2>/dev/null ; echo "SHOT-BEGIN $1 $(base64 -w0 /tmp/$1.jpg 2>/dev/null) SHOT-END" ; }
words() { timeout 40 adb exec-out uiautomator dump /dev/tty 2>/dev/null | grep -oE '(text|content-desc)="[^"]+"' | sed 's/^[a-z-]*="//; s/"$//' | sort -u | head -60 | tr '\n' '|' ; echo ; }
tapon() { local at ; timeout 40 adb exec-out uiautomator dump /dev/tty 2>/dev/null > /tmp/ui.xml
  at=$(python3 -I - "$1" <<'EOF'
import re, sys
for n in re.findall(r"<node [^>]*>", open("/tmp/ui.xml", errors="replace").read()):
    b = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', n)
    if b and sys.argv[1].lower() in [x.lower() for x in re.findall(r'(?:text|content-desc)="([^"]*)"', n)]:
        x, y, z, w = map(int, b.groups()); print((x + z) // 2, (y + w) // 2); break
EOF
)
  [ -n "$at" ] && timeout 30 adb shell input tap $at ; }
which convert >/dev/null || sudo apt-get install -yq imagemagick >/dev/null 2>&1
timeout 300 adb install -r -g "$1" || { fail "it can't be installed" ; exit 1 ; }
timeout 30 adb logcat -c
timeout 60 adb shell am start -W -n $PKG/com.simohypers.limusic.MainActivity
sleep 20 ; shot m1-first ; words
timeout 30 adb shell ps -A -o NAME | grep $PKG
timeout 30 adb shell pidof $PKG:music >/dev/null && ok "Limusic runs in a process of its own" || fail "Limusic isn't running"
timeout 30 adb shell pidof $PKG >/dev/null && warn "Lumen's own process started as well" || ok "nothing of it runs in Lumen's own process"
sleep 20 ; shot m2-later ; words
timeout 30 adb logcat -d -b crash | tail -60
timeout 30 adb logcat -d | grep -E "AndroidRuntime|FATAL|limusic|NoSuch|NoClassDef|AbstractMethod" | grep -vE "Zygote|chatty|CustomActivityOnCrash" > /tmp/l.txt ; grep -E -A3 "FATAL|Caused by|NoSuch|NoClassDef|AbstractMethod" /tmp/l.txt | head -30 | cut -c1-400 ; echo "--" ; tail -40 /tmp/l.txt | cut -c1-260
tapon Search ; sleep 6 ; shot m3-search ; words
timeout 30 adb shell input keyevent KEYCODE_BACK ; sleep 3 ; shot m4-back
timeout 30 adb shell dumpsys activity activities | grep -E "topResumedActivity|mResumedActivity" | head -3
timeout 60 adb shell am start -W -a android.intent.action.VIEW -d "limusic://watch?v=dQw4w9WgXcQ" $PKG ; sleep 25 ; shot m5-song ; words
timeout 30 adb shell dumpsys media_session | grep -E "package=|state=|metadata" | head -12

# Aeri, the same way. It has its things to itself: none of its files between Lumen's or Limusic's.
timeout 30 adb shell input keyevent KEYCODE_HOME ; timeout 30 adb logcat -c
timeout 60 adb shell am start -W -n $PKG/io.github.grapedjuice.ytmrs.MainActivity
sleep 25 ; shot a1-first ; words
timeout 30 adb shell pidof $PKG:aeri >/dev/null && ok "Aeri runs in a process of its own" || fail "Aeri isn't running"
timeout 30 adb logcat -d -b crash | tail -60
timeout 30 adb logcat -d | grep -E "AndroidRuntime|FATAL|NoSuch|NoClassDef|AbstractMethod|Aeri|ytmrs|UnsatisfiedLink" | grep -vE "Zygote|chatty|ModernMedia|SliceData" | tail -40 | cut -c1-300
timeout 60 adb shell am start -W -a android.intent.action.VIEW -d "https://music.youtube.com/watch?v=dQw4w9WgXcQ" -n $PKG/io.github.grapedjuice.ytmrs.MainActivity ; sleep 30 ; shot a2-song ; words
timeout 30 adb shell dumpsys media_session | grep -E "package=|state=PlaybackState|description=" | head -12 | cut -c1-200
timeout 30 adb shell dumpsys notification --noredact | grep -A3 -E "NotificationRecord.*$PKG" | cut -c1-200 | head -20
# Its card in the notifications opens Aeri, and not Lumen, whose name it has.
timeout 30 adb shell input keyevent KEYCODE_HOME ; sleep 2 ; timeout 30 adb shell cmd statusbar expand-notifications ; sleep 4 ; shot a3-card   # (the screen is 320 x 640)
timeout 30 adb shell input touchscreen swipe 96 278 96 278 90 ; sleep 6 ; shot a4-from-card
case "$(timeout 30 adb shell dumpsys activity activities | grep -E "topResumedActivity|mResumedActivity" | head -1)" in *ytmrs.MainActivity*) ok "its card opens Aeri" ;; *) fail "its card opens something else" ;; esac
timeout 30 adb root >/dev/null 2>&1 ; sleep 5
echo "-- files" ; timeout 30 adb shell "cd /data/data/$PKG && ls . aeri aeri/* shared_prefs databases files cache 2>/dev/null" | head -120
timeout 30 adb shell pidof $PKG >/dev/null && warn "Lumen's own process runs as well"
# Play on a headset with nothing running: no crash with two players in one app.
timeout 30 adb shell am force-stop $PKG ; timeout 30 adb logcat -c ; timeout 30 adb shell input keyevent KEYCODE_MEDIA_PLAY ; sleep 6
timeout 30 adb shell am broadcast -a android.intent.action.MEDIA_BUTTON -n $PKG/io.github.fugaruy.lumen.HeadsetButtons | tail -1
timeout 30 adb logcat -d -b crash | tail -20
[ $BAD = 0 ] && echo "ALL GOOD" ; exit $BAD

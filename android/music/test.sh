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
[ $BAD = 0 ] && echo "ALL GOOD" ; exit $BAD

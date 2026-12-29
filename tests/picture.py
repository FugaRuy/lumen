"""The film's own thread for its picture (app/src/canvas.rs), on a computer's window: it's drawn, goes away, and is there again where it was.
usage: picture.py [PREVIEW]      (needs a screen: DISPLAY; ffmpeg, imagemagick)"""
import http.server, json, os, re, subprocess, sys, tempfile, threading, time, urllib.request
APP = sys.argv[1] if len(sys.argv) > 1 else "target/debug/lumen-preview"; D = tempfile.mkdtemp(); AWAY = os.path.join(tempfile.gettempdir(), "lumen-stremio-window"); bad = []
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "android"))
def ok(what, good, got=""): print("ok  " if good else "BAD ", what, "" if good else got, flush=True); good or bad.append(what)
# a second counts itself: the colour says where the film is
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=black:size=640x360:rate=24:duration=60,geq=lum='16+3.5*floor(T)':cb=128:cr=128", "-f", "lavfi", "-i", "sine=duration=60", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", D + "/f.mkv"], check=True)
web = subprocess.Popen([sys.executable, os.path.join(sys.path[0], "range_server.py"), "9957", D], stderr=subprocess.DEVNULL)
win = subprocess.Popen([sys.executable, "-c", """
import ctypes as c, time
x = c.CDLL("libX11.so.6"); x.XOpenDisplay.restype = c.c_void_p; x.XDefaultRootWindow.argtypes = [c.c_void_p]; x.XDefaultRootWindow.restype = c.c_ulong
x.XCreateSimpleWindow.argtypes = [c.c_void_p, c.c_ulong] + [c.c_int] * 2 + [c.c_uint] * 3 + [c.c_ulong] * 2; x.XCreateSimpleWindow.restype = c.c_ulong
d = x.XOpenDisplay(None); w = x.XCreateSimpleWindow(d, x.XDefaultRootWindow(d), 0, 0, 640, 360, 0, 0, 0xff0000)
x.XMapRaised.argtypes = [c.c_void_p, c.c_ulong]; x.XSync.argtypes = [c.c_void_p, c.c_int]; x.XMapRaised(d, w); x.XSync(d, 0); print(hex(w), flush=True)
while True: time.sleep(1)
"""], stdout=subprocess.PIPE, text=True)
wid = win.stdout.readline().strip()
if os.path.exists(AWAY): os.remove(AWAY)
log = open(D + "/log", "w+"); app = subprocess.Popen([APP, "--data", D + "/data", "--stremio"], env=dict(os.environ, LUMEN_STREMIO_WINDOW=f"{wid} 640 360"), stdout=log, stderr=subprocess.STDOUT)
def hear(*a): urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:11999/hear", json.dumps({"id": 1, "type": 6, "args": a}).encode()), timeout=5).read()
def get(n): return json.load(urllib.request.urlopen(f"http://127.0.0.1:11999/get/{n}", timeout=5))
def grey():
    t = subprocess.run(f"import -window {wid} -depth 8 -resize 1x1! txt:-", shell=True, capture_output=True, text=True).stdout; m = re.search(r"\((\d+)[.,](\d+)[.,](\d+)", t); return tuple(int(x) for x in m.groups()) if m else t
try:
    for _ in range(120):
        try: get("mpv-version"); break
        except OSError: time.sleep(.5)
    time.sleep(1); print("before it plays:", grey())
    hear("mpv-command", ["loadfile", "http://127.0.0.1:9957/f.mkv"]); time.sleep(6)
    a = grey(); ok("the film is drawn", isinstance(a, tuple) and a[0] == a[1] == a[2] and a[0] > 8, a); time.sleep(6); b = grey(); ok("and goes on", b[0] > a[0], (a, b)); print("   ", a, b, get("current-vo"), get("time-pos"))
    hear("mpv-set-prop", ["pause", True]); time.sleep(1); b = grey(); p = get("time-pos")
    open(AWAY, "w").close(); time.sleep(2); subprocess.run(["import", "-window", wid, D + "/x.png"]); os.remove(AWAY); time.sleep(1)
    c = grey(); ok("away and back while it's paused: the same picture", abs(c[0] - b[0]) <= 2 and get("time-pos") == p, (b, c, p, get("time-pos")))
    hear("mpv-set-prop", ["pause", False]); time.sleep(6); d = grey(); ok("and it goes on from there", d[0] > c[0], (c, d))
    open(AWAY, "w").close(); time.sleep(5); q = float(get("time-pos")); os.remove(AWAY); time.sleep(1.5); e = grey(); ok("away while it plays: it went on", e[0] > d[0] and q > float(p) + 9, (d, e, q))
    for _ in range(12): open(AWAY, "w").close(); time.sleep(.12); os.remove(AWAY); time.sleep(.12)
    time.sleep(2); f = grey(); ok("many times in a row", f[0] >= e[0] and app.poll() is None, (e, f))
    hear("mpv-command", ["stop"]); time.sleep(1); hear("mpv-command", ["loadfile", "http://127.0.0.1:9957/f.mkv"]); time.sleep(5); g = grey(); ok("another film after it", isinstance(g, tuple) and 16 < g[0] + 16 and g[0] < f[0], (f, g))
finally:
    for x in (app, win, web): x.kill()
    log.seek(0); t = log.read(); print("\n".join(l for l in t.split("\n") if re.search("window|picture|stremio|panic", l))[-1500:])
print("ALL GOOD" if not bad else "NOT GOOD", bad)

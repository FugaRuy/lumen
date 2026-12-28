#!/usr/bin/env python3
"""Lumen is killed at any moment, again and again, while it downloads and while you do things. Whatever it said was done has to be
there afterwards, and every download ends up whole.   python3 tests/killed.py target/debug/lumen [how often] [seed]"""
import http.client, http.server, json, os, random, shutil, signal, sqlite3, subprocess, sys, threading, time, urllib.request, urllib.error
EXE = os.path.abspath(sys.argv[1]); TIMES = int(sys.argv[2]) if len(sys.argv) > 2 else 40; R = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 7)
W = "/tmp/lumen-killed"; PORT, SRV = 8736, 9953; shutil.rmtree(W, ignore_errors=True); os.makedirs(W)
FILES = {}
for n in range(12):
    f = f"{W}/v{n}.mp4"; subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", f"testsrc2=size=320x180:rate=15:duration={20 + n * 4}", "-c:v", "libx264", "-preset", "ultrafast", "-b:v", "3M", f], check=True); FILES[n] = open(f, "rb").read()
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def do_GET(s):
        d = FILES[int(s.path.split("/v")[1].split(".")[0])]; r = s.headers.get("range"); a, b = 0, len(d) - 1
        if r: x, y = r[6:].split("-"); a = int(x or 0); b = min(int(y or b), b)
        s.send_response(206 if r else 200); s.send_header("content-type", "video/mp4"); s.send_header("accept-ranges", "bytes"); s.send_header("etag", f'"{len(d)}"'); s.send_header("content-length", str(b - a + 1))
        if r: s.send_header("content-range", f"bytes {a}-{b}/{len(d)}")
        s.end_headers()
        try:
            for i in range(a, b + 1, 65536): s.wfile.write(d[i:min(i + 65536, b + 1)]); time.sleep(.02)
        except OSError: pass
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", SRV), H).serve_forever, daemon=True).start()
B = f"http://127.0.0.1:{PORT}"; fails = []; eng = [None]
def start():
    env = {**os.environ, "LUMEN_HEADLESS": "1", "LUMEN_DATA": W + "/data", "LUMEN_PORT": str(PORT), "LUMEN_MEDIA_DIR": W + "/media", "LUMEN_NO_BROWSER": "1"}
    t = time.time(); eng[0] = subprocess.Popen([EXE], env=env, stdout=open(W + "/log", "a"), stderr=subprocess.STDOUT)
    while time.time() - t < 20:
        try: urllib.request.urlopen(B + "/api/info", timeout=2).read(); return time.time() - t
        except Exception: time.sleep(.05)
    raise SystemExit("the engine didn't start: " + open(W + "/log").read()[-2000:])
def call(p, body=None, method=None):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"}, method=method or ("POST" if body is not None else "GET"))
    return json.loads(urllib.request.urlopen(r, timeout=30).read() or b"null")
def rows(q): db = sqlite3.connect(W + "/data/library.db", timeout=20); r = db.execute(q).fetchall(); db.close(); return r
def check(what, ok, more=""): ok or (fails.append(what), print("WRONG " + what, more, flush=True))
start()
e = [{"url": f"http://127.0.0.1:{SRV}/v{n}.mp4", "title": f"Film {n}"} for n in range(12)]
call("/api/add", {"source_url": "http://127.0.0.1/list", "title": "Films", "kind": "playlist", "entries": e, "selected": [x["url"] for x in e], "download": True, "preset": "best"})
ids = [r[0] for r in rows("SELECT id FROM items ORDER BY id")]; said = {}; lists = {}; slow = 0; unsure = []; did = [0]
stop = threading.Event()
def busy():
    """One thing at a time. `said` is what Lumen said yes to; what it was asked last is unsure until it answers."""
    while not stop.is_set():
        k = R.choice("ppplws"); i = R.choice(ids)
        try:
            if k == "p": v = R.randint(110, 900) / 10; unsure[:] = [("pos", i)]; call(f"/api/items/{i}/progress", {"position": v, "duration": 1000}); said[("pos", i)] = v; said.pop(("seen", i), None)
            if k == "w": v = R.random() < .5; unsure[:] = [("pos", i), ("seen", i)]; call("/api/items/bulk", {"ids": [i], "action": "watched" if v else "unwatched"}); said[("seen", i)] = v; said.pop(("pos", i), None)
            if k == "l": v = f"List {R.random()}"; unsure[:] = []; x = call("/api/playlists", {"name": v, "add": [i]}); lists[x["id"]] = v
            if k == "s": v = R.randint(1, 400); s = call("/api/settings"); s["seed_ratio"] = v; unsure[:] = [("set", 0)]; call("/api/settings", s); said[("set", 0)] = v
            unsure[:] = []; did[0] += 1
        except (OSError, http.client.HTTPException, ValueError): time.sleep(.02)
for t in range(TIMES):
    stop.clear(); th = threading.Thread(target=busy); th.start(); time.sleep(R.random() ** 2 * 3 + .05)
    eng[0].send_signal(signal.SIGKILL); eng[0].wait(); stop.set(); th.join(); slow = max(slow, start())
    for k in unsure: said.pop(k, None)
    for (k, i), v in said.items():
        x = rows(f"SELECT position FROM items WHERE id={i}")[0][0] if k == "pos" else bool(rows(f"SELECT watched FROM items WHERE id={i}")[0][0]) if k == "seen" else call("/api/settings")["seed_ratio"]
        check(f"kill {t}: {k} {i}", x == v, (v, x))
    have = {r[0]: r[1] for r in rows("SELECT id, name FROM playlists")}
    check(f"kill {t}: playlists", all(have.get(i) == n for i, n in lists.items()), [i for i in lists if i not in have])
    check(f"kill {t}: healthy", rows("PRAGMA quick_check(1)")[0][0] == "ok")
print(f"killed {TIMES} times; {did[0]} things done in between, {len(lists)} playlists; starting took at most {slow:.1f} s", flush=True)
t = time.time()
while time.time() - t < 200 and rows("SELECT COUNT(*) FROM items WHERE status='done'")[0][0] < 12: time.sleep(.5)
l = rows("SELECT title, status, file, error FROM items ORDER BY id")
check("every download came in", all(x[1] == "done" for x in l), [x for x in l if x[1] != "done"])
def looks(f): return subprocess.run(["ffmpeg", "-v", "error", "-i", f, "-map", "0:v", "-f", "framemd5", "-"], capture_output=True, text=True).stdout.count("\n")
for n, x in enumerate(l):
    if x[1] == "done": check(f"{x[0]} is whole", looks(x[2]) == looks(f"{W}/v{n}.mp4"), (looks(x[2]), looks(f"{W}/v{n}.mp4")))
left = [os.path.join(d, f) for d, _, fs in os.walk(W + "/media") for f in fs if f.endswith((".part", ".half", ".new", ".ytdl"))]; check("nothing half left", not left, left)
eng[0].kill(); check("no words about damage", "damaged" not in open(W + "/log").read())
print("ALL GOOD" if not fails else f"{len(fails)} WRONG")

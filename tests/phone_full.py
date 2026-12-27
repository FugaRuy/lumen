#!/usr/bin/env python3
"""The phone is full: while downloading, and also where Lumen keeps its own things. It says so, nothing half is left, nothing is
lost, and with room again it goes on.   python3 tests/phone_full.py target/debug/lumen   (needs to be root: it makes a small disk)"""
import http.server, json, os, shutil, sqlite3, subprocess, sys, threading, time, urllib.request, urllib.error
EXE = os.path.abspath(sys.argv[1]); W = "/tmp/lumen-full"; PORT, SRV = 8733, 9988; T = W + "/tiny"
subprocess.run(["umount", T], capture_output=True); shutil.rmtree(W, ignore_errors=True); os.makedirs(T)
subprocess.run(["mount", "-t", "tmpfs", "-o", "size=420m", "tmpfs", T], check=True)
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=24:duration=30", "-c:v", "libx264", "-preset", "ultrafast", "-b:v", "4M", f"{W}/a.mkv"], check=True)
D = open(W + "/a.mkv", "rb").read(); print("each film", len(D) // 1_000_000, "MB; the disk 420 MB")
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def do_GET(s):
        r = s.headers.get("range"); a, b = 0, len(D) - 1
        if r: x, y = r[6:].split("-"); a = int(x or 0); b = min(int(y or b), b)
        s.send_response(206 if r else 200); s.send_header("content-type", "video/x-matroska"); s.send_header("content-length", str(b - a + 1))
        if r: s.send_header("content-range", f"bytes {a}-{b}/{len(D)}")
        s.end_headers()
        try:
            for i in range(a, b + 1, 262144): s.wfile.write(D[i:min(i + 262144, b + 1)]); time.sleep(.06)
        except OSError: pass
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", SRV), H).serve_forever, daemon=True).start()
B = f"http://127.0.0.1:{PORT}"; Y = f"http://127.0.0.1:{SRV}"; fails = []; eng = [None]
def start(data, media):
    global DATA; DATA = data
    env = {**os.environ, "LUMEN_HEADLESS": "1", "LUMEN_DATA": data, "LUMEN_PORT": str(PORT), "LUMEN_MEDIA_DIR": media, "LUMEN_NO_BROWSER": "1"}
    eng[0] = subprocess.Popen([EXE], env=env, stdout=open(W + "/log", "a"), stderr=subprocess.STDOUT)
    for _ in range(100):
        try: return urllib.request.urlopen(B + "/api/info", timeout=2).read()
        except Exception: time.sleep(0.2)
    raise SystemExit("the engine didn't start: " + open(W + "/log").read()[-2000:])
def call(p, body=None, method=None):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"}, method=method or ("POST" if body is not None else "GET"))
    try: return json.loads(urllib.request.urlopen(r, timeout=60).read() or b"null")
    except urllib.error.HTTPError as e: return {"error": e.read().decode()[:200]}
def rows(): db = sqlite3.connect(DATA + "/library.db", timeout=20); r = db.execute("SELECT id, status, file, error, url FROM items ORDER BY id").fetchall(); db.close(); return r
def check(what, ok, more=""): print(("ok    " if ok else "WRONG ") + what + ("" if ok else f"  {more}")); ok or fails.append(what)
def quiet(sec=120):
    t = time.time()
    while time.time() - t < sec and any(j["status"] in ("queued", "running") for j in call("/api/jobs")): time.sleep(.4)
def files(d): return [os.path.join(p, x) for p, _, fs in os.walk(d) for x in fs]
def add(n, tag): return call("/api/add", {"source_url": Y + "/" + tag, "title": "Films " + tag, "kind": "video", "thumb": "", "entries": [{"url": f"{Y}/{tag}/{k}.mkv", "title": f"Film {tag} {k}", "thumb": ""} for k in range(n)], "selected": [], "download": False, "preset": "", "follow": False, "auto_max": None})
try:
    # ---- the place for downloads is full
    room = lambda: os.statvfs(T).f_bavail * os.statvfs(T).f_frsize
    def fill(leave):
        with open(T + "/fat", "wb") as f:
            while room() > leave + 300_000: f.write(b"x" * min(1 << 20, room() - leave)); f.flush()
    fill(200 << 20)
    start(W + "/data", T + "/media"); add(12, "a"); ids = [r[0] for r in rows()]
    call("/api/items/bulk", {"ids": ids, "action": "download"}); quiet(15)
    print('      jobs:', [(j['status'], j.get('stage'), str(j.get('error'))[:60]) for j in call('/api/jobs')])
    r = rows(); done = [x for x in r if x[1] == "done"]
    check("what fits is there, the rest waits and doesn't fail", 1 <= len(done) <= 10 and all(x[1] == "queued" for x in r if x not in done), [(x[1], x[3]) for x in r])
    check("no half film between them", sorted(files(T + "/media")) == sorted(x[2] for x in done), files(T + "/media"))
    os.remove(T + "/fat"); quiet(); r = rows()
    check("with room again they go on by themselves", all(x[1] == "done" and abs(os.path.getsize(x[2]) - len(D)) < len(D) * .05 for x in r), [(x[1], x[3]) for x in r])
    eng[0].kill(); eng[0].wait()
    # ---- Lumen's own place is full
    for f in files(T): os.remove(f)
    start(T + "/data", W + "/media"); add(3, "b"); r = rows(); n0 = len(r); print("      items", n0)
    free = os.statvfs(T).f_bavail * os.statvfs(T).f_frsize
    with open(T + "/fat", "wb") as f:
        try:
            while True: f.write(b"x" * 4096); f.flush()
        except OSError: pass
    print("      room left:", os.statvfs(T).f_bavail * 4096)
    a = call(f"/api/items/{r[0][0]}/progress", {"position": 12.0, "duration": 30.0}); b = add(2, "c"); c = call("/api/settings", {"theme": "dark"}); d = call("/api/playlists", {"name": "New"})
    print("      progress:", a, " add:", str(b)[:120], " settings:", str(c)[:80], " playlist:", str(d)[:120])
    call("/api/items/bulk", {"ids": [x[0] for x in r], "action": "download"}); quiet(40)
    check("it still runs", isinstance(call("/api/jobs"), list))
    print("     ", [(x["status"], x.get("error", "")[:80]) for x in call("/api/jobs")][:4])
    eng[0].kill(); eng[0].wait(); os.remove(T + "/fat"); start(T + "/data", W + "/media")
    db = sqlite3.connect(DATA + "/library.db"); check("the library is whole", db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"); db.close()
    check("nothing is lost", len(rows()) >= n0, len(rows()))
    call("/api/items/bulk", {"ids": [x[0] for x in r], "action": "download"}); quiet(); check("and everything downloads again", all(x[1] == "done" for x in rows()[:n0]), [(x[1], x[3]) for x in rows()])
    p = [x for x in open(W + "/log").read().splitlines() if "panick" in x]; check("no crash", not p, p[:3])
finally:
    eng[0].kill(); eng[0].wait(); time.sleep(.3); subprocess.run(["umount", T], capture_output=True)
print("ALL GOOD" if not fails else f"{len(fails)} WRONG"); sys.exit(1 if fails else 0)

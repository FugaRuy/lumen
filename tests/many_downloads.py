#!/usr/bin/env python3
"""A hundred downloads at once from a server that misbehaves, while somebody pauses, stops, retries and resumes without end, and
Lumen is killed twice. At the end every one that can be there is there, whole, once, and nothing is left behind.
  python3 tests/many_downloads.py target/debug/lumen [SECONDS] [SEED]"""
import http.server, json, os, random, shutil, sqlite3, subprocess, sys, threading, time, urllib.request, urllib.error
EXE = os.path.abspath(sys.argv[1]); SECS = int(sys.argv[2]) if len(sys.argv) > 2 else 60; R = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 1)
W = "/tmp/lumen-many"; PORT, SRV, N = 8732, 9989, 100
shutil.rmtree(W, ignore_errors=True); os.makedirs(W + "/m")
def ff(*a): subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *a], check=True)
print("making the files")
for k in range(10): ff("-f", "lavfi", "-i", f"testsrc2=size=320x180:rate=24:duration={6 + 5 * k}", "-f", "lavfi", "-i", f"sine={300 + 40 * k}:duration={6 + 5 * k}", "-c:v", "libx264", "-preset", "ultrafast", "-b:v", "600k", "-c:a", "aac", f"{W}/m/{k}.mkv")
DATA = [open(f"{W}/m/{k}.mkv", "rb").read() for k in range(10)]
asked, busy, most = {}, set(), [0]
BAD = {n: ("gone" if n % 17 == 5 else "cut" if n % 5 == 1 else "busy" if n % 7 == 3 else "slow" if n % 11 == 4 else "norange" if n % 13 == 6 else "hang" if n % 31 == 9 else "") for n in range(N)}
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def do_GET(s):
        n = int(s.path.split("/")[-1].split(".")[0]); d = DATA[n % 10]; how = BAD[n]; asked[n] = asked.get(n, 0) + 1
        def head(c, l, x={}):
            s.send_response(c); s.send_header("content-type", "video/x-matroska"); s.send_header("content-length", str(l))
            for k, v in x.items(): s.send_header(k, v)
            s.end_headers()
        if how == "gone": return head(404, 0)
        if how == "busy" and asked[n] <= 2: return head(503 if n % 2 else 429, 0)
        if how == "hang" and asked[n] == 1: time.sleep(8); return head(502, 0)
        r = s.headers.get("range"); a, b = 0, len(d) - 1
        if r and how != "norange":
            x, y = r[6:].split("-"); a = int(x or 0); b = min(int(y or b), b)
            if a >= len(d): return head(416, 0)
            head(206, b - a + 1, {"content-range": f"bytes {a}-{b}/{len(d)}"})
        else: head(200, len(d))
        busy.add(id(s)); most[0] = max(most[0], len(busy))
        try:
            stop = a + (b - a) // 2 if how == "cut" and asked[n] % 2 else b + 1
            for i in range(a, b + 1, 65536):
                if i >= stop: s.close_connection = True; s.connection.shutdown(2); return
                s.wfile.write(d[i:min(i + 65536, b + 1)]); time.sleep(0.15 if how == "slow" else 0.01)
        except OSError: pass
        finally: busy.discard(id(s))
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", SRV), H).serve_forever, daemon=True).start()
B = f"http://127.0.0.1:{PORT}"; Y = f"http://127.0.0.1:{SRV}"
env = {**os.environ, "LUMEN_HEADLESS": "1", "LUMEN_DATA": W + "/data", "LUMEN_PORT": str(PORT), "LUMEN_MEDIA_DIR": W + "/media", "LUMEN_NO_BROWSER": "1"}
log = open(W + "/log", "w"); eng = [None]
def start():
    eng[0] = subprocess.Popen([EXE], env=env, stdout=log, stderr=log)
    for _ in range(100):
        try: return urllib.request.urlopen(B + "/api/info", timeout=2).read()
        except Exception: time.sleep(0.2)
    raise SystemExit("the engine didn't start: " + open(W + "/log").read()[-2000:])
def call(p, body=None, method=None):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"}, method=method or ("POST" if body is not None else "GET"))
    try: return json.loads(urllib.request.urlopen(r, timeout=60).read() or b"null")
    except urllib.error.HTTPError as e: return {"error": e.read().decode()[:200]}
def rows():
    db = sqlite3.connect(W + "/data/library.db", timeout=20); r = db.execute("SELECT id, url, status, file, error FROM items ORDER BY id").fetchall(); db.close(); return r
fails = []
def check(what, ok, more=""):
    print(("ok    " if ok else "WRONG ") + what + ("" if ok else f"  {more}")); ok or fails.append(what)
start()
try:
    call("/api/add", {"source_url": Y + "/list", "title": "Many", "kind": "video", "thumb": "", "entries": [{"url": f"{Y}/f/{n}.mkv", "title": f"Film {n}", "thumb": ""} for n in range(N)], "selected": [], "download": False, "preset": "", "follow": False, "auto_max": None})
    ids = {int(u.split("/")[-1][:-4]): i for i, u, *_ in rows() if "/f/" in u}; assert len(ids) == N, len(ids)
    call("/api/items/bulk", {"ids": list(ids.values()), "action": "download"})
    t, kills = time.time(), [SECS * .35, SECS * .7]; did = {}
    while time.time() - t < SECS:
        jobs = call("/api/jobs"); act = R.choices(["pause", "resume", "cancel", "again", "retry", "twice", "all-pause", "all-resume", "both"], [6, 8, 4, 8, 3, 5, .4, .8, 5])[0]; did[act] = did.get(act, 0) + 1
        pick = lambda *st: R.choice([j for j in jobs if j["status"] in st] or [None])
        if act in ("pause", "cancel") and (j := pick("running", "queued")): call(f"/api/jobs/{j['id']}/{act}", {})
        elif act == "resume" and (j := pick("paused")): call(f"/api/jobs/{j['id']}/resume", {})
        elif act == "retry" and (j := pick("error")): call(f"/api/jobs/{j['id']}/retry", {})
        elif act == "again": call(f"/api/items/{R.choice(list(ids.values()))}/download", {"preset": ""})
        elif act == "twice" and (j := pick("running")): call(f"/api/jobs/{j['id']}/cancel", {}); call(f"/api/items/{j['item_id']}/download", {"preset": ""})   # stopped, and wanted after all
        elif act == "both" and (j := pick("running")): call(f"/api/jobs/{j['id']}/pause", {}); call(f"/api/jobs/{j['id']}/resume", {})
        elif act.startswith("all-"): call(f"/api/jobs/all/{act[4:]}", {})
        if kills and time.time() - t > kills[0]: kills.pop(0); eng[0].kill(); eng[0].wait(); start(); call("/api/jobs/all/resume", {})
        time.sleep(R.random() * .12)
    print("did", did)
    # now everything that isn't there is asked for once more, and left alone
    call("/api/jobs/all/resume", {})
    for _ in range(3):
        for n, i in ids.items():
            if next(r for r in rows() if r[0] == i)[2] not in ("done", "queued", "downloading"): call(f"/api/items/{i}/download", {"preset": ""})
        t = time.time()
        while time.time() - t < 200 and any(j["status"] in ("queued", "running", "paused") for j in call("/api/jobs")): time.sleep(.5)
    time.sleep(1); l = {r[0]: r for r in rows()}
    there = [n for n in ids if l[ids[n]][2] == "done"]; gone = [n for n in ids if BAD[n] == "gone"]
    check("all that can be there are there", set(there) == set(ids) - set(gone), {n: l[ids[n]][2:] + (BAD[n],) for n in ids if n not in there and n not in gone})
    check("the ones that don't exist say so", all(l[ids[n]][2] == "error" and "404" in l[ids[n]][4] or "isn't there" in l[ids[n]][4] for n in gone), [l[ids[n]][2:] for n in gone][:2])
    def length(f): return float(json.loads(subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "json", f], capture_output=True).stdout or b"{}").get("format", {}).get("duration", 0))
    wrong = [(n, l[ids[n]][3]) for n in there if not os.path.exists(l[ids[n]][3]) or abs(length(l[ids[n]][3]) - (6 + 5 * (n % 10))) > .6 or os.path.getsize(l[ids[n]][3]) < len(DATA[n % 10]) * .97]
    check("each one is whole", not wrong, wrong[:4])
    files = [os.path.join(d, x) for d, _, fs in os.walk(W + "/media") for x in fs]; mine = {l[ids[n]][3] for n in there}
    check("each has a file of its own", len(mine) == len(there), len(there) - len(mine))
    check("no files that belong to nobody", set(files) == mine, sorted(set(files) - mine)[:5])
    left = [os.path.join(d, x) for d, _, fs in os.walk(W + "/data/getting") for x in fs]
    check("no pieces left", not left, left[:5])
    dbl = {}; [dbl.setdefault(j["item_id"], []).append(j["status"]) for j in call("/api/jobs") if j["status"] in ("queued", "running", "paused")]
    check("nothing still busy", not dbl, dbl)
    print("most at the same time:", most[0], " asked:", sum(asked.values()))
    bad = [x for x in open(W + "/log").read().splitlines() if "panick" in x]; check("no crash", not bad, bad[:3])
finally: eng[0].kill()
print("ALL GOOD" if not fails else f"{len(fails)} WRONG"); sys.exit(1 if fails else 0)

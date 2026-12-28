#!/usr/bin/env python3
"""Downloads and films over more lines (src/lines.rs, src/fetch.rs), against a pretend server that gives every line only so much:
  python3 tests/lines_e2e.py target/debug/lumen"""
import hashlib, http.server, json, os, random, shutil, sqlite3, subprocess, sys, threading, time, urllib.request
EXE = os.path.abspath(sys.argv[1]); ONLY = sys.argv[2:]; W = "/tmp/lumen-lines"; PORT, SP = 8736, 9981; B, HOST = f"http://127.0.0.1:{PORT}", [2]
def S(): return f"http://127.0.0.{HOST[0]}:{SP}"   # (Lumen remembers what helped at a server: every test has its own)
shutil.rmtree(W, ignore_errors=True); os.makedirs(W)
MB = 1 << 20; DATA = random.Random(5).randbytes(96 * MB); DATA = b"\x1aE\xdf\xa3" + DATA[4:]; SUM = hashlib.sha256(DATA).hexdigest()
class C: line = 1000; total = 0; most = 0; code = 503; breaks = 0; gone = False; dead = False; lie = ""; size = 96 * MB   # KB/s a line, KB/s together (0 = any), lines at most (0 = any)
now, top, asked, told, lock = set(), [0], [0], [], threading.Lock(); bucket = [0.0]
def reset(same=False, **k):
    HOST[0] += not same; time.sleep(1.5)   # (what was still going on has stopped)
    for a, v in dict(line=1000, total=0, most=0, code=503, breaks=0, gone=False, dead=False, lie="", size=96 * MB).items(): setattr(C, a, k.get(a, v))
    top[0] = asked[0] = 0; told.clear(); bucket[0] = 0
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"; timeout = 60
    def log_message(s, *a): pass
    def short(s, code, h={}):
        s.send_response(code); [s.send_header(k, v) for k, v in {"content-length": "0", **h}.items()]; s.end_headers()
    def do_GET(s):
        if C.dead: s.close_connection = True; s.connection.close(); return
        told.append((s.path, s.headers.get("authorization"), s.headers.get("x-site"), s.headers.get("range")))
        if s.path.startswith("/go/"): return s.short(302, {"location": f"http://127.0.0.1:{SP}/film/{s.path[4:]}?t={int(C.gone)}"})
        if "?t=0" in s.path and C.gone: return s.short(410)
        if s.path.startswith("/hls/"):
            f = W + s.path.split("?")[0]
            if not os.path.exists(f): return s.short(404)
            b = open(f, "rb").read(); seg = f.endswith(".ts")
            with lock:
                if seg: now.add(s.connection); top[0] = max(top[0], len(now))
            if seg: time.sleep(len(b) / 1024 / C.line)
            s.send_response(200); s.send_header("content-type", "video/mp2t" if seg else "application/vnd.apple.mpegurl"); s.send_header("content-length", str(len(b))); s.end_headers(); s.wfile.write(b)
            with lock: now.discard(s.connection)
            return
        if C.lie == "list": b = b"#EXTM3U\n#EXT-X-VERSION:3\n"; s.send_response(206); s.send_header("content-length", str(len(b))); s.send_header("content-range", f"bytes 0-{len(b)-1}/{len(b)}"); s.end_headers(); s.wfile.write(b); return
        if C.lie == "whole": s.send_response(200); s.send_header("content-length", str(C.size)); s.end_headers(); return
        with lock:
            now.add(s.connection); n = len(now)
            if C.most and n > C.most: now.discard(s.connection); s.close_connection = True; return s.short(C.code, {"connection": "close"})
            top[0] = max(top[0], n); asked[0] += 1
        try:
            r = (s.headers.get("range") or "bytes=0-").split("=")[1].split("-"); a = int(r[0]); z = min(int(r[1]) if r[1] else C.size - 1, C.size - 1)
            if a > z: return s.short(416)
            s.send_response(206); s.send_header("content-type", "video/x-matroska"); s.send_header("content-range", f"bytes {a}-{z}/{C.size}"); s.send_header("content-length", str(z - a + 1)); s.end_headers()
            t = time.time(); sent = 0; step = 32768
            while a <= z:
                b = DATA[a:min(a + step, z + 1)]
                if C.dead: s.close_connection = True; s.connection.shutdown(2); return
                if C.breaks and sent > C.breaks * MB: s.close_connection = True; s.connection.shutdown(2); return
                if C.total:
                    with lock: bucket[0] = max(bucket[0], time.time()) + len(b) / 1024 / C.total; w = bucket[0]
                    time.sleep(max(0, w - time.time()))
                s.wfile.write(b); a += len(b); sent += len(b)
                if C.line: time.sleep(max(0, t + sent / 1024 / C.line - time.time()))
        except OSError: s.close_connection = True
        finally:
            with lock: now.discard(s.connection)
class Server(http.server.ThreadingHTTPServer): daemon_threads = True; request_queue_size = 64
threading.Thread(target=Server(("0.0.0.0", SP), H).serve_forever, daemon=True).start()
env = {**os.environ, "LUMEN_HEADLESS": "1", "LUMEN_DATA": W + "/data", "LUMEN_PORT": str(PORT), "LUMEN_MEDIA_DIR": W + "/media", "LUMEN_NO_BROWSER": "1", "NO_PROXY": "127.0.0.0/8,localhost"}
eng = subprocess.Popen([EXE], env=env, stdout=open(W + "/log", "w"), stderr=subprocess.STDOUT)
import atexit; atexit.register(eng.kill)
def call(p, b=None, t=60):
    r = urllib.request.Request(B + p, data=None if b is None else json.dumps(b).encode(), headers={"content-type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=t).read() or b"null")
for _ in range(80):
    try: call("/api/info"); break
    except Exception: time.sleep(.25)
bad, N = [], [0]
def want(w, ok, more=""): print("ok   " if ok else "WRONG", w, more, flush=True); ok or bad.append(w)
def setting(**k): s = call("/api/settings"); s = s.get("settings", s); s.update(k); call("/api/settings", s)
def take(path="/film/", download=True, headers=None):
    N[0] += 1; st = {"kind": "direct", "url": f"{S()}{path}{N[0]}.mkv"}
    if headers: st["behaviorHints"] = {"proxyHeaders": {"request": headers}}
    return call("/api/discover/take", {"title": f"Film {N[0]}", "download": download, "meta_type": "movie", "meta_id": f"zz{N[0]}", "stream": st})["item"]
def job(i): return next((j for j in call("/api/jobs") if j.get("item_id") == i), None)
def wait(i, sec=120, each=None):
    t = time.time(); most = 0
    while time.time() - t < sec:
        j = job(i)
        if j: most = max(most, j.get("lines") or 0); each and each(j)
        if j and j["status"] in ("done", "error"): return j["status"], time.time() - t, most, j.get("error")
        time.sleep(.2)
    return "late", sec, most, ""
def whole(i):
    f = call(f"/api/items/{i}").get("file") or ""; f = f if f.startswith("/") else W + "/media/" + f
    ok = os.path.exists(f) and os.path.getsize(f) == C.size and hashlib.sha256(open(f, "rb").read()).hexdigest() == hashlib.sha256(DATA[:C.size]).hexdigest()
    if ok: os.remove(f)
    return ok
def part(name): return not ONLY or name in ONLY
setting(night_only=False, wifi_only=False, concurrency=3)
if part("limit"):
    reset(line=500); i = take(); s, t, n, e = wait(i); want("0.5 MB/s a line: more lines come", s == "done" and top[0] >= 12, f"{s} in {t:.0f} s (4 lines: {96/.5/4:.0f} s), {top[0]} lines, {asked[0]} questions {e}"); want("the file is whole", whole(i)); want("never more than 16", top[0] <= 16, top[0])
if part("full"):
    reset(line=0, total=6000); i = take(); s, t, n, e = wait(i); want("your internet is full with 4: it doesn't stay at more", s == "done" and top[0] <= 8, f"{s} in {t:.0f} s, at most {top[0]}"); want("the file is whole", whole(i))
if part("most"):
    for code in (503, 429, 403):
        reset(line=3000, most=5, code=code); i = take(); s, t, n, e = wait(i); want(f"no more than 5 lines allowed ({code}): it goes on with 5", s == "done" and top[0] <= 5, f"{s} in {t:.0f} s {e}"); want("the file is whole", whole(i))
    reset(line=6000, most=1, code=429, size=32 * MB); i = take(); s, t, n, e = wait(i); want("only 1 line allowed", s == "done", f"{s} in {t:.0f} s {e}"); want("the file is whole", whole(i))
if part("breaks"):
    reset(line=3000, breaks=3); i = take(); s, t, n, e = wait(i); want("every line breaks off after 3 MB", s == "done", f"{s} in {t:.0f} s, {asked[0]} questions {e}"); want("the file is whole", whole(i))
if part("moves"):
    reset(line=4000); i = take("/go/", headers={"Authorization": "secret", "X-Site": "yes"}); time.sleep(4); C.gone = True; s, t, n, e = wait(i)
    want("the link leads elsewhere, and somewhere else halfway", s == "done", f"{s} in {t:.0f} s {e}"); want("the file is whole", whole(i))
    want("the first server isn't asked for every piece", sum(p[0].startswith("/go/") for p in told) <= 40 and sum(p[0].startswith("/go/") for p in told) < len(told), [sum(p[0].startswith("/go/") for p in told), len(told)])
    want("a key is only for the first server", not any(p[1] for p in told if p[0].startswith("/film/")) and any(p[1] for p in told if p[0].startswith("/go/"))); want("the rest does go along", all(p[2] == "yes" for p in told))
if part("pause"):
    reset(line=500); i = take(); time.sleep(12); j = job(i); call(f"/api/jobs/{j['id']}/pause", {}); time.sleep(1.5); a = job(i)["progress"]; n = len(now); time.sleep(2); want("paused: all lines stop", n == 0 and len(now) == 0, n)
    call(f"/api/jobs/{j['id']}/resume", {}); time.sleep(1.5); want("goes on where it was", job(i)["progress"] >= a - 5 and a > 10, (a, job(i)["progress"])); s, t, n, e = wait(i); want("and is whole", s == "done" and whole(i), s)
if part("two"):
    reset(line=800); i, k = take(), take(); time.sleep(20); n = top[0]; a, b = wait(i), wait(k); want("two at the same time: 16 lines together", a[0] == b[0] == "done" and n <= 16, n); want("both whole", whole(i) and whole(k))
if part("chosen"):
    setting(lines=1); reset(line=20000, size=32 * MB); i = take(); s, t, n, e = wait(i); want("one line, as chosen", s == "done" and top[0] == 1, top[0]); want("the file is whole", whole(i))
    setting(lines=8); reset(line=3000); i = take(); s, t, n, e = wait(i); want("eight lines, as chosen", s == "done" and top[0] == 8, top[0]); setting(lines=0)
if part("again"):
    reset(line=700); i = take(); wait(i); whole(i); reset(same=True, line=700); i = take(); time.sleep(3); n = top[0]; s, t, x, e = wait(i); want("the next one from there starts with as many as helped", s == "done" and n >= 8, (n, f"{t:.0f} s")); want("the file is whole", whole(i))
# ---- watching
def long(i, sec=301): c = sqlite3.connect(W + "/data/library.db", timeout=20); c.execute("update items set duration=? where id=?", (sec, i)); c.commit(); c.close()
def source(i): long(i); return call(f"/api/items/{i}/source", {})
def read(u, a=0, n=None, rate=None, z=None):
    """Reads as a player does. rate: MB/s it plays at, None = as fast as it comes"""
    r = urllib.request.urlopen(urllib.request.Request(u, headers={"Range": f"bytes={a}-" + (str(z) if z else "")}), timeout=60); t = time.time(); got = bytearray(); stops = 0
    while n is None or len(got) < n:
        w = time.time(); b = r.read(65536); stops += max(0, time.time() - w - .3)
        if not b: break
        got += b
        if rate: time.sleep(max(0, t + len(got) / MB / rate - time.time()))
    r.close(); return bytes(got), time.time() - t, stops, r
if part("watch"):
    # (96 MB in 301 s: 0.8 MB/s is comfortable)
    reset(line=150); i = take(download=False); s = source(i); want("the player gets Lumen's own address", "/stream/film/" in (s.get("fast") or "") and s["url"].startswith(S()), s.get("fast")); f = s["fast"]
    b, t, w, r = read(f, 0, 20 * MB); want("0.15 MB/s a line isn't enough: more come", top[0] >= 7 and t < 35, f"20 MB in {t:.0f} s over {top[0]} lines (one: {20/.15:.0f} s)"); want("every byte right", b == DATA[:len(b)]); want("never more than 8", top[0] <= 8, top[0])
    b, t, w, r = read(f, 70 * MB, 10 * MB); want("after a jump right away as many", t < 18, f"10 MB in {t:.1f} s"); want("every byte right", b == DATA[70 * MB:70 * MB + len(b)])
    b, t, w, r = read(f, 96 * MB - 5000); want("the end of the file", b == DATA[-5000:], len(b)); b, t, w, r = read(f, 100, z=199); want("a small part", b == DATA[100:200] and r.headers["content-range"] == f"bytes 100-199/{96*MB}", r.headers["content-range"])
    time.sleep(2); want("nothing goes on when the player stops", len(now) == 0, len(now))
    reset(line=30000); i = take(download=False); f = source(i)["fast"]; b, t, w, r = read(f, 0, 60 * MB); want("a fast line: only one, one question", top[0] == 1 and asked[0] == 1, (top[0], asked[0], f"{t:.1f} s")); want("every byte right", b == DATA[:len(b)])
    reset(line=300, breaks=1); i = take(download=False); f = source(i)["fast"]; b, t, w, r = read(f, 0, 30 * MB); want("lines that break off", b == DATA[:30 * MB] and top[0] > 2, f"{len(b)/MB:.0f} MB in {t:.0f} s")
    reset(line=1500); i = take("/go/", False, {"Authorization": "secret"}); f = source(i)["fast"]; b, t, w, r = read(f, 0, 12 * MB); C.gone = True; c, t, w, r = read(f, 12 * MB, 12 * MB); want("a link that leads elsewhere, and has run out there", b + c == DATA[:24 * MB]); want("a key is only for the first server", not any(p[1] for p in told if p[0].startswith("/film/")))
    class No(urllib.request.HTTPRedirectHandler):
        def redirect_request(s, *a): return None
    for lie in ("list", "whole"):
        reset(lie=lie); i = take(download=False); s = source(i)
        try: urllib.request.build_opener(No).open(urllib.request.Request(s["fast"], headers={"Range": "bytes=0-"}), timeout=30); c = 200, ""
        except urllib.error.HTTPError as e: c = e.code, e.headers.get("location")
        want(f"something odd ({lie}): the player gets the link itself", c == (307, s["url"]), c)
    setting(lines=1); i = take(download=False); want("one line chosen: the player does it itself", not source(i).get("fast")); setting(lines=0)
if part("three"):
    for code in (503, 403): reset(line=300, most=3, code=code); i = take(download=False); f = source(i)["fast"]; b, t, w, r = read(f, 0, 30 * MB); want(f"no more than 3 allowed ({code})", b == DATA[:30 * MB] and top[0] <= 3 and t < 45, f"{len(b)/MB:.0f} MB in {t:.0f} s")
if part("other"):   # what helped the last time isn't always right
    reset(line=300); i = take(download=False); f = source(i)["fast"]; read(f, 0, 12 * MB); reset(same=True, line=30000); i = take(download=False); f = source(i)["fast"]; b, t, w, r = read(f, 0, 60 * MB); want("a fast line this time: one again", top[0] == 1, (top[0], asked[0])); want("every byte right", b == DATA[:len(b)])
    reset(line=300); i = take(download=False); f = source(i)["fast"]; read(f, 0, 12 * MB); reset(same=True, line=300, most=3); i = take(download=False); f = source(i)["fast"]; b, t, w, r = read(f, 0, 30 * MB); want("no more than 3 allowed this time", b == DATA[:len(b)] and top[0] <= 3 and t < 55, f"{t:.0f} s")
if part("list"):    # a film as a list of small pieces (m3u8)
    os.makedirs(W + "/hls", exist_ok=True)
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=25", "-t", "160", "-c:v", "libx264", "-preset", "ultrafast", "-b:v", "2500k", "-g", "50", "-hls_time", "4", "-hls_list_size", "0", "-f", "hls", W + "/hls/film.m3u8"], check=True)
    took = {}
    for n in (1, 0):
        setting(lines=n); reset(line=300); N[0] += 1; i = call("/api/discover/take", {"title": f"List {n}", "download": True, "meta_type": "movie", "meta_id": f"zzl{n}", "stream": {"kind": "direct", "url": f"{S()}/hls/film.m3u8?{n}"}})["item"]
        s, t, x, e = wait(i, 260); took[n] = t; f = call(f"/api/items/{i}").get("file") or ""; f = f if f.startswith("/") else W + "/media/" + f
        long_ = float(subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", f], capture_output=True, text=True).stdout or 0)
        want("one piece at a time" if n else "eight pieces at a time", s == "done" and top[0] == (1 if n else 8) and abs(long_ - 160) < 1, f"{s} in {t:.0f} s, {top[0]} at the same time, {long_:.0f} s of film {e}")
    want("a good deal faster", took[0] < took[1] / 2.5, took); setting(lines=0)
if part("room"):
    reset(line=400); i = take(download=False); d = take(); time.sleep(5); a = job(d)["progress"]; b, t, w, r = read(source(i)["fast"], 0, 12 * MB); n = (job(d)["progress"] - a) / 100 * 96 / t; want("a download makes room while you watch", n < 0.9, f"{n:.1f} MB/s (without: {4*.4:.1f} or more)"); call(f"/api/jobs/{job(d)['id']}/cancel", {})
if part("tunnel"):   # no internet for forty seconds, over one line and over more
    for line, what in ((30000, "one line"), (300, "more lines")):
        reset(line=line); i = take(download=False); f = source(i)["fast"]; n = 40 * MB if line > 1000 else 14 * MB
        def tunnel(): time.sleep(.6 if line > 1000 else 14); C.dead = True; time.sleep(40); C.dead = False
        threading.Thread(target=tunnel, daemon=True).start(); b, t, w, r = read(f, 0, n); want(f"forty seconds in a tunnel ({what}): it goes on", b == DATA[:n] and t > 38, f"{len(b)/MB:.0f} MB in {t:.0f} s, at most {top[0]} lines")
    reset(line=2000); i = take(); time.sleep(4); C.dead = True; time.sleep(40); C.dead = False; s, t, x, e = wait(i); want("a download too", s == "done" and whole(i), f"{s} {e}")
print("ALL GOOD" if not bad else f"NOT GOOD {bad}"); print("".join(l for l in open(W + "/log", errors="replace") if "panick" in l)); eng.terminate()

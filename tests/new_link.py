#!/usr/bin/env python3
"""A film whose link has run out is downloaded with a new link from the add-ons:  python3 tests/new_link.py target/debug/lumen"""
import http.server, json, os, shutil, sqlite3, subprocess, sys, threading, time, urllib.request
EXE = os.path.abspath(sys.argv[1]); W = "/tmp/lumen-new-link"; PORT, AD = 8735, 9979; B, A = f"http://127.0.0.1:{PORT}", f"http://127.0.0.1:{AD}"
shutil.rmtree(W, ignore_errors=True); os.makedirs(W + "/data"); os.makedirs(W + "/m")
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30", "-f", "lavfi", "-i", "sine", "-t", "20", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", W + "/film.mkv"], check=True)
FILM = open(W + "/film.mkv", "rb").read(); GOOD = [True]; asked = []
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s, *a): pass
    def out(s, b, c=200, t="application/json", h={}):
        s.send_response(c); s.send_header("content-type", t); s.send_header("content-length", str(len(b)))
        for k, v in h.items(): s.send_header(k, v)
        s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        asked.append(s.path)
        if s.path == "/manifest.json": return s.out(json.dumps({"id": "t.links", "name": "Links", "version": "1", "types": ["movie"], "resources": ["stream"], "idPrefixes": ["tt"], "catalogs": []}).encode())
        if s.path.startswith("/stream/"):
            l = [{"name": "Links\n1080p", "title": "Film.2025.1080p.WEB.mkv", "url": f"{A}/old/also-gone.mkv"}, {"name": "Links\n720p", "title": "Film.2025.720p.WEB.mkv", "url": f"{A}/new/film.mkv", "behaviorHints": {"proxyHeaders": {"request": {"X-Key": "open"}}}}]
            return s.out(json.dumps({"streams": l if GOOD[0] else l[:1]}).encode())
        if s.path.startswith("/new/") and s.headers.get("x-key") == "open":
            r = s.headers.get("range")
            if not r: return s.out(FILM, t="video/x-matroska")
            a, b = r[6:].split("-"); a = int(a); b = min(int(b or len(FILM) - 1), len(FILM) - 1)
            return s.out(FILM[a:b + 1], 206, "video/x-matroska", {"content-range": f"bytes {a}-{b}/{len(FILM)}"})
        s.out(b"gone", 404)
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", AD), H).serve_forever, daemon=True).start()
env = dict(os.environ, LUMEN_HEADLESS="1", LUMEN_NO_BROWSER="1", LUMEN_DATA=W + "/data", LUMEN_PORT=str(PORT), LUMEN_MEDIA_DIR=W + "/m")
P = subprocess.Popen([EXE], env=env, stdout=open(W + "/log", "w"), stderr=subprocess.STDOUT)
def call(p, b=None): return json.loads(urllib.request.urlopen(urllib.request.Request(B + p, data=None if b is None else json.dumps(b).encode(), headers={"content-type": "application/json"}), timeout=60).read())
try:
    for _ in range(100):
        try: call("/api/info"); break
        except Exception: time.sleep(.2)
    call("/api/addons", {"url": A + "/manifest.json"})
    c = sqlite3.connect(W + "/data/library.db", timeout=20)
    for i, m in ((501, "tt0000001"), (502, "tt0000002")): c.execute("insert into items(id,source_id,url,title,meta_type,meta_id,added_at) values(?,null,?,?,?,?,1)", (i, f"{A}/old/{i}.mkv", f"The Film {i}", "movie", m))
    c.commit()
    def get(i):
        call(f"/api/items/{i}/download", {})
        for _ in range(200):
            j = [j for j in call("/api/jobs") if j["item_id"] == i]
            if j and j[0]["status"] in ("done", "error"): return j[0]
            time.sleep(.2)
        return j
    j = get(501); it = call("/api/items/501"); print(j["status"], j["error"], it["url"], it["file"])
    assert j["status"] == "done" and it["url"] == A + "/new/film.mkv" and os.path.getsize(it["file"]) == len(FILM)
    GOOD[0] = False; j = get(502); print(j["status"], j["error"]); assert j["status"] == "error" and "pick a source" in j["error"]
    print("ALL GOOD")
finally: P.terminate()

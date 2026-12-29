"""Stremio's own site (built from github.com/Stremio/stremio-web) with Lumen as the program around it, in a browser: does it find
its server, play a video over the web and one from a torrent, jump, pause, change tracks and subtitles, and go on to the end?
usage: stremio.py SITE_BUILD_DIR [PREVIEW]      (made-up add-on, made-up people who share; nothing from the internet)"""
import base64, http.server, json, os, re, shutil, subprocess, sys, threading, time, urllib.parse, urllib.request, zlib
from playwright.sync_api import sync_playwright
SITE = sys.argv[1]; APP = sys.argv[2] if len(sys.argv) > 2 else "target/debug/lumen-preview"; WEB = "https://web.stremio.com"; SHOTS = os.environ.get("SHOTS", "/tmp/s/stremio"); os.makedirs(SHOTS, exist_ok=True)
bad = []
def want(w, ok, more=""): print("ok  " if ok else "BAD ", w, "" if ok else more, flush=True); ok or bad.append(w)
def get(u, b=None, h={}):
    r = urllib.request.Request(u, data=None if b is None else json.dumps(b).encode(), headers={"content-type": "application/json", **h})
    try: x = urllib.request.urlopen(r, timeout=60); return x.status, x.read(), dict(x.headers)
    except urllib.error.HTTPError as e: return e.code, e.read(), dict(e.headers)
def mpv(p): return json.loads(get(f"http://127.0.0.1:11999/get/{p}")[1])
D = "/tmp/stremio-test"; subprocess.run(["pkill", "-f", "[-]-stremio$"]); shutil.rmtree(D, ignore_errors=True); os.makedirs(D + "/files")
subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=300", "-f", "lavfi", "-i", "sine=300:d=300", "-f", "lavfi", "-i", "sine=600:d=300", "-map", "0", "-map", "1", "-map", "2", "-metadata:s:a:0", "language=eng", "-metadata:s:a:1", "language=jpn", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", D + "/files/film.mkv"], check=True)
open(D + "/files/film.srt", "w").write("1\n00:00:01,000 --> 00:04:58,000\nHello from the harbour\n")
class Files(http.server.SimpleHTTPRequestHandler):
    def __init__(s, *a): super().__init__(*a, directory=D + "/files")
    def log_message(s, *a): pass
    def do_GET(s):
        p = s.translate_path(s.path)
        if s.path.startswith("/secret/"):
            if s.headers.get("Referer") != "https://a.example/": s.send_response(403); s.end_headers(); return
            p = s.translate_path(s.path[7:])
        if not os.path.isfile(p): s.send_response(404); s.end_headers(); return
        b = open(p, "rb").read(); r = re.match(r"bytes=(\d+)-(\d*)", s.headers.get("Range") or "")
        a, e = (int(r[1]), int(r[2]) if r[2] else len(b) - 1) if r else (0, len(b) - 1); e = min(e, len(b) - 1)
        s.send_response(206 if r else 200); s.send_header("Content-Length", str(e - a + 1)); s.send_header("Access-Control-Allow-Origin", "*"); s.send_header("Accept-Ranges", "bytes")
        if r: s.send_header("Content-Range", f"bytes {a}-{e}/{len(b)}")
        s.end_headers()
        try: s.wfile.write(b[a:e + 1])
        except OSError: pass
W = http.server.ThreadingHTTPServer(("127.0.0.1", 8101), Files); threading.Thread(target=W.serve_forever, daemon=True).start()
T = subprocess.Popen([sys.executable, os.path.join(os.path.dirname(__file__), "torrents_mock.py"), D + "/tor", "6972", "2000"], stdout=open(D + "/tor.log", "w"), stderr=subprocess.STDOUT)
for _ in range(60):
    if os.path.exists(D + "/tor/magnets.json"): break
    time.sleep(1)
time.sleep(6); magnets = json.load(open(D + "/tor/magnets.json"))
A = subprocess.Popen([APP, "--data", D + "/data", "--stremio"], stdout=open(D + "/app.log", "w"), stderr=subprocess.STDOUT, env={**os.environ, "LUMEN_DOWNLOADS": D + "/dl", "LUMEN_MEDIA_DIR": D + "/media"})
for _ in range(60):
    if "ready" in open(D + "/app.log").read(): break
    time.sleep(.5)
S = "http://127.0.0.1:11470"
hash_ = magnets["season"]["hash"]; tr = "tracker:http://127.0.0.1:6972/announce"
# the part for torrents, by itself
c, b, h = get(S + "/settings", h={"Origin": WEB}); v = json.loads(b); want("settings, for Stremio's own site", c == 200 and h.get("access-control-allow-origin") == WEB and v["values"]["cacheSize"] == 2147483648, (c, h, b[:200]))
want("not for another site", get(S + "/settings", h={"Origin": "https://a.example"})[0] == 403); want("nor under another name", get(S + "/settings", h={"Host": "a.example:11470"})[0] == 403)
get(S + "/settings", {"cacheSize": 5368709120, "cacheRoot": "/etc"}); v = json.loads(get(S + "/settings")[1])["values"]; want("a setting is kept, where files go isn't its business", v["cacheSize"] == 5368709120 and v["cacheRoot"] != "/etc", v)
c, b, _ = get(f"{S}/{hash_}/create", {"torrent": {"infoHash": hash_}, "peerSearch": {"sources": ["dht:" + hash_, tr], "min": 40, "max": 200}, "guessFileIdx": {"season": 1, "episode": 2}}); v = json.loads(b); f = v["files"][v["guessedFileIdx"]]["name"] if v.get("guessedFileIdx") is not None else v; want("the right episode in a season", c == 200 and "S01E02" in str(f), f)
i = v["guessedFileIdx"]; c, b, h = get(f"{S}/{hash_}/{i}", h={"Range": "bytes=100000-100999"}); want("a piece from the middle of it", c == 206 and len(b) == 1000 and h.get("content-range", "").startswith("bytes 100000-100999/"), (c, len(b), h))
v = json.loads(get(f"{S}/{hash_}/{i}/stats.json")[1]); want("how it is", "S01E02" in v["streamName"] and v["streamLen"] > 1e6 and v["peers"] >= 1, {k: v[k] for k in v if k != "files"})
exe = next(n for n, x in enumerate(v["files"]) if x["name"].endswith(".exe")); want("no programs", get(f"{S}/{hash_}/{exe}")[0] == 500)
c, b, _ = get(S + "/opensubHash?" + urllib.parse.urlencode({"videoUrl": f"{S}/{hash_}/{i}"})); r = json.loads(b)["result"] or {}; want("the number subtitle sites know it by", re.fullmatch("[0-9a-f]{16}", r.get("hash", "")) and r["size"] == v["streamLen"], b)
want("subtitles as a page wants them", get(S + "/subtitles.vtt?from=" + urllib.parse.quote("http://127.0.0.1:8101/film.srt", safe=""))[1].startswith(b"WEBVTT\n\n1\n00:00:01.000 --> 00:04:58.000\nHello"))
c, b, _ = get(S + "/proxy/" + urllib.parse.urlencode([("d", "http://127.0.0.1:8101"), ("h", "Referer:https://a.example/")]) + "/secret/film.srt"); want("a site that wants a header", c == 200 and b"harbour" in b, (c, b[:80]))
import sqlite3; q = sqlite3.connect(f"file:{D}/data/library.db?mode=ro", uri=True); want("nothing of it in Lumen's library", q.execute("select count(*) from items").fetchone()[0] == 0 and q.execute("select count(*) from torrents").fetchone()[0] == 0)

def stream(o): return urllib.parse.quote(base64.b64encode(zlib.compress(json.dumps(o).encode())).decode(), safe="")
META = {"id": "tt9000001", "type": "movie", "name": "The Quiet Harbour", "description": "A made-up film.", "poster": "", "releaseInfo": "2020"}
SHELL = """(() => { const l = new Set(); const c = window.chrome || (window.chrome = {}); window.__said = []; window.__window = null;
 c.webview = { postMessage: m => { window.__said.push(m); window.__q = (window.__q || Promise.resolve()).then(() => fetch('http://127.0.0.1:11999/hear', { method: 'POST', body: m })).catch(() => {}); }, addEventListener: (t, f) => l.add(f), removeEventListener: (t, f) => l.delete(f) };
 setInterval(async () => { try { for (const m of await (await fetch('http://127.0.0.1:11999/out')).json()) { const o = JSON.parse(m); if ('window' in o) window.__window = o.window; else l.forEach(f => f({ data: m })); } } catch (e) {} }, 60); })()"""
with sync_playwright() as p:
    b = p.chromium.launch(args=["--disable-features=LocalNetworkAccessChecks,PrivateNetworkAccessSendPreflights", "--no-sandbox"])
    x = b.new_context(viewport={"width": 832, "height": 384}, device_scale_factor=2, is_mobile=True, has_touch=True, service_workers="block", user_agent="Mozilla/5.0 (Linux; Android 16; SM-S926B; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/143.0.0.0 Mobile Safari/537.36")
    x.add_init_script(SHELL)
    def site(r):
        u = urllib.parse.urlparse(r.request.url); f = os.path.join(SITE, u.path.lstrip("/") or "index.html")
        r.fulfill(path=f) if os.path.isfile(f) else r.fulfill(status=404)
    def rest(r):
        u = r.request.url; cors = {"access-control-allow-origin": "*", "access-control-allow-headers": "*"}
        if u.startswith(WEB): return site(r)
        if u.startswith("http://127.0.0.1"): return r.continue_()
        if "api.strem.io" in u: return r.fulfill(json={"result": None}, headers=cors)
        if "/meta/movie/tt9000001" in u: return r.fulfill(json={"meta": META}, headers=cors)
        if "/catalog/" in u: return r.fulfill(json={"metas": [META]}, headers=cors)
        r.abort()
    x.route("**/*", rest)
    g = x.new_page(); errors = []; g.on("pageerror", lambda e: errors.append(str(e)))
    def shot(n): g.screenshot(path=f"{SHOTS}/{n}.png")
    def said(m): return [json.loads(t)["args"] for t in g.evaluate("window.__said") if '"mpv-' in t and m in t]
    def until(f, s=20):
        for _ in range(int(s * 5)):
            try:
                if f(): return True
            except Exception: pass
            g.wait_for_timeout(200)
        return False
    g.goto(WEB + "/"); g.wait_for_timeout(5000); shot("1-home"); want("the site opens", "Quiet Harbour" in g.content() or "Stremio" in g.title(), g.title())
    want("it knows its program", until(lambda: any('"app-ready"' in t for t in g.evaluate("window.__said"))))
    g.goto(WEB + "/#/settings"); g.wait_for_timeout(2500); shot("2-settings")
    # a film over the web
    g.goto(WEB + "/#/player/" + stream({"url": "http://127.0.0.1:8101/film.mkv", "name": "Test", "behaviorHints": {}})); g.reload()
    want("a video from the web plays", until(lambda: float(mpv("time-pos") or 0) > 1.5, 30), open(D + "/app.log").read()[-600:]); want("and the window knows", until(lambda: g.evaluate("window.__window") == 1)); g.wait_for_timeout(1500); shot("3-film")
    want("the page is see-through over it", g.evaluate("getComputedStyle(document.body).backgroundColor") == "rgba(0, 0, 0, 0)", g.evaluate("getComputedStyle(document.body).backgroundColor"))
    g.mouse.move(400, 200); g.wait_for_timeout(400); shot("4-buttons"); print("   ", re.sub(r"\s+", " ", g.inner_text("body"))[:200])
    g.keyboard.press("Space"); want("pause", until(lambda: mpv("pause") == "yes")); want("the window knows that too", until(lambda: g.evaluate("window.__window") == 2)); g.keyboard.press("Space"); want("and on", until(lambda: mpv("pause") == "no"))
    t = float(mpv("time-pos")); g.keyboard.press("ArrowRight"); want("forward", until(lambda: float(mpv("time-pos")) > t + 8), (t, mpv("time-pos")))
    want("both languages are there", until(lambda: len(json.loads(mpv("track-list"))) == 3))
    g.evaluate("window.chrome.webview.postMessage(JSON.stringify({id:0,type:6,args:['mpv-command',['loadfile','file:///etc/hostname']]}))"); g.wait_for_timeout(1200); want("a file of the device's isn't opened", "hostname" not in str(mpv("path")), mpv("path"))
    g.evaluate("window.chrome.webview.postMessage(JSON.stringify({id:0,type:6,args:['mpv-set-prop',['log-file','/tmp/stremio-test/leak']]}))"); g.wait_for_timeout(500); want("nor is one written", not os.path.exists("/tmp/stremio-test/leak"))
    g.evaluate("location.hash = '#/'"); want("away from it: it stops", until(lambda: g.evaluate("window.__window") == 0)); g.wait_for_timeout(1000); shot("5-back")
    # from a torrent, with subtitles
    g.goto(WEB + "/#/player/" + stream({"infoHash": hash_, "fileIdx": i, "announce": [tr], "name": "Torrent", "subtitles": [{"id": "a", "lang": "eng", "url": "http://127.0.0.1:8101/film.srt"}]})); g.reload()
    want("a video from a torrent plays", until(lambda: float(mpv("time-pos") or 0) > 1.5, 60), open(D + "/app.log").read()[-800:]); g.wait_for_timeout(2500); g.mouse.move(400, 210); g.wait_for_timeout(300); shot("6-torrent")
    d = float(mpv("duration")); g.evaluate(f"window.chrome.webview.postMessage(JSON.stringify({{id:0,type:6,args:['mpv-set-prop',['time-pos',{d - 4}]]}}))"); want("to the end of it", until(lambda: mpv("idle-active") == "yes", 40), mpv("time-pos")); g.wait_for_timeout(1500); shot("7-end")
    want("nothing broke in the page", not [e for e in errors if "chrome" in e or "webview" in e], errors[:3]); print("    page errors:", errors[:4]); b.close()
want("still nothing in Lumen's library", q.execute("select count(*) from items").fetchone()[0] == 0)
print("\n".join(open(D + "/app.log").read().split("\n")[-12:]))
A.terminate(); T.terminate(); print("ALL GOOD" if not bad else "NOT GOOD", bad)

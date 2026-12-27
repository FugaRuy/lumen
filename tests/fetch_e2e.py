#!/usr/bin/env python3
"""Downloads by Lumen itself (src/fetch.rs), against a pretend YouTube on this computer:
  python3 tests/fetch_e2e.py target/debug/lumen
  python3 tests/fetch_e2e.py --serve http://10.0.2.2:9977      only the pretend YouTube (for the phone test)
Video ids: vid… = normal, move… = its links stop working halfway (another network), refuse… = nothing works (yt-dlp's turn)."""
import http.server, json, os, shutil, sqlite3, subprocess, sys, threading, time, urllib.request
from urllib.parse import urlparse, parse_qs
SERVE = sys.argv[1] == "--serve"; EXE = os.path.abspath(sys.argv[1]); W = "/tmp/lumen-fetch-e2e"; PORT, YT = 8731, 9977
B, Y = f"http://127.0.0.1:{PORT}", sys.argv[2] if SERVE else f"http://127.0.0.1:{YT}"
shutil.rmtree(W, ignore_errors=True); os.makedirs(W + "/m")
def ff(*a): subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *a], check=True)
print("making the test video and sounds")
LONG = 200
for h, w in ((1080, 1920), (720, 1280), (360, 640)):
    ff("-f", "lavfi", "-i", f"testsrc2=size={w}x{h}:rate=30", "-t", str(LONG), "-vf", "noise=alls=12:allf=t", "-c:v", "libx264", "-preset", "ultrafast", "-b:v", f"{h * 3}k", "-g", "60", "-an", f"{W}/m/v{h}.mp4")
ff("-f", "lavfi", "-i", "sine=440", "-t", str(LONG), "-c:a", "aac", "-b:a", "128k", f"{W}/m/a140.m4a")
ff("-f", "lavfi", "-i", "sine=440", "-t", str(LONG), "-c:a", "libopus", "-b:a", "160k", f"{W}/m/a251.webm")
ff("-i", f"{W}/m/v720.mp4", "-i", f"{W}/m/a140.m4a", "-c", "copy", f"{W}/m/movie.mkv")
ff("-i", f"{W}/m/a140.m4a", "-c:a", "libmp3lame", f"{W}/m/talk.mp3")
ff("-f", "lavfi", "-i", "color=red:s=400x400", "-frames:v", "1", f"{W}/m/cover.jpg")
FILES = {"1080": "v1080.mp4", "720": "v720.mp4", "360": "v360.mp4", "140": "a140.m4a", "251": "a251.webm"}
size = lambda f: os.path.getsize(f"{W}/m/{f}")
asked, first, moved = [], {}, {}
KBPS = [0]
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def out(s, b, c=200, t="application/json", h={}):
        s.send_response(c); s.send_header("content-type", t); s.send_header("content-length", str(len(b)))
        for k, v in h.items(): s.send_header(k, v)
        s.end_headers()
        try:
            for i in range(0, len(b), 65536):
                if KBPS[0] and c == 206: time.sleep(65536 / 1024 / KBPS[0])
                s.wfile.write(b[i:i + 65536])
        except OSError: pass
    def do_POST(s):
        q = json.loads(s.rfile.read(int(s.headers["content-length"]))); ep = s.path.split("/v1/")[1].split("?")[0]; time.sleep(0.15)
        if ep == "visitor_id": return s.out(json.dumps({"responseContext": {"visitorData": "V"}}).encode())
        if ep == "next": return s.out(json.dumps({"x": [{"chapterRenderer": {"title": {"simpleText": t}, "timeRangeStartMillis": a * 1000}} for a, t in ((0, "Hello"), (60, "The middle"), (150, "The end"))] * 2}).encode())
        if ep == "search": return s.out(json.dumps({"c": [{"musicResponsiveListItemRenderer": {"flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Something"}]}}}, {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "The Low Tide"}]}}}], "playlistItemData": {"videoId": "vidfound001"}}}]}).encode())
        if ep != "player": return s.out(b"{}")
        i, c = q["videoId"], q["context"]["client"]["clientName"]
        if i.startswith("refuse") or c != "VISIONOS": return s.out(json.dumps({"playabilityStatus": {"status": "LOGIN_REQUIRED", "reason": "Sign in to confirm you’re not a bot"}}).encode())
        moved[i] = moved.get(i, 0) + 1
        u = lambda k: f"{Y}/v/{i}/{moved[i]}?itag={k}&clen={size(FILES[k])}"
        s.out(json.dumps({"playabilityStatus": {"status": "OK"}, "videoDetails": {"title": "A video: with / signs", "author": "Harbour Films", "lengthSeconds": str(LONG)},
            "captions": {"playerCaptionsTracklistRenderer": {"captionTracks": [{"baseUrl": f"{Y}/cap?lang=en", "languageCode": "en", "name": {"simpleText": "English"}, "isTranslatable": True}]}},
            "streamingData": {"adaptiveFormats": [
                {"itag": 140, "url": u("140"), "mimeType": 'audio/mp4; codecs="mp4a.40.2"', "bitrate": 128000}, {"itag": 251, "url": u("251"), "mimeType": 'audio/webm; codecs="opus"', "bitrate": 160000},
                *({"itag": int(k), "url": u(k), "mimeType": 'video/mp4; codecs="avc1.64"', "width": int(k) * 16 // 9, "height": int(k), "fps": 30, "bitrate": int(k) * 3000} for k in ("1080", "720", "360"))]}}).encode())
    def do_GET(s):
        p = urlparse(s.path); q = {k: v[0] for k, v in parse_qs(p.query).items()}
        if p.path.startswith("/api/skipSegments"):
            return s.out(json.dumps([{"videoID": i, "segments": [{"segment": [70, 100], "category": "sponsor", "videoDuration": LONG}]} for i in ("vidsponsor1",)]).encode())
        if p.path == "/cap": return s.out(b"WEBVTT\n\n00:00:10.000 --> 00:00:12.000\nfirst\n\n00:01:20.000 --> 00:01:22.000\nin the ad\n\n00:02:00.000 --> 00:02:02.000\nlast\n", t="text/vtt")
        if p.path == "/cover.jpg": return s.out(open(f"{W}/m/cover.jpg", "rb").read(), t="image/jpeg")
        if p.path == "/page": return s.out(b"<html>hello</html>", t="text/html")
        asked.append((time.time(), p.path, s.headers.get("range")))
        if p.path.startswith("/v/"):
            _, _, i, n = p.path.split("/"); f = FILES[q["itag"]]
            first.setdefault(i, []).append(1)
            if i.startswith("move") and n == "1" and len(first[i]) > 9: return s.out(b"", 403)
        else:
            f = p.path[1:]
            if f == "secret.mkv":
                if s.headers.get("x-key") != "open": return s.out(b"", 403)
                f = "movie.mkv"
        d = open(f"{W}/m/{f}", "rb").read(); r = s.headers.get("range")
        t = "application/octet-stream" if f.endswith("mkv") else "audio/mpeg" if f.endswith("mp3") else "video/mp4"
        if not r: return s.out(d, t=t)
        a, b = r[6:].split("-"); a = int(a); b = min(int(b or len(d) - 1), len(d) - 1)
        s.out(d[a:b + 1], 206, t, {"content-range": f"bytes {a}-{b}/{len(d)}"})
if SERVE: print("ready", flush=True); http.server.ThreadingHTTPServer(("", YT), H).serve_forever()
threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", YT), H).serve_forever, daemon=True).start()

env = {**os.environ, "LUMEN_HEADLESS": "1", "LUMEN_DATA": W + "/data", "LUMEN_PORT": str(PORT), "LUMEN_MEDIA_DIR": W + "/media", "LUMEN_YT_API": Y, "LUMEN_SB_API": Y, "LUMEN_NO_BROWSER": "1"}
log = open(W + "/log", "w"); eng = [None]
def start():
    eng[0] = subprocess.Popen([EXE], env=env, stdout=log, stderr=log)
    for _ in range(100):
        try: return urllib.request.urlopen(B + "/api/info", timeout=2).read()
        except Exception: time.sleep(0.2)
    raise SystemExit("the engine didn't start: " + open(W + "/log").read()[-2000:])
def call(p, body=None, method=None):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"}, method=method or ("POST" if body is not None else "GET"))
    return json.loads(urllib.request.urlopen(r, timeout=60).read() or b"null")
def add(url, title, **k):
    call("/api/add", {"source_url": url, "title": "Test " + title, "kind": "video", "thumb": "", "entries": [{"url": url, "title": title, **k}], "selected": [], "download": False, "preset": "", "follow": False, "auto_max": None})
    return next(i for i in call("/api/items?limit=200") if i["url"] == url)["id"]
def song(url, title):
    # (what adding an album does, without asking YouTube Music about it)
    i = add(url, title, audio=True); db = sqlite3.connect(W + "/data/library.db", timeout=20)
    db.execute("UPDATE items SET section='music', is_audio=1, artist='The Low Tide', album='Harbour', track=3, thumb=? WHERE id=?", (Y + "/cover.jpg", i)); db.commit(); db.close()
    return i
def item(i):
    db = sqlite3.connect(W + "/data/library.db", timeout=20); r = db.execute("SELECT status, file, subs FROM items WHERE id=?", (i,)).fetchone(); db.close()
    return {"status": r[0], "file": r[1], "subs": json.loads(r[2] or "[]")}
def job(i): return [j for j in call("/api/jobs") if j["item_id"] == i][-1]
def go(i, preset="", secs=60):
    t = time.time(); asked.clear()
    call(f"/api/items/{i}/download", {"preset": preset})
    start = None
    while time.time() - t < secs:
        j = job(i)
        if start is None and j["progress"] > 0: start = time.time() - t
        if j["status"] in ("done", "error"): break
        time.sleep(0.03)
    print(f"  {preset or 'best':10} started after {start if start is not None else -1:.2f} s, ready after {time.time() - t:.2f} s: {j['status']} {j['error']}")
    assert j["status"] == "done", open(W + "/log").read()[-1500:]
    return item(i), start
def look(f): return json.loads(subprocess.run(["ffprobe", "-v", "error", "-show_format", "-show_streams", "-show_chapters", "-of", "json", f], capture_output=True, check=True).stdout)
def left(): return [os.path.join(d, x) for r in ("/media", "/data/getting") for d, _, l in os.walk(W + r) for x in l if x.startswith(".lumen") or r != "/media"]
start()
try:
    print("a video"); i = add("https://www.youtube.com/watch?v=vidplain001", "A video: with / signs", thumb=Y + "/cover.jpg")
    it, s = go(i); p = look(it["file"]); assert s < 2.5, s
    v = next(x for x in p["streams"] if x["codec_type"] == "video"); a = next(x for x in p["streams"] if x["codec_type"] == "audio")
    assert (v["codec_name"], v["height"], a["codec_name"]) == ("h264", 1080, "aac"), (v, a)
    assert abs(float(p["format"]["duration"]) - LONG) < 1 and [c["tags"]["title"] for c in p["chapters"]] == ["Hello", "The middle", "The end"], p["chapters"]
    assert p["format"]["tags"]["title"] == "A video: with / signs" and p["format"]["tags"]["artist"] == "Harbour Films", p["format"]["tags"]
    assert it["file"].endswith("A video_ with _ signs [vidplain001].mp4") and [x["lang"] for x in it["subs"]] == ["en"], it
    print("a video with a sponsor in it"); i = add("https://www.youtube.com/watch?v=vidsponsor1", "Sponsored")
    it, _ = go(i, "720"); p = look(it["file"]); print("   ", p["format"]["duration"], [(c["start_time"], c["tags"]["title"]) for c in p["chapters"]])
    assert abs(float(p["format"]["duration"]) - (LONG - 30)) < 2.5 and next(x for x in p["streams"] if x["codec_type"] == "video")["height"] == 720
    t = open(it["subs"][0]["path"]).read(); assert "in the ad" not in t and "00:01:30.000 --> 00:01:32.000" in t, t
    print("songs")
    for n, (kind, codec) in enumerate((("mp3", "mp3"), ("m4a", "aac"), ("opus", "opus"), ("flac", "flac"))):
        i = song(f"https://music.youtube.com/watch?v=vidsong000{n}", f"Song {kind}")
        it, s = go(i, "music-" + kind); p = look(it["file"]); tags = {k.lower(): v for k, v in {**p["format"].get("tags", {}), **p["streams"][0].get("tags", {})}.items()}
        assert p["streams"][0]["codec_name"] == codec and it["file"].endswith("." + kind) and tags["title"] == f"Song {kind}" and tags["artist"] == "The Low Tide" and tags["album"] == "Harbour" and tags["track"] == "3", (it["file"], tags)
        assert any(x["codec_type"] == "video" for x in p["streams"]), f"no cover in {kind}: {[x['codec_name'] for x in p['streams']]}"
    print("a song from a Spotify list"); i = song("spotify:spotify:track:1|Someone - Something", "Something"); it, _ = go(i, "music-mp3")
    print("another network halfway"); i = add("https://www.youtube.com/watch?v=movednet001", "Moved"); it, _ = go(i); assert moved["movednet001"] >= 2; look(it["file"])
    print("paused, Lumen closed, and on"); KBPS[0] = 1500; i = add("https://www.youtube.com/watch?v=vidpause001", "Paused")
    call(f"/api/items/{i}/download", {})
    while job(i)["progress"] < 25: time.sleep(0.1)
    j = job(i); print(f"    {j['progress']:.0f} %, {j['speed']}, {j['eta']} left, {j['stage']}"); assert j["speed"] and j["eta"]
    call(f"/api/jobs/{j['id']}/pause", {}); time.sleep(0.6); assert job(i)["status"] == "paused"; n = len(asked); time.sleep(1); assert len(asked) == n
    eng[0].terminate(); eng[0].wait(); start(); assert item(i)["status"] == "paused"; KBPS[0] = 0; asked.clear()
    before = sum(sum(json.load(open(f"{W}/data/getting/{i}/{x}.json"))["have"]) for x in ("video", "sound")) / (size("v1080.mp4") + size("a140.m4a")); print(f"    {before * 100:.0f} % is kept"); assert before * 100 >= j["progress"] - 0.5
    call(f"/api/jobs/{job(i)['id']}/resume", {})
    while job(i)["status"] not in ("done", "error"): time.sleep(0.05)
    got = [x for x in asked if x[1].startswith("/v/") and x[2] != "bytes=0-16383" and not x[2].endswith("1023")]
    need = -(-size("v1080.mp4") // (4 << 20)) + -(-size("a140.m4a") // (4 << 20)); print(f"    {len(got)} of {need} pieces after going on"); assert job(i)["status"] == "done" and len(got) < need; look(item(i)["file"])
    print("cancelled"); KBPS[0] = 1500; i = add("https://www.youtube.com/watch?v=vidcancel01", "Cancelled"); call(f"/api/items/{i}/download", {})
    while job(i)["progress"] < 10: time.sleep(0.1)
    call(f"/api/jobs/{job(i)['id']}/cancel", {}); time.sleep(1); KBPS[0] = 0; assert item(i)["status"] == "remote"
    print("plain files"); i = add(Y + "/movie.mkv", "The Movie"); it, s = go(i); assert open(it["file"], "rb").read() == open(f"{W}/m/movie.mkv", "rb").read() and it["file"].endswith("The Movie.mkv") and s < 1, it["file"]
    i = add(Y + "/talk.mp3", "Episode 1", audio=True); it, s = go(i, "audio"); assert it["file"].endswith("Episode 1.mp3") and s < 1
    print("left behind:", left()); assert not left()
    print("ALL GOOD")
finally:
    eng[0].terminate()
    print(open(W + "/log").read()[-1500:])

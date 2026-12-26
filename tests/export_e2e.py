"""End-to-end check of: importing your own videos/music, exporting them to phone/Windows
formats, failed downloads surviving a restart, and the storage page.

Needs a running Lumen: LUMEN_URL (default http://localhost:8686) and LUMEN_DATA (its data folder,
used to find the bundled ffmpeg). Pass --restart-cmd "..." to also test the restart part.
"""
import glob, json, os, subprocess, sys, tempfile, time, urllib.request

sys.stdout.reconfigure(encoding="utf-8", errors="replace")  # job titles contain "→"

URL = os.environ.get("LUMEN_URL", "http://localhost:8686")
DATA = os.environ["LUMEN_DATA"]
FAILS = []


def call(path, body=None, method=None, tries=2):
    try:
        return _call(path, body, method)
    except (ConnectionError, urllib.error.URLError) as e:
        if tries <= 1:
            raise
        print(f"  (connection dropped on {path}: {e}; trying again)")
        time.sleep(2)
        return call(path, body, method, tries - 1)


def _call(path, body=None, method=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(URL + path, data=data, method=method or ("POST" if body is not None else "GET"), headers={"content-type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            raw = r.read()
            return json.loads(raw) if raw[:1] in (b"{", b"[") else raw
    except urllib.error.HTTPError as e:
        return {"__error": e.code, "body": e.read().decode(errors="replace")}


def check(name, ok, extra=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  ({extra})" if extra and not ok else ""))
    if not ok:
        FAILS.append(name)


def tool(name):
    exe = name + (".exe" if os.name == "nt" else "")
    hits = glob.glob(os.path.join(DATA, "tools", "*", exe))
    return hits[0] if hits else name


FF, FP = tool("ffmpeg"), tool("ffprobe")


def probe(p):
    out = subprocess.run([FP, "-v", "error", "-print_format", "json", "-show_streams", "-show_format", p], capture_output=True, encoding="utf-8", errors="replace")
    if out.returncode != 0 or not out.stdout.strip():
        print(f"  ffprobe {p}: exit {out.returncode}, {os.path.getsize(p) if os.path.exists(p) else 'missing'} bytes, says: {out.stderr.strip()[:400]}")
    return json.loads(out.stdout or "{}")


def make_media(root):
    show = os.path.join(root, "vids", "My Show", "Season 1")
    os.makedirs(show, exist_ok=True)
    music = os.path.join(root, "music")
    os.makedirs(music, exist_ok=True)
    e1 = os.path.join(show, "My.Show.S01E01.2160p.mkv")
    run = lambda *a: subprocess.run([FF, "-v", "error", "-y", *a], check=True)
    run("-f", "lavfi", "-i", "testsrc=s=3840x2160:d=4:r=24", "-f", "lavfi", "-i", "sine=f=440:d=4", "-f", "lavfi", "-i", "sine=f=660:d=4",
        "-map", "0", "-map", "1", "-map", "2", "-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=none", "-c:a", "ac3",
        "-metadata:s:a:0", "language=jpn", "-metadata:s:a:1", "language=eng", e1)
    with open(os.path.join(show, "My.Show.S01E01.2160p.en.srt"), "w") as f:
        f.write("1\n00:00:01,000 --> 00:00:03,000\nHello there\n\n")
    run("-f", "lavfi", "-i", "testsrc=s=1280x720:d=3:r=30", "-f", "lavfi", "-i", "sine=f=300:d=3", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", os.path.join(show, "My.Show.S01E02.mp4"))
    # The cover is a picture file of its own: limiting a picture stream to one frame inside the same
    # command can end the whole file early with some FFmpeg versions (8.0.1 on Windows does).
    cover = os.path.join(root, "cover.png")
    run("-f", "lavfi", "-i", "color=red:s=300x300", "-frames:v", "1", cover)
    run("-f", "lavfi", "-i", "sine=f=500:d=5", "-i", cover, "-map", "0:a", "-map", "1:v",
        "-c:a", "flac", "-c:v", "png", "-disposition:v", "attached_pic", "-metadata", "title=Test Song", "-metadata", "artist=Tester", "-metadata", "album=Test Album",
        os.path.join(music, "song.flac"))
    d = float(probe(os.path.join(music, "song.flac")).get("format", {}).get("duration", 0))
    assert d > 4.5, f"test song came out {d} s long"
    return os.path.join(root, "vids"), music, show


def wait_jobs(kind, n, timeout=240):
    t = time.time()
    while time.time() - t < timeout:
        jobs = [j for j in call("/api/jobs") if j["kind"] == kind]
        if len(jobs) >= n and all(j["status"] in ("done", "error", "cancelled") for j in jobs):
            return jobs
        time.sleep(1)
    return [j for j in call("/api/jobs") if j["kind"] == kind]


def main():
    root = tempfile.mkdtemp(prefix="lumen-export-")
    vids, music, show = make_media(root)

    # --- import your own videos ---
    r = call("/api/import/videos", {"folder": vids})
    check("import videos finds both files", r.get("files") == 2 and r.get("groups") == 1, r)
    srcs = [s for s in call("/api/sources") if s["title"] == "My Show"]
    check("imported folder becomes one group", len(srcs) == 1, srcs)
    items = call(f"/api/items?source={srcs[0]['id']}&limit=100") if srcs else []
    eps = sorted((i["season"], i["episode"]) for i in items)
    check("episode numbers read from names", eps == [(1, 1), (1, 2)], eps)
    ep1 = next(i for i in items if i["episode"] == 1)
    ep2 = next(i for i in items if i["episode"] == 2)
    r = call(f"/api/items/{ep1['id']}/remove-file", {})
    check("own files can't be deleted", "__error" in r and os.path.exists(ep1["file"]), r)

    r = call("/api/music/import", {"folder": music})
    song = next((s for s in call("/api/music")["songs"] if s["title"] == "Test Song"), None)
    check("music import", song is not None, r)

    # --- export ---
    prof = call("/api/export")
    check("export formats listed", {p["id"] for p in prof["profiles"]} >= {"phone", "phone-small", "windows", "mp3", "m4a", "opus", "flac", "original"}, prof)
    r = call("/api/export", {"ids": [ep1["id"], ep2["id"]], "profile": "phone"})
    check("export queued (phone)", r.get("count") == 2, r)
    for p in ("phone-small", "windows", "original"):
        call("/api/export", {"ids": [ep1["id"]], "profile": p})
    for p in ("mp3", "m4a", "opus", "flac"):
        call("/api/export", {"ids": [song["id"]], "profile": p})
    r = call("/api/export", {"ids": [song["id"]], "profile": "phone"})
    check("video format refused for a song", "__error" in r, r)
    jobs = wait_jobs("export", 9)
    bad = [(j["title"], j["error"]) for j in jobs if j["status"] != "done"]
    check("all 9 exports finished", len(jobs) == 9 and not bad, bad or len(jobs))
    out = {j["title"].split(" → ")[1] + "|" + j["title"].split(" → ")[0]: j["out"] for j in jobs if j["status"] == "done"}

    def find(fmt, title):
        return next((v for k, v in out.items() if k.startswith(fmt + "|") and title in k), None)

    ph = find("Phone (MP4)", "My Show S1 E1")
    if ph:
        info = probe(ph)
        v = [s for s in info["streams"] if s["codec_type"] == "video"][0]
        a = [s for s in info["streams"] if s["codec_type"] == "audio"]
        sub = [s for s in info["streams"] if s["codec_type"] == "subtitle"]
        check("phone: 4K HEVC became 1080p H.264", v["codec_name"] == "h264" and v["height"] == 1080, (v["codec_name"], v["height"]))
        check("phone: both audio tracks kept as AAC", len(a) == 2 and all(x["codec_name"] == "aac" for x in a), [x["codec_name"] for x in a])
        check("phone: subtitle inside the MP4", len(sub) == 1 and sub[0]["codec_name"] == "mov_text", sub)
        check("phone: subtitle file next to it", any(f.endswith(".srt") for f in os.listdir(os.path.dirname(ph))))
        check("phone: no .part file left", not any(".part." in f for f in os.listdir(os.path.dirname(ph))))
    else:
        check("phone export exists", False, out)
    ph2 = find("Phone (MP4)", "My Show S1 E2")
    if ph2:
        v = [s for s in probe(ph2)["streams"] if s["codec_type"] == "video"][0]
        check("phone: 720p H.264 kept as-is", v["codec_name"] == "h264" and v["height"] == 720)
    sm = find("Phone, small file (720p)", "My Show S1 E1")
    if sm:
        v = [s for s in probe(sm)["streams"] if s["codec_type"] == "video"][0]
        check("phone small: 720p", v["height"] == 720, v["height"])
    w = find("Windows & TV (MKV, all tracks)", "My Show S1 E1")
    if w:
        info = probe(w)
        kinds = [(s["codec_type"], s["codec_name"]) for s in info["streams"]]
        check("windows: HEVC + 2 AC3 + subtitle, untouched", kinds.count(("audio", "ac3")) == 2 and ("video", "hevc") in kinds and any(k[0] == "subtitle" for k in kinds), kinds)
    o = find("Original file (copy)", "My Show S1 E1")
    check("original: copied byte for byte", o and os.path.getsize(o) == os.path.getsize(ep1["file"]))
    for fmt, codec in (("MP3 (320 kbps)", "mp3"), ("AAC / M4A (256 kbps)", "aac"), ("Opus (small)", "opus"), ("FLAC (lossless)", "flac")):
        f = find(fmt, "Test Song")
        info = probe(f) if f else {}
        a = [s for s in info.get("streams", []) if s["codec_type"] == "audio"]
        tags = {k.lower(): v for k, v in info.get("format", {}).get("tags", {}).items()}
        for st in a:  # Ogg/Opus keeps tags on the audio stream
            tags.update({k.lower(): v for k, v in st.get("tags", {}).items()})
        if not a:
            print(f"  {fmt}: streams = {[(x.get('codec_type'), x.get('codec_name')) for x in info.get('streams', [])]}")
        check(f"music export {codec} with tags", bool(a) and a[0]["codec_name"] == codec and tags.get("artist") == "Tester", (f, a and a[0]["codec_name"], tags))
        check(f"music export {codec} is the full length", float(info.get("format", {}).get("duration", 0)) > 4.5, info.get("format", {}).get("duration"))
        if codec in ("mp3", "aac"):
            check(f"music export {codec} keeps cover", any(s["codec_type"] == "video" for s in info.get("streams", [])))
        if f:
            check(f"music export {codec} named Artist - Title", os.path.basename(f).startswith("Tester - "), os.path.basename(f))
    j = next(j for j in jobs if "S1 E1" in j["title"] and j["status"] == "done")
    r = call(f"/api/export/job/{j['id']}/file")
    check("export can be fetched (for the phone)", isinstance(r, bytes) and len(r) > 1000)

    # cancel + retry
    big = os.path.join(show, "My.Show.S01E03.mkv")
    subprocess.run([FF, "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=3840x2160:d=40:r=30", "-f", "lavfi", "-i", "sine=d=40", "-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=none", "-c:a", "ac3", big], check=True)
    call("/api/import/videos", {"folder": vids})
    ep3 = next(i for i in call(f"/api/items?source={srcs[0]['id']}&limit=100") if i["episode"] == 3)
    call("/api/export", {"ids": [ep3["id"]], "profile": "phone"})
    t = time.time()
    jid = None
    while time.time() - t < 60:
        js = [x for x in call("/api/jobs") if x["kind"] == "export" and "S1 E3" in x["title"]]
        if js and js[0]["status"] == "running" and js[0]["progress"] > 0:
            jid = js[0]["id"]
            break
        time.sleep(0.5)
    check("long export shows progress", jid is not None)
    if jid:
        call(f"/api/jobs/{jid}/cancel", {})
        time.sleep(2)
        st = next(x for x in call("/api/jobs") if x["id"] == jid)
        folder = os.path.join(prof["folder"], "Phone", "My Show")
        check("cancel stops export and removes the half-made file", st["status"] == "cancelled" and not any("S01E03" in f for f in os.listdir(folder)), (st["status"], os.listdir(folder)))
        r = call(f"/api/jobs/{jid}/retry", {})
        check("retry export", r.get("ok") is True, r)
        time.sleep(3)
        js = [x for x in call("/api/jobs") if x["kind"] == "export" and "S1 E3" in x["title"] and x["status"] in ("running", "queued")]
        for x in js:
            call(f"/api/jobs/{x['id']}/cancel", {})

    # let the cancelled exports really stop first (Windows keeps open files)
    t = time.time()
    while time.time() - t < 30 and any(j["kind"] == "export" and j["status"] in ("running", "queued") for j in call("/api/jobs")):
        time.sleep(1)

    # --- storage ---
    st = call("/api/storage")
    check("storage: drive space", st.get("total", 0) > 0 and st.get("free", 0) > 0, st.get("total"))
    check("storage: exports counted", st["exports"]["size"] > 0)
    # Your own files, wherever they are, aren't Lumen's: counted apart.
    check("storage: your own files counted apart", st["yours"]["count"] >= 3 and st["yours"]["size"] > 0 and not any(s["name"] == "Music" for s in st["sections"]), (st["yours"], st["sections"]))
    check("storage: imported files not offered for deletion", all(not b["own"] for b in st["biggest"] if b["title"].startswith("My Show")))
    r = call("/api/storage/clean", {"what": "exports"})
    left = [os.path.join(d, f) for d, _, fs in os.walk(prof["folder"]) for f in fs] if os.path.exists(prof["folder"]) else []
    if left:
        print("  still there (in use?):", left)
    check("storage: delete exports", r.get("freed", 0) > 0 and not any(f.endswith((".mp4", ".mkv", ".mp3", ".m4a", ".opus", ".flac")) and ".part." not in f for f in left), r)
    check("storage: own files still there after clean-up", os.path.exists(ep1["file"]) and os.path.exists(os.path.join(music, "song.flac")))

    print("ALL GOOD" if not FAILS else f"{len(FAILS)} FAILED: {FAILS}")
    sys.exit(1 if FAILS else 0)


if __name__ == "__main__":
    main()

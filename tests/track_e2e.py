"""End-to-end tracking test against tests/track_mock.py (pretend AniList, MyAnimeList, Trakt).

Start the mock on MOCK_PORT, and Lumen with LUMEN_TRACK_MOCK=http://127.0.0.1:MOCK_PORT.
Env: LUMEN_URL, LUMEN_DATA, MOCK_URL. --offline-cmd/--online-cmd are run to stop/start the mock.
"""
import sys as _s; _s.stdout.reconfigure(encoding="utf-8", errors="replace")
import json, os, sqlite3, struct, subprocess, sys, time, urllib.request, zlib

URL = os.environ.get("LUMEN_URL", "http://localhost:8686")
MOCK = os.environ["MOCK_URL"]
DATA = os.environ["LUMEN_DATA"]
FAILS = []


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *a, **k):
        return None


def call(path, body=None, method=None, base=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request((URL if base is None else base) + path, data=data, method=method or ("POST" if body is not None else "GET"), headers={"content-type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            raw = r.read()
            return json.loads(raw) if raw[:1] in (b"{", b"[") else raw.decode(errors="replace")
    except urllib.error.HTTPError as e:
        return {"__error": e.code, "body": e.read().decode(errors="replace")}


def check(name, ok, extra=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  ({extra})" if extra and not ok else ""))
    if not ok:
        FAILS.append(name)


def wait(fn, secs=20):
    t = time.time()
    while time.time() - t < secs:
        v = fn()
        if v:
            return v
        time.sleep(0.5)
    return fn()


def png():
    raw = b"\x00\xff\x00\x00"
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def state():
    return call("/state", base=MOCK)


def main():
    # ---- connect all three ----
    for svc, cid, sec in (("anilist", "al-client", ""), ("mal", "mal-client", ""), ("trakt", "trakt-client", "trakt-secret")):
        r = call(f"/api/track/{svc}/keys", {"client_id": cid, "client_secret": sec})
        check(f"{svc}: keys saved", r.get("ok") is True, r)
    home = call("/api/track")
    check("keys are never sent back", "al-client" not in json.dumps(home) and "trakt-secret" not in json.dumps(home))

    r = call("/api/track/anilist/connect", {})
    check("anilist: sign-in page address", "client_id=al-client" in r.get("url", "") and "response_type=token" in r["url"], r)
    opener = urllib.request.build_opener(NoRedirect)
    try:
        opener.open(r["url"])
        loc = ""
    except urllib.error.HTTPError as e:
        loc = e.headers["Location"]
    token = loc.split("access_token=")[1].split("&")[0] if "access_token=" in loc else ""
    page = call(loc.split("#")[0], base="") if loc else ""
    check("anilist: callback page reads the token", isinstance(page, str) and "access_token" in page and "/api/track/anilist/token" in page)
    r = call("/api/track/anilist/token", {"token": token})
    check("anilist: connected", r.get("user") == "ruy_al", r)
    r = call("/api/track/anilist/token", {"token": "wrong"})
    check("anilist: a bad token is refused", "__error" in r)
    call("/api/track/anilist/token", {"token": token})

    r = call("/api/track/mal/connect", {})
    try:
        opener.open(r["url"])
        loc = ""
    except urllib.error.HTTPError as e:
        loc = e.headers["Location"]
    page = call(loc, base="") if loc else ""
    check("mal: sign-in with PKCE", isinstance(page, str) and "MyAnimeList connected" in page and "ruy_mal" in page, page[:300] if isinstance(page, str) else page)
    page2 = call(loc, base="") if loc else ""
    check("mal: a used sign-in link can't be reused", isinstance(page2, str) and "Not connected" in page2)

    r = call("/api/track/trakt/connect", {})
    check("trakt: device code shown", r.get("code") == "ABCD1234" and "trakt.tv/activate" in r.get("url", ""), r)
    t = wait(lambda: next((x for x in call("/api/track")["services"] if x["id"] == "trakt" and x["connected"] and x["user"]), None), 20)
    check("trakt: connected after approving", t is not None and t["user"] == "ruy_trakt", t)

    # ---- manga: local manga with 3 chapters ----
    info = call("/api/info")
    md = os.path.join(info["media_dir"], "Local manga", "Test Manga")
    for c in ("Ch 1", "Ch 2", "Ch 3"):
        os.makedirs(os.path.join(md, c), exist_ok=True)
        for k in (1, 2):
            open(os.path.join(md, c, f"{k}.png"), "wb").write(png())
    lb = call("/api/manga/src/local/browse")
    it = next(x for x in lb["items"] if x["title"] == "Test Manga")
    m = call("/api/manga/open", {"src": "local", "url": it["url"], "title": "Test Manga", "library": True})
    mid = m["id"]
    chs = sorted(call(f"/api/manga/m/{mid}")["chapters"], key=lambda c: c["num"] or 0)
    check("3 local chapters", len(chs) == 3, len(chs))

    found = call(f"/api/track/search?svc=anilist&kind=manga&q=test")
    check("anilist search", found and found[0]["id"] == 101 and found[0]["total"] == 3, found)
    r = call("/api/track/links", {"source": mid, "season": -1, "service": "anilist", "remote": found[0]})
    check("link to AniList marks chapter 1 read (you read it there)", r.get("marked") == 1, r)
    chs = sorted(call(f"/api/manga/m/{mid}")["chapters"], key=lambda c: c["num"] or 0)
    check("chapter 1 now read here", chs[0]["read"] if "read" in chs[0] else chs[0].get("watched"), chs[0])

    found = call(f"/api/track/search?svc=mal&kind=manga&q=test")
    r = call("/api/track/links", {"source": mid, "season": -1, "service": "mal", "remote": found[0]})
    check("link to MAL puts it on your list", state()["mal"]["entries"].get("301", {}).get("num_chapters_read") == 1 and state()["mal"]["entries"]["301"]["status"] == "reading", state()["mal"])

    call(f"/api/items/{chs[1]['id']}/progress", {"position": 2, "duration": 2, "watched": True})
    ok = wait(lambda: state()["anilist"]["entries"]["101"]["progress"] == 2 and state()["mal"]["entries"]["301"]["num_chapters_read"] == 2, 15)
    check("reading chapter 2 moves AniList and MAL to 2", ok, state())
    call("/api/manga/chapters", {"ids": [chs[2]["id"]], "action": "read"})
    ok = wait(lambda: state()["anilist"]["entries"]["101"] == {"status": "COMPLETED", "progress": 3, "score": 0} and state()["mal"]["entries"]["301"]["status"] == "completed", 15)
    check("last chapter → completed on both", ok, state())

    links = call(f"/api/track/links/{mid}")["links"]
    al = next(l for l in links if l["service"] == "anilist")
    call(f"/api/track/link/{al['id']}", {"score": 8.5})
    check("score set by hand", state()["anilist"]["entries"]["101"]["score"] == 85, state()["anilist"])
    call("/api/manga/chapters", {"ids": [chs[2]["id"]], "action": "unread"})
    call("/api/manga/chapters", {"ids": [chs[0]["id"]], "action": "read"})
    time.sleep(4)
    check("progress never goes backwards", state()["anilist"]["entries"]["101"]["progress"] == 3)

    # ---- anime/show: imported videos ----
    import tempfile
    vd = tempfile.mkdtemp(prefix="trk-")
    os.makedirs(os.path.join(vd, "My Show"))
    for e in (1, 2):
        open(os.path.join(vd, "My Show", f"My.Show.S01E0{e}.mkv"), "wb").write(b"\x1aE\xdf\xa3 not really a video")
    call("/api/import/videos", {"folder": vd})
    src = next(s for s in call("/api/sources") if s["title"] == "My Show")
    eps = sorted(call(f"/api/items?source={src['id']}&limit=50"), key=lambda i: i["episode"])
    lk = call(f"/api/track/links/{src['id']}")
    check("show dialog knows it's a show", lk["kind"] == "anime" and lk["seasons"] == [1], lk)
    found = call(f"/api/track/search?svc=anilist&kind=anime&q=my%20show")
    call("/api/track/links", {"source": src["id"], "season": -1, "service": "anilist", "remote": found[0]})
    check("new anime goes on the list as planned", state()["anilist"]["entries"]["201"]["status"] == "PLANNING", state()["anilist"]["entries"].get("201"))
    call(f"/api/items/{eps[1]['id']}/progress", {"position": 100, "duration": 100, "watched": True})
    ok = wait(lambda: state()["anilist"]["entries"]["201"] == {"status": "CURRENT", "progress": 2, "score": 0}, 15)
    check("watching episode 2 → watching, 2/12", ok, state()["anilist"]["entries"].get("201"))

    # ---- Trakt: items with IMDb ids ----
    db = sqlite3.connect(os.path.join(DATA, "library.db"), timeout=10)
    db.execute("UPDATE items SET meta_type='series', meta_id='tt0944947:1:1' WHERE id=?", (eps[0]["id"],))
    db.commit()
    call("/api/items/bulk", {"ids": [eps[0]["id"]], "action": "watched"})
    ok = wait(lambda: any(h["shows"] and h["shows"][0]["ids"]["imdb"] == "tt0944947" for h in state()["trakt"]["history"]), 15)
    check("watched episode goes into Trakt history", ok, state()["trakt"])
    db.execute("UPDATE items SET meta_type='movie', meta_id='tt7000001', watched=0 WHERE id=?", (eps[1]["id"],))
    db.commit()
    r = call("/api/track/trakt/pull", {})
    check("Trakt history marks movies watched here", r.get("marked") == 1, r)

    # ---- what you watched elsewhere shows on the page of a show that isn't in the library ----
    h = call("/api/discover/have/tt7000009")
    check("episodes from Trakt are marked on a show's page", h.get("tt7000009:1:1", {}).get("watched") and h.get("tt7000009:1:2", {}).get("watched"), h)

    # ---- Trakt's tokens last a day and can be exchanged once: several questions at once don't sign you out ----
    import threading
    a = json.loads(db.execute("SELECT value FROM settings WHERE key='kv:track:trakt'").fetchone()[0])
    was = state()["trakt"].get("refreshed", 0)
    a["expires"] = int(time.time()) + 100
    db.execute("UPDATE settings SET value=? WHERE key='kv:track:trakt'", (json.dumps(a),)); db.commit()
    l = [threading.Thread(target=lambda: call("/api/track/trakt/pull", {})) for _ in range(5)]
    [x.start() for x in l]; [x.join() for x in l]
    st = state()["trakt"]
    check("one new token for five questions, still signed in", st.get("refreshed", 0) == was + 1 and not st.get("refused") and next(x for x in call("/api/track")["services"] if x["id"] == "trakt")["connected"], st)
    call("/api/track/trakt/pull", {})
    check("a token of a day isn't exchanged at every question", state()["trakt"].get("refreshed", 0) == was + 1, state()["trakt"])

    # ---- by hand to a lower number, and it stays that way ----
    call(f"/api/track/link/{al['id']}", {"progress": 1})
    call("/api/track/sync", {})
    check("score of 8.5 stays 8.5 when the count changes", state()["anilist"]["entries"]["101"]["score"] == 85, state()["anilist"])

    # ---- offline: changes wait, then go out ----
    off = os.environ.get("MOCK_STOP")
    if off:
        subprocess.run(off, shell=True)
        time.sleep(1)
        db.execute("UPDATE items SET meta_id='tt0944947:1:2' WHERE id=?", (eps[1]["id"],))
        db.execute("UPDATE items SET watched=0 WHERE id=?", (eps[1]["id"],))
        db.commit()
        call("/api/items/bulk", {"ids": [eps[1]["id"]], "action": "watched"})
        time.sleep(5)
        w = call("/api/track")["waiting"]
        check("offline: updates wait in the queue", w >= 1, w)
        subprocess.Popen(os.environ["MOCK_START"], shell=True)
        time.sleep(2)
        r = call("/api/track/sync", {})
        check("back online: queue sent", r.get("waiting") == 0, r)
        st = state()
        check("…and it reached Trakt", any(h["shows"] and h["shows"][0]["seasons"][0]["episodes"][0]["number"] == 2 for h in st["trakt"]["history"]), st["trakt"])

    call("/api/track/mal/disconnect", {})
    check("disconnect", not next(x for x in call("/api/track")["services"] if x["id"] == "mal")["connected"])
    print("ALL GOOD" if not FAILS else f"{len(FAILS)} FAILED: {FAILS}")
    sys.exit(1 if FAILS else 0)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Torrents: looking inside, choosing, two with the same name, deleting, no room, nobody there, odd links.
   python3 tests/torrents.py target/debug/lumen   (needs aria2c, ffmpeg, and to be root: it makes a small disk)"""
import base64, hashlib, json, os, shutil, signal, sqlite3, subprocess, sys, time, urllib.request, urllib.error
EXE = os.path.abspath(sys.argv[1]); W = "/tmp/lumen-tor"; PORT, TR = 8734, 6971; T = W + "/tiny"; HERE = os.path.dirname(os.path.abspath(__file__))
subprocess.run(["umount", T], capture_output=True); shutil.rmtree(W, ignore_errors=True); os.makedirs(T)
rig = subprocess.Popen([sys.executable, HERE + "/torrents_mock.py", W + "/t", str(TR)], stdout=subprocess.PIPE, text=True, start_new_session=True)
rig.stdout.readline(); time.sleep(4); M = json.load(open(W + "/t/magnets.json"))
B = f"http://127.0.0.1:{PORT}"; fails = []; eng = [None]; DATA = W + "/data"; MEDIA = W + "/media"
def start(media=MEDIA, data=DATA):
    global MEDIA, DATA; MEDIA, DATA = media, data
    env = {**os.environ, "LUMEN_HEADLESS": "1", "LUMEN_DATA": data, "LUMEN_PORT": str(PORT), "LUMEN_MEDIA_DIR": media, "LUMEN_NO_BROWSER": "1"}
    eng[0] = subprocess.Popen([EXE], env=env, stdout=open(W + "/log", "a"), stderr=subprocess.STDOUT)
    for _ in range(100):
        try: urllib.request.urlopen(B + "/api/info", timeout=2).read(); break
        except Exception: time.sleep(0.2)
    else: raise SystemExit("the engine didn't start: " + open(W + "/log").read()[-2000:])
    for _ in range(60):
        if call("/api/torrents/status").get("engine"): return
        time.sleep(.3)
def stop(): eng[0].send_signal(signal.SIGTERM); eng[0].wait()
def call(p, body=None, method=None, t=140):
    r = urllib.request.Request(B + p, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json"}, method=method or ("POST" if body is not None else "GET"))
    try: return json.loads(urllib.request.urlopen(r, timeout=t).read() or b"null")
    except urllib.error.HTTPError as e: return {"error": e.read().decode()[:300]}
def rows(where="1"): db = sqlite3.connect(DATA + "/library.db", timeout=20); db.row_factory = sqlite3.Row; r = [dict(x) for x in db.execute(f"SELECT * FROM items WHERE {where} ORDER BY id")]; db.close(); return r
def check(what, ok, more=""): print(("ok    " if ok else "WRONG ") + what + ("" if ok else f"  {more}"), flush=True); ok or fails.append(what)
def until(f, sec=60):
    t = time.time()
    while time.time() - t < sec:
        if f(): return True
        time.sleep(.4)
    return False
def tor(k): return next((t for t in call("/api/torrents") if t["hash"] == M[k]["hash"]), None)
def look(k): return call("/api/torrents/inspect", {"url": M[k]["magnet"]})
def files(k): return [os.path.join(d, f) for d, _, l in os.walk(tor(k)["folder"]) for f in l]
def same(path, k):
    name = os.path.basename(path)
    for d, _, l in os.walk(f"{W}/t/seed/{k}"):
        if name in l: return hashlib.md5(open(path, "rb").read()).digest() == hashlib.md5(open(f"{d}/{name}", "rb").read()).digest()
    return False
try:
    start()
    v = look("season"); f = v.get("files", [])
    check("a magnet shows what's inside", len(f) == 10, v)
    names = [x["path"] for x in f]
    check("in order: 2 before 10", names.index(next(n for n in names if "E02" in n)) < names.index(next(n for n in names if "E10" in n)), names)
    exe = next(x for x in f if x["path"].endswith(".exe")); check("a program isn't chosen, and says why", not exe["selected"] and exe["reason"], exe)
    smp = next(x for x in f if "sample" in x["path"].lower()); check("nor is the sample", not smp["selected"], smp)
    r = call("/api/torrents/add", {"hash": v["hash"], "files": [x["idx"] for x in f if x["selected"]] + [exe["idx"]]}); check("it starts", "error" not in r, r)
    check("all six episodes come in", until(lambda: sum(x["status"] == "done" for x in rows("url LIKE 'torrent:%'")) >= 6), rows("url LIKE 'torrent:%'"))
    l = rows("url LIKE 'torrent:%'"); check("named and numbered", [(x["title"], x["season"], x["episode"]) for x in l][:2] == [("One", 1, 1), ("One", 1, 2)], [(x["title"], x["season"], x["episode"]) for x in l])
    check("nothing that wasn't chosen is left", until(lambda: not any(x.endswith((".exe", ".nfo", "sample.mp4")) for x in files("season")), 10), files("season"))
    # another one with exactly the same name
    v = look("season2"); r = call("/api/torrents/add", {"hash": v["hash"], "files": [x["idx"] for x in v["files"] if x["selected"]]}); check("another with the same name starts", "error" not in r, r)
    check("and comes in", until(lambda: (tor("season2") or {}).get("finished"), 60), tor("season2"))
    check("in a folder of its own", tor("season")["folder"] != tor("season2")["folder"], tor("season")["folder"])
    check("the first one is still whole", all(same(x, "season") for x in files("season")), [x for x in files("season") if not same(x, "season")])
    r = call(f"/api/torrents/{M['season2']['hash']}?files=true", method="DELETE"); check("deleting one …", "error" not in r, r); time.sleep(1)
    check("… leaves the other's files", len(files("season")) == 7 and all(same(x, "season") for x in files("season")), files("season"))
    # looked up again
    v = look("season"); check("one you have says so", v.get("already") is True, v.get("already"))
    # names that try to get out of the folder
    v = call("/api/torrents/inspect", {"file": base64.b64encode(open(W + "/t/dots.torrent", "rb").read()).decode()})
    if "error" not in v: call("/api/torrents/add", {"hash": v["hash"], "files": [x["idx"] for x in v["files"]]}); time.sleep(2)
    check("a file can't get out of its folder", not any("evil" in f for d, _, l in os.walk(W) if "/t/" not in d for f in l if os.path.join(d, f).count("Torrents") == 0), v)
    print("      dots:", json.dumps(v)[:300])
    if "error" not in v: call(f"/api/torrents/{v['hash']}?files=true", method="DELETE"); check("deleting it leaves the rest", len(files("season")) == 7)
    # odd links
    for what, u in [("a new kind (v2)", M["v2"]["magnet"]), ("half a magnet", "magnet:?xt=urn:btih:abc"), ("a page instead of a torrent", f"http://127.0.0.1:{TR}/page.torrent.html"), ("no server", "http://127.0.0.1:1/x.torrent")]:
        r = call("/api/torrents/inspect", {"url": u}); check(f"{what}: says what's wrong", "error" in r and len(r["error"]) < 180, r); print("      ", r)
    r = call("/api/torrents/inspect", {"file": base64.b64encode(b"hello").decode()}); print("       not a torrent file:", r)
    # nobody has it
    v = call("/api/torrents/inspect", {"file": base64.b64encode(open(W + "/t/nobody.torrent", "rb").read()).decode()}); check("a .torrent file works without people", len(v.get("files", [])) == 1, v)
    call("/api/torrents/add", {"hash": v["hash"], "files": [0]}); time.sleep(5); print("       nobody:", {k: tor("nobody").get(k) for k in ("state", "peers", "done", "total", "eta", "error")}); print("      ", call("/api/downloads") if False else "")
    r = call(f"/api/torrents/{v['hash']}/pause", {}); check("pause", tor("nobody")["state"] == "paused", tor("nobody")["state"]); call(f"/api/torrents/{v['hash']}/resume", {}); check("resume", until(lambda: tor("nobody")["state"] == "live", 5), tor("nobody")["state"])
    call(f"/api/torrents/{v['hash']}?files=true", method="DELETE"); check("gone", tor("nobody") is None and not rows(f"url LIKE 'torrent:{v['hash']}%'"))
    # many files, and only some
    v = look("many"); check("700 files", len(v["files"]) == 700); call("/api/torrents/add", {"hash": v["hash"], "files": [3, 250]}); check("two of them come in", until(lambda: tor("many")["finished"], 30), tor("many")); time.sleep(3); check("and only those", len(files("many")) == 2, len(files("many")))
    # restart in the middle
    v = look("film"); call("/api/torrents/add", {"hash": v["hash"], "files": [0]}); time.sleep(.6); eng[0].kill(); eng[0].wait(); start()
    check("killed in the middle: it goes on", until(lambda: any(x["status"] == "done" and "Quiet Shore" in x["title"] for x in rows()), 60), tor("film")); check("and it's whole", all(same(x, "film") for x in files("film")))
    x = next(x for x in rows() if "Quiet Shore" in x["title"]); check("named", x["title"] == "The Quiet Shore (2021)", x["title"])
    stop()
    # a full phone
    subprocess.run(["mount", "-t", "tmpfs", "-o", "size=520m", "tmpfs", T], check=True); start(T + "/media", W + "/data2")
    v = look("nospace"); r = call("/api/torrents/add", {"hash": v["hash"], "files": [0]}); print("       355 MB with 545 free (keeps 150):", r)
    r2 = open(T + "/fill", "wb"); r2.write(b"x" * 390_000_000); r2.close(); r = call("/api/torrents/inspect", {"url": M["film"]["magnet"]}); r = call("/api/torrents/add", {"hash": M["film"]["hash"], "files": [0]}); check("no room for it: says so at once", "full" in str(r).lower() or "room" in str(r).lower(), r)
    time.sleep(12); t = tor("nospace"); print("       in the middle:", {k: t.get(k) for k in ("state", "done", "total", "error")}, [(x["status"], x["error"]) for x in rows()])
    os.remove(T + "/fill"); check("with room again it goes on by itself", until(lambda: (tor("nospace") or {}).get("finished"), 90), (tor("nospace"), [(x["status"], x["error"]) for x in rows()]))
finally:
    try: stop()
    except Exception: pass
    subprocess.run(["umount", T], capture_output=True); os.killpg(rig.pid, signal.SIGTERM)
print("ALL GOOD" if not fails else f"{len(fails)} WRONG: {fails}")

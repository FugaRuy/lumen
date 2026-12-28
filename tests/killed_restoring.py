#!/usr/bin/env python3
"""Lumen is killed while it puts a backup back (at the start). Next time the library is either the old one or the new one, whole.
   python3 tests/killed_restoring.py target/debug/lumen"""
import os, random, shutil, signal, sqlite3, subprocess, sys, time, urllib.request
EXE = os.path.abspath(sys.argv[1]); W = "/tmp/lumen-restoring"; PORT = 8737; R = random.Random(3); bad = 0; seen = {"old": 0, "new": 0}
env = {**os.environ, "LUMEN_HEADLESS": "1", "LUMEN_PORT": str(PORT), "LUMEN_NO_BROWSER": "1"}
def go(d): return subprocess.Popen([EXE], env={**env, "LUMEN_DATA": d, "LUMEN_MEDIA_DIR": W + "/media"}, stdout=open(W + "/log", "a"), stderr=subprocess.STDOUT)
def up(p):
    for _ in range(200):
        try: urllib.request.urlopen(f"http://127.0.0.1:{PORT}/api/info", timeout=2).read(); return True
        except Exception: time.sleep(.03)
    return False
shutil.rmtree(W, ignore_errors=True); os.makedirs(W)
for name in ("old", "new"):
    p = go(f"{W}/{name}"); up(p); p.send_signal(signal.SIGTERM); p.wait()
    c = sqlite3.connect(f"{W}/{name}/library.db"); c.executemany("INSERT INTO sources(url,title,kind) VALUES(?,?,'playlist')", [(f"{name}:{i}", f"{name} {i} " + "x" * 400) for i in range(4000)]); c.commit(); c.execute("PRAGMA journal_mode=DELETE"); c.close()
for t in range(60):
    d = W + "/d"; shutil.rmtree(d, ignore_errors=True); shutil.copytree(W + "/old", d); os.makedirs(d + "/restore"); shutil.copy(W + "/new/library.db", d + "/restore/"); open(d + "/restore/app-settings.json", "w").write('{"oled":true}'); open(d + "/restore/ready", "w").write("1")
    for _ in range(R.randint(1, 3)): p = go(d); time.sleep(R.random() * .06 + .004); p.kill(); p.wait()
    p = go(d); ok = up(p); time.sleep(.05); p.send_signal(signal.SIGTERM); p.wait()
    c = sqlite3.connect(d + "/library.db"); n = {k: c.execute("SELECT COUNT(*) FROM sources WHERE url LIKE ?", (k + ":%",)).fetchone()[0] for k in ("old", "new")}; fine = c.execute("PRAGMA quick_check").fetchone()[0] == "ok"; c.close()
    undo = os.path.exists(d + "/before-restore.db") and sqlite3.connect(d + "/before-restore.db").execute("SELECT COUNT(*) FROM sources WHERE url LIKE 'old:%'").fetchone()[0]
    good = ok and fine and n == {"old": 0, "new": 4000} and undo == 4000 and not os.path.exists(d + "/restore")
    seen["new" if n["new"] else "old"] += 1
    if not good: bad += 1; print("WRONG", t, ok, fine, n, undo, os.listdir(d))
print("60 times,", seen, "ALL GOOD" if not bad else f"{bad} WRONG")

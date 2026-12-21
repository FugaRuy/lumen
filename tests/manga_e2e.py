"""End-to-end check of Lumen's manga sources against tests/manga_mock.py (two pretend sites).
Run Lumen and the mock first. LUMEN_URL (default http://127.0.0.1:8686) and LUMEN_DATA point at the running Lumen."""
import sys as _s; _s.stdout.reconfigure(encoding="utf-8", errors="replace")
import json, os, time, urllib.request, sys
B = os.environ.get("LUMEN_URL", "http://127.0.0.1:8686")
DATA = os.environ.get("LUMEN_DATA", "")
def call(path, body=None, method=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(B + path, data=data, method=method or ("POST" if body is not None else "GET"), headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            raw = r.read(); ct = r.headers.get("content-type", "")
            return json.loads(raw) if "json" in ct else raw
    except urllib.error.HTTPError as e:
        raise SystemExit(f"{path} -> {e.code} {e.read()[:300]}")
ok = lambda c, m: print(("PASS " if c else "FAIL ") + m) or (c or sys.exit(1))

# 1. add a site by its address
d = call("/api/manga/sites/detect", {"url": "http://127.0.0.1:9941/series/alpha/"})
ok(d["detected"]["template"] == "madara", f"detected madara, dir={d['detected']['vars']['dir']}, name={d['detected']['name']}")
ok(len(d["sample"]) == 10, f"sample list has {len(d['sample'])} titles")
a = call("/api/manga/sites/add", {"def": d["def"]})
madara = a["installed"]; print("installed", madara)
d2 = call("/api/manga/sites/detect", {"url": "127.0.0.2:9942"}) if False else call("/api/manga/sites/detect", {"url": "http://127.0.0.2:9942"})
ok(d2["detected"]["template"] == "mangathemesia", "detected mangathemesia")
ts = call("/api/manga/sites/add", {"def": d2["def"], "name": "Theme Reader"})["installed"]
srcs = call("/api/manga/sources")["sources"]
ok({madara, ts} <= {s["id"] for s in srcs}, "both sites listed as sources")

# 2. browse: popular page 1 and 2, latest, search
p1 = call(f"/api/manga/src/{madara}/browse?mode=popular&page=1")
p2 = call(f"/api/manga/src/{madara}/browse?mode=popular&page=2")
ok(len(p1["items"]) == 10 and p1["has_next"] and len(p2["items"]) == 2 and not p2["has_next"], "popular paging 10 + 2")
ok(p1["items"][0]["title"] == "Alpha Story", "titles without the HOT badge")
lt = call(f"/api/manga/src/{madara}/browse?mode=latest")
ok(lt["items"][0]["title"].startswith("Filler Tale 12"), "latest list")
sr = call(f"/api/manga/src/{madara}/browse?mode=search&q=gamma")
ok([x["title"] for x in sr["items"]] == ["Gamma Saga"], "search finds Gamma Saga")
cov = call(p1["items"][0]["cover"])
ok(cov[:4] == b"\x89PNG", "cover through the picture proxy")

# 3. open each chapter-loading style
ids = {}
for it in p1["items"][:3]:
    o = call("/api/manga/open", {"src": madara, "url": it["url"], "title": it["title"]})
    m = call(f"/api/manga/m/{o['id']}")
    ids[it["title"]] = o["id"]
    print("  ", it["title"], "->", len(m["chapters"]), "chapters", [c["title"] for c in m["chapters"]], "warning:", m["warning"])
    ok(m["author"] == "Mock Author" and m["status"] == "Ongoing" and "Fantasy" in m["genres"], f"details of {it['title']}")
ok(len(call(f"/api/manga/m/{ids['Alpha Story']}")["chapters"]) == 3, "chapters in the page (alpha)")
ok(len(call(f"/api/manga/m/{ids['Beta Quest']}")["chapters"]) == 5, "chapters via ajax/chapters (beta)")
ok(len(call(f"/api/manga/m/{ids['Gamma Saga']}")["chapters"]) == 2, "chapters via admin-ajax (gamma)")
ch = call(f"/api/manga/m/{ids['Alpha Story']}")["chapters"]
ok([c["num"] for c in ch] == [1, 2, 3] and ch[0]["date"] > 0 and ch[2]["date"] > 0, "reading order, numbers and dates")

# 4. library + categories
lib = call("/api/manga/library")
ok(len(lib["manga"]) == 0, "browsed manga aren't in the library yet")
cat = call("/api/manga/cats", {"name": "Reading"})["id"]
call(f"/api/manga/m/{ids['Alpha Story']}/library", {"in": True, "cats": [cat]})
call(f"/api/manga/m/{ids['Beta Quest']}/library", {"in": True})
lib = call("/api/manga/library")
ok(len(lib["manga"]) == 2 and lib["cats"][0]["count"] == 1, "two in library, one in 'Reading'")
alpha = [m for m in lib["manga"] if m["title"] == "Alpha Story"][0]
ok(alpha["unread"] == 3 and alpha["total"] == 3, "unread count")

# 5. read online
pg = call(f"/api/manga/chapter/{ch[0]['id']}/pages")
ok(len(pg["pages"]) == 4 and not pg["local"] and pg["next"]["id"] == ch[1]["id"], "4 pages online + next chapter")
img = call(pg["pages"][0])
ok(img[:4] == b"\x89PNG", "page picture comes through with the right Referer")
call(f"/api/items/{ch[0]['id']}/progress", {"position": 3999, "duration": 4000, "watched": True})
call(f"/api/manga/chapter/{ch[0]['id']}/opened", {})
h = call("/api/manga/history")["list"]
ok(h and h[0]["manga_title"] == "Alpha Story" and h[0]["next"]["id"] == ch[1]["id"], "history with 'next chapter'")

# 6. download next 2 (CBZ), then read offline
r = call(f"/api/manga/m/{ids['Alpha Story']}/download", {"what": "2"})
ok(r["queued"] == 2, "download next 2 queued")
for _ in range(60):
    time.sleep(1)
    st = [c["status"] for c in call(f"/api/manga/m/{ids['Alpha Story']}")["chapters"]]
    if st[1] == "done" and st[2] == "done": break
ok(st == ["remote", "done", "done"], f"downloaded: {st}")
pg2 = call(f"/api/manga/chapter/{ch[1]['id']}/pages")
ok(pg2["local"] and len(pg2["pages"]) == 4, "reads from the CBZ")
ok(call(pg2["pages"][0])[:4] == b"\x89PNG", "page from CBZ")
item = call(f"/api/items/{ch[1]['id']}")
import zipfile
with zipfile.ZipFile(item["file"]) as z:  # closed again: Windows can't delete a file someone has open
    names = z.namelist(); info_xml = z.read("ComicInfo.xml")
ok("ComicInfo.xml" in names and len([n for n in names if n.endswith(".png")]) == 4, f"CBZ has 4 pages + ComicInfo.xml ({os.path.basename(item['file'])})")
ok(b"<Series>Alpha Story</Series>" in info_xml, "ComicInfo says the series")

# 7. bookmark, mark previous read
call("/api/manga/chapters", {"ids": [ch[2]["id"]], "action": "bookmark"})
call("/api/manga/chapters", {"ids": [ch[2]["id"]], "action": "read_before"})
c2 = call(f"/api/manga/m/{ids['Alpha Story']}")["chapters"]
ok([c["read"] for c in c2] == [True, True, False] and c2[2]["bookmark"], "mark previous as read + bookmark")

# 8. library update finds a new chapter
call("/api/manga/updates/run", {})
for _ in range(30):
    time.sleep(0.5)
    if not call("/api/manga/updates")["state"]["running"]: break
ok(call("/api/manga/updates")["list"] == [], "no new chapters yet")
urllib.request.urlopen("http://127.0.0.1:9941/admin/add?slug=alpha").read()
call("/api/manga/updates/run", {})
for _ in range(30):
    time.sleep(0.5)
    u = call("/api/manga/updates")
    if not u["state"]["running"]: break
ok(len(u["list"]) == 1 and u["list"][0]["title"] == "Chapter 4" and u["state"]["found"] == 1, f"update found {[x['title'] for x in u['list']]}")
lib = call("/api/manga/library")
ok([m for m in lib["manga"] if m["title"] == "Alpha Story"][0]["new"] == 1, "library shows 1 new")

# 9. migrate Alpha Story to the other site; read state follows by chapter number
s2 = call(f"/api/manga/src/{ts}/browse?mode=search&q=alpha")["items"]
ok(s2 and s2[0]["title"] == "Alpha Story", "found on the second site")
mg = call("/api/manga/migrate", {"from": ids["Alpha Story"], "src": ts, "url": s2[0]["url"], "title": s2[0]["title"]})
nm = call(f"/api/manga/m/{mg['id']}")
ok([c["read"] for c in nm["chapters"]] == [True, True, False, False] and nm["chapters"][2]["bookmark"] and nm["in_library"], f"migrated: read {[c['read'] for c in nm['chapters']]}, copied {mg['copied']}")
ok(nm["cats"] == [cat], "category came along")
lib = call("/api/manga/library")
ok(sorted(m["title"] for m in lib["manga"]) == ["Alpha Story", "Beta Quest"] and [m for m in lib["manga"] if m["title"] == "Alpha Story"][0]["src"] == ts, "old entry left the library")
tp = call(f"/api/manga/chapter/{nm['chapters'][0]['id']}/pages")
ok(len(tp["pages"]) == 3 and call(tp["pages"][0])[:4] == b"\x89PNG", "MangaThemesia pages from the reader script")

# 10. paste a link from a known site
lk = call("/api/manga/link", {"url": "http://127.0.0.1:9941/series/gamma/"})
ok(lk["src"] == madara, "pasted link opened with the right source")

# 11. local folder source
import os, shutil
info = call("/api/info"); ld = os.path.join(info["media_dir"], "Local manga", "My Comic")
os.makedirs(os.path.join(ld, "Ch 1"), exist_ok=True); os.makedirs(os.path.join(ld, "Ch 2"), exist_ok=True)
for c in ("Ch 1", "Ch 2"):
    for k in (1, 2): shutil.copy(os.path.join(DATA, "mcache", os.listdir(os.path.join(DATA, "mcache"))[0]), os.path.join(ld, c, f"{k}.png"))
lb = call("/api/manga/src/local/browse")
ok([x["title"] for x in lb["items"]] == ["My Comic"], "local folder lists My Comic")
lo = call("/api/manga/open", {"src": "local", "url": lb["items"][0]["url"], "title": "My Comic", "library": True})
lm = call(f"/api/manga/m/{lo['id']}")
ok(len(lm["chapters"]) == 2 and all(c["status"] == "done" for c in lm["chapters"]), "local chapters are already offline")

# 12. delete download & categories edit
call("/api/manga/chapters", {"ids": [ch[1]["id"]], "action": "delete"})
ok(not os.path.exists(item["file"]), "delete download removed the CBZ")
call(f"/api/manga/cats/{cat}", {"name": "Now reading"})
ok(call("/api/manga/cats")[0]["name"] == "Now reading", "rename category")
# 13. a Mihon / Tachiyomi backup
import gzip, struct
def var(x):
    o = b""
    while True:
        b = x & 0x7f; x >>= 7
        if x: o += bytes([b | 0x80])
        else: return o + bytes([b])
def fv(n, v): return var(n << 3) + var(v)
def fb(n, v): v = v.encode() if isinstance(v, str) else v; return var(n << 3 | 2) + var(len(v)) + v
def ff(n, v): return var(n << 3 | 5) + struct.pack("<f", v)
chs = b"".join(fb(16, fb(1, f"/series/beta/chapter-{k}/") + fb(2, f"Chapter {k}") + (fv(4, 1) if k <= 3 else b"") + (fv(5, 1) if k == 5 else b"") + ff(9, float(k)) + fv(10, 5 - k)) for k in range(1, 6))
m1 = fv(1, 777) + fb(2, "/series/beta/") + fb(3, "Beta Quest") + fb(5, "Someone") + chs + fv(17, 1) + fb(18, fv(1, 2) + fb(5, "Beta Quest") + fv(100, 5555)) + fv(100, 1)
m2 = fv(1, 888) + fb(2, "/comic/far-away") + fb(3, "Far Away") + fb(16, fb(1, "/comic/far-away/1") + fb(2, "Ch. 1") + fv(4, 1) + ff(9, 1.0)) + fv(100, 1)
top = fb(1, m1) + fb(1, m2) + fb(2, fb(1, "From Mihon") + fv(2, 1)) + fb(101, fb(1, "Mock Scans") + fv(2, 777)) + fb(101, fb(1, "Nowhere Comics") + fv(2, 888))
req = urllib.request.Request(B + "/api/manga/import/mihon", data=gzip.compress(top), method="POST", headers={"Content-Type": "application/octet-stream"})
imp = json.loads(urllib.request.urlopen(req, timeout=60).read())
ok(imp["manga"] == 2 and imp["matched"] == 1 and imp["read"] == 4 and imp["links"] == 1, f"backup imported: {imp}")
ok(imp["unmatched"] == [{"source": "Nowhere Comics", "count": 1}], "unmatched site listed")
libm = call("/api/manga/library")
items = libm["manga"]
beta = next(x for x in items if x["title"] == "Beta Quest")
bm = call(f"/api/manga/m/{beta['id']}")
ok(sum(c["read"] for c in bm["chapters"]) == 3 and any(c["bookmark"] for c in bm["chapters"]), "read and bookmarked chapters came along")
call(f"/api/manga/m/{beta['id']}/refresh", {})
bm = call(f"/api/manga/m/{beta['id']}")
ok(len(bm["chapters"]) == 5 and sum(c["read"] for c in bm["chapters"]) == 3, "still 3 read after refreshing from the site (no duplicates)")
cats = call("/api/manga/cats")
ok(any(c["name"] == "From Mihon" for c in cats), "category from the backup")
ok(any(x["title"] == "Far Away" for x in items), "manga from an unknown site kept, ready to migrate")
# 14. a site behind an "are you human?" check says so, with a way to pass it
try:
    urllib.request.urlopen(urllib.request.Request(B + "/api/manga/sites/detect", data=json.dumps({"url": "http://127.0.0.1:9943/"}).encode(), headers={"Content-Type": "application/json"}), timeout=60)
    ok(False, "challenged site should fail")
except urllib.error.HTTPError as e:
    msg = e.read().decode()
    ok("[check:http://127.0.0.1:9943]" in msg and "Cloudflare" in msg, "challenge recognised, offers Pass the check")
print("ALL GOOD")

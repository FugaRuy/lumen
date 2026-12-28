#!/usr/bin/env python3
"""quickjs-kt (Limusic) and app.cash.quickjs (Mihon's sources) both bring a libquickjs.so, and an app has room for one.
rename-quickjs.py VERSION FOLDER: gets quickjs-kt from Maven Central, calls its library libquickjx.so, and makes a small Maven
folder of it. Checked against the checksum Maven gives."""
import hashlib, io, os, re, sys, urllib.request, zipfile
VERSION, OUT = sys.argv[1], sys.argv[2]
NAME = "quickjs-kt-android"; BASE = f"https://repo1.maven.org/maven2/io/github/dokar3/{NAME}/{VERSION}/{NAME}-{VERSION}"
def get(u): return urllib.request.urlopen(u, timeout=60).read()
aar = get(BASE + ".aar")
if hashlib.sha256(aar).hexdigest() != get(BASE + ".aar.sha256").decode().split()[0]: raise SystemExit("quickjs-kt: the checksum isn't right")
OLD, NEW = b"\x01\x00\x07quickjs", b"\x01\x00\x07quickjx"   # (a word in a class file: what it is, how long, the letters)
def words(jar):
    out, n = io.BytesIO(), 0
    with zipfile.ZipFile(io.BytesIO(jar)) as i, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as o:
        for e in i.infolist():
            b = i.read(e)
            if e.filename.endswith(".class") and b"loadLibrary" in b: n += b.count(OLD); b = b.replace(OLD, NEW)
            o.writestr(e.filename, b)
    if not n: raise SystemExit("quickjs-kt: the name of its library wasn't found")
    return out.getvalue()
out, libs = io.BytesIO(), []
with zipfile.ZipFile(io.BytesIO(aar)) as i, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as o:
    for e in i.infolist():
        b, n = i.read(e), e.filename
        if n == "classes.jar": b = words(b)
        if re.search(r"/libquickjs\.so$", n): n = n.replace("libquickjs.so", "libquickjx.so"); libs.append(n)
        o.writestr(n, b)
if not libs: raise SystemExit("quickjs-kt: its library wasn't found")
to = f"{OUT}/io/github/dokar3/{NAME}/{VERSION}"; os.makedirs(to, exist_ok=True)
open(f"{to}/{NAME}-{VERSION}.aar", "wb").write(out.getvalue())
for x in (".pom", ".module"):
    b = get(BASE + x).decode()
    if x == ".module":  # (Gradle checks the file against this)
        import json
        m = json.loads(b); f = out.getvalue()
        for v in m["variants"]:
            for a in v.get("files", []):
                if a["url"].endswith(".aar"): a.update(size=len(f), sha512=hashlib.sha512(f).hexdigest(), sha256=hashlib.sha256(f).hexdigest(), sha1=hashlib.sha1(f).hexdigest(), md5=hashlib.md5(f).hexdigest())
        b = json.dumps(m)
    open(f"{to}/{NAME}-{VERSION}{x}", "w").write(b)
print(f"quickjs-kt {VERSION}: {', '.join(libs)}")

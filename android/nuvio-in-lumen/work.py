"""The library Nuvio's background work comes from (androidx.work) is also in Limusic, and Android knows its services by their names. So in Nuvio's copy they get
names of their own: NuvioJobs and NuvioWork (java/). usage: work.py work-runtime.aar work-runtime.pom OUT_MAVEN_DIR VERSION NEW_VERSION"""
import io, os, struct, sys, zipfile
aar, pom, out, was, new = sys.argv[1:]
NAMES = {b"androidx/work/impl/background/systemjob/SystemJobService": b"io/github/fugaruy/lumen/NuvioJobs", b"androidx/work/impl/foreground/SystemForegroundService": b"io/github/fugaruy/lumen/NuvioWork"}
def renamed(b):
    n = struct.unpack(">H", b[8:10])[0]; i, k, o, hit = 10, 1, bytearray(b[:10]), 0
    while k < n:
        t = b[i]
        if t == 1:
            l = struct.unpack(">H", b[i + 1:i + 3])[0]; s = b[i + 3:i + 3 + l]; r = NAMES.get(s, s); hit += r != s
            o += b"\1" + struct.pack(">H", len(r)) + r; i += 3 + l
        else:
            size = {3: 5, 4: 5, 5: 9, 6: 9, 7: 3, 8: 3, 9: 5, 10: 5, 11: 5, 12: 5, 15: 4, 16: 3, 17: 5, 18: 5, 19: 3, 20: 3}[t]; o += b[i:i + size]; i += size; k += t in (5, 6)
        k += 1
    return bytes(o + b[i:]), hit
def jar(b):
    o = io.BytesIO(); seen = []
    with zipfile.ZipFile(io.BytesIO(b)) as z, zipfile.ZipFile(o, "w", zipfile.ZIP_DEFLATED) as w:
        for n in z.namelist():
            d = z.read(n); own = any(n.startswith(x.decode()) for x in NAMES)
            if n.endswith(".class") and not own:
                d, hit = renamed(d)
                if hit: seen.append(n)
            w.writestr(n, d)
    return o.getvalue(), seen
to = f"{out}/androidx/work/work-runtime/{new}"; os.makedirs(to, exist_ok=True)
with zipfile.ZipFile(aar) as z, zipfile.ZipFile(f"{to}/work-runtime-{new}.aar", "w", zipfile.ZIP_DEFLATED) as w:
    for n in z.namelist():
        d = z.read(n)
        if n == "classes.jar":
            d, seen = jar(d); print("Names changed in:", ", ".join(x.split("/")[-1] for x in seen))
            if len(seen) < 3: sys.exit("androidx.work is made differently now: look at it first")
        w.writestr(n, d)
t = open(pom).read(); assert t.count(f"<version>{was}</version>") >= 1
i = t.index("<artifactId>work-runtime</artifactId>"); j = t.index(f"<version>{was}</version>", i); open(f"{to}/work-runtime-{new}.pom", "w").write((t[:j] + f"<version>{new}</version>" + t[j + len(f"<version>{was}</version>"):]).replace("<!-- do_not_remove: published-with-gradle-metadata -->", ""))

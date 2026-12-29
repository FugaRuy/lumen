"""What Android starts by itself for an installed Nuvio, for NuvioApp to start (a line each); and whether Lumen's manifest has the rest of what Nuvio's has.
usage: manifest.py NUVIO_XMLTREE LUMEN_MANIFEST OUT"""
import re, sys
import xml.etree.ElementTree as E
A = "{http://schemas.android.com/apk/res/android}"
# aapt2's drawing of the file: "E: activity (line=1)", "A: ...:name(0x01010003)="com.x" (Raw: "com.x")"
stack, kinds, start = [], {}, []
for l in open(sys.argv[1]):
    if m := re.match(r"( *)E: ([\w-]+)", l):
        d = len(m[1]); stack = [s for s in stack if s[0] < d] + [(d, m[2], {})]
        if m[2] in ("activity", "activity-alias", "service", "receiver", "provider"): kinds.setdefault(m[2], []).append(stack[-1][2])
        if m[2] == "meta-data": stack[-1][2]["in"] = next((s[2] for s in reversed(stack[:-1]) if s[1] == "provider"), None)
    elif (m := re.match(r' *A: (?:http\S+:)?(\w+)\(0x[0-9a-f]+\)="([^"]*)"', l)) and stack:
        stack[-1][2][m[1]] = m[2]
        if stack[-1][1] == "meta-data" and m[1] == "value" and m[2] == "androidx.startup": start.append(stack[-1][2]["name"])
providers = [p["name"] for p in kinds.get("provider", [])]
# (InitializationProvider only goes through that list; files are lent by NuvioFiles; NuvioApp has a WorkManager with numbers of its own. Sentry, its
# maker's crash reports, needs a key that only its own releases have: Nuvio itself doesn't start that without one. And the list of what
# Android should compile first is Lumen's own to give.)
own = [p for p in providers if not p.startswith("io.sentry.") and p not in ("androidx.startup.InitializationProvider", "androidx.core.content.FileProvider")] + [s for s in start if s not in ("androidx.work.WorkManagerInitializer", "androidx.profileinstaller.ProfileInstallerInitializer")]
open(sys.argv[3], "w").write("\n".join(own) + "\n"); print("To start with it:", *own, sep="\n   ")
have = {e.get(A + "name") for e in E.parse(sys.argv[2]).getroot().iter() if e.tag in ("activity", "service", "receiver", "provider")}
missing = [p["name"] for k in ("activity", "service", "receiver") for p in kinds.get(k, []) if p["name"].startswith("com.nuvio.") and p["name"] not in have]
print("Other things in its manifest:", *sorted({p["name"] for k in ("activity", "activity-alias", "service", "receiver") for p in kinds.get(k, []) if not p["name"].startswith("com.nuvio.")}), sep="\n   ")
if missing: sys.exit(f"Not in Lumen's manifest: {missing}")

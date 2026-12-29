#!/usr/bin/env python3
"""Aeri makes its colours with version 6 of a library, and Limusic with version 5 of the same one: an app has room for one com.materialkolor.
colours.py VERSION FILE: gets Aeri's from Maven Central, calls it aer.materialkolor, and writes it as FILE. (Both names are as long, so in the
class files the letters can simply be changed. room.gradle does the same in the one class of Aeri that uses it.)"""
import hashlib, io, os, sys, urllib.request, zipfile
VERSION, OUT = sys.argv[1], sys.argv[2]
NAME = "material-color-utilities-jvm"; URL = f"https://repo1.maven.org/maven2/com/materialkolor/{NAME}/{VERSION}/{NAME}-{VERSION}.jar"
def get(u): return urllib.request.urlopen(u, timeout=60).read()
jar = get(URL)
if hashlib.sha1(jar).hexdigest() != get(URL + ".sha1").decode().split()[0]: raise SystemExit("material-color-utilities: the checksum isn't right")
n = 0; os.makedirs(os.path.dirname(OUT), exist_ok=True)
with zipfile.ZipFile(io.BytesIO(jar)) as i, zipfile.ZipFile(OUT, "w", zipfile.ZIP_DEFLATED) as o:
    for e in i.infolist():
        b = i.read(e)
        if e.is_dir() or e.filename.endswith(".kotlin_module"): continue
        if e.filename.endswith(".class"): n += 1; b = b.replace(b"com/materialkolor", b"aer/materialkolor").replace(b"com.materialkolor", b"aer.materialkolor")
        o.writestr(e.filename.replace("com/materialkolor", "aer/materialkolor"), b)
if n < 50: raise SystemExit(f"material-color-utilities: only {n} classes")
print(f"material-color-utilities {VERSION}: {n} classes under another name")

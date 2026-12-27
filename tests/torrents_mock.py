"""Torrents of made-up files, a tracker for them and aria2 as the person who shares them.
usage: tor_mock.py DIR [TRACKER_PORT] [KB/s per torrent, 0 = as fast as it goes]   writes DIR/*.torrent and DIR/magnets.json"""
import hashlib, http.server, json, os, shutil, socket, subprocess, sys, urllib.parse
def enc(x):
    if isinstance(x, int): return b"i%de" % x
    if isinstance(x, str): x = x.encode()
    if isinstance(x, bytes): return b"%d:" % len(x) + x
    if isinstance(x, list): return b"l" + b"".join(map(enc, x)) + b"e"
    return b"d" + b"".join(enc(k) + enc(x[k]) for k in sorted(x)) + b"e"
D = sys.argv[1]; PORT = int(sys.argv[2]) if len(sys.argv) > 2 else 6970; KB = int(sys.argv[3]) if len(sys.argv) > 3 else 0
shutil.rmtree(D, ignore_errors=True); os.makedirs(D)
clip = f"{D}/clip.mp4"
subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=60", "-f", "lavfi", "-i", "sine=300:d=60", "-c:v", "libx264", "-preset", "ultrafast", "-b:v", "1500k", "-c:a", "aac", "-movflags", "+faststart", clip], check=True)
video = open(clip, "rb").read()
srt = "1\n00:00:01,000 --> 00:00:58,000\nHello from the harbour\n"
def files_a(tag): return {**{f"Harbour.Nights.S01E{n:02d}.{tag}.1080p.WEB.x264.mp4": video + bytes([n]) * 5000 + tag.encode() * 100 for n in (10, 11, 12, 1, 2, 3)},
    "Sample/sample.mp4": video[:60000], "readme.nfo": b"hello", "setup.exe": b"MZ" + b"x" * 90000, "Subs/Harbour.Nights.S01E01.%s.1080p.WEB.x264.en.srt" % tag: srt.encode()}
SETS = {
    "season": ("Harbour.Nights.S01.1080p.WEB.x264", files_a("One")),
    "season2": ("Harbour.Nights.S01.1080p.WEB.x264", files_a("Two")),
    "film": ("The.Quiet.Shore.2021.1080p.WEB.x264.mp4", video * 6),
    "course": ("Drawing course", {f"Lesson {n}.pdf": b"%PDF-1.4 " + bytes([n]) * 40000 for n in range(1, 13)}),
    "many": ("Seven hundred", {f"Part {n // 100}/clip {n}.mp4": bytes([n % 250]) * 3000 for n in range(700)}),
    "dots": ("..", {"../../../evil.mp4": b"x" * 5000, "ok.mp4": video[:100000]}),
    "nobody": ("Nobody has this.mp4", b"z" * 300000),
    "nospace": ("Too big for this phone.mp4", video * 30),
}
ports, mag = {}, {}
for i, (key, (name, what)) in enumerate(SETS.items()):
    here = f"{D}/seed/{key}"; os.makedirs(here)
    size = 1 << 16
    if isinstance(what, dict):
        data = b"".join(what.values()); lst = [{"length": len(b), "path": p.split("/")} for p, b in what.items()]
        info = {"files": lst, "name": name, "piece length": size}
        if key != "dots":
            for p, b in what.items(): os.makedirs(os.path.dirname(f"{here}/{name}/{p}"), exist_ok=True); open(f"{here}/{name}/{p}", "wb").write(b)
    else:
        data = what; info = {"length": len(data), "name": name, "piece length": size}; open(f"{here}/{name}", "wb").write(data)
    info["pieces"] = b"".join(hashlib.sha1(data[j:j + size]).digest() for j in range(0, len(data), size))
    open(f"{D}/{key}.torrent", "wb").write(enc({"announce": f"http://127.0.0.1:{PORT}/announce", "info": info}))
    h = hashlib.sha1(enc(info)); ports[h.digest()] = 7100 + i
    mag[key] = {"hash": h.hexdigest(), "magnet": f"magnet:?xt=urn:btih:{h.hexdigest()}&dn={urllib.parse.quote(name)}&tr=" + urllib.parse.quote(f"http://127.0.0.1:{PORT}/announce", safe="")}
    if key not in ("nobody", "dots"):
        subprocess.Popen(["aria2c", "-q", "--check-integrity=true", "--seed-ratio=0", "--seed-time=999", f"--dir={here}", f"--listen-port={7100 + i}", "--enable-dht=false", "--enable-dht6=false", "--bt-enable-lpd=false", "--enable-peer-exchange=false", "--bt-external-ip=127.0.0.1", *([f"--max-upload-limit={KB}K"] if KB else []), f"{D}/{key}.torrent"])
mag["v2"] = {"magnet": "magnet:?xt=urn:btmh:1220caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28ad099f3a302e&dn=new+kind"}
json.dump(mag, open(f"{D}/magnets.json", "w"))
print("ready", flush=True)
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.endswith(".torrent"):
            b = open(D + "/" + os.path.basename(self.path), "rb").read()
        elif self.path == "/page.torrent.html": b = b"<html>not a torrent</html>"
        else:
            q = self.path.split("info_hash=")[1].split("&")[0]; p = ports.get(urllib.parse.unquote_to_bytes(q))
            b = enc({"interval": 5, "peers": socket.inet_aton("127.0.0.1") + p.to_bytes(2, "big") if p and p != 7106 else b""})
        self.send_response(200); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()

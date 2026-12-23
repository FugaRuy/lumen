"""A test torrent for the emulator test: makes the .torrent for a file and runs a tracker that always names one seeder.
usage: torrent_mock.py FILE OUT.torrent SEEDER_IP SEEDER_PORT [TRACKER_PORT]   (prints the info hash)"""
import hashlib, http.server, os, socket, sys

def enc(x):
    if isinstance(x, int): return b"i%de" % x
    if isinstance(x, str): x = x.encode()
    if isinstance(x, bytes): return b"%d:" % len(x) + x
    if isinstance(x, list): return b"l" + b"".join(map(enc, x)) + b"e"
    return b"d" + b"".join(enc(k) + enc(x[k]) for k in sorted(x)) + b"e"

path, out, ip, port = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
tracker = int(sys.argv[5]) if len(sys.argv) > 5 else 6969
data, size = open(path, "rb").read(), 1 << 18
info = {"length": len(data), "name": os.path.basename(path), "piece length": size,
        "pieces": b"".join(hashlib.sha1(data[i:i + size]).digest() for i in range(0, len(data), size))}
open(out, "wb").write(enc({"announce": f"http://127.0.0.1:{tracker}/announce", "info": info}))
print(hashlib.sha1(enc(info)).hexdigest(), flush=True)

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        b = enc({"interval": 15, "peers": socket.inet_aton(ip) + port.to_bytes(2, "big")})
        self.send_response(200); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(("0.0.0.0", tracker), H).serve_forever()

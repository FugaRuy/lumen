"""One file, slowly: python3 tests/slow_server.py PORT FILE KB_A_SECOND (with byte ranges, as downloads ask for them)."""
import http.server, os, sys, time
PORT, FILE, RATE = int(sys.argv[1]), sys.argv[2], int(sys.argv[3]) * 1000
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def go(self, body):
        size = os.path.getsize(FILE); a, b = 0, size - 1
        r = self.headers.get("Range", "")
        if r.startswith("bytes="):
            x, y = r[6:].split(",")[0].split("-"); a = int(x or 0); b = min(int(y or size - 1), size - 1)
        self.send_response(206 if r else 200)
        for k, v in (("Content-Type", "video/mp4"), ("Accept-Ranges", "bytes"), ("Content-Length", str(b - a + 1))): self.send_header(k, v)
        if r: self.send_header("Content-Range", f"bytes {a}-{b}/{size}")
        self.end_headers()
        if not body: return
        with open(FILE, "rb") as f:
            f.seek(a); left = b - a + 1
            while left > 0:
                p = f.read(min(left, RATE // 5)); left -= len(p)
                try: self.wfile.write(p)
                except OSError: return
                time.sleep(0.2)
    def do_GET(self): self.go(True)
    def do_HEAD(self): self.go(False)
http.server.ThreadingHTTPServer(("0.0.0.0", PORT), H).serve_forever()

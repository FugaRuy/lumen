"""Files for the test phone, also in parts. usage: range_server.py PORT DIR"""
import http.server, os, re, sys
class H(http.server.SimpleHTTPRequestHandler):
    def __init__(s, *a): super().__init__(*a, directory=sys.argv[2])
    def do_GET(s):
        p = s.translate_path(s.path)
        if not os.path.isfile(p): return s.send_error(404)
        n = os.path.getsize(p); r = re.match(r"bytes=(\d+)-(\d*)", s.headers.get("Range") or ""); a, e = (int(r[1]), min(int(r[2] or n - 1), n - 1)) if r else (0, n - 1)
        s.send_response(206 if r else 200); s.send_header("Content-Length", str(e - a + 1)); s.send_header("Accept-Ranges", "bytes"); s.send_header("Access-Control-Allow-Origin", "*")
        if r: s.send_header("Content-Range", f"bytes {a}-{e}/{n}")
        s.end_headers()
        with open(p, "rb") as f:
            f.seek(a); left = e - a + 1
            try:
                while left > 0 and (b := f.read(min(left, 1 << 16))): s.wfile.write(b); left -= len(b)
            except OSError: pass
http.server.ThreadingHTTPServer(("0.0.0.0", int(sys.argv[1])), H).serve_forever()

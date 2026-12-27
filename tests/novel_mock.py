"""A pretend site for web novels, in the shapes real ones have: python3 tests/novel_mock.py PORT
/fic/lamp  a table with all chapters, sentences hidden between the lines, tables, drawings
/nf/quay   120 chapters, 50 a page, the newest five on top of each page
/blog/rain one post after the other, no list; the last has no next one until /grow is asked
/old/mara  newest first, lines with <br>, Windows letters that only the page itself mentions
/cf/x      wants to know whether you're a person"""
import http.server, io, sys
from PIL import Image, ImageDraw
PORT = int(sys.argv[1]); B = f"http://127.0.0.1:{PORT}"; GROWN = [0]; ASKED = []
P = "The harbour was quiet, and nobody had lit the lamp. She counted the boats twice, and then once more, because the third one was not hers. "
def pic(t):
    i = Image.new("RGB", (900, 600), (40, 60, 90)); ImageDraw.Draw(i).text((60, 60), t, fill="white", font_size=60); b = io.BytesIO(); i.save(b, "PNG"); return b.getvalue()
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s, *a): pass
    def out(s, b, t="text/html; charset=utf-8", c=200, h={}):
        b = b if isinstance(b, bytes) else b.encode(); s.send_response(c); s.send_header("content-type", t); s.send_header("content-length", str(len(b)))
        for k, v in h.items(): s.send_header(k, v)
        s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        p, _, q = s.path.partition("?"); ASKED.append(s.path)
        if p == "/asked": return s.out("\n".join(ASKED), "text/plain")
        if p == "/grow": GROWN[0] += 2; return s.out("ok")
        if p.startswith("/pic/"): return s.out(pic(p[5:-4]), "image/png")
        if p.startswith("/cf/"): return s.out("<title>Just a moment...</title>", c=403, h={"cf-mitigated": "challenge", "server": "cloudflare"})
        if p == "/fic/lamp":
            n = 40 + GROWN[0]
            rows = "".join(f'<tr><td><a href="/fic/lamp/chapter/{i}/the-name">{i}. The {["lamp","quay","rain","door"][i%4]} of night {i}</a></td><td><a href="/fic/lamp/chapter/{i}/the-name">3 days ago</a></td></tr>' for i in range(1, n + 1))
            return s.out(f'<html><head><title>The Lamp of Ghent | Royal Pages</title><meta property="og:title" content="The Lamp of Ghent"><meta property="og:image" content="/pic/cover.png"><meta property="og:site_name" content="Royal Pages"><meta name="author" content="M. Lamplighter"></head><body><a href="/">Royal Pages</a><h1>The Lamp of Ghent</h1><div class="description"><p>A keeper, a lamp and a boat that is not hers.</p></div><table id="chapters">{rows}</table></body></html>')
        if p.startswith("/fic/lamp/chapter/"):
            i = int(p.split("/")[4]); nx = f'<a class="btn" href="/fic/lamp/chapter/{i+1}/the-name">Next <br class="visible-xs">Chapter</a>' if i < 40 + GROWN[0] else '<button disabled>Next Chapter</button>'
            return s.out(f'''<html><head><title>{i}. The night - The Lamp of Ghent | Royal Pages</title><style>.cmQ{{display:none;speak:never}}</style></head><body><nav>Home</nav><h1>{i}. The night</h1><div class="nav-buttons">{nx}</div>
              <div class="chapter-inner chapter-content"><p>{P}<em>She was late.</em> And <strong>nobody</strong> knew.</p><p class="cmQ">Stolen from Royal Pages, report it.</p>{f"<p>{P*3}</p>"*6}<hr><table><tbody><tr><td><strong>Name</strong></td><td>Mara</td></tr><tr><td><strong>Level</strong></td><td>{i}</td></tr></tbody></table>
              <p><img src="/pic/map{i}.png" alt="A map"></p>{f"<p>{P*2}</p>"*8}<p style="text-align:center">***</p><p>She closed the door.</p></div><div class="comments"><p>{P*30}</p></div></body></html>''')
        if p == "/nf/quay":
            pg = int((q.split("page=")[1] if "page=" in q else "1").split("&")[0]); n = 120
            a = lambda i: f'<li><a href="/nf/quay/chapter-{i}.html" title="Chapter {i}: Tide">Chapter {i}: Tide</a></li>'
            last = min(n, pg * 50); nav = f'<li class="next"><a href="/nf/quay?page={pg+1}">Next</a></li>' if last < n else '<li class="next disabled"><a href="#">Next</a></li>'
            return s.out(f'<html><head><title>Read The Quay novel online free - NovelFuller</title></head><body><h1>NovelFuller</h1><h3 class="title">The Quay</h3><div class="info"><div class="author">Author: <a href="/author/x">J. Tide</a></div></div><div class="desc-text"><p>{P}</p></div><ul class="l-chapters">{"".join(a(i) for i in range(n, n-5, -1))}</ul><div id="list-chapter"><ul class="list-chapter">{"".join(a(i) for i in range(pg*50-49, last+1))}</ul></div><ul class="pagination"><li class="active"><a href="/nf/quay?page=1">1</a></li><li><a href="/nf/quay?page=2">2</a></li>{nav}</ul></body></html>')
        if p.startswith("/nf/quay/chapter-"):
            i = int(p.split("-")[-1][:-5])
            return s.out(f'<html><head><title>The Quay Chapter {i}: Tide</title></head><body><a class="chr-title" href="#">Chapter {i}: Tide</a><div id="chr-content"><div class="ads"><p>Buy a boat now</p></div>{f"<p>{P}</p>"*20}</div><a id="next_chap" href="{f"/nf/quay/chapter-{i+1}.html" if i<120 else "javascript:void(0)"}"><span>Next</span></a></body></html>')
        if p.startswith("/blog/rain"):
            i = int(p.split("-")[-1].strip("/")) if "-" in p else 1; n = 6 + GROWN[0]
            nx = f'<p><a href="/blog/rain-{i+1}/">Next Chapter »</a></p>' if i < n else ""
            return s.out(f'<html><head><title>Rain, chapter {i} | A quiet blog</title><link rel="next" href="/blog/other"></head><body><header><h1>A quiet blog</h1></header><article><h2 class="entry-title">Chapter {i}: Rain</h2><div class="entry-content">{f"<p>{P}</p>"*25}{nx}</div><div class="sharedaddy"><p>Share this</p></div></article></body></html>')
        if p == "/old/mara":
            a = "".join(f'<a href="/old/mara/{i}">Chapter {i}</a><br>' for i in range(30, 0, -1))
            return s.out(f'<html><head><meta http-equiv="content-type" content="text/html; charset=windows-1252"><title>Élodie’s café</title></head><body><h1>Élodie’s café</h1>{a}</body></html>'.encode("cp1252"), "text/html")
        if p.startswith("/old/mara/"):
            i = int(p.split("/")[-1]); return s.out(f'<html><head><meta http-equiv="content-type" content="text/html; charset=windows-1252"><title>Chapter {i}</title></head><body><center><font><b>Chapter {i}</b><br><br>“Déjà vu,” said Élodie.<br><br>{("&nbsp;&nbsp;" + P + "<br><br>")*15}</font></center><a href="/old/mara/{i+1}">Next</a></body></html>'.encode("cp1252"), "text/html")
        s.out("no", c=404)
http.server.ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()

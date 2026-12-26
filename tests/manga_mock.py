"""Two pretend manga sites for testing Lumen's sources (no real sites involved).
Madara-style on 127.0.0.1:9941, MangaThemesia-style on 127.0.0.2:9942."""
import io, json, os, sys, threading, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from PIL import Image, ImageDraw

STATE = {"extra": {}}  # slug -> extra chapters added later (for the updates test)
SERIES = {  # slug: (title, chapters, how chapters load)
    "alpha": ("Alpha Story", 3, "page"),
    "beta": ("Beta Quest", 5, "ajax"),
    "gamma": ("Gamma Saga", 2, "admin"),
}
for i in range(4, 13):
    SERIES[f"filler-{i}"] = (f"Filler Tale {i}", 1, "page")
if os.environ.get("BIG"):  # a very long one, and a lot of them
    SERIES["strip"] = ("A Very Long Strip", 3, "page")
    SERIES["epic"] = ("The Endless Epic of a Hero Who Never Gets Home", 1187, "page")
    for i in range(1, 221):
        SERIES[f"many-{i}"] = (f"{['Silent', 'Crimson', 'Paper', 'Winter', 'Golden', 'Hollow', 'Little'][i % 7]} {['Harbour', 'Garden', 'Machine', 'Letters', 'Kingdom', 'Road', 'Lamp', 'Orchard'][i % 8]} {i}", i % 40 + 1, "page")
IMG = {}

def png(text, w=700, h=1000, tall=False):
    key = (text, tall)
    if key not in IMG:
        if tall: h = 2600
        im = Image.new("RGB", (w, h), (240, 236, 228))
        d = ImageDraw.Draw(im)
        d.rectangle([20, 20, w - 20, h - 20], outline=(40, 40, 40), width=6)
        d.text((60, 80), text, fill=(20, 20, 20))
        b = io.BytesIO(); im.save(b, "PNG"); IMG[key] = b.getvalue()
    return IMG[key]

def chapters(slug):
    n = SERIES[slug][1] + STATE["extra"].get(slug, 0)
    return list(range(n, 0, -1))  # newest first, like the real sites

class Madara(BaseHTTPRequestHandler):
    base = "http://127.0.0.1:9941"
    def log_message(self, *a): pass
    def send(self, body, ctype="text/html; charset=utf-8", code=200):
        b = body if isinstance(body, bytes) else body.encode()
        self.send_response(code); self.send_header("Content-Type", ctype); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def card(self, slug):
        t = SERIES[slug][0]
        return f'<div class="page-item-detail manga"><div class="item-thumb"><a href="{self.base}/series/{slug}/"><img src="data:image/gif;base64,R0lGOD" data-src="{self.base}/cover/{slug}.png"></a></div><div class="item-summary"><div class="post-title font-title"><h3 class="h5"><span class="manga-title-badges hot">HOT</span><a href="{self.base}/series/{slug}/">{t}</a></h3></div></div></div>'
    def chapter_li(self, slug):
        out = []
        for n in chapters(slug):
            date = "2 hours ago" if n == max(chapters(slug)) else f"January {n}, 2024"
            d = f'<a href="#" title="{date}" class="c-new-tag">NEW</a>' if "ago" in date else f"<i>{date}</i>"
            out.append(f'<li class="wp-manga-chapter"><a href="{self.base}/series/{slug}/chapter-{n}/">Chapter {n}</a><span class="chapter-release-date">{d}</span></li>')
        return '<ul class="main version-chap">' + "".join(out) + "</ul>"
    def do_GET(self):
        u = urllib.parse.urlparse(self.path); q = urllib.parse.parse_qs(u.query); p = u.path
        if p == "/admin/add":
            slug = q["slug"][0]; STATE["extra"][slug] = STATE["extra"].get(slug, 0) + 1; return self.send("ok")
        if p == "/" and "s" not in q:
            links = "".join(f'<a href="{self.base}/series/{s}/">{v[0]}</a>' for s, v in SERIES.items())
            return self.send(f"<html><head><title>Mock Scans – Read manga</title><meta property='og:site_name' content='Mock Scans'><link rel='stylesheet' href='{self.base}/wp-content/themes/madara/style.css'></head><body class='wp-manga'>{links}</body></html>")
        if p.startswith("/cover/"):
            return self.send(png("COVER " + p.split("/")[-1]), "image/png")
        if p.startswith("/img/"):
            ref = self.headers.get("Referer", "")
            if not ref.startswith(self.base + "/series/"): return self.send("no hotlinking", "text/plain", 403)
            _, _, slug, ch, pg = p.split("/")
            if slug == "strip":
                if pg == "3.png" and STATE.get("lost", 0) < 2: STATE["lost"] = STATE.get("lost", 0) + 1; return self.send("busy", "text/plain", 503)
                im = Image.new("RGB", (800, 13000), (250, 250, 250)); d = ImageDraw.Draw(im)
                for y in range(0, 13000, 100): d.line([(0, y), (800, y)], fill=(200, 200, 210)); d.text((40, y + 20), f"chapter {ch} page {pg} at {y}: small letters stay sharp", fill=(20, 20, 20), font_size=26)
                b = io.BytesIO(); im.save(b, "PNG"); return self.send(b.getvalue(), "image/png")
            return self.send(png(f"{SERIES[slug][0]} - chapter {ch} - page {pg.split('.')[0]}"), "image/png")
        if p in ("/series/", ) or p.startswith("/series/page/"):
            page = int(p.split("/")[3]) if p.startswith("/series/page/") else 1
            slugs = list(SERIES)
            if q.get("m_orderby") == ["latest"]: slugs = slugs[::-1]
            chunk = slugs[(page - 1) * 10: page * 10]
            nav = '<div class="nav-previous float-left"><a href="#">Older Posts</a></div>' if page * 10 < len(slugs) else ""
            return self.send("<html><body>" + "".join(self.card(s) for s in chunk) + nav + "</body></html>")
        if p == "/" or (p.rstrip("/") == "" and "s" in q):
            pass
        if "s" in q and q.get("post_type") == ["wp-manga"]:
            term = q["s"][0].lower()
            hits = [s for s, v in SERIES.items() if term in v[0].lower()]
            cards = "".join(f'<div class="c-tabs-item__content"><div class="tab-thumb"><a href="{self.base}/series/{s}/"><img data-src="{self.base}/cover/{s}.png"></a></div><div class="post-title"><h3 class="h4"><a href="{self.base}/series/{s}/">{SERIES[s][0]}</a></h3></div></div>' for s in hits)
            return self.send(f"<html><body>{cards}</body></html>")
        parts = [x for x in p.split("/") if x]
        if len(parts) == 2 and parts[0] == "series" and parts[1] in SERIES:
            slug = parts[1]; t, n, mode = SERIES[slug]
            chaps = self.chapter_li(slug) if mode == "page" else f'<div id="manga-chapters-holder" data-id="{list(SERIES).index(slug) + 100}"></div>'
            return self.send(f"""<html><head><meta property="og:image" content="{self.base}/cover/{slug}.png"></head><body>
<div class="post-title"><h1><span class="manga-title-badges">NEW</span>{t}</h1></div>
<div class="summary_image"><img data-src="{self.base}/cover/{slug}.png"></div>
<div class="author-content"><a>Mock Author</a></div><div class="artist-content"><a>Mock Artist</a></div>
<div class="genres-content"><a>Action</a>, <a>Fantasy</a></div>
<div class="post-status"><div class="summary-content">Manhwa</div><div class="summary-content">OnGoing</div></div>
<div class="description-summary"><div class="summary__content"><p>{t} is a test story.</p><p>Second paragraph.</p></div></div>
{chaps}</body></html>""")
        if len(parts) == 3 and parts[0] == "series" and parts[2].startswith("chapter-"):
            slug = parts[1]; ch = parts[2].split("-")[1]
            imgs = "".join(f'<div class="page-break no-gaps"><img id="image-{k}" data-src=" {self.base}/img/{slug}/{ch}/{k}.png " class="wp-manga-chapter-img"></div>' for k in range(1, 5))
            return self.send(f'<html><body><div class="reading-content">{imgs}</div></body></html>')
        self.send("not found", "text/plain", 404)
    def do_POST(self):
        u = urllib.parse.urlparse(self.path); p = u.path
        ln = int(self.headers.get("Content-Length", 0) or 0); body = self.rfile.read(ln).decode()
        parts = [x for x in p.split("/") if x]
        if len(parts) == 4 and parts[0] == "series" and parts[2:] == ["ajax", "chapters"]:
            slug = parts[1]
            if SERIES[slug][2] != "ajax": return self.send("0", "text/html", 400)
            return self.send(self.chapter_li(slug))
        if p == "/wp-admin/admin-ajax.php":
            f = urllib.parse.parse_qs(body)
            if f.get("action") == ["manga_get_chapters"]:
                mid = int(f["manga"][0]); slug = list(SERIES)[mid - 100]
                return self.send(self.chapter_li(slug))
        self.send("0", "text/plain", 400)

class Themesia(BaseHTTPRequestHandler):
    base = "http://127.0.0.2:9942"
    def log_message(self, *a): pass
    send = Madara.send
    def do_GET(self):
        u = urllib.parse.urlparse(self.path); q = urllib.parse.parse_qs(u.query); p = u.path
        items = {"alpha-story": ("Alpha Story", 4), "delta-road": ("Delta Road", 2)}
        def card(s):
            return f'<div class="bs"><div class="bsx"><a href="{self.base}/manga/{s}/" title="{items[s][0]}"><div class="limit"><img src="{self.base}/cover/{s}.png"></div><div class="tt">{items[s][0]}</div></a></div></div>'
        if p == "/":
            return self.send(f"<html><head><title>Theme Reader | Home</title><link rel='stylesheet' href='{self.base}/wp-content/themes/mangareader/style.css'></head><body><div class='listupd'>{''.join(card(s) for s in items)}</div></body></html>")
        if p.startswith("/cover/"): return self.send(png("TS COVER"), "image/png")
        if p.startswith("/img/"):
            _, _, s, ch, pg = p.split("/")
            return self.send(png(f"{items[s][0]} (TS) - chapter {ch} - page {pg.split('.')[0]}", tall=True), "image/png")
        if p == "/manga/":
            term = q.get("title", [""])[0].lower()
            hits = [s for s in items if term in items[s][0].lower()]
            return self.send(f"<html><body><div class='listupd'>{''.join(card(s) for s in hits)}</div></body></html>")
        parts = [x for x in p.split("/") if x]
        if len(parts) == 2 and parts[0] == "manga" and parts[1] in items:
            s = parts[1]; t, n = items[s]
            lis = "".join(f'<li data-num="{k}"><div class="chbox"><div class="eph-num"><a href="{self.base}/{s}-chapter-{k}/"><span class="chapternum">Chapter {k}</span><span class="chapterdate">March {k}, 2024</span></a></div></div></li>' for k in range(n, 0, -1))
            return self.send(f"""<html><body><div class="bigcontent"><div class="thumb"><img src="{self.base}/cover/{s}.png"></div><h1 class="entry-title">{t}</h1>
<div class="tsinfo"><div class="imptdt">Status <i>Ongoing</i></div><div class="imptdt">Author <i>TS Author</i></div><div class="imptdt">Type <a>Manga</a></div></div>
<div class="entry-content entry-content-single" itemprop="description"><p>About {t}.</p></div><div class="mgen"><a>Drama</a></div></div>
<div class="eplister" id="chapterlist"><ul>{lis}</ul></div></body></html>""")
        if len(parts) == 1 and "-chapter-" in parts[0]:
            s, k = parts[0].rsplit("-chapter-", 1)
            imgs = json.dumps([f"{self.base}/img/{s}/{k}/{i}.png" for i in range(1, 4)]).replace("/", "\\/")
            return self.send(f'<html><body><div id="readerarea"></div><script>ts_reader.run({{"prevUrl":"","nextUrl":"","sources":[{{"source":"Server 1","images":{imgs}}}]}});</script></body></html>')
        self.send("not found", "text/plain", 404)

class Challenged(BaseHTTPRequestHandler):
    """A site behind a Cloudflare-style "are you human?" page."""
    def log_message(self, *a): pass
    def do_GET(self):
        body = b"<html><head><title>Just a moment...</title></head><body><script src='/cdn-cgi/challenge-platform/h/b/orchestrate/chl_page/v1'></script></body></html>"
        self.send_response(403); self.send_header("cf-mitigated", "challenge"); self.send_header("server", "cloudflare")
        self.send_header("content-type", "text/html"); self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)

if __name__ == "__main__":
    a = ThreadingHTTPServer(("127.0.0.1", 9941), Madara)
    b = ThreadingHTTPServer(("127.0.0.2", 9942), Themesia)
    threading.Thread(target=b.serve_forever, daemon=True).start()
    c = ThreadingHTTPServer(("127.0.0.1", 9943), Challenged)
    threading.Thread(target=c.serve_forever, daemon=True).start()
    print("mock sites up", flush=True)
    a.serve_forever()

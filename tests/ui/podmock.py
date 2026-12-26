import http.server,json,os
B="http://127.0.0.1:9970"
class H(http.server.SimpleHTTPRequestHandler):
    def __init__(s,*a): super().__init__(*a,directory="/tmp/pod")
    def log_message(s,*a): pass
    def do_GET(s):
        if s.path.startswith("/search"): b,t=json.dumps({"results":[{"collectionName":f"History Hour {i}","artistName":"Radio Test","feedUrl":f"{B}/feed{i}","artworkUrl600":B+"/art.jpg","trackCount":3} for i in (1,2)]+[{"collectionName":"Every Fourth Day","artistName":"Radio Test","feedUrl":f"{B}/huge","artworkUrl600":B+"/art.jpg","trackCount":300},{"collectionName":"Small Machines","artistName":"Radio Test","feedUrl":f"{B}/long","artworkUrl600":B+"/art.jpg","trackCount":30}]+[{"collectionName":"No feed"}]}),"application/json"
        elif s.path.startswith("/long"):
            import email.utils,time
            it="".join(f'<item><title>{i}. {["The clockmaker of Ghent","Why bridges sing, and what it takes to make them stop doing that at night","Salt"][i%3]}</title><guid>L-{i}</guid><pubDate>{email.utils.formatdate(time.time()-86400*7*(30-i))}</pubDate><itunes:duration>{["00:41:12","3600","25:00"][i%3]}</itunes:duration><description><![CDATA[<p>In this one: <b>{i}</b> stories &amp; a song.</p><p>Links: <a href="https://example.org/{i}">notes</a></p><ul><li>00:30 The start</li><li>12:10 Halfway</li></ul>]]></description><enclosure url="{B}/{"gone" if i==28 else "e"}.mp3?e={i}" type="audio/mpeg" length="1"/></item>' for i in range(30,0,-1))
            b,t=f'<?xml version="1.0"?><rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>Small Machines</title><itunes:author>Radio Test</itunes:author><description>Stories about things that tick.</description><itunes:image href="{B}/art.jpg"/>{it}</channel></rss>',"application/rss+xml"
        elif s.path.startswith("/huge"):
            import email.utils,time
            it="".join(f'<item><title>Day {i}</title><guid>H-{i}</guid><pubDate>{email.utils.formatdate(time.time()-86400*4*(300-i))}</pubDate><itunes:duration>900</itunes:duration><enclosure url="{B}/e.mp3?h={i}" type="audio/mpeg" length="1"/></item>' for i in range(300,0,-1))
            b,t=f'<?xml version="1.0"?><rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>Every Fourth Day</title><itunes:image href="{B}/art.jpg"/>{it}</channel></rss>',"application/rss+xml"
        elif s.path.startswith("/feed"):
            n=s.path[-1]; items="".join(f'<item><title>Episode {i}: Things happened</title><guid>{n}-{i}</guid><pubDate>Mon, 0{i} Dec 2026 08:00:00 GMT</pubDate><itunes:duration>06:40</itunes:duration><enclosure url="{B}/e.mp3?f={n}&amp;e={i}" type="audio/mpeg" length="1"/></item>' for i in (3,2,1))
            b,t=f'<?xml version="1.0"?><rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>History Hour {n}</title><itunes:image href="{B}/art.jpg"/>{items}</channel></rss>',"application/rss+xml"
        else: return super().do_GET()
        b=b.encode(); s.send_response(200); s.send_header("Content-Type",t); s.send_header("Content-Length",str(len(b))); s.end_headers(); s.wfile.write(b)
http.server.ThreadingHTTPServer(("127.0.0.1",9970),H).serve_forever()

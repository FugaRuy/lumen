# pretend podcast feed, YouTube feed and add-on on 9971; /tmp/news-n = how many extra things have come out
import http.server,json,time,email.utils,datetime
B="http://127.0.0.1:9971"
def n():
    try: return int(open('/tmp/news-n').read())
    except: return 0
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): open('/tmp/news-mock.log','a').write(s.path+'\n')
    def do_GET(s):
        p=s.path; k=n(); now=time.time(); t="application/json"
        if p.startswith('/pod'):
            c=3+k
            it="".join(f'<item><title>Part {i}: The story</title><guid isPermaLink="false">g-{i}</guid><pubDate>{email.utils.formatdate(now-3600*(c-i)-(0 if i>3 else 30*86400))}</pubDate><enclosure url="{B}/e{i}.mp3" type="audio/mpeg" length="1"/></item>' for i in range(c,0,-1))
            b=f'<?xml version="1.0"?><rss version="2.0"><channel><title>History Hour</title>{it}</channel></rss>'; t="application/rss+xml"
        elif p.startswith('/yt'):
            c="Slow Garden"; e=""
            for i in range(1+k,0,-1):
                d=datetime.datetime.fromtimestamp(now-(0 if i>1 else 9*86400),datetime.timezone.utc).strftime('%Y-%m-%dT%H:%M:%S+00:00')
                e+=f'<entry><yt:videoId>vid0000000{i}</yt:videoId><yt:channelId>UCabc</yt:channelId><title>Garden video {i}</title><link rel="alternate" href="https://www.youtube.com/watch?v=vid0000000{i}"/><published>{d}</published></entry>'
            b=f'<?xml version="1.0"?><feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns="http://www.w3.org/2005/Atom"><author><name>{c}</name></author>{e}</feed>'; t="text/xml"
        elif p=='/manifest.json':
            b=json.dumps({"id":"test.meta","name":"Test shows","version":"1.0.0","description":"","resources":["meta"],"types":["series"],"idPrefixes":["zz"],"catalogs":[]})
        elif p.startswith('/meta/series/'):
            day=lambda x: datetime.datetime.fromtimestamp(now-x*86400,datetime.timezone.utc).strftime('%Y-%m-%dT00:00:00.000Z')
            v=[{"id":f"zz1:1:{i}","season":1,"episode":i,"title":f"Chapter {i}","released":day(40-i)} for i in (1,2)]+[{"id":f"zz1:1:{2+i}","season":1,"episode":2+i,"title":f"Fresh {i}","released":day(0)} for i in range(1,k+1)]
            b=json.dumps({"meta":{"id":"zz1","type":"series","name":"Night Harbour","poster":"","videos":v}})
        else: s.send_response(404); s.end_headers(); return
        b=b.encode(); s.send_response(200); s.send_header('content-type',t); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
    do_HEAD=do_GET
http.server.ThreadingHTTPServer(('127.0.0.1',9971),H).serve_forever()

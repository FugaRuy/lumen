# pretend Spotify (its public page of a list) and YouTube Music's search, on 9978. Everything else goes to ytmock.py (9973).
import http.server, json, re, sys, time, urllib.request, http.server
SONGS = [("Moss","Slow Garden","Green",192),("Ferry","Juno Vale","Harbours",201),("Undertow","Harbor Lights","Night Bakery",214),("Hello, \"Again\"","Night Bakery","Rooms",215),("Lanterns","Paper Tigers","Afterglow",180),
         ("Blue Hour","Copper Sky","Postcards",209),("Été","Ñandú Club","Sur",230),("???","The Questions","Marks",150),("雨の庭","夜のパン","庭",222),("Ceiling Fan (Remastered 2011)","The Low Tide","Golden Hour",208)]
def many(n): return [(f"Night walk {i}",f"Band {i%17}","Long list",150+i%90) for i in range(n)]
LISTS = {"rainy01": ("Rainy Sunday", SONGS + [("Not On YouTube At All","Nobody Knows","",100)]), "long01": ("Everything I like", many(100)), "empty01": ("Nothing", [])}
ALL = SONGS + many(400); ASKED = []
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def out(s,b,c=200,t='application/json'):
        s.send_response(c); s.send_header('content-type',t); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        if s.path=='/asked': return s.out(json.dumps(ASKED).encode())
        m=re.match(r'/embed/(playlist|album|track)/(\w+)',s.path)
        if m:
            if m[2] not in LISTS: return s.out(b'no',404)
            name,l=LISTS[m[2]]
            if m[1]=='track': name,l=l[0][0],l[:1]
            e={"type":m[1],"name":name,"subtitle":"Spotify","coverArt":{"sources":[{"url":"http://127.0.0.1:9973/pic/rainy","width":300}]},"trackList":[{"uri":f"spotify:track:t{abs(hash(t+a))%10**10}","title":t,"subtitle":a,"duration":d*1000} for t,a,_,d in l]}
            return s.out(('<html><script id="__NEXT_DATA__" type="application/json">'+json.dumps({"props":{"pageProps":{"state":{"data":{"entity":e}}}}})+'</script></html>').encode(),t='text/html')
        s.on(None)
    def on(s,body):
        r=urllib.request.Request('http://127.0.0.1:9973'+s.path,data=body,headers={k:v for k,v in s.headers.items() if k.lower() not in ('host','content-length','accept-encoding')})
        try:
            with urllib.request.urlopen(r) as a: s.out(a.read(),a.status,a.headers.get('content-type'))
        except urllib.error.HTTPError as e: s.out(e.read(),e.code)
    def do_POST(s):
        b=s.rfile.read(int(s.headers['content-length'])); q=json.loads(b)
        if '/search' in s.path and q['context']['client']['clientName'] not in ('WEB','MWEB') and q.get('params','').startswith(('EgWKAQII','EgWKAQIQ')):
            w=set(re.findall(r'\w+',q['query'].lower())); ASKED.append([time.time(),q['query'],q['params'][:9]])
            hit=sorted(ALL,key=lambda x:-len(w&set(re.findall(r'\w+',(x[0]+' '+x[1]).lower()))))[:4]; rows=[]
            for n,(t,a,al,d) in enumerate(hit):
                # the wrong versions come first, as they do in real life
                for k,(tt,aa,dd) in enumerate([(t+' (Live at the Pier)',a,d+95),(t+' (Karaoke Version)','Sing It Yourself',d),(t.split(' (')[0],a,d+1)] if n==0 else [(t,a,d)]):
                    vid=(''.join(c for c in (t+a) if c.isascii() and c.isalnum())+'xxxxxxxxxxx')[:9]+f'{n}{k}'
                    rows.append({"musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":vid},"thumbnail":{"musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":f"http://127.0.0.1:9973/pic/{vid}","width":226}]}}},
                      "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":tt}]}}},{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":aa},{"text":" • "},{"text":al,"navigationEndpoint":{"browseEndpoint":{"browseId":"MPREx"}}}]}}}],
                      "fixedColumns":[{"musicResponsiveListItemFixedColumnRenderer":{"text":{"runs":[{"text":f"{dd//60}:{dd%60:02d}"}]}}}]}})
            return s.out(json.dumps({"c":rows}).encode())
        s.on(b)
if __name__=='__main__': http.server.ThreadingHTTPServer(('127.0.0.1',9978),H).serve_forever()

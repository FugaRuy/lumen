# pretend add-on with catalogs; all titles are made up
import http.server,json,os,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
try: import covers
except ImportError: # (no Pillow on this machine: titles without pictures)
    class covers: SONGS=[f"Chapter {i}" for i in range(20)]; poster=staticmethod(lambda *a: b"")
from urllib.parse import unquote
HIC={}
LIVE="/tmp/cat-live"  # a number in it: only links with that number still work
FILE=os.environ.get("CAT_FILE")  # a video for the titles with a 9 at the end of their number
TOR=os.environ.get("CAT_TOR")  # the pretend torrents (magnets.json): show 8 comes from their season
B=os.environ.get("CAT_AT","http://127.0.0.1:9974")
M=["The Lantern Keeper","Salt & Static","Harbor of Glass","Nine Quiet Miles","Paper Kingdom","Winter Signal","The Last Orchard","Copper Moon","Small Gods of June","Driftwood"]
S=["Northern Line","Tide Tables","The Understudies","Hollow Creek","Night Bakery","Signal Lost","Marrow Street","Low Orbit","The Cartographer","Kind Regards"]
def m(t,i): n=(M if t=='movie' else S)[i]; return {"id":f"zz{t[0]}{i}","type":t,"name":n,"poster":f"{B}/poster/{n}"}
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        p=unquote(s.path); t='application/json'
        only=p.startswith('/only/'); p=p[5:] if only else p  # (/only/manifest.json: knows the films, not where to play them from)
        if p=='/manifest.json': b=json.dumps({**MAN,'id':'t.only','name':'Only titles','resources':['catalog','meta']} if only else MAN).encode()
        elif p.startswith('/catalog/'):
            k=p.split('/')[2]; ex=dict(x.split('=',1) for x in p[:-5].split('/')[4].split('&')) if p.count('/')==4 else {}
            if not ex: b=json.dumps({"metas":[m(k,i) for i in range(10)]}).encode()
            else: # by genre, 40 at a time, 200 in all; the page from 120 fails the first time
                f=int(ex.get('skip',0)); g=ex.get('genre',''); open('/tmp/cat-lists','a').write(p+'\n')
                if f>=120 and not HIC.get(p): HIC[p]=1; s.send_response(503); s.end_headers(); return
                L=[]
                for i in range(f,min(f+40,200)): x=m(k,i%10); L.append({**x,'id':f"zz{k[0]}{i}",'name':f"{x['name']} {i}"+(f" ({g})" if g else ''),'poster':f"{B}/poster/{x['name']} {g} {i}",'releaseInfo':str(1990+i%36),'imdbRating':f'{5+i%5}.{i%10}'})
                b=json.dumps({"metas":L}).encode()
        elif p.startswith('/meta/'):
            k,i=p.split('/')[2],int(p.split('/')[3].split('.')[0][3:]); i==77 and __import__('time').sleep(6); x=m(k,i%10); x['id']=f'zz{k[0]}{i}'; x.update({"background":f"{B}/back/{x['name']}","description":"A lighthouse keeper finds a radio that only plays tomorrow's news, and has one night to decide who should hear it.","releaseInfo":"2025","genres":["Drama","Mystery"],"imdbRating":"7.8","runtime":"112 min"})
            if k=='series': x["videos"]=[{"id":f"{x['id']}:{a}:{e}","season":a,"episode":e,"title":f"{covers.SONGS[(a*7+e)%20]}","released":"2025-02-0%dT00:00:00.000Z"%e,"thumbnail":f"{B}/back/{x['name']}{a}{e}"} for a in (1,2) for e in range(1,8)]
            b=json.dumps({"meta":x}).encode()
        elif p.startswith('/stream/series/') and TOR and p.split('/')[3].startswith('zzs8:1:'): e=int(p[:-5].split(':')[2]); b=json.dumps({"streams":[{"name":"Season\n1080p","title":f"Harbour.Nights.S01E{e:02d}.1080p.WEB.x264.mp4\n👤 12 💾 0.1 GB ⚙️ Site","infoHash":json.load(open(TOR))["season"]["hash"],"fileIdx":2+e,"sources":["tracker:http://127.0.0.1:6970/announce"]}] if e<4 else []}).encode()
        elif p.startswith('/stream/') and FILE and p.split('/')[3].split(':')[0].split('.')[0].endswith('9'): b=json.dumps({"streams":[{"name":"Direct\n1080p","title":"Made.Up.Title.1080p.mkv","url":f"{B}/file/{p.split('/')[3][:-5]}-{open(LIVE).read().strip() if os.path.exists(LIVE) else 1}.mkv"}]}).encode()
        elif p.startswith('/file/') and os.path.exists(LIVE) and not p.endswith(f"-{open(LIVE).read().strip()}.mkv"): s.send_response(410); s.send_header('content-length','0'); s.end_headers(); return
        elif p.startswith('/file/'):
            size=os.path.getsize(FILE); r=(s.headers.get('range') or 'bytes=0-').split('=')[1].split('-'); a=int(r[0] or 0); z=min(int(r[1]) if r[1] else size-1,size-1,a+(4<<20))
            with open(FILE,'rb') as f: f.seek(a); b=f.read(z-a+1)
            s.send_response(206); s.send_header('content-type','video/x-matroska'); s.send_header('accept-ranges','bytes'); s.send_header('content-range',f'bytes {a}-{z}/{size}'); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b); return
        elif p.startswith('/stream/'): b=json.dumps({"streams":[{"name":f"Streams\n{q}","title":f"Made.Up.Title.2025.{q}.WEB-DL.DDP5.1.H.264-GRP.mkv\n👤 {n} 💾 {g} GB ⚙️ Site\n🇯🇵 / 🇬🇧","infoHash":f"{n:040x}","fileIdx":0} for q,n,g in (("2160p",81,14.2),("1080p",250,2.4),("1080p",90,5.1),("720p",44,1.1))]}).encode()
        elif p.startswith('/poster/'): b=covers.poster(p[8:]); t='image/jpeg'
        elif p.startswith('/back/'): b=covers.poster(p[6:],1280,720); t='image/jpeg'
        else: s.send_response(404); s.end_headers(); return
        s.send_response(200); s.send_header('content-type',t); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
MAN={"id":"t.cat","name":"Streams","version":"1.0.0","description":"","resources":["catalog","meta","stream"],"types":["movie","series"],"idPrefixes":["zz"],"catalogs":[{"type":"movie","id":"top","name":"Popular"},{"type":"series","id":"top","name":"Popular"},{"type":"movie","id":"new","name":"New"}]}
# with ways to look around in them (tests/ui/look_around.py puts this one in the library)
GEN=["Action","Adventure","Animation","Biography","Comedy","Crime","Documentary","Drama","Family","Fantasy","History","Horror","Mystery","Romance","Sci-Fi","Sport","Thriller","War","Western"]
X=[{"name":"genre","options":GEN},{"name":"skip"}]
FULL={**MAN,"catalogs":[{"type":"movie","id":"top","name":"Popular","extra":X},{"type":"series","id":"top","name":"Popular","extra":X},{"type":"movie","id":"new","name":"New","extra":[{"name":"skip"}]},{"type":"movie","id":"year","name":"By year","extra":[{"name":"genre","isRequired":True,"options":[str(y) for y in range(2026,1960,-1)]},{"name":"skip"}]},{"type":"series","id":"rated","name":"Best rated","extra":X},{"type":"movie","id":"find","name":"Find","extra":[{"name":"search","isRequired":True}]}]}
if __name__=='__main__': http.server.ThreadingHTTPServer(('127.0.0.1',9974),H).serve_forever()

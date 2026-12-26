# pretend add-on with catalogs; all titles are made up
import http.server,json,os,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
try: import covers
except ImportError: # (no Pillow on this machine: titles without pictures)
    class covers: SONGS=[f"Chapter {i}" for i in range(20)]; poster=staticmethod(lambda *a: b"")
from urllib.parse import unquote
B=os.environ.get("CAT_AT","http://127.0.0.1:9974")
M=["The Lantern Keeper","Salt & Static","Harbor of Glass","Nine Quiet Miles","Paper Kingdom","Winter Signal","The Last Orchard","Copper Moon","Small Gods of June","Driftwood"]
S=["Northern Line","Tide Tables","The Understudies","Hollow Creek","Night Bakery","Signal Lost","Marrow Street","Low Orbit","The Cartographer","Kind Regards"]
def m(t,i): n=(M if t=='movie' else S)[i]; return {"id":f"zz{t[0]}{i}","type":t,"name":n,"poster":f"{B}/poster/{n}"}
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        p=unquote(s.path); t='application/json'
        if p=='/manifest.json': b=json.dumps(MAN).encode()
        elif p.startswith('/catalog/'): k=p.split('/')[2]; b=json.dumps({"metas":[m(k,i) for i in range(10)]}).encode()
        elif p.startswith('/meta/'):
            k,i=p.split('/')[2],int(p.split('/')[3].split('.')[0][3:]); x=m(k,i); x.update({"background":f"{B}/back/{x['name']}","description":"A lighthouse keeper finds a radio that only plays tomorrow's news, and has one night to decide who should hear it.","releaseInfo":"2025","genres":["Drama","Mystery"],"imdbRating":"7.8","runtime":"112 min"})
            if k=='series': x["videos"]=[{"id":f"{x['id']}:{a}:{e}","season":a,"episode":e,"title":f"{covers.SONGS[(a*7+e)%20]}","released":"2025-02-0%dT00:00:00.000Z"%e,"thumbnail":f"{B}/back/{x['name']}{a}{e}"} for a in (1,2) for e in range(1,8)]
            b=json.dumps({"meta":x}).encode()
        elif p.startswith('/stream/'): b=json.dumps({"streams":[{"name":f"Torrentio\n{q}","title":f"Made.Up.Title.2025.{q}.WEB-DL.DDP5.1.H.264-GRP.mkv\n👤 {n} 💾 {g} GB ⚙️ Site\n🇯🇵 / 🇬🇧","infoHash":f"{n:040x}","fileIdx":0} for q,n,g in (("2160p",81,14.2),("1080p",250,2.4),("1080p",90,5.1),("720p",44,1.1))]}).encode()
        elif p.startswith('/poster/'): b=covers.poster(p[8:]); t='image/jpeg'
        elif p.startswith('/back/'): b=covers.poster(p[6:],1280,720); t='image/jpeg'
        else: s.send_response(404); s.end_headers(); return
        s.send_response(200); s.send_header('content-type',t); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
MAN={"id":"t.cat","name":"Torrentio","version":"1.0.0","description":"","resources":["catalog","meta","stream"],"types":["movie","series"],"idPrefixes":["zz"],"catalogs":[{"type":"movie","id":"top","name":"Popular"},{"type":"series","id":"top","name":"Popular"},{"type":"movie","id":"new","name":"New"}]}
if __name__=='__main__': http.server.ThreadingHTTPServer(('127.0.0.1',9974),H).serve_forever()

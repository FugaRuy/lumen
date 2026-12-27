from ui import *
import urllib.request, http.server, threading, time as T
# a second add-on: answers everything, but slowly
B='http://127.0.0.1:9984'
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def out(s,b):
        b=json.dumps(b).encode(); s.send_response(200); s.send_header('content-type','application/json'); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        p=s.path
        if p=='/manifest.json': return s.out({"id":"slow.one","name":"Slow one","version":"1","types":["movie"],"resources":["catalog","stream"],"catalogs":[{"type":"movie","id":"s","name":"Snail picks","extra":[{"name":"search"}]}]})
        T.sleep(12)
        if '/stream/' in p: return s.out({"streams":[{"url":B+f"/f{i}.mkv","name":"Slow one\n1080p","title":f"Odd.Film.1080p.WEB.x264-S{i}\n💾 {i+1} GB 👤 {40+i}"} for i in range(5)]})
        s.out({"metas":[{"id":f"sl{i}","type":"movie","name":f"Snail film {i}"} for i in range(5)]})
threading.Thread(target=http.server.ThreadingHTTPServer(('127.0.0.1',9984),H).serve_forever,daemon=True).start()
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=12); tap(300,300,.5); back(3)
def post(path,b): return json.loads(urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:8686'+path,data=json.dumps(b).encode(),headers={'content-type':'application/json'}),timeout=60).read())
for u in (9983,9984):
    try: print(str(post('/api/addons',{'url':f'http://127.0.0.1:{u}/manifest.json'}))[:120])
    except Exception as e: print('add',e)
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
go({"to":"show","type":"movie","id":"od1","name":"Odd 1","poster":""},5); down(500,1); s('w1'); T.sleep(12); s('w2'); tap(96,295); T.sleep(1.5); s('w3'); down(400,1); s('w4'); back(2)
subprocess.run(['montage',*P,'-tile','10x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke'))

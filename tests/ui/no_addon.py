# a film with nothing to play it from yet: says so, and after you added an add-on the page looks again by itself
from ui import *
sh('pkill -x lumen-preview; rm -rf /tmp/fresh; mkdir -p /tmp/fresh; rm -f /tmp/offline'); P=[]
def s(n): shot('n'+n); P.append(f'/tmp/s/n{n}.png')
up('/tmp/fresh',wait=9); tap(300,300,.5); back(2); back(2)
import urllib.request
def post(p,b): return json.loads(urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:8686'+p,data=json.dumps(b).encode(),headers={'Content-Type':'application/json'}),timeout=20).read())
print(post('/api/addons',{"url":"http://127.0.0.1:9974/only/manifest.json"}).get('name'))
go({"to":"show","type":"movie","id":"zzm4","name":"Lantern"},4); s('1'); t=texts('n1'); print('says it:','paste the link' in t)
tap(100,367,2); s('play'); print('Play says it too:','takes an add-on' in texts('nplay'))
tap(100,725,2.5); s('2'); tap(140,131,.6); typ('http://127.0.0.1:9974/manifest.json'); key('Return',4); s('3'); tap(190,331,5); s('4')
t=texts('n4'); ok='1080p' in t; print('ALL GOOD' if ok and alive() and not log('panic|broke') else 'BAD',t[:300]); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

from ui import *
import urllib.request, sqlite3, random
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); time.sleep(1)
up('/tmp/mky',wait=11); tap(300,300,.5); back(); back()
def call(p,b=None,m=None): r=urllib.request.Request('http://127.0.0.1:8686'+p,data=None if b is None else json.dumps(b).encode(),method=m,headers={'content-type':'application/json'}); return json.loads(urllib.request.urlopen(r,timeout=60).read() or b'null')
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
db=sqlite3.connect('/tmp/mky/library.db'); ids=[r[0] for r in db.execute("select id from items where source_id=1000 and status='remote' order by idx limit 300")]
call('/api/items/bulk',{'ids':ids,'action':'download'})
tab('read',2); tap(359,71,2.5); s('d1'); time.sleep(5); s('d2')
down(600,.4); down(600,.4); s('d3'); upw(1500,.6)
js=call('/api/jobs'); print(len(js),[ (j['status'],j['stage'],j['progress']) for j in js if j['status']=='running'])
print(tt('Pause all')); time.sleep(1.5); s('d4'); print({x:sum(j['status']==x for j in call('/api/jobs')) for x in('queued','running','paused')})
print(tt('Resume all')); time.sleep(2); s('d5'); print({x:sum(j['status']==x for j in call('/api/jobs')) for x in('queued','running','paused')})
print(tt('Stop all') or tt('Cancel all')); time.sleep(1.5); s('d6'); time.sleep(1); s('d7')
subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(alive(),log('panic|broke'))

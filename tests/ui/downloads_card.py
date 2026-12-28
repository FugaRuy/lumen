# the notification about downloads: what it says, Pause and Go on, and the one that says they're ready
from ui import *
import urllib.request
KEEP,READY='/tmp/w/keep','/tmp/w/ready'
def post(p,b=None):
    q=urllib.request.Request('http://127.0.0.1:8686'+p,data=json.dumps(b or {}).encode(),headers={'Content-Type':'application/json'},method='POST')
    return json.loads(urllib.request.urlopen(q,timeout=20).read() or b'null')
def says(f=KEEP):
    try: t=open(f).read(); return json.loads(t) if t else {}
    except FileNotFoundError: return None
def until(f,t=40):
    t0=time.time()
    while time.time()-t0<t:
        v=says()
        if v is not None and f(v): return v
        time.sleep(.3)
    return says()
bad=[]
def want(what,ok,got): print('ok  ' if ok else 'BAD ',what,'' if ok else got,flush=True); (not ok) and bad.append(what)
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; rm -f /tmp/w/keep /tmp/w/ready"); up('/tmp/mky',wait=10,LUMEN_KEEP=KEEP,LUMEN_READY=READY); tap(300,30,.5); back(2.2); back(2.2)
post('/api/settings',{'dl_limit_kb':300})
its=[i for i in api('/api/items?section=yt&limit=400') if i['status']=='remote'][:3] or [i for i in api('/api/items?limit=2000') if i['status']=='remote' and 'youtube' in i['url']][:3]
print([i['title'] for i in its])
go({"to":"away"},1)
for i in its: post(f"/api/items/{i['id']}/download")
v=until(lambda v:v.get('far',-1)>0); print(v); want('three files, how far, and Pause',v.get('title')==f'Downloading {len(its)} files' and v['can']=='pause' and '%' in v['text'],v)
go({"to":"press","what":"pause"},2.5); v=says(); print(v); want('paused, and it says so at once',v.get('paused')==True and 'to go' in v['text'],v)
time.sleep(6); st=[api('/api/items?ids='+str(i['id'])) for i in its][:0]; want('they stay paused',says().get('paused')==True,says())
go({"to":"press","what":"resume"},2.5); v=says(); print(v); want('and go on',v.get('title','').startswith('Downloading'),v)
post('/api/settings',{'dl_limit_kb':0})
v=until(lambda v:v.get('can')!='pause',90); want('nothing left to pause',v.get('can')!='pause',v); time.sleep(3)
r=says(READY); print(r); want('told that they are ready',bool(r) and r['title']==f'{len(its)} downloads are ready',r)
sh('rm -f /tmp/w/ready'); go({"to":"back"},1); go(json.loads(r['open']) if r else {"to":"downloads"},2.5); shot('card1')
# while you look at Lumen nothing is told
more=[i for i in api('/api/items?limit=2000') if i['status']=='remote' and 'youtube' in i['url'] and i['id'] not in [x['id'] for x in its]][:1]
post(f"/api/items/{more[0]['id']}/download"); until(lambda v:v.get('can')=='pause',20); until(lambda v:v.get('can')!='pause',90); time.sleep(4); want('no message while you look',says(READY) is None,says(READY))
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3])

# a film from a server that gives every line too little: watching it over more lines (and with one: it stutters), downloading, the setting
import subprocess, time, json as J, sqlite3
from ui import *
P=[]; bad=[]; KB=700   # the film needs 1150 KB/s
def s(n): shot('ln'+n); P.append(f'/tmp/s/ln{n}.png'); return re.sub(r'[\s|]+',' ',texts('ln'+n))
def want(w,ok,more=''): print('ok  ' if ok else 'BAD ',w,more,flush=True); (ok or bad.append(w))
def st():
    has=lambda: [x for x in open('/tmp/w/app.log',errors='replace').read().splitlines() if x.startswith('state: ')]
    k=len(has()); go({"to":"state"},.1)
    for _ in range(60):
        l=has()
        if len(l)>k: return J.loads(l[-1][7:])
        time.sleep(.1)
srv=subprocess.Popen(['python3','/home/claude/lumen/tests/slow_server.py','9965','/tmp/big/long.mkv',str(KB)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
def put(**k): x=api('/api/settings'); x=x.get('settings',x); x.update(k); api('/api/settings',x)
def take(n,down): return api('/api/discover/take',{"title":f"Harbour {n}","download":down,"meta_type":"movie","meta_id":f"zzline{n}","stream":{"kind":"direct","url":f"http://127.0.0.1:9965/{n}.mkv"}})['item']
put(night_only=False,wifi_only=False,lines=0)
def watch(i,sec=60):
    t=time.time(); go({"to":"play","id":i},2.5)
    while time.time()-t<40 and (st().get('pos') or 0)<=0.3: time.sleep(.3)
    first=time.time()-t; a=st()['pos']; t=time.time(); time.sleep(sec); return first, st()['pos']-a, time.time()-t
i=take(1,False); f,went,sec=watch(i); want('over more lines it plays on',went>sec-4,f'started after {f:.1f} s, {went:.0f} of {sec:.0f} s played'); print('   ',log('film:')[-6:])
go({"to":"panel","page":"info"},2); t=s('info'); want('the details say so','lines' in t,t[:500]); back(1.5)
go({"to":"seek","at":250},1) if False else drag(60,700,250,700,1); s('film'); back(2); time.sleep(3)
put(lines=1); i=take(2,False); f,went,sec=watch(i); want('(with one line it stutters)',went<sec-8,f'{went:.0f} of {sec:.0f} s played'); s('one'); back(2.5); back(2)
put(lines=0); i=take(3,True); go({"to":"downloads"},2.5); time.sleep(16); t=s('dl'); want('the row says how many','lines' in t,t[:400]); j=[x for x in api('/api/jobs') if x.get('item_id')==i][0]; print('   ',j['speed'],j['lines'],j['progress'])
want('more than eight times one line',j['lines']==16 and float(j['speed'].split()[0])>5,(j['speed'],j['lines'])); api(f"/api/jobs/{j['id']}/cancel",{}); back(2)
go({"to":"settings","page":"downloads"},2.5); t=s('set'); 
if 'Lines to one' not in t: down(300,1.2); t=s('set2')
want('the setting','Lines to one server' in t and 'Automatic' in t,t[:600])
srv.terminate(); print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','6x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png'])

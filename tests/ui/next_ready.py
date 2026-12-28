# the next episode, from a torrent: got ready before this one ends, so it starts at once
import os, sys, subprocess, time, json as J
os.environ['CAT_TOR']='/tmp/tor/magnets.json'
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True); time.sleep(.5)
from ui import *
bad=[]
def st():
    has=lambda: [x for x in open('/tmp/w/app.log',errors='replace').read().splitlines() if x.startswith('state: ')]
    k=len(has()); go({"to":"state"},.1)
    for _ in range(60):
        l=has()
        if len(l)>k: return J.loads(l[-1][7:])
        time.sleep(.1)
    raise SystemExit('no answer')
def until(f,t=60):
    t0=time.time()
    while time.time()-t0<t:
        x=st()
        if f(x): return round(time.time()-t0,1),x
    return None,x
def run(ready):
    sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; rm -rf /tmp/smedia/Torrents/Harbour*")
    up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
    s=api('/api/settings'); s.update(night_only=False,wifi_only=False); api('/api/settings',s)
    go({"to":"show","type":"series","id":"zzs8","name":"The Cartographer"},7); tap(101,367,1); t,x=until(lambda x:x['open'] and not x['loading'] and x['pos']>0); print('the first one after',t,x['title'],'| next:',x['next'])
    if ready:
        go({"to":"prepare"},1)
        for _ in range(60):
            if log('^next: '): break
            time.sleep(.5)
        print('  ',log('^next: '))
        if not log('^next: ready'): bad.append('not ready')
    else: time.sleep(6)
    first=x['title']; tap(192,200,.6); tap(330,416,.1); t,x=until(lambda x:x['open'] and x['title']!=first and not x['loading'] and x['pos']>0); print('the next one after',t,x['title']); shot('next'+str(ready)); return t
a=run(False); b=run(True); print('without',a,'with',b); print('ALL GOOD' if b and not bad and alive() and (not a or b<a) else 'NOT GOOD',bad,log('panic|broke')[:2])
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True)

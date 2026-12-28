# a magnet: watch it now without downloading, the parts that are here on the bar, hold and slide for the speed, what's left of it in Downloads
# (python3 tests/torrents_mock.py /tmp/tor 6970 700 has to be running)
from ui import *
import json as J
M=J.load(open('/tmp/tor/magnets.json')); P=[]; bad=[]
def s(n): shot('w'+n); P.append(f'/tmp/s/w{n}.png')
def want(w,ok,more=''): print('ok  ' if ok else 'BAD ',w,more,flush=True); (ok or bad.append(w))
def st():
    has=lambda: [x for x in open('/tmp/w/app.log',errors='replace').read().splitlines() if x.startswith('state: ')]
    k=len(has()); go({"to":"state"},.1)
    for _ in range(60):
        l=has()
        if len(l)>k: return J.loads(l[-1][7:])
        time.sleep(.1)
    raise SystemExit('no answer')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; rm -rf /tmp/smedia/Torrents/The.Quiet*")
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
go({"to":"link","file":M['film']['magnet']},6); s('link'); w=find('Watch now'); want('the button',bool(w)); t0=time.time(); tap(*( (w[1],w[2]) if w else (190,700)),1)
while time.time()-t0<30:
    x=st()
    if x['open'] and not x['loading'] and x['pos']>0: break
want('it plays',x['open'] and x['pos']>0,f"{time.time()-t0:.1f} s"); s('plays')
tap(192,200,.6); drag(30,681,260,681,wait=5,rest=.5); tap(192,200,.7); s('jumped'); x=st(); print('at',x['pos']); time.sleep(3)
# hold, slide
a=(192,416); xd('mousemove',round(100*S),round(300*S)); xd('mousedown',1); time.sleep(1); x1=st()['speed']; s('hold'); xd('mousemove',round(190*S),round(300*S)); time.sleep(.4); x2=st()['speed']; s('slid'); xd('mousemove',round(20*S),round(300*S)); time.sleep(.4); x3=st()['speed']; xd('mouseup',1); time.sleep(.6); x4=st()['speed']
want('hold: twice as fast, slide: another speed, let go: normal',(x1,x4)==(2,1) and x2>2 and x3<2,(x1,x2,x3,x4))
back(2.5); go({"to":"downloads"},4); s('dl'); w=words(); k=[t for t in w if 'Goes in' in t[0]]; want('it says when it goes',bool(k),[t[0] for t in w if 'watching' in t[0]])
hold(150,245,1,2); s('details'); back(2)
go({"to":"settings","page":"downloads"},2.5); s('set'); down(500,1); s('set2'); 
subprocess.run(['montage',*P,'-tile','6x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke')[:3]); print('ALL GOOD' if not bad else 'NOT GOOD',bad)

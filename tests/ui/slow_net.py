# a bad connection (slow.sh on 300 800 3): every part's first page, a video, a film, a song: how long until there's something, and what it says meanwhile
from ui import *
import ui
ui.mocks=lambda: None  # (slow.sh has started them)
P=[]
def s(n): shot('n'+n); P.append(f'/tmp/s/n{n}.png')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; rm -rf /tmp/mky/covers /tmp/mky/pics /tmp/mky/peek")
t0=time.time(); up('/tmp/mky',wait=6); s('start6'); tap(300,30,.5); back(2.2); back(4)
def state():
    k=len([x for x in open('/tmp/w/app.log',errors='replace').read().splitlines() if x.startswith('state: ')]); go({"to":"state"},.1)
    for _ in range(80):
        l=[x for x in open('/tmp/w/app.log',errors='replace').read().splitlines() if x.startswith('state: ')]
        if len(l)>k: return json.loads(l[-1][7:])
        time.sleep(.1)
    return {}
def until(what,f,most=40):
    t=time.time()
    while time.time()-t<most:
        if f(): break
        time.sleep(.3)
    print(what,round(time.time()-t,1),'s',flush=True)
for t in ('youtube','watch','music','read'):
    tab(t,3); s(t+'3'); time.sleep(8); s(t+'11')
V={"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
go({"to":"video","video":V},1.2); s('v1'); until('a YouTube video',lambda:(lambda x:x.get('yt') and not x.get('loading') and x.get('pos',0)>0)(state())); time.sleep(4); s('v2')
go({"to":"show","type":"movie","id":"zzm4","name":"Lantern"},2); s('film2'); time.sleep(6); s('film8')
go({"to":"look","key":"3|movie|top"},3); s('look'); time.sleep(6); s('look9')
go({"to":"search"},2.5); typ('lantern'); key('Return',3); s('find'); time.sleep(8); s('find11')
subprocess.run(['montage',*P,'-tile','9x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke')[:3])

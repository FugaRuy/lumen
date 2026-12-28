# a bad connection: what you see right after a tap (a video, a film, a song), and until it plays
from ui import *
import ui
ui.mocks=lambda: None
P=[]
def s(n): shot('t'+n); P.append(f'/tmp/s/t{n}.png')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
up('/tmp/mky',wait=8); tap(300,30,.5); back(2.2); back(4)
def series(n,f):
    f(); t0=time.time()
    for k,at in enumerate((0.3,1.2,3,6,10,15)):
        w=at-(time.time()-t0)
        if w>0: time.sleep(w)
        s(f'{n}{k}')
tab('youtube',10); series('v',lambda:tap(160,250,0)); go({"to":"nothing"},2)
go({"to":"show","type":"movie","id":"zzm4","name":"Lantern"},9); series('f',lambda:tap(103,367,0)); back(2); back(2)
tab('music',5); down(500,2); s('m'); series('s',lambda:tap(120,300,0))
subprocess.run(['montage',*P,'-tile','7x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke|player:')[:20])

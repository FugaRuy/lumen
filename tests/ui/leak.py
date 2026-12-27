# The same things over and over: the memory has to stay the same after the first few times. Names of parts as arguments, N = how often.
# (glibc gives every thread its own pool and doesn't give much back, which looks like a leak: one pool here. Android's allocator does.)
import os
os.environ.update(MALLOC_ARENA_MAX='1', MALLOC_TRIM_THRESHOLD_='1000000', MALLOC_MMAP_THRESHOLD_='200000')
from ui import *
def use():
    p=sh('pgrep -x lumen-preview').split()[0]; m=re.search(r'Anonymous:\s+(\d+)',open(f'/proc/{p}/smaps_rollup').read()); r=int(m[1])//1024
    return [0,r],r
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
up('/tmp/mky',wait=11); tap(300,300,.5); back(); back(); print('start',use())
def video(): go({"to":"play","id":9412},5); back(3); back(2)
def yt(): tab('youtube',2); tap(190,250,5); back(3); back(2)
def show(): tab('watch',1.5); tap(130,250,3); back(2)
def read(): go({"to":"read","id":15300},4); down(500,.6); down(500,.6); down(500,.6); back(2); back(2)
def music(): tab('music',1.5); tap(70,350,3); tap(150,712,2); back(2); down(); down(); upw(); upw()
def tabs():
    for t in TABS: tab(t,1.2)
def manga():
    go({'to':'read','id':15268},3)
    for i in range(3): drag(330,400,60,400,.5)
    back(1.5); back(1.5)
def pages():
    for p in ('playback','downloads','look'): go({'to':'settings','page':p},1.2); back(.8)
    go({'to':'manga','id':1220},2); back(1)
V={"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
K=[0]
def small():
    K[0]+=1; go({"to":"video","video":{**V,"id":f"vid0000000{K[0]%8+1}"}},5); back(2); tab('music',1); tab('watch',1); tap(365,712,1.5)
def small2():
    K[0]+=1; go({"to":"video","video":{**V,"id":f"vid0000000{K[0]%8+1}"}},5); back(2); tap(150,712,2.5); back(2); tap(365,712,1.5)
def find():
    go({"to":"settings","page":"find"},2)
    for w in ('wi','manga','dark'): typ(w); time.sleep(.5); tap(345,71,.4)
    back(1.6)
def podcast(): go({"to":"source","id":996},2.5); down(400,.6); down(400,.6); back(1.6)
def film(): go({"to":"show","id":"zzs9"},3); down(300,.6); upw(300,.6); back(1.6)
def zoom():
    go({'to':'read','id':15268},3); tap(192,400,.1); tap(192,400,1.5); drag(192,500,192,300,.5); tap(192,400,.1); tap(192,400,1.2)
    for i in range(3): drag(330,400,60,400,.5)
    back(1.6); back(1.6)
def strip():
    go({"to":"read","id":15291},3)
    for i in range(12): down(600,.35)
    back(1.6); back(1.6)
def pick(): go({"to":"pick"},3); tap(192,640,3); back(1.6)
def lists(): tab('music',1); tap(256,122,1.5); tap(190,300,2.5); down(500,.5); back(1.6)
def report(name,f,k=6):
    o=[]
    for i in range(k): f(); o.append(use()[1])
    print(name,o,flush=True)
def covers():
    tab('read',1.5)
    for i in range(14): drag(192,640,192,240,.15,rest=0)
    for i in range(14): drag(192,240,192,640,.15,rest=0)
def comments():
    go({"to":"video","video":{**V,"id":"vid00000001"}},5); tap(55,358,2.5)
    for i in range(4): down(300,.6)
    back(1.6); back(1.6); tap(365,712,1.5)
def epub(): go({"to":"read","id":9764},3); [tap(360,400,.4) for _ in range(12)]; back(1.6); back(1.6)
N = int(os.environ.get('N', '7'))
for name in (sys.argv[1:] or ['tabs', 'video', 'yt', 'show', 'read', 'music', 'small', 'small2', 'find', 'podcast', 'film', 'zoom', 'strip', 'pick', 'lists', 'covers', 'comments', 'epub']): report(name, globals()[name], N)
print(alive(), log('panic|broke'))

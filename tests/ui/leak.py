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
import sys
for name in (sys.argv[1:] or ['tabs','video','yt','show','read','music']):
    f=globals()[name]; o=[]
    for i in range(int(os.environ.get("N","6"))): f(); o.append(use()[0][1])
    print(name,o,use())

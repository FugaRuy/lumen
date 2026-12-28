# nothing of the video before is behind the next one while that's loading; quality changes and the end keep their picture
from ui import *
from PIL import Image, ImageStat
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); bad=[]
def grab(): subprocess.run(['import','-window','root','/tmp/s/_g.png']); return Image.open('/tmp/s/_g.png').convert('RGB')
def light(im,x,y,x2,y2): return sum(ImageStat.Stat(im.crop([round(v*S) for v in (x,y,x2,y2)])).mean)/3
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
V=lambda i:{"kind":"video","id":f"vid0000000{i}","title":f"Garden video {i}","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
for k in range(3):
    go({"to":"video","video":V(1+k)},7); back(2.5); go({"to":"show","type":"movie","id":"zzm4","name":"Lantern"},5)
    im=grab(); page=round(max(light(im,0,310,384,400),light(im,0,440,384,520)),1)
    xd('mousemove',round(103*S),round(367*S)); xd('mousedown',1); time.sleep(.05); xd('mouseup',1); l=[]
    for _ in range(6): im=grab(); l.append(round(max(light(im,0,310,384,400),light(im,0,440,384,520)),1)); im.resize((288,624)).save(f'/tmp/s/op{k}{len(l)}.png')
    print('behind the film',l,'page',page); l=[x for x in l if abs(x-page)>4]; 
    if max(l+[0])>9: bad.append(f'film {k} {l}')
    back(2); back(2)
go({"to":"video","video":V(4)},7); a=light(grab(),0,60,384,120); go({"to":"video","video":V(5)},.0); l=[]
for _ in range(8): l.append(round(light(grab(),0,180,384,230),1))
print('from video to video',round(a),l); print(alive(),log('panic|broke')[:3]); print('ALL GOOD' if not bad else 'NOT GOOD',bad)

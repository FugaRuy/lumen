# every word on every page: is it light enough against what's behind it?  (OCR finds the words; the pixels say how they differ)
from ui import *
import numpy as np, cv2
def lum(a): a=a/255.0; a=np.where(a<=.03928,a/12.92,((a+.055)/1.055)**2.4); return a@np.array([.0722,.7152,.2126])
seen=set(); bad=[]
def look(name):
    shot(name); im=cv2.imread(f'/tmp/s/{name}-full.png'); H,W_=im.shape[:2]; k=W_/384
    import csv,io
    for neg in ('',' -negate'):
        sh(f'convert /tmp/s/{name}-full.png -colorspace Gray{neg} -resize 60% /tmp/s/_c.png')
        t=sh('tesseract /tmp/s/_c.png - --psm 11 tsv 2>/dev/null')
        for l in t.split('\n')[1:]:
            f=l.split('\t')
            if len(f)<12 or float(f[10])<70 or len(re.sub(r'[^A-Za-z0-9]','',f[11]))<3: continue
            x,y,w,h=[int(int(v)/.6) for v in f[6:10]]
            box=im[max(0,y-2):y+h+2,max(0,x-2):x+w+2]
            if box.size==0: continue
            L=lum(box.reshape(-1,3).astype(float)); lo,hi=np.percentile(L,[4,96]); 
            # text is the smaller part: compare its strongest pixels with the median behind it
            m=np.median(L); fg=hi if hi-m>m-lo else lo; c=(max(fg,m)+.05)/(min(fg,m)+.05)
            key=(f[11],name[:3])
            if c<3.2 and key not in seen: seen.add(key); bad.append((round(c,1),name,f[11],int(x/k),int(y/k)))
def done():
    for b in sorted(bad)[:70]: print(b)
    print(len(bad),'words under 3.2')
if __name__=='__main__':
    sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
    up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2)
    look('music'); down(400); time.sleep(.6); look('music2'); tap(160,122,2) ; look('songs'); tap(243,122,2); look('lists')
    tab('youtube',3); look('yt'); tab('watch',3); look('watch'); down(400); time.sleep(.6); look('watch2'); tab('read',3); look('read'); tap(130,177,2); look('upd'); tap(210,177,2); look('hist'); tap(284,177,2); look('browse'); tap(106,122,2); look('books')
    tab('settings',2); look('set')
    for g in ('look','watch','youtube','music','reading','downloads','sources','storage','backup','accounts','advanced','about','torrents','privacy'): go({"to":"settings","page":g},1.8); look('set-'+g); back(1.2)
    go({"to":"manga","id":5},3); look('manga'); back(1.5); go({"to":"show","type":"series","id":"zzs9","name":"Kind Regards"},4); look('show'); down(500); time.sleep(.6); look('show2'); back(1.5)
    go({"to":"play","id":9201},3); tap(150,712,2); look('player'); tap(75,770,2); look('next'); back(1.5); back(1.5)
    go({"to":"video","video":{"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}},7); look('ytw'); back(1.5)
    go({"to":"pick"},2); look('pick'); back(1.5); go({"to":"read","id":9763},4); look('book'); tap(192,400,1); look('book2'); back(1.5); back(1.5)
    done(); print(alive(),log('panic|broke'))

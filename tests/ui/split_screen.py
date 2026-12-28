# split screen and the small pop-up window: python3 split_screen.py 384 410 [part]   (width and height in dp)
from ui import *
import ui
w,h=int(sys.argv[1]),int(sys.argv[2]); part=sys.argv[3] if len(sys.argv)>3 else 'all'
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); N=[]
def s(n):
    subprocess.run(['import','-window','root','/tmp/s/_f.png']); sh(f'convert /tmp/s/_f.png -crop {round(w*S)}x{round(h*S)}+0+0 +repage -resize 33% /tmp/s/p{n}.png'); N.append(f'/tmp/s/p{n}.png')
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
sh(f"xdotool search --name '^Lumen$' windowsize {round(w*S)} {round(h*S)} windowmove 0 0"); time.sleep(2)
side=w>h
def tb(t,wait=2):
    i=['music','youtube','watch','read','settings'].index(t)
    tap(w*(.1+.2*i),h-16-(23 if h<480 else 32),wait) if not side else tap(40,h*(.17+.165*i),wait)
V={"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
if part in ('all','tabs'):
    for t in ('music','youtube','watch','read','settings'): tb(t,2.5); s(t)
    tb('music',1.5); go({"to":"now"},2.5); s('big'); 
    go({"to":"now"},2.5); s('now'); back(2)
if part in ('all','pages'):
    go({"to":"downloads"},2.5); s('downloads'); back(1.6)
    go({"to":"pick"},3); s('pick'); back(1.6)
    go({"to":"show","type":"series","id":"zzs9","name":"Kind Regards"},4); s('show'); drag(w/2,h*.75,w/2,h*.25,1); s('show2'); back(1.6)
    go({"to":"show","type":"movie","id":"zzm1","name":"A film"},5); s('film'); back(1.6)
    go({"to":"manga","id":5},4); s('manga'); back(1.6)
    go({"to":"source","id":996},3); s('pod'); back(1.6)
    go({"to":"add-source"},2.5); s('add'); back(1.6)
    go({"to":"settings","page":"playback"},2.5); s('spage'); back(1.6)
if part in ('all','playing'):
    go({"to":"video","video":V},6); s('yt'); back(2); s('ytsmall')
    go({"to":"play","id":9412},6); s('film-on'); tap(w/2,h*.3,1.2); s('film-buttons'); go({"to":"panel","page":"more"},2.5); s('film-more'); back(1.6); go({"to":"panel","page":"subs"},2.5); s('film-subs'); back(1.6); back(2)
    go({"to":"read","id":int(sys.argv[4]) if len(sys.argv)>4 else 41},4); s('reader'); tap(w/2,h/2,1.5); s('reader-buttons'); back(2)
print(len(N),alive(),log('panic|broke')[:3]); subprocess.run(['montage',*N,'-tile','6x','-geometry','420x+4+4','-background','gray','/tmp/s/z.png'])

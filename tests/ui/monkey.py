# random fingers. python3 monkey.py SEED SECONDS [data]
import random, sys
from ui import *
seed=int(sys.argv[1]); secs=int(sys.argv[2]); data=sys.argv[3] if len(sys.argv)>3 else '/tmp/mky'
R=random.Random(seed)
sh(f'rm -rf {data}; cp -r /tmp/shb {data}') if len(sys.argv)<=3 else None
sh('find /tmp/smedia /tmp/ab /tmp/fmedia /tmp/rt /tmp/bars -type f | sort > /tmp/w/mk-before')
ENV['LUMEN_OFFLINE']='/tmp/offline'; sh('rm -f /tmp/offline')
up(data,wait=11); tap(300,300,.5)
pid=sh('pgrep -x lumen-preview').split()[0]
acts=open(f'/tmp/w/mk-{seed}.txt','w'); t0=time.time(); n=0; pics=[]
def rss():
    try:
        s=open(f'/proc/{pid}/status').read(); return int(re.search(r'VmRSS:\s+(\d+)',s)[1])//1024, int(re.search(r'Threads:\s+(\d+)',s)[1]), len(os.listdir(f'/proc/{pid}/fd'))
    except Exception: return None
def say(*a):
    acts.write(f'{time.time()-t0:7.1f} '+' '.join(map(str,a))+'\n'); acts.flush()
def beat():
    try: os.remove('/tmp/news-tap')
    except OSError: pass
    b=open('/tmp/w/app.log',errors='ignore').read().count('back: '); s=time.time()
    json.dump({"to":"back1"},open('/tmp/news-tap','w'))
    while time.time()-s<20:
        time.sleep(.1)
        if open('/tmp/w/app.log',errors='ignore').read().count('back: ')>b: return time.time()-s
        if not alive(): return -1
    return 99
hooks=[{"to":"back"},{"to":"play","id":9201},{"to":"play","id":9412},{"to":"play","id":9428},{"to":"read","id":15300},{"to":"away"},{"to":"settings","page":"look"},{"to":"play","id":9422}]
deep=[{"to":"settings","page":p} for p in "about accounts addons advanced backup downloads look music network news notify own playback private reading sources subtitles tools torrents update youtube".split()]
deep+=[{"to":"back"},{"to":"away"},{"to":"back"},{"to":"source","id":1224},{"to":"source","id":992},{"to":"manga","id":1222},{"to":"manga","id":1220},{"to":"page","id":1000},{"to":"read","id":900},{"to":"read","id":9764},{"to":"read","id":9765},{"to":"read","id":902},{"to":"read","id":15291},{"to":"play","id":9412},{"to":"play","id":15302},{"to":"play","id":9428},{"to":"play","id":9201},{"to":"play","id":9422},{"to":"add-source"},{"to":"pick"},{"to":"show","type":"series","id":"zzs9","name":"Kind Regards","poster":""},{"to":"show","type":"movie","id":"zzm3","name":"","poster":""},{"to":"private"},{"to":"video","video":{"id":"vid00000001","title":"Garden video 1"}},{"to":"panel","page":"more"},{"to":"panel","page":"speed"},{"to":"panel","page":"cast"}]
DEEP=os.environ.get('DEEP'); hooks=deep if DEEP else hooks
print('start',rss())
while time.time()-t0<secs:
    n+=1; k=R.random(); x=R.randint(4,380); y=R.randint(40,790)
    if k<.50: say('tap',x,y); tap(x,y,R.choice([.15,.3,.6,1.2]))
    elif k<.56: say('hold',x,y); hold(x,y,.8,.4)
    elif k<.60: say('double',x,y); tap(x,y,.06); tap(x,y,.3)
    elif k<.76:
        x2=min(380,max(4,x+R.randint(-40,40))); y2=min(800,max(20,y+R.choice([-1,-1,1])*R.randint(80,500))); say('drag',x,y,x2,y2); drag(x,y,x2,y2,.3,steps=6,rest=R.choice([0,.2]))
    elif k<.83:
        x2=min(380,max(4,x+R.choice([-1,1])*R.randint(80,340))); say('side',x,y,x2,y); drag(x,y,x2,y,.3,steps=6,rest=0)
    elif k<.87: t=R.choice(list(TABS)); say('tab',t); tab(t,.6)
    elif k<(.875 if DEEP else .89): w=R.choice(['rain','a','quiet','salt 2','zz','the','12']); say('type',w); typ(w); key('Return',.4)
    elif k<(.93 if DEEP else .91): h=R.choice(hooks); say('hook',h); go(h,1.8)
    elif k<.985: say('back'); go({"to":"back1"},1.7)
    elif k<.992:
        off=not os.path.exists('/tmp/offline'); say('internet','off' if off else 'on'); sh('touch /tmp/offline' if off else 'rm -f /tmp/offline')
    else:
        say('KILL'); sh('pkill -9 -x lumen-preview'); time.sleep(.5); L=log('panic|broke|corrupt|locked'); L and print(L[:5]); up(data,wait=8,LUMEN_AGAIN='1'); pid=sh('pgrep -x lumen-preview').split()[0]
    if n%40==0:
        b=beat(); m=rss(); say('beat',b,m)
        if b==-1 or not alive(): print('!! DIED at',n); break
        if b>5: print('!! SLOW',b,'at',n,m)
    if n%(30 if DEEP else 60)==0:
        p=f'mk{seed}-{len(pics)}'; subprocess.run(f'import -window root jpg:- | convert - -resize 384x /tmp/s/{p}.png',shell=True); pics.append(p); say('pic',p)
print('actions',n,'end',rss(),'alive',alive(),log('panic|broke|corrupt|locked')[:10])
sh('find /tmp/smedia /tmp/ab /tmp/fmedia /tmp/rt /tmp/bars -type f | sort > /tmp/w/mk-after'); print('files gone:',sh('diff /tmp/w/mk-before /tmp/w/mk-after')[:500] or 'none')
if pics: subprocess.run(['montage',*[f'/tmp/s/{p}.png' for p in pics[:16]],'-tile','8x','-geometry','300x+3+3','-background','gray',f'/tmp/s/mk{seed}.png'])

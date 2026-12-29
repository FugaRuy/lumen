# Drives the preview by what's written on the screen. python3 -c "from ui import *" in /tmp/w
import subprocess, time, os, json, re, sys, signal
S=3.75; D=os.environ.get('D',':10'); os.environ['DISPLAY']=D
W,H=(3120,1440) if D==':12' else (1440,3120)
def sh(c,**k): return subprocess.run(c,shell=isinstance(c,str),capture_output=True,text=True,**k).stdout
def ensure():
    n=D[1:]
    if not sh(f'pgrep -f "[X]vfb :{n}"').strip():
        try: os.remove(f'/tmp/.X{n}-lock')
        except OSError: pass
        subprocess.Popen(['setsid','Xvfb',D,'-screen','0',f'{W}x{H}x24'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); time.sleep(2)
def mocks():
    if not sh('pgrep -f /tmp/w/[y]tmock.py').strip(): subprocess.Popen(['setsid','python3','/tmp/w/ytmock.py'],stdout=open('/tmp/w/mm.log','w'),stderr=subprocess.STDOUT)
    if not sh('pgrep -f tests/[c]atmock.py').strip(): subprocess.Popen(['setsid','python3','tests/catmock.py'],cwd='/home/claude/lumen',stdout=open('/tmp/w/cat.log','w'),stderr=subprocess.STDOUT)
    for f in ('podmock','newsmock'):
        if not sh(f'pgrep -f /tmp/w/[{f[0]}]{f[1:]}.py').strip(): subprocess.Popen(['setsid','python3',f'/tmp/w/{f}.py'],stdout=open(f'/tmp/w/{f}.log','w'),stderr=subprocess.STDOUT)
# (LUMEN_HOME=0: opens with Lumen's own music, as these checks expect; hub.py looks at how it really opens)
ENV=dict(LUMEN_HOME='0',LUMEN_PODCAST_API='http://127.0.0.1:9970/search',LUMEN_VPN='/tmp/vpn',LUMEN_YT_FEED='http://127.0.0.1:9971/yt',LUMEN_NEWS='/tmp/news-shown',LUMEN_TAP='/tmp/news-tap',LUMEN_YT_API='http://127.0.0.1:9973',LUMEN_SCREEN='1440',LUMEN_BARS='1',SLINT_SCALE_FACTOR='3.75',LUMEN_DOWNLOADS='/tmp/dl',LUMEN_MEDIA_DIR='/tmp/fmedia')
def up(data,welcome=False,wait=8,**env):
    ensure(); mocks(); sh('pkill -x lumen-preview'); time.sleep(1)
    try: os.remove('/tmp/news-tap')
    except OSError: pass
    e=dict(os.environ); e.update(ENV); e.update({k:str(v) for k,v in env.items()})
    if not welcome: e['LUMEN_NO_WELCOME']='1'
    subprocess.Popen([os.environ.get('BIN','target/debug/lumen-preview'),'--data',data],cwd='/home/claude/lumen',env=e,stdout=open('/tmp/w/app.log','a' if env.get('keep') else 'w'),stderr=subprocess.STDOUT,start_new_session=True); time.sleep(wait)
def alive(): return bool(sh('pgrep -x lumen-preview').strip())
def xd(*a): subprocess.run(['xdotool',*map(str,a)],capture_output=True)
def tap(x,y,wait=1.0):
    xd('mousemove',round(x*S),round(y*S)); time.sleep(.08); xd('mousedown',1); time.sleep(.08); xd('mouseup',1); time.sleep(wait)
def hold(x,y,secs=0.9,wait=1.0):
    xd('mousemove',round(x*S),round(y*S)); time.sleep(.08); xd('mousedown',1); time.sleep(secs); xd('mouseup',1); time.sleep(wait)
def drag(x,y,x2,y2,wait=1.0,steps=10,rest=.2):
    xd('mousemove',round(x*S),round(y*S)); time.sleep(.08); xd('mousedown',1)
    for i in range(1,steps+1): xd('mousemove',round((x+(x2-x)*i/steps)*S),round((y+(y2-y)*i/steps)*S)); time.sleep(.025)
    time.sleep(rest); xd('mouseup',1); time.sleep(wait)
def down(n=500,wait=1): drag(192,650,192,650-n,wait)
def upw(n=500,wait=1): drag(192,250,192,250+n,wait)
def typ(t):
    w=sh('xdotool search --name "^Lumen$"').split()
    if w: xd('windowfocus','--sync',w[-1])
    time.sleep(.3); xd('type','--delay','30',t); time.sleep(.5)
def key(k,wait=.6): xd('key',k); time.sleep(wait)
def go(o,wait=3): json.dump(o,open('/tmp/news-tap','w')); time.sleep(wait)
def back(wait=2.2): go({"to":"back1"},wait)
def shot(n): subprocess.run(['import','-window','root',f'/tmp/s/{n}-full.png']); subprocess.run(['convert',f'/tmp/s/{n}-full.png','-resize','40%',f'/tmp/s/{n}.png'])
def words(n=None):
    """[(text,x,y)] in dp, by line pieces"""
    if n is None: n='ocr'; subprocess.run(['import','-window','root','/tmp/s/ocr-full.png'])
    out=[]
    for neg in ('',' -negate',' -negate -lat 60x60-6%'):
        sh(f'convert /tmp/s/{n}-full.png -colorspace Gray{neg} -resize 60% /tmp/s/_o.png')
        t=sh('tesseract /tmp/s/_o.png - --psm 11 tsv 2>/dev/null')
        lines={}
        for l in t.split('\n')[1:]:
            c=l.split('\t')
            if len(c)<12 or not c[11].strip() or float(c[10])<35: continue
            lines.setdefault((c[2],c[3],c[4]),[]).append((c[11],int(c[6]),int(c[7]),int(c[8]),int(c[9])))
        for ws in lines.values():
            x0=min(w[1] for w in ws); x1=max(w[1]+w[3] for w in ws); y0=min(w[2] for w in ws); y1=max(w[2]+w[4] for w in ws)
            out.append((' '.join(w[0] for w in ws),(x0+x1)/2/.6/S,(y0+y1)/2/.6/S))
    return out
def find(t,ws=None,nth=0):
    ws=ws or words(); t=t.lower()
    r=[w for w in ws if w[0].lower()==t] or [w for w in ws if t in w[0].lower()]
    r.sort(key=lambda w:(len(w[0])-len(t)>3,w[2]))
    # the two passes find the same thing twice
    u=[]
    for w in r:
        if not any(abs(w[1]-v[1])<8 and abs(w[2]-v[2])<8 for v in u): u.append(w)
    return u[nth] if len(u)>nth else None
def tt(t,wait=1.5,nth=0,dy=0,need=True):
    w=find(t,nth=nth)
    if not w:
        if need: print('   NOT FOUND:',t)
        return False
    tap(w[1],w[2]+dy,wait); return True
def see(*ts):
    ws=words(); return [t for t in ts if not find(t,ws)]
def sheet(o,*n): subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','3x' if D==':12' else f'{len(n)}x1','-geometry','700x+4+4' if D==':12' else '420x+4+4',f'/tmp/s/{o}.png'])
def wide():
    for w in sh('xdotool search --name "^Lumen$"').split()[-1:]: xd('windowsize',w,W,H); xd('windowmove',w,0,0); time.sleep(1)
def log(pat='panic|cannot|error|failed|fault'): 
    l=[x for x in open('/tmp/w/app.log',errors='ignore').read().split('\n') if re.search(pat,x,re.I) and 'ALSA' not in x and 'ao/' not in x]
    return l
def api(p,b=None,m=None,port=8686):
    import urllib.request
    r=urllib.request.Request(f'http://127.0.0.1:{port}'+p,method=m or ('GET' if b is None else 'POST'),data=None if b is None else json.dumps(b).encode(),headers={'content-type':'application/json'})
    try: x=urllib.request.urlopen(r,timeout=60).read(); return json.loads(x) if x else None
    except Exception as e: return {'http':str(e),'body':getattr(e,'read',lambda:b'')()[:300]}
# Lumen's own parts by name, and the buttons of the bar (which open the panels when a tab has more than one app)
TABS=dict(music=0,youtube=1,watch=2,read=3,settings=4)
def tab(t,wait=2): go({"to":"tab","n":TABS[t]},wait)
BAR=dict(youtube=48,watch=144,read=240,settings=336)
def bar(t,wait=2): tap(BAR[t],780,wait)
def texts(n): 
    u=[]
    for w in words(n):
        if len(w[0])>2 and w[0] not in u: u.append(w[0])
    return ' | '.join(u)

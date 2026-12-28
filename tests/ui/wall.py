# The wall between YouTube and movies, shows and files: every way to open one while the other is there, in every state it can be in.
# Nothing of the one may be left when the other plays.
from ui import *
import re
bad=[]; n=0
def st():
    go({"to":"state"},1.8)
    l=[x for x in open('/tmp/w/app.log',errors='replace').read().splitlines() if x.startswith('state: ')]
    return json.loads(l[-1][7:]) if l else {}
def want(what,s,**k):
    global n; n+=1
    wrong={a:(s.get(a),b) for a,b in k.items() if not (b(s.get(a)) if callable(b) else s.get(a)==b)}
    print(('ok  ' if not wrong else 'BAD ')+what,wrong or '',flush=True)
    if wrong: bad.append(what); shot(f'wall-bad{len(bad)}')
FILM=dict(open=True,yt=False,page=False,small=False,shrink=False,watch='',comments=False,active=False,error='')
V=lambda i:{"kind":"video","id":f"vid0000000{i}","title":f"Garden video {i}","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
def yt(i=1): go({"to":"video","video":V(i),"over":True},7)
# ---- YouTube in some state
def page(): yt()
def small(): yt(); back(2.5)
def small_paused(): small(); tap(300,712,1)
def full(): yt(); tap(192,130,.6); tap(357,207,2)
def comments(): yt(); go({"to":"nothing","over":True},.1); tap(55,440,2)
def fast(): yt(); go({"to":"panel","page":"speed"},2); tt('2'); back(2)
def loading(): go({"to":"video","video":V(2),"over":True},.6); back(1.6)
def pip_page(): yt(); open('/tmp/wsmall','w').close(); time.sleep(1.5)
def pip_small(): small(); open('/tmp/wsmall','w').close(); time.sleep(1.5)
# ---- a film in some way
def from_sources(): go({"to":"show","type":"movie","id":"zzm4","name":"Lantern","over":True},5); print('   ',tt('Play')); time.sleep(9)
def episode(): go({"to":"show","type":"series","id":"zzs9","name":"Kind Regards","over":True},5); tap(101,365,9)
def library(): go({"to":"play","id":9412,"over":True},7)
def file(): go({"to":"open","file":"video:/tmp/smedia/Slow/Slow.mp4"},8)
def start():
    sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); sh('rm -f /tmp/wsmall'); up('/tmp/mky',wait=10,LUMEN_SMALL='/tmp/wsmall'); tap(300,30,.5); back(2.2); back(2.2)
WANT={'from_sources':'Lantern','episode':'','library':'','file':''}
def names(f): return [globals()[x] for x in f.split()]
if __name__=='__main__':
    which=sys.argv[1] if len(sys.argv)>1 else 'all'
    start()
    if which in ('all','film'):
        for f in names(sys.argv[2] if len(sys.argv)>2 else 'from_sources library episode file'):
            for y in names('small small_paused page full comments fast loading pip_page pip_small'):
                if f.__name__ in ('from_sources','episode') and y.__name__ in ('page','full','comments','fast','pip_page','pip_small'): continue # (its page isn't there to tap: the player is over it)
                y(); f(); sh('rm -f /tmp/wsmall'); time.sleep(.6); s=st()
                want(f'{y.__name__} → {f.__name__}',s,**FILM,speed=lambda v:v in (1,1.0,None),title=lambda t:'Garden' not in t and t!='',sub=lambda t:'Garden' not in t and 'Harbour' not in t)
                back(2.2); back(2.2); s=st()
                want('   and closed again',s,open=False,small=False,page=False,yt=False)
                for _ in range(3): back(1.7)
    if which in ('all','yt'):
        for f in names('library from_sources'):
            f(); go({"to":"panel","page":"speed"},2); tt('1.5'); back(2); s=st(); print('   film',s['title'],s['speed'])
            yt(3); s=st()
            want(f'{f.__name__} → YouTube',s,open=True,yt=True,page=True,small=False,speed=lambda v:v in (1,1.0),title=lambda t:'Garden' in t or 'LIGHTHOUSE' in t,youtube=lambda v:v in (True,None))
            back(2.5); s=st(); want('   small',s,open=False,small=True,yt=True)
            go({"to":"now"},3); s=st(); want('   big again',s,open=True,page=True,small=False,yt=True)
            back(2.2); tap(345,769 if f is from_sources else 712,1.5); s=st(); want('   closed',s,open=False,small=False)
            for _ in range(3): back(1.7)
    print(f'{n} looked at, {len(bad)} wrong',bad,log('panic|broke')[:3])
    print('ALL GOOD' if not bad and alive() else 'NOT GOOD')

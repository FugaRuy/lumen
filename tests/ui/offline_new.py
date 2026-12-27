# everything that came with rounds 61 to 77, without internet (and nothing that answers)
from ui import *
import urllib.request, sqlite3
sh("pkill -f 'tests/[n]ovel_mock.py'; pkill -f '[l]istmock.py'"); [subprocess.Popen(['setsid','python3']+a,cwd='/home/claude/lumen',stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL) for a in (['tests/novel_mock.py','9985'],['tests/listmock.py'])]
sh("pkill -f '[t]rack_mock.py'"); subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/track_mock.py','9960','8686','.3'],stdout=open('/tmp/w/track.log','w'),stderr=subprocess.STDOUT)
sh('pkill -x lumen-preview; rm -f /tmp/offline; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); time.sleep(1)
up('/tmp/mky',wait=11,LUMEN_OFFLINE='/tmp/offline',LUMEN_TRACK_MOCK='http://127.0.0.1:9960'); tap(300,300,.5); back(); back()
def call(p,b=None,m=None,base='http://127.0.0.1:8686'):
    r=urllib.request.Request(base+p,data=None if b is None else json.dumps(b).encode(),method=m,headers={'content-type':'application/json'})
    try: return json.loads(urllib.request.urlopen(r,timeout=60).read() or b'null')
    except Exception as e: return {'err':str(e)}
def q(x,*a): d=sqlite3.connect('/tmp/mky/library.db',timeout=20); r=d.execute(x,a).fetchall(); d.commit(); d.close(); return r
P=[]
def s(n): shot('o'+n); P.append(f'/tmp/s/o{n}.png')
call('/api/track/anilist/keys',{'client_id':'al-client'}); print(call('/api/track/anilist/token',{'token':'al-secret-token'}))
call('/api/read/add',{'section':'novel','url':'http://127.0.0.1:9985/fic/lamp','download':False}); nv=q("select id from sources where url like '%/fic/lamp'")[0][0]
ch=[r[0] for r in q("select id from items where source_id=? order by idx limit 5",nv)]
go({"to":"manga","id":5},4); back(1.6); go({"to":"read","id":ch[0]},4); back(1.6); back(1.6)   # chapter 1 was read (and what comes next was fetched ahead)
sent=lambda: len(call('/state',base='http://127.0.0.1:9960')['sent'])
# ---- the internet is gone
open('/tmp/offline','w').close(); sh("pkill -f '[y]tmock.py'; pkill -f '[c]atmock.py'; pkill -f '[p]odmock.py'; pkill -f 'tests/[n]ovel_mock.py'; pkill -f '[l]istmock.py'"); time.sleep(8)
for t in ('music','youtube','watch','read','settings'): tab(t,2); s(t)
go({"to":"read","id":ch[0]},4); s('n1'); back(1.6); go({"to":"read","id":ch[1]},4); s('n2'); back(1.6); go({"to":"read","id":ch[4]},3); s('n5'); back(1.6); back(1.6)
go({"to":"source","id":996},3); s('pod'); go({"to":"show","type":"series","id":"zzs9","name":"Kind Regards"},4); s('show'); go({"to":"show","type":"movie","id":"zzm4","name":"Not in the library"},6); s('film')
go({"to":"video","video":{"kind":"video","id":"vid00000009","title":"Garden video 9","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}},7); s('yt'); back(2); s('ytback'); back(1.6)
tab('music',1); tap(256,122,1.5); down(700,.6); down(700,.6); down(700,.8); tt('Import',1.5); tt('From a link',2); typ('https://open.spotify.com/playlist/rainy01?si=abc'); key('Return',4); s('list'); back(1.6); back(1.6)
go({"to":"manga","id":5},3); tap(356,60,1.5); tt('Tracking'); time.sleep(4); s('track'); a=sent(); print('sent before',a); shot('k'); print(tt('Chapters read') and '')
tap(342,680,.2); tap(342,680,1); s('track2'); time.sleep(4); print('sent offline',sent()-a, q("select progress,dirty from track_links where source_id=5") if True else '')
back(1.6); back(1.6); go({"to":"pick"},4); s('pick'); back(1.6)
tab('settings',1.5); go({"to":"settings","page":"tester"},1) if 0 else None
os.remove('/tmp/offline'); time.sleep(25); print('sent once online',call('/state',base='http://127.0.0.1:9960')['sent'][a:]); print(alive(),log('panic|broke'))
subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png'])

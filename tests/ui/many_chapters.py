# many chapters at once, stopped and wanted again, with two groups' chapters of the same name; Lumen killed twice.  many_ch.py [SECS] [SEED]
import hashlib, json, os, random, shutil, sqlite3, subprocess, sys, time, urllib.request, urllib.error, zipfile
SECS=int(sys.argv[1]) if len(sys.argv)>1 else 40; R=random.Random(int(sys.argv[2]) if len(sys.argv)>2 else 1)
W='/tmp/lumen-ch'; P=8733; B=f'http://127.0.0.1:{P}'; EXE='/home/claude/lumen/target/debug/lumen'
shutil.rmtree(W,ignore_errors=True); os.makedirs(W); shutil.copytree('/tmp/shb',W+'/data',ignore=shutil.ignore_patterns('pics','cache'))
db=sqlite3.connect(W+'/data/library.db',timeout=20)
ids=[r[0] for r in db.execute("select id from items where source_id=1000 and status!='done' order by idx limit 80")]
for a,b in zip(ids[::2],ids[1::2]):
    t,n=db.execute('select title,chap_num from items where id=?',(a,)).fetchone(); db.execute('update items set title=?, chap_num=? where id=?',(t,n,b))
db.commit(); url=dict(db.execute(f"select id,url from items where id in ({','.join(map(str,ids))})"))
db.execute("update items set status='remote' where status in ('queued','downloading','paused','error')"); k=db.execute("select value from settings where key='main'").fetchone()
import re
for key,v in db.execute("select key,value from settings where value like '%media_dir%'").fetchall(): db.execute('update settings set value=? where key=?',(re.sub(r'"media_dir":"[^"]*"','"media_dir":"'+W+'/media"',v),key))
db.commit(); db.close()
env={**os.environ,'LUMEN_HEADLESS':'1','LUMEN_DATA':W+'/data','LUMEN_PORT':str(P),'LUMEN_MEDIA_DIR':W+'/media','LUMEN_NO_BROWSER':'1'}
log=open(W+'/log','w'); eng=[None]
def start():
    eng[0]=subprocess.Popen([EXE],env=env,stdout=log,stderr=log)
    for _ in range(100):
        try: return urllib.request.urlopen(B+'/api/info',timeout=2).read()
        except Exception: time.sleep(.2)
    raise SystemExit(open(W+'/log').read()[-2000:])
def call(p,b=None,m=None):
    r=urllib.request.Request(B+p,data=None if b is None else json.dumps(b).encode(),headers={'content-type':'application/json'},method=m or ('POST' if b is not None else 'GET'))
    try: return json.loads(urllib.request.urlopen(r,timeout=60).read() or b'null')
    except urllib.error.HTTPError as e: return {'error':e.read().decode()[:200]}
def rows():
    db=sqlite3.connect(W+'/data/library.db',timeout=20); r={x[0]:x[1:] for x in db.execute(f"select id,status,file,error from items where id in ({','.join(map(str,ids))})")}; db.close(); return r
import atexit; atexit.register(lambda: eng[0].kill())
start(); print(call('/api/info').get('media_dir'))
before={os.path.join(d,x) for d,_,f in os.walk(W+'/media') for x in f}
call('/api/items/bulk',{'ids':ids,'action':'download'})
t=time.time(); kills=[SECS*.35,SECS*.7]
while time.time()-t<SECS:
    js=call('/api/jobs'); act=R.choices(['pause','resume','cancel','again','twice','both'],[5,7,4,8,6,6])[0]; pick=lambda *st: R.choice([j for j in js if j['status'] in st] or [None])
    if act in('pause','cancel') and (j:=pick('running','queued')): call(f"/api/jobs/{j['id']}/{act}",{})
    elif act=='resume' and (j:=pick('paused')): call(f"/api/jobs/{j['id']}/resume",{})
    elif act=='again': call(f"/api/items/{R.choice(ids)}/download",{'preset':''})
    elif act=='twice' and (j:=pick('running')): call(f"/api/jobs/{j['id']}/cancel",{}); call(f"/api/items/{j['item_id']}/download",{'preset':''})
    elif act=='both' and (j:=pick('running')): call(f"/api/jobs/{j['id']}/pause",{}); call(f"/api/jobs/{j['id']}/resume",{})
    if kills and time.time()-t>kills[0]: kills.pop(0); eng[0].kill(); eng[0].wait(); start(); call('/api/jobs/all/resume',{})
    time.sleep(R.random()*.1)
print('done in between:',sum(r[0]=='done' for r in rows().values()))
call('/api/jobs/all/resume',{})
for _ in range(3):
    for i,r in rows().items():
        if r[0] not in('done','queued','downloading'): call(f'/api/items/{i}/download',{'preset':''})
    t=time.time()
    while time.time()-t<150 and any(j['status'] in('queued','running','paused') for j in call('/api/jobs')): time.sleep(.4)
time.sleep(1); r=rows(); bad=[]
print('not there:',len([1 for x in r.values() if x[0]!='done']),list({i:x for i,x in r.items() if x[0]!='done'}.items())[:4])
import functools, atexit
HD={'referer':'http://127.0.0.1:9941/series/epic/','user-agent':'Mozilla/5.0 (Linux; Android 14) Chrome/130'}
@functools.cache
def want(u): return [hashlib.md5(urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:9941/img/epic/{u.rstrip('/').rsplit('-',1)[1]}/{k}.png",headers=HD)).read()).hexdigest() for k in range(1,5)]
for i,x in r.items():
    if x[0]!='done': continue
    try: z=zipfile.ZipFile(x[1]); got=[hashlib.md5(z.read(n)).hexdigest() for n in sorted(z.namelist()) if n[0].isdigit()]
    except Exception as e: bad.append((i,x[1],str(e))); continue
    if got!=want(url[i]): bad.append((i,x[1],len(got),[a==b for a,b in zip(got,want(url[i]))]))
print('wrong pages:',len(bad),bad[:4]); print('files of their own:',len({x[1] for x in r.values()})==len(ids))
after={os.path.join(d,x) for d,_,f in os.walk(W+'/media') for x in f}-before-{x[1] for x in r.values()}
print('nobody\'s files:',len(after),sorted(after)[:4]); print('pieces:',[os.path.join(d,x) for d,_,f in os.walk(W+'/data/getting') for x in f][:4]); print('crash:',[x for x in open(W+'/log') if 'panick' in x][:2]); eng[0].kill()

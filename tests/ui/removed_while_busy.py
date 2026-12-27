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

def walk(): return sorted(os.path.join(d,x) for d,_,f in os.walk(W+'/media') for x in f)+sorted(d for d,_,f in os.walk(W+'/media') if '.lumen' in d)+[d for d,_,f in os.walk(W+'/data/getting') if d!=W+'/data/getting']
call('/api/items/bulk',{'ids':ids[:30],'action':'download'}); time.sleep(4)
js=[j for j in call('/api/jobs') if j['status']=='running']; print('running',[(j['title'],j['stage']) for j in js]); print(len(walk()))
run=[j['item_id'] for j in js]
print(call('/api/items/bulk',{'ids':run,'action':'delete'})); time.sleep(3)
print('after deleting the ones at work:',[x for x in walk() if any(f'.lumen-{i}.' in x or x.endswith(f'/{i}') for i in run)], [j['status'] for j in call('/api/jobs') if j['item_id'] in run])
print(call('/api/sources/1000?files=true',None,'DELETE')); time.sleep(4)
print('after removing the manga:',walk()[:8],[ (j['title'],j['status']) for j in call('/api/jobs') if j['status'] in('running','queued','paused')][:5]); 
# and back again: undo
import json as J
u=call('/api/undo',{}) if 0 else None
print([x for x in open(W+'/log') if 'panick' in x])

from ui import *
import sqlite3, glob
f=glob.glob('/tmp/dl/Lumen backup*.zip')[0]
sh('rm -rf /tmp/new1; mkdir /tmp/new1'); up('/tmp/new1',welcome=True,wait=11,LUMEN_PICK=f)
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
s('j1'); tt('Get my backup back',18); s('j2') 
tt('Open Lumen',3); s('j3'); time.sleep(2); tab('music',1); tap(256,122,2); down(300,1); s('j4')
print(alive()); 
if not alive(): up('/tmp/new1',wait=11,LUMEN_AGAIN='1'); s('j5')
def dump(p):
    c=sqlite3.connect(f'file:{p}/library.db?mode=ro',uri=True); d={}
    for (t,) in c.execute("select name from sqlite_master where type='table' and name not like 'sqlite%'").fetchall(): 
        try: d[t]=[tuple(r) for r in c.execute(f'select * from {t}').fetchall()]
        except Exception as e: d[t]=str(e)
    return d
A,B=dump('/tmp/mky2'),dump('/tmp/new1')
for t in A:
    if A[t]!=B.get(t):
        a,b=set(map(str,A[t])),set(map(str,B.get(t) or []))
        print('==',t,len(A[t]),len(B.get(t) or []),'only old',len(a-b),'only new',len(b-a)); [print('   -',x[:170]) for x in sorted(a-b)[:6]]; [print('   +',x[:170]) for x in sorted(b-a)[:6]]
a=json.load(open('/tmp/mky2/app-settings.json')); b=json.load(open('/tmp/new1/app-settings.json')); print({k:(a.get(k),b.get(k)) for k in set(a)|set(b) if a.get(k)!=b.get(k)})
subprocess.run(['montage',*P,'-tile','8x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke'))

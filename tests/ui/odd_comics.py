from ui import *
import urllib.request, sqlite3, random
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); time.sleep(1)
up('/tmp/mky',wait=11); tap(300,300,.5); back(); back()
def call(p,b=None,m=None): r=urllib.request.Request('http://127.0.0.1:8686'+p,data=None if b is None else json.dumps(b).encode(),method=m,headers={'content-type':'application/json'}); return json.loads(urllib.request.urlopen(r,timeout=60).read() or b'null')
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')

print(call('/api/read/import',{'section':'book','folder':'/tmp/oddc'}))
db=sqlite3.connect('/tmp/mky/library.db'); l=db.execute("select id,file,title from items where file like '/tmp/oddc/%' order by file").fetchall(); print(len(l))
import sys
only=sys.argv[1:] 
for i,f,t in l:
    n=os.path.basename(f)[:2]
    if only and n not in only: continue
    go({"to":"read","id":i},3.2); s('c'+n); 
    if n in('02','03','04','05','14','22'):
        for k in range({'02':2,'03':4,'04':7,'05':1,'14':2,'22':4}[n]): tap(330,400,1.1); s(f'c{n}_{k}')
    if log('panic|broke'): print(n,log('panic|broke')); break
    back(2)
print(len(P)); subprocess.run(['montage',*P,'-tile','11x','-geometry','220x+3+3','-label','%f','-background','gray','/tmp/s/z.png']); print(alive(),log('panic|broke'))

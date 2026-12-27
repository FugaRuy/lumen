from ui import *
import sqlite3
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); time.sleep(1)
up('/tmp/mky',wait=11); tap(300,300,.5); back(); back()
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
db=sqlite3.connect('/tmp/mky/library.db'); i=db.execute("select id from items where source_id=1000 and status='done' order by idx limit 1 offset 3").fetchone()[0]
import urllib.request
c=db.execute("select id,title from sources where url like '%strip%'").fetchall(); print(c)
def call(p,b=None): r=urllib.request.Request('http://127.0.0.1:8686'+p,data=None if b is None else json.dumps(b).encode(),headers={'content-type':'application/json'}); return json.loads(urllib.request.urlopen(r,timeout=60).read() or b'null')
if c: i=db.execute("select id from items where source_id=? order by idx limit 1",(c[0][0],)).fetchone()[0]
call(f"/api/manga/m/{c[0][0] if c else 1000}/set",{"reader":{"mode":"webtoon"}})
go({"to":"read","id":i},5)
s('v0'); down(300,1); s('v1'); tap(100,500,.08); tap(100,500,1); s('v2'); drag(300,500,60,500,.8); s('v3'); down(500,1); s('v4'); down(500,1); s('v5'); tap(200,400,.08); tap(200,400,1); s('v6'); down(400,1); s('v7')
def pos(): return sqlite3.connect('/tmp/mky/library.db').execute('select position,duration from items where id=?',(i,)).fetchone()
print(pos()); back(2.5); print(pos()); go({"to":"read","id":i},4); s('v8')
subprocess.run(['montage',*P,'-tile','10x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png']); print(alive(),log('panic|broke'))

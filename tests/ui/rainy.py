from ui import *
import sqlite3
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
import sqlite3 as _s
_c=_s.connect('/tmp/mky/library.db'); cols=[r[1] for r in _c.execute('pragma table_info(items)')]
for k in range(22):
    b=dict(zip(cols,_c.execute('select * from items where id=?',(9201+k%3,)).fetchone())); b.update(id=50000+k,url=b['url']+f'#{k}',title=f'Song number {k+1}')
    _c.execute(f"insert into items({','.join(cols)}) values({','.join('?'*len(cols))})",[b[x] for x in cols])
_c.commit(); _c.close()

up('/tmp/mky',wait=11); tap(300,300,.5); back(1); back(1)
n=[]
def s(x): shot('q'+x); n.append('q'+x)
def q(sql): return sqlite3.connect('/tmp/mky/library.db').execute(sql).fetchall()
def post(path,b): return sh(f"curl -s -X POST -H 'content-type: application/json' -d '{json.dumps(b)}' http://127.0.0.1:8686{path}")
ids=[r[0] for r in q("select id from items where section='music' and is_audio=1 order by id limit 24")]
print(ids)
print(post('/api/playlists',{"name":"Rainy day","items":ids}))
pid=q("select id from playlists where name='Rainy day'")[0][0]
print(post(f"/api/playlists/{pid}",{"add":ids}))
ids=[9202]+ids[3:15]
pid=q("select id from playlists where name='Rainy day'")[0][0]
order=lambda: [r[0] for r in q(f"select item_id from playlist_items where playlist_id={pid} order by pos")]
def pull(y0,y1,hold=0,steps=14):
    xy=lambda y:(int(S*362),int(S*y))
    a=xy(y0); xd('mousemove',*a); time.sleep(.08); xd('mousedown',1)
    for k in range(1,steps+1): b=xy(y0+(y1-y0)*k/steps); xd('mousemove',*b); time.sleep(.02)
    time.sleep(hold)
up_=lambda w=1:(xd('mouseup',1),time.sleep(w))

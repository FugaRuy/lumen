import sqlite3,shutil,os,random,time
D='/tmp/huge'
os.system('pkill -x lumen-preview; rm -rf /tmp/huge; cp -r /tmp/shb /tmp/huge')
c=sqlite3.connect(D+'/library.db'); now=int(time.time())
cols=[r[1] for r in c.execute('pragma table_info(items)')]; print(cols)
top=lambda t: c.execute(f'select max(id) from {t}').fetchone()[0]
song=dict(zip(cols,c.execute('select * from items where id=9201').fetchone()))
def add(base,n,**f):
    i=top('items')+1; rows=[]
    for k in range(n):
        r=dict(base); r['id']=i+k; r['idx']=k
        for a,b in f.items(): r[a]=b(k) if callable(b) else b
        rows.append([r[x] for x in cols])
    c.executemany(f"insert into items({','.join(chr(34)+x+chr(34) for x in cols)}) values({','.join('?'*len(cols))})",rows)
W='amber river lantern quiet harbour stone paper winter blue copper glass north evening small green violet hollow summer'.split()
def words(k,n=2): r=random.Random(k); return ' '.join(r.choice(W) for _ in range(n)).title()
sc=[r[1] for r in c.execute('pragma table_info(sources)')]
def src(base,**f):
    r=dict(zip(sc,c.execute('select * from sources where id=?',(base,)).fetchone())); r['id']=top('sources')+1; r.update(f)
    c.execute(f"insert into sources({','.join(chr(34)+x+chr(34) for x in sc)}) values({','.join('?'*len(sc))})",[r[x] for x in sc]); return r['id']
add(song,8000,url=lambda k:f'huge:song:{k}',title=lambda k:f'{words(k)} {k}',uploader=lambda k:f'{words(k//40,2)}',added_at=lambda k:now-k*600,last_played=lambda k:0)
long=dict(zip(cols,c.execute('select * from items where id=9412').fetchone()))
s=src(long['source_id'],url='huge:videos',title='Five thousand videos')
add(long,5000,source_id=s,url=lambda k:f'huge:v:{k}',title=lambda k:f'Video {k} {words(k,3)}',last_played=0,watched=0,position=0)
pod=dict(zip(cols,c.execute('select * from items where id=9428').fetchone()))
p=src(pod['source_id'],url='huge:pod',title='Every day since 2015')
add(pod,4000,source_id=p,url=lambda k:f'huge:p:{k}',title=lambda k:f'Episode {4000-k} {words(k,3)}',status='remote',file='',date_upload=lambda k:now-k*86400,last_played=0,watched=0,position=0)
ch=c.execute("select * from items where section='manga' limit 1").fetchone(); ch=dict(zip(cols,ch))
m=src(ch['source_id'],url='huge:manga',title='The longest story',in_library=1)
add(ch,4000,source_id=m,url=lambda k:f'huge:c:{k}',title=lambda k:f'Chapter {4000-k}',chap_num=lambda k:4000-k,status='remote',file='',watched=lambda k:int(k>3500),position=0)
for i in range(1500): src(m,url=f'huge:m:{i}',title=f'{words(i,3)} {i}',in_library=1)
for i in range(600): c.execute('insert into playlists(name,created) values(?,?)',(words(i,2)+f' {i}',now-i))
pl=c.execute('select max(id) from playlists').fetchone()[0]
ids=[r[0] for r in c.execute("select id from items where url like 'huge:song:%' limit 6000")]
c.executemany('insert into playlist_items(playlist_id,item_id,pos) values(?,?,?)',[(pl,x,n) for n,x in enumerate(ids)])
c.commit(); print('song src',song['source_id'],'videos',s,'pod',p,'manga',m,'playlist',pl,'items',c.execute('select count(*) from items').fetchone(), 'section', song['section'],song['status'])

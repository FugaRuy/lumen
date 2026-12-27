# chapters by two groups: once in the list; choosing several
from ui import *
import sqlite3
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
c=sqlite3.connect('/tmp/mky/library.db'); c.execute("PRAGMA journal_mode=delete")
c.execute("UPDATE items SET uploader='Paper Lanterns', watched=0, position=0, new_at=0 WHERE source_id=5")
cols=[r[1] for r in c.execute("PRAGMA table_info(items)") if r[1]!='id']
top=c.execute("select max(id) from items").fetchone()[0]+5000
for i,(iid,n) in enumerate(c.execute("select id,chap_num from items where source_id=5 and chap_num between 3 and 12").fetchall()):
    row=dict(zip(cols,c.execute(f"select {','.join(cols)} from items where id=?",(iid,)).fetchone()))
    row.update(url=row['url']+'?g=owls',uploader='Night Owls',title=f"Ch. {n:g}",status='remote',file='')
    c.execute(f"insert into items(id,{','.join(cols)}) values({','.join('?'*(len(cols)+1))})",[top+i]+[row[k] for k in cols])
c.execute("delete from settings where key='kv:twins'"); c.commit(); c.close()
P=[]
def s(n): shot('g'+n); P.append(f'/tmp/s/g{n}.png')
Q=lambda q: sqlite3.connect('/tmp/mky/library.db').execute(q).fetchall()
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2); tab('read')
print('twins',Q("select count(*),sum(twin>0) from items where source_id=5"))
go({"to":"manga","id":5},3); s('page'); down(420); time.sleep(1); s('list'); 
tap(364,560,1.2); s('menu'); print(tt('another version')); s('vers'); back(2.2)
tap(364,560,1.2); print(tt('Choose more')); s('choose'); tap(150,430,.5); hold(150,618,1.0); time.sleep(.6); s('range'); print(texts('grange')[:120])
tap(46,683,1.8); s('read'); print(Q("select count(*) from items where source_id=5 and watched=1"))
back(2.2); tab('read'); s('lib'); hold(70,300,1.0); s('held'); print(tt('Choose more')); s('sel'); tap(190,480,.5); hold(310,480,1.0); time.sleep(.5); s('sel2'); tap(192,683,1.5); s('cats'); back(2.2); s('stopped'); print(texts('gstopped')[:80])
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','9x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

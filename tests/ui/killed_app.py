# killed while you watch, listen and read: how much is lost?
from ui import *
import sqlite3
D='/tmp/mky'
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
def q(s): c=sqlite3.connect(D+'/library.db'); r=c.execute(s).fetchone(); c.close(); return r
def kill(): sh('pkill -9 -x lumen-preview'); time.sleep(1)
c=sqlite3.connect(D+'/library.db'); c.execute("update items set position=0,watched=0 where id in (9412,9201,9428,9763)"); c.commit(); c.close()
P=[]
def s(n): shot('k'+n); P.append(f'/tmp/s/k{n}.png')
up(D,wait=10); tap(300,30,.5); back(2.2); back(2.2)
go({"to":"play","id":9412},0); t=time.time(); time.sleep(21); s('film'); kill(); print('watched about',round(time.time()-t-2.5),'s, kept',q("select position from items where id=9412"))
up(D,wait=8,LUMEN_AGAIN='1'); s('a1'); go({"to":"play","id":9428},0); t=time.time(); time.sleep(17); s('pod'); kill(); print('listened about',round(time.time()-t-2.5),'s, kept',q("select position from items where id=9428"))
up(D,wait=8,LUMEN_AGAIN='1'); s('a2'); go({"to":"read","id":9763},4); 
for i in range(4): drag(192,600,192,200,.5)
time.sleep(1); s('book'); w=texts('kbook')[:160]; kill(); print('book',q("select position from items where id=9763"))
up(D,wait=8,LUMEN_AGAIN='1'); s('a3'); go({"to":"read","id":9763},4); s('book2'); print(w); print(texts('kbook2')[:160])
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

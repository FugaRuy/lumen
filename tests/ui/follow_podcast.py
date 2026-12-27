from ui import *
import sqlite3
sh('pkill -x lumen-preview; rm -rf /tmp/fresh; mkdir -p /tmp/fresh')
P=[]
def s(n): shot('f'+n); P.append(f'/tmp/s/f{n}.png')
def q(x): d=sqlite3.connect('/tmp/fresh/library.db',timeout=20); r=d.execute(x).fetchall(); d.close(); return r
up('/tmp/fresh',wait=9); tap(300,300,.5); back(2); back(2)
def add(link,wait=4): go({"to":"add-source"},2.5); tap(140,131,.6); typ(link); key('Return',wait); tap(190,331,4)
add('http://127.0.0.1:9970/huge'); s('1'); print(tt('Follow',1) and 0); shot('k'); tap(320,780,2); s('2'); print(q("select title,follow,(select count(*) from items i where i.source_id=s.id),(select count(*) from items i where i.source_id=s.id and status!='remote') from sources s where kind='feed'")); back(1.6)
add('http://127.0.0.1:9970/feed2'); tap(100,505,.8); s('3'); tap(320,700,2.5); s('4'); print(q("select title,follow,(select count(*) from items i where i.source_id=s.id),(select count(*) from items i where i.source_id=s.id and status!='remote') from sources s where kind='feed'"))
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','9x','-geometry','380x+3+3','-background','gray','/tmp/s/z.png'])

from ui import *
import sqlite3
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
def q(sql): return sqlite3.connect('/tmp/mky/library.db').execute(sql).fetchall()
n=[]
def s(x): shot('q'+x); n.append('q'+x)
def killed(name):
    time.sleep(3.5); s(name+'a'); sh('pkill -9 -x lumen-preview'); time.sleep(.5)
    up('/tmp/mky',wait=9,LUMEN_AGAIN='1'); s(name+'b')
up('/tmp/mky',wait=11); tap(300,300,.5); back(); 
tap(256,122,1.8); down(300,1); tt('List 2 for the road'); time.sleep(1); killed('list')
back(); tab('read'); tap(106,122,1.5); killed('books')
go({"to":"read","id":900},4); down(400,1); killed('book'); back(); back()
go({"to":"manga","id":1220},2.5); killed('manga'); back()
tab('watch'); go({"to":"play","id":15301},4); killed('film'); print(open('/tmp/mky/where.json').read())
print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','10x','-geometry','250x+3+3','-background','gray','/tmp/s/z.png'])

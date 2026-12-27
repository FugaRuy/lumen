from ui import *
import sqlite3
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
n=[]
def s(x): shot('q'+x); n.append('q'+x)
up('/tmp/mky',wait=11); tap(300,300,.5); back(3)
tab('watch'); s('0'); go({"to":"away","over":True},2)
c=sqlite3.connect('/tmp/mky/library.db'); c.execute("update items set title='Renamed while away' where id=9412"); c.commit(); c.close()
time.sleep(6); s('1'); go({"to":"back","over":True},3); s('2')
c=sqlite3.connect('/tmp/mky/library.db'); c.execute("update items set title='Second name' where id=9412"); c.commit(); c.close()
go({"to":"away","over":True},2); go({"to":"back","over":True},2.5); s('3')
print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','10x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png'])

from ui import *
import sqlite3
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky /tmp/smedia2; cp -r /tmp/shb /tmp/mky; cp -r /tmp/smedia /tmp/smedia2')
c=sqlite3.connect('/tmp/mky/library.db')
c.execute("update items set file=replace(file,'/tmp/smedia/','/tmp/smedia2/')"); c.execute("update settings set value=replace(value,'/tmp/smedia','/tmp/smedia2')"); c.commit(); c.close()
up('/tmp/mky',wait=11); tap(300,300,.5); back(1); back(1); time.sleep(2); back(1)
n=[]
def q(sql): return sqlite3.connect('/tmp/mky/library.db').execute(sql).fetchall()
def s(x): shot('q'+x); n.append('q'+x)
tab('watch'); tap(359,71,1.5); tap(150,150,2.5); print(tt('Videos')); time.sleep(1.5); tap(150,222,1); s('1')
left=lambda: q("select id,status from items where source_id=1224 and season=1 order by episode")
files=lambda: sh("find /tmp/smedia2 -name '*Kind*' | wc -l").strip()
tap(358,305,1.2); s('2'); print(left(),files()); tap(334,716,1.5); s('3'); print(left(),files())
tap(358,222,1.2); s('4'); print(tt('Delete 7 files')); time.sleep(1.5); s('5'); print(left(),files()); tap(334,716,1.5); s('6'); print(left(),files())
back(1.2); down(500,1); s('7'); down(300,1); s('8')
print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','6x','-geometry','340x+3+3','-background','gray','/tmp/s/z.png'])

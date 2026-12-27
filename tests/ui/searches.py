from ui import *
import sqlite3
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
up('/tmp/mky',wait=11); tap(300,300,.5); back(); back(); time.sleep(2); back()
n=[]
def s(x): shot('q'+x); n.append('q'+x)
tab('music'); s('0'); tap(263,71,1.5); s('1'); typ('night'); time.sleep(2.5); s('2'); key('Return',2.5); s('3'); down(400,1.5); s('4')
tap(150,122,2.5); s('5'); back(); s('6'); back()
tab('youtube'); tap(263,71,1.5); s('7'); typ('gard'); time.sleep(2); s('8'); key('Return',3); s('9'); down(500,2); s('10'); back(); back(); back()
tab('watch'); tap(309,71,1.5); s('11'); typ('win'); time.sleep(3); s('12'); key('Return',3); s('13'); back(); back()
tab('read'); tap(311,71,1.5); s('14'); typ('winter'); time.sleep(2.5); s('15'); key('Return',3); s('16')
print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','9x','-geometry','280x+3+3','-background','gray','/tmp/s/z.png'])

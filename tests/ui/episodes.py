from ui import *
import sqlite3
sh('pkill -9 -x lumen-preview'); up('/tmp/huge',wait=14); tap(300,300,.5); back(); back()
c=sqlite3.connect('/tmp/huge/library.db'); n=[]
def s(x): shot('e'+x); n.append('e'+x)
m=c.execute("select id from items where source_id=1225 order by idx limit 1 offset 2500").fetchone()[0]
go({"to":"play","id":m},7); tap(192,300,.6); go({"to":"panel","page":"episodes"},4); s('1')
drag(192,400,192,700,2,steps=20,rest=.6); s('2')
for i in range(12): drag(192,350,192,780,.4,steps=8,rest=.1)
time.sleep(2); s('3'); print(tt('Earlier ones')); time.sleep(2.5); s('4'); tap(192,500,6); s('5')
go({"to":"play","id":15304},6); tap(192,300,.6); go({"to":"panel","page":"episodes"},4); s('6'); print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','8x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png'])

# no animations at all ("Remove animations", battery saver): does everything still arrive where it should?
from ui import *
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=12,LUMEN_TEXT='1.0|384|still'); tap(300,300,.5); back(3)
P=[]
def s(n): shot('q'+n); P.append(f'/tmp/s/q{n}.png')
go({"to":"play","id":9201},4); tap(150,712,2); s('full'); time.sleep(1); s('full2')
tap(60,770,2); s('queue'); back(2); back(2); s('closed')
tab('watch',1); tap(216,71,4); s('pick'); time.sleep(3); s('pick2'); back(2.2)
go({"to":"read","id":15268},4); s('manga1'); drag(330,400,60,400,.8); s('manga2'); drag(330,400,60,400,.8); s('manga3'); back(2.2); back(2.2)
go({"to":"play","id":9412},6); tap(192,400,1); s('video'); go({"to":"panel","page":"speed"},2); s('panel'); back(2); back(3)
tab('music',1); tap(256,122,1.5); s('lists'); tab('settings',1.5); s('settings'); go({"to":"settings","page":"look"},2); s('look'); 
subprocess.run(['montage',*P,'-tile','8x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke'))

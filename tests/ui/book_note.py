# a note: a long one scrolls along, and Back keeps it
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
P=[]
def s(n): shot('b'+n); P.append(f'/tmp/s/b{n}.png')
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2)
go({"to":"read","id":9763},5); hold(150,400,1.1); time.sleep(.8); tap(56,755,1.5)
for i in range(5): typ(f'Line {i} of a note that is a lot longer than the box it is in. ')
time.sleep(1); s('n1'); back(2.4); s('n2'); back(2.4); tap(192,300,1); tap(46,785,1.5); tap(300,122,1.2); s('n3')
print(alive(),log('panic|broke'))
back(2.2); back(2.2); tap(192,300,1); tap(119,785,1.2); typ('harbour lamp'); key('Return',3); s('n4')
subprocess.run(['montage',*P,'-tile','7x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

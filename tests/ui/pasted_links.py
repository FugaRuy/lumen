# channel, playlist and wrong links typed in YouTube's search
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
P=[]
def s(n): shot('l'+n); P.append(f'/tmp/s/l{n}.png')
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2)
tab('youtube'); tap(263,71,1.5); typ('sea'); key('Return',4); tap(200,205,4); s('ch'); back(2); back(2)
for i,u in enumerate(['https://www.youtube.com/playlist?list=PLharbour','https://www.youtube.com/@nobody','https://youtu.be/vid00000002']):
    tab('youtube'); tap(263,71,1.5); typ(u); key('Return',5); s(f'a{i}'); back(2); s(f'b{i}'); 
    if i>0: back(2)
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

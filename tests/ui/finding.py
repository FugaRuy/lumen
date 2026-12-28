# finding something to watch: popular, see all, search, the page of a film and a show, saving, sources and their filters
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); P=[]
def s(n): shot('f'+n); P.append(f'/tmp/s/f{n}.png')
part=sys.argv[1] if len(sys.argv)>1 else 'a'
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4); tab('watch',3)
if part=='a':
    s('home'); down(500,1); s('home2'); down(600,1); s('home3'); down(600,1); s('home4'); down(600,1); s('home5')
    [upw(900,.4) for _ in range(5)]; tap(334,302,2.5); s('all'); down(500,1); s('all2'); back(2)
    tap(309,71,2); s('empty'); typ('wi'); time.sleep(2.5); s('typed'); key('Return',3.5); s('found'); down(500,1.5); s('found2')
    tap(80,300,4); s('page'); down(500,1); s('page2'); down(600,1); s('page3'); back(2); s('back')
if part=='b':
    go({"to":"show","type":"movie","id":"zzm1","name":"A film"},6); s('film'); down(300,1); s('film2'); tap(120,360,2); s('f1080'); down(400,1); s('f2'); upw(900,1); 
    tap(356,461*832/832,2); s('saved'); back(2); s('w1')
    go({"to":"show","type":"series","id":"zzs9","name":"Kind Regards"},5); s('show'); hold(192,560,1,2); s('hold'); back(2); down(300,1.5); s('show2'); tap(200,400,4); s('ep')
subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke')[:3])

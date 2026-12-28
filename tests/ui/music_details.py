# Music: choosing artists, moods, new releases, an artist's page, the sleep timer, a song's name and cover
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); P=[]
def s(n): shot('d'+n); P.append(f'/tmp/s/d{n}.png')
part=sys.argv[1] if len(sys.argv)>1 else 'a'
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
if part=='a':
    down(430,1); s('home2'); tt('Add or remove',2.5); s('ask'); down(300,1); s('ask2'); tap(120,300,1); tap(260,300,1); s('ask3')
    back(2); s('after'); down(500,1); s('moods'); tt('Chill',3); s('chill'); tap(100,260,3); s('chill-list'); back(2); back(2)
    s('back'); down(300,1); tt('New releases and charts',3); s('new'); down(500,1); s('new2'); back(2)
    upw(900,1); upw(900,1); down(560,1); tt('The Low Tide',3); s('artist'); down(500,1); s('artist2')
if part=='c':   # choosing artists
    down(430,1); down(300,1); tap(181,335,3); s('ask'); down(300,1); s('ask2'); upw(400,1); tap(70,330,1); tap(190,330,1); tap(310,330,1); s('ask3'); tap(190,190,1); typ('zz'); time.sleep(2.5); s('askfind'); key('Return',2); s('askfind2')
    tap(300,316,.8); [key('BackSpace',.05) for _ in range(3)]; typ('juno vale'); key('Return',3); s('askclear'); tap(192,632,3); s('done'); down(430,1); down(300,1); s('mine')
if part=='b':   # the sleep timer; a song's menu and its name
    go({"to":"now"},2.5); tap(338,761,2); s('sleep'); tap(87,391,2); s('sleep15'); tap(328,761,2); s('sleep-on'); tap(330,508,1.5); s('sleep-after'); tap(284,547,1.5); s('heart'); tap(190,761,2.5); s('words'); tap(190,761,2)
    tap(355,63,2); s('menu'); down(300,1); s('menu2'); tt('Change name',2.5,need=False) or tt('Edit',2.5); s('edit')
subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke')[:3])

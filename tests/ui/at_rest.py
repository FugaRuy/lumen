# every page at rest: nothing may keep moving (each picture costs battery). `still.py off` = nothing answers.
from frames import *
import sqlite3
D='/tmp/mky'; off=len(sys.argv)>1
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
c=sqlite3.connect(D+'/library.db'); one=lambda q: (c.execute(q).fetchone() or [None])[0]
pod=one("select source_id from items where id=9428"); show=one("select meta_id from items where meta_type='series' limit 1"); pl=one('select max(id) from playlists'); c.close()
if off: ENV.update(LUMEN_YT_API='http://127.0.0.1:1',LUMEN_PODCAST_API='http://127.0.0.1:1')
up(D,wait=20,LUMEN_FRAMES='1'); 
if off: sh("pkill -f '[y]tmock.py'; pkill -f '[c]atmock.py'; pkill -f '[p]odmock.py'")
tap(300,30,.5); back(); back()
bad=[]
def rest(name,wait=8,secs=3):
    time.sleep(wait if not off else wait+8); m=mark(); time.sleep(secs); k=len(cost(m)); shot('st')
    if k>2: bad.append((name,k)); sh(f'cp /tmp/s/st.png "/tmp/s/still{len(bad)}.png"')
    print(f'{"BAD" if k>2 else "ok "} {name:30s} {k} pictures in {secs} s')
for n,x in ((5,'YouTube'),(6,'Watch'),(7,'Read')): go({"to":"tab","n":n},1); rest('panels of '+x,3)
tab('music',2); rest('music home',2)
for x,n in ((148,'songs'),(256,'playlists'),(352,'albums')): tap(x,122,1); rest(n,2)
tap(263,71,1.5); rest('music search',1); typ('night'); key('Return',2); rest('music found'); back(); back()
tab('youtube',2); rest('youtube home'); 
for x,n in ((165,'subscriptions'),(262,'history'),(340,'later')): tap(x,122,1); rest(n)
tap(263,71,1.5); typ('garden'); key('Return',2); rest('youtube found'); back(); back()
tab('watch',2); rest('watch'); tap(309,71,1.5); typ('win'); key('Return',2); rest('watch found'); back(); back()
tab('read',2); rest('manga',60)
for x,n in ((130,'updates'),(210,'history'),(290,'browse')): tap(x,177,1); rest(n,4)
for x,n in ((106,'books'),(188,'novels'),(340,'audiobooks')): tap(x,122,1); rest(n,4)
tab('settings',2); rest('settings',4)
for p in ('playback','youtube','accounts','notify','news','backup','torrents','tools','about','find','private','reading','manga-sources'): go({"to":"settings","page":p},1); rest('settings: '+p,5); back(1.6)
go({"to":"manga","id":1220},2); rest('manga page'); back(1.6)
go({"to":"source","id":pod},2); rest('podcast'); back(1.6)
go({"to":"show","id":"zzs9"},2); rest('show page'); back(1.6)
go({"to":"read","id":9764},3); rest('a book',3); back(1.6); back(1.6)
go({"to":"read","id":15291},3); rest('a chapter',5); back(1.6); back(1.6)
go({"to":"pick"},2); rest('pick for me'); back(1.6)
print(alive(),log('panic|broke'),bad)

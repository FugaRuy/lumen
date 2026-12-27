# torrents in Downloads: start now, pause, go on, finished, open, delete with its files
from ui import *
import json as J
M=J.load(open('/tmp/tor/magnets.json'))
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; cp /tmp/tor/season.torrent /tmp/open-none")
P=[]
def s(n): shot('t'+n); P.append(f'/tmp/s/t{n}.png')
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2)
go({"to":"copied","file":"/tmp/open-none"},3); drag(190,640,190,440,.8); drag(190,640,190,440,.8); drag(190,640,190,440,1); s('below'); print(tt('setup',1.2) if words('tbelow').count('setup')>1 else 'one setup'); tap(190,640,1); s('exe')
tap(294,701,3); s('dl'); tap(262*1.2,232*1.2,3); s('now'); tap(262*1.2,232*1.2,2); s('paused'); tap(262*1.2,232*1.2,2); s('on'); time.sleep(6); s('done')
tap(190,280,2.5); s('page'); back(2)
go({"to":"link","file":M['season']['magnet']},3); s('again'); back(2)
tab('music'); tap(309,71,2); tap(286*1.2,232*1.2,1.5); s('del'); 
print([t for t in texts('tdel')][:40])
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])
print(sh("ls -R /tmp/mky /tmp/smedia/Torrents | grep -i harbour | head"))

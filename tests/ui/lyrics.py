# lyrics: the sung line stays in sight (long lines too), scroll away and it comes back, tap a line and the song goes there
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; mkdir -p /tmp/mky/lyrics")
L=["[offset:+500]","[00:01.00]A short first line","[00:04.00]This one is a lot longer than the screen is wide, so it takes three whole rows of it","[00:08.00]Another very long line that goes on and on until it doesn't fit on one row either","[00:12.00]Short","[00:15.00]And a line that wraps around at the end of the row it's on","[00:18.00][00:30.00]The words that come twice in this song","[00:21.00]","[00:22.00]Lights in the harbour, lights in the harbour, lights in the harbour","[00:25.00]<00:25.00>Every <00:25.50>word <00:26.00>timed","[00:27.00]Almost there now, only a few more long lines are left for us to sing","[00:33.00]One more long line before it ends, to see if the last ones stay in sight","[00:36.00]The end"]
json.dump({"found":True,"synced":"\n".join(L),"plain":None,"instrumental":False},open('/tmp/mky/lyrics/9201.json','w'))
songs=[{"id":i,"title":t,"artist":"Night Bakery","album":"","duration":40.0,"thumb":"","vid":"","offline":True,"talk":False,"video":False} for i,t in ((9201,'Paper Planes'),(9202,'Undertow'),(9203,'Good Bones'))]
json.dump({"order":[0,1,2],"songs":songs,"at":0,"shuffle":False,"repeat":0,"radio":False},open('/tmp/mky/queue.json','w'))
open('/tmp/mky/queue-at','w').write('0')
P=[]
def s(n): shot('l'+n); P.append(f'/tmp/s/l{n}.png')
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2); tab('music')
tap(300,712,1); tap(120,712,1); tap(191,770,1.2); s('a'); time.sleep(6); s('b'); time.sleep(6); s('c')
drag(190,200,190,420); time.sleep(.6); s('looking'); time.sleep(5.5); s('back'); tap(150,330,1.2); s('tapped'); tap(348,684,.6); s('toast')
print(alive(),log('panic|broke|the next song')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

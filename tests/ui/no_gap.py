# the last seconds of a song: what follows is changed just then
from ui import *
import sys
def lib(at,secs,repeat=0,ids=(9201,9202,9203)):
    sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
    T={9201:'Paper Planes',9202:'Undertow',9203:'Good Bones'}
    songs=[{"id":i,"title":T[i],"artist":"Night Bakery","album":"","duration":40.0,"thumb":"","vid":"","offline":True,"talk":False,"video":False} for i in ids]
    json.dump({"order":list(range(len(songs))),"songs":songs,"at":at,"shuffle":False,"repeat":repeat,"radio":False},open('/tmp/mky/queue.json','w'))
    open('/tmp/mky/queue-at','w').write(str(secs))
    up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2); tab('music')
P=[]
def s(n): shot('n'+n); P.append(f'/tmp/s/n{n}.png'); t=texts('n'+n); return [x for x in ('Paper Planes','Undertow','Good Bones') if x in t.split('Listen again')[-1]][:3], t[:150]
which=sys.argv[1] if len(sys.argv)>1 else 'abcd'
if 'a' in which:
    lib(0,24); tap(300,712,1); tap(120,712,1.5); tap(348,684,.5); tap(348,684,.5); print('repeat one', s('rep')); time.sleep(17); print('  again', s('rep2')); print(log('the next song|panic'))
if 'b' in which: # shuffled around in the last seconds: the third one after the first
    lib(0,20); tap(300,712,1); tap(120,712,1); tap(75,770,2); tap(305,193,1.2); print('queue', s('q')); time.sleep(20); print('  then', s('q2')); print('  undo'); 
    print(log('panic|broke|the next song'))
if 'd' in which: # pulled up in the last seconds, and next pressed right after
    lib(0,20); tap(300,712,1); tap(120,712,1); tap(75,770,2); drag(355,258,355,190); time.sleep(1.5); print('moved', s('d')); time.sleep(17); print('  then', s('d2')); print(log('panic|broke|the next song'))
if 'e' in which: # next, by hand, when the next one is ready
    lib(0,25); tap(300,712,5); tap(345,712,4); print('next', s('e')); tap(345,712,.15); tap(345,712,4); print('next twice', s('e2')); print(log('panic|broke|the next song'))
if 'c' in which: # sleep at the end of this song
    lib(0,20); tap(300,712,1); tap(120,712,1); tap(337,770,1.5); s('sl'); print(tt('End of')); time.sleep(20); print('sleep', s('sl2')); print(log('panic|broke|the next song'))
subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

# the YouTube part with a small video: random taps there only
from ui import *
import random
R=random.Random(64)
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=12); tap(300,300,.5); back(3)
t0=time.time(); n=0; seen={'small':0,'big':0}
while time.time()-t0<200:
    n+=1; k=R.random()
    if k<.2: tab('youtube',.5); tap(R.randint(20,300),R.randint(180,620),R.choice([.3,1.5,4]))
    elif k<.4: go({"to":"back1"},1.6)
    elif k<.55: tap(R.randint(20,250),712,R.choice([.2,.8]))
    elif k<.62: tap(R.choice([300,345]),712,.4)
    elif k<.7: drag(190,190,190,R.choice([60,330]),.8)
    elif k<.8: tab(R.choice(list(TABS)),.5)
    elif k<.9: tap(R.randint(4,380),R.randint(40,790),.4)
    else: go(R.choice([{"to":"play","id":9201},{"to":"play","id":9412},{"to":"play","id":9428},{"to":"read","id":15300}]),2.5)
    if not alive(): print('DIED',n); break
print(n,alive(),log('panic|broke|corrupt'))
for i in range(6): go({"to":"back1"},1.6)
shot('end64')

# what's really in use (not free memory that wasn't handed back): start, and after each lot of random tapping
import random, sys
from ui import *
R=random.Random(int(sys.argv[1])); lots=int(sys.argv[2]); secs=int(sys.argv[3])
def used():
    p=sh('pgrep -x lumen-preview').split()[0]
    n=open('/tmp/w/app.log',errors='ignore').read().count('Total (incl')
    subprocess.run(['timeout','100','gdb','-p',p,'-batch','-ex','set language c','-ex','call ((int(*)(unsigned long))malloc_trim)(0)','-ex','call ((void(*)(void))malloc_stats)()'],capture_output=True)
    t=open('/tmp/w/app.log',errors='ignore').read().split('Total (incl')[-1]; m=re.search(r'in use bytes\s+=\s+(\d+)',t)
    a=int(re.search(r'Anonymous:\s+(\d+)',open(f'/proc/{p}/smaps_rollup').read())[1])//1024
    return int(m[1])>>20, a
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=12); tap(300,300,.5); back(3)
for t in TABS: tab(t,1.5)
tab('music',3); print('start (in use MB, whole MB)',used(),flush=True)
src=open('monkey.py').read(); hooks=re.search(r'^deep=.*\n^deep\+=.*$',src,re.M)[0]; exec(hooks)
for k in range(lots):
    t0=time.time(); n=0
    while time.time()-t0<secs:
        n+=1; r=R.random(); x=R.randint(4,380); y=R.randint(40,790)
        if r<.5: tap(x,y,R.choice([.15,.3,.6]))
        elif r<.7: drag(x,y,min(380,max(4,x+R.randint(-40,40))),min(800,max(20,y+R.choice([-1,-1,1])*R.randint(80,500))),.3,steps=6,rest=0)
        elif r<.76: drag(x,y,min(380,max(4,x+R.choice([-1,1])*R.randint(80,340))),y,.3,steps=6,rest=0)
        elif r<.82: tab(R.choice(list(TABS)),.6)
        elif r<.92: go(R.choice(deep),1.8)
        else: go({"to":"back1"},1.7)
        if not alive(): print('DIED'); sys.exit()
    for i in range(12): go({"to":"back1"},1.6)
    for t in TABS: tab(t,1.5)
    tab('music',3); shot(f'use{k}'); print('after',n,used(),flush=True)

# sideways: 832 x 384 dp
import os
os.environ['D']=':12'
from ui import *
def start(data='/tmp/mky',src='/tmp/shb',**k):
    sh(f'pkill -9 -x lumen-preview; rm -rf {data}; cp -r {src} {data}')
    up(data,wait=11,**k); sh("xdotool search --name '^Lumen$' windowsize 3120 1440 windowmove 0 0"); time.sleep(2); tap(700,30,.5); back(1); back(1); time.sleep(2); back(1)
TABS={'music':68,'youtube':133,'watch':197,'read':262,'settings':327}
def wtab(t,wait=1.8): tap(40,TABS[t]-10,wait)
N=[]
def s(x): shot('w'+x); N.append('w'+x)
def sheet(cols=4,w=620):
    sh('rm -f /tmp/s/z.png'); subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in N],'-tile',f'{cols}x','-geometry',f'{w}x+4+4','-background','gray','/tmp/s/z.png'])

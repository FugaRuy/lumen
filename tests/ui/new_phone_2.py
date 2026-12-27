from ui import *
import glob
P=[]
def s(n): shot('b'+n); P.append(f'/tmp/s/b{n}.png')
f=glob.glob('/tmp/dl/Lumen backup*.zip')[0]
sh('pkill -9 -x lumen-preview; rm -rf /tmp/new1; mkdir /tmp/new1')
up('/tmp/new1',wait=9,welcome=True,LUMEN_PICK=f); tt('Get my backup back',18); up('/tmp/new1',wait=9,welcome=True,LUMEN_AGAIN='1') if not alive() else None
tap(306,419,4); s('w3'); tt('Open Lumen',3); tab('music'); tap(309,71,3); s('w5'); time.sleep(10); s('w6'); time.sleep(10); s('w7'); 
print(tt('Lost episode 1',.1,need=False)); w=find('Lost episode 1'); tap(343,(w[2]+10) if w else 500,2.5); s('w9'); w=find('Lost episode 2'); tap(295,(w[2]+10) if w else 500,2.5); s('w10')
print([(t['name'],t.get('finished'),t['state'],t.get('files'),t.get('error')) for t in api('/api/torrents')])
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

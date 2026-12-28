# clips: from a film with subtitles, from YouTube, from a film that comes straight from a link; as a video, a GIF and only sound
import os, sys, json, subprocess, time, glob
os.environ['CAT_FILE']='/tmp/smedia/Slow/Slow.mp4'
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True); time.sleep(.5)
from ui import *
wide_=os.environ.get('D')==':12'
P=[]; bad=[]
def s(n): shot('c'+n); P.append(f'/tmp/s/c{n}.png')
def made(what,t=170):
    t0=time.time()
    while time.time()-t0<t:
        j=[x for x in api('/api/jobs') if x['kind']=='export']
        if j and j[0]['status'] in ('done','error') and j[0]['id'] not in seen: seen.add(j[0]['id']); break
        time.sleep(.5)
    else: bad.append(what+': never ready'); return
    j=j[0]; j['out']=j['out'].replace('Downloads/Lumen','/tmp/dl'); print(what,j['status'],j['title'],j['out'],j['error'][:120])
    if j['status']!='done': bad.append(what); return
    print('   ',sh(['ffprobe','-v','error','-show_entries','stream=codec_name,width,height:format=duration,size','-of','csv=p=0',j['out']]).replace('\n',' '))
    return j['out']
seen=set()
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
if wide_: wide()
def clip(): go({"to":"panel","page":"more"},2); tt('Make a clip') or tt('clip'); time.sleep(1.2)
def make(): tap(*((735,22) if wide_ else (192,770)),1.2)
which=sys.argv[1] if len(sys.argv)>1 else 'all'
if which in('all','film'):
    go({"to":"play","id":int(os.environ.get('FILM','15301'))},6); s('film'); clip(); s('panel'); make(); f=made('film'); time.sleep(1); s('said')
    if f: sh(f'ffmpeg -loglevel error -y -ss 3 -i "{f}" -frames:v 1 /tmp/s/cout.png'); P.append('/tmp/s/cout.png')
    clip(); tt('GIF'); s('gif'); make(); made('GIF'); clip(); tt('Only sound'); s('mp3'); make(); made('sound'); back(2.5); back(2.5)
if which in('all','link'):
    go({"to":"show","type":"movie","id":"zzm9","name":"Driftwood"},6); tap(103,367,8); clip(); s('quiet'); tt('Video'); s('link'); make(); made('from a link'); back(2.5); back(2.5)
if which in('all','yt'):
    go({"to":"video","video":{"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}},7); clip(); tt('Video'); time.sleep(.5); s('yt'); tt('10 MB'); make(); made('YouTube')
subprocess.run(['montage',*P,'-tile','5x' if wide_ else '8x','-geometry','600x+3+3' if wide_ else '330x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke|clip:')[:3]); print('ALL GOOD' if not bad else 'NOT GOOD',bad)
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True)

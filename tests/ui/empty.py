# a new Lumen with nothing in it: every page says what to do. "offline": without internet as well
from ui import *
off=len(sys.argv)>1
sh('pkill -x lumen-preview; rm -rf /tmp/fresh; mkdir -p /tmp/fresh; rm -f /tmp/offline'); off and sh('touch /tmp/offline')
P=[]
def s(n): shot('e'+n); P.append(f'/tmp/s/e{n}.png')
up('/tmp/fresh',wait=9,LUMEN_OFFLINE='/tmp/offline'); tap(300,300,.5); back(2); back(2)
tab('music',3); s('m1')
for i,x in enumerate((85,155,325)): tap(x,122,2); s(f'm{i+2}')
tab('youtube',3); s('y1')
for i,x in enumerate((140,240,330)): tap(x,122,2); s(f'y{i+2}')
tab('watch',3); s('w1')
tab('read',2.5); s('r1')
for i,x in enumerate((130,210,300)): tap(x,177,2); s(f'r{i+2}')
for i,x in enumerate((106,188,340)): tap(x,122,2); s(f'r{i+5}')
tab('settings',2); s('s0')
go({"to":"downloads"},2); s('d'); 
for p in ('playback','quality','subtitles','youtube','music','reading','addons','own','accounts','downloads','torrents','network','storage','look','notify','sources','advanced','tools','manga-cats','manga-sources','track-trakt'): go({"to":"settings","page":p},2); s('p-'+p)
go({"to":"pick"},3); s('pick')
print(alive(),log('panic|broke')[:4]); subprocess.run(['montage',*P,'-tile','10x','-geometry','380x+3+3','-background','gray','/tmp/s/z.png'])

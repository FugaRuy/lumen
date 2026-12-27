from ui import *
import ui
def X(c): subprocess.run(f'xdotool {c}',shell=True)
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
P=[]
def s(n): shot('y'+n); P.append(f'/tmp/s/y{n}.png')
V={"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
up('/tmp/mky',wait=9); tap(300,300,.5); back(2); back(2)
at=lambda x,y: f'mousemove {int(x*ui.S)} {int(y*ui.S)}'
go({"to":"video","video":V},7); tap(192,120,1); s('0')
X(at(220,240)+' mousedown 1'); time.sleep(1.5); s('held'); X('mouseup 1'); time.sleep(1.2); s('let')
for k in range(3):
    tap(192,120,.8); X(at(200,240)+' mousedown 1'); time.sleep(.5); s(f'h{k}')
    go({"to":"video","video":{**V,"id":f"vid0000000{k+2}"}},.1); time.sleep(1.4+k*.7); X('mouseup 1'); time.sleep(5); s(f'a{k}')
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','9x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png'])

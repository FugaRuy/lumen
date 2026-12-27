# the equalizer: ready-made ones, a slider, back, and it's still there the next time
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
songs=[{"id":i,"title":t,"artist":"Night Bakery","album":"","duration":40.0,"thumb":"","vid":"","offline":True,"talk":False,"video":False} for i,t in ((9201,'Paper Planes'),(9202,'Undertow'),(9203,'Good Bones'))]
json.dump({"order":[0,1,2],"songs":songs,"at":0,"shuffle":False,"repeat":1,"radio":False},open('/tmp/mky/queue.json','w'))
open('/tmp/mky/queue-at','w').write('0')
P=[]
def s(n): shot('e'+n); P.append(f'/tmp/s/e{n}.png')
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2); tab('music')
tap(300,712,1); tap(120,712,1); tap(277,770,1.2); s('sound'); print(tt('Equalizer')); s('eq'); print(tt('Extra bass')); s('bass')
T=lambda: json.load(open('/tmp/mky/app-settings.json')).get('tones')
print(T()); drag(192,650,192,590,.8); s('slid'); print(T()); drag(326,650,326,760,.8); s('slid2'); print(T())
back(2.2); s('back'); back(2.2); s('back2')
sh('pkill -x lumen-preview'); time.sleep(1); up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2); tab('music'); tap(300,712,1); tap(120,712,1); tap(277,770,1.2); s('again')
print(alive(),log('panic|broke|sound:|lavfi|Filter')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

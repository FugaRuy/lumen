from ui import *
n=[]
def s(x): shot('g'+x); n.append('g'+x)
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; rm -f /tmp/metered')
ENV.update(LUMEN_METERED='/tmp/metered')
up('/tmp/mky',wait=9); tap(300,300,.5); back(); tab('settings'); time.sleep(1)
tap(311,71,2)
def w(x): tap(345,71,.6); typ(x); time.sleep(1)
typ('dark'); time.sleep(1); s('1'); tap(350,190,1); s('2')
w('subtit'); s('3'); w('xyzzy'); s('4'); w('mobile'); s('5'); print(tt('On mobile')); time.sleep(1); s('6'); print(tt('480p')); time.sleep(1.5); s('7')
print(api('/api/settings')['mobile_quality'])
w('manga'); s('8'); w('4k'); s('9')
V={"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
go({"to":"video","video":V},7); tap(192,120,.5); s('a'); back(1.5); back(1.5); open('/tmp/metered','w').close(); time.sleep(6)
go({"to":"video","video":{**V,"id":"vid00000003"}},7); tap(192,120,.5); s('b'); os.remove('/tmp/metered')
print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','6x','-geometry','330x+4+4','-background','gray','/tmp/s/z.png'])

# the pages that came with rounds 61 to 75, with the biggest text: python3 r76.py 4.6875 (BASE=3.75: chosen in Lumen itself)
exec(open('/tmp/w/r41.py').read().split("if __name__=='__main__':")[0])
import urllib.request
sh("pkill -f '[t]rack_mock.py'"); subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/track_mock.py','9960','8686','.3'],stdout=open('/tmp/w/track.log','w'),stderr=subprocess.STDOUT)
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); pick(); ENV.update(LUMEN_TRACK_MOCK='http://127.0.0.1:9960',LUMEN_CAST_HERE='1',LUMEN_CAST_MDNS='9853',LUMEN_CAST_SSDP='9819')
p='/tmp/mky/app-settings.json'; j=json.load(open(p)); j['casting']=True; json.dump(j,open(p,'w'))
subprocess.Popen(['setsid','python3','tests/cast_mock.py'],cwd='/home/claude/lumen',stdout=open('/tmp/w/castm.log','w'),stderr=subprocess.STDOUT)
up('/tmp/mky',wait=9); sh("xdotool search --name '^Lumen$' windowsize 1440 3120 windowmove 0 0"); time.sleep(1.5); tap(W/2,300,.5); back(); back()
def call(p,b=None):
    r=urllib.request.Request('http://127.0.0.1:8686'+p,data=None if b is None else json.dumps(b).encode(),headers={'content-type':'application/json'})
    try: return json.loads(urllib.request.urlopen(r,timeout=60).read() or b'null')
    except Exception as e: return {'err':str(e)}
call('/api/track/anilist/keys',{'client_id':'al-client'}); call('/api/track/anilist/token',{'token':'al-secret-token'})
nv=call('/api/read/add',{'section':'novel','url':'http://127.0.0.1:9985/fic/lamp','download':False}); print(str(nv)[:120])
n=[]
def s(x): shot('b'+x); n.append('b'+x)
go({"to":"settings","page":"find"},2.5); typ('wifi'); time.sleep(1); s('find'); back(1.6)
for g in ('sources','downloads','youtube'): go({"to":"settings","page":g},2.5); s('s'+g); back(1.6)
tb('music'); tap(W*.62,122,2); s('lists'); down(200,.8); print(tt("mport",1.5)); s('imp'); back(1.6)
go({"to":"source","id":996},3); s("pod"); hold(W/2,H-150) if 0 else None; back(1.6)
go({"to":"show","type":"series","id":"zzs9","name":"Kind Regards"},4); s('show'); down(300,1); s('show2'); back(1.6)
go({"to":"show","type":"movie","id":"zzm1","name":"A film"},5); s('film'); down(500,1); s('film2'); back(1.6)
go({"to":"manga","id":5},4); tap(W-28,60,1.5); s('mmenu'); print(tt('Tracking')); time.sleep(4); s('track'); back(1.6); back(1.6)
i=nv.get('source_id') or nv.get('id') or 0
go({"to":"page","id":i},3); s('novel'); back(1.6)
V={"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
go({"to":"video","video":V},6); go({"to":"panel","page":"cast"},4); s('cast'); print(tt('Living room')); time.sleep(4); s('oncast'); back(1.6); s('castbar'); go({"to":"now"},1); 
go({"to":"video","video":V},4); go({"to":"panel","page":"cast"},4); tt('This phone'); time.sleep(3); back(2); s('small')
tb('watch'); go({"to":"play","id":9412},5); go({"to":"panel","page":"more"},3); s('more'); back(1.6); back(1.6)
print(len(n),alive(),log('panic|broke')); subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','8x','-geometry','320x+3+3','-background','gray','/tmp/s/z.png']); sh('pkill -f "tests/cast_[m]ock"')

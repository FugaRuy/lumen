from ui import *
import urllib.request, urllib.error
sh("pkill -f '[t]rack_mock.py'"); subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/track_mock.py','9960','8686','1.5'],stdout=open('/tmp/w/track.log','w'),stderr=subprocess.STDOUT)
def call(p,b=None,m=None,base='http://127.0.0.1:8686'):
    r=urllib.request.Request(base+p,data=None if b is None else json.dumps(b).encode(),method=m,headers={'content-type':'application/json'})
    try: x=urllib.request.urlopen(r,timeout=60).read(); return json.loads(x) if x[:1] in b'[{' else x
    except urllib.error.HTTPError as e: return {'err':e.code,'b':e.read()[:200]}
sent=lambda: call('/state',base='http://127.0.0.1:9960')['sent']
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); time.sleep(1)
up('/tmp/mky',wait=11,LUMEN_TRACK_MOCK='http://127.0.0.1:9960'); tap(300,300,.5); back(); back()
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
call('/api/track/anilist/keys',{'client_id':'al-client'}); call('/api/track/mal/keys',{'client_id':'mal-client'})
print(call('/api/track/anilist/token',{'token':'al-secret-token'}))
u=call('/api/track/mal/connect',{})['url']; print(str(urllib.request.urlopen(u.replace('localhost','127.0.0.1') if 0 else u).read())[-200:])
# it has a score of 8.5 there, and was read to 12
call('/anilist',{'query':'SaveMediaListEntry','variables':{'id':102,'s':'REPEATING','p':12,'sc':85}},base='http://127.0.0.1:9960')
r=urllib.request.Request('http://127.0.0.1:9960/anilist',data=json.dumps({'query':'SaveMediaListEntry','variables':{'id':102,'s':'REPEATING','p':12,'sc':85}}).encode(),headers={'authorization':'Bearer al-secret-token'}); urllib.request.urlopen(r).read()
go({"to":"manga","id":5},4); s('t1')
print(tap(356,60,1.5)); s('t2'); print(tt('Tracking')); time.sleep(7); s('t3')
print('links',[(l['service'],l['progress'],l['score'],l['status']) for l in call('/api/track/links/5')['links']])
Y=lambda p: p*832/691
base=len(sent())
# quickly: AniList +1 +1, MyAnimeList +1, AniList score up
tap(933-0,0) if 0 else None
X=lambda p:(p-647)*384/316
tap(X(933),Y(354),.15); tap(X(933),Y(354),.15); tap(X(933),Y(566),.15); time.sleep(.6); s('u1'); 
tap(X(933),Y(354),.1); time.sleep(6); s('u2'); print(sent()[base:]); base=len(sent())
tap(X(933),Y(394),.2); time.sleep(3.5); print('score',sent()[base:]); base=len(sent())
tap(X(879),Y(354),1.2); s('u3'); typ('30'); time.sleep(.6); s('u4'); key('Return'); time.sleep(4); s('u5'); print('typed',sent()[base:]); base=len(sent())
tap(X(879),Y(394),1.2); typ('7.5'); key('Return'); time.sleep(4); print('score typed',sent()[base:]); base=len(sent())
tap(X(825),Y(566),.2); back(3); s('u6'); time.sleep(2); print('closed at once',sent()[base:])
go({"to":"settings","page":"accounts"},3); s('u7'); print(tt('Sync now')); time.sleep(1); s('u8'); time.sleep(6); s('u9'); print('sync',sent()[base:])
subprocess.run(['montage',*P,'-tile','6x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(alive(),log('panic|broke'))

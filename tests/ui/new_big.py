# what came in rounds 101 to 112, with the biggest letters / narrow / sideways:  python3 new_big.py big|narrow|side
from ui import *
import ui,sqlite3
how=sys.argv[1]; sys.path.insert(0,'/home/claude/lumen/tests'); import catmock
side=how=='side'; w,h=(832,384) if side else (320,693) if how=='narrow' else (384,832)
sh("pkill -x lumen-preview; pkill -f 'tests/[c]atmock.py'; pkill -f '[o]pds_mock.py'; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); P=[]
subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/opds_mock.py'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
c=sqlite3.connect('/tmp/mky/library.db'); c.execute('delete from addons where id in (1,2)'); c.execute('update addons set manifest=? where id=3',(json.dumps(catmock.FULL),)); c.commit(); c.close()
def s(n):
    subprocess.run(['import','-window','root','/tmp/s/_f.png']); sh(f'convert /tmp/s/_f.png -crop {round(w*S)}x{round(h*S)}+0+0 +repage -resize 25% /tmp/s/n{n}.png'); P.append(f'/tmp/s/n{n}.png')
def call(p,b):
    import urllib.request; return json.loads(urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:8686'+p,data=json.dumps(b).encode(),headers={'content-type':'application/json'}),timeout=60).read() or b'null')
k={'LUMEN_TEXT':'1.5'} if how=='big' else {}
up('/tmp/mky',wait=16,LUMEN_SIGNIN='/tmp/signin',**k); tap(300,30,.5); back(2.2); back(4)
sh(f"xdotool search --name '^Lumen$' windowsize {round(w*S)} {round(h*S)} windowmove 0 0"); time.sleep(2)
def tb(i,x=2): tap(40,h*(.17+.165*i),x) if side else tap(w*(.1+.2*i),h-48,x)
tb(2,4); s('watch'); m=find('Popular movies') or find('Popular'); 
go({"to":"look","key":"3|movie|top","genre":"Comedy"},4); s('look'); go({"to":"show","type":"movie","id":"zzm1","name":"A film"},4); s('film'); back(2); back(2)
go({"to":"search"},3); s('search'); back(2)
call('/api/catalogs',{'url':'http://127.0.0.1:9945/shut','username':'reader','password':'open sesame'}); go({"to":"shelf","file":"http://127.0.0.1:9945/odd"},3); s('shelf'); back(2); go({"to":"shelf","file":"http://127.0.0.1:9945/gone"},3); s('shelf404'); back(2)
go({"to":"storage"},3); s('storage'); back(2)
open('/tmp/signin','w').write('LOGIN_INFO=one; SAPISID=sapone; __Secure-3PAPISID=tone; SIDCC=x'); go({"to":"sign-in","open":True},5); open('/tmp/ytm/out','w').write('one 99'); api('/api/ytm/account'); tb(0,2); time.sleep(3); s('out'); sh('rm -f /tmp/ytm/out'); back(2)
go({"to":"now"},3); s('now'); back(2)
go({"to":"settings","page":"accounts"},3); s('acc'); back(2)
print(len(P),alive(),log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','4x' if side else '6x','-geometry','+4+4','-background','gray','/tmp/s/z.png']); sh("pkill -f 'tests/[c]atmock.py'")

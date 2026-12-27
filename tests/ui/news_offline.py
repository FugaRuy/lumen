from ui import *
import sqlite3,urllib.request
sh('pkill -x lumen-preview; rm -f /tmp/offline /tmp/news-shown; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; echo 0 > /tmp/news-n'); time.sleep(1)
up('/tmp/mky',wait=11,LUMEN_OFFLINE='/tmp/offline'); tap(300,300,.5); back(); back()
def call(p,b=None,m=None): r=urllib.request.Request('http://127.0.0.1:8686'+p,data=None if b is None else json.dumps(b).encode(),method=m,headers={'content-type':'application/json'}); return json.loads(urllib.request.urlopen(r,timeout=90).read() or b'null')
def q(x): d=sqlite3.connect('/tmp/mky/library.db',timeout=20); r=d.execute(x).fetchall(); d.commit(); d.close(); return r
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
print(q("select title,follow,last_checked from sources where follow=1")[:8])
call('/api/add',{"source_url":"http://127.0.0.1:9971/pod","title":"History Hour","kind":"feed","thumb":"","entries":[],"selected":[],"download":False,"preset":"","follow":True,"auto_max":3})
print(call('/api/news/check',{}))
sh('echo 2 > /tmp/news-n; touch /tmp/offline'); time.sleep(8)
go({"to":"settings","page":"notify"},2.5); s('n1'); down(600,.8); s('n2'); print(tt('Check')); time.sleep(1); s('n3')
sh('rm /tmp/offline'); time.sleep(4); print(tt('Check')); time.sleep(4); s('n4')
go({"to":"news"},2.5); s('n5'); print(open('/tmp/news-shown').read()[:600] if os.path.exists('/tmp/news-shown') else 'none shown')
subprocess.run(['montage',*P,'-tile','6x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(alive(),log('panic|broke'))

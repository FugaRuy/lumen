# the phone's clock is 300 days ahead for a while, and there's no internet at the first check
import json,os,shutil,sqlite3,subprocess,time,urllib.request
W='/tmp/clk'; shutil.rmtree(W,ignore_errors=True); os.makedirs(W); EXE='/home/claude/lumen/target/debug/lumen'; B='http://127.0.0.1:8734'
if not subprocess.run(['pgrep','-f','newsmock.py'],capture_output=True).stdout: subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/ui/newsmock.py'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); time.sleep(1)
open('/tmp/news-n','w').write('0')
env={**os.environ,'LUMEN_HEADLESS':'1','LUMEN_DATA':W,'LUMEN_PORT':'8734','LUMEN_YT_FEED':'http://127.0.0.1:9971/yt','LUMEN_NO_BROWSER':'1'}
def start(*pre):
    p=subprocess.Popen([*pre,EXE],env=env,stdout=open(W+'/log','a'),stderr=subprocess.STDOUT,start_new_session=True)
    for _ in range(80):
        try: urllib.request.urlopen(B+'/api/info',timeout=2).read(); return p
        except Exception: time.sleep(.2)
    raise SystemExit(open(W+'/log').read()[-1500:])
def stop(p): os.killpg(p.pid,9); p.wait(); time.sleep(.3)
def call(p,b=None,m=None):
    r=urllib.request.Request(B+p,data=None if b is None else json.dumps(b).encode(),method=m,headers={'content-type':'application/json'}); return json.loads(urllib.request.urlopen(r,timeout=90).read() or b'null')
def q(x): d=sqlite3.connect(W+'/library.db',timeout=20); r=d.execute(x).fetchall(); d.close(); return r
p=start(); 
call('/api/add',{"source_url":"http://127.0.0.1:9971/pod","title":"History Hour","kind":"feed","thumb":"","entries":[],"selected":[],"download":False,"preset":"","follow":True,"auto_max":3})
call('/api/news/check',{}); print('sources',q('select title,follow,last_checked>0 from sources'),'items',q('select count(*) from items'))
print('news before',q('select title,text from news')); stop(p)
print('--- 300 days ahead'); p=start('faketime','-f','+300d'); call('/api/news/check',{}); t=q('select last_checked from sources')[0][0]; print('looked at',round((t-time.time())/86400),'days from now'); stop(p)
print('--- the right time again'); open('/tmp/news-n','w').write('2'); p=start(); print('last look',q('select last_checked from sources')); 
t=time.time()
while time.time()-t<60 and not q('select 1 from news'): time.sleep(1)
print('found by itself after',round(time.time()-t),'s:',q('select title,text from news')); stop(p)

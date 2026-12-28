# your own book server (tests/opds_mock.py): folders, pages, search, a password, odd books, and whose password goes where
from ui import *
import urllib.request
def post(p,b=None):
    try: return json.loads(urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:8686'+p,data=json.dumps(b or {}).encode(),headers={'Content-Type':'application/json'}),timeout=60).read() or b'null')
    except urllib.error.HTTPError as e: return {'http':e.code,'said':e.read().decode()[:200]}
sh("pkill -f '[o]pds_mock.py'; rm -f /tmp/opds.log"); subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/opds_mock.py'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); time.sleep(1.5)
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); P=[]; bad=[]
def s(n): shot('c'+n); P.append(f'/tmp/s/c{n}.png')
def see(n): s(n); return texts('c'+n)
def want(what,ok,got=''): print('ok  ' if ok else 'BAD ',what,'' if ok else str(got)[:260],flush=True); (not ok) and bad.append(what)
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
# with a password: asked for, a wrong one, the right one
go({"to":"add-source"},2.5); tap(140,131,.6); typ('http://127.0.0.1:9945/shut'); key('Return',3); s('asks'); t=texts('casks'); want('asks for a name and a password','assword' in t,t)
r=post('/api/catalogs',{'url':'http://127.0.0.1:9945/shut','name':'Mine','username':'reader','password':'open sesame'}); print(r)
back(1.5); back(1.5)
tab('read',1.5); tap(106,122,1.5); tap(130,177,2); s('browse'); t=texts('cbrowse'); want('it is under Browse','The shelf at home' in t,t)
tt('The shelf at home',3); s('shelf'); t=texts('cshelf'); want('its folders','All books' in t and 'By writer' in t,t)
tt('All books',3); s('all'); want('books with covers','Book 0' in texts('call'),texts('call')); 
for i in range(6): down(3000,.8)
s('far'); t=texts('cfar'); n=[int(x) for x in re.findall(r'Book (\d+)',t)]; want('goes on past the first 50',n and max(n)>=50,t)
back(2); tt('Odd ones',3); s('odd'); 
down(400,1); s('odd2'); back(2); down(200,1)
for f in ('Slow','Broken','Empty'):
    tt(f,7.5 if f=='Slow' else 2.5); s(f.lower()); print('  ',f,':',texts('c'+f.lower())[:160]); back(2)
upw(900,1)
# down in a list, into a folder and back: at the same place
tt('By writer',2.5); [down(900,.5) for _ in range(3)]; a=see('w1'); w=re.findall(r'Writer \d+',a); tt(w[2],2.5); want('a writer\'s books','Book 0 of' in see('w2'),texts('cw2')); back(2); b=see('w3'); want('back at the same place',w[2] in b,(w,b[:200])); back(2)
# goes on by itself after a page that didn't come in
down(600,1); tt('Flaky',2.5); [down(3000,.4) for _ in range(5)]; s('fl'); time.sleep(11); [down(3000,.4) for _ in range(4)]; t=see('fl2'); n=[int(x) for x in re.findall(r'Book (\d+)',t)]; want('goes on after a hiccup',n and max(n)>=50,t); back(2)
down(600,1); tt('Gone',3); t=see('gone'); want('says why','(404)' in t,t); back(2); upw(900,1)
tt('Another server',3); s('other'); back(2); back(2)
# Calibre at home: never the password itself (typed on the phone, the second time right)
go({"to":"add-source"},2.5); tap(140,131,.6); typ('http://127.0.0.1:9945/sum/'); key('Return',4); tap(190,313,.7); typ('reader'); tap(190,376,.7); typ('wrong one'); tap(190,461,3); s('wrong'); t=texts('cwrong'); want('a wrong password is said',"doesn't accept" in t or 'accept your' in t,t)
tap(190,458,.8); typ('open sesame'); tap(190,543,3.5); s('sum'); t=texts('csum'); print('   ',t[:200])
r=post('/api/catalogs',{'url':'http://127.0.0.1:9945/sum/','username':'reader','password':'open sesame'}); want('Calibre at home lets you in',r.get('entries'),r)
back(1.5); back(1.5); tab('read',1.5); tap(106,122,1.5); tap(130,177,2); s('two')
import urllib.parse
o=lambda u: json.loads(urllib.request.urlopen('http://127.0.0.1:8686/api/catalogs/open?url='+urllib.parse.quote(u,safe=''),timeout=30).read())
want('also when its time was up',len(o('http://127.0.0.1:9945/sum/later')['entries'])>5)
f=o('http://127.0.0.1:9945/sum/all?page=0')['entries'][3]; r=post('/api/read/add',{'section':'book','url':f['url'],'hint':f,'download':True}); time.sleep(2.5)
it=json.loads(urllib.request.urlopen(f"http://127.0.0.1:8686/api/items/{r['items'][0]}").read()) if r.get('items') else {}; it=it.get('item',it); want('a book from it',it.get('status')=='done',(r,it.get('status'),it.get('error')))
log_=open('/tmp/opds.log').read().splitlines(); want('the other server got no password',not any(l.startswith('9946|') and l.endswith('password') for l in log_) and any(l.startswith('9946|') for l in log_),[l for l in log_ if l.startswith('9946')][:4])
want('the covers got it',any('/shut/cover/' in l and l.endswith('password') for l in log_) and not any('/shut/cover/' in l and l.endswith('-') for l in log_),[l for l in log_ if 'cover' in l][:3])
want('the password itself was never sent there',not any('PASSWORD ITSELF' in l for l in log_),[l for l in log_ if 'ITSELF' in l][:3])
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

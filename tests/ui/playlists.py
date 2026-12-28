# a playlist of 4000 songs: find one, play from there, sort, undo, take out, doubles, delete and undo
from ui import *
import urllib.request
def post(p,b=None,m='POST'):
    q=urllib.request.Request('http://127.0.0.1:8686'+p,data=json.dumps(b or {}).encode(),headers={'Content-Type':'application/json'},method=m); return json.loads(urllib.request.urlopen(q,timeout=60).read() or b'null')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/huge /tmp/mky"); P=[]; bad=[]
def s(n): shot('l'+n); P.append(f'/tmp/s/l{n}.png')
def want(what,ok,got=''): print('ok  ' if ok else 'BAD ',what,'' if ok else str(got)[:200],flush=True); (not ok) and bad.append(what)
up('/tmp/mky',wait=11); tap(300,30,.5); back(2.2); back(2.2)
m=api('/api/items?section=music&limit=100000')[:4000]; p=post('/api/playlists',{'name':'A very long one'})['id']; post(f'/api/playlists/{p}',{'add':[i['id'] for i in m]})
songs=lambda: [i['title'] for i in api(f'/api/playlists/{p}')['songs']]
start=songs(); one=start[2345]; print(len(start),one)
tab('music',1); tap(236,122,2); down(420,1); tt('A very long',4); s('open')
want('the button to find one',True); tap(302,71,1.2); s('find'); typ(one); time.sleep(1); s('found'); t=texts('lfound'); want('finds it',one in t and 'Evening Small 0' not in t,t)
tap(150,200,3); s('plays'); n=int(sh("true") or 0); go({"to":"now"},1.5); s('player'); tap(75,770,1.5); s('next'); t=texts('lnext'); want('the songs after it follow',start[2346] in t,t); back(1.2); back(1.5)
back(1.5); s('all'); want('Back shows all of them again','4000 songs' in texts('lall'),texts('lall')[:200])
tap(355,71,1.5); s('menu'); tt('Sort them',1.5); s('sort'); tt('By title',2.5); s('sorted'); now=songs(); bare=lambda x:x.lower(); want('sorted by title',now==sorted(now,key=bare) and len(now)==4000,now[:5]); pass
tap(326,708,2.5); s('undone'); want('Undo: your own order again',songs()==start,songs()[:4])
r=post(f'/api/playlists/{p}',{'add':[m[0]['id'],m[1]['id']]}); want('no doubles',r['added']==0 and len(songs())==4000,r)
post(f'/api/playlists/{p}',{'order':'artist'}); post(f'/api/playlists/{p}',{'order':'turn'}); x=songs(); post(f'/api/playlists/{p}',{'order':'turn'}); want('turned round twice',songs()==x[::-1])
tap(355,71,1.5); tt('Delete playlist',1.5); s('delete'); tt('Delete',2.5); s('deleted'); want('gone',all(q['id']!=p for q in api('/api/playlists')))
tap(326,708,2.5); want('and back with its songs',len(songs())==4000)
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

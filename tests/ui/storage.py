# Settings → Storage: does it count everything, and does cleaning up leave alone what's yours or busy?
from ui import *
import sqlite3
D='/tmp/mky'; M='/tmp/mky-media'
sh(f"pkill -x lumen-preview; rm -rf {D} {M}; cp -r /tmp/shb {D}; mkdir -p {M}/Own"); P=[]; bad=[]
def s(n): shot('t'+n); P.append(f'/tmp/s/t{n}.png'); return texts('t'+n)
def want(what,ok,got=''): print('ok  ' if ok else 'BAD ',what,'' if ok else str(got)[:300],flush=True); (not ok) and bad.append(what)
c=sqlite3.connect(D+'/library.db')
cfg=c.execute("select k,v from kv where k like '%setting%' limit 3").fetchall() if c.execute("select 1 from sqlite_master where name='kv'").fetchone() else []
def big(p,mb): os.makedirs(os.path.dirname(p),exist_ok=True); open(p,'wb').write(os.urandom(1024)*1024*mb)
c.close(); up(D,wait=14); tap(300,30,.5); back(2.2); back(3)
st=api('/api/settings'); st['media_dir']=M; r=api('/api/settings',st); print('settings',str(r)[:80])
def q(sql,*a): 
    k=sqlite3.connect(D+'/library.db',timeout=20); x=k.execute(sql,a).fetchall(); k.commit(); k.close(); return x
ids=[r[0] for r in q("select id from items where section in ('','yt') and url not like 'file:%' and preset!='file' order by id limit 5")]
for n,i in enumerate(ids): big(f'{M}/Show/ep{n}.mp4',30); q("update items set status='done',file=?,watched=? where id=?",f'{M}/Show/ep{n}.mp4',1 if n<3 else 0,i)
own=q("select id from items where url like 'file:%' limit 2"); own=[o[0] for o in own]; print('own',own)
for n,i in enumerate(own): big(f'{M}/Own/mine{n}.mp4',7); q("update items set status='done',file=?,watched=1,section='' where id=?",f'{M}/Own/mine{n}.mp4',i)
# a download that stopped halfway, a temporary file somebody is busy with, and an old one
big(f'{M}/.lumen-77.part',40); os.makedirs(D+'/getting/77'); json.dump({'file':f'{M}/.lumen-77.part'},open(D+'/getting/77/part.json','w'))
big(D+'/tmp/busy.zip',3); big(D+'/tmp/old.zip',4); os.utime(D+'/tmp/old.zip',(1e9,1e9))
go({"to":"settings","page":"storage"},2) ; go({"to":"downloads"},2); tap(190,170,3); t=s('page'); down(420,1); t+=s('page2'); down(600,1); t+=s('page3')
v=api('/api/storage'); n=lambda x:x or 0
total=v['library']+v['unfinished']+v['torrents']['size']+sum(x['size'] for x in v['caches'])+v['exports']['size']+sum(v['helpers'].values())
du=int(sh(f'du -sb {M} | cut -f1'))+int(sh(f'du -sb {D} | cut -f1')); print(f'Lumen says {total/1e6:.0f} MB, on the disk {du/1e6:.0f} MB'); want('everything is counted',abs(du-total)<8e6,(total,du))
want('unfinished downloads are shown','Unfinished' in t,t)
x=api('/api/storage/clean',{'what':'caches'}); want('what somebody is busy with stays, the rest goes',os.path.exists(D+'/tmp/busy.zip') and not os.path.exists(D+'/tmp/old.zip'),x)
x=api('/api/storage/clean',{'what':'watched'}); left=sorted(os.listdir(M+'/Show')); want('watched downloads go',left==['ep3.mp4','ep4.mp4'],(x,left)); want('your own files stay',sorted(os.listdir(M+'/Own'))==[f'mine{n}.mp4' for n in range(len(own))],os.listdir(M+'/Own'))
want('they stay in the library',all(r[0]=='new' or r[0]!='done' for r in q(f"select status from items where id in ({','.join(map(str,ids[:3]))})")) and len(q(f"select 1 from items where id in ({','.join(map(str,ids[:3]))})"))==3)
back(1.5); go({"to":"downloads"},2); tap(190,170,3); s('after'); tt('Videos',3); t=s('kind'); down(300,1); s('kind2'); back(2); tt('Unfinished',3); s('unf')
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png'])

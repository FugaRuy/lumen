# a backup from one phone to a new one: what's back, and films from torrents come again
from ui import *
import sqlite3, glob, json as J, zipfile
M=J.load(open('/tmp/tor/magnets.json'))
import urllib.request
def post(path,b): return json.loads(urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:8686'+path,data=json.dumps(b).encode(),headers={'content-type':'application/json'})).read() or b'null')
sh('pkill -x lumen-preview; rm -rf /tmp/mky /tmp/new1; cp -r /tmp/shb /tmp/mky; mkdir /tmp/new1; rm -f "/tmp/dl/"*backup*.zip')
c=sqlite3.connect('/tmp/mky/library.db'); src=c.execute("SELECT id FROM sources WHERE kind='show' LIMIT 1").fetchone()[0]
for n,(h,m) in enumerate([(M['nobody']['hash'],M['nobody']['magnet']),('a'*40,'magnet:?xt=urn:btmh:12')]):
    c.execute("INSERT INTO items(source_id,url,title,status,file,preset,season,episode) VALUES(?,?,?,'done','/nowhere/x.mkv','torrent',1,?)",(src,f'torrent:{h}/0',f'Lost episode {n+1}',90+n)); c.execute("INSERT INTO settings VALUES(?,?)",(f'kv:magnet:{h}',m))
c.commit(); c.close()
P=[]
def s(n): shot('b'+n); P.append(f'/tmp/s/b{n}.png')
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2)
post('/api/settings',{'night_downloads':False}) if False else None
for k in ('season','film'):
    v=post('/api/torrents/inspect',{'url':M[k]['magnet']}); post('/api/torrents/add',{'hash':v['hash'],'files':[f['idx'] for f in v['files'] if f['selected']]})
time.sleep(3)
for h in ('season','film'):
    try: post(f"/api/torrents/{M[h]['hash']}/resume",{})
    except Exception as e: print('resume',e.read())
time.sleep(9); print([(t['name'],t['finished'],t['state']) for t in api('/api/torrents')])
go({"to":"settings","page":"backup"},2); s('page'); t0=time.time(); tap(345,142,1)
while not glob.glob('/tmp/dl/Lumen backup*.zip') and time.time()-t0<60: time.sleep(.3)
print('backup after',round(time.time()-t0,1)); time.sleep(2); s('made')
f=glob.glob('/tmp/dl/Lumen backup*.zip')[0]; z=zipfile.ZipFile(f); print(os.path.getsize(f)//1024,'KB',len(z.namelist()))
sh('pkill -9 -x lumen-preview'); time.sleep(1)
def counts(d):
    c=sqlite3.connect(d+'/library.db'); t=[r[0] for r in c.execute("SELECT name FROM sqlite_master WHERE type='table'")]
    return {x:c.execute(f'SELECT COUNT(*) FROM "{x}"').fetchone()[0] for x in t}
a=counts('/tmp/mky')
sh("rm -rf /tmp/gone; mkdir /tmp/gone; mv /tmp/smedia/Torrents/Harbour* /tmp/smedia/Torrents/The.Quiet* /tmp/gone/")
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

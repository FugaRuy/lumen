from ui import *
import urllib.request
ENV['LUMEN_YT_API']='http://127.0.0.1:9978'; ENV['LUMEN_SPOTIFY']='http://127.0.0.1:9978'
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=12); tap(300,300,.5); back(3)
P=[]
def s(n): shot('l'+n); P.append(f'/tmp/s/l{n}.png')
go({"to":"link","file":"https://open.spotify.com/playlist/long01"},2.5); s('part1'); time.sleep(1.5); s('part'); print(texts(9) if 0 else ''); back(2)
tap(100,450,4); s('playing'); time.sleep(5); s('covers'); back(2)
t=time.time(); sh('cp "/tmp/w/My Exportify list.csv" /tmp/w/x.csv'); go({"to":"copied","file":"/tmp/w/My Exportify list.csv"},6); s('file'); 
go({"to":"copied","file":"/tmp/w/notes.csv"},2.5); s('nofile')
back(2); tt2=None
l=[p for p in api('/api/playlists')]; print([(p['name'],p['tracks']) for p in l][:6])
def raw(path): return urllib.request.urlopen('http://127.0.0.1:8686'+path).read()
i=[p['id'] for p in l if p['name']=='Everything I like'][0]
print(raw(f'/api/playlists/{i}/file?kind=csv').decode()[:300]); print(raw(f'/api/playlists/{i}/file?kind=m3u').decode()[:300])
subprocess.run(['montage',*P,'-tile','8x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke'))

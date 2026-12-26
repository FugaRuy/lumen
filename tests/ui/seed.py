# a torrent of a season with subtitles in folders, a tracker, a slow seeder and an add-on that points at it. python3 seed.py [KB/s]
import hashlib,http.server,os,socket,subprocess,sys,threading,json,shutil
from urllib.parse import unquote
R='/tmp/tor3'; N='Test.Show.S01.1080p.WEB-GRP'; D=f'{R}/{N}'
def enc(x):
    if isinstance(x,int): return b"i%de"%x
    if isinstance(x,str): x=x.encode()
    if isinstance(x,bytes): return b"%d:"%len(x)+x
    if isinstance(x,list): return b"l"+b"".join(map(enc,x))+b"e"
    return b"d"+b"".join(enc(k)+enc(x[k]) for k in sorted(x))+b"e"
def srt(t): return ''.join(f"{i}\n00:{i*2//60:02}:{i*2%60:02},000 --> 00:{(i*2+1)//60:02}:{(i*2+1)%60:02},900\n{t} {i}\n\n" for i in range(600))
if not os.path.exists(D):
    os.makedirs(D+'/Sample')
    for e,f in ((1,'/tmp/rt/long.mp4'),(2,'/tmp/rt/cut.mp4'),(3,'/tmp/rt/forty.mkv')):
        shutil.copy(f,f'{D}/Test.Show.S01E0{e}.1080p.WEB-GRP.{f[-3:]}'); d=f'{D}/Subs/Test.Show.S01E0{e}.1080p.WEB-GRP'; os.makedirs(d)
        open(d+'/2_English.srt','w').write(srt(f'Inside the torrent, episode {e}, line')); open(d+'/3_Dutch.srt','w').write(srt('Nederlands')); open(d+'/4_Russian.srt','wb').write(srt('Русский').encode('cp1251'))
    shutil.copy('/tmp/rt/tiny.mp4',D+'/Sample/sample.mp4'); open(D+'/info.nfo','w').write('x'); open(D+'/Codec setup.exe','wb').write(b'MZ'+b'0'*5000)
files=sorted(os.path.relpath(os.path.join(a,f),D) for a,_,fs in os.walk(D) for f in fs)
S=1<<18; data=b''.join(open(os.path.join(D,f),'rb').read() for f in files)
info={"files":[{"length":os.path.getsize(os.path.join(D,f)),"path":f.split('/')} for f in files],"name":N,"piece length":S,"pieces":b"".join(hashlib.sha1(data[i:i+S]).digest() for i in range(0,len(data),S))}
H=hashlib.sha1(enc(info)).hexdigest(); open(R+'/t.torrent','wb').write(enc({"announce":"http://127.0.0.1:6970/announce","info":info})); del data
print(H,[(i,f) for i,f in enumerate(files)],flush=True)
class T(http.server.BaseHTTPRequestHandler):
    def do_GET(s): b=enc({"interval":15,"peers":socket.inet_aton('127.0.0.1')+(6882).to_bytes(2,'big')}); s.send_response(200); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def log_message(s,*a): pass
class A(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        p=unquote(s.path); print(p,flush=True)
        if p=='/manifest.json': b={"id":"t.tor","name":"Torrentio","version":"1.0.0","description":"","resources":["meta","stream"],"types":["movie","series"],"idPrefixes":["tq"],"catalogs":[]}
        elif p.startswith('/meta'): b={"meta":{"id":"tq1","type":"series","name":"Test Show","poster":"","description":"A made-up show.","videos":[{"id":f"tq1:1:{n}","season":1,"episode":n,"title":f"Part {n}","released":"2025-02-01T00:00:00.000Z"} for n in (1,2,3)]}}
        elif p.startswith('/stream'):
            e=int(p.split(':')[2].split('.')[0]); i=[k for k,f in enumerate(files) if f.startswith(f'Test.Show.S01E0{e}')][0]
            b={"streams":[{"name":"Torrentio\n1080p","title":f"{N}\n{files[i]}\n👤 25 💾 0.1 GB ⚙️ Site","infoHash":H,"fileIdx":i,"sources":["tracker:http://127.0.0.1:6970/announce"],"behaviorHints":{"filename":files[i]}},
                {"name":"Torrentio\n2160p","title":f"Dead.Show.2160p\n👤 1 💾 9 GB ⚙️ Site","infoHash":"f"*40,"fileIdx":0,"sources":["tracker:http://127.0.0.1:6970/announce"]}]}
        else: s.send_response(404); s.end_headers(); return
        b=json.dumps(b).encode(); s.send_response(200); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
rate=sys.argv[1] if len(sys.argv)>1 else '0'
sd=subprocess.Popen(['aria2c','-d',R,'--listen-port=6882','--enable-dht=false','--seed-ratio=0','--check-integrity=true','--disable-ipv6=true',f'--max-upload-limit={rate}K',R+'/t.torrent'],stdin=subprocess.DEVNULL,stdout=open('/tmp/w/aria.log','w'),stderr=subprocess.STDOUT)
threading.Thread(target=http.server.ThreadingHTTPServer(('127.0.0.1',6970),T).serve_forever,daemon=True).start()
try: http.server.ThreadingHTTPServer(('127.0.0.1',9977),A).serve_forever()
finally: sd.kill()

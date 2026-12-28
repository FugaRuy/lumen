# what Lumen says when things go wrong
import http.server, json, os, shutil, ssl, subprocess, threading, time, urllib.request, urllib.error
W='/tmp/lumen-errs'; shutil.rmtree(W,ignore_errors=True); os.makedirs(W); PORT=8735; B=f'http://127.0.0.1:{PORT}'
subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-keyout',W+'/k.pem','-out',W+'/c.pem','-days','30','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1'],capture_output=True)
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        p=s.path
        if 'slow' in p: time.sleep(40)
        code=404 if '404' in p else 500 if '500' in p else 403 if '403' in p else 429 if '429' in p else 401 if '401' in p else 200
        if 'cut' in p: s.send_response(200); s.send_header('content-length','5000'); s.end_headers(); s.wfile.write(b'x'*10); s.wfile.flush(); s.connection.close(); return
        b=b'{"a":1}' if 'json' in p else b'\x00\x01\x02' if 'bin' in p else b'' if 'empty' in p else b'<html><title>Hi</title>hello</html>'
        s.send_response(code); s.send_header('content-type','application/json' if 'json' in p else 'text/html'); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
a=http.server.ThreadingHTTPServer(('127.0.0.1',9951),H); threading.Thread(target=a.serve_forever,daemon=True).start()
t=http.server.ThreadingHTTPServer(('127.0.0.1',9952),H); c=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(W+'/c.pem',W+'/k.pem'); t.socket=c.wrap_socket(t.socket,server_side=True); threading.Thread(target=t.serve_forever,daemon=True).start()
e={**os.environ,'LUMEN_HEADLESS':'1','LUMEN_DATA':W+'/data','LUMEN_PORT':str(PORT),'LUMEN_MEDIA_DIR':W+'/media','LUMEN_NO_BROWSER':'1','NO_PROXY':'127.0.0.1','no_proxy':'127.0.0.1'}
p=subprocess.Popen(['target/debug/lumen'],env=e,stdout=open(W+'/log','w'),stderr=subprocess.STDOUT)
for _ in range(100):
    try: urllib.request.urlopen(B+'/api/info',timeout=2).read(); break
    except Exception: time.sleep(.2)
def call(path,body=None,method=None):
    r=urllib.request.Request(B+path,data=None if body is None else json.dumps(body).encode(),headers={'content-type':'application/json'},method=method or ('POST' if body is not None else 'GET')); t0=time.time()
    try: d=urllib.request.urlopen(r,timeout=90).read().decode()[:90]; ok='OK '
    except urllib.error.HTTPError as x: d=x.read().decode(); ok='   '; d=json.loads(d).get('error',d) if d.startswith('{') else d
    except Exception as x: ok='!! '; d=str(x)
    return f'{ok}{time.time()-t0:4.1f}s {d}'
try:
    U='http://127.0.0.1:9951'
    for what,path,key in (('add a source','/api/connect/look','url'),('add a link','/api/probe','url'),('a manga','/api/manga/link','url'),('a book','/api/read/add','url'),('a torrent','/api/torrents/inspect','url'),('a list of songs','/api/playlists/url','url')):
        print('==',what)
        for u in (U+'/404',U+'/500',U+'/403',U+'/429',U+'/json',U+'/empty',U+'/cut','https://127.0.0.1:9952/x','http://127.0.0.1:1/x','http://nowhere.invalid/x'):
            b={key:u}
            if 'read' in path: b.update(section='book',download=True)
            if 'torrent' in path: b['url']=u+'.torrent'
            print(f"  {u.replace('http://127.0.0.1:9951','').replace('https://127.0.0.1:9952/x','(bad certificate)').replace('http://127.0.0.1:1/x','(nobody there)').replace('http://nowhere.invalid/x','(no such name)'):20s}",call(path,b),flush=True)
    for path,b in (('/api/items/999999/source',{}),('/api/items/999999',None),('/api/manga/m/99999',None),('/api/playlists/99999',None),('/api/sources/99999/check',{}),('/api/track/trakt/keys',{}),('/api/manga/m/99999/refresh',{}),('/api/clip',{'id':999,'from':0,'to':5,'kind':'mp4'}),('/api/export',{'ids':[999]}),('/api/xyz',None),('/api/torrents/'+'a'*40+'/resume',{}),('/api/lyrics/99999',None),('/api/items/999999/subs',None)): print(f'  {path:40s}',call(path,b))
finally: p.kill()

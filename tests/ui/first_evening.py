from ui import *
sh('pkill -x lumen-preview; rm -rf /tmp/fresh; mkdir -p /tmp/fresh; rm -f /tmp/offline')
P=[]
def s(n): shot('f'+n); P.append(f'/tmp/s/f{n}.png')
up('/tmp/fresh',wait=9); tap(300,300,.5); back(2); back(2)
def add(link,n,wait=4):
    go({"to":"add-source"},2.5); tap(140,131,.6); typ(link); key('Return',wait); s(n+'1')
add('http://127.0.0.1:9974/manifest.json','a'); print(texts('fa1')[:300]); tap(190,331,4); s('a2'); back(1.6); back(1.6)
tab('watch',4); s('watch'); tap(100,300,4); s('film'); down(500,1); s('film2'); back(1.6)
add('http://127.0.0.1:9970/feed1','p'); print(texts('fp1')[:300]); tap(190,331,3); s('p2'); print(tt('Follow')); time.sleep(3); s('p3'); back(1.6); back(1.6)
add('http://127.0.0.1:9985/fic/lamp','n'); print(texts('fn1')[:300]); tap(190,376,4); s('n2'); back(1.6); back(1.6)
add('hello there','x'); add('https://127.0.0.1:1/nothing','y',6); add('magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&dn=A+Test','m'); tap(190,329,5); s('m2'); back(1.6); back(1.6); back(1.6)
tab('watch',3); s('watch2'); tab('read',2); tap(188,122,2); s('nov'); go({"to":"settings","page":"addons"},2.5); s('addons'); 
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','9x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png'])

from ui import *
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=12); tap(300,300,.5); back(3)
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
go({"to":"play","id":9428},6); tap(150,712,2); s('a1'); tap(190,287,3); s('a2'); 
down(300,.8); s('a3')
# find
tt('Find',1.5); typ('bridges'); time.sleep(1); s('a4'); tt('Not heard',1); s('a5'); 
hold(150,560,.8,1.5); s('a6'); tt('Play next',2); s('a7')
back(2.2); go({"to":"play","id":9428},3); tap(150,712,2); s('a8')
go({"to":"copied","file":"/tmp/w/pods.opml"},3); s('a9'); tt('Follow them',5); s('a10')
subprocess.run(['montage',*P,'-tile','8x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke'))

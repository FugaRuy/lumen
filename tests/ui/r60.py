from ui import *
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=12); tap(300,300,.5); back(3)
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
for t in TABS: tab(t,2.5); s('r60'+t)
for x,n in ((148,'songs'),(256,'lists'),(352,'albums')): tab('music',1); tap(x,122,2); s('r60'+n)
tab('read',1)
for x,n in ((106,'books'),(188,'novels'),(340,'audio')): tap(x,122,2); s('r60'+n)
go({"to":"play","id":9201},4); s('r60big'); back(2.5); s('r60mini')
go({"to":"play","id":9422},4); s('r60ab'); back(2.5); go({"to":"show","type":"series","id":"zzs9","name":"Kind Regards","poster":""},4); s('r60show'); back(2.5)
go({"to":"manga","id":1220},3); s('r60manga'); back(2.5)
subprocess.run(['montage',*P,'-tile','8x','-geometry','250x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),log('panic|broke'))

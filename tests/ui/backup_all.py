from ui import *
import sqlite3, zipfile, glob
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; rm -f "/tmp/dl/"*backup*.zip'); up('/tmp/mky',wait=12); tap(300,300,.5); back(3)
def post(path,b): 
    import urllib.request
    return json.loads(urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:8686'+path,data=json.dumps(b).encode(),headers={'content-type':'application/json'})).read())
p=post('/api/playlists',{'name':'For the train','add':[9201,9202,9203]})['id']; post(f'/api/playlists/{p}',{'move':9203,'to':0})
post('/api/playlists/file',{'file':'/tmp/w/My Exportify list.csv'}); post('/api/podcasts/file',{'file':'/tmp/w/pods.opml'})
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
go({"to":"settings","page":"youtube"},2); s('i0')
go({"to":"play","id":9428},4); tap(150,712,2); tap(190,287,3); drag(330,427,60,427,.8); tap(330,427,1.5); back(2); back(2)
go({"to":"settings","page":"backup"},2); t0=time.time(); tap(345,142,1); 
while not glob.glob('/tmp/dl/Lumen backup*.zip') and time.time()-t0<60: time.sleep(.3)
print('backup after',round(time.time()-t0,1)); time.sleep(2); s('i1')
f=glob.glob('/tmp/dl/Lumen backup*.zip')[0]; print(f,os.path.getsize(f)//1024,'KB'); z=zipfile.ZipFile(f); print([ (i.filename,i.file_size//1024) for i in z.infolist()][:12],len(z.namelist()))
sh('pkill -9 -x lumen-preview'); time.sleep(1); sh('rm -rf /tmp/mky2; cp -r /tmp/mky /tmp/mky2; rm -rf /tmp/new1; mkdir /tmp/new1')
up('/tmp/new1',wait=9,LUMEN_PICK=f); s('i2')
subprocess.run(['montage',*P,'-tile','8x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke'))

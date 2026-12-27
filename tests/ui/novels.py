from ui import *
import urllib.request, urllib.error, sqlite3
sh("pkill -f '[n]ovel_mock.py'"); subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/novel_mock.py','9985'],stdout=open('/tmp/w/novel.log','w'),stderr=subprocess.STDOUT); N='http://127.0.0.1:9985'
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); time.sleep(1)
up('/tmp/mky',wait=11); tap(300,300,.5); back(); back()
def call(p,b=None,m=None):
    r=urllib.request.Request('http://127.0.0.1:8686'+p,data=None if b is None else json.dumps(b).encode(),method=m,headers={'content-type':'application/json'})
    try: return json.loads(urllib.request.urlopen(r,timeout=60).read() or b'null')
    except urllib.error.HTTPError as e: return {'err':e.code,'b':e.read().decode()[:300]}
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
def q(x,*a): d=sqlite3.connect('/tmp/mky/library.db',timeout=20); r=d.execute(x,a).fetchall(); d.commit(); return r
src={}
for u in ('/fic/lamp','/nf/quay','/blog/rain','/old/mara','/cf/x'):
    r=call('/api/read/add',{'section':'novel','url':N+u,'download':False}); print(u,str(r)[:150])
    if 'source_id' in str(r) or 'source' in str(r):
        t=q("select id,title,author,thumb,kind,summary from sources where url=?",N+u)[0]; src[u]=t[0]; l=q("select title,idx from items where source_id=? order by idx",t[0]); print('  ',t[1:5],t[5][:60],len(l),l[0],l[-1])
if __name__=='__main__':
    go({"to":"page","id":src['/fic/lamp']},3); s('n1')
    it=lambda u,k: q("select id from items where source_id=? order by idx limit 1 offset ?",src[u],k)[0][0]
    go({"to":"read","id":it('/fic/lamp',0)},4); s('n2'); down(600,1); s('n3'); down(600,1); s('n4'); down(700,.3); down(700,.3); down(700,1); s('n5'); down(700,.3); down(700,.3); down(700,.3); down(700,1); s('n5b'); print(q("select title,status from items where source_id=? order by idx limit 4",src['/fic/lamp'])); print(tt('Next chapter')); time.sleep(2); s('n6'); back(3)
    for u in ('/nf/quay','/blog/rain','/old/mara'): go({"to":"read","id":it(u,0)},4); s('m'+u.split('/')[1]); back(2)
    print(q("select title,status from items where source_id=? order by idx",src['/blog/rain']))
    # the site goes on: new chapters are found, also of the one without a list
    urllib.request.urlopen(N+'/grow').read()
    for u in ('/fic/lamp','/blog/rain'): q("update sources set follow=1,last_checked=0 where id=?",src[u])
    # the blog is read to its end first
    for _ in range(9):
        l=q("select id from items where source_id=? and status='remote'",src['/blog/rain'])
        if not l: break
        call(f'/api/read/download',{'ids':[l[0][0]]}); time.sleep(2)
    print(q("select title,status from items where source_id=? order by idx",src['/blog/rain']))
    print('check',str(call('/api/news/check',{}))[:200]); time.sleep(6)
    for u in ('/fic/lamp','/blog/rain'): print(u,len(q("select id from items where source_id=?",src[u])),q("select title,status from items where source_id=? order by idx desc limit 2",src[u]))
    ex=call('/api/read/export',{'ids':[r[0] for r in q("select id from items where source_id=? and status='done' order by idx",src['/fic/lamp'])],'format':'epub','name':''}); print(ex)
    go({"to":"page","id":src['/fic/lamp']},3); s('n9')
    subprocess.run(['montage',*P,'-tile','10x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png']); print(alive(),log('panic|broke'))

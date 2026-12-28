# a pretend book server (OPDS 1.2, as Calibre, Komga and Kavita give it): folders in folders, pages, a password, odd books.
# python3 opds_mock.py [port]; everything asked for goes to /tmp/opds.log as "path|with the password?"
import base64,hashlib,http.server,io,re,sys,zipfile
from urllib.parse import unquote,urlparse,parse_qs
PORT=int(sys.argv[1]) if len(sys.argv)>1 else 9945
WHO='Basic '+base64.b64encode(b'reader:open sesame').decode()
NAV='application/atom+xml;profile=opds-catalog;kind=navigation'; ACQ='application/atom+xml;profile=opds-catalog;kind=acquisition'
TRIED={}; NONCE=['first']
def md(s): return hashlib.md5(s.encode()).hexdigest()
def sum_ok(h,path): # as Calibre checks it at home: never the password itself
    if not h or not h.startswith('Digest '): return 'password' if h else ''
    a={k:(x or y) for k,x,y in re.findall(r'(\w+)=(?:"([^"]*)"|([^\s,]+))',h)}
    if a.get('nonce')!=NONCE[0]: return 'old'
    return 'ok' if a.get('uri')==path and a.get('response')==md(f"{md('reader:calibre:open sesame')}:{a['nonce']}:{a['nc']}:{a['cnonce']}:auth:{md('GET:'+path)}") else 'wrong'
def esc(s): return s.replace('&','&amp;').replace('<','&lt;').replace('"','&quot;')
def feed(title,entries,links=''): return ('<?xml version="1.0" encoding="UTF-8"?><feed xmlns="http://www.w3.org/2005/Atom" xmlns:opds="http://opds-spec.org/2010/catalog"><id>x</id><title>%s</title>%s%s</feed>'%(esc(title),links,''.join(entries))).encode()
def folder(t,href,text=''): return f'<entry><title>{esc(t)}</title><id>{esc(href)}</id><content type="text">{esc(text)}</content><link rel="subsection" type="{NAV}" href="{esc(href)}"/></entry>'
def book(n,t,by='A. Writer',files=(('application/epub+zip','epub'),),text='',cover=True):
    return f'<entry><title>{esc(t)}</title><id>b{n}</id><author><name>{esc(by)}</name></author><summary type="html">{esc(text)}</summary>'+(f'<link rel="http://opds-spec.org/image/thumbnail" type="image/png" href="cover/{n}"/>' if cover else '')+''.join(f'<link rel="http://opds-spec.org/acquisition" type="{m}" href="get/{n}.{e}"/>' for m,e in files)+'</entry>'
def epub(t):
    b=io.BytesIO(); z=zipfile.ZipFile(b,'w'); z.writestr('mimetype','application/epub+zip')
    z.writestr('META-INF/container.xml','<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>')
    z.writestr('c.opf',f'<package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{esc(t)}</dc:title></metadata><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/></spine></package>')
    z.writestr('a.xhtml',f'<html><body><h1>{esc(t)}</h1>'+'<p>Somebody had put the books in order.</p>'*40+'</body></html>'); z.close(); return b.getvalue()
def png(n):
    from PIL import Image,ImageDraw
    i=Image.new('RGB',(200,300),((n*53)%200,(n*97)%200,(n*31)%200)); ImageDraw.Draw(i).ellipse((40,80,160,200),fill=(240,220,(n*61)%255)); b=io.BytesIO(); i.save(b,'PNG'); return b.getvalue()
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        u=urlparse(s.path); p=unquote(u.path); q=parse_qs(u.query); ok=s.headers.get('authorization')==WHO
        open('/tmp/opds.log','a').write(f"{s.server.server_port}|{s.path}|{'password' if s.headers.get('authorization') else '-'}\n")
        def say(b,t='application/atom+xml;charset=utf-8',c=200,**h):
            s.send_response(c); s.send_header('content-type',t); s.send_header('content-length',str(len(b)))
            for k,v in h.items(): s.send_header(k.replace('_','-'),v)
            s.end_headers(); s.wfile.write(b)
        if p.startswith('/sum'):
            r=sum_ok(s.headers.get('authorization'),s.path)
            if r=='password': open('/tmp/opds.log','a').write(f"{s.server.server_port}|THE PASSWORD ITSELF|{s.path}\n")
            if p=='/sum/later' and r=='ok' and not TRIED.get('l'): TRIED['l']=1; NONCE[0]=md(NONCE[0]); r='old'   # its time was up
            if r!='ok': return say(b'no',c=401,www_authenticate=f'Digest realm="calibre", nonce="{NONCE[0]}", algorithm="MD5", qop="auth"'+(', stale="true"' if r=='old' else ''))
            p=p[4:] or '/opds'
            if p=='/later': p='/opds'
        if p.startswith('/shut') and not ok: return say(b'no',c=401,www_authenticate='Basic realm="books"')
        if p.startswith('/shut'): p=p[5:] or '/opds'
        if '/cover/' in p: return say(png(int(p.split('/')[-1])),'image/png')
        if '/get/' in p: n=p.split('/')[-1]; return say(b'<html>Please log in</html>' if n.endswith('.bad') else epub(f'Book {n}'),'text/html' if n.endswith('.bad') else 'application/epub+zip')
        if p in ('/','/opds','/opds/'):
            return say(feed('The shelf at home',[folder('All books','/shut/all?page=0' if s.path.startswith('/shut') else 'all?page=0','812 books'),folder('By writer','writers'),folder('Odd ones','odd'),folder('Another server',f'http://127.0.0.1:{PORT+1}/opds'),folder('Slow','slow'),folder('Broken','broken'),folder('Empty','empty'),folder('Flaky','flaky'),folder('Later','later'),folder('Gone','gone')],
                f'<link rel="search" type="application/atom+xml" href="/search/{{searchTerms}}?p={{startPage?}}"/>'))
        if p=='/all':
            n=int(q.get('page',['0'])[0]); return say(feed('All books',[book(n*50+i,f'Book {n*50+i}: The Quiet Year') for i in range(50 if n<16 else 12)],f'<link rel="next" type="{ACQ}" href="?page={n+1}"/>' if n<16 else ''))
        if p=='/writers': return say(feed('By writer',[folder(f'Writer {i}',f'writer/{i}',f'{i+1} books') for i in range(120)]))
        if p.startswith('/writer/'): return say(feed(p.split('/')[-1],[book(900+i,f'Book {i} of {p.split("/")[-1]}') for i in range(3)]))
        if p=='/odd': return say(feed('Odd ones',[book(701,'With <b>signs</b> & an “ending”',text='<p>About a <i>house</i> &amp; its <b>keeper</b>.</p>'),book(702,'Comic in three kinds',files=(('application/pdf','pdf'),('application/vnd.comicbook+zip','cbz'))),book(703,'No picture',cover=False),book(704,'Only to borrow',files=()),book(705,'日本語の本',by='村上'),book(706,'A name that goes on and on and does not stop where the line does, not even on the second one',by='Somebody With A Very Long Name Indeed, And Another'),book(707,'Not a book at all',files=(('application/epub+zip','bad'),))]))
        if p.startswith('/search/'): w=p[8:]; return say(feed('Found',[book(800+i,f'{w} {i}') for i in range(3)] if 'zzz' not in w else []))
        if p=='/flaky':
            n=int(q.get('page',['0'])[0]); TRIED[n]=TRIED.get(n,0)+1
            if n==1 and TRIED[n]<3: return say(b'busy',c=503,t='text/plain')
            return say(feed('Flaky',[book(n*50+i,f'Book {n*50+i}: The Quiet Year') for i in range(50)],f'<link rel="next" type="{ACQ}" href="?page={n+1}"/>' if n<3 else ''))
        if p=='/slow': import time; time.sleep(6); return say(feed('Slow',[book(1,'It was worth the wait')]))
        if p=='/broken': return say(b'<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><title>Half</ti')
        if p=='/empty': return say(feed('Empty',[]))
        if '/cover/' in p: return say(png(int(p.split('/')[-1])),'image/png')
        if '/get/' in p: n=p.split('/')[-1]; return say(b'<html>Please log in</html>' if n.endswith('.bad') else epub(f'Book {n}'),'text/html' if n.endswith('.bad') else 'application/epub+zip')
        say(b'gone',c=404,t='text/plain')
if __name__=='__main__':
    import threading
    threading.Thread(target=http.server.ThreadingHTTPServer(('127.0.0.1',PORT+1),H).serve_forever,daemon=True).start()
    http.server.ThreadingHTTPServer(('127.0.0.1',PORT),H).serve_forever()

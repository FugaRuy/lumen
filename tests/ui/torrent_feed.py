# a feed with torrents (as Flud has): add it, follow it, watch something from it, download, and a new one comes by itself
# (python3 tests/torrents_mock.py /tmp/tor 6970 0 has to be running)
import http.server, threading, json as J, time, subprocess
from ui import *
M=J.load(open('/tmp/tor/magnets.json')); MORE=[False]; P=[]; bad=[]
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        if s.path=='/film.torrent': b=open('/tmp/tor/film.torrent','rb').read(); t='application/x-bittorrent'
        else:
            it=lambda n,l,d: f'<item><title>{n}</title><link>http://127.0.0.1:9972/view</link><enclosure url="{l.replace("&","&amp;")}" type="application/x-bittorrent" length="9"/><guid>{n}</guid><pubDate>{d}</pubDate></item>'
            day=lambda k: time.strftime('%a, %d %b %Y %H:%M:%S +0000',time.gmtime(time.time()-k*3600))
            l=[it('The Quiet Shore 2021 1080p','http://127.0.0.1:9972/film.torrent',day(30)),it('Nobody has this one',M['nobody']['magnet'],day(50))]
            if MORE[0]: l.insert(0,it('Harbour Nights S01 1080p',M['season']['magnet'],day(1)))
            b=('<?xml version="1.0"?><rss version="2.0"><channel><title>Harbour feed</title>'+''.join(l)+'</channel></rss>').encode(); t='application/rss+xml'
        s.send_response(200); s.send_header('content-type',t); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
threading.Thread(target=http.server.ThreadingHTTPServer(('127.0.0.1',9972),H).serve_forever,daemon=True).start()
def s(n): shot('x'+n); P.append(f'/tmp/s/x{n}.png')
def want(w,ok,more=''): print('ok  ' if ok else 'BAD ',w,more,flush=True); (ok or bad.append(w))
def many(): return len([i for i in api('/api/items?limit=4000') if i.get('source_title')=='Harbour feed'])
def items(): return {i['title']:(i['status'],i['url'][:12],i['error'][:60]) for i in api('/api/items?limit=4000') if i.get('source_title')=='Harbour feed'}
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; rm -rf /tmp/smedia/Torrents/The.Quiet* /tmp/smedia/Torrents/Harbour*")
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
x=api('/api/settings'); x.update(night_only=False,wifi_only=False,follow_download=True); api('/api/settings',x)
go({"to":"link","file":"http://127.0.0.1:9972/feed.xml"},4); s('add'); t=texts('xadd'); want('it is a feed with torrents','2 torrents' in t,t[:200]); want('nothing about a size of picture','1080p' not in t.replace('Shore 2021 1080p',''))
tap(310,706,4); s('page'); print(items())
r=api('/api/library') if 0 else None; sid=[q['id'] for q in api('/api/sources') if q['title']=='Harbour feed']; want('followed',bool(sid)); go({"to":"source","id":sid[0]},3); s('list')
it=[i for i in api('/api/items?limit=4000') if i.get('source_title')=='Harbour feed']; film=[i for i in it if 'Shore' in i['title']][0]; none=[i for i in it if 'Nobody' in i['title']][0]
go({"to":"play","id":film['id']},9); s('play'); want('it plays from the feed',items()['The Quiet Shore 2021 1080p'][1]=='torrent:'+ '' or items()['The Quiet Shore 2021 1080p'][1].startswith('torrent:'),items()); back(3)
api(f"/api/items/{none['id']}/download",{}); time.sleep(3); go({"to":"downloads"},3); s('dl')
MORE[0]=True; print('check',api('/api/news/check',{})); time.sleep(12); want('the new one came by itself',items().get('Harbour Nights S01 1080p',('','',''))[0] in ('downloading','done'),items())
api('/api/news/check',{}); time.sleep(3); want('nothing twice',many()==3,many()); want('what you only watched stays that',items()['The Quiet Shore 2021 1080p'][0]=='remote'); go({"to":"downloads"},3); s('dl2')
subprocess.run(['montage',*P,'-tile','7x','-geometry','380x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke')[:3]); print('ALL GOOD' if not bad else 'NOT GOOD',bad)

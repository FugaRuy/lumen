from ui import *
import urllib.request,glob
src=''.join(open(p).read() for p in glob.glob('/home/claude/lumen/app/src/*.rs'))
sw=dict((t,k) for k,t in re.findall(r'\bswitch\("([a-z_0-9]+)", "([^"]+)"',src))
def state():
    a=json.load(urllib.request.urlopen('http://127.0.0.1:8686/api/settings')); 
    try: a={**a,**{'L:'+k:v for k,v in json.load(open('/tmp/mky/app-settings.json')).items()}}
    except Exception: pass
    return a
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=9); tap(300,300,.5); back(); back()
seen=set()
for p in 'playback sources subtitles youtube music reading downloads backup look notify advanced torrents'.split():
    go({"to":"settings","page":p},2.2)
    for turn in range(3):
        for t,x,y in list(words(None)):
            k=next((sw[n] for n in sw if n.lower()==t.strip().lower() or (len(t)>12 and n.lower().startswith(t.strip().lower()))),None)
            if not k or k in seen or y<100: continue
            seen.add(k); a=state(); tap(352,y+8,1.0); b=state(); tap(352,y+8,1.0); c=state()
            ch={q for q in set(a)|set(b) if a.get(q)!=b.get(q)}; ok=len(ch)>=1 and any(k in q or q.endswith(k) or (k,q)==('tab_colours','L:colours') for q in ch)
            print(('ok  ' if ok and all(a.get(q)==c.get(q) or (a.get(q) is None) for q in ch) else 'BAD '),p,k,ch, [ (a.get(q),b.get(q),c.get(q)) for q in ch][:3])
        down(450,.8)
    back(.6)
print('not found:',set(sw.values())-seen); print(alive(),log('panic|broke'))

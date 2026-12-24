# pretend YouTube player API on 9973. Video ids: slow....... answers after 4 s; refuse..... VISIONOS link refused; wait....... links open only after a 3 s "ad"
import http.server,json,time,os,subprocess,sys
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__))); import covers
B="http://127.0.0.1:9973"; os.makedirs('/tmp/ytm',exist_ok=True)
def tone(id):
    p=f'/tmp/ytm/{id}.m4a'
    if not os.path.exists(p): subprocess.run(['ffmpeg','-loglevel','error','-y','-f','lavfi','-i',f'sine={300+sum(map(ord,id))%500}:duration=120',p])
    return p
asked={}; cuts={}
def whole():
    p='/tmp/ytm/whole.mp4'
    if not os.path.exists(p): subprocess.run(['ffmpeg','-loglevel','error','-y','-f','lavfi','-i','testsrc2=size=640x360:rate=30','-f','lavfi','-i','sine=440','-t','120','-c:v','libx264','-preset','ultrafast','-b:v','400k','-c:a','aac','-movflags','+faststart',p])
    return p
SIZES={1080:5000,720:2400,480:1000,360:500}
def clip(h):
    p=f'/tmp/ytm/v{h}.mp4'
    if not os.path.exists(p): subprocess.run(['ffmpeg','-loglevel','error','-y','-f','lavfi','-i',f'testsrc2=size={h*16//9//2*2}x{h}:rate=30','-vf','noise=alls=30:allf=t','-t','120','-c:v','libx264','-preset','ultrafast','-b:v',f'{SIZES[h]}k','-maxrate',f'{SIZES[h]}k','-bufsize',f'{SIZES[h]*2}k','-g','60','-movflags','+faststart',p])
    return p
import threading
LOCK=threading.Lock(); free=[0.0]
def pace(n):
    try: k=float(open('/tmp/ytm/kbps').read())
    except Exception: k=0
    if k<=0: return
    with LOCK: t=max(free[0],time.time()); free[0]=t+n*8/1000/k
    time.sleep(max(0,free[0]-time.time()))
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def out(s,b,c=200,t='application/json',h={}):
        s.send_response(c); s.send_header('content-type',t); s.send_header('content-length',str(len(b)))
        for k,v in h.items(): s.send_header(k,v)
        s.end_headers()
        try:
            for i in range(0,len(b),16384): (pace(len(b[i:i+16384])) if c==206 else None); s.wfile.write(b[i:i+16384])
        except Exception: pass
    def do_POST(s):
        q=json.loads(s.rfile.read(int(s.headers['content-length'])))
        ep=s.path.split('/v1/')[1].split('?')[0]
        def song(i,t,a): return {"playlistPanelVideoRenderer":{"videoId":i,"title":{"runs":[{"text":t}]},"longBylineText":{"runs":[{"text":a},{"text":" • "},{"text":covers.ALB[len(t+a)%10]}]},"lengthText":{"runs":[{"text":"3:2"+str(len(t)%10)}]},"thumbnail":{"thumbnails":[{"url":B+"/pic/"+covers.ALB[len(t+a)%10],"width":100}]}}}
        NAMES=covers.ART
        if ep=='next':
            seed=q['videoId']; return s.out(json.dumps({"x":[song(f"ok{seed[2:5]}{k:06d}"[:11],covers.SONGS[(k+sum(map(ord,seed)))%20],covers.ART[(k*3+sum(map(ord,seed)))%10]) for k in range(20)]}).encode())
        if ep=='search':
            t=q['query']; art=q.get('params','').startswith('EgWKAQIgA')
            def item(k):
                nav={"browseEndpoint":{"browseId":f"UC{k}"}}
                r={"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":(NAMES[k] if art else f"{t} hit {k}")}]}}},{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Artist • 1.2M subscribers" if art else t}]}}}],"thumbnail":{"thumbnail":{"thumbnails":[{"url":B+f"/pic/a{k}","width":100}]}}}
                if art: r["navigationEndpoint"]=nav
                else: r["playlistItemData"]={"videoId":f"ok{t[:2].lower()}{k:07d}"[:11]}; r["fixedColumns"]=[{"musicResponsiveListItemFixedColumnRenderer":{"text":{"runs":[{"text":"3:33"}]}}}]
                return {"musicResponsiveListItemRenderer":r}
            return s.out(json.dumps({"c":[item(k) for k in range(6)]}).encode())
        if ep=='account/account_menu':
            who='First Person' if 'LOGIN_INFO=one' in (s.headers.get('cookie') or '') else 'Second Person'
            return s.out(json.dumps({"x":{"activeAccountHeaderRenderer":{"accountName":{"simpleText":who},"channelHandle":{"simpleText":"@"+who.lower().replace(' ','')},"accountPhoto":{"thumbnails":[{"url":B+"/pic/me"+who[0]}]}}}}).encode())
        if ep=='visitor_id': return s.out(json.dumps({"responseContext":{"visitorData":"VISITOR%d"%(time.time()%1000)}}).encode())
        if ep=='browse': return s.out(json.dumps(covers.browse(q,'LOGIN_INFO=' in (s.headers.get('cookie') or ''))).encode())
        if ep!='player': return s.out(b'{}')
        id=q['videoId']; c=q['context']['client']['clientName']
        open('/tmp/ytm/log','a').write(f'{time.time()%1000:.2f} {id} {c}\n'); asked.setdefault((id,c),time.time())
        if id.startswith('slow'): time.sleep(4)
        if ep=='player': open('/tmp/ytm/visit','a').write(f"{c} {q['context']['client'].get('visitorData')} {s.headers.get('x-goog-visitor-id')}\n")
        if (id.startswith('flag') and c!='ANDROID') or id.startswith('dead'): return s.out(json.dumps({"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in to confirm you’re not a bot"}}).encode())
        signed='LOGIN_INFO=' in (s.headers.get('cookie') or '') and 'SAPISIDHASH' in (s.headers.get('authorization') or '')
        open('/tmp/ytm/auth','a').write(f"{id} {c} signed={signed} sts={q['playbackContext']['contentPlaybackContext'].get('signatureTimestamp')} who={'one' if 'INFO=one' in (s.headers.get('cookie') or '') else 'two' if 'INFO=two' in (s.headers.get('cookie') or '') else '-'}\n")
        if (id.startswith('acct') or id.startswith('tele')) and c!='TVHTML5': return s.out(json.dumps({"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in to confirm you’re not a bot"}}).encode())
        if id.startswith('acct') and not signed: return s.out(json.dumps({"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in to confirm you’re not a bot"}}).encode())
        if id.startswith('gone'): return s.out(json.dumps({"playabilityStatus":{"status":"ERROR","reason":"Video unavailable"}}).encode())
        tone(id); u=f"{B}/a/{id}/{c}?itag=140&clen={os.path.getsize(tone(id))}&mime=audio%2Fmp4"
        r={"playabilityStatus":{"status":"OK"},"videoDetails":{"title":id,"author":"x","lengthSeconds":"120"},"streamingData":{"adaptiveFormats":[{"itag":140,"url":u,"mimeType":"audio/mp4","bitrate":128000}]+[{"itag":h,"url":f"{B}/v/{h}/{c}?itag={h}&clen={os.path.getsize(clip(h))}&mime=video%2Fmp4","mimeType":'video/mp4; codecs="avc1.64"',"width":h*16//9,"height":h,"fps":30,"bitrate":SIZES[h]*1100,"averageBitrate":SIZES[h]*1000} for h in SIZES]}}
        if id.startswith('wait'): r["adPlacements"]=[{"adPlacementRenderer":{"config":{"adPlacementConfig":{"kind":"AD_PLACEMENT_KIND_START"}},"renderer":{"instreamVideoAdRenderer":{"skipOffsetMilliseconds":3000}}}}]
        if id.startswith('flag'): r["streamingData"]["formats"]=[{"itag":18,"url":f"{B}/w/360/{c}?itag=18&clen={os.path.getsize(whole())}&mime=video%2Fmp4","mimeType":"video/mp4","width":640,"height":360,"fps":30,"bitrate":500000}]
        if c=='TVHTML5':
            from urllib.parse import urlencode
            for k,f in enumerate(r["streamingData"]["adaptiveFormats"]):
                u=f["url"]+"&tv=1&n=abc%d"%k
                if k%2==0: f["signatureCipher"]=urlencode({"s":"SIG=="+id,"sp":"sig","url":u}); del f["url"]
                else: f["url"]=u+"&sig="+("SIG=="+id)[::-1]
        s.out(json.dumps(r).encode())
    def do_GET(s):
        if s.path=='/iframe_api': return s.out(b"var u='https:\\/\\/www.youtube.com\\/s\\/player\\/0004de42\\/www-widgetapi.vflset\\/www-widgetapi.js';",200,'text/javascript')
        if s.path.startswith('/s/player/'):
            open('/tmp/ytm/script','a').write(s.path+'\n')
            src=open(''+os.path.dirname(os.path.abspath(__file__))+'/../src/ytjs.rs').read().split('pub const SCRIPT: &str = r#"')[1].split('"#;')[0]
            return s.out(src.encode(),200,'text/javascript')
        if s.path=='/': return s.out(('<script>ytcfg.set({"LOGGED_IN":%s,"SESSION_INDEX":"0","VISITOR_DATA":"v"})</script>'%('true' if 'LOGIN_INFO' in (s.headers.get('cookie') or '') else 'false')).encode(),200,'text/html')
        if 'tv=1' in s.path:
            from urllib.parse import urlparse,parse_qs
            q=parse_qs(urlparse(s.path).query); 
            if not (q['n'][0].startswith('okcba'[:2]) and q['n'][0].endswith('cba') and q['sig'][0].endswith('==GIS')): open('/tmp/ytm/bad','a').write(s.path+'\n'); return s.out(b'',403)
        if s.path.startswith('/pic/'):
            from urllib.parse import unquote
            return s.out(covers.cover(unquote(s.path[5:])),200,'image/jpeg')
        _,_,id,c=s.path.split('?')[0].split('/')
        if id.startswith('refuse') and c=='VISIONOS': return s.out(b'',403)
        if id.startswith('wait') and time.time()-asked[(id,c)]<3: return s.out(b'',403)
        rg=s.headers.get('range') or ''
        if id.startswith('flag') and s.path.startswith('/a/') and not rg.startswith('bytes=0-'): return s.out(b'',403)
        if id.startswith('cut'):
            cuts[id]=cuts.get(id,0)+1
            if 2<cuts[id]<9: return s.out(b'',403)
        if s.path.startswith('/w/'): d=open(whole(),'rb').read()
        else: d=open(clip(int(id)) if s.path.startswith('/v/') else tone(id),'rb').read()
        r=s.headers.get('range')
        if r:
            a,b=r[6:].split('-'); a=int(a); b=min(int(b or len(d)-1),len(d)-1); return s.out(d[a:b+1],206,'audio/mp4',{'content-range':f'bytes {a}-{b}/{len(d)}'})
        s.out(d,200,'audio/mp4')
http.server.ThreadingHTTPServer(('127.0.0.1',9973),H).serve_forever()

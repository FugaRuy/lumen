# pretend YouTube player API on 9973. Video ids: slow....... answers after 4 s; refuse..... VISIONOS link refused; wait....... links open only after a 3 s "ad"
import http.server,json,time,os,subprocess,sys,threading
sys.path.insert(0,'/tmp/w'); import covers
B="http://127.0.0.1:9973"; os.makedirs('/tmp/ytm',exist_ok=True)
def tone(id):
    p=f'/tmp/ytm/{id}.m4a'
    if not os.path.exists(p): subprocess.run(['ffmpeg','-loglevel','error','-y','-f','lavfi','-i',f'sine={300+sum(map(ord,id))%500}:duration=120','-f','ipod',p+f'.{threading.get_ident()}'],check=True); os.replace(p+f'.{threading.get_ident()}',p)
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
        if c==200 and len(b)>800 and ('json' in t or 'text' in t or 'html' in t) and 'gzip' in (s.headers.get('accept-encoding') or ''): b=__import__('gzip').compress(b,6); h={**h,'content-encoding':'gzip'}  # (as the real one does)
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
        if ep=='next' and 'continuation' in q:
            t=q['continuation']; import random
            names=['@paperboat','@mina.k','@tomasreyk','@quietmachines','@oldlighthouse','@juno','@harbour_lights']
            texts=['This is exactly what I needed today.','The part at 2:14 made me laugh out loud, I had to stop and go back three times to be sure I heard it right.','Who else is watching this in December?','I built one of these after the last video and it still works. A few tips for whoever tries it: take your time with the first layer, let it dry a whole night, and do not use the cheap glue. I learned that the hard way and had to start again twice. In the end it took me four weekends, but it was worth every minute, and my daughter now wants one of her own. Thank you for explaining it so calmly.','First','Great editing as always 👏']
            kids=t.startswith('R'); base=0 if kids else int(t.split('-')[1]) if '-' in t else 0
            its=[];mut=[]
            for k in range(4 if kids else 12):
                i=f'{t}c{k}'; mut.append({"payload":{"commentEntityPayload":{"key":'K'+i,"properties":{"commentId":i,"content":{"content":texts[(k+base)%6]},"publishedTime":f"{k+1} days ago"},"author":{"displayName":names[(k+base)%7],"avatarThumbnailUrl":B+f"/pic/a{(k+base)%7}","isCreator":k==3},"toolbar":{"likeCountNotliked":["1.2K","34","7",""][k%4],"replyCount":["4","","1",""][k%4]}}}})
                vm={"commentViewModel":{"commentKey":'K'+i,"commentId":i,**({"pinnedText":"Pinned by the maker"} if k==0 and base==0 and not kids else {})}}
                if kids: its.append(vm)
                else:
                    th={"commentThreadRenderer":{"commentViewModel":vm}}
                    if k%2==0: th["commentThreadRenderer"]["replies"]={"commentRepliesRenderer":{"contents":[{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"R"+i}}}}]}}
                    its.append(th)
            if not kids: its.append({"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":f"P-{base+5}"}}}})
            tok=lambda x:{"serviceEndpoint":{"continuationCommand":{"token":x}}}
            ends=[{"reloadContinuationItemsCommand":{"continuationItems":[{"commentsHeaderRenderer":{"countText":{"runs":[{"text":"1,284"},{"text":" Comments"}]},"sortMenu":{"sortFilterSubMenuRenderer":{"subMenuItems":[tok("T-0"),tok("N-3")]}}}}]}}] if base==0 else []
            return s.out(json.dumps({"onResponseReceivedEndpoints":ends+[{"appendContinuationItemsAction":{"continuationItems":its}}],"frameworkUpdates":{"entityBatchUpdate":{"mutations":mut}}}).encode())
        if ep=='next':
            seed=q['videoId']; return s.out(json.dumps({"ch":[{"chapterRenderer":{"title":{"simpleText":t},"timeRangeStartMillis":a*1000}} for a,t in [(0,"Hello"),(30,"The test"),(75,"What went wrong")]],"co":{"itemSectionRenderer":{"sectionIdentifier":"comment-item-section","contents":[{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"T-0"}}}}]}},"p":{"videoPrimaryInfoRenderer":{"title":{"simpleText":"YOU WON'T BELIEVE WHAT I FOUND IN THIS LIGHTHOUSE!!!"},"viewCount":{"videoViewCountRenderer":{"shortViewCount":{"simpleText":"1.2M views"}}},"relativeDateText":{"simpleText":"3 days ago"},"videoActions":{"likeCountWithLikeText":{"title":"48K"}}}},"o":{"videoSecondaryInfoRenderer":{"owner":{"videoOwnerRenderer":{"title":{"runs":[{"text":"Harbour Films","navigationEndpoint":{"browseEndpoint":{"browseId":"UCharbour"}}}]},"subscriberCountText":{"simpleText":"310K subscribers"}}},"attributedDescription":{"content":"A walk through an old lighthouse.\n\n0:00 Start\n0:45 The stairs\n1:20 The lamp\n\nMore at https://example.org/light?a=1 and https://youtu.be/vid00000004"}}},"x":[song(f"ok{seed[2:5]}{k:06d}"[:11],covers.SONGS[(k+sum(map(ord,seed)))%20],covers.ART[(k*3+sum(map(ord,seed)))%10]) for k in range(20)]}).encode())
        if ep=='search':
            if q['context']['client']['clientName'] in ('WEB','MWEB'):
                t=q.get('query') or 'more'; a=int(q.get('continuation','P0')[1:]) if 'continuation' in q else 0
                open('/tmp/ytm/search','a').write(json.dumps(q.get('params') or q.get('continuation') or '')+' '+t+'\n')
                th=lambda k:{"thumbnails":[{"url":B+f"/pic/s{k}","width":320}]}
                def v(k): return {"videoRenderer":{"videoId":f"ok{t[:2].lower()}{k:07d}"[:11],"title":{"runs":[{"text":[f"{t.title()} at night, a walk along the coast with a very long title that never seems to end {k}",f"How a {t} works",f"{t} (official) #{k}"][k%3]}]},"lengthText":{"simpleText":["12:04","1:02:33","0:41"][k%3]},"viewCountText":{"simpleText":f"{k+1}2,345 views"},"shortViewCountText":{"simpleText":f"{k+1}2K views"},"publishedTimeText":{"simpleText":f"{k+1} days ago"},"ownerText":{"runs":[{"text":"Harbour Films","navigationEndpoint":{"browseEndpoint":{"browseId":"UCharbour"}}}]},"thumbnail":th(k)}}
                ch={"channelRenderer":{"channelId":"UCharbour","title":{"simpleText":"Harbour Films"},"subscriberCountText":{"simpleText":"@harbourfilms"},"videoCountText":{"simpleText":"310K subscribers"},"thumbnail":th('ch')}}
                pl={"playlistRenderer":{"playlistId":"PLharbour","title":{"simpleText":"All the lighthouses"},"videoCount":"14","shortBylineText":{"runs":[{"text":"Harbour Films"}]},"thumbnails":[th('pl')]}}
                its=[v(k) for k in range(a,a+8)]
                if a==0 and 'params' not in q: its=[ch,its[0],pl]+its[1:]
                if q.get('params','').startswith('EgIQAg'): its=[ch]
                if q.get('params','').startswith('EgIQAw'): its=[pl]
                return s.out(json.dumps({"c":its+([{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":f"P{a+8}"}}}}] if a<24 and len(its)>1 else [])} if t!='zzz' else {}).encode())
            t=q['query']; art=q.get('params','').startswith('EgWKAQIgA')
            def item(k):
                nav={"browseEndpoint":{"browseId":f"UC{k}"}}
                r={"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":(NAMES[k] if art else f"{t} hit {k}")}]}}},{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Artist • 1.2M subscribers" if art else t}]}}}],"thumbnail":{"thumbnail":{"thumbnails":[{"url":B+f"/pic/a{k}","width":100}]}}}
                if art: r["navigationEndpoint"]=nav
                else: r["playlistItemData"]={"videoId":f"ok{t[:2].lower()}{k:07d}"[:11]}; r["fixedColumns"]=[{"musicResponsiveListItemFixedColumnRenderer":{"text":{"runs":[{"text":"3:33"}]}}}]
                return {"musicResponsiveListItemRenderer":r}
            return s.out(json.dumps({"c":[item(k) for k in range(6)]}).encode())
        if ep=='account/account_menu':
            who='Ruy Test' if 'LOGIN_INFO=one' in (s.headers.get('cookie') or '') else 'Second Person'
            return s.out(json.dumps({"x":{"activeAccountHeaderRenderer":{"accountName":{"simpleText":who},"channelHandle":{"simpleText":"@"+who.lower().replace(' ','')},"accountPhoto":{"thumbnails":[{"url":B+"/pic/me"+who[0]}]}}}}).encode())
        if ep=='visitor_id': return s.out(json.dumps({"responseContext":{"visitorData":"VISITOR%d"%(time.time()%1000)}}).encode())
        if ep.endswith('resolve_url'): return s.out(json.dumps({'endpoint':{'browseEndpoint':{'browseId':'UCharbour'}}} if 'nobody' not in q['url'] else {}).encode())
        if ep=='browse':
            out=False; jar=s.headers.get('cookie') or ''
            # /tmp/ytm/out: "one 3" = the next three questions of account "one" get "you aren't signed in"
            try:
                w,k=open('/tmp/ytm/out').read().split()
                if f'LOGIN_INFO={w}' in jar and int(k)>0: out=True; open('/tmp/ytm/out','w').write(f'{w} {int(k)-1}')
            except Exception: pass
            a=covers.browse(q,'LOGIN_INFO=' in jar and not out)
            if out and isinstance(a,dict): a.setdefault('responseContext',{})['mainAppWebResponseContext']={'loggedOut':True}
            return s.out(json.dumps(a).encode())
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
        r={"playabilityStatus":{"status":"OK"},"videoDetails":{"title":id,"author":"x","lengthSeconds":"120"},"storyboards":{"playerStoryboardSpecRenderer":{"spec":B+"/sb/L$L/$N.jpg?x=1|48#27#100#10#10#0#default#s|160#90#60#5#5#2000#M$M#s"}},"captions":{"playerCaptionsTracklistRenderer":{"captionTracks":[{"baseUrl":B+"/cap?v="+id+"&lang=ja&kind=asr","languageCode":"ja","kind":"asr","name":{"simpleText":"Japanese (auto-generated)"},"isTranslatable":True},{"baseUrl":B+"/cap?v="+id+"&lang=nl","languageCode":"nl","name":{"simpleText":"Dutch"},"isTranslatable":True}]}},"streamingData":{"adaptiveFormats":[{"itag":140,"url":u,"mimeType":"audio/mp4","bitrate":128000}]+[{"itag":h,"url":f"{B}/v/{h}/{c}?itag={h}&clen={os.path.getsize(clip(h))}&mime=video%2Fmp4","mimeType":'video/mp4; codecs="avc1.64"',"width":h*16//9,"height":h,"fps":30,"bitrate":SIZES[h]*1100,"averageBitrate":SIZES[h]*1000} for h in SIZES]}}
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
        if s.path.startswith('/sb/'):
            n=int(s.path.split('/M')[1].split('.')[0]) if '/M' in s.path else 0; p=f'/tmp/ytm/sb{n}.jpg'
            if not os.path.exists(p): subprocess.run(['ffmpeg','-loglevel','error','-y','-ss',str(n*50),'-i',clip(360),'-vf','fps=1/2,scale=160:90,tile=5x5','-frames:v','1',p])
            return s.out(open(p,'rb').read(),200,'image/jpeg')
        if s.path.startswith('/api/branding/'): return s.out(b'{}',404)
        if s.path.startswith('/votes'): return s.out(b'{"dislikes":1234,"likes":48000}')
        if s.path.startswith('/cap'):
            from urllib.parse import parse_qs,urlparse
            q=parse_qs(urlparse(s.path).query); w=q.get('tlang',q['lang'])[0]
            if q.get('fmt')!=['vtt']: return s.out(b'')
            return s.out(('WEBVTT\n\n'+''.join(f"00:{k//60:02d}:{k%60:02d}.000 --> 00:{(k+3)//60:02d}:{(k+3)%60:02d}.000\nLine {k//4} in {w}\n\n" for k in range(0,116,4))).encode(),200,'text/vtt')
        if s.path=='/iframe_api': return s.out(b"var u='https:\\/\\/www.youtube.com\\/s\\/player\\/0004de42\\/www-widgetapi.vflset\\/www-widgetapi.js';",200,'text/javascript')
        if s.path.startswith('/s/player/'):
            open('/tmp/ytm/script','a').write(s.path+'\n')
            src=open('/home/claude/lumen/src/ytjs.rs').read().split('pub const SCRIPT: &str = r#"')[1].split('"#;')[0]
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

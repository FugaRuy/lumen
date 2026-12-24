# made-up abstract covers and answers for the pretend YouTube Music
import io,colorsys,random,math
from PIL import Image,ImageDraw,ImageFilter
_c={}
def cover(key,n=360):
    if key in _c: return _c[key]
    r=random.Random(key); S=n*2
    h=r.random(); pal=[tuple(int(255*x) for x in colorsys.hsv_to_rgb((h+d)%1,s,v)) for d,s,v in [(0,.75,.32),(.03,.8,.75),(.09,.65,.96),(.5+r.uniform(-.1,.1),.6,.9),(0,.15,.97)]]
    if r.random()<.12: pal=[(22,22,24),(90,90,94),(190,190,192),(230,230,230),(250,250,250)]
    im=Image.new('RGB',(S,S),pal[0]); d=ImageDraw.Draw(im); k=r.randrange(7)
    if k==0:
        for i in range(9,0,-1): q=S*i/9*.72; d.ellipse([S*.5-q,S*.62-q,S*.5+q,S*.62+q],fill=pal[i%4])
    elif k==1:
        for i in range(14): d.rectangle([0,S*i/14,S,S*(i+.5)/14+S*.02*math.sin(i)],fill=pal[1+i%3] if i%2 else pal[0])
        d.ellipse([S*.25,S*.2,S*.75,S*.7],fill=pal[2])
    elif k==2:
        for i in range(24): a=i*math.pi/12; d.polygon([(S/2,S*.55),(S/2+S*math.cos(a),S*.55+S*math.sin(a)),(S/2+S*math.cos(a+.13),S*.55+S*math.sin(a+.13))],fill=pal[1+i%2])
        d.ellipse([S*.34,S*.39,S*.66,S*.71],fill=pal[3])
    elif k==3:
        for y in range(0,S,4):
            t=y/S; d.rectangle([0,y,S,y+4],fill=tuple(int(a+(b-a)*t) for a,b in zip(pal[2],pal[0])))
        for i in range(4): d.polygon([(S*(i*.3-.2),S),(S*(i*.3+.1),S*(.45+.1*r.random())),(S*(i*.3+.45),S)],fill=pal[1] if i%2 else pal[0])
        d.ellipse([S*.62,S*.12,S*.82,S*.32],fill=pal[4])
    elif k==4:
        for i in range(5):
            for j in range(5):
                x,y=S*(i+.5)/5,S*(j+.5)/5; q=S*.085*r.uniform(.5,1.2); d.ellipse([x-q,y-q,x+q,y+q],fill=pal[r.randrange(1,5)])
    elif k==5:
        for i in range(12): d.arc([S*(.05+i*.035),S*(.05+i*.035),S*(.95-i*.035),S*(.95-i*.035)],r.randrange(360),r.randrange(360)+200,fill=pal[1+i%4],width=int(S*.022))
    else:
        for i in range(7): x=S*i/7; hh=S*r.uniform(.25,.9); d.rectangle([x,S-hh,x+S/7-S*.02,S],fill=pal[1+i%3])
    im=im.resize((n,n),Image.LANCZOS); b=io.BytesIO(); im.save(b,'JPEG',quality=88); _c[key]=b.getvalue(); return _c[key]
B="http://127.0.0.1:9973"
ART=["Mila Oren","The Low Tide","Juno Vale","Slow Garden","Kite Hill","Paper Moon","Nadia Fern","Copper Sky","Tomas Reyk","Glass Harbor"]
SONGS=["Night Ferry","Orange Peel","Saltwater","Half Asleep","Window Seat","Blue Hour","Motorway","Small Talk","Paper Planes for Two","Undertow","Good Bones","Lanterns","Afterglow Street","Wild Mint","Slow Motion","Hold the Line Open","Northern","Ceiling Fan","Tiny Fires","Copper"]
ALB=["Quiet Machines","Rooms","Low Season","Golden Hour Radio","Field Notes","Neon Orchard","Soft Weather","Second Summer","Harbor Lights","Postcards"]
def runs(*t): return {"runs":[{"text":x} for x in t]}
def th(k): return {"musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":f"{B}/pic/{k}","width":360,"height":360}]}}}
def vid(k): return ("ok"+k.replace(' ','')+"000000000")[:11]
def song(i,k='s'):
    a=ART[(i*3+len(k))%10]; t=SONGS[(i+len(k)*2)%20]; al=ALB[(i*7+len(k))%10]
    col=lambda x:{"musicResponsiveListItemFlexColumnRenderer":{"text":x}}
    return {"musicResponsiveListItemRenderer":{"flexColumns":[col(runs(t)),col(runs(a)),col(runs(al))],"thumbnail":th(f"{al}"),"playlistItemData":{"videoId":vid(f"{k}{i:03d}")},"fixedColumns":[{"musicResponsiveListItemFixedColumnRenderer":{"text":runs(f"{2+i%4}:{10+i*7%50}")}}]}}
def two(title,sub,bid,ptype,k): return {"musicTwoRowItemRenderer":{"title":runs(title),"subtitle":runs(sub),"thumbnailRenderer":th(k),"navigationEndpoint":{"browseEndpoint":{"browseId":bid,"browseEndpointContextSupportedConfigs":{"browseEndpointContextMusicConfig":{"pageType":ptype}}}}}}
def album(i): return two(ALB[i%10],f"Album • {ART[i%10]}",f"MPREb_{i}","MUSIC_PAGE_TYPE_ALBUM",ALB[i%10])
def plist(i,t): return two(t,"Playlist • YouTube Music",f"VLPL{i}","MUSIC_PAGE_TYPE_PLAYLIST",t)
def artist(i): return two(ART[i%10],f"{(i*37)%90+3}.{i%9}M subscribers",f"UCart{i}","MUSIC_PAGE_TYPE_ARTIST",ART[i%10])
def shelf(t,l): return {"musicCarouselShelfRenderer":{"header":{"musicCarouselShelfBasicHeaderRenderer":{"title":runs(t)}},"contents":l}}
MOODS=["Chill","Commute","Energize","Feel good","Focus","Gaming","Party","Romance","Sad","Sleep","Workout"]
GENRES=["Afrobeats","Arabic","Classical","Dance & electronic","Hip-hop","Indie & alternative","Jazz","K-Pop","Latin","Metal","Pop","R&B & soul","Reggae","Rock"]
def mood(n,i): return {"musicNavigationButtonRenderer":{"buttonText":runs(n),"solid":{"leftStripeColor":4278255000+i},"clickCommand":{"browseEndpoint":{"browseId":"FEmusic_moods_and_genres_category","params":"gg"+str(i)}}}}
def head(t,sub,k,strap=None): 
    h={"title":runs(t),"subtitle":runs(sub),"thumbnail":th(k)}
    if strap: h["straplineTextOne"]=runs(strap)
    return {"musicResponsiveHeaderRenderer":h}
def browse(q,signed):
    b=q.get('browseId','')
    if b=='FEmusic_home':
        l=[shelf("Quick picks",[song(i,'q') for i in range(8)]),shelf("Albums for you",[album(i) for i in range(7)])]
        if signed: l=[shelf("Listen again",[album(3),plist(5,"My Supermix"),album(6),album(8)]),shelf("Mixed for you",[plist(20+i,t) for i,t in enumerate(["My Supermix","Discover Mix","Replay Mix","Chill Mix","Night drive"])])]+l
        return {"c":l}
    if b=='FEmusic_explore': return {"c":[shelf("New albums & singles",[album(i+2) for i in range(8)]),shelf("Trending",[song(i,'tr') for i in range(8)])]}
    if b=='FEmusic_charts': return {"c":[shelf("Top artists",[artist(i) for i in range(8)])]}
    if b=='FEmusic_moods_and_genres': return {"c":[{"gridRenderer":{"header":{"gridHeaderRenderer":{"title":runs("Moods & moments")}},"items":[mood(n,i) for i,n in enumerate(MOODS)]}},{"gridRenderer":{"header":{"gridHeaderRenderer":{"title":runs("Genres")}},"items":[mood(n,50+i) for i,n in enumerate(GENRES)]}}]}
    if b=='FEmusic_moods_and_genres_category':
        i=int(q['params'][2:]); n=(MOODS+['']*39+GENRES)[i]
        if n=='Focus': return {'c':[shelf(f'{w} for focus',[plist(1000+a*50+j,f'{w} {j+1}') for j in range(40)]) for a,w in enumerate(['Coffee shop','Deep','Mindful','Yoga','Bedtime','Acoustic','Grooves','Piano','Rain','Synth','Jazz','Strings'])]} # BIG
        return {"header":{"musicHeaderRenderer":{"title":runs(n)}},"c":[{"gridRenderer":{"header":{"gridHeaderRenderer":{"title":runs(f"{n} picks")}},"items":[plist(100+i*10+j,f"{n} {w}") for j,w in enumerate(["at home","classics","for the road","late night","essentials","in the sun"])]}}]}
    if b=='FEmusic_liked_playlists': return {"c":[{"gridRenderer":{"items":[two("Liked Music","Auto playlist","VLLM","MUSIC_PAGE_TYPE_PLAYLIST","liked")]+[plist(60+i,t) for i,t in enumerate(["Gym","Kitchen dancing","Sunday slow","Road trip 26","Rain"])]}}]} if signed else {}
    if b=='FEmusic_liked_albums': return {"c":[{"gridRenderer":{"items":[album(i) for i in (1,4,5,7,9,0)]}}]} if signed else {}
    if b=='FEmusic_library_corpus_track_artists':
        return {"c":[{"musicResponsiveListItemRenderer":{"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":runs(ART[i])}},{"musicResponsiveListItemFlexColumnRenderer":{"text":runs(f"{i+3} songs")}}],"thumbnail":th(ART[i]),"navigationEndpoint":{"browseEndpoint":{"browseId":f"UCart{i}","browseEndpointContextSupportedConfigs":{"browseEndpointContextMusicConfig":{"pageType":"MUSIC_PAGE_TYPE_ARTIST"}}}}}} for i in range(8)]} if signed else {}
    if b=='VLLM': return {"h":head("Liked Music","Auto playlist","liked"),"c":[song(i,'liked') for i in range(18)]} if signed else {}
    if b.startswith('MPRE'):
        i=int(b[6:]); l=[]
        for j in range(9):
            s=song(j,ALB[i%10][:4]); r=s["musicResponsiveListItemRenderer"]; del r["thumbnail"]; r["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"]["text"]=runs(ART[i%10]); l.append(s)
        return {"h":head(ALB[i%10],"Album • 2024",ALB[i%10],ART[i%10]),"c":l}
    if b.startswith('UC'):
        i=int(b[5:] or 0) if b.startswith('UCart') else 0
        return {"header":{"musicImmersiveHeaderRenderer":{"title":runs(ART[i%10]),"thumbnail":th(ART[i%10])}},"s":{"musicShelfRenderer":{"title":runs("Songs"),"contents":[song(j,ART[i%10][:5]) for j in range(5)]}},"c":[shelf("Albums",[album(i+j) for j in range(5)]),shelf("Fans might also like",[artist(i+1+j) for j in range(6)])]}
    if b.startswith('VL'): return {"h":head({"VLPL60":"Gym"}.get(b,"Late night drive"),"Playlist • YouTube Music • 2026",b),"c":[song(i,b[2:]) for i in range(14)]}
    return {}
_p={}
def poster(key,w=400,h=600):
    k=(key,w,h)
    if k in _p: return _p[k]
    r=random.Random(key+'p'); H=r.random(); c=lambda d,s,v:tuple(int(255*x) for x in colorsys.hsv_to_rgb((H+d)%1,s,v))
    im=Image.new('RGB',(w,h)); d=ImageDraw.Draw(im)
    for y in range(h):
        t=y/h; a,b=c(0.02,.7,.75),c(.55,.6,.16); d.line([(0,y),(w,y)],fill=tuple(int(p+(q-p)*t) for p,q in zip(a,b)))
    q=min(w,h); x0=w*r.uniform(.3,.7); y0=h*.36; R=q*.2; d.ellipse([x0-R,y0-R,x0+R,y0+R],fill=c(.08,.45,.98))
    for L in range(3):
        base=h*(.55+L*.14); pts=[(0,h)]; x=0
        while x<=w+40: pts.append((x,base-q*r.uniform(-.02,.16-.03*L))); x+=w/9
        pts.append((w+40,h)); d.polygon(pts,fill=c(.5+.04*L,.6,.34-.1*L))
    im=im.filter(ImageFilter.GaussianBlur(.6)); b=io.BytesIO(); im.save(b,'JPEG',quality=88); _p[k]=b.getvalue(); return _p[k]

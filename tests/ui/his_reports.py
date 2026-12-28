# everything Ruy ever reported, once more, one after the other: what he said, and how it is now
import os, sys, json, subprocess, time
os.environ['CAT_FILE']='/tmp/big/a.mkv'
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True); time.sleep(.5)
from ui import *
from PIL import Image, ImageChops, ImageStat
bad=[]; n=0
def want(what,ok,more=''):
    global n; n+=1; print(('ok  ' if ok else 'BAD ')+what,more,flush=True)
    if not ok: bad.append(what); shot(f'his-bad{len(bad)}')
def st():
    has=lambda: [x for x in open('/tmp/w/app.log',errors='replace').read().splitlines() if x.startswith('state: ')]
    k=len(has()); go({"to":"state"},.1)
    for _ in range(60):
        l=has()
        if len(l)>k: return json.loads(l[-1][7:])
        time.sleep(.1)
    raise SystemExit('the app no longer answers')
def pic():
    subprocess.run(['import','-window','root','/tmp/s/_h.png']); return Image.open('/tmp/s/_h.png').convert('RGB')
def box(im,x,y,x2,y2): return im.crop([round(v*S) for v in (x,y,x2,y2)])
def light(im): return sum(ImageStat.Stat(im).mean)/3
def moves(x=0,y=310,x2=384,y2=520):
    a=box(pic(),x,y,x2,y2); time.sleep(1); b=box(pic(),x,y,x2,y2); return light(a)>8 and sum(ImageStat.Stat(ImageChops.difference(a,b)).mean)/3>.05
def rows(im):  # how many dp of the height have a picture on them, in a strip at the left
    s=im.crop((60,0,200,H)).resize((1,832)); return sum(1 for y in range(832) if sum(s.getpixel((0,y)))>30)
def jobs(): return [j for j in api('/api/jobs') if j['status'] in ('running','queued')]
FILM=9412
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
s=api('/api/settings'); s.update(night_only=False,wifi_only=False,rate_limit=''); api('/api/settings',s)

# 22: "Music first, then Youtube. Then movies and shows. Then books and manga then settings."
tab('watch'); w=[x for x in words() if x[2]>770]; o=[next((x[1] for x in w if t in x[0].lower()),0) for t in ('music','youtube','watch','read','settings')]
row=' '.join(x[0].lower() for x in sorted(w,key=lambda x:x[1])); want('the parts are in his order',all(b>a for a,b in zip([k for k in o if k],[k for k in o if k][1:])) and sum(1 for k in o if k)>=4,row[:80])

# 19/20: "its giving audio but no image", "I had to exit and continue to see it"
go({"to":"play","id":FILM},5); s=st(); want('a film: its picture is there and moves',s['open'] and not s['loading'] and moves(),{k:s[k] for k in('title','pos','error')})
back(2.5); go({"to":"play","id":FILM},4.5); want('closed and opened again: still a picture',moves()); 
# 21: "forward by 10 sec freezes the video"
for k in range(3):
    a=st()['pos']; tap(330,416,.05); tap(330,416,2.5); b=st(); want(f'10 seconds on, time {k+1}: it goes on',b['pos']>a+9 and moves(),(round(a),round(b['pos'])))
# 69: "fit stretch and fill don't do as they should. The subtitles get caught in it too."
seen=[]
for k in range(3):
    time.sleep(3.5); f=st()['fit']; r=rows(pic()); seen.append((f,r)); shot(f'his-fit{f}')
    tap(192,200,.7); tap(84,767,.7)  # (its button)
d=dict(seen); want('fit has bars, stretch and fill have none',len(d)==3 and d[0]<300 and d[1]>800 and d[2]>800,seen)
# 70: "when I use the slider the image still stays there after"
time.sleep(3.5); a=st()['pos']; tap(192,200,.6); drag(30,681,120,681,wait=.2,rest=.6); time.sleep(5); b=st()['pos']; want('the slider takes you there',b>a+600,(round(a),round(b)))
shot('his-slider0'); im=pic(); want('the small picture of the slider is gone',light(box(im,0,540,384,832))<3 and light(box(im,0,0,384,290))<3,(round(light(box(im,0,540,384,832)),1),))
shot('his-slider')
# 24: "don't download the movie while watching"
want('watching a film downloads nothing',not jobs(),[j['title'] for j in jobs()])
# 74: the question of "Pick for me" lay over the film
go({"to":"pick"},3); go({"to":"play","id":FILM,"over":True},5); want('a film over "Pick for me": only the film',moves() and light(box(pic(),0,560,384,700))<3); back(2.5); back(2.5)

# 73: "The bunch of torrent selection is gone again!"
go({"to":"show","type":"movie","id":"zzm1","name":"A film"},6); down(450,1.5); ws=words(); t=' '.join(x[0] for x in ws)
want('all the sources with their qualities to choose from',all(k in t for k in('4K','1080p','720p')) and t.count('Made Up')>=3,t.count('Made Up')); shot('his-sources'); back(2.5)
# 11/16/41: "movie from sources crashes"
go({"to":"show","type":"movie","id":"zzm9","name":"Driftwood"},6); tap(103,367,.2); t0=time.time(); ok=False
while time.time()-t0<15:
    s=st()
    if s['open'] and not s['loading'] and s['pos']>0: ok=True; break
want('a film from a source starts',ok and moves(),f'{time.time()-t0:.1f} s'); back(3)
# 71: "the download start up is slow as shit, 15-20 seconds"
t0=time.time(); tap(252,367,0); first=0
while time.time()-t0<20 and not first:
    if any(j['size']>0 and j['progress']>0 for j in jobs()) or any(j['title']=='Driftwood' and j['status']=='done' for j in api('/api/jobs')): first=time.time()-t0
    time.sleep(.1)
want('a download starts at once',0<first<4,f'{first:.1f} s'); back(2.5)

# 11: "YouTube is slow to play", 24: login question
V=lambda i:{"kind":"video","id":f"vid0000000{i}","title":f"Garden video {i}","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
t0=time.time(); go({"to":"video","video":V(1)},1.2); ok=False
while time.time()-t0<15:
    s=st()
    if s['yt'] and not s['loading'] and s['pos']>0: ok=True; break
want('a YouTube video starts',ok and moves(0,50,384,250),f'{time.time()-t0:.1f} s'); want('no question to sign in',not find('Sign in'))
# 38: "audio option of the video needs a way back"
back(2.5); go({"to":"now"},3); s=st(); want('small and big again',s['page'] and s['yt'] and moves(0,50,384,250),s['title'])
# 81: "it's playing the movie whilst showing the youtube page"
go({"to":"play","id":FILM,"over":True},6); s=st(); want('a film over YouTube: nothing of YouTube left',s['open'] and not s['yt'] and not s['page'] and not s['watch'] and moves(),{k:s[k] for k in('yt','page','small','watch')})
back(2.5); s=st(); want('and closed: nothing comes back',not s['open'] and not s['small'])
# 42/43: a video played as sound isn't in Music
tab('music',3); want('no videos under Music',not find('Garden video')); shot('his-music')
want('still running, nothing broken',alive() and not log('panic|broke'),log('panic|broke')[:2])
print(f'{n} looked at, {len(bad)} wrong',bad); print('ALL GOOD' if not bad else 'NOT GOOD')
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True)

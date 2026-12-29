# The tabs and the apps in them: panels to choose from, one app opens straight away, ticking them in Settings
from ui import *
P=[]; bad=[]
def s(n): shot('hb'+n); P.append(f'/tmp/s/hb{n}.png'); return re.sub(r'[\s|]+',' ',' '.join(w[0] for w in words('hb'+n)))
def want(w,ok,more=''): print('ok  ' if ok else 'BAD ',w,'' if ok else more,flush=True); (ok or bad.append(w))
def opened(): return [l.split()[1] for l in log('^opens ')]
def has(t,*x): return all(a.lower() in t.lower() for a in x)
# (the message at the bottom, on its own: small letters on a light card)
def said(): sh('import -window root -crop 1440x360+0+2480 +repage -colorspace Gray -resize 70% /tmp/s/_m.png'); return ' '.join(sh('tesseract /tmp/s/_m.png - --psm 6 2>/dev/null').split())
APPS='/tmp/apps'
def apps(*l): open(APPS,'w').write(''.join('\t'.join(a)+'\n' for a in l))
for n,c in (('a','#5b3fd6'),('b','#c0392b')): os.makedirs('/tmp/ic',exist_ok=True); subprocess.run(['convert','-size','192x192','xc:none','-fill',c,'-draw','roundrectangle 0,0 191,191 50,50','-fill','white','-draw','circle 96,96 96,50',f'/tmp/ic/{n}.png'])
LI,AE=('limusic','Limusic'),('aeri','Aeri'); ST=('com.stremio.one','Stremio','','/tmp/ic/a.png'); SI=('stremio','Stremio'); TU=('com.example.tunes','Tunes','music','/tmp/ic/b.png'); RA=('com.example.b','Radio','music',''); BO=('com.example.books','Bookish','','/tmp/ic/b.png'); A2=('app.other','Aeri','music','')
apps(LI,AE,SI,ST,TU,RA,BO,A2)
sh("rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); up('/tmp/mky',wait=15,LUMEN_APPS=APPS,LUMEN_HOME=''); back(2.2)
if not alive(): up('/tmp/mky',wait=15,LUMEN_APPS=APPS,LUMEN_HOME='')
t=s('start'); want('opens with both',has(t,'YouTube Music','Aeri',"own",'Go on'),t[:300])
tap(100,250,2); want('the big one opens Limusic',opened()==['limusic'],opened()); time.sleep(1.5)
tt('Aeri',2); want('the pill opens Aeri',opened()[1:]==['aeri'],opened()); time.sleep(1.5); s('pill'); tap(100,250,2.5); want('and it stays chosen',opened()[2:]==['aeri'],opened())
time.sleep(2); tap(262,308,3); t=s('own'); want("Lumen's own music",has(t,'Songs','Playlists','Albums'),t[:300])
bar('youtube',2.5); t=s('panels'); want('the button goes back to the panels',has(t,'YouTube Music','Limusic'),t[:300]); tap(100,560,4); t=s('yt'); want('YouTube',has(t,'Subscriptions') and 'Limusic' not in t,t[:300])
back(4); t=s('back'); want('Back: the panels',has(t,'YouTube Music','Limusic'),t[:300])
bar('watch',3); t=s('watch'); want('Watch has three',has(t,'Movies and shows','Stremio','Nuvio','add-ons, account','Not on your phone yet') and 'its own app' not in t,t[:300])
n=len(opened()); tap(100,390,2.5); want('Stremio opens',opened()[n:]==['stremio'],opened()); tap(100,640,1.6); t=said()+s('get'); want('one that is not there: says so',has(t,'Nuvio','on your phone yet'),t[:300]); time.sleep(3)
tap(100,200,4); t=s('film'); want("Lumen's own movies",has(t,'Continue watching'),t[:300]); down(400,1); bar('watch',2); t=s('top'); want('first to the top',has(t,'Continue watching') and 'Stremio' not in t,t[:300]); bar('watch',2.5); t=s('w2'); want('then the panels',has(t,'Stremio'),t[:300]); back(2.5); t=s('home'); want('Back: YouTube',has(t,'YouTube Music'),t[:200])
bar('read',4); t=s('read'); want('one app: straight away',has(t,'Manga','Novels'),t[:300])
hold(48,780,1.0,2.5); t=s('held'); want('holding shows them all',has(t,'Limusic','Aeri','Choose the apps'),t[:300]); tt('YouTube Music',.1,need=False); back(2)
go({"to":"settings","page":"apps"},3); t=s('set'); want('the page',has(t,'Apps in the tabs','Tick as many','Limusic','Aeri'),t[:400]); w=find('Limusic'); tap(345,w[2]+8,2); w=find('Aeri'); tap(345,w[2]+8,2); t=s('set2'); back(2); bar('youtube',3); t=s('one-music'); want('only Lumen\'s own left: no pills','Limusic' not in t and 'Aeri' not in t and has(t,'YouTube Music'),t[:300]); tap(100,250,3); t=s('own2'); want('opens it',has(t,'Playlists'),t[:200])
go({"to":"settings","page":"apps"},3); w=find("Lumen's own music"); tap(345,w[2]+8,2); back(2); bar('youtube',4); t=s('yt-only'); want('only YouTube left: opens it',has(t,'Subscriptions'),t[:300]); hold(48,780,1.0,2); t=s('held1'); want('holding still leads to the choice',has(t,'Choose the apps'),t[:300]); back(2)
go({"to":"settings","page":"apps"},3); tt('Another app on your phone',3); t=s('list'); want('the list of the phone',has(t,'Bookish','Radio','Tunes'),t[:300]); tt('Tunes',3); t=s('added'); want('added',has(t,'Tunes'),t[:400]); back(2); bar('youtube',3); t=s('tunes'); want('one music app and YouTube',has(t,'Tunes','On your phone','YouTube') and 'YouTube Music' not in t,t[:300]); tap(100,250,2.5); want('opens it',opened()[-1]=='com.example.tunes',opened()[-3:])
up('/tmp/mky',wait=12,LUMEN_APPS=APPS,LUMEN_HOME=''); t=s('again'); want('the choice is kept','Limusic' not in t,t[:300])
# a choice from before, for the Music button
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); f='/tmp/mky/app-settings.json'
try: o=json.load(open(f))
except Exception: o={}
o['music_app']={'id':'aeri','name':'Aeri'}; o['hub']={'read':['own-read','com.example.books'],'watch':['com.stremio.one']}; o['hub_more']={'read':[{'id':'com.example.books','name':'Bookish','music':False}],'youtube':[{'id':'app.other','name':'Aeri','music':True}]}; json.dump(o,open(f,'w'))
up('/tmp/mky',wait=15,LUMEN_APPS=APPS,LUMEN_HOME=''); back(2); 
if not alive(): up('/tmp/mky',wait=15,LUMEN_APPS=APPS,LUMEN_HOME='')
s('old'); n=len(opened()); tap(100,250,2.5); want('Aeri, as before',opened()[n:]==['aeri'],opened()); bar('watch',2.5); want('one app from the phone: opens it',opened()[-1]=='com.stremio.one',opened()); t=s('stay'); want('and Lumen stays where it was',has(t,'YouTube Music'),t[:200]); bar('read',3); t=s('books'); want('two for reading',has(t,'Manga and books','Bookish'),t[:300]); tap(100,600,2.5); want('opens the other',opened()[-1]=='com.example.books',opened())
apps(LI,AE,ST); tap(100,600,1.6); t=said()+s('gone'); want('gone from the phone: says so',has(t,'any more'),t[:300])
# version 125 had Stremio's own app only; without it on the phone it's the one in Lumen
back(2); back(2); apps(LI,AE,SI); bar('watch',2.5); want('Stremio from version 125: the one in Lumen',opened()[-1]=='stremio',opened()[-3:])
apps(TU); up('/tmp/mky',wait=12,LUMEN_APPS=APPS,LUMEN_HOME=''); t=s('none'); want('without Limusic and Aeri in it',has(t,'YouTube') and 'Limusic' not in t,t[:300])
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','8x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png'])

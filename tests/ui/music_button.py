# the Music button opens Limusic, Aeri, another app, or Lumen's own music; holding it shows them all
from ui import *
import json as J
P=[]; bad=[]
def s(n): shot('mb'+n); P.append(f'/tmp/s/mb{n}.png'); return re.sub(r'[\s|]+',' ',texts('mb'+n))
def want(w,ok,more=''): print('ok  ' if ok else 'BAD ',w,'' if ok else more,flush=True); (ok or bad.append(w))
def opened(): return len(log('^opens '))
APPS='/tmp/apps'; open(APPS,'w').write('limusic\tLimusic\naeri\tAeri\ncom.example.tunes\tTunes\ncom.example.b\tRadio\napp.other\tAeri\n')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); up('/tmp/mky',wait=15,LUMEN_APPS=APPS); tap(300,30,.5); back(2.2); back(4)
t=s('start'); want('Lumen opens with YouTube','Music Home' not in t and 'Listen again' not in t,t[:200])
MUSIC=(38,780); tap(*MUSIC,1.5); want('Music opens Limusic',log('^opens limusic')!=[],log('opens')); t=s('tapped'); want('and Lumen stays where it was','Listen again' not in t,t[:200])
hold(*MUSIC,1.0,2.5); t=s('held'); want('holding it shows all three',all(x in t for x in('Limusic','Aeri',"Lumen's own music",'What a tap opens')) and 'Tunes' not in t,t[:300])
tt('Aeri',1.5); want('Aeri opens from there',log('^opens aeri')!=[],log('opens'))
hold(*MUSIC,1.0,2.5); tt('What a tap opens',2.5); t=s('to-set'); want('to the setting from there','The Music button opens' in t,t[:200]); back(2)
hold(*MUSIC,1.0,2.5); tt("Lumen's own music",3); t=s('own1'); want("and Lumen's own music",'Listen again' in t or 'Albums' in t,t[:300])
n=opened(); tap(*MUSIC,1.5); want('from there a tap opens Limusic',opened()==n+1 and 'limusic' in log('^opens ')[-1])
back(2); t=s('back'); want('Back goes to YouTube, not out','Listen again' not in t and alive(),t[:200])
go({"to":"settings","page":"music"},2.5); t=s('set'); want('the setting','The Music button opens' in t and 'Limusic' in t,t[:400])
w=find('The Music button opens'); tap(340,w[2]+20,1.5); t=s('choose'); want('to choose from','Aeri (its own app)' in t and 'Tunes' in t and 'Radio' in t and "Lumen's own music" in t,t[:400]); tt('Tunes',2.5); s('chosen'); back(2)
tap(*MUSIC,1.5); want('another app',log('^opens com.example.tunes')!=[],log('opens'))
open(APPS,'w').write('limusic\tLimusic\naeri\tAeri\n'); tap(*MUSIC,2); t=s('gone'); want('that app was removed: says so',"on your phone any more" in t,t[:300]); n=opened(); time.sleep(5); tap(*MUSIC,1.5); want('and it is Limusic again',opened()==n+1)
go({"to":"settings","page":"music"},2.5); w=find('The Music button opens'); tap(340,w[2]+20,1.5); s('menu'); w=[x for x in words('mbmenu') if x[0].strip().endswith('Limusic') and len(x[0].strip())<11 and x[1]<200 and x[2]>250]; tap(100,min(w,key=lambda x:x[2])[2]-48,2.5); back(2); tap(*MUSIC,2.5); t=s('own'); want("Lumen's own, as chosen",'Listen again' in t or 'Albums' in t,t[:300])
hold(*MUSIC,1.0,2.5); t=s('held2'); want('and holding it still shows the others','Limusic' in t and 'Aeri' in t,t[:200]); back(2)
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','6x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png'])

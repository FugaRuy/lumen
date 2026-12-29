# the YouTube account: signing in, two of them, one that ran out (once is a hiccup, twice is signed out), and back again
from ui import *
import sqlite3
sh("pkill -x lumen-preview; rm -rf /tmp/mky /tmp/signin; cp -r /tmp/shb /tmp/mky; rm -f /tmp/mky/yt-accounts.json /tmp/ytm/out"); P=[]; bad=[]
p='/tmp/mky/app-settings.json'; j=json.load(open(p)); [j.pop(k,None) for k in ('yt_no_ask','yt_ask_after','yt_apart')]; json.dump(j,open(p,'w'))
def s(n): shot('a'+n); P.append(f'/tmp/s/a{n}.png'); return texts('a'+n)
def want(what,ok,got=''): print('ok  ' if ok else 'BAD ',what,'' if ok else str(got)[:300],flush=True); (not ok) and bad.append(what)
def jar(n): open('/tmp/signin','w').write(f'LOGIN_INFO={n}; SAPISID=sap{n}; __Secure-3PAPISID=t{n}; SIDCC=x')
def who(): 
    a=json.load(open('/tmp/mky/yt-accounts.json')); n={x['id']:x['name']+('!' if x['ended'] else '') for x in a['list']}; return n.get(a['youtube'],'-'),n.get(a['music'],'-'),len(a['list'])
up('/tmp/mky',wait=15,LUMEN_SIGNIN='/tmp/signin',LUMEN_HOME=''); t=s('first'); want('nothing is asked on the panels','Sign in' not in t,t); tap(100,560,4); t=s('ask'); want('asks to sign in','Sign in to YouTube' in t,t)
jar('one'); tt('Not now',1); go({"to":"sign-in","open":True},4); t=s('in'); want('signed in for both',who()==('Ruy Test','Ruy Test',1),who())
# once: a hiccup
open('/tmp/ytm/out','w').write('one 1'); tab('music',2); tab('youtube',4); want('one "not signed in" is a hiccup',who()[0]=='Ruy Test',who())
# a second one, for YouTube only
tap(359,71,2); s('sheet'); jar('two'); tt('Add another account',5); t=s('two'); want('the second one is for YouTube only',who()==('Second Person','Ruy Test',2),who())
back(1.5)
# the first one runs out while you're on Music
tab('youtube',1.5); open('/tmp/ytm/out','w').write('one 99'); tab('music',2); api('/api/ytm/account'); api('/api/ytm/home'); time.sleep(5); t=s('out'); want('signed out: Lumen says so','YouTube signed you out' in t,t); want('... and by whom','Ruy Test' in t.replace('\n',' '),t)
print(who())
open('/tmp/ytm/out','w').write('one 0'); jar('one'); 
tt('Sign in again',5); t=s('back'); want('back where it was, the other one untouched',who()==('Second Person','Ruy Test',2),who())
# YouTube's one runs out, "Not now", then the sheet
open('/tmp/ytm/out','w').write('two 99'); tab('youtube',3); api('/api/ytm/account'); time.sleep(3); tt('Subscriptions',4); t=s('out2'); print('   ',t[:260]); tt('Not now',1.5); s('subs'); tt('History',3); s('hist'); tap(359,71,2); t=s('sheet2'); want('the sheet says it','Tap to sign in again' in t,t)
back(1.5); go({"to":"settings","page":"accounts"},2.5); t=s('set'); want('Settings says it','Signed out by YouTube' in t,t); back(1.5)
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); sh('rm -f /tmp/ytm/out'); subprocess.run(['montage',*P,'-tile','6x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

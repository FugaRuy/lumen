# "Not when the battery is low": below 15 % downloads wait and say why; with more, or when that's off, they go on
import os, sys, json, subprocess, time
os.environ['CAT_FILE']='/tmp/big/a.mkv'
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True); time.sleep(.5)
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); P=[]; bad=[]
def s(n): shot('bat'+n); P.append(f'/tmp/s/bat{n}.png'); return texts('bat'+n)
def bat(n): open('/tmp/battery','w').write(str(n))
def jobs(): return [(j['title'],j['status'],j['stage']) for j in api('/api/jobs') if j['status'] in ('running','queued','paused')]
def want(w,ok,more=''): print('ok  ' if ok else 'BAD ',w,more,flush=True); (ok or bad.append(w))
def put(**k): st=api('/api/settings'); st=st.get('settings',st); st.update(k); api('/api/settings',st)
bat(60); up('/tmp/mky',wait=15,LUMEN_BATTERY='/tmp/battery'); tap(300,30,.5); back(2.2); back(4)
put(rate_limit='200K',night_only=False,wifi_only=False,spare_battery=True)
go({"to":"show","type":"movie","id":"zzm9","name":"Driftwood"},6); tap(252,367,3.5); j=jobs(); want('60 %: it runs',j and j[0][1]=='running',j)
bat(9); go({"to":"downloads"},2.5); time.sleep(70); j=jobs(); t=s('low'); want('9 %: it waits',j and j[0][1]!='running',j); want('and says why','charg' in t,t[:300])
bat(40); time.sleep(70); j=jobs(); s('more'); want('40 %: it goes on',j and j[0][1]=='running',j)
bat(9); time.sleep(70); put(spare_battery=False); time.sleep(8); j=jobs(); want('switched off: it goes on at 9 % too',j and j[0][1]=='running',j)
subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad)
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True)

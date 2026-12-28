# mobile data: a film you download yourself says how big it is and can wait for Wi-Fi; what waits says so; the size in Downloads
import os, sys, json, subprocess, time
os.environ['CAT_FILE']='/tmp/big/a.mkv'
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True); time.sleep(.5)
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; touch /tmp/metered"); P=[]; bad=[]
def s(n): shot('m'+n); P.append(f'/tmp/s/m{n}.png')
def jobs(): return [(j['title'],j['status'],j['size'],j['stage']) for j in api('/api/jobs') if j['status'] in ('running','queued','paused')]
up('/tmp/mky',wait=15,LUMEN_METERED='/tmp/metered'); tap(300,30,.5); back(2.2); back(4)
st=api('/api/settings'); st=st.get('settings',st); st.update(rate_limit='1M',night_only=False,wifi_only=False); print(str(api('/api/settings',st))[:80])
go({"to":"show","type":"movie","id":"zzm9","name":"Driftwood"},6); tap(252,367,3.5); s('said'); print(jobs())
go({"to":"downloads"},2.5); s('dl')
tt('Wait for Wi-Fi') ; time.sleep(3); s('waits'); print(jobs())
j=jobs(); 
if not j or j[0][1]!='queued': bad.append('it should wait for Wi-Fi')
os.remove('/tmp/metered'); time.sleep(5); s('wifi'); print(jobs())
if not jobs() or jobs()[0][1]!='running': bad.append('it should go on with Wi-Fi')
subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke')[:3]); print('BAD' if bad else 'OK',bad)
subprocess.run("pkill -f '[t]ests/catmock.py'",shell=True)

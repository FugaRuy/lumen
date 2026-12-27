# A YouTube video on a (pretend) TV: Back keeps it going, the next one starts there with its page closed, the bar opens the page again,
# and when the TV is gone it goes on here. MOCK_SPEED and MOCK_LONG make the TV's clock run faster and the video end.
import os
os.environ.update(MOCK_SPEED='6', MOCK_LONG='120')
from ui import *
TV = 'tests/cast_[m]ock'
sh(f'pkill -f "{TV}"; pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
subprocess.Popen(['setsid', 'python3', 'tests/cast_mock.py'], cwd='/home/claude/lumen', stdout=open('/tmp/w/castm.log', 'w'), stderr=subprocess.STDOUT); time.sleep(1)
p = '/tmp/mky/app-settings.json'; j = json.load(open(p)) if os.path.exists(p) else {}; j['casting'] = True; json.dump(j, open(p, 'w'))
ENV.update(LUMEN_CAST_HERE='1', LUMEN_CAST_MDNS='9853', LUMEN_CAST_SSDP='9819')
bad = []
def want(ok, what): print('ok ' if ok else 'BAD', what); ok or bad.append(what)
def seen(name, *w): shot(name); t = texts(name); return all(x in t for k in w for x in k.split() if len(x) > 2)
up('/tmp/mky', wait=9); tap(300, 300, .5); back(); back()
go({"to": "video", "video": {"kind": "video", "id": "vid00000001", "title": "Garden video 1", "channel": "Slow Garden", "channel_id": "UCabc", "thumb": "", "duration": 600}}, 7)
go({"to": "panel", "page": "cast"}, 3)
for _ in range(8):
    if seen('c0', 'Living'): break
    time.sleep(1)
tt('Living room'); time.sleep(4)
want(seen('ca', 'On Living room', 'Comments'), 'on the TV, with its page')
back(2); want(seen('cb', 'Garden video 1', 'Subscriptions'), 'Back: it goes on in the bar')
time.sleep(18); want(seen('cc', 'Subscriptions', 'On Living room') and not seen('cc', 'Garden'), 'the next one started there')
tap(192, 712, 4); want(seen('cd', 'On Living room', 'Comments'), 'the bar opens its page again')
sh(f'pkill -f "{TV}"'); time.sleep(20); want(seen('ce', 'Comments') and not seen('ce', 'Living'), 'the TV is gone: it goes on here')
want(alive() and not log('panic|broke'), 'no crash')
print('ALL GOOD' if not bad else f'{len(bad)} BAD'); sys.exit(bool(bad))

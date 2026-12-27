# The private space with what's new: nothing of it may show on a TV, in a file name, a notification, or in the normal Lumen.
import os
os.environ.update(MOCK_TITLES='1')
from ui import *
import urllib.request, sqlite3
sh("pkill -f 'tests/cast_[m]ock'; pkill -x lumen-preview; rm -rf /tmp/mky /tmp/mky-private; cp -r /tmp/shb /tmp/mky")
subprocess.Popen(['setsid', 'python3', 'tests/cast_mock.py'], cwd='/home/claude/lumen', stdout=open('/tmp/w/castm.log', 'w'), stderr=subprocess.STDOUT)
ENV.update(LUMEN_CAST_HERE='1', LUMEN_CAST_MDNS='9853', LUMEN_CAST_SSDP='9819', LUMEN_YT_API='http://127.0.0.1:9978', LUMEN_SPOTIFY='http://127.0.0.1:9978') if 0 else ENV.update(LUMEN_CAST_HERE='1', LUMEN_CAST_MDNS='9853', LUMEN_CAST_SSDP='9819')
KX = {'1': (96, 457), '2': (192, 457), '3': (288, 457), '4': (96, 543), '5': (192, 543), '6': (288, 543), '7': (96, 629), '8': (192, 629), '9': (288, 629), '0': (192, 715), 'ok': (288, 715)}
def code(c):
    for k in c: tap(*KX[k], .15)
    tap(*KX['ok'], 1.5)
P = []
def s(n): shot('pv' + n); P.append('/tmp/s/pv' + n + '.png')
def call(p, b=None):
    r = urllib.request.Request('http://127.0.0.1:8686' + p, data=None if b is None else json.dumps(b).encode(), headers={'content-type': 'application/json'})
    try: return json.loads(urllib.request.urlopen(r, timeout=60).read() or b'null')
    except Exception as e: return {'err': str(e)}
up('/tmp/mky', wait=10); tap(300, 300, .5); back(); back()
go({"to": "private"}, 2.5); s('0'); code('1234'); s('1'); code('1234'); time.sleep(16); tap(300, 300, .5); back(); back(); s('2')
print('here', call('/api/info').get('data', '')); print('songs there', len(call('/api/items?section=music')) if isinstance(call('/api/items?section=music'), list) else '')
call('/api/settings', {**call('/api/settings')}); go({"to": "settings", "page": "playback"}, 2); down(500, 1); print(tt('Cast to')); s('3'); back(1.6)
go({"to": "settings", "page": "find"}, 2); typ('private'); time.sleep(1); s('4'); back(1.6)
print(str(call('/api/read/add', {'section': 'novel', 'url': 'http://127.0.0.1:9985/fic/lamp', 'download': False}))[:80])
V = {"kind": "video", "id": "vid00000005", "title": "Secret garden", "channel": "Slow Garden", "channel_id": "UCabc", "thumb": "", "duration": 600}
go({"to": "video", "video": V}, 6); back(2); s('5'); go({"to": "away"}, 2); s('6'); go({"to": "back"}, 2.5); s('7')
go({"to": "now"}, 2); go({"to": "panel", "page": "cast"}, 6); tt('Living room'); time.sleep(5); s('8'); print(sh('grep shows /tmp/w/castm.log'))
back(2); s('9')
print(alive(), log('panic|broke'), [l for l in log('ecret|arden')][:5])
c = sqlite3.connect('/tmp/mky/library.db'); print('in the normal one:', c.execute("select count(*) from items where title like '%Secret%' or url like '%vid00000005%' or url like '%fic/lamp%'").fetchone())
subprocess.run(['montage', *P, '-tile', '5x', '-geometry', '330x+4+4', '-background', 'gray', '/tmp/s/z.png']); sh("pkill -f 'tests/cast_[m]ock'")

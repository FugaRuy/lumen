#!/usr/bin/env python3
"""Asks the process that runs Mihon's sources (android/sources) its questions, on a test phone, without the rest of
Lumen. Usage: sources-test.py Lumen.apk testsource.apk [other .apk sources that only have to load]"""
import json, struct, subprocess, sys, time
PKG, DIR, CODE = 'io.github.fugaruy.lumenapp', '/data/data/io.github.fugaruy.lumenapp', 'io.github.fugaruy.lumen'
app, test, *others = sys.argv[1:]
def adb(*a, ok=True):
    r = subprocess.run(['adb', *a], capture_output=True, text=True, timeout=300)
    if ok and r.returncode: sys.exit(f'FAIL: adb {" ".join(a)}: {r.stdout}{r.stderr}')
    return r.stdout.strip()
def log(): print(adb('logcat', '-d', '-s', 'Lumen:*', 'AndroidRuntime:E', ok=False)[-9000:])
adb('root'); time.sleep(3); adb('wait-for-device')
adb('install', '-r', '-g', app)
uid = adb('shell', f'stat -c %u {DIR}')
adb('shell', f'mkdir -p {DIR}/files/exts')
def put(f, n):
    adb('push', f, '/data/local/tmp/x.apk'); to = f'{DIR}/files/exts/{n}.ext'
    adb('shell', f'cp /data/local/tmp/x.apk {to} && chown -R {uid}:{uid} {DIR}/files && restorecon -R {DIR}/files'); return to
paths = {'test': put(test, 'test')} | {f'other{i}': put(f, f'other{i}') for i, f in enumerate(others)}
adb('logcat', '-c')
# (Lumen itself binds the service; here nothing is on the screen, so Android has to be told it's fine)
adb('shell', f'cmd deviceidle whitelist +{PKG}'); time.sleep(1)
print(adb('shell', f'am startservice -n {PKG}/{CODE}.sources.SourcesService'))
time.sleep(3); print(adb('shell', f'ls -laZ {DIR}/cache/; id; getenforce; nc --help 2>&1 | head -20', ok=False))
def ask(**q):
    # As root on the phone itself: Android doesn't let adb's own forwarding reach an app's socket.
    b = json.dumps(q).encode(); s = subprocess.Popen(['adb', 'shell', '-T', f'nc -U {DIR}/cache/sources.sock'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    s.stdin.write(struct.pack('>I', len(b)) + b); s.stdin.flush()
    def get(n):
        o = s.stdout.read(n)
        if len(o) < n: s.kill(); raise EOFError(f'hung up at {len(o)} of {n}: {s.stderr.read()[:300]}')
        return o
    j = json.loads(get(struct.unpack('>I', get(4))[0])); pic = get(struct.unpack('>I', get(4))[0]); s.stdin.close(); s.wait(20)
    return (j, pic) if q['op'] == 'image' else j
for i in range(40):
    try: print('hello:', ask(op='hello')); break
    except Exception as e: err = e; time.sleep(1)
else: log(); sys.exit(f'FAIL: no answer: {err}')
def check(name, good, what=''):
    print('PASS:' if good else 'FAIL:', name, '' if good else what)
    if not good: log(); sys.exit(1)
def t(**q):
    a = ask(path=paths['test'], code=3, **q)
    if 'error' in (a[0] if isinstance(a, tuple) else a): check(q['op'], False, a)
    return a
i = ask(op='read', path=paths['test']); print(i); check('read the file', i['pkg'].endswith('paperlantern') and i['fits'] and i['code'] == 3 and len(i['keys'][0]) == 64, i)
src = {s['name']: s for s in t(op='sources')['sources']}; print(src); check('two sources', set(src) == {'Paper Lantern', 'Old Lantern'} and src['Paper Lantern']['settings'] and src['Paper Lantern']['latest'], src)
P, O = src['Paper Lantern']['id'], src['Old Lantern']['id']
# ---- the closed box
def procs(): return [l.split() for l in adb('shell', 'ps -A -o USER,PID,NAME').splitlines() if PKG in l]
print(procs()); mine = next(u for u, _, n in procs() if n.endswith(':sources')); boxes = [u for u, _, n in procs() if ':box' in n]
check('the source runs as a user of its own, without rights', len(boxes) == 1 and boxes[0] != mine and '_i' in boxes[0], procs())
a = ask(op='browse', path=paths['test'], code=3, id=P, mode='popular', page=1); print(a); check('an address at home is refused', 'home network' in a.get('error', ''), a)
t(op='pref', id=P, key='address', value='http://10.0.2.2:9981')
r = [x['title'] for x in t(op='browse', id=P, mode='search', q='look around', page=1)['items']]; print('\n'.join(r))
nos = [x for x in r if not x.startswith(('internet', 'no such site'))]
check(f'none of its {len(nos)} ways out work', len(nos) > 15 and all(': no' in x for x in nos), [x for x in nos if ': no' not in x])
check('through Lumen it reaches the internet, with a secure connection', any(x.startswith('internet: 200') and x.endswith('true') for x in r), r)
check('a site that does not exist', any(x == 'no such site: UnknownHostException' for x in r), r)
l = t(op='browse', id=P, mode='popular', page=1); check('popular', len(l['items']) == 24 and l['next'] and l['items'][0]['title'] == 'The Quiet Harbour', l)
check('next page', t(op='browse', id=P, mode='popular', page=2)['items'][0] != l['items'][0]); check('latest', t(op='browse', id=P, mode='latest', page=1)['items'][0]['title'] == 'The Lost River')
fs = t(op='filters', id=P)['filters']; print(json.dumps(fs)); by = {f['name']: f for f in fs}
check('filters', [f['type'] for f in fs] == ['header', 'select', 'text', 'check', 'line', 'group', 'sort'], fs)
by['Status']['state'] = 2; by['Tags']['items'][3]['state'] = 1; by['Tags']['items'][0]['state'] = 2; by['Order'].update(state=0, up=False)
r = t(op='browse', id=P, mode='search', q='er', page=1, filters=fs); ti = [x['title'] for x in r['items']]; print(ti); check('search with filters', ti and ti == sorted(ti, reverse=True) and len(ti) < 24, r)
m = l['items'][0]; d = t(op='manga', id=P, url=m['url'], title=m['title'], cover=m['cover'], details=True, list=True); print(json.dumps(d)[:700])
c = d['chapters']; check('details and chapters', d['manga']['author'] == 'Mina Hart' and d['manga']['status'] == 1 and 'seen' in d['manga']['memo'] and len(c) == 12 and c[0]['name'] == 'Chapter 1' and c[0]['number'] == 1 and c[0]['scanlator'] == 'Lantern Team', d)
p = t(op='pages', id=P, **c[0])['pages']; check('pages', len(p) == 6 and p[0]['url'].endswith('/page/quiet-harbour/c1/1'), p)
j, b = t(op='image', id=P, index=0, **p[0]); check('a page, put right by the source', b[:8] == b'\x89PNG\r\n\x1a\n' and len(b) > 1000, (j, b[:20]))
j, b = t(op='image', id=P, cover=m['cover']); check('a cover', b[:4] == b'\x89PNG', (j, b[:40]))
print(t(op='address', id=P, manga=dict(url=m['url']))); print(t(op='address', id=P, chapter=c[0]))
s = t(op='prefs', id=P)['prefs']; print(json.dumps(s)); k = {x['key']: x for x in s}; check("the source's settings", k['big']['type'] == 'switch' and k['quality']['sub'] == 'Normal' and k['pass']['type'] == 'secret', s)
s = {x['key']: x for x in t(op='pref', id=P, key='big', value=True)['prefs']}; check('switch', s['big']['value'] is True and s['big']['sub'] == 'On', s)
s = {x['key']: x for x in t(op='pref', id=P, key='quality', value='h')['prefs']}; check('choice', s['quality']['value'] == 'h' and s['quality']['sub'] == 'High', s)
check('refused by the source', 'error' in ask(op='pref', path=paths['test'], code=3, id=P, key='pass', value='abc'))
t(op='pref', id=P, key='pass', value='lantern-secret'); s = json.dumps(t(op='prefs', id=P)); check('a password stays there', 'lantern-secret' not in s, s)
a = ask(op='browse', path=paths['test'], code=3, id=O, mode='popular', page=1); print(a); check('a site that wants to see a person', a.get('check', '').endswith('/old/list?page=1'), a)
# You pass the check yourself, on the site's own page; after that the source works.
import re
def shot(n):
    subprocess.run(f"mkdir -p dist/shots; adb exec-out screencap -p > dist/shots/{n}.png; echo SHOT-BEGIN {n} $(base64 -w0 dist/shots/{n}.png) SHOT-END", shell=True)
adb('shell', f"am start -n {PKG}/{CODE}.sources.SiteCheck --es url '{a['check']}'")
at = None
for i in range(30):
    time.sleep(2); x = subprocess.run(['adb', 'exec-out', 'uiautomator', 'dump', '/dev/tty'], capture_output=True, text=True).stdout
    b = re.search(r'text="I am"[^>]*bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', x)
    if b: at = [int(v) for v in b.groups()]; break
shot('check')
check("the site's page is shown", at, x[-1500:])
adb('shell', f'input tap {(at[0] + at[2]) // 2} {(at[1] + at[3]) // 2}'); time.sleep(5); shot('checked')
a = ask(op='browse', path=paths['test'], code=3, id=O, mode='popular', page=1); check('the source works after the check', len(a.get('items', [])) == 12, a)
check('and its page closed by itself', 'SiteCheck' not in adb('shell', 'dumpsys activity activities | grep -i resumed'), adb('shell', 'dumpsys activity activities | grep -i resumed'))
o = a['items'][0]; d = t(op='manga', id=O, url=o['url'], title=o['title'], details=True, list=True); check('an old-style source', d['manga']['title'] == 'Old book' and [c['name'] for c in d['chapters']] == ['Chapter 1', 'Chapter 2'], d)
p = t(op='pages', id=O, **d['chapters'][0])['pages']; j, b = t(op='image', id=O, index=0, **p[0]); check('its pages', len(p) == 3 and b[:4] == b'\x89PNG', (p, j))
h = ask(op='hosts', pkg='eu.kanade.tachiyomi.extension.en.paperlantern')['hosts']; print('went to:', h); check('where it went is written down', set(h) >= {'10.0.2.2', 'example.com'} and '127.0.0.1' not in h, h)
# Its box stops in the middle of things: the next question opens a new one. Then the gate itself stops: what was kept is still there.
adb('shell', 'kill -9 ' + next(p for _, p, n in procs() if ':box' in n)); time.sleep(2)
check('after its box stopped, it goes on', len(t(op='browse', id=P, mode='popular', page=1)['items']) == 24)
adb('shell', 'kill -9 ' + next(p for _, p, n in procs() if n.endswith(':sources'))); time.sleep(3)
adb('shell', f'am startservice -n {PKG}/{CODE}.sources.SourcesService'); time.sleep(3)
s = {x['key']: x for x in t(op='prefs', id=P)['prefs']}; check('its settings are still there', s["quality"]["value"] == "h" and s["pass"]["has"] and s["address"]["type"] == "text" and s['address']['value'] == 'http://10.0.2.2:9981', s)
check('and the check you passed', len(t(op='browse', id=O, mode='popular', page=1).get('items', [])) == 12)
t(op='forget', id=P, url='http://10.0.2.2:9981/old/'); a = ask(op='browse', path=paths['test'], code=3, id=O, mode='popular', page=1); check('until you make it forget', 'check' in a, a)
a = ask(op='manga', path=paths['test'], code=3, id=P, url='/m/not-there', details=True, list=True); check('a plain message', '404' in a.get('error', ''), a)
for n, path in paths.items():
    if n == 'test': continue
    i = ask(op='read', path=path); print(i); a = ask(op='sources', path=path, code=i.get('code', 0)); print(a)
    check(f"{i.get('name')} {i.get('version')}", a.get('sources'), a)
    for x in a['sources'][:3]:
        for op in ('filters', 'prefs'): r = ask(op=op, path=path, code=i['code'], id=x['id']); print(op, json.dumps(r)[:900])
print(procs()); check('each file has a box of its own', len({u for u, _, n in procs() if ':box' in n}) == len(paths), procs())
adb('shell', f'touch {DIR}/files/boxes/gone.pkg.json'); ask(op='clean', pkgs=[i['pkg'] for i in (ask(op='read', path=p) for p in paths.values())])
l = adb('shell', f'ls {DIR}/files/boxes'); print(l); check('what a removed source kept goes', 'gone.pkg' not in l and 'paperlantern' in l, l)
log(); print('ALL GOOD')

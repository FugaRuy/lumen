#!/usr/bin/env python3
"""Part of android/emulator-test.sh: sources made for Mihon in the whole app. Pastes a store's link, installs the made-up
source (android/testsource) from it, browses, filters, opens a manga, reads a page, saves a chapter. Then a PDF."""
import json, os, subprocess, sys, time, urllib.error, urllib.request
B, SITE, PKG = 'http://127.0.0.1:8686', 'http://10.0.2.2:9981', 'io.github.fugaruy.lumenapp'

def raw(path, body=None, method=None):
    r = urllib.request.Request(B + path, data=None if body is None else json.dumps(body).encode(), headers={'content-type': 'application/json'}, method=method or ('GET' if body is None else 'POST'))
    try: return urllib.request.urlopen(r, timeout=120).read()
    except urllib.error.HTTPError as e: sys.exit(f'FAIL: {path}: {e.code} {e.read().decode()[:400]}')
def call(*a): return json.loads(raw(*a))
def ok(t): print('PASS:', t, flush=True)
def adb(*a): return subprocess.run(['adb', *a], capture_output=True, timeout=90).stdout.decode(errors='replace')
def need(c, t):
    if not c: sys.exit('FAIL: ' + t)
def picture(b): return b[:3] == b'\xff\xd8\xff' or b[:8] == b'\x89PNG\r\n\x1a\n' or b[8:12] == b'WEBP'

found = call('/api/connect/look', {'url': SITE + '/store/index.min.json'})
need(found['kind'] == 'store', f'the link is seen as {found}')
store = call('/api/connect/add', {'found': found})['store']
ok(f"a store added by its link: {found['name']}")
t = time.time()
r = call('/api/ext/install', {'store': store, 'pkg': 'eu.kanade.tachiyomi.extension.en.paperlantern'})
src = [s for s in call('/api/manga/sources')['sources'] if s['name'] == 'Paper Lantern']
need(len(src) == 1, 'the installed source is listed')
sid = src[0]['id']
ok(f"a source installed from it ({time.time() - t:.1f} s): {r.get('name')} {r.get('version')}")
# The made-up site is on the computer next to the test phone: for a phone that's "at home", and a source may only go there
# when you typed the address in its settings.
try: urllib.request.urlopen(urllib.request.Request(B + f'/api/manga/src/{sid}/browse', data=b'{"mode":"popular","page":1}', headers={'content-type': 'application/json'}), timeout=120); sys.exit('FAIL: the source went into the home network by itself')
except urllib.error.HTTPError as e: why = e.read().decode(); need('home network' in why, f'refused for another reason: {why[:300]}')
ok('a source can\'t go into the home network by itself')
call(f'/api/ext/src/{sid}/prefs', {'key': 'address', 'value': SITE})
t = time.time()
page = call(f'/api/manga/src/{sid}/browse', {'mode': 'popular', 'page': 1})
cards = page.get('items') or page.get('results') or page.get('cards')
need(cards and len(cards) > 5, f'browsing gives titles ({str(page)[:200]})')
need(picture(raw(cards[0]['cover'])), 'a cover')
ok(f'browsing it: {len(cards)} titles, with covers ({time.time() - t:.1f} s)')
m = call('/api/manga/open', {'src': sid, 'url': cards[0]['url'], 'title': cards[0]['title'], 'cover': cards[0]['cover']})
mid = m['id']
call(f'/api/manga/m/{mid}/refresh', {})
info = call(f'/api/manga/m/{mid}')
ch = info['chapters']
need(len(ch) > 3, 'its chapters')
need(picture(raw(f'/api/manga/cover/{mid}')), 'the cover on its own page')
pages = call(f"/api/manga/chapter/{ch[-1]['id']}/pages")['pages']
b = raw(pages[0])
need(picture(b), 'a page')
ok(f"“{info['title']}”: {len(ch)} chapters; a page of {ch[-1]['title']} is {len(b) // 1024} KB")
call('/api/manga/chapters', {'action': 'download', 'ids': [ch[-1]['id']]})
for _ in range(60):
    it = next(c for c in call(f'/api/manga/m/{mid}')['chapters'] if c['id'] == ch[-1]['id'])
    if it['status'] in ('done', 'error'): break
    time.sleep(1)
need(it['status'] == 'done', f'the chapter is saved ({it})')
ok('a chapter saved on the phone')
print('MANGA', mid, flush=True)

# A PDF of two pages, drawn by Android.
objs = [b'<</Type/Catalog/Pages 2 0 R>>', b'<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>'] + [b'<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 450]/Resources<</Font<</F 7 0 R>>>>/Contents %d 0 R>>' % n for n in (5, 6)]
for n in (1, 2):
    s = b'0.8 0.9 0.8 rg 20 20 260 410 re f 0 g BT /F 24 Tf 60 300 Td (Page %d of a PDF) Tj ET' % n
    objs.append(b'<</Length %d>>stream\n%s\nendstream' % (len(s), s))
objs.append(b'<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>')
out, at = b'%PDF-1.4\n', []
for i, o in enumerate(objs): at.append(len(out)); out += b'%d 0 obj%s endobj\n' % (i + 1, o)
x = len(out); out += b'xref\n0 %d\n0000000000 65535 f \n' % (len(objs) + 1) + b''.join(b'%010d 00000 n \n' % a for a in at) + b'trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF' % (len(objs) + 1, x)
open('/tmp/Two pages.pdf', 'wb').write(out)
d = f'/sdcard/Android/media/{PKG}/Lumen/pdf-test'
adb('shell', 'mkdir', '-p', d); adb('push', '/tmp/Two pages.pdf', f'{d}/')
call('/api/read/import', {'section': 'book', 'folder': d.replace('/sdcard', '/storage/emulated/0')})
items = call('/api/items?limit=200&section=*')
items = items if isinstance(items, list) else items['items']
pdf = [i for i in items if i['file'].endswith('.pdf')]
need(pdf, 'the PDF is in the library')
v = call(f"/api/read/item/{pdf[0]['id']}/info")
need(v['type'] == 'images' and len(v['pages']) == 2, f'the PDF has pages ({str(v)[:200]})')
b = raw(f"/api/read/item/{pdf[0]['id']}/page/1")
need(b[:3] == b'\xff\xd8\xff' and len(b) > 5000, 'a page of the PDF')
open('/tmp/pdf-page.jpg', 'wb').write(b)
ok(f'a PDF opens as pages ({len(b) // 1024} KB each)')
print('PDF', pdf[0]['id'], flush=True)

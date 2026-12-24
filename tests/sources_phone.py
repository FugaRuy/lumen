#!/usr/bin/env python3
"""For looking at Lumen's screens on a PC: pretends to be the phone's process that runs sources made for Mihon
(android/sources), with the two sources of tests/sources_mock.py. Usage: sources_phone.py <socket>, and start
lumen-preview with LUMEN_SOURCES_SOCKET=<socket>. An "apk" is a piece of JSON here (see make_apk)."""
import html, json, os, re, socket, struct, sys, threading, urllib.parse, urllib.request
SITE = 'http://127.0.0.1:9981'
P, O = '8393609713659003295', '7231276778634897868'
def make_apk(path, key, code=3):
    json.dump(dict(pkg='eu.kanade.tachiyomi.extension.en.paperlantern', name='Paper Lantern', version=f'1.6.{code}', code=code, lib='1.6', fits=True, why='', adult=0, keys=[key],
        sources=[dict(id=P, name='Paper Lantern', lang='en', base='http://10.0.2.2:9981', home=SITE, latest=True, settings=True), dict(id=O, name='Old Lantern', lang='ja', base='http://10.0.2.2:9981/old', home=SITE, latest=False, settings=False)]), open(path, 'w'))
PREFS = [dict(key='#0', type='header', title='Covers', sub=''), dict(key='big', type='switch', title='Big covers', sub='Off', value=False, on=True),
    dict(key='quality', type='one', title='Picture quality', sub='Normal', options=['Normal', 'High'], values=['n', 'h'], value='n', on=True),
    dict(key='skip', type='many', title='Leave out', sub='', options=['Adventure', 'Comedy', 'Night', 'Rain'], values=['a', 'c', 'n', 'r'], value=['c'], on=True),
    dict(key='pass', type='secret', title='Library card', sub='Not set', value='', has=False, on=True)]
def filters():
    return [dict(type='header', name='Filters work together with the search'), dict(type='select', name='Status', options=['Any', 'Ongoing', 'Completed'], state=0), dict(type='text', name='Author', state=''), dict(type='check', name='Only finished', state=False), dict(type='line', name=''),
        dict(type='group', name='Tags', items=[dict(type='tri', name=n, state=0) for n in ('Adventure', 'Comedy', 'Night', 'Rain')]), dict(type='sort', name='Order', options=['Title', 'Date'], state=0, up=True)]
def get(u, **h):
    r = urllib.request.urlopen(urllib.request.Request(u, headers={'Referer': 'http://10.0.2.2:9981/', **h}), timeout=20); return r.read(), r.headers
def answer(q):
    op, i = q['op'], q.get('id')
    if op == 'read': return json.load(open(q['path'])), b''
    if op == 'sources': return dict(sources=json.load(open(q['path']))['sources']), b''
    if op == 'filters': return dict(filters=filters()), b''
    if op == 'prefs': return dict(prefs=PREFS), b''
    if op == 'pref':
        p = next(p for p in PREFS if p['key'] == q['key'])
        if p['type'] == 'secret': p['has'], p['sub'] = bool(q['value']), 'Saved'
        else: p['value'] = q['value']; p['sub'] = ('On' if q['value'] else 'Off') if p['type'] == 'switch' else p['sub']
        return dict(prefs=PREFS), b''
    if op == 'browse' and i == O and not os.path.exists('/tmp/lantern-checked'): return dict(error="10.0.2.2 wants to check that you're a person", check=SITE + '/old/list'), b''
    if op == 'browse':
        a = [('page', q.get('page', 1)), ('q', q.get('q', ''))] + ([('sort', q['mode'])] if q['mode'] != 'search' else [])
        for f in q.get('filters') or []:
            if f['type'] == 'select' and f['state']: a.append(('status', f['options'][f['state']]))
            if f['type'] == 'check' and f['state']: a.append(('finished', 1))
            if f['type'] == 'group': a += [('with' if g['state'] == 1 else 'without', g['name']) for g in f['items'] if g['state']]
            if f['type'] == 'sort' and f['state'] >= 0: a.append(('order', f"{f['options'][f['state']]}-{str(f['up']).lower()}"))
        l = json.loads(get(SITE + '/api/list?' + urllib.parse.urlencode(a))[0])
        return dict(next=l['more'], items=[dict(url='/m/' + e['slug'], title=e['title'], cover=SITE + e['cover'], memo='') for e in l['items']]), b''
    if op == 'manga':
        t = get(SITE + q['url'])[0].decode(); one = lambda r: (re.findall(r, t) or [''])[0]
        ch = [dict(url=u, name=n, number=float(k), date=int(d), scanlator='Lantern Team', memo=json.dumps(dict(key=y))) for u, k, d, y, n in re.findall(r'<a href="([^"]+)" data-n="(\d+)" data-t="(\d+)" data-key="(\w+)">([^<]+)', t)]
        return dict(manga=dict(title=one('<h1>([^<]+)'), author=one('class=by>([^<]+)'), artist='', about=one('class=about>([^<]+)'), genres=re.findall('class=tag>([^<]+)', t), status=1, cover=q.get('cover', ''), memo=''), chapters=ch[::-1]), b''
    if op == 'pages': return dict(pages=[dict(url=u, image='') for u in re.findall('data-url="([^"]+)"', get(SITE + q['url'] + '?key=' + json.loads(q['memo'])['key'])[0].decode())]), b''
    if op == 'image':
        b, h = get(q['cover'] if q.get('cover') else SITE + get(SITE + q['url'])[0].decode().strip())
        return dict(type='image/png'), bytes(x ^ 0x5A for x in b) if h.get('X-Mixed') else b
    if op == 'address': return dict(url=SITE + (q.get('manga') or {}).get('url', '')), b''
    if op in ('forget', 'cookies'): return dict(cookies='', ua=''), b''
    if op == 'hosts': return dict(hosts=['10.0.2.2', 'covers.example.org']), b''
    if op == 'clean': return {}, b''
    return dict(error='Unknown question: ' + op), b''
def talk(c):
    def need(n):
        o = b''
        while len(o) < n:
            x = c.recv(n - len(o))
            if not x: raise EOFError
            o += x
        return o
    try:
        q = json.loads(need(struct.unpack('>I', need(4))[0]))
        try: j, b = answer(q)
        except Exception as e: j, b = dict(error=str(e)), b''
        j = json.dumps(j).encode(); c.sendall(struct.pack('>I', len(j)) + j + struct.pack('>I', len(b)) + b)
    except EOFError: pass
    finally: c.close()
if __name__ == '__main__':
    if len(sys.argv) > 2: make_apk(sys.argv[2], sys.argv[3], int(sys.argv[4]) if len(sys.argv) > 4 else 3); sys.exit()
    try: os.remove(sys.argv[1])
    except FileNotFoundError: pass
    s = socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen(64)
    while True: threading.Thread(target=talk, args=(s.accept()[0],), daemon=True).start()

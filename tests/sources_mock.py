#!/usr/bin/env python3
"""A made-up manga site ("Paper Lantern"), and a store with the test source for it (android/testsource).
Usage: sources_mock.py [apk [signing key SHA-256]]. Everything it's asked for goes to /tmp/sources-mock.log."""
import gzip, io, json, struct, sys, time, urllib.parse, zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
APK, KEY = (sys.argv[1:] + ['', ''])[:2]
PKG = 'eu.kanade.tachiyomi.extension.en.paperlantern'
W1 = 'Quiet Paper Hidden Blue Last Little Northern Borrowed Second Lost'.split()
W2 = 'Harbour Lantern Garden Winter Letter Orchard Compass Teahouse Signal River'.split()
TAGS = ['Adventure', 'Comedy', 'Night', 'Rain']
BOOKS = [dict(slug=f'{a}-{b}'.lower(), title=f'The {a} {b}', tags=[TAGS[(i + j) % 4], TAGS[(i * j) % 4]], status='Completed' if (i + j) % 3 == 0 else 'Ongoing') for i, a in enumerate(W1) for j, b in enumerate(W2)]

def png(w, h, seed):
    """A picture of its own for everything: a hill and a moon."""
    import math
    r = (seed * 2654435761) & 0xffffffff
    top, low = [60 + (r >> s) % 150 for s in (0, 5, 10)], [20 + (r >> s) % 90 for s in (3, 8, 13)]
    mx, my, mr = w * (0.25 + (r % 50) / 100), h * 0.3, w * 0.13
    rows = bytearray()
    for y in range(h):
        rows.append(0); t = y / h
        c = bytes(int(top[k] * (1 - t) + low[k] * t) for k in range(3))
        line = bytearray(c * w)
        d = mr * mr - (y - my) ** 2
        if d > 0:
            a, b = int(max(0, mx - math.sqrt(d))), int(min(w, mx + math.sqrt(d))); line[a * 3:b * 3] = bytes((250, 236, 200)) * (b - a)
        if y > h * 0.62:
            for x in range(0, w, 4):
                if y > h * (0.72 + 0.09 * math.sin(x / w * 6 + seed)): line[x * 3:(x + 4) * 3] = bytes(v // 2 for v in low) * 4
        rows += line[:w * 3]
    ch = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
    return b'\x89PNG\r\n\x1a\n' + ch(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + ch(b'IDAT', zlib.compress(bytes(rows), 3)) + ch(b'IEND', b'')

# a store's list in the new form (index.pb), written by hand: field number, kind, value
def vint(n):
    o = b''
    while True:
        b = n & 127; n >>= 7
        o += bytes([b | (128 if n else 0)])
        if not n: return o
def f(n, v):
    if isinstance(v, int): return vint(n << 3) + vint(v)
    if isinstance(v, str): v = v.encode()
    return vint(n << 3 | 2) + vint(len(v)) + v
SOURCES = [(int.from_bytes(__import__('hashlib').md5(f'{n.lower()}/{l}/1'.encode()).digest()[:8], 'big') & 0x7fffffffffffffff, n, l) for n, l in (('Paper Lantern', 'en'), ('Old Lantern', 'ja'))]
def store_pb(base):
    src = b''.join(f(8, f(1, i) + f(2, n) + f(3, l) + f(4, 'http://10.0.2.2:9981')) for i, n, l in SOURCES)
    ext = f(1, 'Paper Lantern') + f(2, PKG) + f(3, f(1, base + '/apk/paperlantern.apk') + f(2, base + '/icon/' + PKG + '.png')) + f(4, '1.6') + f(5, 3) + f(6, '1.6.3') + f(7, 1) + src
    old = f(1, 'Dusty Shelf') + f(2, 'eu.kanade.tachiyomi.extension.en.dusty') + f(3, f(1, base + '/apk/dusty.apk') + f(2, '')) + f(4, '1.4') + f(5, 9) + f(6, '1.4.9') + f(7, 1) + f(8, f(1, 77) + f(2, 'Dusty Shelf') + f(3, 'en'))
    adult = f(1, 'Midnight Shelf') + f(2, 'eu.kanade.tachiyomi.extension.fr.midnight') + f(3, f(1, base + '/apk/midnight.apk') + f(2, '')) + f(4, '1.6') + f(5, 2) + f(6, '1.6.2') + f(7, 3) + f(8, f(1, 78) + f(2, 'Midnight Shelf') + f(3, 'fr'))
    return gzip.compress(f(1, 'Lantern Store') + f(2, 'LANTERN') + f(3, KEY) + f(4, f(1, 'https://example.org')) + f(101, f(1, ext) + f(1, old) + f(1, adult)))

class H(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(s, *a): pass
    def out(s, b, t='text/html; charset=utf-8', code=200, **h):
        if isinstance(b, str): b = b.encode()
        s.send_response(code); s.send_header('Content-Type', t); s.send_header('Content-Length', str(len(b)))
        for k, v in h.items(): s.send_header(k.replace('_', '-'), v)
        s.end_headers()
        if s.command != 'HEAD': s.wfile.write(b)
    def do_GET(s):
        u = urllib.parse.urlparse(s.path); q = urllib.parse.parse_qs(u.query); p = u.path; one = lambda k, d='': q.get(k, [d])[0]
        with open('/tmp/sources-mock.log', 'a') as l: l.write(f"{s.path} | referer {s.headers.get('referer')} | ua {s.headers.get('user-agent')} | cookie {s.headers.get('cookie')}\n")
        base = 'http://' + s.headers.get('host', '10.0.2.2:9981')
        # ---- the stores
        if p == '/store/index.min.json':
            return s.out(json.dumps([dict(name='Tachiyomi: Paper Lantern', pkg=PKG, apk='paperlantern.apk', lang='all', code=3, version='1.6.3', nsfw=0, sources=[dict(id=str(i), name=n, lang=l, baseUrl='http://10.0.2.2:9981') for i, n, l in SOURCES])]), 'application/json')
        if p == '/store/repo.json': return s.out(json.dumps(dict(meta=dict(name='Lantern Store', shortName='LANTERN', website='https://example.org', signingKeyFingerprint=KEY))), 'application/json')
        if p in ('/store/index.pb', '/new/index.pb'): return s.out(store_pb(base + '/store'), 'application/octet-stream')
        if p == '/new/repo.json': return s.out(json.dumps(dict(index_v2=base + '/new/index.pb', meta=dict(name='x', website='', signingKeyFingerprint=''))), 'application/json')
        if p == '/bad/index.min.json': return s.out(json.dumps([dict(name='Tachiyomi: Paper Lantern', pkg=PKG, apk='../../store/apk/paperlantern.apk', lang='en', code=3, version='1.6.3', nsfw=0, sources=[])]), 'application/json')
        if p == '/bad/repo.json': return s.out(json.dumps(dict(meta=dict(name='Somebody Else', shortName='ELSE', website='', signingKeyFingerprint='ab' * 32))), 'application/json')
        if p.endswith('/apk/paperlantern.apk') and APK: return s.out(open(APK, 'rb').read(), 'application/vnd.android.package-archive')
        if '/icon/' in p: return s.out(png(96, 96, 7), 'image/png')
        # ---- the old site wants to see a person first (nothing real: a button that sets the cookie)
        if p.startswith('/old') and 'cf_clearance=' not in (s.headers.get('cookie') or ''):
            return s.out('<title>Just a moment...</title><body style="font:24px sans-serif;text-align:center;padding-top:80px"><p>Are you a person?</p><button id=b style="font-size:28px;padding:24px 48px" onclick="document.cookie=\'cf_clearance=ok; path=/\';location.reload()">I am</button>', code=403, Server='cloudflare', cf_mitigated='challenge')
        if p == '/old/list': return s.out(''.join(f'<a class=m href="/old/m/{b["slug"]}" data-cover="{base}/cover/{b["slug"]}.png">{b["title"]}</a>' for b in BOOKS[40:52] if one('q').lower() in b['title'].lower()))
        if p.startswith('/old/m/') and '/c' not in p[7:]: return s.out('<h1>Old book</h1><div class=chapters>' + ''.join(f'<a href="{p}/c{n}">Chapter {n}</a>' for n in (2, 1)) + '</div>')
        if p.startswith('/old/m/'): return s.out(''.join(f'<img class=p src="/pic/old-{n}.png">' for n in range(3)))
        # ---- the new site
        if p == '/api/list':
            l = BOOKS[::-1] if one('sort') == 'latest' else BOOKS
            if one('q'): l = [b for b in l if one('q').lower() in b['title'].lower()]
            if one('status', 'Any') != 'Any': l = [b for b in l if b['status'] == one('status')]
            if one('finished'): l = [b for b in l if b['status'] == 'Completed']
            for t in q.get('with', []): l = [b for b in l if t in b['tags']]
            for t in q.get('without', []): l = [b for b in l if t not in b['tags']]
            if one('order').startswith('Title-'): l = sorted(l, key=lambda b: b['title'], reverse=one('order').endswith('false'))
            n = int(one('page', '1')); part = l[(n - 1) * 24:n * 24]
            return s.out(json.dumps(dict(items=[dict(slug=b['slug'], title=b['title'], cover=f"/cover/{b['slug']}.png") for b in part], more=len(l) > n * 24)), 'application/json')
        seg = [x for x in p.split('/') if x]
        if len(seg) == 2 and seg[0] == 'm':
            b = next((b for b in BOOKS if b['slug'] == seg[1]), None)
            if not b: return s.out('gone', code=404)
            now = int(time.time())
            return s.out(f'<h1>{b["title"]}</h1><div class=by>Mina Hart</div><p class=about>A story about {b["title"].lower()}, told in small pictures.</p>' + ''.join(f'<i class=tag>{t}</i>' for t in b['tags'])
                         + '<div class=chapters>' + ''.join(f'<a href="/m/{b["slug"]}/c{n}" data-n="{n}" data-t="{now - (13 - n) * 604800}" data-key="k{n}">Chapter {n}</a>' for n in range(12, 0, -1)) + '</div>')
        if len(seg) == 3 and seg[0] == 'm':
            if one('key') != 'k' + seg[2][1:]: return s.out('no key', code=403)
            return s.out(''.join(f'<div class=page data-url="/page/{seg[1]}/{seg[2]}/{n}"></div>' for n in range(1, 7)))
        if seg[:1] == ['page']: return s.out(f'/pic/{seg[1]}-{seg[2]}-{seg[3]}.png\n', 'text/plain')
        if seg[:1] in (['cover'], ['pic']):
            if seg[0] == 'cover' and 'Referer' not in s.headers or seg[0] == 'pic' and 'old-' not in p and not (s.headers.get('Referer') or '').startswith('http://10.0.2.2:9981'): return s.out('no hotlinks', code=403)
            d = png(300, 440, zlib.crc32(p.encode())) if seg[0] == 'cover' else png(800, 1200, zlib.crc32(p.encode()))
            if seg[0] == 'pic' and 'old-' not in p: return s.out(bytes(x ^ 0x5A for x in d), 'image/png', X_Mixed='1')
            return s.out(d, 'image/png')
        s.out('not here', code=404)
    do_HEAD = do_GET
if __name__ == '__main__': ThreadingHTTPServer(('0.0.0.0', 9981), H).serve_forever()

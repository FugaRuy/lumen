# A pretend Chromecast and a pretend TV (DLNA) on this computer, for tests/cast_e2e.py. They look for real into what they're given
# (ffprobe reads the address), refuse what such a device wouldn't play, and keep a clock.
import http.server, json, os, socket, socketserver, ssl, struct, subprocess, sys, threading, time, urllib.request, html, re
HERE = '127.0.0.1'
LOG = []
def log(*a): LOG.append(' '.join(str(x) for x in a)); print(*a, flush=True)

def look(url, head=None):
    h = dict(head or {})
    r = subprocess.run(['ffprobe', '-v', 'error', '-print_format', 'json', '-show_format', '-show_streams', '-analyzeduration', '3M', '-probesize', '3M', url], capture_output=True, text=True, timeout=60)
    try: j = json.loads(r.stdout or '{}')
    except Exception: j = {}
    s = {x['codec_type']: x for x in reversed(j.get('streams', []))}
    return j.get('format', {}), s

class Deck:
    """What plays, with a clock."""
    def __init__(s): s.state = 'none'; s.at = 0.0; s.since = 0; s.dur = 0; s.fast = float(os.environ.get('MOCK_SPEED', '1'))
    def pos(s): return min(s.at + ((time.time() - s.since) * s.fast if s.state == 'on' else 0), s.dur or 1e9)
    def set(s, state, at=None): p = s.pos() if at is None else at; s.at, s.since, s.state = p, time.time(), state

# ---------------------------------------------------------------- Chromecast
def pack(src, dst, ns, text):
    def n(x):
        o = b''
        while x > 127: o += bytes([x & 127 | 128]); x >>= 7
        return o + bytes([x])
    m = b'\x08\x00'
    for f, s in ((2, src), (3, dst), (4, ns)): b = s.encode(); m += bytes([f << 3 | 2]) + n(len(b)) + b
    b = text.encode(); m += b'\x28\x00' + bytes([6 << 3 | 2]) + n(len(b)) + b
    return struct.pack('>I', len(m)) + m
def unpack(b):
    i = 0; o = {}
    def n():
        nonlocal i; v = s = 0
        while True:
            x = b[i]; i += 1; v |= (x & 127) << s; s += 7
            if x < 128: return v
    while i < len(b):
        k = n()
        if k & 7 == 0: o[k >> 3] = n()
        else: l = n(); o[k >> 3] = b[i:i + l].decode(); i += l
    return o

class Chromecast:
    def __init__(s, port, hevc): s.deck, s.app, s.media, s.id, s.volume, s.lines, s.hevc, s.given = Deck(), False, None, 0, 0.4, [], hevc, None; s.port = port
    def serve(s):
        crt = f'/tmp/lumen-cast-mock-{s.port}'; os.makedirs(crt, exist_ok=True)   # (its own: two devices start at the same time)
        if not os.path.exists(crt + '/k.pem'): subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', crt + '/k.pem', '-out', crt + '/c.pem', '-days', '3', '-subj', '/CN=mock'], check=True, capture_output=True)
        c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(crt + '/c.pem', crt + '/k.pem')
        c.minimum_version = c.maximum_version = ssl.TLSVersion.TLSv1_2
        l = socket.create_server((HERE, s.port))
        while True:
            k, _ = l.accept()
            try: k = c.wrap_socket(k, server_side=True)
            except Exception as e: log('cast: no tls', e); continue
            threading.Thread(target=s.line, args=(k,), daemon=True).start()
    def line(s, k):
        s.lines.append(k)
        def rd(n):
            b = b''
            while len(b) < n:
                x = k.recv(n - len(b))
                if not x: raise EOFError
                b += x
            return b
        try:
            while True:
                m = unpack(rd(struct.unpack('>I', rd(4))[0]))
                s.heard(k, m[2], m[3], m[4], json.loads(m[6]))
        except Exception as e:
            if not isinstance(e, (EOFError, OSError)): log('cast: broke', repr(e))
        if k in s.lines: s.lines.remove(k)
    def say(s, k, src, ns, v, dst='sender-lumen'):
        try: k.sendall(pack(src, dst, ns, json.dumps(v)))
        except OSError: pass
    def receiver(s, n=0): return {'type': 'RECEIVER_STATUS', 'requestId': n, 'status': {'volume': {'level': s.volume, 'muted': False}, **({'applications': [{'appId': 'CC1AD845', 'transportId': 'web-1', 'sessionId': 'sess-1', 'displayName': 'Default Media Receiver'}]} if s.app else {})}}
    def status(s, n=0, reason=None):
        d = s.deck; st = {'on': 'PLAYING', 'paused': 'PAUSED', 'loading': 'BUFFERING'}.get(d.state, 'IDLE')
        if not s.media: return {'type': 'MEDIA_STATUS', 'requestId': n, 'status': []}
        x = {'mediaSessionId': s.id, 'playerState': st, 'currentTime': d.pos(), 'playbackRate': 1, 'supportedMediaCommands': 15}
        if st == 'IDLE': x['idleReason'] = reason or {'ended': 'FINISHED', 'broken': 'ERROR'}.get(d.state, 'CANCELLED')
        if d.dur: x['media'] = {'duration': d.dur}
        return {'type': 'MEDIA_STATUS', 'requestId': n, 'status': [x]}
    def heard(s, k, src, dst, ns, v):
        t, n, ns = v.get('type'), v.get('requestId', 0), ns.split('.')[-1]
        if t == 'PING': return s.say(k, dst, 'urn:x-cast:com.google.cast.tp.heartbeat', {'type': 'PONG'})
        R, M = 'urn:x-cast:com.google.cast.receiver', 'urn:x-cast:com.google.cast.media'
        if ns == 'receiver':
            if t == 'LAUNCH': time.sleep(0.4); s.app = True; log('cast: player opened')
            if t == 'STOP': s.app = False; s.media = None; s.deck.set('none', 0); log('cast: player closed')
            if t == 'SET_VOLUME': s.volume = v['volume']['level']; log('cast: volume', round(s.volume, 2))
            return s.say(k, 'receiver-0', R, s.receiver(n))
        if ns != 'media': return
        d = s.deck
        if t == 'LOAD':
            m = v['media']; s.given = m
            f, st = look(m['contentId'])
            vc, ac = st.get('video', {}).get('codec_name'), st.get('audio', {}).get('codec_name')
            ok = (vc in ('h264', 'vp8') or vc == 'hevc' and s.hevc or not vc and ac) and ac in ('aac', 'mp3', 'opus', 'flac', 'vorbis', None) and 'x-matroska' not in m['contentType'] and int(st.get('audio', {}).get('channels', 2)) <= 2
            subs = [urllib.request.urlopen(x['trackContentId']).read().decode() for x in m.get('tracks', [])]
            log('cast: load', m['contentType'], f.get('format_name'), vc, ac, 'from', round(v.get('currentTime', 0), 1), 'subs:', (subs[0].split('-->')[0].split('\n')[-1].strip() if subs else None), 'ok' if ok else 'REFUSED')
            s.id += 1; s.media = m
            if os.environ.get('MOCK_TITLES'): log('cast: shows', json.dumps(m.get('metadata')))
            if not ok: d.set('broken', 0); return s.say(k, dst, M, {'type': 'LOAD_FAILED', 'requestId': n})
            d.dur = float(m.get('duration') or os.environ.get('MOCK_LONG') or 0)  # (it only knows how long what's made on the way is when it's told)
            d.set('on', v.get('currentTime', 0)); return s.say(k, dst, M, s.status(n))
        if t == 'PAUSE': d.set('paused'); log('cast: pause')
        if t == 'PLAY': d.set('on'); log('cast: play')
        if t == 'SEEK': d.set(d.state, v['currentTime']); log('cast: seek', round(v['currentTime'], 1))
        if d.state == 'on' and d.dur and d.pos() >= d.dur - 0.01: d.set('ended')
        s.say(k, dst, M, s.status(n))
    def remote_off(s):
        s.app = False; s.media = None; s.deck.set('none', 0)
        for k in list(s.lines): s.say(k, 'receiver-0', 'urn:x-cast:com.google.cast.receiver', s.receiver(), '*')

def mdns(port, devices):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind((HERE, port))
    q = lambda x: b''.join(bytes([len(p)]) + p.encode() for p in x.split('.')) + b'\0'
    svc = '_googlecast._tcp.local'
    while True:
        b, who = s.recvfrom(2000)
        for name, model, id, p, ca in devices:
            inst = f'{model.replace(" ", "-")}-{id}.{svc}'; host = f'{id}.local'
            rr = lambda n, t, d: q(n) + struct.pack('>HHIH', t, 1, 120, len(d)) + d
            txt = b''.join(bytes([len(x.encode())]) + x.encode() for x in (f'id={id}', f'md={model}', f'fn={name}', f'ca={ca}'))
            s.sendto(b[:2] + struct.pack('>HHHHH', 0x8400, 0, 1, 0, 3) + rr(svc, 12, q(inst)) + rr(inst, 16, txt) + rr(inst, 33, struct.pack('>HHH', 0, 0, p) + q(host)) + rr(host, 1, socket.inet_aton(HERE)), who)

# ---------------------------------------------------------------- a TV
class TV:
    def __init__(s, port, sinks, name): s.port, s.sinks, s.name, s.deck, s.uri, s.meta, s.volume, s.info = port, sinks, name, Deck(), '', '', 20, None
    def ssdp(s, port):
        k = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); k.bind((HERE, port))
        while True:
            b, who = k.recvfrom(2000)
            if b'M-SEARCH' in b: k.sendto(f'HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLOCATION: http://{HERE}:{s.port}/dmr.xml\r\nST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n'.encode(), who)
    def serve(s):
        tv = s
        class H(http.server.BaseHTTPRequestHandler):
            def log_message(h, *a): pass
            def out(h, code, b): b = b.encode(); h.send_response(code); h.send_header('content-type', 'text/xml'); h.send_header('content-length', str(len(b))); h.end_headers(); h.wfile.write(b)
            def do_GET(h):
                sv = ''.join(f'<service><serviceType>urn:schemas-upnp-org:service:{x}:1</serviceType><serviceId>urn:upnp-org:serviceId:{x}</serviceId><controlURL>/{x}/control</controlURL></service>' for x in ('RenderingControl', 'ConnectionManager', 'AVTransport'))
                h.out(200, f'<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device><deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType><friendlyName>{html.escape(tv.name)}</friendlyName><modelName>MOCK55</modelName><UDN>uuid:mock-tv</UDN><serviceList>{sv}</serviceList></device></root>')
            def do_POST(h):
                b = h.rfile.read(int(h.headers['content-length'])).decode(); what = h.headers['soapaction'].strip('"').split('#')[1]
                arg = lambda k: html.unescape(m[1]) if (m := re.search(f'<{k}>(.*?)</{k}>', b, re.S)) else ''
                r = tv.do(what, arg)
                if isinstance(r, int): return h.out(500, f'<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><s:Fault><detail><UPnPError xmlns="urn:schemas-upnp-org:control-1-0"><errorCode>{r}</errorCode><errorDescription>no</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>')
                h.out(200, f'<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:{what}Response xmlns:u="x">' + ''.join(f'<{k}>{html.escape(str(v))}</{k}>' for k, v in (r or {}).items()) + f'</u:{what}Response></s:Body></s:Envelope>')
        http.server.ThreadingHTTPServer((HERE, s.port), H).serve_forever()
    def do(s, what, arg):
        d = s.deck; clock = lambda t: f'{int(t) // 3600}:{int(t) // 60 % 60:02}:{int(t) % 60:02}'
        if d.state == 'on' and d.dur and d.pos() >= d.dur - 0.01: d.set('none', d.dur); log('tv: ended')
        if what == 'GetProtocolInfo': return {'Source': '', 'Sink': s.sinks}
        if what == 'SetAVTransportURI':
            s.uri, s.meta = arg('CurrentURI'), arg('CurrentURIMetaData'); d.set('none', 0); s.info = None
            res = re.search(r'<res protocolInfo="([^"]*)"[^>]*>', s.meta)
            if not s.meta.startswith('<DIDL-Lite') or not res: return 714
            q = urllib.request.Request(s.uri, method='HEAD', headers={'getcontentFeatures.dlna.org': '1', 'getCaptionInfo.sec': '1'}); a = urllib.request.urlopen(q)
            cap = a.headers.get('CaptionInfo.sec'); sub = urllib.request.urlopen(cap).read().decode() if cap else None
            s.mime = res[1].split(':')[2]; log('tv: given', s.mime, '|', a.headers.get('contentFeatures.dlna.org', '')[:30], '| subs:', sub.split('\r\n')[1].split(' ')[0] if sub else None); return {}
        if what == 'Play':
            if d.state == 'paused': d.set('on'); log('tv: play'); return {}
            if d.state == 'on': return {}
            f, st = look(s.uri); vc, ac = st.get('video', {}).get('codec_name'), st.get('audio', {}).get('codec_name')
            ok = vc in ('h264', 'hevc', None) and ac in ('aac', 'ac3', 'eac3', 'mp3', None) and (vc or ac) and f':{s.mime}:' in s.sinks
            log('tv: play', f.get('format_name'), vc, ac, 'ok' if ok else 'REFUSED')
            if not ok: return 714
            d.dur = float(f.get('duration') or 0) if 'mpegts' not in f.get('format_name', '') else 0; d.set('on', 0); return {}
        if what == 'Pause': d.set('paused'); log('tv: pause'); return {}
        if what == 'Stop':
            if d.state != 'none': log('tv: stop')
            d.set('none', 0); return {}
        if what == 'Seek': h, m, x = arg('Target').split(':'); d.set(d.state, int(h) * 3600 + int(m) * 60 + float(x)); log('tv: seek', arg('Target')); return {}
        if what == 'GetTransportInfo': return {'CurrentTransportState': {'on': 'PLAYING', 'paused': 'PAUSED_PLAYBACK'}.get(d.state, 'STOPPED'), 'CurrentTransportStatus': 'OK', 'CurrentSpeed': 1}
        if what == 'GetPositionInfo': return {'Track': 1, 'TrackDuration': clock(d.dur), 'RelTime': clock(d.pos()), 'AbsTime': 'NOT_IMPLEMENTED'}
        if what == 'GetVolume': return {'CurrentVolume': s.volume}
        if what == 'SetVolume': s.volume = int(arg('DesiredVolume')); log('tv: volume', s.volume); return {}
        return 401

def start(mdns_port=9853, ssdp_port=9819, cast_port=9809, tv_port=9897):
    go = lambda f, *a: threading.Thread(target=f, args=a, daemon=True).start()
    c, sp = Chromecast(cast_port, hevc=False), Chromecast(cast_port + 1, hevc=False)
    t = TV(tv_port, 'http-get:*:video/mp4:*,http-get:*:video/x-mkv:*,http-get:*:video/vnd.dlna.mpeg-tts:*,http-get:*:audio/mpeg:*', 'TV & couch')
    go(c.serve); go(sp.serve); go(t.serve); go(t.ssdp, ssdp_port)
    go(mdns, mdns_port, [('Living room', 'Chromecast', 'abc1', cast_port, 4101), ('Kitchen', 'Google Home Mini', 'def2', cast_port + 1, 2052)])
    return c, sp, t
if __name__ == '__main__': start(); time.sleep(1e9)

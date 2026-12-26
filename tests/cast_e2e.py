#!/usr/bin/env python3
"""Casting, tried out from finding a device to the end of an episode, against a pretend Chromecast and a pretend TV (tests/cast_mock.py).
usage: cast_e2e.py path/to/lumen   (needs ffmpeg, ffprobe and openssl)"""
import json, os, shutil, sqlite3, subprocess, sys, time, urllib.request
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cast_mock as mock
W = '/tmp/lumen-cast-e2e'; shutil.rmtree(W, ignore_errors=True); os.makedirs(W + '/data')
B = 'http://127.0.0.1:8733'
def call(p, b=None, m=None):
    r = urllib.request.Request(B + p, method=m or ('GET' if b is None else 'POST'), data=None if b is None else json.dumps(b).encode(), headers={'content-type': 'application/json'})
    return json.load(urllib.request.urlopen(r, timeout=60))
def make(name, *a): subprocess.run(['ffmpeg', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc=size=640x360:rate=24', '-f', 'lavfi', '-i', 'sine=frequency=300', '-i', W + '/s.srt', '-t', '60', *a, f'{W}/{name}'], check=True); return f'{W}/{name}'
bad = []
def check(what, ok, more=''):
    print(('  ok   ' if ok else '  BAD  ') + what, more if not ok else '', flush=True)
    if not ok: bad.append(what)
def wait(f, secs=25):
    t = time.time(); n = None
    while time.time() - t < secs:
        n = call('/api/cast')
        if n and f(n): return n
        time.sleep(0.3)
    return n or {}
open(W + '/s.srt', 'w').write(''.join(f'{n + 1}\n00:00:{n * 5:02},000 --> 00:00:{n * 5 + 3:02},000\nLine {n}\n\n' for n in range(12)))
x264, aac = ['-c:v', 'libx264', '-preset', 'ultrafast', '-g', '48', '-pix_fmt', 'yuv420p'], ['-c:a', 'aac']
files = {
    1: make('plain.mp4', '-map', '0:v', '-map', '1:a', *x264, *aac),
    2: make('film.mkv', '-map', '0:v', '-map', '1:a', '-map', '1:a', '-map', '2:s', *x264, '-c:a:0', 'eac3', '-ac:a:0', '6', '-c:a:1', 'aac', '-metadata:s:a:0', 'language=jpn', '-metadata:s:a:1', 'language=eng', '-metadata:s:s:0', 'language=eng', '-c:s', 'srt'),
    3: make('new.mkv', '-map', '0:v', '-map', '1:a', '-c:v', 'libx265', '-x265-params', 'log-level=error', '-preset', 'ultrafast', '-pix_fmt', 'yuv420p10le', '-tag:v', 'hvc1', '-c:a', 'ac3'),
    4: make('song.mp3', '-map', '1:a', '-c:a', 'libmp3lame'),
}
env = dict(os.environ, LUMEN_HEADLESS='1', LUMEN_NO_BROWSER='1', LUMEN_DATA=W + '/data', LUMEN_PORT='8733', LUMEN_MEDIA_DIR=W + '/media', LUMEN_CAST_HERE='1', LUMEN_CAST_MDNS='9853', LUMEN_CAST_SSDP='9819')
cast, kitchen, tv = mock.start()
p = subprocess.Popen([os.path.abspath(sys.argv[1])], env=env, stdout=open(W + '/log', 'w'), stderr=subprocess.STDOUT)
try:
    for _ in range(60):
        try: call('/api/items?limit=1'); break
        except Exception: time.sleep(0.5)
    c = sqlite3.connect(W + '/data/library.db', timeout=20)
    c.execute("insert into sources(id,url,title,kind) values(1,'t:1','Paper Lanterns','title')")
    for i, f in files.items(): c.execute("insert into items(id,source_id,url,title,status,file,duration,season,episode,idx,is_audio) values(?,1,?,?,'done',?,60,1,?,?,?)", (i, f'x:{i}', os.path.basename(f), f, i, i, int(i == 4)))
    c.commit()
    pos = lambda i: c.execute('select position, watched from items where id=?', (i,)).fetchone()
    print('finding them'); l = call('/api/cast/look', {}); names = {d['name']: d for d in l['devices']}
    check('all three answer', set(names) == {'Living room', 'Kitchen', 'TV & couch'}, l); check('the speaker has no screen', names['Kitchen']['picture'] is False)
    go = lambda d, i, **k: call('/api/cast/start', {'device': names[d]['id'], 'item': i, **k})
    do = lambda w, v=None, **k: call('/api/cast/do', {'what': w, 'value': v, **k})
    last = lambda s: next((x for x in reversed(mock.LOG) if x.startswith(s)), '')

    print('Chromecast, a file it knows')
    go('Living room', 1, **{'from': 20}); n = wait(lambda n: n['playing'])
    check('plays as it is, from where you were', n.get('playing') and 19 <= n['pos'] < 26 and 'video/mp4 mov' in last('cast: load') and 'from 20' in last('cast: load'), (n, last('cast: load')))
    do('pause'); n = wait(lambda n: not n['playing'] and pos(1)[0] > 19, 5); check('pause', cast.deck.state == 'paused' and pos(1)[0] > 19, (n, pos(1)))
    do('seek', 40); time.sleep(0.6); n = call('/api/cast'); check('jump', abs(cast.deck.pos() - 40) < 1 and abs(n['pos'] - 40) < 2, n)
    do('play'); do('volume', 0.7); time.sleep(1); check('play and volume', cast.deck.state == 'on' and abs(cast.volume - 0.7) < 0.01)
    # nobody else gets it
    u = cast.given['contentId']
    try: urllib.request.urlopen(u[:-20] + 'x' * 10 + '/video.mp4'); check('a guessed address gives nothing', False)
    except urllib.error.HTTPError as e: check('a guessed address gives nothing', e.code == 404)
    do('stop'); n = wait(lambda n: n['over'], 8); check('stop', n.get('over') and not n['error'] and not cast.app, n)
    try: urllib.request.urlopen(u, timeout=3); check('its address is gone too', False)
    except Exception: check('its address is gone too', True)

    print('Chromecast, a film it does not know')
    go('Living room', 2, **{'from': 21, 'subs': ['en'], 'sound': 'ja'}); n = wait(lambda n: n['playing'], 40); x = last('cast: load')
    check('new wrapping, stereo sound, subtitles', n.get('playing') and 'h264 aac' in x and 'subs: 00:00' in x and n['sub_on'] == 'e0' and n['sound_on'] == 0, (n, x))
    check('the place is right', 18 <= n['pos'] <= 27, n['pos'])
    s = float(x.split('subs: 00:00:')[1].split(' ')[0]); at = 20 if s < 0.1 else 25  # the line at 20 s, seen from the place it starts
    check('subtitles move along', abs((at - s) - 20) < 2.1, x)
    do('sound', 1); time.sleep(1); n = wait(lambda n: n['playing'] and n['sound_on'] == 1, 25); check('the other language', n['sound_on'] == 1 and n['pos'] > 18, n)
    do('seek', 50); time.sleep(0.5); n = wait(lambda n: n['playing'], 25); check('jump in it', 47 <= n['pos'] <= 55, n['pos'])
    do('subs', ''); time.sleep(0.5); n = wait(lambda n: n['playing'], 25); check('subtitles off', 'subs: None' in last('cast: load') and n['sub_on'] == '', last('cast: load'))
    do('item', item=3); n = wait(lambda n: n['item'] == 3 and n['playing'], 60); check('another film, HEVC: refused, then made H.264', n.get('playing') and 'h264 aac' in last('cast: load') and any('hevc' in x and 'REFUSED' in x for x in mock.LOG), (n, last('cast: load')))
    cast.remote_off(); n = wait(lambda n: n['over'], 8); check('stopped with its remote', n.get('over') and not n['error'], n)

    print('the end of an episode')
    go('Living room', 1, **{'from': 52}); n = wait(lambda n: n['item'] == 2 and n['playing'], 50); check('the next one starts', n.get('item') == 2 and n['playing'], n); check('the first is watched', pos(1)[1] == 1, pos(1))
    do('stop'); wait(lambda n: n['over'], 8)

    print('something else, that is not coming')
    import socket, threading
    silent = []; mute = socket.create_server(('127.0.0.1', 8799)); threading.Thread(target=lambda: [silent.append(mute.accept()) for _ in iter(int, 1)], daemon=True).start()
    slow = call('/api/discover/take', {'title': 'Slow movie', 'meta_type': 'movie', 'meta_id': 'tt0000002', 'stream': {'kind': 'direct', 'url': 'http://127.0.0.1:8799/slow.mp4'}})['item']
    c.execute("insert into items(id,source_id,url,title,status,file,duration,season,episode,idx,is_audio) values(77,1,'x:77','Gone','done','/tmp/not-there.mp4',60,1,9,9,0)"); c.commit()
    go('Living room', 1, **{'from': 5}); wait(lambda n: n['playing'], 20); do('item', item=77); n = wait(lambda n: n['over'], 20)
    check('a file that is gone: it says so, and the TV stops', n.get('over') and n['error'] and cast.deck.state != 'on', (n, cast.deck.state))
    go('Living room', 1, **{'from': 5}); wait(lambda n: n['playing'], 20); do('item', item=slow); time.sleep(1.5); do('item', item=slow); time.sleep(0.5); do('stop'); n = wait(lambda n: n['over'], 6)
    check('stopped while the next one is being fetched', n.get('over') and not n['error'] and cast.deck.state != 'on', (n, cast.deck.state))

    print('a speaker')
    go('Kitchen', 4); n = wait(lambda n: n['playing'], 20); check('a song', n.get('playing') and not n['video'] and 'audio/mpeg' in last('cast: load'), n); do('stop'); wait(lambda n: n['over'], 8)
    go('Kitchen', 1); n = wait(lambda n: n['over'], 20); check('no film on a speaker, and it says why', 'no screen' in (n.get('error') or ''), n)

    print('a TV')
    go('TV & couch', 2, **{'from': 30, 'subs': ['en']}); n = wait(lambda n: n['playing'] and n['pos'] > 29, 40)
    check('plays Matroska as it is, with subtitles', n.get('playing') and 'matroska' in last('tv: play') and 'subs: 00:00:00' in last('tv: given') and 28 <= n['pos'] <= 40, (n, last('tv: play'), last('tv: given')))
    do('pause'); time.sleep(1); check('pause', tv.deck.state == 'paused'); do('seek', 10); time.sleep(1.2); check('jump', abs(tv.deck.pos() - 10) < 2, tv.deck.pos()); do('play'); time.sleep(1); check('play', tv.deck.state == 'on'); do('volume', 0.35); time.sleep(1); check('volume', tv.volume == 35)
    do('sound', 1); time.sleep(1); n = wait(lambda n: n['playing'] and n['sound_on'] == 1, 30); check('the other language: made on the way', n['playing'] and 'mpegts h264 aac' in last('tv: play') and 8 <= n['pos'] <= 20, (n, last('tv: play')))
    do('seek', 45); time.sleep(0.5); n = wait(lambda n: n['playing'], 25); check('jump in it', 42 <= n['pos'] <= 52, n['pos'])
    do('seek', 5); time.sleep(0.5); wait(lambda n: n['playing'], 25); time.sleep(5); tv.do('Stop', None); n = wait(lambda n: n['over'], 10); check('stopped with its remote', n.get('over') and not n['error'], n)
    time.sleep(1); left = subprocess.run(['pgrep', '-fa', 'pipe:1'], capture_output=True, text=True).stdout.strip(); check('no ffmpeg left behind', not left, left)
    time.sleep(0.5)
    print('ALL GOOD' if not bad else f'NOT GOOD: {bad}')
finally: p.terminate()
sys.exit(1 if bad else 0)

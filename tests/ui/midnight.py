# Lumen stays open while a day passes: what says "Today" and "Sunday night" follows, and another time zone too
from ui import *
def clock(x): open('/tmp/w/faketimerc','w').write(x+'\n')
# (seconds from the real clock to Sunday 27 December 2026, 23:50 in Brussels)
base=int(1798411800-time.time()); clock(f'{base:+d}')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); P=[]
def s(n): shot('t'+n); P.append(f'/tmp/s/t{n}.png')
up('/tmp/mky',wait=12,LD_PRELOAD='/usr/lib/x86_64-linux-gnu/faketime/libfaketimeMT.so.1',FAKETIME_TIMESTAMP_FILE='/tmp/w/faketimerc',FAKETIME_NO_CACHE='1',FAKETIME_DONT_FAKE_MONOTONIC='1',TZ='Europe/Brussels'); tap(300,30,.5); back(2.2); back(2.2)
def look(n):
    tab('music',2.5); s(n+'m'); go({"to":"settings","page":"news"},2); s(n+'n'); back(1.5); tab('youtube',1); tap(240,122,2); s(n+'h'); tab('music',1.5)
look('1'); go({"to":"away"},7); clock(f'{base+8*3600:+d}'); go({"to":"back"},4); s('2first'); look('2')
print(texts('t1m')[:120]); print(texts('t2first')[:120]); print(texts('t2m')[:120])
print(alive(),log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

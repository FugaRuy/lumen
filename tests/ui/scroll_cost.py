# scrolling through a huge library, and opening its pages: work per picture (ms)
from frames import *
import sqlite3
D='/tmp/huge'; c=sqlite3.connect(D+'/library.db'); one=lambda q: c.execute(q).fetchone()[0]
vid,pod,man=[one(f"select id from sources where url='{u}'") for u in ('huge:videos','huge:pod','huge:manga')]; pl=one('select max(id) from playlists'); c.close()
def opened(name,o,wait=3.5):
    p=mark(); go(o,wait); a=cost(p); print(f'   opening {name:20s} {len(a):4d} pictures, worst {max(a or [0]):6.1f}')
up(D,wait=11,LUMEN_FRAMES='1'); tap(300,300,.5); back(); back()
test('music home'); tap(160,122,2.5); test('8000 songs'); tap(243,122,2.5); test('600 playlists'); tap(335,122,2.5); test('albums'); tap(52,122,1)
tab('youtube',3); test('youtube home'); test('youtube home again')
tab('watch',3); test('watch'); 
tab('read',3); test('1500 manga'); test('1500 manga again')
opened('4000 chapters',{"to":"manga","id":man}); test('4000 chapters'); back(); back()
opened('4000 episodes',{"to":"source","id":pod}); test('4000 episodes'); back(); back()
opened('5000 videos',{"to":"source","id":vid}); test('5000 videos'); back(); back()
tab('settings',2); test('settings'); tap(311,71,2); test('typing in the search',lambda: typ('subtitles on')); back()
go({"to":"video","video":{"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}},6); test('video page',lambda: swipe(3,700,420)); back(); tab('watch',2); test('watch, small video')
print(alive(),log('panic|broke'))

# opening the big pages: the longest the screen stands still (ms)
from frames import *
import sqlite3
D='/tmp/huge'; c=sqlite3.connect(D+'/library.db'); one=lambda q: c.execute(q).fetchone()[0]
vid,pod,man=[one(f"select id from sources where url='{u}'") for u in ('huge:videos','huge:pod','huge:manga')]; c.close()
def t(name,f):
    p=mark(); f(); a=cost(p); print(f'{name:34s} {len(a):4d} pictures, worst {max(a or [0]):6.1f}, together over 8 ms: {sum(x for x in a if x>8.3):6.0f}')
up(D,wait=11,LUMEN_FRAMES='1',LUMEN_AGAIN='1'); 
t('tab Songs (8000)',lambda: tap(160,122,3)); t('Playlists (600)',lambda: tap(243,122,3)); t('Albums',lambda: tap(335,122,3)); tap(52,122,1)
t('Downloads',lambda: tap(309,71,3)); t('+ page',lambda: tap(357,71,2)); back(1.5); back(1.5)
t('tab YouTube',lambda: tab('youtube',4)); t('tab Watch',lambda: tab('watch',4)); t('tab Read (1500)',lambda: tab('read',4)); t('Books',lambda: tap(106,122,3)); tap(38,122,1)
t('manga with 4000 chapters',lambda: go({"to":"manga","id":man},4)); t('  hold a chapter',lambda: hold(190,600,.7,2)); back(1.5); t('  its order',lambda: tt('Oldest',2,need=False) or tt('Newest',2,need=False)); back(1.5); back(1.5)
t('podcast with 4000 episodes',lambda: go({"to":"source","id":pod},4)); back(1.5)
t('5000 videos',lambda: go({"to":"source","id":vid},4)); back(1.5)
t('Settings',lambda: tab('settings',3)); t('Storage',lambda: go({"to":"settings","page":"storage"},4)); back(1.5)
tab('music',1); tap(263,71,1.5); t('typing in Music search',lambda: (typ('lantern'),time.sleep(1.5))); 
print(alive(),log('panic|broke'))

# moving a title to the private space leaves nothing about it in the normal Lumen: every file there is searched for its name
from ui import *
import re
sh("pkill -x lumen-preview; rm -rf /tmp/mky /tmp/mky-private; cp -r /tmp/shb /tmp/mky; rm -f /tmp/news-shown")
KX = {'1': (96, 457), '2': (192, 457), '3': (288, 457), '4': (96, 543), 'ok': (288, 715)}
def code(c):
    for k in c: tap(*KX[k], .15)
    tap(*KX['ok'], 1.5)
P=[]
def s(n): shot('pm'+n); P.append('/tmp/s/pm'+n+'.png')
def left(name):
    r=[]
    for f in sh(f"grep -rlaiE '{name}' /tmp/mky").split('\n'):
        if f: r.append(f"{f.replace('/tmp/mky/','')} ×{sh(['grep','-oaciE',name,f]).strip()}")
    return r
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
print('before',left('Hollow Garden 33'))
go({"to":"private"},2.5); code('1234'); code('1234'); time.sleep(16); tap(300,30,.5); back(2.2); back(3); s('in')
go({"to":"settings","page":"private"},2.5); s('set'); print(tt('Go to the normal') or tt('Leave') or tt('normal Lumen')); time.sleep(16); tap(300,30,.5); back(2.2); back(3); s('out'); print(api('/api/settings').get('media_dir'))
it=[x['id'] for x in api('/api/items?source=1033&section=*&limit=9')] if isinstance(api('/api/items?source=1033&section=*&limit=9'),list) else []; print('chapters',it[:5])
go({"to":"page","id":1033},4); tap(148,303,5); s('reads'); back(2.2)   # (reads a page of it)
go({"to":"page","id":1033},4); s('page'); tap(357,63,1.8); s('menu'); print(tt('private')); time.sleep(.8); s('ask'); tt('Move',need=False) ; time.sleep(6); s('moved')
go({"to":"downloads"},3); s('dl'); go({"to":"news"},3); s('news'); time.sleep(4)
print('after ',left('Hollow Garden 33')); print('  a page of it',sh("grep -rlai 'Hollow Garden' /tmp/smedia | head -3; find /tmp/smedia -iname '*hollow garden 33*' | head"))
sh('pkill -x lumen-preview'); time.sleep(2); print('closed',left('Hollow Garden 33')); print('there ',[x for x in sh("grep -rlai 'Hollow Garden 33' /tmp/mky-private").split()])
sh('mkdir -p "/tmp/smedia/Manga & comics/Hollow Garden 33"; cp -r "/tmp/mky-private/media/Manga & comics/Hollow Garden 33/." "/tmp/smedia/Manga & comics/Hollow Garden 33/"')
up('/tmp/mky',wait=15); time.sleep(3); print('opened',left('Hollow Garden 33'))
subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); l=left('Hollow Garden 33'); print(alive(),log('panic|broke')[:3]); print('ALL GOOD' if alive() and not l else 'NOT GOOD')

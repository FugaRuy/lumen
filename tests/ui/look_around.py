# "Look around": lists of the add-ons by kind, list and genre, all the way down
from ui import *
import sqlite3
sys.path.insert(0,'/home/claude/lumen/tests'); import catmock
sh("pkill -x lumen-preview; pkill -f 'tests/[c]atmock.py'; rm -rf /tmp/mky /tmp/cat-lists; cp -r /tmp/shb /tmp/mky"); P=[]; bad=[]
c=sqlite3.connect('/tmp/mky/library.db'); c.execute('delete from addons where id in (1,2)'); c.execute('update addons set manifest=? where id=3',(json.dumps(catmock.FULL),)); c.commit(); c.close()
def s(n): shot('l'+n); P.append(f'/tmp/s/l{n}.png'); return texts('l'+n)
def want(what,ok,got=''): print('ok  ' if ok else 'BAD ',what,'' if ok else str(got)[:300],flush=True); (not ok) and bad.append(what)
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4); tab('watch',3); down(700,.6); down(700,.6); down(900,1); upw(400,1); t=s('rows'); want('the rows have an arrow','Popular' in t)
w=find('Popular movies') or find('Popular series'); tap(369,w[2],4); t=s('open'); want('it opens','Look around' in t and 'All genres' in t,t)
for i in range(9): down(3000,.35)
time.sleep(9)
for i in range(4): down(3000,.35)
time.sleep(1.5); t=s('far'); n=[int(x) for x in re.findall(r'\b(\d{2,3})\b(?! *[·.])',t)]; asked=open('/tmp/cat-lists').read(); want('goes on, also after a hiccup','skip=170' in asked or 'skip=160' in asked,asked[-400:])
tap(280,171,2); t=s('genres'); want('a list of genres','Adventure' in t and 'Which genre' in t,t); tt('Comedy',3.5); t=s('comedy'); want('by genre','(Comedy)' in t or 'Comedy' in t,t)
tt('Series',3.5); t=s('series'); want('series, the same genre','genre=Comedy' in open('/tmp/cat-lists').read().split('series')[-1],open('/tmp/cat-lists').read()[-200:])
tt('Movies',2.5); tap(100,171,2); t=s('lists'); want('the other lists','By year' in t and 'Find' not in t,t); tt('By year',3.5); t=s('year'); want('by year','2026' in t,t)
tap(70,330,4); s('film'); back(2); t=s('again'); want('back in the list','Look around' in t,t); time.sleep(2); s('tint'); hold(192,280,1.2,1.5); t=s('held'); want('holding one','Save for later' in t,t); back(1.5); back(2)
t=s('watch'); want('back to Watch','Watch' in t,t); tap(309,71,3); t=s('search'); want('genres in the search','By genre' in t,t); tt('Adventure',3.5); t=s('bysearch'); want('opens at that genre','Adventure' in t and 'Look around' in t,t); back(2); t=s('insearch'); want('back to the search','By genre' in t,t)
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png']); sh("pkill -f 'tests/[c]atmock.py'")

# "Pick for me": never the same again, what may come up, "Not for me", the one before, no internet
import sys,os,json,sqlite3,shutil,time
sys.path.insert(0,'/home/claude/lumen/tests'); import catmock
from ui import *
import ui
P=[]; bad=[]
def s(n): shot('pk'+n); P.append(f'/tmp/s/pk{n}.png'); return re.sub(r'[\s|]+',' ',texts('pk'+n))
def want(what,ok,got=''): print('ok  ' if ok else 'BAD ',what,'' if ok else str(got)[:400],flush=True); (not ok) and bad.append(what)
def pick(title,x): w=[x for x in words() if x[0].strip()==title]; w and tap(x,w[-1][2]+35,.5)
def db(q,*a):
    c=sqlite3.connect('/tmp/mky/library.db',timeout=20); r=c.execute(q,a).fetchall(); c.commit(); c.close(); return r
def landed(): return db('select key,landed from picked where kind=? and landed>0','watch')
SPIN=(192,692); AGAIN=(158,692); NOT=(54,692); SHEET=(358,70); UNDO=(310,70); SHOW=(300,692)
def cats(on): sh("pkill -f 'tests/[c]atmock.py'"); time.sleep(.5); on and mocks(); time.sleep(1)
def won(t): m=re.search(r'([A-Z][^\n]*?) (\d+)(?: \(([^)]*)\))?',t); return m.group(0) if m else ''
sh("pkill -x lumen-preview"); cats(False)
shutil.rmtree('/tmp/mky',ignore_errors=True); shutil.copytree('/tmp/shb','/tmp/mky')
db('delete from addons where id in (1,2)'); db('update addons set manifest=? where id=3',json.dumps(catmock.FULL)); db("update items set status='remote' where meta_type!='' or section=''")
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4)
go({"to":"pick"},6); t=s('open'); want('opens with what it does','some are pure' in t,t)
tap(*SPIN,6.5); t=s('first'); want('remembered',len(landed())==1,landed())
names=[]
for i in range(8): tap(*AGAIN,6.3); names.append(' '.join(x[0] for x in words() if 415<x[2]<640))
want('eight more, all others',len(landed())==9 and len(set(names))==8,(len(landed()),names))
n=db('select count(*) from picked')[0][0]; want('nothing on two wheels',n>=9*13,n)
# the one before
last=names[-1]; tap(*UNDO,2.5); t=' '.join(x[0] for x in words() if 415<x[2]<640); s('before'); want('the one before',t[:14]==names[-2][:14],(t,names[-2:]))
# not for me
tap(*AGAIN,6.5); a=dict(landed()); tap(*NOT,1.2); t=s('never'); want('says it stays away',"won't come up" in t,t); time.sleep(6); b=db('select count(*) from picked where landed>?',10**15)[0][0]; want('never again',b==1,b)
want('and spins on',len(landed())==len(a)+1,(len(a),len(landed())))
# what may come up
tap(*SHEET,1.2); t=s('sheet'); want('the sheet','What may come up' in t and 'New to you' in t and 'came by so far' in t.replace('\n',' '),t)
tt('New to you',.5); tt('Movies',.5); tt('Adventure',.5); tt('7 or more',.5); tap(*SHOW,5); t=s('limits'); want('in words under the wheel','adventure' in t.lower() and 'rated 7 or more' in t.replace('\n',' '),t)
r=api('/api/pick?kind=watch&minutes=0'); c=r['cards']; want('only those',len(c)>=6 and all(x['sub'].startswith('Movie') and float(x['sub'].split('★ ')[1])>=7 and '(Adventure)' in x['title'] and x['why']!='mine' for x in c),[(x['title'],x['sub'],x['why']) for x in c])
tap(*SPIN,6.5); s('limited'); back(2); go({"to":"pick"},5); t=s('again'); want('still so the next time','rated 7 or more' in t.replace('\n',' '),t)
# nothing fits, and how to go on
tap(*SHEET,1.2); pick('From',196); pick('Made',338); pick('Rated',326); s('chosen'); tap(*SHOW,5); t=s('none'); want('nothing fits: says so','Nothing fits' in t,t)
tap(*SPIN,5); t=s('all'); want('everything again','some are pure' in t,t)
tap(*SHEET,1.2); back(1.5); t=s('back'); want('Back closes the sheet first','Pick for me' in t and 'What may come up' not in t,t)
# start over
tap(*SHEET,1.2); tt('Start over',1); tap(*SHOW,5); n=db('select count(*) from picked')[0][0]; want('start over',n==0,n)
# the others
tap(195,123,8); tap(*SHEET,1.2); t=s('read'); want('for reading','Manga' in t and 'Books' in t and 'Rated' not in t,t); tap(192,100,1.5); tap(*SPIN,6.5); t=s('read2'); want('something to read','Manga ' in t or 'Chapter' in t or 'ook' in t,t)
tap(312,123,8); tap(*SHEET,1.2); t=s('listen'); want('for listening','New to you' in t and 'Books' not in t and 'Genre' not in t,t); tap(192,100,1.5); tap(*SPIN,6.5); t=s('listen2'); want('a song',len([k for k in db("select 1 from picked where kind='listen' and landed>0")])==1,t)
# no internet
sh('pkill -x lumen-preview'); cats(False); ui.mocks=lambda: None
up('/tmp/mky',wait=15); tap(300,30,.5); back(2.2); back(4); go({"to":"pick"},9); t=s('offline'); want('no internet: says so','internet' in t,t)
print('ALL GOOD' if not bad and alive() and not log('panic|broke') else 'NOT GOOD',bad,log('panic|broke')[:3]); subprocess.run(['montage',*P,'-tile','6x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png'])

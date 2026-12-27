# after a random run: what holds the memory, and does it go back when everything is closed?
from ui import *
def u():
    p=sh('pgrep -x lumen-preview').split()[0]; s=open(f'/proc/{p}/smaps_rollup').read(); return {k:int(re.search(k+r':\s+(\d+)',s)[1])//1024 for k in ('Rss','Anonymous','Shared_Clean','Private_Clean')}
print('now',u()); shot('mem0')
for i in range(10): go({"to":"back1"},1.6)
print('after 10 x back',u()); shot('mem1')
from collections import Counter
p=sh('pgrep -x lumen-preview').split()[0]; big=[]; cur=None
for l in open(f'/proc/{p}/smaps'):
    m=re.match(r'([0-9a-f]+-[0-9a-f]+) \S+ \S+ \S+ \S+\s*(.*)',l)
    if m: cur=m[2] or 'anon'
    elif l.startswith('Rss:'): big.append((int(l.split()[1])//1024,cur))
c=Counter()
for n,k in big: c[k]+=n
print(c.most_common(8)); print(sorted(big,reverse=True)[:12])
tab('settings',2); time.sleep(20); print('at rest',u())

# an audiobook: goes on a bit earlier after a break
from ui import *
import re
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
at=lambda n:(shot(n),re.search(r'\b(\d+):(\d\d)\b',texts(n)))[1]
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2)
go({"to":"play","id":9428},4); go({"to":"now"},2.5)
tap(192,692,1); a=at('p1'); time.sleep(5); tap(192,692,.8); b=at('p2'); tap(192,692,1); c=at('p3'); time.sleep(66); tap(192,692,.8); d=at('p4')
print([x.group() for x in (a,b,c,d)], 'after 5 s: goes on; after 66 s: 3 s earlier'); print(alive(),log('panic|broke'))

# how much work every picture takes while a list scrolls (thread time, in ms)
from ui import *
import statistics as st
def mark(): return len(open('/tmp/w/app.log',errors='ignore').read())
def cost(pos):
    t=open('/tmp/w/app.log',errors='ignore').read()[pos:]
    d=[float(x) for x in re.findall(r'frame draw ([\d.]+)',t)]; b=[float(x) for x in re.findall(r'frame between ([\d.]+)',t)]
    n=min(len(d),len(b)); a=[d[i]+b[i] for i in range(n)]
    return a
def swipe(n=3,y1=640,y2=260):
    for i in range(n): drag(192,y1,192,y2,.7,steps=14,rest=0)
def test(name,f=swipe):
    p=mark(); f(); a=cost(p)
    if not a: print(f'{name:28s} no frames'); return
    a2=sorted(a); print(f'{name:28s} {len(a):4d} frames  half {st.median(a):6.1f}  1 in 10 over {a2[int(len(a2)*.9)]:6.1f}  worst {a2[-1]:6.1f}')
if __name__=='__main__':
    up('/tmp/shb',wait=11,LUMEN_FRAMES='1'); tap(300,300,.5); back(); back()
    test('music home'); tap(160,122,2); test('songs'); tap(243,122,2); test('playlists'); tap(335,122,2); test('albums'); tap(52,122,1)
    tab('youtube',3); test('youtube home'); test('youtube home again')
    tab('watch',2); test('watch'); tap(358,369,2.5); test('see all'); back()
    tab('read',2); test('manga library'); test('manga library again'); tap(130,177,2); test('updates'); tap(210,177,2); test('history'); tap(60,177,1); tap(106,122,2); test('books'); tap(38,122,1)
    go({"to":"manga","id":1220},3); test('manga page'); back()
    go({"to":"source","id":1224},3); test('show page'); back(); back()
    tab('settings',2); test('settings')
    go({"to":"read","id":9764},4); test('book',lambda: swipe(3)); back(); back()
    go({"to":"read","id":15291},4); test('webtoon'); back(); back()
    print(alive(),log('panic|broke'))

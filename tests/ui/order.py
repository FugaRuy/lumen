from rainy import *
ids=[9202]+ids[3:15]
pid=q("select id from playlists where name='Rainy day'")[0][0]
order=lambda: [r[0] for r in q(f"select item_id from playlist_items where playlist_id={pid} order by pos")]
def pull(y0,y1,hold=0,steps=14):
    xy=lambda y:(int(S*362),int(S*y))
    a=xy(y0); xd('mousemove',*a); time.sleep(.08); xd('mousedown',1)
    for k in range(1,steps+1): b=xy(y0+(y1-y0)*k/steps); xd('mousemove',*b); time.sleep(.02)
    time.sleep(hold)
up_=lambda w=1:(xd('mouseup',1),time.sleep(w))
tab('music'); tap(256,122,1.8); down(300,1); tt('Rainy day'); time.sleep(1.5); tap(358,67,1.2); tt('Change the order'); time.sleep(1); s('1')
pull(300,640,2.5); s('2'); up_(); s('3'); print(order())
pull(400,110,2.5); s('4'); up_(); s('5'); print(order())
tap(358,67,1); s('6')
tap(80,433,3); tap(192,712,2); tap(192,769,2); s('7'); print(texts('q7')[:20])

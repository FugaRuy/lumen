from r48 import *
def pg():
    shot('_b'); t=' '.join(x[0] for x in words('_b')); m=re.findall(r'chapter\s*(\d+)\s*[^a-z]*\s*pag[e]?\s*(\d*)',t); return m[:1] or t[:60]
go({"to":"read","id":15269},5); print('start',pg())
# half way
xd('mousemove',round(330*S),round(400*S)); time.sleep(.1); xd('mousedown',1)
for x in range(330,150,-15): xd('mousemove',round(x*S),round(405*S)); time.sleep(.03)
time.sleep(.3); s('1'); xd('mouseup',1); time.sleep(.6); s('2'); print('swipe left',pg())
drag(330,400,60,400,.8); print('swipe left',pg()); drag(60,400,330,400,.8); print('swipe right',pg())
drag(200,400,140,400,.8,rest=.5); print('a little, slowly',pg()); tap(360,400,.8); print('tap right',pg()); tap(20,400,.8); print('tap left',pg())
tap(360,400,.1); tap(360,400,.8); print('two quick taps right',pg())
drag(330,400,60,400,1); drag(330,400,60,400,4); print('past the end',pg()); s('3')
drag(60,400,330,400,4); print('back over the start',pg()); s('4')
tap(192,400,1); tt('Look'); time.sleep(1); tt('Right to left'); time.sleep(.6); back(1); tap(192,400,.8); drag(60,400,330,400,.8); print('rtl, swipe right',pg()); drag(330,400,60,400,.8); print('rtl, swipe left',pg()); s('5')
print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','10x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png'])

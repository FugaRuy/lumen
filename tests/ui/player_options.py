from ui import *
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
P=[]
def s(n): shot('m'+n); P.append(f'/tmp/s/m{n}.png')
def panel(p,n): go({"to":"panel","page":p},2.2); s(n)
up('/tmp/mky',wait=9); tap(300,300,.5); back(2); back(2)
go({"to":"play","id":15301},6); panel('speed','sp'); print(tt('1.5')); time.sleep(.6); s('sp2'); back(1.6)
panel('picture','pic'); tap(330,640,.4); tap(330,640,.4); s('pic2'); back(1.6)
panel('louder','ld'); print(tt('150')); time.sleep(.5); back(1.6); panel('look','look'); print(tt('Yellow')); time.sleep(.5); back(1.6)
panel('more','more'); print(tt('Repeat')); time.sleep(.6); s('more2'); print(tt('Sleep')); time.sleep(.8); s('nap'); print(tt('30 min')); time.sleep(.6); s('nap2'); back(1.6); back(1.6)
panel('info','info'); back(1.6); panel('episodes','eps'); back(1.6); panel('chapters','ch'); back(1.6); panel('sub','sub'); back(1.6); panel('audio','aud'); back(1.6)
tap(192,300,.8); s('ctl'); tap(290,416,5); s('next'); panel('more','more3'); back(1.6); panel('speed','sp3'); back(1.6)
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','330x+3+3','-background','gray','/tmp/s/z.png'])

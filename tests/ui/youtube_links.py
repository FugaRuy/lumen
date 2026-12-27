from ui import *
sh("pkill -f '[y]tmock.py'; pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
P=[]
def s(n): shot('y'+n); P.append(f'/tmp/s/y{n}.png')
up('/tmp/mky',wait=10); tap(300,300,.5); back(2.2); back(2.2)
V={"kind":"video","id":"vid00000001","title":"Garden video 1","channel":"Slow Garden","channel_id":"UCabc","thumb":"","duration":600}
go({"to":"video","video":V},7); tap(285,314,1.5); s('d1'); print(tt('1:20',2.5)); s('d2'); print(tt('vid00000004') or tt('youtu',.1)); time.sleep(5); s('d3')
tap(55,440,3); s('c1'); tap(80,520,.2) if 0 else None; print(tt('2:14',2.5)); s('c2'); print(tt('Read',1.5)); s('c3'); print(tt('Show less',1.5)); s('c4')
print(alive(),log('panic|broke|open')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

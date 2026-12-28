from ui import *
P=[]
def s(n): shot('q'+n); P.append(f'/tmp/s/q{n}.png')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
up('/tmp/mky',wait=10,LUMEN_TEXT='1.8|384'); tap(300,30,.5); back(2.2); back(2.2)
for g in ('','look','watch','youtube','music','reading','downloads','sources','storage','accounts','advanced','about','torrents','privacy','news','manga-sources','own','casting','sleep','translate','subs','gestures'):
    go({"to":"settings","page":g},1.7); s('s'+(g or 'home')); back(1.2)
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

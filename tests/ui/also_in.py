# the same words in every part, one tap each
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
P=[]
def s(n): shot('o'+n); P.append(f'/tmp/s/o{n}.png')
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2); tab('music'); tap(263,71,1.5); typ('paper'); key('Return',3); s('music')
print(tt('YouTube',3)); s('yt'); print(tt('Watch',3.5)); s('watch'); print(tt('Manga',4)); s('manga'); drag(350,710,120,710,1); print(tt('Books',4)); s('books'); print(tt('Music',3)); s('music2')
back(2.2); s('back'); back(2.2)
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

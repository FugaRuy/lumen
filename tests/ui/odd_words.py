# every search box, with emoji, Japanese, Arabic, a word of 300 letters and only spaces
from ui import *
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); P=[]
def s(n): shot('q'+n); P.append(f'/tmp/s/q{n}.png')
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2)
def paste(t):
    subprocess.run(['xclip','-selection','clipboard'],input=t.encode(),env={**os.environ,**ENV},stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); w=sh('xdotool search --name "^Lumen$"').split(); xd('windowfocus','--sync',w[-1]) if w else None; key('ctrl+a',.2); key('BackSpace',.2); key('ctrl+v',.4)
W=[('jp','進撃の巨人 が 日本語'),('ar','مرحبا بالعالم'),('em','🎧🔥 party ❤'),('lo','abcdefghij'*30),('sp','   '),('si','<b>"it\'s" & 100% \\ [x] /')]
where=dict(music=lambda:(tab('music'),tap(263,71,1.2)), youtube=lambda:(tab('youtube'),tap(263,71,1.2)), watch=lambda:(tab('watch'),tap(309,71,1.2)), read=lambda:(tab('read'),tap(309,71,1.2)))
for name,go_ in where.items():
    go_(); s(name)
    for k,w in W:
        tap(150,71,.5); paste(w); key('Return',2.2); s(f'{name}-{k}'); alive() or print('!! DIED',name,k)
    back(2); back(2)
print(alive(),log('panic|broke')[:4]); subprocess.run(['montage',*P,'-tile','7x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])
sh('pkill -x xclip')

from ui import *
import os
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky /tmp/subt; cp -r /tmp/shb /tmp/mky; mkdir -p /tmp/subt')
T="1\n00:00:00,500 --> 00:00:20,000\n{}\n\n"
F={'long':T.format("This is one very long line of subtitles that nobody has cut up, because the person who made it typed everything on one single line and never looked back at it"),
'three':T.format("First line of three\nThe second one\nAnd a third, which is a lot"),
'tags':T.format('<i>Slanted</i> and <b>bold</b>\n<font color="#ff5555">red words</font> {\\an8}'),
'top':T.format('{\\an8}This one belongs at the top'),
'rtl':T.format('هل يمكنك تصديق هذا؟\nשלום עולם, זה מבחן'),
'cjk':T.format('信じられますか？\n这是第二行字幕 한국어도'),
'emoji':T.format('Music plays ♪ 🎵 ♫\nÉlève, straße, ¿qué?'),
'over':"1\n00:00:00,500 --> 00:00:20,000\nThe first one stays\n\n2\n00:00:01,000 --> 00:00:20,000\nThe second comes over it\n\n"}
n=[]
def s(x): shot('q'+x); n.append('q'+x)
for k,v in F.items(): sh(f'cp /tmp/bars/real169.mp4 "/tmp/subt/{k}.mp4"'); open(f'/tmp/subt/{k}.srt','w').write(v)
up('/tmp/mky',wait=11); tap(300,300,.5); back(3)
go({"to":"play","id":9003},6); go({"to":"panel","page":"sub"},2.5); tt('How they look'); time.sleep(1.2); tt('Under the picture'); time.sleep(1); s('p'); back(); back(); s('p2')
for k in F: go({"to":"open","file":f"video:/tmp/subt/{k}.mp4"},7); s('u'+k)
go({"to":"panel","page":"sub"},2.5); tt('How they look'); time.sleep(1.2); tt('Bottom'); back(); back()
for k in F: go({"to":"open","file":f"video:/tmp/subt/{k}.mp4"},7); s('b'+k)
print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','10x','-geometry','250x+3+3','-background','gray','/tmp/s/z.png'])

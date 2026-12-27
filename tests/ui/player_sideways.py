from wide import *
start()
go({"to":"open","file":"video:/tmp/oddv/three_sounds.mkv"},5); 
go({"to":"play","id":9412},6); s('0'); tap(416,60,.8); s('1'); 
for p in ('sub','audio','more','speed','look','picture','louder','sleep','episodes','subfind'):
    go({"to":"panel","page":p},2.6); s(p)
back(); back()
go({"to":"open","file":"video:/tmp/oddv/three_sounds.mkv"},5); go({"to":"panel","page":"audio"},2.6); s('snd')
print(alive(),log('panic|broke')); sheet(4,620)

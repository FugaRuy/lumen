import sys; sys.argv=['x']
exec(open('/home/claude/lumen/tests/ui/switches.py').read().split('sh(\'pkill')[0])
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); up('/tmp/mky',wait=9); tap(300,300,.5); back(); back()
# y of the option in dp, from the pictures (832/549 per pixel)
f=832/550*300/ (384*300/384)
def Y(px): return px*832/549
for p,t,py,dn in (('playback','Load movies and shows ahead',292,0),('playback','Video decoding',267,1),('sources','Largest file',267,0),('reading','Download ahead while reading',292,0),('downloads','Video quality',267,0),('downloads','Downloads at once',283,0),('downloads','From',191,0),('downloads',"Delete what I've watched",299,0),('notify','How often',299,1),):
    go({"to":"settings","page":p},2)
    if dn: down(450,1)
    a=state(); tt(t); time.sleep(1); tap(70,Y(py),1.2); b=state(); print(p,t,{q:(a.get(q),b.get(q)) for q in set(a)|set(b) if a.get(q)!=b.get(q)}); back(.8); back(.8)
for y in (182,238,342):
    go({"to":"settings","page":"network"},2); a=state(); tap(330,y,1.2); tap(70,416,1.2); b=state(); print('limits',y,{q:(a.get(q),b.get(q)) for q in set(a)|set(b) if a.get(q)!=b.get(q)}); back(.8); back(.8)
print(alive(),log('panic|broke'))

from ui import *
up('/tmp/mky',wait=12); tap(300,300,.5); back(3)
P=[]
def s(n): shot(n); P.append(f'/tmp/s/{n}.png')
print([(x['title'],x['follow'],x.get('items')) for x in api('/api/sources') if x['kind']=='feed'])
go({"to":"play","id":9428},4); tap(150,712,2); tap(190,287,3); 
hold(150,680,.8,1.5); tt('Play next',2); down(200,.8); hold(150,560,.8,1.5); s('b0'); tt('Play next',2); back(2.2); tap(150,712,2); s('b1'); tt('Up next',1.5); s('b2'); drag(362,300,362,170,1.2); s('b3'); tap(308,240,1.5); s('b4'); tt('Chapters',1.5); s('b5'); back(2)
back(2); back(2); tt('Every Fourth Day',3) ; s('b6')
subprocess.run(['montage',*P,'-tile','8x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png']); print(len(P),alive(),log('panic|broke'))

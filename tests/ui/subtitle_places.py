from ui import *
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
n=[]
def s(x): shot('q'+x); n.append('q'+x)
up('/tmp/mky',wait=11); tap(300,300,.5); back(3)
go({"to":"play","id":9002},6); go({"to":"panel","page":"sub"},2.5); tt('How they look'); time.sleep(1.2); s('1'); print(tt('Under the picture')); time.sleep(1.5); s('2')
for k in range(5): tap(340,418,.4)
s('3'); back(); back(); s('4'); tap(192,300,.8); s('5'); time.sleep(5)
for i,f in enumerate((9004,9003,9008,9006,9002)): go({"to":"play","id":f},5.5); s(f'v{i}')
print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','10x','-geometry','250x+3+3','-background','gray','/tmp/s/z.png'])

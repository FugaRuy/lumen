from ui import *
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
n=[]
def s(x): shot('q'+x); n.append('q'+x)
up('/tmp/mky',wait=11); tap(300,300,.5); back(3)
for f in sorted(os.listdir('/tmp/oddv')):
    k=f.split('.')[0]; go({"to":"open","file":f"video:/tmp/oddv/{f}"},5.5); s('o_'+k); a=alive(); print(f,a,(log('panic|broke|error|fail') or [''])[-1][:140])
    if not a: break
sh('rm -f /tmp/s/z.png'); subprocess.run(['montage']+sum([['-label',x[4:],f'/tmp/s/{x}.png'] for x in n],[])+['-tile','10x','-geometry','250x+3+3','-background','gray','/tmp/s/z.png'])

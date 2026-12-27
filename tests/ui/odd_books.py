from ui import *
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
n=[]
def s(x): shot('q'+x); n.append('q'+x)
up('/tmp/mky',wait=11); tap(300,300,.5); back(3)
def dark():
    # letters on the page?
    r=subprocess.run("import -window root -crop 1300x2400+70+400 -resize 10% gray:- | od -An -tu1 -v | tr -s ' \n' '\n' | awk 'NF{s+=$1;ss+=$1*$1;n++}END{print ss/n-(s/n)^2}'",shell=True,capture_output=True,text=True).stdout; return float(r or 0)
def cream(): return '#F4ECD8' in subprocess.run("import -window root -crop 1x1+20+2000 -depth 8 txt:- | tail -1",shell=True,capture_output=True,text=True).stdout
for f in sorted(os.listdir('/tmp/oddb')):
    k=0
    while cream() and k<6: back(2.6); k+=1
    t=time.time(); go({"to":"copied","file":f"/tmp/oddb/{f}"},0); got=None
    while time.time()-t<(9 if f[:2] in ('14','15','16','10') else 25):
        time.sleep(.3)
        if f[:2] in ('14','15','16','10') and time.time()-t>3.2: break
        if cream() and dark()>60: got=round(time.time()-t,1); break
    time.sleep(.8 if got else 0); s('b'+f[:2]); print(f,alive(),got,(log('panic|broke') or [''])[-1][:140])
sh('rm -f /tmp/s/z.png'); subprocess.run(['montage']+sum([['-label',x[2:],f'/tmp/s/{x}.png'] for x in n],[])+['-tile','8x','-geometry','310x+3+3','-background','gray','/tmp/s/z.png'])

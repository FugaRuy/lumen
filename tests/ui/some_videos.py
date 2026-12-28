from ui import *
P=[]
def s(n): shot('m'+n); P.append(f'/tmp/s/m{n}.png')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky")
for may in ('some','no','all'):
    up('/tmp/mky',wait=9,LUMEN_AGAIN='1',LUMEN_MEDIA_MAY=may,LUMEN_MEDIA_LIST='/tmp/smedia'); go({"to":"settings","page":"own"},2); print(tt('Show',2.5)); s(may)
print(alive(),log('panic|broke')); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

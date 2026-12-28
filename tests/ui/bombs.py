# books, comics and pictures made to fill the phone's memory: Lumen says no and stays open
from ui import *
import zipfile, zlib, struct, io
D='/tmp/bomb'; os.makedirs(D,exist_ok=True)
def zeros(z,name,gb):
    i=zipfile.ZipInfo(name); i.compress_type=zipfile.ZIP_DEFLATED
    with z.open(i,'w',force_zip64=True) as f:
        for _ in range(int(gb*64)): f.write(bytes(1<<24))
def png(w,h):
    c=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    o=zlib.compressobj(9); raw=b''.join(o.compress(bytes((w+7)//8+1)) for _ in range(h))+o.flush()
    return b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,1,0,0,0,0))+c(b'IDAT',raw)+c(b'IEND',b'')
if not os.path.exists(D+'/Zeros.cbz'):
    small=png(800,1200)
    with zipfile.ZipFile(D+'/Zeros.cbz','w',zipfile.ZIP_DEFLATED) as z: z.writestr('001.png',small); zeros(z,'002.png',3); z.writestr('003.png',small)
    with zipfile.ZipFile(D+'/Enormous picture.cbz','w',zipfile.ZIP_DEFLATED) as z: z.writestr('001.png',small); z.writestr('002.png',png(40000,40000)); z.writestr('003.png',small)
    with zipfile.ZipFile(D+'/Zeros.epub','w',zipfile.ZIP_DEFLATED) as z:
        z.writestr('mimetype','application/epub+zip'); z.writestr('META-INF/container.xml','<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>')
        z.writestr('c.opf','<package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Zeros</dc:title></metadata><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/><itemref idref="b"/></spine></package>')
        z.writestr('a.xhtml','<html><body><h1>One</h1><p>A page.</p></body></html>'); zeros(z,'b.xhtml',2)
    # says it is 8 exabytes
    b=open(D+'/Zeros.cbz','rb').read(); i=b.rfind(b'PK\x01\x02',0,b.rfind(b'003.png')); open(D+'/Liar.cbz','wb').write(b)
print({f:os.path.getsize(D+'/'+f)//1024 for f in os.listdir(D)},'KB')
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky"); P=[]
def s(n): shot('B'+n); P.append(f'/tmp/s/B{n}.png')
def mem(): p=sh('pgrep -x lumen-preview').split(); return int(re.search(r'VmHWM:\s+(\d+)',open(f'/proc/{p[0]}/status').read())[1])//1024 if p else None
up('/tmp/mky',wait=10); tap(300,30,.5); back(2.2); back(2.2); print('before',mem(),'MB')
for f in ('Zeros.cbz','Enormous picture.cbz','Zeros.epub'):
    go({"to":"copied","file":D+'/'+f},7); s(f.split('.')[0][:4]+f[-3:]+'1')
    for _ in range(2): drag(330,400,40,400,1.5) if f.endswith('cbz') else drag(192,650,192,150,1)
    time.sleep(4); s(f.split('.')[0][:4]+f[-3:]+'2'); print(f,alive(),mem(),'MB at most'); back(1.5); back(1.5); back(1.5)
print(alive(),log('panic|broke|memory')[:3]); subprocess.run(['montage',*P,'-tile','8x','-geometry','400x+3+3','-background','gray','/tmp/s/z.png'])

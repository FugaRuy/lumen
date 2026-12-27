import io,os,zipfile,tarfile,random,subprocess
from PIL import Image,ImageDraw,ImageFont
os.chdir('/tmp/oddc')
def pic(w,h,t,mode='RGB',fmt='JPEG',bg=(240,236,226),border=0):
    i=Image.new('RGB',(w,h),bg); d=ImageDraw.Draw(i)
    if border: d.rectangle([border,border,w-border,h-border],outline='black',width=6)
    for y in range(60,h-60,120): d.line([(border+30,y),(w-border-30,y)],fill=(200,190,180),width=2)
    d.text((border+40,border+40),t,fill='black',font_size=max(24,w//14)); d.text((w-border-260,h-border-90),'end of '+t.split()[-1],fill=(150,30,30),font_size=36)
    d.text((border+40,h//2),'small letters: the quick brown fox, 0123456789',fill='black',font_size=max(10,w//70))
    if mode!='RGB': i=i.convert(mode)
    b=io.BytesIO(); i.save(b,fmt); return b.getvalue()
def cbz(n,files,**k):
    with zipfile.ZipFile(n,'w') as z:
        for a,b in files: z.writestr(a,b)
cbz('01 names out of order.cbz',[(f'{n}.jpg',pic(900,1300,f'page {n}')) for n in (10,9,1,2,11,3)])
cbz('02 folders in folders.cbz',[(f'Vol 1/Ch {c}/scans/p{n}.png',pic(800,1200,f'chapter {c} page {n}',fmt='PNG')) for c in(2,1,10) for n in(1,2)]+[('Vol 1/readme.txt',b'hello'),('__MACOSX/Vol 1/._p1.png',b'junk'),('Vol 1/.DS_Store',b'x'),('Thumbs.db',b'y')])
cbz('03 a broken page in the middle.cbz',[('1.jpg',pic(900,1300,'page 1')),('2.jpg',pic(900,1300,'page 2')[:4000]),('3.jpg',b'<html>not found</html>'),('4.jpg',b''),('5.jpg',pic(900,1300,'page 5'))])
w=pic(900,1300,'page 1 webp',fmt='WEBP')
cbz('04 wrong kinds.cbz',[('1.jpg',w),('2.png',pic(900,1300,'page 2 jpg')),('3.jpg',pic(900,1300,'page 3 gif',fmt='GIF')),('4.JPG',pic(900,1300,'page 4 cmyk','CMYK')),('5.png',pic(900,1300,'page 5 grey','L','PNG')),('6.jpeg',pic(900,1300,'page 6 bmp',fmt='BMP')),('7.avif',pic(900,1300,'page 7 avif',fmt='AVIF') if 'AVIF' in Image.registered_extensions().values() else w),('8.tiff',pic(900,1300,'page 8 tiff',fmt='TIFF'))])
cbz('05 spreads.cbz',[('01.jpg',pic(900,1300,'cover')),('02.jpg',pic(1900,1300,'spread 2-3')),('03.jpg',pic(900,1300,'page 4')),('04.jpg',pic(900,1300,'page 5')),('05.jpg',pic(900,1300,'page 6'))])
cbz('06 enormous page.cbz',[('1.jpg',pic(9000,13000,'page 1 big')),('2.jpg',pic(4000,6000,'page 2'))])
cbz('07 no pictures.cbz',[('a.txt',b'x')])
open('08 empty.cbz','wb').close(); open('09 not a zip.cbz','wb').write(b'garbage'*99)
with tarfile.open('10 a tar.cbt','w') as t:
    for n in(1,2,3):
        b=pic(900,1300,f'page {n}'); i=tarfile.TarInfo(f'{n}.jpg'); i.size=len(b); t.addfile(i,io.BytesIO(b))
os.link('10 a tar.cbt','11 a tar called cbz.cbz')
cbz('12 a zip called cbr.cbr',[(f'{n}.jpg',pic(900,1300,f'page {n}')) for n in(1,2)])
cbz('13 four hundred pages.cbz',[(f'{n:03}.jpg',pic(600,900,f'page {n}')) for n in range(1,401)])
cbz('14 tiny and strips.cbz',[('1.png',pic(60,80,'x',fmt='PNG')),('2.jpg',pic(800,9000,'strip 2')),('3.jpg',pic(3000,300,'very wide 3'))])
cbz('15 white borders.cbz',[(f'{n}.jpg',pic(1100,1600,f'page {n}',bg=(255,255,255),border=160)) for n in(1,2,3)])
subprocess.run(['python3','-c','''
import pyzipper''']) 
# PDFs
from reportlab.pdfgen import canvas
def pdf(n,pages,**k):
    c=canvas.Canvas(n,**k)
    for (w,h),t in pages:
        c.setPageSize((w,h)); c.setFont('Helvetica-Bold',28); c.drawString(50,h-80,t); c.setFont('Helvetica',8)
        for i in range(int((h-160)//11)): c.drawString(50,h-110-i*11,f'{i+1}. The harbour was quiet, and nobody had lit the lamp. She counted the boats twice, small letters.')
        c.showPage()
    c.save()
A4=(595,842)
pdf('20 a report.pdf',[(A4,f'Page {n}') for n in range(1,13)]); pdf('21 six hundred pages.pdf',[(A4,f'Page {n}') for n in range(1,601)])
pdf('22 sideways and small.pdf',[(A4,'Page 1'),((842,595),'Page 2 sideways'),((200,300),'3 small'),((2000,300),'Page 4 very wide'),((300,3000),'Page 5 long')])
subprocess.run(['qpdf','--encrypt','secret','owner','256','--','20 a report.pdf','23 locked.pdf']); subprocess.run(['qpdf','--encrypt','','owner','256','--print=none','--','20 a report.pdf','24 only print locked.pdf'])
d=open('20 a report.pdf','rb').read(); open('25 cut off.pdf','wb').write(d[:len(d)//2]); open('26 empty.pdf','wb').close(); open('27 a web page.pdf','wb').write(b'<html>no</html>')

import zipfile,os
from PIL import Image,ImageDraw
import io
def png(w,h,t):
    i=Image.new('RGB',(w,h),(60,90,140)); ImageDraw.Draw(i).text((20,20),t,fill='white'); b=io.BytesIO(); i.save(b,'PNG'); return b.getvalue()
def epub(name,chaps,title='Odd book',toc=True,extra={},opf_extra='',spine_attr='',enc=None,imgs={}):
    with zipfile.ZipFile(f'/tmp/oddb/{name}.epub','w') as z:
        z.writestr('mimetype','application/epub+zip')
        z.writestr('META-INF/container.xml','<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/c.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
        if enc: z.writestr('META-INF/encryption.xml',enc)
        items=''.join(f'<item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>' for i in range(len(chaps)))+''.join(f'<item id="i{k}" href="{n}" media-type="image/png"/>' for k,n in enumerate(imgs))
        ncx='<item id="ncx" href="t.ncx" media-type="application/x-dtbncx+xml"/>' if toc else ''
        z.writestr('OEBPS/c.opf',f'<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="2.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{title}</dc:title><dc:creator>A. Writer</dc:creator><dc:language>en</dc:language>{opf_extra}</metadata><manifest>{items}{ncx}</manifest><spine toc="ncx" {spine_attr}>'+''.join(f'<itemref idref="c{i}"/>' for i in range(len(chaps)))+'</spine></package>')
        if toc: z.writestr('OEBPS/t.ncx','<?xml version="1.0"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><navMap>'+''.join(f'<navPoint id="n{i}" playOrder="{i}"><navLabel><text>{t}</text></navLabel><content src="c{i}.xhtml"/></navPoint>' for i,(t,_) in enumerate(chaps))+'</navMap></ncx>')
        for i,(t,b) in enumerate(chaps): z.writestr(f'OEBPS/c{i}.xhtml',b if b.startswith('<?') or b.startswith('RAW') else f'<html xmlns="http://www.w3.org/1999/xhtml"><head><title>{t}</title></head><body><h1>{t}</h1>{b}</body></html>')
        for n,d in imgs.items(): z.writestr(f'OEBPS/{n}',d)
P='<p>The harbour was quiet, and nobody had lit the lamp. She counted the boats twice. </p>'
epub('01 no contents list',[(f'Part {i}',P*8) for i in range(4)],toc=False,title='No contents list')
epub('02 one huge chapter',[('All of it',P*12000)],title='One huge chapter')
epub('03 fifteen hundred chapters',[(f'Chapter {i}: a name that is rather long for a list like this one',P*3) for i in range(1500)],title='1500 chapters')
epub('04 table list code',[('Odd things','<table border="1"><tr><th>Name</th><th>Year</th><th>What happened there</th></tr><tr><td>Ghent</td><td>1881</td><td>The lamp was built, and nobody knew why</td></tr></table><ul><li>One</li><li>Two<ul><li>Two and a half</li></ul></li></ul><ol><li>First</li><li>Second</li></ol><pre>fn main() {\n    println!("hi");\n}</pre><blockquote>Somebody said this.</blockquote><hr/><p>Water is H<sub>2</sub>O, and x<sup>2</sup>. <a href="https://example.org">A link</a>. <small>Small print</small> <s>gone</s> <u>under</u></p><p style="text-align:center">* * *</p><p style="text-align:right">To the right</p>')],title='Table, list and code')
epub('05 pictures',[('Pictures','<p>Before</p><img src="wide.png" alt="wide"/><p>Between</p><img src="tall.png"/><p>A tiny one <img src="tiny.png" style="height:1em"/> in the line.</p><img src="missing.png" alt="This one is missing"/><p>After</p>'+P*4)],title='Pictures',imgs={'wide.png':png(1600,300,'WIDE'),'tall.png':png(300,1800,'TALL'),'tiny.png':png(20,20,'')})
epub('06 arabic',[('الفصل الأول','<p dir="rtl">كان المرفأ هادئا، ولم يشعل أحد المصباح. عدّت القوارب مرتين.</p>'*8)],title='كتاب عربي')
epub('07 japanese',[('第一章','<p>港は静かで、誰もランプを灯していなかった。彼女は二度船を数えた。<ruby>灯台<rt>とうだい</rt></ruby>の光。</p>'*10)],title='日本語の本',spine_attr='page-progression-direction="rtl"')
epub('08 broken html',[('Broken','<p>Open <b>bold <i>both</b> wrong</i><p>No end<div><p>&nbsp;&mdash;&unknown; &#x41; <br>line<br/>two'+P*3)],title='Broken pages')
epub('09 empty chapters',[('Empty',''),('Also empty','<p> </p>'),('At last',P*3)],title='Empty chapters')
epub('10 locked',[('Locked','RAW'+'\x01\x02\x03'*300)],title='With a lock on it',enc='<?xml version="1.0"?><encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/><enc:CipherData><enc:CipherReference URI="OEBPS/c0.xhtml"/></enc:CipherData></enc:EncryptedData></encryption>')
open('11 plain.txt','w').write(('The harbour was quiet, and nobody had lit the lamp.\nShe counted the boats twice.\n\n')*200)
open('12 latin1.txt','wb').write(('Élève, straße, ¿qué? déjà vu — the café was closed.\r\n\r\n'*50).encode('cp1252','replace'))
open('13 page.html','w').write('<html><head><style>p{color:red}</style><script>alert(1)</script></head><body><h1>Title</h1>'+P*9+'</body></html>')
open('14 fake.epub','w').write('not a zip at all')
open('15 empty.epub','w').close()
open('16 nothing.txt','w').close()

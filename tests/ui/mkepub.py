# An EPUB with everything a printed book does: slanted by tag and by class, bold, notes at the end, links, a letter in a quote
import zipfile,os
from PIL import Image, ImageDraw
def x(body,title): return f'''<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>{title}</title><link rel="stylesheet" type="text/css" href="../Styles/style.css"/></head><body>{body}</body></html>'''
c1='''<h1>Chapter One<br/>The Lamp</h1>
<p class="first">She was <i>quite</i> sure<a id="r1" href="notes.xhtml#n1"><sup>1</sup></a> that nobody had seen her, and even <em>if</em> somebody had, they wouldn’t have said a word about it.</p>
<p><span class="calibre5">I should have brought the other lamp,</span> she thought. <span class="calibre5">This one won’t last the night.</span></p>
<p>“You <b>must not</b> open it,” he said. “Not *now*, not <b><i>ever</i></b>, un<i>believ</i>able as it sounds — see <a href="chap2.xhtml#door">the second chapter</a>.”</p>
<p class="italic">The whole of this paragraph is a dream, and dreams in this book are slanted from the first word until the very last one, however long they go on.</p>
<p>The ship was called <i>The Quiet Hour</i>;<a href="notes.xhtml#n2">[2]</a> its captain read <i>Middlemarch</i>, <i>Emma</i> and <i>“Persuasion,”</i> in that order.</p>
<p>First line of a poem,<br/><i>second line of it,</i><br/><br/>and one after an empty line.<a href="notes.xhtml#n3">*</a></p>
<p>More on <a href="https://www.example.com/lamps">the website of the lamp museum</a>.</p>
<h2>1.1 A list</h2><ul><li>Oil, <i>not</i> water</li><li>A <b>dry</b> wick</li></ul>
'''+''.join(f'<p>Paragraph {i} goes on about the lamp for a while, because a page has to be long enough to scroll, and <i>now and then</i> a word is slanted.</p>' for i in range(1,30))
c2='<h1>Chapter Two</h1>'+''.join(f'<p>Before the door, line {i}. Nothing happens here yet, but somebody is coming up the stairs.</p>' for i in range(1,20))+'<p id="door">The door was <b>open</b>.</p>'+''.join(f'<p>After the door, line {i}. Nothing happens here any more, and it stays that way.</p>' for i in range(1,30))
n='''<h1>Notes</h1><div epub:type="footnotes"><p id="n1"><a href="chap1.xhtml#r1">1</a> She wasn’t: see her letter of 4 May, in which she says so <i>herself</i>.</p><p id="n2"><a href="chap1.xhtml">[2]</a> Built in Ghent in 1881.</p><p id="n3"><a href="chap1.xhtml">*</a> Translated by the author.</p></div>'''
css='.italic, .calibre5 { font-style: italic; }\nh1 { text-align: center }\n.first{text-indent:0}'
im=Image.new('RGB',(600,900),(40,30,60)); d=ImageDraw.Draw(im); d.ellipse((150,250,450,550),fill=(250,190,80)); im.save('/tmp/w/cov.jpg')
os.makedirs('/tmp/ep',exist_ok=True)
with zipfile.ZipFile('/tmp/ep/The Quiet Lamp.epub','w') as z:
    z.writestr('mimetype','application/epub+zip')
    z.writestr('META-INF/container.xml','<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
    z.writestr('OEBPS/content.opf','''<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="i"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>The Quiet Lamp</dc:title><dc:creator>A. Tester</dc:creator><dc:identifier id="i">x</dc:identifier><dc:language>en</dc:language><meta name="cover" content="cov"/></metadata><manifest><item id="cov" href="Images/cov.jpg" media-type="image/jpeg" properties="cover-image"/><item id="c1" href="Text/chap1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="Text/chap2.xhtml" media-type="application/xhtml+xml"/><item id="n" href="Text/notes.xhtml" media-type="application/xhtml+xml"/><item id="s" href="Styles/style.css" media-type="text/css"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/><itemref idref="n"/></spine></package>''')
    z.write('/tmp/w/cov.jpg','OEBPS/Images/cov.jpg'); z.writestr('OEBPS/Styles/style.css',css)
    z.writestr('OEBPS/Text/chap1.xhtml',x(c1,'One')); z.writestr('OEBPS/Text/chap2.xhtml',x(c2,'Two')); z.writestr('OEBPS/Text/notes.xhtml',x(n,'Notes'))

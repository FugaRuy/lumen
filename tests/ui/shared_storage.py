# a book from another app, on a phone's shared storage: another disk than the cache, where no file can be given rights
# (shared_storage.c pretends that for everything in /tmp/smedia)
from ui import *
import zipfile
sh('gcc -shared -fPIC -o /tmp/w/shared_storage.so /home/claude/lumen/tests/ui/shared_storage.c -ldl')
z=zipfile.ZipFile('/tmp/harbour.epub','w'); z.writestr('mimetype','application/epub+zip')
z.writestr('META-INF/container.xml','<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
z.writestr('c.opf','<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="2.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>The Handed Harbour</dc:title></metadata><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/></spine></package>')
z.writestr('a.xhtml','<html xmlns="http://www.w3.org/1999/xhtml"><body><h1>The quay</h1>'+'<p>The harbour was quiet, and nobody had lit the lamp.</p>'*30+'</body></html>'); z.close()
sh("pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky; rm -f '/tmp/smedia/My files/Books/harbour.epub'"); up('/tmp/mky',wait=10,LD_PRELOAD='/tmp/w/shared_storage.so'); tap(300,30,.5); back(2.2); back(2.2)
go({"to":"copied","file":"/tmp/harbour.epub"},7); shot('shared')
got=[(i['title'],i['status']) for i in api('/api/items?section=book&q=Handed&limit=5')]; print('ALL GOOD' if got==[('The Handed Harbour','done')] and alive() else 'BAD',got,log('panic|broke|adding')[:3])
# the same one, from an app that doesn't say what it's called
sh("mkdir -p /tmp/noname; cp /tmp/harbour.epub /tmp/noname/file; rm -f '/tmp/smedia/My files/Books/harbour.epub' '/tmp/smedia/My files/Books/file.epub'"); back(1.5); back(1.5)
go({"to":"copied","file":"/tmp/noname/file"},7); shot('shared2'); t=texts('shared2'); print('ALL GOOD' if 'The harbour was quiet' in t and alive() else 'BAD',t[:80])
sh("rm -rf /tmp/noname; rm -f '/tmp/smedia/My files/Books/harbour.epub' '/tmp/smedia/My files/Books/file.epub'")

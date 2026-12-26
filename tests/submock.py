# pretend subtitle source: three languages, one in old Russian letters, one zipped, one that is gone
import http.server,json,io,zipfile,gzip,sys
from urllib.parse import unquote
B="http://127.0.0.1:9976"
MAN={"id":"org.example.subs","version":"1.0.0","name":"Subs mock","description":"made up","types":["movie","series"],"resources":["subtitles"],"idPrefixes":["zz","mm","tt"],"catalogs":[]}
def srt(t,n=400): return "\r\n".join(f"{i}\r\n00:{i*2//60:02}:{i*2%60:02},000 --> 00:{(i*2+1)//60:02}:{(i*2+1)%60:02},800\r\n{t} {i}\r\n" for i in range(n))
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        p=unquote(s.path); print(p,flush=True); c=200; t='application/json'
        if p=='/manifest.json': b=json.dumps(MAN).encode()
        elif p.startswith('/subtitles/'):
            exact='filename=' in p
            b=json.dumps({"subtitles":([{"id":"9","url":B+"/en-exact","lang":"eng","m":"h"}] if exact else [])+[{"id":"1","url":B+"/en1","lang":"eng"},{"id":"2","url":B+"/enzip","lang":"eng"},{"id":"3","url":B+"/ru","lang":"rus"},{"id":"4","url":B+"/gone","lang":"eng"},{"id":"5","url":B+"/nl.gz","lang":"dut"}]+[{"id":str(20+i),"url":B+f"/fr{i}","lang":"fre"} for i in range(20)]}).encode()
        elif p=='/ru': b=srt("Привет, это строка").encode('cp1251')
        elif p=='/enzip':
            z=io.BytesIO(); q=zipfile.ZipFile(z,'w'); q.writestr('readme.nfo','x'); q.writestr('Movie.en.srt',srt("Out of a zip, line")); q.close(); b=z.getvalue()
        elif p=='/nl.gz': b=gzip.compress(srt("Uit een gz, regel").encode())
        elif p=='/gone': c=404; b=b'<html>gone</html>'
        else: b=srt({"/en-exact":"Made for this file, line","/en1":"English, line"}.get(p,"Ligne")).encode()
        s.send_response(c); s.send_header('content-type',t); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
http.server.ThreadingHTTPServer(('127.0.0.1',9976),H).serve_forever()

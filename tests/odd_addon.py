# an add-on that does everything wrong, on 9983
import http.server,json,time
B='http://127.0.0.1:9983'
MAN={"id":"odd.addon","name":"Odd \u202eadd-on\nwith <b>signs</b> & a very long name that never seems to end at all","version":"1","types":["movie","series","channel","tv","weird"],"resources":["catalog",{"name":"meta","types":["movie","series","tv"],"idPrefixes":["od"]},{"name":"stream","types":["movie","series","tv"]},{"name":"subtitles"},7,None],"catalogs":[{"type":"movie","id":"ok"},{"type":"movie","id":"nulls","name":None},{"type":"tv","id":"live","name":"Live TV"},{"type":"movie","id":"html","name":"Broken page"},{"type":"movie","id":"slow","name":"Very slow"},{"type":"series","id":"need","name":"Needs a genre","extra":[{"name":"genre","isRequired":True,"options":["A","B"]}]},{"type":"movie","id":"big","name":"Two thousand"},None,"x"]}
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def out(s,b,c=200,t='application/json'):
        b=b if isinstance(b,bytes) else json.dumps(b).encode(); s.send_response(c); s.send_header('content-type',t); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        p=s.path; m=lambda i,**k:{"id":f"od{i}","type":"movie","name":f"Odd film {i}",**k}
        if p=='/manifest.json': return s.out(MAN)
        if '/catalog/' in p:
            if 'nulls' in p: return s.out({"metas":[None,{},{"id":None},{"id":"od1"},{"id":"od2","name":""},{"name":"No id"},m(3,poster=None,year=2024,genres=None),m(4,poster="not a link",releaseInfo=2020,imdbRating=7.1),m(5,poster=B+'/404.jpg',name="A name\nin two lines \u202e backwards"),m(5,name="The same id twice"),7]})
            if 'html' in p: return s.out(b'<html>hello</html>',t='text/html')
            if 'slow' in p: time.sleep(25); return s.out({"metas":[m(9)]})
            if 'big' in p: return s.out({"metas":[m(1000+i) for i in range(2000)]})
            if 'live' in p: return s.out({"metas":[{"id":"odtv1","type":"tv","name":"Channel One"},{"id":"odtv2","type":"tv","name":"Channel Two"}]})
            return s.out({"metas":[m(1),m(2)]})
        if '/meta/' in p:
            if 'od4' in p: return s.out({"meta":None})
            if 'od5' in p: return s.out(b'',500)
            if 'odtv' in p: return s.out({"meta":{"id":"odtv1","type":"tv","name":"Channel One","description":"Live"}})
            if 'series' in p or 'od2' in p: return s.out({"meta":{"id":"od2","type":"series","name":"Odd show","genres":"Drama","runtime":45,"releaseInfo":2020,"imdbRating":7,"videos":[None,{"id":"od2:1"},{"id":"od2:1:2","season":1,"episode":2,"title":None,"released":"yesterday"},{"id":"od2:x","season":"1","episode":"3","name":7},{"id":"od2:0:1","season":0,"episode":1,"title":"Special","released":"2999-01-01T00:00:00Z"},{"id":"od2:1:2","season":1,"episode":2,"title":"Twice"},{"season":1,"episode":9}]}})
            return s.out({"meta":m(1,description="<p>Some &amp; <i>words</i></p>"*200,genres=[None,"Drama",5],cast=None,links=7,background=5)})
        if '/stream/' in p:
            if 'od2' in p: time.sleep(2); return s.out({"streams":None})
            return s.out({"streams":[None,{},{"title":"no link"},{"ytId":"vid00000001","title":"A trailer"},{"externalUrl":"https://example.com/watch","title":"On a site"},{"url":"ftp://x/y.mkv","title":"ftp"},{"url":B+"/file.mkv","name":None,"title":None},{"url":B+"/file2.mkv","name":"Odd\n4K","title":"A\n"*40},{"infoHash":"zz","title":"bad hash"},{"infoHash":"a"*40,"fileIdx":"0","title":7,"behaviorHints":7},{"url":7},{"nzbUrl":"http://x/y.nzb","title":"usenet"}]})
        s.out(b'no',404)
http.server.ThreadingHTTPServer(('127.0.0.1',9983),H).serve_forever()

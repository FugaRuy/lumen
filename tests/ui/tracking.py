from ui import *
sh("pkill -f '[t]rack_mock.py'"); subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/track_mock.py','9960','8686'],stdout=open('/tmp/w/track.log','w'),stderr=subprocess.STDOUT)
EX=dict(LUMEN_TRACK_MOCK='http://127.0.0.1:9960')
if __name__=='__main__':
    sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); time.sleep(1)
    up('/tmp/mky',wait=11,**EX); tap(300,300,.5); back(); back()
    go({"to":"settings","page":"accounts"},3); shot('y0'); print([x[0] for x in words('y0')][:30])
    tap(192,140,3); shot('y1'); print([x[0] for x in words('y1')][:30]); sheet('y','y0','y1')

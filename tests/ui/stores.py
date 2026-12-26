from ui import *
K='aa11'*16
sh('mkdir -p /tmp/lan; rm -f /tmp/lantern-checked /tmp/sources-mock.log; python3 /home/claude/lumen/tests/sources_phone.py x /tmp/lan/paper.apk '+K+' 3')
def phone():
    sh("pkill -f '[s]ources_phone.py /tmp/lan'"); time.sleep(.3)
    subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/sources_phone.py','/tmp/lan/s.sock'],stdout=open('/tmp/w/phone.log','w'),stderr=subprocess.STDOUT); time.sleep(.6)
sh("pkill -f '[s]ources_mock.py /tmp/lan'"); time.sleep(.3)
subprocess.Popen(['setsid','python3','/home/claude/lumen/tests/sources_mock.py','/tmp/lan/paper.apk',K],stdout=open('/tmp/w/mock2.log','w'),stderr=subprocess.STDOUT)
phone()
EX=dict(LUMEN_SOURCES_SOCKET='/tmp/lan/s.sock',LUMEN_CHECK='/tmp/lan/check')
if __name__=='__main__':
    sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky'); time.sleep(1)
    up('/tmp/mky',wait=11,**EX); tap(300,300,.5); back(); back()
    go({"to":"add-source"},2); shot('x0'); 
    w=[x for x in words('x0')]; print([x[0] for x in w][:20])

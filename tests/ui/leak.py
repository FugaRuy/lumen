from ui import *
def use():
    p=sh('pgrep -x lumen-preview').split()[0]
    subprocess.run(['gdb','-p',p,'-batch','-ex','set language c','-ex','call (void)malloc_stats()'],capture_output=True); time.sleep(.3)
    t=open('/tmp/w/app.log',errors='ignore').read(); m=re.findall(r'Total \(incl.*?\nsystem bytes\s+=\s+(\d+)\nin use bytes\s+=\s+(\d+)',t); b=re.findall(r'max mmap bytes',t)
    return [int(x)//1048576 for x in m[-1]], int(re.search(r'VmRSS:\s+(\d+)',open(f'/proc/{p}/status').read())[1])//1024
sh('rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
up('/tmp/mky',wait=11); tap(300,300,.5); back(); back(); print('start',use())
def video(): go({"to":"play","id":9412},5); back(3); back(2)
def yt(): tab('youtube',2); tap(190,250,5); back(3); back(2)
def show(): tab('watch',1.5); tap(130,250,3); back(2)
def read(): go({"to":"read","id":15300},4); down(500,.6); down(500,.6); down(500,.6); back(2); back(2)
def music(): tab('music',1.5); tap(70,350,3); tap(150,712,2); back(2); down(); down(); upw(); upw()
def tabs():
    for t in TABS: tab(t,1.2)
import sys
for name in (sys.argv[1:] or ['tabs','video','yt','show','read','music']):
    f=globals()[name]; o=[]
    for i in range(6): f(); o.append(use()[0][1])
    print(name,o,use())

from ui import *
sh('pkill -9 -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
n=[]
def s(x): shot('q'+x); n.append('q'+x)
up('/tmp/mky',wait=11); tap(300,300,.5); back(3)
tab('read'); tap(300,177,2); tap(150,366,3.5); tap(150,130,1); typ('garden'); key('Return',3); s('0')
hold(100,300,1,1.5); s('1'); print(tt('Take it out')); time.sleep(1.5); s('2'); tap(334,716,1.5); s('3')
tap(338,130,2.5); s('4')
# a source that is down, one that wants to know whether you're a person
sh("pkill -f manga_mock"); tap(140,188,3); s('5'); down(300,1); back(); back()
tap(150,366,4); s('6'); 
os.system('cd /home/claude/lumen; BIG=1 setsid python3 tests/manga_mock.py >/tmp/w/mm.log 2>&1 </dev/null &'); time.sleep(2)
if tt('Try again'): time.sleep(3)
s('7'); print(alive(),log('panic|broke'))
subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','10x','-geometry','255x+3+3','-background','gray','/tmp/s/z.png'])

from ui import *
sh('pkill -x lumen-preview; rm -rf /tmp/mky; cp -r /tmp/shb /tmp/mky')
if not sh('pgrep -f [m]anga_mock.py').strip(): subprocess.Popen(['setsid','python3','tests/manga_mock.py'],cwd='/home/claude/lumen',env={**os.environ,'BIG':'1'},stdout=open('/tmp/w/mangam.log','w'),stderr=subprocess.STDOUT)
up('/tmp/mky',wait=9); tap(300,300,.5); back(); back()
n=[]
def s(x): shot('r'+x); n.append('r'+x)
if __name__=='__main__':
    go({"to":"read","id":15268},5); s('1'); down(600,.8); down(600,.8); s('2'); tap(192,400,1); s('3'); tt('Look'); time.sleep(1.2); s('4'); print(texts('r4')[:40]); back(1)
    tt('Mark page'); time.sleep(1); s('5'); tt('Bookmarks'); time.sleep(1.2); s('6'); back(1)
    tt('Auto-turn'); time.sleep(3); s('7'); tap(192,400,1); s('8'); tap(192,400,1); 
    tap(348,695,4); s('9'); print([(a,round(b),round(c)) for a,b,c in words('r9')][:20])
    for i in range(9): down(600,.5)
    time.sleep(1); s('10'); back(); s('11')
    print(alive(),log('panic|broke'))
    subprocess.run(['montage',*[f'/tmp/s/{x}.png' for x in n],'-tile','11x','-geometry','300x+3+3','-background','gray','/tmp/s/z.png'])

"""Lumen's icon: the family photo, flat, in front of the iris in the colours of the five tabs.
   python3 crew.py 864 out.png        the whole picture for Android (it shows the middle 72 of 108 dp)"""
import sys, math, os
import numpy as np, cv2, cairocffi as cairo
os.chdir(os.path.dirname(os.path.abspath(__file__)))
def hx(h): return [int(h[i:i+2],16)/255 for i in (1,3,5)]
INK='#1B1533'

class Pen:
    def __init__(s,c): s.c=c
    def fill(s,col): s.c.set_source_rgb(*hx(col)); s.c.fill()
    def rr(s,x,y,w,h,r,col=None):
        c=s.c; r=min(r,w/2,h/2); c.new_sub_path()
        for cx,cy,a in ((x+w-r,y+r,-90),(x+w-r,y+h-r,0),(x+r,y+h-r,90),(x+r,y+r,180)): c.arc(cx,cy,r,math.radians(a),math.radians(a+90))
        c.close_path()
        if col: s.fill(col)
    def dot(s,x,y,r,col): s.c.new_sub_path(); s.c.arc(x,y,r,0,2*math.pi); s.fill(col)
    def line(s,pts,w,col):
        c=s.c; c.set_line_width(w); c.set_line_cap(cairo.LINE_CAP_ROUND); c.set_line_join(cairo.LINE_JOIN_ROUND); c.set_source_rgb(*hx(col)); c.move_to(*pts[0]); [c.line_to(*p) for p in pts[1:]]; c.stroke()
    def poly(s,pts,col,r):          # rounded corners: every corner is cut by a curve
        c=s.c; n=len(pts); c.new_sub_path()
        for i in range(n):
            a,b,d=pts[i-1],pts[i],pts[(i+1)%n]
            def to(q): l=math.hypot(q[0]-b[0],q[1]-b[1]); k=min(r,l/2)/l; return b[0]+(q[0]-b[0])*k,b[1]+(q[1]-b[1])*k
            p,q=to(a),to(d); (c.line_to if i else c.move_to)(*p); c.curve_to(p[0]+(b[0]-p[0])*.6,p[1]+(b[1]-p[1])*.6,q[0]+(b[0]-q[0])*.6,q[1]+(b[1]-q[1])*.6,*q)
        c.close_path()
        if col: s.fill(col)
    def inside(s,path,draw):        # draws something only inside a shape
        s.c.save(); path(); s.c.clip(); draw(); s.c.restore()

def tv(p):
    p.line([(-.17,-.47),(-.02,-.24)],.05,'#FFFFFF'); p.line([(.20,-.49),(.02,-.24)],.05,'#FFFFFF')
    p.dot(-.17,-.47,.05,'#FFFFFF'); p.dot(.20,-.49,.05,'#FFFFFF')
    body=lambda: p.rr(-.48,-.26,.96,.72,.17)
    p.inside(body,lambda:(p.rr(-.6,-.4,1.2,1.2,0,'#2F6BFF'),p.rr(-.6,.36,1.2,.3,0,'#1B49C9')))
    scr=lambda: p.rr(-.38,-.165,.56,.44,.10)
    p.inside(scr,lambda:(p.rr(-.6,-.4,1.2,1.2,0,'#8FF0FF'),p.poly([(-.10,-.4),(.10,-.4),(-.20,.5),(-.40,.5)],'#C9F8FF',.001)))
    p.dot(.325,-.075,.058,'#FFC23D'); p.dot(.325,.09,.058,'#FFC23D')
def clap(p):
    bar=lambda: p.rr(-.46,-.10,.92,.19,.075)
    p.c.save(); p.c.translate(-.44,-.10); p.c.rotate(math.radians(-15)); p.c.translate(.44,.10-.10)
    p.inside(bar,lambda:(p.rr(-.6,-.2,1.2,.5,0,'#FFFFFF'),[p.poly([(x,-.2),(x+.16,-.2),(x+.02,.2),(x-.14,.2)],'#2C2547',.001) for x in (-.46,-.12,.22,.56)]))
    p.c.restore()
    body=lambda: p.rr(-.46,-.06,.92,.54,.12)
    p.inside(body,lambda:(p.rr(-.6,-.2,1.2,1.2,0,'#2C2547'),p.rr(-.6,.39,1.2,.3,0,'#1B1533')))
    p.rr(-.33,.08,.66,.075,.04,'#FFC23D'); p.rr(-.33,.225,.36,.075,.04,'#FFC23D')
def book(p):
    p.rr(-.50,-.27,1.0,.66,.11,'#0E9F6B')
    for s in (-1,1):
        c=p.c; c.save(); c.scale(s,1); c.move_to(0,-.22); c.curve_to(.10,-.36,.30,-.36,.42,-.33); c.curve_to(.45,-.32,.455,-.30,.455,-.27); c.line_to(.455,.24); c.curve_to(.455,.28,.44,.295,.40,.29); c.curve_to(.25,.27,.10,.28,0,.36); c.close_path(); c.restore()
        p.fill('#FFFFFF' if s<0 else '#E6E9F7')
        for y,w in ((-.17,.24),(-.045,.24),(.08,.15)): p.line([(s*.115 if s>0 else -.355,y),((s*.115 if s>0 else -.355)+w,y)],.052,'#0E9F6B' if s<0 else '#7FCFB1')
def note(p):
    c=p.c
    p.line([(.04,.26),(.04,-.40)],.125,'#7A35F0')
    c.move_to(.04,-.4625); c.curve_to(.12,-.30,.36,-.30,.38,-.06); c.curve_to(.385,.02,.345,.07,.31,.03); c.curve_to(.28,-.10,.16,-.13,.04,-.15); c.close_path(); p.fill('#7A35F0')
    c.save(); c.translate(-.14,.29); c.rotate(math.radians(-18)); c.scale(1,.80); p.dot(0,0,.235,'#7A35F0'); c.restore()
    c.save(); c.translate(-.19,.25); c.rotate(math.radians(-18)); c.scale(1,.62); p.dot(0,0,.10,'#A87BFF'); c.restore()
def vid(p):
    p.inside(lambda:(p.c.new_sub_path(),p.c.arc(0,0,.44,0,7)),lambda:(p.rr(-1,-1,2,2,0,'#FF4A3D'),p.c.new_sub_path(),p.c.set_fill_rule(cairo.FILL_RULE_EVEN_ODD),p.c.arc(0,0,.7,0,7),p.c.new_sub_path(),p.c.arc(-.03,-.06,.44,0,7),p.fill('#D42A2F'),p.c.set_fill_rule(cairo.FILL_RULE_WINDING)))
    p.poly([(-.14,-.235),(.255,0),(-.14,.235)],'#FFFFFF',.075)
def manga(p):
    n=11; pts=[]
    for i in range(2*n):
        a=math.pi*i/n-math.pi/2; r=(.50 if i%4 else .53) if i%2==0 else .355; pts.append((r*math.cos(a)*1.03,r*math.sin(a)*.97))
    p.poly(pts,'#FF3E9E',.075)
    p.poly([(-.085,-.25),(.085,-.25),(.052,.065),(-.052,.065)],'#FFFFFF',.05); p.dot(0,.19,.066,'#FFFFFF')

OB=dict(tv=tv,clap=clap,book=book,note=note,vid=vid,manga=manga)
CREW=[('tv',-.112,-.122,.315,-8),('clap',.158,-.140,.285,8),('manga',.208,.052,.262,10),('book',-.180,.092,.300,-7),('vid',.110,.196,.215,0),('note',-.018,.050,.315,7)]
RIM=.0090          # the edge round everybody, so they stay apart in front of all the colours

def bg(n,Z):
    src=open('mk.py').read().replace('N=1024',f'N={n}',1).replace('u=(x+.5)/N; v=(y+.5)/N',f'u=((x+.5)/N-.5)*{Z}+.5; v=((y+.5)/N-.5)*{Z}+.5'); ns={'__name__':'b'}; exec(src,ns)
    a=src.index('def iris()'); b=src.index('def glow()'); d=src[a:b].replace('def iris()','def ip()'); d=d[:d.index('    R0=.135')]+'    return L\n'; exec(d,ns)
    im=np.clip(ns['rgb'](ns['ip']().reshape(-1,3)).reshape(n,n,3),0,1).astype(np.float32)
    y,x=np.mgrid[0:n,0:n].astype(np.float32); r=np.hypot((x+.5)/n-.5,(y+.5)/n-.5)[...,None]*Z
    return im+(1-im)*(.62*np.exp(-(r/.21)**2))
def render(n,Z=1.5,rim=INK,crew=CREW,k=RIM,aa=3):
    N=n*aa; im=bg(N,Z)
    for name,x,y,s,a in crew:
        f=cairo.ImageSurface(cairo.FORMAT_ARGB32,N,N); c=cairo.Context(f)
        c.translate(N/2+x*N/Z,N/2+y*N/Z); c.rotate(math.radians(a)); c.scale(s*N/Z,s*N/Z); OB[name](Pen(c)); f.flush()
        q=np.frombuffer(f.get_data(),np.uint8).reshape(N,N,4).astype(np.float32)/255; al=q[...,3:]; col=q[...,2::-1]
        if rim:
            d=cv2.distanceTransform((al[...,0]<.5).astype(np.uint8),cv2.DIST_L2,5); m=np.clip(k*N/Z+.5-d,0,1)[...,None]; im=im*(1-m)+np.array(hx(rim),np.float32)*m
        im=im*(1-al)+col
    return (np.clip(cv2.resize(im,(n,n),interpolation=cv2.INTER_AREA),0,1)*255+.5).astype(np.uint8)[...,::-1]
if __name__=='__main__': cv2.imwrite(sys.argv[2],render(int(sys.argv[1])))

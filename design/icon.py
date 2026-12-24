import numpy as np, cv2, sys
N=1024
y,x=np.mgrid[0:N,0:N].astype(np.float32); u=(x+.5)/N; v=(y+.5)/N
def hexc(h): return np.array([int(h[i:i+2],16)/255 for i in (1,3,5)],np.float32)
def lin(c): return np.where(c<=.04045,c/12.92,((c+.055)/1.055)**2.4)
def enc(c): c=np.clip(c,0,1); return np.where(c<=.0031308,c*12.92,1.055*np.maximum(c,1e-9)**(1/2.4)-.055)
M1=np.array([[.4122214708,.5363325363,.0514459929],[.2119034982,.6806995451,.1073969566],[.0883024619,.2817188376,.6299787005]],np.float32)
M2=np.array([[.2104542553,.793617785,-.0040720468],[1.9779984951,-2.428592205,.4505937099],[.0259040371,.7827717662,-.808675766]],np.float32)
I1=np.linalg.inv(M1); I2=np.linalg.inv(M2)
def lab(h): return M2@np.cbrt(M1@lin(hexc(h)))
def rgb(L): return enc(((L@I2.T)**3)@I1.T)
P,K,R,A,G,B,W=[lab(h) for h in ('#8A35F2','#E93AA6','#FF3D4A','#FFB224','#17CC86','#2490FF','#FFFFFF')]
RING=[P,K,R,A,G,B]
def ss(a,b,t): t=np.clip((t-a)/(b-a),0,1); return t*t*(3-2*t)
def ramp(t,cols,loop=False):            # smooth way through the colours
    n=len(cols); t=(t%1)*n if loop else np.clip(t,0,1)*(n-1)
    i=np.floor(t).astype(int); f=t-i; f=(f*f*(3-2*f)*.55+f*.45)[...,None]
    C=np.stack(cols); a=C[i%n]; b=C[(i+1)%n if loop else np.minimum(i+1,n-1)]
    return a*(1-f)+b*f
def mesh(pts,p=3.2):                    # every colour has its place, and they melt together
    w=0;s=0
    for (px,py,c) in pts:
        d=np.sqrt((u-px)**2+(v-py)**2)+.06; k=(1/d**p)[...,None]; s=s+k*c; w=w+k
    return s/w
def mix(a,b,m): return a*(1-m[...,None])+b*m[...,None]
def light(L,d): L=L.copy(); L[...,0]+=d; return L
px=1.2/N
def blur(m,s): return cv2.GaussianBlur(m.astype(np.float32),(0,0),s)
def rot(a,cx=.5,cy=.5): c,s=np.cos(a),np.sin(a); return (u-cx)*c+(v-cy)*s, -(u-cx)*s+(v-cy)*c

def corner():   # 1: a fat L that fills the tile; the light comes in at the top right
    # along the L: down the left side, round the corner, out at the right
    bx,by=.44,.56; r=.27
    dx,dy=np.maximum(bx+r-u,0),np.maximum(v-(by-r),0)
    ins=(u-bx).clip(-1,1); d=np.where((u<bx+r)&(v>by-r), r-np.hypot(dx,dy), np.minimum(u-bx,by-v))
    ang=np.arctan2(u-.92*0-.98, .02-v+1e-6)       # seen from the top right corner
    t=(np.arctan2(v-.02,.98-u)/ (np.pi/2)); 
    L=ramp(np.clip(t*1.02-.01,0,1),[P,K,R,A,G,B])
    L=light(L,.05*(1-np.hypot(u,1-v)))
    m=ss(-px,px,d)
    sh=blur(m,26); L=light(L,-.10*sh*(1-m)*0)
    cut=mix(np.broadcast_to(W,L.shape),np.broadcast_to(lab('#FFF3E2'),L.shape),np.clip(1.25-np.hypot(1-u,v)*1.5,0,1)*0+np.clip(np.hypot(1-u,v)*1.1,0,1)*.8)
    return mix(L,cut,m)

def silk():     # 2: five sheets of colour folded over each other
    L=ramp(u*.25+v*.1,[P,K])
    base=[(P,K),(K,R),(R,A),(A,G),(G,B)]
    a,b=rot(np.deg2rad(-38))
    for i,(c1,c2) in enumerate(base):
        off=-.52+i*.235
        w=.105*np.sin(a*5.2+i*.95+.4)+.035*np.sin(a*9+i*1.7)
        d=b-off-w
        m=ss(-px,px,d)
        g=ramp(np.clip(a*.85+.5+.25*np.sin(i),0,1),[c1,c2])
        g=light(g,.09*np.exp(-np.clip(d,0,1)*9)-.05*ss(.10,.30,d))
        s=blur(m,20); L=light(L,-.16*np.clip(s,0,1)*(1-m))
        L=mix(L,g,m)
    return L

def iris():     # 3: five blades that open round a point of light
    cx,cy=.5,.5; n=5
    X,Y=u-cx,v-cy; r=np.hypot(X,Y); L=None
    cols=[P,R,A,G,B]
    th=np.arctan2(Y,X)
    sw=th/(2*np.pi)+.52*np.sqrt(r+.004)+.1       # blades curve inwards
    t=(sw*n)%n; i=np.floor(t).astype(int); f=t-i
    C=np.stack(cols); nxt=C[(i+1)%n]; cur=C[i%n]
    BR=np.stack([lab(h) for h in ('#F03AA8','#FF7A2E','#8FD63C','#12BFD0','#5B4DFF')])
    k=(ss(-.1,1.1,f))[...,None]; nxt2=BR[i%n]
    L=cur*(1-k)+nxt2*k
    edge=np.minimum(f,1-f)*0+f
    L=light(L,-.15*np.exp(-f*r*26)*ss(.05,.16,r)+.06*ss(.55,1,f))
    # clean blade edges
    q=(1-f)*r*2*np.pi/n; m=1-ss(0,px*2.2,q); L=mix(L,nxt,m*.5)
    R0=.135; g=np.exp(-np.clip(r-R0,0,1)*15)
    L=mix(L,np.broadcast_to(W,L.shape),g*.45)
    return mix(L,np.broadcast_to(W,L.shape),1-ss(R0-px,R0+px,r))

def glow():     # 4: rings of light from the lower left corner
    cx,cy=.235,.765; r=np.hypot(u-cx,v-cy)
    cols=[A,R,K,P,B,G]; R0=.165; st=.158
    L=np.broadcast_to(lab('#FFFFFF'),u.shape+(3,)).copy()
    an=.5+((u-cx)-(cy-v))*.75
    for i in range(5):
        ri=R0+i*st; m=ss(ri-px,ri+px,r)
        c=ramp(np.clip(1-an,0,1),[cols[i],cols[(i+1)%6]])
        c=light(c,.05*np.exp(-np.clip(r-ri,0,1)*18))
        s=blur(1-m,16); L=mix(L,light(c,-.13*np.clip(s,0,1)*1.0),m)
    return L

def orb():      # 5: a lens in the middle that turns the colours round
    X,Y=u-.5,v-.5; r=np.hypot(X,Y); th=np.arctan2(Y,X)/(2*np.pi)
    bg=ramp(th+.62,RING,True)
    # softer towards the middle, so the colours melt
    bg=light(bg,.03)
    R0=.315
    a=X/R0; b=Y/R0
    inn=mesh([(.27,.30,B),(.55,.20,P),(.78,.40,K),(.72,.68,R),(.46,.80,A),(.24,.60,G)],3.6)
    e=ss(.55,1,r/R0); inn=light(inn,.07*e*np.clip(-b+.2,0,1)-.05*(1-e)*0)
    arc=np.exp(-((r/R0-.80)/.045)**2)*np.exp(-((np.arctan2(Y,X)+2.2)/.42)**2); inn=mix(inn,np.broadcast_to(W,inn.shape),arc*.85)
    m=1-ss(R0-px,R0+px,r)
    s=blur(m,26); s=np.roll(s,14,0); bg=light(bg,-.17*s)
    ring=np.exp(-((r-R0)/.006)**2); 
    L=mix(bg,inn,m); return mix(L,np.broadcast_to(W,L.shape),ring*.8)

ALL=[('1',corner),('2',silk),('3',iris),('4',glow),('5',orb)]
def squircle(n,e=4.6):
    yy,xx=np.mgrid[0:n,0:n]; a=np.abs((xx+.5)/n*2-1)**e+np.abs((yy+.5)/n*2-1)**e; return 1-ss(1-4.6*1.2/n*2,1+1.2/n,a.astype(np.float32))
if __name__=='__main__':
    for n,f in ALL:
        im=(np.clip(rgb(f().reshape(-1,3)).reshape(N,N,3),0,1)*255+.5).astype(np.uint8); cv2.imwrite(f'i{n}.png',im[...,::-1])

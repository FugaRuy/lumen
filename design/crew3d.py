import numpy as np, cv2, ctypes, cairosvg, math, sys
from concurrent.futures import ThreadPoolExecutor
import mk; from mk import hexc,lin,enc,squircle
T=512; L=ctypes.CDLL('/tmp/icons/rmz.so')
def sdf(body,soft=0):
    k=4; s=T*k; w=s/1.5
    svg=f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{-36+24} {-36+24} 72 72">{body}</svg>'
    a=cv2.imdecode(np.frombuffer(cairosvg.svg2png(bytestring=svg.encode(),output_width=s,output_height=s),np.uint8),-1)[...,3]
    if soft: a=cv2.GaussianBlur(a,(0,0),soft*s/72)
    m=(a>127).astype(np.uint8); d=cv2.distanceTransform(1-m,cv2.DIST_L2,5)-cv2.distanceTransform(m,cv2.DIST_L2,5)
    return cv2.resize(d.astype(np.float32)/w,(T,T),interpolation=cv2.INTER_AREA)
def rot(rx,ry,rz):
    rx,ry,rz=[math.radians(t) for t in (rx,ry,rz)]; c,s=math.cos,math.sin
    X=np.array([[1,0,0],[0,c(rx),-s(rx)],[0,s(rx),c(rx)]]); Y=np.array([[c(ry),0,s(ry)],[0,1,0],[-s(ry),0,c(ry)]]); Z=np.array([[c(rz),-s(rz),0],[s(rz),c(rz),0],[0,0,1]]); return Z@Y@X
poly=lambda p:'<polygon points="'+' '.join(f'{x},{y}' for x,y in p)+'"/>'
def ln(d,w): return f'<path d="{d}" fill="none" stroke="#000" stroke-width="{w}" stroke-linejoin="miter" stroke-linecap="butt"/>'
def star(rs,cx=24,cy=24,sx=1,sy=1,a0=-90):
    n=len(rs); return [(round(cx+r*sx*math.cos(math.radians(a0+360*i/n)),2),round(cy+r*sy*math.sin(math.radians(a0+360*i/n)),2)) for i,r in enumerate(rs)]
B1=[25,16.5,22,16,25.5,16.5,21.5,15.5,24,16,22.5,15.500,26,16.500,21.500,16,24.500,16,22,16]
def grow(rs,k): return [r+k for r in rs]
# layer: body, z centre, half depth, rounding, colour above, colour below, gloss, glow
OB={
 'tv':[(poly([(3,15),(8,11.500),(41,10),(46,14),(44.500,38),(40,42),(8,40.500),(4,36.500)]),0,.15,.045,'#2F62E6','#0E1B55',.5,0),
       (ln('M22 13 L11 -1',3.6)+ln('M25 13 L38 -3',3.6)+'<circle cx="11" cy="-1" r="3.3"/><circle cx="38" cy="-3" r="3.3"/>',-.02,.035,.03,'#C9D6F2','#7C8FC0',.8,0),
       (poly([(8.500,17.500),(33,15.600),(33.500,36.400),(9,35.400)]),.145,.03,.02,'#7DF3FF','#1C9BE8',1,.55),
       (poly([(37,17.500),(41.500,17.300),(41.300,21.800),(37.200,22)])+poly([(37.200,25),(41.200,24.900),(41,29.400),(37.300,29.300)]),.155,.03,.015,'#FFC04A','#F08A12',.8,.1)],
 'clap':[(poly([(4,20.500),(44,19),(42.500,41),(6,42.500)]),0,.10,.035,'#30364F','#0C0E18',.10,0),
       (poly([(3,16.500),(41,3.500),(43.500,10.500),(5,20.800)]),.0,.11,.03,'#30364F','#0F1220',.10,0),
       (poly([(8,14.900),(14,12.850),(17.800,17.200),(11.800,18.900)])+poly([(20,10.800),(26,8.750),(29.800,13.900),(23.800,15.600)])+poly([(32,6.700),(38,4.650),(41.500,10.700),(35.700,12.300)]),.10,.028,.014,'#FFC23D','#F58A10',.6,.12),
       (poly([(9,26.500),(39,25.300),(38.900,28.300),(9,29.500)])+poly([(9,33.500),(28,32.800),(28,35.800),(9,36.500)]),.095,.022,.012,'#FFC23D','#F58A10',.6,.1)],
 'book':[(poly([(1.500,12),(23,15),(25,15),(46.500,12),(46.500,40),(25,44),(23,44),(1.500,40)]),-.03,.07,.03,'#17A06C','#064B39',.5,0),
       (f'<path d="M23.200 14.500C17 9.500 10 9 6 9.3Q4 9.500 4 11.500V35Q4 37 6 36.900C11 36.500 18 37.500 23.200 41.500Z"/><path d="M24.800 14.500C31 9.500 38 9 42 9.3Q44 9.500 44 11.500V35Q44 37 42 36.900C37 36.500 30 37.500 24.800 41.500Z"/>',.05,.075,.045,'#FFF3D6','#E2BE86',.25,0),
       (ln('M28.500 19.500Q34 15.800 40 15.800',2.2)+ln('M28.500 25.500Q34 21.800 40 21.800',2.2)+ln('M28.500 31.500Q32 28.800 36 28.200',2.2)+ln('M8 15.800Q14 15.800 19.500 19.500',2.2)+ln('M8 21.800Q14 21.800 19.500 25.500',2.2),.12,.016,.008,'#0E8A5C','#0B6B49',.3,0)],
 'note':[('<path d="M19.6 9.500Q19.6 5 24 4L36 1Q41.500 -.2 41.500 5V8.500Q41.500 11.800 38.200 12.600L27.600 15.200V35H19.600Z"/><ellipse cx="17" cy="35.500" rx="11.200" ry="9.400" transform="rotate(-18 17 35.500)"/>',0,.115,.06,'#A247FF','#3A0AA0',1,.06)],
 'vid':[(poly([(2,11.500),(6.500,7.500),(42,9),(46.500,13),(45,37),(40.500,41),(7,39.500),(3,35.500)]),0,.12,.045,'#FF4538','#8E0622',.6,.03),
       (poly([(18,15.200),(35,24.700),(18.500,34)]),.115,.045,.022,'#FFFFFF','#FFDCD0',.6,.1)],
 'manga':[(poly(star(grow(B1,3),a0=-99)),-.04,.075,.02,'#2A1140','#130722',.15,0),
       (poly(star(B1,a0=-99)),.04,.085,.03,'#FF4FB0','#A80A6C',.6,.05),
       (poly([(20.500,11.500),(29,10.500),(26.500,27),(21.800,27.400)])+poly([(21.300,30.800),(26.700,30.200),(26.300,35.600),(21,36)]),.125,.05,.018,'#FFFFFF','#FFE6F4',.5,.12)]}
# how far the corners of each part are rounded (the shapes are drawn 48 wide)
SOFT={'tv':[4.2,1.0,2.6,1.5],'clap':[3.2,1.9,.9,.9],'book':[2.0,.55,.5],'note':[1.25],'vid':[4.4,2.0],'manga':[1.5,1.35,1.3]}
CREW=[ # name, x, y, z, size, rx, ry, rz
 ('tv',-.118,-.128,.07,.300,10,18,-9),('clap',.112,-.140,.085,.285,6,-16,10),
 ('manga',.178,.048,.125,.262,-4,-12,8),('book',-.172,.060,.125,.292,-12,18,-9),
 ('vid',.082,.158,.185,.262,-10,-12,7),('note',-.036,.022,.245,.305,-4,14,8)]
def bg(n,Z=1):
    src=open('mk.py').read().replace('N=1024',f'N={n}',1); src=src.replace('u=(x+.5)/N; v=(y+.5)/N',f'u=((x+.5)/N-.5)*{Z}+.5; v=((y+.5)/N-.5)*{Z}+.5'); ns={'__name__':'b'}; exec(src,ns); a=src.index('def iris()'); b=src.index('def glow()')
    d=src[a:b].replace('def iris()','def ip()'); d=d[:d.index('    R0=.135')]+'    return L\n'; exec(d,ns)
    im=ns['lin'](np.clip(ns['rgb'](ns['ip']().reshape(-1,3)).reshape(n,n,3),0,1)).astype(np.float32)
    y,x=np.mgrid[0:n,0:n].astype(np.float32); r=np.hypot((x+.5)/n-.5,(y+.5)/n-.5)[...,None]*Z
    lum=im.mean(-1,keepdims=True); im=np.clip(lum+(im-lum)*1.12,0,None)
    im*=.92-.62*np.clip((r-.18)/.52,0,1)**1.25
    return im+np.array([1,.93,.80],np.float32)*(.80*np.exp(-(r/.25)**2))
def render(n=1024,aa=2,crew=CREW,Z=1):
    ctypes.c_float.in_dll(L,'Z').value=Z
    S=[];P=[];M=[]
    for o,(k,x,y,z,s,rx,ry,rz) in enumerate(crew):
        R=rot(rx,ry,rz); M+=[*R.reshape(-1),x,y,z,s,.85*s,0,0]
        for j,(b,zc,h,r,c1,c2,gl,em) in enumerate(OB[k]):
            S.append(sdf(b,SOFT[k][j])); r=min(r*1.9,h*.98); P+=[o,zc,h,r,*lin(hexc(c1)),*lin(hexc(c2)),gl,em,0,0]
    S=np.ascontiguousarray(np.stack(S),np.float32); P=np.array(P,np.float32); M=np.array(M,np.float32); G=np.ascontiguousarray(bg(n,Z),np.float32); out=np.zeros((n,n,3),np.float32)
    f=lambda a:a.ctypes.data_as(ctypes.c_void_p); st=16
    def go(y): L.render(n,aa,len(S),len(crew),f(S),f(P),f(M),f(G),f(out),y,min(n,y+st))
    go(0)
    with ThreadPoolExecutor(2) as ex: list(ex.map(go,range(st,n,st)))
    hi=np.clip(out-.95,0,2); out=out+cv2.GaussianBlur(hi,(0,0),n*.012/Z)*.35
    out=out*(1+out/6.)/(1+out*.42)*1.18
    e=np.clip(enc(out),0,1.2); g=e.mean(-1,keepdims=True); e=g+(e-g)*1.16; e=e+(e-.5)*.10*(1-np.abs(2*e-1)); return (np.clip(e,0,1)*255+.5).astype(np.uint8)[...,::-1]
if __name__=='__main__':
    # Android shows the middle 72 of 108 dp and cuts it in the phone's own shape
    im=render(int(sys.argv[1]),3,Z=1.5); cv2.imwrite(sys.argv[2],im)

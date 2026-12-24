import fam, numpy as np, cv2, cairosvg, math
from fam import *
def one(x,s): 
    b=cairosvg.svg2png(bytestring=f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48">{x}</svg>'.encode(),output_width=s,output_height=s)
    return cv2.imdecode(np.frombuffer(b,np.uint8),cv2.IMREAD_UNCHANGED)[...,3]
def raster(d,s=640,pad=170):
    body=one(d[0],s); f=cv2.copyMakeBorder(body,pad,pad,pad,pad,cv2.BORDER_CONSTANT)
    a=(body.astype(np.float32)*(1-one(d[1],s)/255.)).astype(np.uint8) if d[1] else body
    return cv2.copyMakeBorder(a,pad,pad,pad,pad,cv2.BORDER_CONSTANT),f
def doc(body,holes): return (body,holes)
K='fill="#000"'; ln=lambda d,w=2.6,c="#000":f'<path d="{d}" fill="none" stroke="{c}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round"/>'
def face(x,y,g=4.6,s=1,smile=True): return f'<ellipse cx="{x-g}" cy="{y}" rx="{2.1*s}" ry="{2.9*s}" {K}/><ellipse cx="{x+g}" cy="{y}" rx="{2.1*s}" ry="{2.9*s}" {K}/>'+(ln(f"M{x-2.9*s} {y+5.2*s} Q{x} {y+8.6*s} {x+2.9*s} {y+5.2*s}",2.1*s) if smile else '')
burst=' '.join(f"{'M' if i==0 else 'L'}{24+(21.5 if i%2==0 else 14.8)*math.cos(math.pi*i/10-math.pi/2):.2f} {23+(19.5 if i%2==0 else 13.6)*math.sin(math.pi*i/10-math.pi/2):.2f}" for i in range(20))+'Z'
tvb='<rect x="4" y="14" width="40" height="28" rx="6"/>'+ln("M15.5 4.5 L24 14 L32.5 4.5",3.4)
clap='<path d="M5 20h38v17a5 5 0 0 1-5 5H10a5 5 0 0 1-5-5z"/><rect x="4.2" y="8" width="38" height="8.6" rx="2.4" transform="rotate(-11 6 16)"/>'
claph=''.join(f'<path d="M{x} 6 l5 0 l-4.6 12 l-5 0z" transform="rotate(-11 6 16)" {K}/>' for x in (13,23,33,43))
book='<path d="M24 13.2C19.5 9 12.5 8 6 9.2A2.6 2.6 0 0 0 4 11.8v24.4a2.4 2.4 0 0 0 2.9 2.4C13 37.4 19.6 38.6 24 42.2c4.4-3.6 11-4.8 17.1-3.6A2.4 2.4 0 0 0 44 36.2V11.8a2.6 2.6 0 0 0-2-2.6C35.500 8 28.500 9 24 13.200z"/>'
note='<path d="M20.500 5.500A2.500 2.500 0 0 1 23 3h11.500A2.500 2.500 0 0 1 37 5.500v5a2.500 2.500 0 0 1-2.500 2.500H27v20.500z"/><circle cx="17.500" cy="34" r="10"/>'
vid='<rect x="3.500" y="9" width="41" height="30" rx="8"/>'
S={ # without faces
 'tv':doc(tvb,f'<rect x="9" y="19" width="22" height="18" rx="3.500" {K}/><circle cx="37.300" cy="23.500" r="2.300" {K}/><circle cx="37.300" cy="31" r="2.300" {K}/>'),
 'clap':doc(clap,claph), 'book':doc(book,ln("M24 14.500V41",2.6)+ln("M29.500 19.500Q34 17.600 38.500 18",2.3)+ln("M29.500 26Q34 24.100 38.500 24.500",2.3)),
 'note':doc(note,''), 'vid':doc(vid,f'<path d="M20 17.600v12.800a1 1 0 0 0 1.500.9l10.400-6.400a1 1 0 0 0 0-1.800L21.500 16.700a1 1 0 0 0-1.500.9z" {K}/>'),
 'manga':doc(f'<path d="{burst}" stroke="#000" stroke-width="2.600" stroke-linejoin="round"/>',f'<rect x="21.900" y="12.500" width="4.200" height="13" rx="2.100" {K}/><circle cx="24" cy="30.600" r="2.500" {K}/>')}
F={ # with faces
 'tv':doc(tvb,face(24,25.500,6,1.15)), 'clap':doc(clap,claph+face(24,27.500,5.500,1.05)), 'book':doc(book,ln("M24 14.500V19M24 37V41",2.2)+face(24,23.500,7,1.1)),
 'note':doc(note,face(17.500,32,3.600,.92)), 'vid':doc(vid,face(24,20.500,7.500,1.1,False)+f'<path d="M21 26v8a.8.8 0 0 0 1.200.7l6.600-4a.8.8 0 0 0 0-1.400L22.200 25.300A.8.8 0 0 0 21 26z" {K}/>'),
 'manga':doc(f'<path d="{burst}" stroke="#000" stroke-width="2.600" stroke-linejoin="round"/>',face(24,20.500,4.800,1.1))}
def use(D):
    fam.glyph=lambda n,s=640,pad=170: raster(D[n],s,pad)
# blades without jagged edges: drawn twice as large
src=open('mk.py').read().replace('N=1024','N=2048',1); ns={'__name__':'big'}; exec(src,ns); a=src.index('def iris()'); b=src.index('def glow()')
bd=src[a:b].replace('def iris()','def ip()'); bd=bd[:bd.index('    R0=.135')]+'    return L\n'; exec(bd,ns)
big=ns['lin'](np.clip(ns['rgb'](ns['ip']().reshape(-1,3)).reshape(2048,2048,3),0,1)); BL=cv2.resize(big.astype(np.float32),(N,N),interpolation=cv2.INTER_AREA)
r=np.hypot(u-.5,v-.5); g=(np.exp(-(r/.30)**2*1.3)*.35)[...,None]; BL=BL*(1-g)+g
def comp(crew,D,out=56,shadow=.34):
    use(D); im=BL.copy()
    for (n,col,size,ang,cx,cy) in crew:
        G0,O0=fam.sticker(n,out); G=place(G0,size,ang,cx,cy); O=place(O0,size,ang,cx,cy); SS=np.roll(cv2.GaussianBlur(O,(0,0),13),9,0)
        im=im*(1-shadow*np.clip(SS,0,1)*(1-O))[...,None]; im=im*(1-O[...,None])+O[...,None]; im=im*(1-G[...,None])+lin(hexc(col))*G[...,None]
    return (np.clip(enc(im),0,1)*255+.5).astype(np.uint8)[...,::-1]
P1=[('tv',c['b'],262,-10,.405,.375),('clap',c['a'],250,12,.605,.375),('manga',c['k'],250,15,.675,.545),('book',c['g'],252,-9,.330,.560),('vid',c['r'],238,6,.565,.640),('note',c['p'],264,10,.490,.515)]
P2=[('tv',c['b'],272,-11,.400,.365),('clap',c['a'],262,13,.610,.372),('manga',c['k'],262,14,.690,.550),('book',c['g'],262,-9,.315,.565),('vid',c['r'],246,6,.572,.655),('note',c['p'],272,9,.468,.520)]
if __name__=='__main__':
    A1=comp(P1,S); B1=comp(P2,F); cv2.imwrite('3a.png',A1); cv2.imwrite('3b.png',B1)
    sq=440; w=2*sq+3*60; cv=np.full((60+sq+90+170,w,3),(28,20,17),np.uint8).astype(np.float32)
    def put(im,s,x,y):
        a=squircle(s)[...,None]; q=cv2.resize(im,(s,s),interpolation=cv2.INTER_AREA).astype(np.float32); cv[y:y+s,x:x+s]=cv[y:y+s,x:x+s]*(1-a)+q*a
    T=[]
    for i,im in enumerate((A1,B1)): put(im,sq,60+i*(sq+60),60); put(im,130,60+i*(sq+60)+155,60+sq+100); T.append(('3'+'AB'[i],(60+i*(sq+60)+sq//2-34,60+sq+66)))
    cv=cv.astype(np.uint8)
    for t,p in T: cv2.putText(cv,t,p,cv2.FONT_HERSHEY_DUPLEX,1.7,(240,240,240),3,cv2.LINE_AA)
    cv2.imwrite('Lumen icon 3.png',cv)

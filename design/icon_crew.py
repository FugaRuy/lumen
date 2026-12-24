import numpy as np, cv2, cairosvg, re, sys
import mk
from mk import *
D='/tmp/ic/node_modules/@material-symbols/svg-600/rounded/'
def glyph(n,s=640,pad=170):
    svg=open(D+n+'-fill.svg').read()
    b=cairosvg.svg2png(bytestring=svg.encode(),output_width=s,output_height=s)
    a=cv2.imdecode(np.frombuffer(b,np.uint8),cv2.IMREAD_UNCHANGED)[...,3]
    a=cv2.copyMakeBorder(a,pad,pad,pad,pad,cv2.BORDER_CONSTANT)
    c,_=cv2.findContours((a>127).astype(np.uint8),cv2.RETR_EXTERNAL,cv2.CHAIN_APPROX_NONE)
    f=np.zeros_like(a); cv2.drawContours(f,c,-1,255,-1)
    return a,f
def sticker(n,out):
    a,f=glyph(n); k=cv2.getStructuringElement(cv2.MORPH_ELLIPSE,(2*out+1,2*out+1))
    o=cv2.GaussianBlur(cv2.dilate(f,k),(0,0),2.2); o=np.clip((o.astype(np.float32)-90)*255/75,0,255).astype(np.uint8)
    return a.astype(np.float32)/255,o.astype(np.float32)/255
def place(m,size,ang,cx,cy):
    h=m.shape[0]; s=size/640
    M=cv2.getRotationMatrix2D((h/2,h/2),ang,s); M[0,2]+=cx*N-h/2; M[1,2]+=cy*N-h/2
    big=cv2.GaussianBlur(m,(0,0),max(.01,.45/s-.3)) if s<.8 else m
    return cv2.warpAffine(big,M,(N,N),flags=cv2.INTER_AREA)
def blades():
    global_white=False
    X,Y=u-.5,v-.5; L=iris_plain(); r=np.hypot(X,Y)
    g=np.exp(-(r/.30)**2*1.3); return mix(L,np.broadcast_to(W,L.shape),g*.35)
src=open('mk.py').read(); a=src.index('def iris()'); b=src.index('def glow()')
body=src[a:b].replace('def iris()','def iris_plain()')
i=body.index('    R0=.135'); body=body[:i]+'    return L\n'
exec(body)
def compose(crew,out=62,shadow=.34):
    im=lin(np.clip(rgb(blades().reshape(-1,3)).reshape(N,N,3),0,1))
    for (n,col,size,ang,cx,cy) in crew:
        g,o=sticker(n,out); G=place(g,size,ang,cx,cy); O=place(o,size,ang,cx,cy)
        S=np.roll(cv2.GaussianBlur(O,(0,0),13),9,0)
        im=im*(1-shadow*np.clip(S,0,1)*(1-O))[...,None]
        im=im*(1-O[...,None])+O[...,None]
        c=lin(hexc(col)) if isinstance(col,str) else col
        im=im*(1-G[...,None])+c*G[...,None]
    return (np.clip(enc(im),0,1)*255+.5).astype(np.uint8)[...,::-1]
c=dict(p='#7A2BE8',k='#E0309A',r='#F5303F',a='#F09A00',g='#0FAF72',b='#1C7DF2')
CREW=[('live_tv',c['b'],262,-9,.415,.375),('movie',c['a'],250,13,.605,.385),
   ('manga',c['k'],236,-17,.665,.545),('menu_book',c['g'],262,8,.335,.555),
   ('smart_display',c['r'],240,-5,.555,.625),('music_note',c['p'],268,14,.475,.51)]
if __name__=='__main__':
    cv2.imwrite('fA.png',compose(CREW))

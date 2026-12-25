"""Everything the phone shows of Lumen's icon, from crew.py: python3 phone.py
   ic_back + ic_crew  the icon in two layers (the swirl, and the family in front of it)
   ic_mono            in one colour: Samsung's "Apply palette to app icons", themed icons
   ic_notif           notifications (24 dp, so only the TV with the note)
   logo.png           inside the app"""
import math, numpy as np, cv2, cairocffi as cairo, crew
from PIL import Image
RES='../android/app/src/main/res/'

def layer(name,x,y,s,a,N,Z,pen=crew.Pen):
    f=cairo.ImageSurface(cairo.FORMAT_ARGB32,N,N); c=cairo.Context(f)
    c.translate(N/2+x*N/Z,N/2+y*N/Z); c.rotate(math.radians(a)); c.scale(s*N/Z,s*N/Z); crew.OB[name](pen(c)); f.flush()
    return np.frombuffer(f.get_data(),np.uint8).reshape(N,N,4).astype(np.float32)/255
def family(n,Z=1.5,aa=3):
    """Only the family, with its edge, see-through around it."""
    N=n*aa; im=np.zeros((N,N,3),np.float32); al=np.zeros((N,N,1),np.float32)
    for o in crew.CREW:
        q=layer(*o,N,Z); a=q[...,3:]
        d=cv2.distanceTransform((a[...,0]<.5).astype(np.uint8),cv2.DIST_L2,5); m=np.clip(crew.RIM*N/Z+.5-d,0,1)[...,None]
        im=im*(1-m)+np.array(crew.hx(crew.INK),np.float32)*m; al=al*(1-m)+m
        im=im*(1-a)+q[...,2::-1]; al=al*(1-a)+a
    im=cv2.resize(im,(n,n),interpolation=cv2.INTER_AREA); al=cv2.resize(al,(n,n),interpolation=cv2.INTER_AREA)[...,None]
    return Image.fromarray((np.clip(np.concatenate([im/np.maximum(al,1e-4),al],2),0,1)*255+.5).astype(np.uint8),'RGBA')
def swirl(n,Z=1.5): return Image.fromarray((np.clip(cv2.resize(crew.bg(n*3,Z),(n,n),interpolation=cv2.INTER_AREA),0,1)*255+.5).astype(np.uint8))

class Mono(crew.Pen):
    """Shapes white, what's drawn on them black (a hole)."""
    HOLES={'#8FF0FF','#C9F8FF','#FFC23D'}
    def fill(s,col): super().fill('#000000' if col in s.HOLES else '#FFFFFF')
    def poly(s,pts,col,r): super().poly(pts,None,r); crew.Pen.fill(s,'#FFFFFF' if col=='#FF3E9E' else '#000000')
    def line(s,pts,w,col): super().line(pts,w if col!='#0E9F6B' and col!='#7FCFB1' else .075,'#000000' if col in('#0E9F6B','#7FCFB1') else '#FFFFFF')
    def dot(s,x,y,r,col): super().dot(x,y,r,'#000000' if (col=='#FFFFFF' and abs(y-.19)<.001) else col)
def silhouette(N,Z,who,gap):
    out=np.zeros((N,N),np.float32)
    for o in who:
        q=layer(*o,N,Z,Mono); a=q[...,3]
        d=cv2.distanceTransform((a<.5).astype(np.uint8),cv2.DIST_L2,5)
        out[d<gap*N/Z]=0; out=out*(1-a)+q[...,0]
        if o[0]=='book':                      # the fold between the pages
            f=cairo.ImageSurface(cairo.FORMAT_ARGB32,N,N); c=cairo.Context(f); c.translate(N/2+o[1]*N/Z,N/2+o[2]*N/Z); c.rotate(math.radians(o[4])); c.scale(o[3]*N/Z,o[3]*N/Z)
            crew.Pen(c).line([(0,-.2),(0,.34)],.05,'#FFFFFF'); f.flush(); out=out*(1-np.frombuffer(f.get_data(),np.uint8).reshape(N,N,4)[...,3]/255.)
    return out
def vector(mask,size,note):
    """The picture as shapes Android can colour."""
    k=size/mask.shape[0]; cs,_=cv2.findContours((cv2.GaussianBlur(mask,(0,0),1.5)>.5).astype(np.uint8),cv2.RETR_CCOMP,cv2.CHAIN_APPROX_NONE); d=''
    for c in cs:
        if cv2.contourArea(c)<(mask.shape[0]/400)**2*4: continue
        p=cv2.approxPolyDP(c,mask.shape[0]/2600,True)[:,0]*k; d+='M'+' '.join(f'{x:.2f},{y:.2f}' for x,y in p)+'Z'
    return f'<?xml version="1.0" encoding="utf-8"?>\n<!-- {note} Drawn by design/phone.py -->\n<vector xmlns:android="http://schemas.android.com/apk/res/android"\n    android:width="{size}dp" android:height="{size}dp" android:viewportWidth="{size}" android:viewportHeight="{size}">\n    <path android:fillColor="#FFFFFFFF" android:fillType="evenOdd" android:pathData="{d}" />\n</vector>\n'
if __name__=='__main__':
    for f,n in (('mipmap-xhdpi',216),('mipmap-xxxhdpi',432)):
        swirl(n).save(f'{RES}{f}/ic_back.webp',quality=90,method=6); family(n).save(f'{RES}{f}/ic_crew.webp',quality=95,method=6)
    m=silhouette(2592,1.36,crew.CREW,.016); open(RES+'drawable/ic_mono.xml','w').write(vector(m,108,"Lumen's icon in one colour, for themed icons."))
    small=[('tv',-.05,.02,.80,-6),('note',.20,.16,.60,7)]
    t=silhouette(2400,1.0,small,.045); open(RES+'drawable/ic_notif.xml','w').write(vector(t,24,"Lumen in notifications."))
    # inside the app: with round corners, like on the home screen
    n=384; a=swirl(n,1.0).convert('RGBA'); a.alpha_composite(family(n,1.0)); y,x=np.mgrid[0:n,0:n]; r=n*.27; dx=np.maximum(np.maximum(r-x-.5,x+.5-n+r),0); dy=np.maximum(np.maximum(r-y-.5,y+.5-n+r),0)
    a.putalpha(Image.fromarray((np.clip(r-np.hypot(dx,dy)+.5,0,1)*255).astype(np.uint8))); a.save('../app/ui/icons/logo.png',optimize=True)
    # to look at
    pv=Image.new('RGB',(1300,330),'#808080'); g=swirl(432).convert('RGBA'); g.alpha_composite(family(432)); q=g.crop((72,72,360,360)); pv.paste(q,(20,20)); pv.paste(a.resize((288,288)),(330,20),a.resize((288,288)))
    mm=Image.fromarray((np.clip(cv2.resize(m[432:2160,432:2160],(288,288),interpolation=cv2.INTER_AREA),0,1)*255).astype(np.uint8)); th=Image.new('RGB',(288,288),'#3d2b63'); th.paste('#dcc8ff',(0,0),mm); pv.paste(th,(640,20))
    for i,s in enumerate((200,90)): u=Image.fromarray((np.clip(cv2.resize(t,(s,s),interpolation=cv2.INTER_AREA),0,1)*255).astype(np.uint8)); w=Image.new('RGB',(s,s),'#222222'); w.paste('white',(0,0),u); pv.paste(w,(950+i*210,20))
    pv.save('/tmp/s/icons.png')

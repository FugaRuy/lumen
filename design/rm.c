// renders extruded shapes with bevels, soft shadows, occlusion, a warm key light and a cool rim light
#include <math.h>
#include <stdlib.h>
#include <string.h>
typedef struct {float x,y,z;} V; 
static inline V v(float a,float b,float c){V r={a,b,c};return r;} static inline V add(V a,V b){return v(a.x+b.x,a.y+b.y,a.z+b.z);} static inline V sub(V a,V b){return v(a.x-b.x,a.y-b.y,a.z-b.z);} static inline V mul(V a,float s){return v(a.x*s,a.y*s,a.z*s);} static inline float dot(V a,V b){return a.x*b.x+a.y*b.y+a.z*b.z;} static inline V nrm(V a){return mul(a,1/sqrtf(dot(a,a)+1e-12f));} static inline V had(V a,V b){return v(a.x*b.x,a.y*b.y,a.z*b.z);} static inline float cl(float x){return x<0?0:x>1?1:x;}
#define T 512
// per layer: obj, sdf[T*T] (shape units, shape spans -0.75..0.75), z centre, half depth, round, top rgb, bottom rgb, gloss, glow
float Z=1; int NL,NO; float *S; float *P; float *M; // P: 14 per layer; M: 16 per object: R(9) pos(3) scale boundradius
static float samp(int l,float x,float y){ float u=(x/1.5f+.5f)*(T-1),w=(y/1.5f+.5f)*(T-1); float ex=0; float cu=u<0?0:u>T-1.001f?T-1.001f:u,cw=w<0?0:w>T-1.001f?T-1.001f:w; ex=hypotf(u-cu,w-cw)*1.5f/(T-1); int i=cu,j=cw; float fx=cu-i,fy=cw-j; float*s=S+l*T*T+j*T+i; return (s[0]*(1-fx)+s[1]*fx)*(1-fy)+(s[T]*(1-fx)+s[T+1]*fx)*fy+ex; }
static V tol(int o,V p){ float*m=M+o*16; V q=mul(sub(p,v(m[9],m[10],m[11])),1/m[12]); return v(m[0]*q.x+m[3]*q.y+m[6]*q.z,m[1]*q.x+m[4]*q.y+m[7]*q.z,m[2]*q.x+m[5]*q.y+m[8]*q.z); }
static float map(V p,int*id){ float best=p.z+.0f; int bi=-1; int lo=-1; V q=v(0,0,0); float bd=0,sc=1;
 for(int l=0;l<NL;l++){ float*a=P+l*14; int o=(int)a[0]; if(o!=lo){lo=o; float*m=M+o*16; V c=sub(p,v(m[9],m[10],m[11])); bd=sqrtf(dot(c,c))-m[13]; sc=m[12]; if(bd<best) q=tol(o,p);} if(bd>=best) continue;
  float d=samp(l,q.x,q.y); float dz=fabsf(q.z-a[1])-a[2]; float r=a[3]; float wx=d+r,wy=dz+r; float in=fmaxf(wx,wy); if(in>0)in=0; float ox=wx>0?wx:0,oy=wy>0?wy:0; float e=(in+sqrtf(ox*ox+oy*oy)-r)*sc; if(e<best){best=e;bi=l;} }
 if(id)*id=bi; return best; }
static V normal(V p){ float e=.0011f; float c=map(v(p.x+e,p.y-e,p.z-e),0),d=map(v(p.x-e,p.y-e,p.z+e),0),f=map(v(p.x-e,p.y+e,p.z-e),0),g=map(v(p.x+e,p.y+e,p.z+e),0); return nrm(v(c-d-f+g,-c-d+f+g,-c+d-f+g)); }
static float shadow(V p,V l,float k,float mx){ float r=1,t=.012f; for(int i=0;i<70&&t<mx;i++){ float h=map(add(p,mul(l,t)),0); if(h<.0006f)return 0; float q=k*h/t; if(q<r)r=q; t+=h<.008f?.008f:h>.06f?.06f:h; } return r*r*(3-2*r); }
static float ao(V p,V n){ float o=0,s=1; for(int i=1;i<=6;i++){ float h=.016f*i*i*.55f; o+=(h-map(add(p,mul(n,h)),0))*s; s*=.72f; } return cl(1-2.6f*o); }
void render(int n,int aa,int nl,int no,float*s,float*p,float*m,float*bg,float*out,int y0,int y1){ NL=nl;NO=no;S=s;P=p;M=m;
 V key=nrm(v(-.52f,-.72f,1.05f)), rim=nrm(v(.75f,.35f,.28f)), fill=nrm(v(.2f,-.2f,1));
 for(int y=y0;y<y1;y++)for(int x=0;x<n;x++){ V acc=v(0,0,0);
  for(int k=0;k<aa*aa;k++){ float fx=((x+(k%aa+.5f)/aa)/n-.5f)*Z,fy=((y+(k/aa+.5f)/aa)/n-.5f)*Z; V ro=v(fx*.62f,fy*.62f,2.2f),rd=nrm(sub(v(fx,fy,0),ro)); float t=1.2f; int id=-1; for(int i=0;i<130;i++){ float d=map(add(ro,mul(rd,t)),&id); if(d<.0005f)break; t+=d*.92f; if(t>4)break; }
   V q=add(ro,mul(rd,t)); V col;
   if(id<0){ int bx=(q.x/Z+.5f)*n,by=(q.y/Z+.5f)*n; bx=bx<0?0:bx>=n?n-1:bx; by=by<0?0:by>=n?n-1:by; float*b=bg+(by*n+bx)*3; q.z=0; float sh=shadow(add(q,v(0,0,.002f)),key,4.5f,.8f),a=ao(q,v(0,0,1)); float f=0.36f+.64f*sh; f*=.45f+.55f*a; col=v(b[0]*powf(f,.92f),b[1]*powf(f,1.05f),b[2]*powf(f,.86f)); }
   else { float*a=P+id*14; int o=(int)a[0]; V n_=normal(q); V lq=tol(o,q); float g=cl(lq.y/1.0f+.5f); V base=v(a[4]*(1-g)+a[7]*g,a[5]*(1-g)+a[8]*g,a[6]*(1-g)+a[9]*g); float*mm=M+o*16; V fz=v(mm[2],mm[5],mm[8]); float side=1-cl((dot(n_,fz)-.15f)/.5f); base=v(base.x*(1-.50f*side),base.y*(1-.58f*side),base.z*(1-.34f*side));
    float nl_=cl(dot(n_,key)); float sh=nl_>0?shadow(add(q,mul(n_,.004f)),key,11,.8f):0; float a_=ao(q,n_); V h=nrm(sub(key,rd)); float sp=powf(cl(dot(n_,h)),a[10]*90+14)*a[10]*sh; float rl=powf(cl(1+dot(n_,rd)),2.2f)*cl(dot(n_,rim)*1.4f+.25f); float fl=cl(dot(n_,fill));
    V lit=add(mul(v(1.34f,1.19f,.97f),nl_*sh*1.30f),mul(v(.26f,.27f,.52f),(.42f+.58f*fl)*a_)); col=had(base,lit); col=add(col,mul(v(1,.97f,.9f),sp*1.1f)); col=add(col,mul(v(.45f,.85f,1.15f),rl*.85f*a_)); col=add(col,mul(base,a[11])); }
   acc=add(acc,col); }
  float w=1.f/(aa*aa); float*o_=out+(y*n+x)*3; o_[0]=acc.x*w;o_[1]=acc.y*w;o_[2]=acc.z*w; } }

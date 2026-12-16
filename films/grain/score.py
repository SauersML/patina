import sys,os; H=os.path.dirname(os.path.abspath(__file__)); sys.path[:0]=[H+'/../tools',H]
from score import *; import piece as P
B=H+'/build/'; os.makedirs(B,exist_ok=True)
use=list(range(50))+[60,65,68,71,87,88,90]; NM=len(use); pos={m:i for i,m in enumerate(use)}
M=np.memmap(B+'modes.f32','<f4','r').reshape(-1,512,512); lam=np.loadtxt(B+'lambda.txt')
if not os.path.exists(B+'used.f32') or os.path.getsize(B+'used.f32')!=NM*512*512*4: M[use].tofile(B+'used.f32')
open(B+'paths.inc','w').write(f'%define P_MODES "{B}used.f32"\n%define NM {NM}\n')
L=Lanes(P.SEC); t=L.t; amp=np.zeros((NM,L.n))
# ---- what is ringing: bowed modes hold, struck ones fall away faster the higher they are
for s,d,_,m,v,a,r in P.BOW: amp[pos[m]]=np.maximum(amp[pos[m]],(2.85 if s>100 else 1.7)*v*keys(t,(s,0),(s+a,1),(s+d-r,1),(s+d,0)))
def hit(tt,v,x,y,hard,k,tau):
    j,i=int(np.clip(y,0,.999)*512),int(np.clip(x,0,.999)*512); f=np.sqrt(lam[use]/lam[0]); w=M[use,j,i]*np.exp(-(f/(3+9*hard))**2/2)
    d=t-tt; e=np.where(d>=-1/30,np.exp(-np.maximum(d,0)[None]/(tau/(1+.12*f[:,None]))),0); amp[:]=np.sqrt(amp**2+(k*v*w[:,None]*e)**2)
for g in P.GONG+P.END: hit(g[0],g[2],g[3],g[4],max(g[5],.35),.62 if 12<g[0]<50 else .22 if g[0]==107.5 else .10,.5)
for h in P.HIT: hit(h[0],h[2],h[3],h[4],h[5],dict(deep=.62,mid=.46,high=.40,tiny=.34)[h[6]],.16)
for g in P.ROLL: hit(g[0],g[2],g[3],g[4],g[5],.55,.35)
for g in P.BIG: hit(g[0],g[2],g[3],g[4],.8,1.5,4.5)
for m in (2,7,17,34): amp[pos[m]]=np.maximum(amp[pos[m]],.16*keys(t,(107.2,0),(107.8,1),(110.5,.8),(113.5,0)))   # the bow's first scrape shakes the middle clean
for i in range(NM): L.add(f'amp{i}',amp[i])
C=P.CLIMAX; boom=np.where(t>=C-1/30,np.exp(-np.maximum(t-C,0)/3.6),0)
L.add('drive',1-.42*keys(t,(115,0),(123,1))); L.add('vmax',4.2+5.3*boom); L.add('hop',2.1+1.3*keys(t,(54,0),(86,1),(105,1),(109,0))+4.*boom); L.add('spread',.33-.17*keys(t,(52,0),(56,1),(104,1),(110,0))); L.add('deal',1.0-.8*boom)
NG=640*1024; NP=430*1024
L.add('poured',np.where(t<1.2,0,1+np.clip((t-2.4)/2.6,0,1)**2*60+np.clip((t-4.0)/6.5,0,1)**1.7*(NP-61)+np.clip((t-60)/20,0,1)*(NG-NP)))
w=np.clip((t-2)/4,0,1); L.add('refill',.0016*keys(t,(99.2,0),(100.5,1),(106,1),(107.5,0))); L.add('pour_h',np.where(t<90,1.5,2.6)); L.add('pour_x',np.where(t<50,1,.3)*.40*w*np.sin(t*2.1)); L.add('pour_y',.40*w*np.cos(t*1.7)); L.add('pour_s',np.where(t<50,.006+.64*w**1.5,.75))
# ---- shots: (start, eye0, eye1, target0, target1, fov0, fov1, aperture, focus (None = target), lamp0, lamp1, key, samples, glint)
back=(-2.2,2.6,1.15); side=(-2.9,.5,.85); con=(.6,3.0,.75)
S=[(0,   (.07,-.27,.075),(.28,-.75,.30),(0,0,.004),(0,-.05,.0),22,30,.0030,None,(-1.6,1.9,.9),back,3.2,16,5),
   (9.6, (.45,-1.95,1.25),(-.35,-1.55,1.45),(0,-.10,-.03),(0,-.06,-.04),46,43,.004,None,back,back,3.4,10,16),
   (22,  (-.95,-.75,.20),(-.35,-1.02,.24),(.05,.05,0),(.18,.02,0),34,34,.008,.85,(-1.6,2.6,.8),(-.6,2.8,.8),3.2,12,10),
   (30,  (.02,-.62,.17),(.20,-.55,.15),(.0,-.22,0),(.10,-.20,0),24,24,.0032,None,back,(-1.8,2.6,.9),3.2,16,4),
   (41,  (.0,-.35,3.0),(.0,-.02,2.75),(0,0,0),(0,0,0),42,41,.0,None,side,side,3.8,8,22),
   (54,  (.62,-.70,.22),(.38,-.86,.27),(.05,-.08,0),(-.02,.02,0),38,38,.007,.72,back,back,3.4,12,10),
   (66,  (-.30,-.70,.13),(-.20,-.62,.12),(.0,-.1,.01),(.05,-.1,.02),30,28,.0045,.52,con,con,3.2,16,5),
   (76,  (-1.6,-1.5,1.1),(-1.15,-1.75,1.0),(0,-.05,0),(0,0,.02),40,38,.004,None,con,con,3.4,10,14),
   (88,  (.0,-1.80,.26),(.0,-1.55,.22),(0,0,.10),(0,0,.24),42,46,.004,None,(.3,3.0,.9),(.1,3.0,1.0),3.6,12,14),
   (103, (.55,-1.05,.22),(.42,-.95,.26),(0,.0,.06),(0,.05,.02),42,40,.005,1.0,con,(.2,3.0,.8),3.2,12,10),
   (111, (.30,-1.65,.62),(.0,-.012,2.62),(0,0,0),(0,0,0),40,40,.003,None,(-.6,3.0,.75),(-2.9,.35,.62),3.6,10,20)]
E=np.zeros((3,L.n)); G=E.copy(); LP=E.copy(); fov=np.zeros(L.n); ap=fov.copy(); foc=fov.copy(); key=fov.copy(); smp=fov.copy(); gl=fov.copy()
for k,s in enumerate(S):
    b=S[k+1][0] if k+1<len(S) else P.SEC; q=(t>=s[0]-1e-6)&(t<b-1e-6); end=b if k+1<len(S) else 132.
    u=np.clip((t[q]-s[0])/(end-s[0]),0,1); u=(.65*u+.35*u*u*(3-2*u)) if k<len(S)-1 else u*u*(3-2*u)
    ip=lambda a,c:(np.array(a,float)[:,None]*(1-u)+np.array(c,float)[:,None]*u)
    E[:,q]=ip(s[1],s[2]); G[:,q]=ip(s[3],s[4]); LP[:,q]=ip(s[9],s[10]); fov[q]=s[5]+(s[6]-s[5])*u; ap[q]=s[7]; key[q]=s[11]; smp[q]=s[12]; gl[q]=s[13]
    foc[q]=s[8] if s[8] else np.linalg.norm(G[:,q]-E[:,q],axis=0)
shake=boom*.006; E+=shake*np.stack([np.sin(t*71),np.sin(t*83+1),np.sin(t*97+2)])
f=G-E; f/=np.linalg.norm(f,axis=0); up=np.array([0,1e-3,1.])[:,None]*np.ones((3,L.n)); r=np.cross(f,up,axis=0); r/=np.linalg.norm(r,axis=0); u=np.cross(r,f,axis=0)
for n,v in zip('ex ey ez rx ry rz ux uy uz fx fy fz'.split(),[*E,*r,*u,*f]): L.add(n,v)
L.add('focal',1/np.tan(np.radians(fov)/2)); L.add('aperture',ap); L.add('focus',foc)
l=LP/np.linalg.norm(LP,axis=0); L.add('px',LP[0]);L.add('py',LP[1]);L.add('pz',LP[2]); L.add('lx',LP[0]/LP[2]); L.add('ly',LP[1]/LP[2])
h=l+E/np.linalg.norm(E,axis=0); h/=np.linalg.norm(h,axis=0); L.add('hx',h[0]);L.add('hy',h[1]);L.add('hz',h[2])
L.add('cx',(l*r).sum(0));L.add('cy',(l*u).sum(0));L.add('cz',-(l*f).sum(0))
L.add('key',key*(1+.5*boom)); L.add('fill',.13); L.add('glint',gl); L.add('exposure',keys(t,(0,0),(1.6,1),(131,1),(139.5,.0),(P.SEC,0))); L.add('samples',smp)
L.add('bloom',.06+.05*boom)
pour=np.gradient(L.d[L.names.index('poured')])/NP*30*6.5/1.7
act=np.sqrt((amp**2).sum(0)); act=np.convolve(np.clip(act-.12,0,None),np.exp(-np.arange(12)/4)/4,'full')[:L.n]; np.save(B+'act.npy',np.clip(.30*pour+.16*act*keys(t,(0,1),(137,1),(141,0)),0,1.2))
save(B+'score.bin',L,titles=[title('i   grain',x=960,y=300,t_in=2.6,t_out=8.4,level=.42)])

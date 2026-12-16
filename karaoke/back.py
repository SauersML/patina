import sys,numpy as np
sys.argv=['x','twinkle','200','2.0','3.1']+sys.argv[1:]
from try8 import *
def prof(z,x,a,b,L=1024,hop=256):
    w=np.hanning(L); fr=np.fft.rfftfreq(L,1/FS); ed=np.array([120,300,600,1200,2400,4000,6000,9000,14000]); q=lambda s,z:np.array([10*np.log10(np.sum(np.abs(np.fft.rfft(z[s:s+L]*w))[(fr>=u)&(fr<v)]**2)+1e-7) for u,v in zip(ed,ed[1:])])
    D=np.array([q(s,z)-q(s,x) for s in range(a,b-L,hop)]); return D.mean(0),D.std(0)
x,R=song('twinkle'); a,b,g=[q for q in R if q[1]-q[0]>.3*FS][0]; a+=1300;b-=1300; r=2**(200/1200); np.set_printoptions(precision=1,suppress=True,linewidth=180)
if __name__=="__main__":
    for how in ('psola','cycle2'):
        y=apply(x,R,r,how); z=apply(y,R,1/r,how,was=r)
        for nm,q in (('up',y),('back',z)): m,s=prof(q,x,a,b); print(how,nm,'mean',m,'  wobble',s)

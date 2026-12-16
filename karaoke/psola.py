# patina's TD-PSOLA today, ported line by line (resynth.rs at f46ff15)
import numpy as np
from choir import FS
def lin(x,p):
    k=np.floor(p).astype(int); f=p-k; n=len(x)
    g=lambda j: np.where((j>=0)&(j<n),x[np.clip(j,0,n-1)],0.0)
    return g(k)*(1-f)+g(k+1)*f
def marks(x,f0,a,b,align=True):
    p=FS/f0[a]; m=a+int(np.argmax(np.abs(x[a:a+int(p)]))); m=float(m); ms=[m]
    while True:
        p=FS/f0[int(min(m,len(f0)-1))]; c=m+p
        if c>=min(b,len(x)-1): break
        half=max(p*.5,4); search=round(max(p*.25,2)); u=np.arange(-half,half+1e-9,1.0)
        A=lin(x,m+u); aa=(A*A).sum()
        def corr(q):
            B=lin(x,q+u); bb=(B*B).sum(); return (A*B).sum()/np.sqrt(aa*bb) if aa>0 and bb>0 else 0
        D=np.arange(-search,search+1); v=np.array([corr(c+d) for d in D]); i=int(np.argmax(v)); best=c+D[i]
        l,r=corr(best-1),corr(best+1); den=l-2*v[i]+r
        if den<0: best+=np.clip(.5*(l-r)/den,-.5,.5)
        if v[i]<.3: best=c
        best=max(best,m+.5*p); m=best; ms.append(m)
    ms=np.array(ms)
    if align:
        sm=max(round(0.00025*FS),1); d=np.diff(x,prepend=x[:1])**2; d2=np.convolve(d,np.ones(2*sm+1),'same')
        z=0;cnt=0
        for k in range(len(ms)-1):
            p=ms[k+1]-ms[k]; q=int(round(ms[k])); h=int(p*.5); lo=max(q-h,0); best=lo+int(np.argmax(d2[lo:q+h])); z+=np.exp(2j*np.pi*(best-q)/p); cnt+=1
        if abs(z)/cnt>=.3: ms=ms+np.angle(z)/(2*np.pi)*(ms[-1]-ms[0])/(len(ms)-1)
    return ms
def sinc_read(x,pos):
    k=np.floor(pos).astype(int); f=pos-k; out=np.zeros(len(pos)); s=np.zeros(len(pos))
    for t in range(12):
        u=(t-5)-f; wp=(u+6)/12; w=.42-.5*np.cos(2*np.pi*wp)+.08*np.cos(4*np.pi*wp); c=np.sinc(u)*w; j=k-5+t
        out+=c*np.where((j>=0)&(j<len(x)),x[np.clip(j,0,len(x)-1)],0); s+=c
    return out/s
def render(x,ms,ratio,full=False,tmap=None,outn=None):
    """ratio(sample) ; unvoiced outside marks copied. full: textbook windows of two take periods"""
    n=outn or len(x); y=np.zeros(n); tm=tmap or (lambda t:t)
    G=[]; t=ms[0]
    while t<n:
        tau=tm(t)
        if tau>ms[-1]: break
        i=int(np.argmin(np.abs(ms-tau))); R=(ms[i+1]-ms[i]) if i+1<len(ms) else ms[i]-ms[i-1]; L=ms[i]-ms[i-1] if i>0 else R
        G.append((t,ms[i],L,R)); t+=R/ratio(ms[i])
    for g,(t,src,L,R) in enumerate(G):
        pv=t-G[g-1][0] if g else L; nx=G[g+1][0]-t if g+1<len(G) else R
        l,r=(L,R) if full else (min(pv,L),min(nx,R))
        a=int(max(np.ceil(t-l),0)); b=int(min(np.ceil(t+r),n)); u=np.arange(a,b)-t
        w=np.where(u<0,.5*(1+np.cos(np.pi*u/l)),.5*(1+np.cos(np.pi*u/r))); y[a:b]+=w*sinc_read(x,src+u)
    return y

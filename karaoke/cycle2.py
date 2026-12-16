# The cycle model, second throat: marks on the pulse, breath told from voice by coherence, both faded at the ends.
import numpy as np
from choir import FS
from cycle import phase,look,throat
from scipy.ndimage import gaussian_filter1d,median_filter
def pulse_offsets(A,f0,top=4000):
    """where in the cycle the pulse sits: the delay that brings the harmonics closest to minimum phase"""
    e=np.linspace(-.5,.5,257)[:-1]; out=np.zeros(len(A)); conf=np.zeros(len(A)); S=[]
    for m in range(len(A)):
        nz=np.nonzero(np.abs(A[m]))[0]; K=nz[-1] if len(nz) else 1; k=np.arange(1,K+1); fr,g,ph=throat(A[m],f0[m],K)
        d=np.angle(A[m,1:K+1])-np.interp(k*f0[m],fr,ph); w=np.sqrt(np.abs(A[m,1:K+1]))*(k*f0[m]<top); S.append(np.exp(-2j*np.pi*np.outer(e,k))@(w*np.exp(1j*d))/max(w.sum(),1e-12))
    S=np.abs(np.array(S))**1*np.cos(np.angle(np.array(S))) # pulse of positive polarity at e
    S=S if S.max(1).mean()>(-S).max(1).mean() else -S
    # a smooth path: dynamic programming, then a gaussian
    M,E=S.shape; pen=60*np.minimum(np.abs(np.arange(E)[:,None]-np.arange(E)),E-np.abs(np.arange(E)[:,None]-np.arange(E)))**2/E**2*4
    C=S[0]; B=[]
    for m in range(1,M): T=C[None]-pen; b=T.argmax(1); B.append(b); C=T[np.arange(E),b]+S[m]
    p=[int(C.argmax())]
    for b in B[::-1]: p.append(int(b[p[-1]]))
    u=np.unwrap(2*np.pi*e[np.array(p[::-1])])/(2*np.pi); return -gaussian_filter1d(u,2.5,mode='nearest'),S.max(1).mean() # a pulse e early turns harmonic k by +2 pi k e
def recenter(x,ms,how='smooth'):
    th=phase(ms,len(x)); f0=np.gradient(th)*FS; A=look(x,ms,th); e,c=pulse_offsets(A,f0[np.clip(ms.astype(int),0,len(x)-1)])
    if how=='const': e=np.full(len(e),np.median(e))
    if how=='rigid':
        P=gaussian_filter1d(np.gradient(ms),6,mode='nearest'); T=ms+np.median(e)*P; return T[(T>=ms[0])&(T<=ms[-1])],c
    T=np.interp(np.arange(len(ms))+e,np.arange(len(ms)),ms); keep=(np.arange(len(ms))+e>=0)&(np.arange(len(ms))+e<=len(ms)-1); return T[keep],c
def voice_share(A,f0,far=5,free=300.,amount=1.):
    """smooth each harmonic over cycles where its trembling is noise (its steps are as wild as its distance from the mean), above `free` Hz"""
    M,K=A.shape; w=np.maximum(0,1-np.abs(np.arange(-far,far+1))/(far+1)); one=np.convolve(np.ones(M),w,'same'); S=np.stack([np.convolve(A[:,k],w,'same')/one for k in range(K)],1)
    D=np.zeros_like(A); D[1:-1]=A[2:]-2*A[1:-1]+A[:-2]; D[0]=D[1];D[-1]=D[-2]
    box=lambda P: gaussian_filter1d(gaussian_filter1d(P,3,axis=0,mode='nearest'),1.5,axis=1,mode='nearest')
    s2=box(np.abs(D)**2)/4.78; R=box(np.abs(A-S)**2)+1e-20 # white noise read by hanns half a window apart: E|D|^2=(6-8/6)s2
    n0=len(w); rho=np.eye(n0)+(np.eye(n0,k=1)+np.eye(n0,k=-1))/6; q=w/w.sum(); kap=1+q@rho@q-2*(rho@q)[far]; g=np.minimum(1,kap*s2/R)**2; hz=np.arange(K)[None]*f0[:,None]; g=g*np.clip((hz-free)/800,0,1)*np.reshape(amount,(-1,1)); return A+g*(S-A),g
def sing(A,pos,ph):
    M,K=A.shape; i=np.clip(np.floor(pos).astype(int),0,M-2); f=.5-.5*np.cos(np.pi*np.clip(pos-i,0,1)); y=np.zeros(len(pos)); k=np.arange(1,K)
    for a in range(0,len(pos),4096):
        s=slice(a,a+4096); I=i[s]; F=f[s][:,None]; c=A[I][:,1:]*(1-F)+A[I+1][:,1:]*F; y[s]=np.real(c*np.exp(2j*np.pi*((k*ph[s][:,None])%1))).sum(1)
    return y
def reshape(A,f0,r,formant=1.0,read=None):
    M,K1=A.shape; J1=int(np.ceil(K1/r.min()))+1; B=np.zeros((M,J1+1),complex)
    for m in range(M):
        nz=np.nonzero(np.abs(A[m]))[0]
        if not len(nz): continue
        K=nz[-1]; k=np.arange(1,K+1); fr,g,ph=throat(A[m],f0[m],K); d=np.exp(1j*(np.angle(A[m,1:K+1])-np.interp(k*f0[m],fr,ph)))
        f1=f0[m]*r[m]; J=min(int((K+.5)*f0[m]/f1),int(FS*.49/f1),J1); j=np.arange(1,J+1); q=j*f1/formant; X=np.clip(q/f0[m],1,K); i=np.minimum(X.astype(int),max(K-1,1)); z=X-i; i2=np.minimum(i+1,K)
        u=d[i-1]*(1-z)+d[i2-1]*z; u/=np.abs(u)+1e-9
        lev=np.interp(q,fr,g) if read is None else read(m,q)
        B[m,1:J+1]=np.sqrt(r[m])*np.exp(lev+1j*np.interp(q,fr,ph))*u
    return B
def shift(x,ms,ratio,center='smooth',split=True,parts=False,tmap=None,outn=None):
    n=len(x)
    if center: ms,_=recenter(x,ms,center)
    th=phase(ms,n); f0=np.gradient(th)*FS; A=look(x,ms,th); fm=f0[np.clip(ms.astype(int),0,n-1)]
    if split: A,g=voice_share(A,fm)
    A[0]=0;A[-1]=0; a,b=int(np.ceil(ms[0])),int(ms[-1]); h=np.zeros(n); h[a:b]=sing(A,th[a:b],th[a:b]); nz=x-h
    r=np.broadcast_to(ratio(np.arange(n)),(n,)).astype(float); B=reshape(A,fm,r[np.clip(ms.astype(int),0,n-1)])
    ph=np.cumsum(np.gradient(th)*r); y=np.zeros(n); y[a:b]=sing(B,th[a:b],ph[a:b]-ph[a])
    return (y,nz,h) if parts else y+nz

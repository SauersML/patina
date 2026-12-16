# The cycle model: every glottal cycle's harmonics as a slowly turning picture,
# re-sung on a new pitch through the same throat; what is no harmonic stays as sung.
import numpy as np
from scipy.interpolate import CubicSpline
from choir import FS
def phase(ms,n):
    s=CubicSpline(ms,np.arange(len(ms)),bc_type='natural'); t=np.arange(n,dtype=float)
    th=s(np.clip(t,ms[0],ms[-1])); d0,d1=s(ms[0],1),s(ms[-1],1)
    th=np.where(t<ms[0],(t-ms[0])*d0,np.where(t>ms[-1],len(ms)-1+(t-ms[-1])*d1,th)); return th
def look(x,ms,th,L=1.0,smooth=None):
    n=len(x); M=len(ms); dth=np.gradient(th); K=int(0.5/dth[int(ms[0]):int(ms[-1])].min()); A=np.zeros((M,K+1),complex)
    for i in range(M):
        a=max(np.searchsorted(th,i-L),0); b=min(np.searchsorted(th,i+L),n); u=th[a:b]-i; w=(0.5+0.5*np.cos(np.pi*u/L))*dth[a:b]
        k=np.arange(1,min(K,int(0.49/dth[a:b].max()))+1); A[i,1:len(k)+1]=2*(np.exp(-2j*np.pi*np.outer(k,u))@(w*x[a:b]))/max(w.sum(),1e-9)
    return A
def smooth_cycles(A,half):
    """average over 2*half+1 cycles, wider for higher harmonics: half(k)"""
    M,K=A.shape; B=A.copy()
    for k in range(1,K):
        h=half(k)
        if h<=0: continue
        q=int(np.ceil(h)); w=np.maximum(0,1-np.abs(np.arange(-q,q+1))/(h+1)); num=np.convolve(A[:,k],w,'same'); B[:,k]=num/np.convolve(np.ones(M),w,'same')
    return B
def sing(A,pos,ph,polar=True):
    """A[m,k] over marks; pos: fractional mark index per sample; ph: phase in cycles"""
    M,K=A.shape; i=np.clip(np.floor(pos).astype(int),0,M-2); f=.5-.5*np.cos(np.pi*np.clip(pos-i,0,1)); y=np.zeros(len(pos)); 
    mag=np.abs(A); 
    turn=np.angle(A[1:]*np.conj(A[:-1])+1e-30); ang=np.angle(A)
    for a in range(0,len(pos),4096):
        s=slice(a,a+4096); I=i[s]; F=f[s][:,None]; k=np.arange(1,K)
        if polar:
            m=mag[I][:,1:]*(1-F)+mag[I+1][:,1:]*F; p=ang[I][:,1:]+turn[I][:,1:]*F
            y[s]=(m*np.cos(2*np.pi*((k*ph[s][:,None])%1)+p)).sum(1)
        else:
            c=A[I][:,1:]*(1-F)+A[I+1][:,1:]*F; y[s]=np.real(c*np.exp(2j*np.pi*((k*ph[s][:,None])%1))).sum(1)
    return y
NF=2048
def throat(a,f0,K):
    """log-magnitude on an FFT grid through the harmonics, and its minimum phase"""
    k=np.arange(1,K+1); fr=np.arange(NF//2+1)*FS/NF; lm=np.log(np.abs(a[1:K+1])+1e-7)
    kf=np.concatenate([[0.05*f0,0.5*f0],k*f0,[max(FS/2,K*f0+1)]]); lv=np.concatenate([[lm[0]-3.0,lm[0]-0.2],lm,[lm[-1]]])
    g=np.interp(fr,kf,lv)
    c=np.fft.irfft(g,NF); fold=np.zeros(NF); fold[0]=c[0]; fold[1:NF//2]=2*c[1:NF//2]; fold[NF//2]=c[NF//2]
    return fr,g,np.imag(np.fft.rfft(fold))
def reshape(A,f0,r,formant=1.0,mode='min'):
    """harmonics of the same throat at f0*r. r per mark"""
    M,K1=A.shape; Kout=int(K1/r.min())+2; B=np.zeros((M,Kout+1),complex)
    eps=np.zeros(M); store=[]
    for m in range(M):
        nz=np.nonzero(np.abs(A[m]))[0]; K=nz[-1] if len(nz) else 1; k=np.arange(1,K+1)
        fr,g,ph=throat(A[m],f0[m],K); d=np.angle(A[m,1:K+1])-np.interp(k*f0[m],fr,ph); w=np.abs(A[m,1:K+1])**0.7*(k*f0[m]<5000)
        e=np.linspace(-.5,.5,129)[:-1]; sc=np.cos(d[None]-2*np.pi*np.outer(e,k))@w; eps[m]=e[np.argmax(sc)]; store.append((K,fr,g,ph,d))
    from scipy.ndimage import median_filter
    z=np.exp(2j*np.pi*eps); E=np.angle(z[np.argmax([np.sum(np.real(z*np.conj(q))) for q in z])])/(2*np.pi) # one offset for the run
    for m in range(M):
        K,fr,g,ph,d=store[m]; k=np.arange(1,K+1); f1=f0[m]*r[m]; J=min(int(min(FS*0.49,K*f0[m]+0.5*f0[m])/f1),Kout); j=np.arange(1,J+1); q=j*f1/formant
        res=np.exp(1j*(d-2*np.pi*E*k)); res=np.concatenate([[res[0]],res,[res[-1]]]); x=np.clip(q/f0[m],0,K+0.999); i=np.floor(x).astype(int); fz=x-i
        u=res[i]*(1-fz)+res[np.minimum(i+1,K+1)]*fz; u/=np.abs(u)+1e-9
        B[m,1:J+1]=np.exp(np.interp(q,fr,g))*np.exp(1j*(np.interp(q,fr,ph)))*u*np.exp(2j*np.pi*E*j)
        # at the take's own harmonics this is A itself
    return B
def shift(x,ms,ratio,half=None,L=1.0,polar=True,parts=False):
    n=len(x); th=phase(ms,n); A=look(x,ms,th,L)
    if half: A=smooth_cycles(A,half)
    a,b=int(ms[0]),int(ms[-1]); pos=th[a:b]; h=np.zeros(n); h[a:b]=sing(A,pos,pos,polar); nz=x-h
    r=np.broadcast_to(ratio(np.arange(n)),(n,)); f0=np.gradient(th)*FS; rm=r[np.clip(ms.astype(int),0,n-1)]; fm=f0[np.clip(ms.astype(int),0,n-1)]
    B=reshape(A,fm,rm.astype(float)); ph=np.cumsum(np.gradient(th)*r)[a:b]; ph-=ph[0]
    y=np.zeros(n); y[a:b]=sing(B,pos,ph,polar)
    return (y,nz,h) if parts else y+nz

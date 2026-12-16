import numpy as np
from choir import FS
def frames(n,L,hop,a,b): return range(int(a*FS),int(b*FS)-L,hop)
def harmonic_read(y,f0t,a=0.15,b=1.05,fmax=12000):
    """amplitudes at the harmonics (dB) and energy between them, per frame, by LS on 4 periods"""
    H=[];N=[];
    for s in range(int(a*FS),int(b*FS),int(0.03*FS)):
        f=f0t[s]; L=int(4*FS/f)|1; t=np.arange(L)-L//2; i0=s-L//2
        if i0<0 or i0+L>len(y): continue
        # local phase from the true line
        ph=np.cumsum(f0t[i0:i0+L])/FS; ph-=ph[L//2]
        K=int(min(fmax,FS*0.45)/f); k=np.arange(1,K+1)
        w=0.5+0.5*np.cos(2*np.pi*t/L); seg=y[i0:i0+L]
        E=np.exp(-2j*np.pi*np.outer(k,ph)); c=2*(E*w)@seg/w.sum()
        Em=np.exp(-2j*np.pi*np.outer(k-0.5,ph)); d=2*(Em*w)@seg/w.sum()
        H.append((k*f,20*np.log10(np.abs(c)+1e-7))); N.append((k*f,20*np.log10(np.abs(d)+1e-7)))
    return H,N
def against(y,ref,f0t,a=0.15,b=1.05):
    """vs the ideal: harmonic level error under 5k and 5-12k (dB rms, level removed), HNR change"""
    Hy,Ny=harmonic_read(y,f0t,a,b); Hr,Nr=harmonic_read(ref,f0t,a,b)
    lo=[];hi=[];nh=[];nl=[];lv=[]
    for (f,a),(_,b),(_,na),(_,nb) in zip(Hy,Hr,Ny,Nr):
        m=b>b.max()-60; g=np.median((a-b)[m&(f<5000)]); lv.append(g)
        d=a-b-g
        lo+=list(d[m&(f<5000)]); hi+=list(d[m&(f>=5000)])
        nl+=list((na-nb-g)[(f<5000)]); nh+=list((na-nb-g)[(f>=5000)])
    r=lambda v: np.sqrt(np.mean(np.square(v))) if len(v) else np.nan
    return dict(lo=r(lo),hi=r(hi),nlo=np.mean(nl),nhi=np.mean(nh),lev=np.mean(lv))
def lsd(y,ref,a=0.15,b=1.05,L=2048):
    w=np.hanning(L);d=[]
    for s in range(int(a*FS),int(b*FS)-L,512):
        A=20*np.log10(np.abs(np.fft.rfft(y[s:s+L]*w))+1e-5);B=20*np.log10(np.abs(np.fft.rfft(ref[s:s+L]*w))+1e-5)
        k=slice(4,int(10000*L/FS)); q=A[k]-B[k]; m=B[k]>B.max()-70; q=q[m]; d.append(np.sqrt(np.mean((q-np.median(q))**2)))
    return np.mean(d)
def tremble(y,f0t,a,b,fmax=5000,P=2):
    """each harmonic read once a cycle (hann of P periods): level (dB), its change from cycle to cycle,
    and the energy left after the harmonics of 8 cycles are taken out (HNR, dB)"""
    ph=np.cumsum(f0t)/FS; i0,i1=int(a*FS),int(b*FS); c0=int(np.ceil(ph[i0])); c1=int(ph[i1-1]); T=np.interp(np.arange(c0,c1),ph,np.arange(len(ph)))
    fm=f0t[i0:i1].max(); K=int(min(fmax,.45*FS)/fm); k=np.arange(1,K+1); A=[]
    for c,t in zip(range(c0,c1),T):
        L=int(P*FS/f0t[int(t)]/2)+1; s=slice(int(t)-L,int(t)+L+1); u=(ph[s]-c)/(P/2); w=np.where(np.abs(u)<1,.5+.5*np.cos(np.pi*u),0); A.append(2*(np.exp(-2j*np.pi*np.outer(k,ph[s]-c))@(w*y[s]))/w.sum())
    A=np.array(A); D=20*np.log10(np.abs(A)+1e-7); lev=D.mean(0); wt=lev>lev.max()-45
    d2=D[2:]-2*D[1:-1]+D[:-2]; trem=np.sqrt(np.mean(d2[:,wt]**2)/6)
    q=np.angle(A[2:]*np.conj(A[1:-1])**2*A[:-2]); jit=np.sqrt(np.mean(q[:,wt]**2)/6)
    e=h=0
    for t in np.interp(np.arange(c0+4,c1-4,4),ph,np.arange(len(ph))):
        L=int(4*FS/f0t[int(t)]); s=slice(int(t)-L,int(t)+L+1); u=ph[s]-ph[int(t)]; w=np.hanning(2*L+1); kk=np.arange(1,int(10000/fm)+1)
        # least squares with a linear drift of every harmonic
        t1=u/4; M=np.concatenate([np.cos(2*np.pi*np.outer(u,kk)),np.sin(2*np.pi*np.outer(u,kk))],1); M=np.concatenate([M,M*t1[:,None]],1)*w[:,None]; v=y[s]*w
        g=np.linalg.lstsq(M,v,rcond=None)[0]; r=v-M@g; e+=r@r; h+=v@v
    return dict(trem=trem,turn=jit,hnr=10*np.log10((h-e)/e),lev=lev,D=D)
from scipy.signal import butter,sosfiltfilt
def buzz(y,f0t,a,b,hz=2500):
    """how much the air above hz repeats itself one cycle later: correlation of y minus its slow (9-cycle) mean cycle"""
    sos=butter(4,hz,'high',fs=FS,output='sos'); z=sosfiltfilt(sos,y); ph=np.cumsum(f0t)/FS; c0,c1=int(np.ceil(ph[int(a*FS)])),int(ph[int(b*FS)-1]); P=int(FS/f0t.mean())
    T=np.interp((np.arange(c0*P,c1*P)/P),ph,np.arange(len(ph))); X=np.interp(T,np.arange(len(y)),z).reshape(-1,P)
    ker=np.ones(9)/9; mean=np.apply_along_axis(lambda c:np.convolve(c,ker,'same'),0,X); E=(X-mean)[5:-5]
    return float((E[1:]*E[:-1]).sum()/(E*E).sum()), float((E[2:]*E[:-2]).sum()/(E*E).sum())

def bands(y,ref,a,b,L=1024,hop=256):
    """levels in sixth-octave bands, 23 ms at a time, y against ref (dB rms, overall level removed)"""
    w=np.hanning(L); fr=np.fft.rfftfreq(L,1/FS); e=[]; ed=np.geomspace(120,12000,41); W=np.array([np.clip(1-np.abs(np.log(np.maximum(fr,1)/c))/np.log(ed[1]/ed[0]),0,1)+1e-12 for c in ed[1:-1]])
    q=lambda s,z: 10*np.log10(W@np.abs(np.fft.rfft(z[s:s+L]*w))**2+1e-7)
    D=np.array([q(s,y)-q(s,ref) for s in range(int(a*FS),int(b*FS)-L,hop)]); return np.sqrt(np.mean((D-np.median(D))**2))
def ghost(y,fnew,fold,a,b,top=4000):
    """does the old pitch still sound through? level at the old harmonics that lie clear of new ones, against the new harmonics (dB), read over 8 cycles"""
    p1=np.cumsum(fnew)/FS; p0=np.cumsum(fold)/FS; G=[];H=[]
    for t in range(int(a*FS),int(b*FS),int(.03*FS)):
        L=int(4*FS/min(fold[t],fnew[t])); s=slice(t-L,t+L+1)
        if s.start<0 or s.stop>len(y): continue
        w=np.hanning(2*L+1); w/=w.sum(); k=np.arange(1,int(top/fold[t])+1); d=np.abs((k*fold[t]/fnew[t])%1-0); d=np.minimum(d,1-d); k=k[d*fnew[t]>2.2*FS/(2*L)]
        if len(k)==0: continue
        j=np.arange(1,int(top/fnew[t])+1); u0=p0[s]-p0[t]; u1=p1[s]-p1[t]; G.append(np.mean(np.abs(np.exp(-2j*np.pi*np.outer(k,u0))@(w*y[s]))**2)); H.append(np.mean(np.abs(np.exp(-2j*np.pi*np.outer(j,u1))@(w*y[s]))**2))
    return 10*np.log10(np.sum(G)/np.sum(H)) if G else np.nan

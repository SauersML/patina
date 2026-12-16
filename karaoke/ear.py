# a small ear for real takes: YIN by FFT, a dynamic-programming path, voiced runs
import numpy as np, wave
from choir import FS
def load(p,a=0,b=None):
    w=wave.open(p); x=np.frombuffer(w.readframes(w.getnframes()),np.int16)/32768; assert w.getframerate()==FS and w.getnchannels()==1
    return x[int(a*FS):int(b*FS) if b else None].astype(float)
def f0(x,lo=80,hi=1000,hop=220,W=1024):
    t1=int(FS/lo)+2; t0=int(FS/hi); C=[];T=[]; pad=np.concatenate([np.zeros(W+t1),x,np.zeros(W+t1)])
    for c in range(0,len(x),hop):
        c0=c+W+t1; tau=np.arange(t0,t1); a=c0-(W+t1)//2; s=pad[a:a+W+t1]; N=4096; e=np.concatenate([[0],np.cumsum(s*s)]); r=np.fft.irfft(np.conj(np.fft.rfft(s[:W],N))*np.fft.rfft(s,N),N)[:t1+1]
        d=e[W]+(e[np.arange(t1)+W]-e[np.arange(t1)])-2*r[:t1]; cm=d*np.arange(t1)/np.maximum(np.cumsum(d),1e-12); cm=cm[tau]; m=np.where((cm[1:-1]<cm[:-2])&(cm[1:-1]<=cm[2:]))[0]+1
        m=m[np.argsort(cm[m])[:6]] if len(m) else np.array([1]); q=[]
        for i in m: den=cm[i-1]-2*cm[i]+cm[i+1]; q.append(FS/(tau[i]+(0.5*(cm[i-1]-cm[i+1])/den if den>0 else 0)))
        k=6-len(q); lev=np.sqrt(e[W]/W); C.append(np.concatenate([cm[m]+(0.4 if lev<0.004 else 0)+0.02*np.log2(tau[m]/t0),np.full(k,9.)])); T.append(np.array(q+[q[0]]*k))
    C=np.array(C);T=np.array(T); n=len(C); best=np.zeros((n,7)); back=np.zeros((n,7),int); un=0.25; best[0]=np.append(C[0],un)
    for i in range(1,n):
        j=np.abs(np.log2(T[i][None]/T[i-1][:,None]))*1.5; M=np.full((7,7),0.15); M[:6,:6]=np.minimum(j,2); M[6,6]=0; s=best[i-1][:,None]+M; back[i]=s.argmin(0); best[i]=s.min(0)+np.append(C[i],un)
    p=[int(best[-1].argmin())]
    for i in range(n-1,0,-1): p.append(int(back[i][p[-1]]))
    p=p[::-1]; f=np.array([T[i][k] if k<6 else np.nan for i,k in enumerate(p)]); return f,np.arange(n)*hop
def runs(f,tt,least=0.12):
    out=[]; i=0
    while i<len(f):
        if np.isnan(f[i]): i+=1; continue
        j=i
        while j<len(f) and not np.isnan(f[j]): j+=1
        if (tt[j-1]-tt[i])/FS>least: out.append((i,j))
        i=j
    return out
def line(f,tt,i,j,n): return np.interp(np.arange(n),tt[i:j],f[i:j])
if __name__=='__main__':
    import sys
    for p,a,b in (('takes/m_twinkle.wav',0,12),('takes/m_cit.wav',0,None)):
        x=load(p,a,b); f,tt=f0(x); print(p,len(x)/FS,'s, rms',np.std(x))
        for i,j in runs(f,tt): g=f[i:j]; print('   %.2f-%.2f s  %.0f Hz  span %.0f cents'%(tt[i]/FS,tt[j-1]/FS,np.median(g),1200*np.log2(g.max()/g.min())))

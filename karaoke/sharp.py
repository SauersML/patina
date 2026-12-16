# marks sharpened: each run's marks nudged to where the bright part of the cycle repeats best
import numpy as np
from choir import FS
from scipy.interpolate import CubicSpline
from scipy.ndimage import gaussian_filter1d
def sharpen(x,ms,rounds=3,look=0.06,tie=1,pre=0.97):
    """move every mark (up to `look` of a cycle) to where its cycle, brightened, best matches the mean of its neighbours' cycles; what is left of a slow drift is taken out"""
    e=np.append(x[0],x[1:]-pre*x[:-1]); n=len(x); P=128; ms=ms.copy(); u=(np.arange(2*P)-P)/P
    for _ in range(rounds):
        M=len(ms); T=np.gradient(ms); X=np.array([np.interp(ms[m]+u*T[m],np.arange(n),e) for m in range(M)]); X*=0.5+0.5*np.cos(np.pi*u); F=np.fft.rfft(X,2*P,axis=1); k=np.arange(P+1)
        q=np.arange(-4,5); w=(1-np.abs(q)/5.)*(q!=0); d=np.zeros(M)
        N=np.stack([np.convolve(F[:,i],w,'same') for i in range(P+1)],1); C=np.fft.irfft(N.conj()*F,16*P,axis=1) # lag in 1/8 of 1/128 cycle
        L=int(look*8*P); C=np.concatenate([C[:,-L:],C[:,:L+1]],1); i=C.argmax(1); i=np.clip(i,1,2*L-1); a,b,c=C[np.arange(M),i-1],C[np.arange(M),i],C[np.arange(M),i+1]; den=a-2*b+c; f=np.where(den<0,.5*(a-c)/np.where(den<0,den,-1),0); d=(i-L+f)/(8*P)
        d-=gaussian_filter1d(d,12,mode='nearest'); ms=ms+d*T
    return ms
if __name__=='__main__':
    import sys
    from choir import *; import psola
    for v in choir():
        v.n=int(.9*FS); h,z,th=v.sing(0,parts=True); x=h+z; ms=psola.marks(x,v.f0(),int(.04*FS),int(.86*FS)); err=lambda m:(lambda e: np.std(e-gaussian_filter1d(e,5,mode='nearest')))((lambda e:np.unwrap(2*np.pi*e)/2/np.pi)(np.interp(m,np.arange(len(th)),th)%1))
        print('%-8s fast mark error, cycles: %.5f'%(v.name,err(ms)),'  '.join('pre %.2f: %.5f'%(p,err(sharpen(x,ms,pre=p))) for p in (0.,.9,.97)))

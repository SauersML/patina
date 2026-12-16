# Which way of reading a throat between its harmonics comes closest to the throat itself?
import numpy as np
from scipy.interpolate import PchipInterpolator,CubicSpline
from choir import *
C=lf_period()
def H(f,vow):
    z=np.exp(-2j*np.pi*f/FS); h=np.ones(len(f),complex)
    for F,b in zip(*VOW[vow]):
        r=np.exp(-np.pi*b/FS); c=2*r*np.cos(2*np.pi*F/FS); h*=(1-c+r*r)/(1-c*z+r*r*z*z)
    return h
def allpole(f,P,order,it=60,fs=FS):
    """discrete all-pole (El-Jaroudi and Makhoul 1991) on line powers P at f"""
    w=2*np.pi*f/fs; P=P/P.mean(); n=np.arange(order+1); cosm=np.cos(np.outer(n,w)); R=cosm@P/len(f)
    from scipy.linalg import solve_toeplitz,toeplitz
    R[0]*=1+1e-5; a=solve_toeplitz(R[:-1],-R[1:]); a=np.concatenate([[1],a]); g=R@a; a=a/np.sqrt(max(g,1e-12))
    Z=np.exp(-1j*np.outer(w,n)); Ri=np.linalg.inv(toeplitz(R)); best=None
    for _ in range(it):
        A=Z@a; h=np.real(np.exp(1j*np.outer(n,w)*1)@(1/A))/len(f); h=np.real(np.conj(np.exp(1j*np.outer(n,w)))@(1/A)) /len(f)
        a=0.5*a+0.5*(Ri@h)
    return a
def ap_db(a,f,fs=FS): return -np.log(np.abs(np.exp(-2j*np.pi*np.outer(f,np.arange(len(a)))/fs)@a)+1e-12)
def methods(f0,ak,fq):
    K=len(ak); k=np.arange(1,K+1); lm=np.log(np.abs(ak)); out={}; x=fq/f0
    # psola: complex line spectrum through a hann of two periods; negative lines too
    kk=np.arange(-K,K+1); al=np.concatenate([np.conj(ak[::-1]),[0],ak]); u=x[:,None]-kk; W=np.sinc(2*u)/(1-(2*u)**2+1e-12); W=np.where(np.abs(np.abs(u)-.5)<1e-6,.5,W)
    out['psola']=np.log(np.abs((W*al).sum(1))+1e-12)
    xk=np.concatenate([[0.05,0.5],k]); lv=np.concatenate([[lm[0]-3,lm[0]-.69],lm])
    out['loglin']=np.interp(x,xk,lv); out['pchip']=PchipInterpolator(xk,lv)(np.minimum(x,K)); out['spline']=CubicSpline(xk,lv)(np.minimum(x,K))
    lim=5500; m=k*f0<lim; fs2=2*lim
    for o in ():
        if m.sum()<4: continue
        oo=min(o,int(1.6*m.sum())) 
        try:
            pre=np.exp(2*lm[m])*(k[m]*1.0)**2; a=allpole(k[m]*f0,pre,oo,fs=fs2); e=ap_db(a,k[m]*f0,fs2)-np.log(k[m]); q=np.minimum(fq,lim)
            out['ap%d+res'%o]=ap_db(a,q,fs2)-np.log(np.maximum(q/f0,.5))+np.interp(x,k[m],lm[m]-e)
        except Exception as ex: print(ex)
    return out
if __name__=='__main__':
    tot={}
    for vow in VOW:
        for f0 in np.geomspace(90 if vow[0]=='m' else 170,350 if vow[0]=='m' else 900,14):
            K=int(9000/f0); ak=C[1:K+1]*H(np.arange(1,K+1)*f0,vow)
            for c in (-1200,-500,-200,-50,50,200,500,1200):
                f1=f0*2**(c/1200); j=np.arange(1,int(5000/f1)+1); ideal=np.log(np.abs(C[j]*H(j*f1,vow)))
                for n,v in methods(f0,ak,j*f1).items():
                    d=(v-ideal)*8.686; d-=np.median(d); band='lo' if f0<200 else 'mid' if f0<400 else 'hi'; tot.setdefault((band,abs(c),n),[]).append(np.mean(d**2))
    ns=[]; [ns.append(k[2]) for k in tot if k[2] not in ns]
    print('%-12s'%''+''.join('%10s'%n for n in ns))
    for b in ('lo','mid','hi'):
        for c in (50,200,500,1200): print('%-4s %6d '%(b,c)+''.join('%10.2f'%np.sqrt(np.mean(tot.get((b,c,n),[np.nan]))) for n in ns))

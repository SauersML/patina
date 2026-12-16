# Reading the throat between harmonics when the voice moves: does the vibrato itself tell us more?
import numpy as np
from envtest import *
rng=np.random.default_rng(3)
def kern(df,dt,lf,lt):
    a=np.abs(df)/lf; return (1+a)*np.exp(-a)*np.exp(-np.abs(dt)/lt)
def gp(F,L,T,f0,fq,lf=130.,lt=0.12,nug=1e-3,near=1.6):
    """F,L,T: harmonic frequencies, log levels, times of all frames near; now = T 0. residual on the straight line between now's harmonics"""
    out=np.zeros(len(fq))
    for i,q in enumerate(fq):
        m=np.abs(F-q)<near*f0; ff,ll,tt=F[m],L[m],T[m]
        if len(ff)<2: out[i]=np.interp(q,F[T==0],L[T==0]); continue
        X=np.stack([np.ones(len(ff)),(ff-q)/f0],1); Kq=kern(ff-q,tt,lf,lt); K=kern(ff[:,None]-ff[None],tt[:,None]-tt[None],lf,lt)+nug*np.eye(len(ff))*(1+0*tt)
        Ki=np.linalg.inv(K); b=np.linalg.solve(X.T@Ki@X+1e-6*np.eye(2),X.T@Ki@ll); out[i]=b[0]+Kq@Ki@(ll-X@b)
    return out
if __name__=='__main__':
    res={}
    for vow in VOW:
        lo,hi=(90,350) if vow[0]=='m' else (170,800)
        for f0 in np.geomspace(lo,hi,9):
            for ext in (0,40):
                t=np.arange(-8,9)*0.012; ph0=rng.uniform(0,6.28); fm=f0*2**(ext*np.sin(2*np.pi*5.5*t+ph0)/1200)
                f=fm[8]; K=int(6000/f); k=np.arange(1,K+1); ak=C[k]*H(k*f,vow)
                Fs=[];Ls=[];Ts=[]
                for ff,tt in zip(fm,t):
                    a=np.log(np.abs(C[k]*H(k*ff,vow)))+0.01*rng.standard_normal(K); Fs.append(k*ff); Ls.append(a); Ts.append(np.full(K,abs(tt)))
                Fs,Ls,Ts=map(np.concatenate,(Fs,Ls,Ts))
                for c in (10,25,50,100,200,500):
                    for sg in (1,-1):
                        f1=f*2**(sg*c/1200); j=np.arange(1,int(5000/f1)+1); ideal=np.log(np.abs(C[j]*H(j*f1,vow))); mm=methods(f,ak,j*f1); q=j*f1; o={'psola':mm['psola'],'loglin':mm['loglin'],'pchip':mm['pchip']}
                        o['resamp']=np.log(np.abs(ak))[np.minimum(j,K)-1]; o['gp now']=gp(k*f,np.log(np.abs(ak)),np.zeros(K),f,q); o['gp all']=gp(Fs,Ls,Ts,f,q)
                        for n,v in o.items():
                            d=(v-ideal)*8.686; d=d[1:] if f1<f else d; d-=np.median(d); res.setdefault((ext,c,n),[]).append(np.mean(d**2))
    ns=['psola','loglin','pchip','resamp','gp now','gp all']; print(' '*14+''.join('%9s'%n for n in ns))
    for ext in (0,40):
        for c in (10,25,50,100,200,500): print('vib %3d %5d '%(ext,c)+''.join('%9.2f'%np.sqrt(np.mean(res[(ext,c,n)])) for n in ns))

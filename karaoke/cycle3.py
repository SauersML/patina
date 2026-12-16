# The cycle model with a clock: any pitch line, any time map. Harmonic part turned by its own phase, breath by the clock.
import numpy as np
from choir import FS
from cycle import phase,look
from cycle2 import recenter,voice_share,reshape,sing
def air(nz,take,N,hop=None):
    """the breath read where the clock is: copied while the clock runs true, else overlapped grains (fades by power where the two grains are strangers)"""
    hop=hop or int(.005*FS); y=np.zeros(N+2*hop); C=np.arange(0,N+hop,hop); src=np.round(take(C.astype(float))).astype(int); dl=src-C
    pad=np.concatenate([np.zeros(4*hop),nz,np.zeros(4*hop)]); g=lambda s:pad[np.clip(s+4*hop,0,len(pad)-1)]
    f=(np.arange(hop)+.5)/hop; lin=.5-.5*np.cos(np.pi*f); pw=np.sin(np.pi/2*f)
    for i in range(len(C)-1):
        u=np.arange(hop); a=g(src[i]+u); b=g(C[i]+u+dl[i+1]); same=abs(dl[i+1]-dl[i])<1
        y[C[i]:C[i]+hop]=a if same else a*pw[::-1]+b*pw
    return y[:N]
def render(x,ms,ratio,take=None,N=None,split=True,share=None,parts=False,again=2,lo=50.,hi=300.):
    n=len(x); N=N or n; take=take or (lambda t:t); ms,_=recenter(x,ms,'rigid'); th=phase(ms,n); w=np.gradient(th); A=look(x,ms,th); at=np.clip(ms.astype(int),0,n-1); fm=w[at]*FS
    a,b=int(np.ceil(ms[0])),int(ms[-1])
    for _ in range(again):
        e=x.copy(); e[a:b]-=sing(A,th[a:b],th[a:b]); e[:a]=0; e[b:]=0; A=A+look(e,ms,th)
    r=np.broadcast_to(ratio(np.arange(n)),(n,)).astype(float)
    if split:
        # breath only has to leave the cycles where cycles are repeated or skipped
        grid=np.arange(N).astype(float); slope=np.interp(np.arange(n),take(grid),np.gradient(take(grid))); odd=np.abs(np.log2(r/slope))[at]*1200
        A,g=voice_share(A,fm,amount=np.clip((odd-lo)/(hi-lo),0,1) if hi else 1.,**(share or {}))
    A[0]=0;A[-1]=0; a,b=int(np.ceil(ms[0])),int(ms[-1]); h=np.zeros(n); h[a:b]=sing(A,th[a:b],th[a:b]); nz=x-h
    B=reshape(A,fm,r[at]); tk=take(np.arange(N).astype(float)); i=np.arange(n)
    pos=np.interp(tk,i,th); f=np.interp(tk,i,w*r); inside=np.nonzero((tk>=ms[0])&(tk<ms[-1]))[0]; o0,o1=inside[0],inside[-1]+1; ph=np.cumsum(f[o0:o1]); ph=ph-ph[0]+pos[o0]
    v=np.zeros(N); v[o0:o1]=sing(B,pos[o0:o1],ph); br=air(nz,take,N)
    return (v,br) if parts else v+br

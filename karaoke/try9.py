# The take is its own teacher: it sang another pitch a moment ago. Read the harmonics it had there from the ones it has here.
import sys,numpy as np
from choir import FS
import psola,cycle2,ear
from cycle import phase,look
from envtest import methods
from envtest2 import gp
from try8 import song
x,R=song(sys.argv[1]) if len(sys.argv)<4 else (None,None)
if x is None:
    p,a,b=sys.argv[1],float(sys.argv[2]),float(sys.argv[3]); x=ear.load(p,a,b); f,tt=ear.f0(x); R=[(tt[i],tt[j-1],ear.line(f,tt,i,j,len(x))) for i,j in ear.runs(f,tt,.2)]
rng=np.random.default_rng(1); res={}
for a,b,g in R:
    ms=psola.marks(x,g,a,b); ms=cycle2.recenter(x,ms,'rigid')[0]; th=phase(ms,len(x)); f0=np.gradient(th)*FS; A=look(x,ms,th); fm=f0[ms.astype(int)]; t=ms/FS; L=np.log(np.abs(A)+1e-7)
    P=[(i,j) for i in range(3,len(ms)-3) for j in range(3,len(ms)-3) if .04<abs(t[i]-t[j])<.18]
    if not P: continue
    P=[P[k] for k in rng.permutation(len(P))[:400]]
    for i,j in P:
        c=1200*np.log2(fm[j]/fm[i]); bn=next((n for n,(u,v) in {'0-10':(0,10),'25-50':(25,50),'50-100':(50,100),'100-250':(100,250)}.items() if u<=abs(c)<v),None)
        if bn is None: continue
        J=np.arange(1,int(min(5000/fm[j],A.shape[1]-2))+1); K=int(6000/fm[i]); q=J*fm[j]; o={k:v for k,v in methods(fm[i],A[i,1:K+1],q).items() if k in('psola','loglin','pchip')}; o['resamp']=L[i,J]
        near=[m for m in range(0,len(ms)) if abs(t[m]-t[i])<.12 and abs(t[m]-t[j])>.035]; near=near[::max(1,len(near)//14)]; near=sorted(set(near+[i])); kk=np.arange(1,K+1)
        F=np.concatenate([kk*fm[m] for m in near]); LL=np.concatenate([L[m,1:K+1]-np.median((L[m]-L[i])[1:K+1]) for m in near]); T=np.concatenate([np.full(K,abs(t[m]-t[i])) for m in near])
        ok=LL>-14; 
        for nug in (1e-2,1e-1): o['gp %g'%nug]=gp(F[ok],LL[ok],T[ok],fm[i],q,nug=nug)
        w=L[j,J]>L[j,J].max()-4.6
        for n,v in o.items():
            d=(v-L[j,J])*8.686; d=d[w]-np.median(d[w]); res.setdefault((bn,n),[]).append(np.mean(d**2))
ns=[]; [ns.append(k[1]) for k in res if k[1] not in ns]; print('%-18s'%'cents apart'+''.join('%9s'%n for n in ns))
for b in ('0-10','25-50','50-100','100-250'):
    if (b,'psola') in res: print('%-8s n=%-6d '%(b,len(res[(b,'psola')]))+''.join('%9.2f'%np.sqrt(np.mean(res[(b,n)])) for n in ns))

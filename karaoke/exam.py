# exam.py VOICE TASK...   the whole examination of one throat. tasks: c200 (cents), s1.5 (stretch), flat (vibrato gone), hard (auto-tune staircase)
import sys,numpy as np,copy,time
from choir import *; import psola,measure,cycle3
v=next(v for v in choir() if v.name==sys.argv[1]); v.n=int(1.2*FS)
if v.name in('mid_step',): pass
x=v.sing(); f=v.f0(); ms=psola.marks(x,f,int(.04*FS),int(1.16*FS)); t=np.arange(v.n)/FS
def show(nm,task,y,fo,ref,W,R):
    q=measure.tremble(y,fo,*W); R=R or q; d=q['lev']-R['lev']; m=R['lev']>R['lev'].max()-50; d=d[m]-np.median(d[m]); bz=measure.buzz(y,fo,*W)
    b=measure.bands(y,ref,*W) if len(y)==len(ref) else np.nan
    print('%-8s %-6s %-7s tremble %5.2f turn %.3f hnr %5.1f | envelope %4.1f dB bands %4.1f dB | repeats %+.2f %+.2f'%(v.name,task,nm,q['trem'],q['turn'],q['hnr'],np.sqrt(np.mean(d**2)),b,*bz),flush=True); return R
for task in sys.argv[2:]:
    W=(.15,1.05); take=None; s=1.0; tm=None
    if task[0]=='c': cents=np.full(v.n,float(task[1:]))
    elif task[0]=='s': cents=np.zeros(v.n); s=float(task[1:])
    elif task=='flat': cents=-1200*np.log2(f/np.exp(np.mean(np.log(f))))
    elif task=='hard': base=np.exp(np.mean(np.log(f))); step=np.array([0,200,-100,300,0,-200,100])[np.minimum((t/.18).astype(int),6)]; cents=1200*np.log2(base/f)+step
    r=2**(cents/1200); rat=lambda p:r[np.clip(np.asarray(p).astype(int),0,v.n-1)]
    if s!=1: v2=copy.copy(v); v2.line=lambda t,l=v.line:l(t/s); v2.n=int(v.n*s); ref=v2.sing(); fo=v2.f0(); W=(W[0]*s,W[1]*s); take=lambda t:t/s
    else: ref=v.sing(cents); fo=f*r
    v3=copy.copy(v2 if s!=1 else v); v3.seed=9; R=show('ideal',task,ref,fo,ref,W,None); show('sibling',task,v3.sing(0 if s!=1 else cents),fo,ref,W,R)
    show('psola',task,psola.render(x,ms,rat,tmap=take,outn=len(ref)),fo,ref,W,R)
    for nm,kw in (('always',dict(hi=None)),('needed',{}),('never',dict(split=False))): show(nm,task,cycle3.render(x,ms,rat,take,len(ref),**kw),fo,ref,W,R)

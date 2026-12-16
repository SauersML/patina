import sys,numpy as np,copy,time
from choir import *; import psola,measure,cycle
names=sys.argv[1].split(','); S=[int(c) for c in sys.argv[2].split(',')]
W=(.15,.75)
for v in choir():
    if v.name not in names: continue
    v.n=int(.9*FS); x=v.sing(); f=v.f0(); ms=psola.marks(x,f,int(.04*FS),int(.86*FS)); v2=copy.copy(v); v2.seed=7
    t=measure.tremble(x,f,*W); print('%-8s    take          tremble %5.2f dB turn %.3f hnr %5.1f'%(v.name,t['trem'],t['turn'],t['hnr']))
    for c in S:
        ref=v.sing(c); r=2**(c/1200); o={'ideal':ref,'psola':psola.render(x,ms,lambda p:r)}
        o['cyc']=cycle.shift(x,ms,lambda p:r); o['cyc.sm']=cycle.shift(x,ms,lambda p:r,lambda k,f=f.mean(): min(3,k*f/2500)); R=None
        for nm,y in o.items():
            t=measure.tremble(y,f*r,*W); R=R or t; d=t['lev']-R['lev']; m=R['lev']>R['lev'].max()-50; d=d[m]-np.median(d[m])
            print('%-8s %6d %-7s tremble %5.2f dB turn %.3f hnr %5.1f envelope %.1f dB'%(v.name,c,nm,t['trem'],t['turn'],t['hnr'],np.sqrt(np.mean(d**2))),flush=True)

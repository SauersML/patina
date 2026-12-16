import sys,numpy as np
from choir import *; import psola,cycle3,measure
for v in choir():
    if v.name not in sys.argv[1].split(','): continue
    v.n=int(.9*FS); x=v.sing(); f=v.f0(); ms=psola.marks(x,f,int(.04*FS),int(.86*FS))
    for c in (50,300,-500):
        r=2**(c/1200); o={'ideal':v.sing(c),'psola':psola.render(x,ms,lambda p:r),'free1200':cycle3.render(x,ms,lambda p:r),'f5.300':cycle3.render(x,ms,lambda p:r,share=dict(far=5,free=300.)),'nosplit':cycle3.render(x,ms,lambda p:r,split=False)}
        print('%-8s %5d ghost of the old pitch, dB: '%(v.name,c)+'  '.join('%s %.1f'%(n,measure.ghost(y,f*r,f,.15,.75)) for n,y in o.items()),flush=True)

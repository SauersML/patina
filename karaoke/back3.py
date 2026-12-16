import sys,numpy as np
sys.argv=['x','twinkle','200','2.0','3.1']
import back; from back import *; import sharp,cycle3
ms=psola.marks(x,R[0][2],R[0][0],R[0][1]) if len(R)==1 else None
A0,B0,G=[q for q in R if q[1]-q[0]>.3*FS][0]; ms=psola.marks(x,G,A0,B0); s2=sharp.sharpen(x,ms)
for c in (30,100,200,400):
    r0=2**(c/1200); y=psola.render(x,ms,lambda p:r0); m,w=prof(y,x,a,b); print('psola        %4d mean'%c,m,' wobble',w)
    for nm,kw in (('always',dict(hi=None)),('as needed',{}),('never',dict(split=False))):
        m,w=prof(cycle3.render(x,ms,lambda p:r0,**kw),x,a,b); print('%-12s %4d mean'%(nm,c),m,' wobble',w)

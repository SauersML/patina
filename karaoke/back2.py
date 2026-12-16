import sys,numpy as np
sys.argv=['x','twinkle','200','2.0','3.1']
import back; from back import *; import sharp,cycle3
ms=psola.marks(x,R[0][2],R[0][0],R[0][1]) if len(R)==1 else None
A0,B0,G=[q for q in R if q[1]-q[0]>.3*FS][0]; ms=psola.marks(x,G,A0,B0); s2=sharp.sharpen(x,ms)
for r0 in (1.0,r):
    for nm,m,kw in (('split',ms,dict(again=2)),('nosplit',ms,dict(again=2,split=False)),('nosplit5',ms,dict(again=5,split=False)),('sharp nosplit',s2,dict(again=2,split=False)),('sharp split',s2,dict(again=2))):
        v,br=cycle3.render(x,m,lambda p:r0,parts=True,**kw); mm,s=prof(v+br,x,a,b); q=prof(br,x,a,b)[0]; print('%-14s r=%.2f mean'%(nm,r0),mm,' wobble',s,' air under take',q)

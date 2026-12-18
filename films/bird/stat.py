import numpy as np,sys,glob
from scipy.spatial import cKDTree
N=98304; import os; D=os.path.dirname(os.path.abspath(__file__))+'/build/'
for f in map(int,sys.argv[1:]):
    b=np.fromfile(f'{D}snap_{f:05d}',np.float32); A=b[:(N+32)*24].reshape(12,2,N+32)[:,0]; nb=b.view(np.int32)[(N+32)*24]
    if nb<20: print(f,' n ',nb); continue
    p=A[:3,:nb].T; v=A[3:6,:nb].T; t=cKDTree(p); d,_=t.query(p[::7],k=8); c=np.unique(np.floor(p/2).astype(int),axis=0,return_counts=True)[1]
    print(f,'n',nb,'nn %.2f'%np.median(d[:,1]),'r7 pct',np.round(np.percentile(d[:,7],[5,25,50,75,95]),2),'cell max',c.max(),'birds in cells>16: %.2f'%(c[c>16].sum()/nb),'extent',np.round(np.percentile(p,97,0)-np.percentile(p,3,0)),'speed %.1f'%np.linalg.norm(v,axis=1).mean(),'order %.2f'%np.linalg.norm((v/np.linalg.norm(v,axis=1)[:,None]).mean(0)))
    k=np.floor(p/2).astype(int); u,inv,c=np.unique(k,axis=0,return_inverse=True,return_counts=True); j=np.argsort(-c)[:3]
    import struct; h=struct.unpack('<8I',open(D+'score.bin','rb').read(32)); L=np.memmap(D+'score.bin','<f4','r',offset=h[5],shape=(h[2],h[3])); nd=np.stack([L[f-1,0:8],L[f-1,8:16],L[f-1,16:24]],1)
    for i in j: q=u[i]*2+1.; print('   crush',c[i],q,'nearest node',np.linalg.norm(nd-q,axis=1).argmin(),'%.1f'%np.linalg.norm(nd-q,axis=1).min(),'spread v %.1f'%v[inv.ravel()==i].std(0).mean())

"""modes.py - the plate. Free-edge square Kirchhoff plate by Ritz on Legendre products (nu = 0.33), written as the table
the film and the instrument share: for each mode its frequency parameter lambda = w a^2 sqrt(rho h / D) and its shape.
build/modes.f32: M x 512 x 512 f32, each scaled to rms 1. build/lambda.txt: the frequencies."""
import numpy as np, scipy.linalg as la
from numpy.polynomial import legendre as L
nu=.33; P=30; n=512; K=160
xq,wq=L.leggauss(80)
c=np.eye(P)*np.sqrt((2*np.arange(P)+1)/2)
v=np.array([L.legval(xq,c[i]) for i in range(P)]); d1=np.array([L.legval(xq,L.legder(c[i])) for i in range(P)]); d2=np.array([L.legval(xq,L.legder(c[i],2)) for i in range(P)])
I=lambda a,b:(a*wq)@b.T
A00,A11,A22,A02=I(v,v),I(d1,d1),I(d2,d2),I(v,d2)
out=[]
for px in (0,1):
    for py in (0,1):
        ix=np.arange(px,P,2); iy=np.arange(py,P,2); g=lambda A,i:A[np.ix_(i,i)]
        k=np.kron
        S=k(g(A22,ix),g(A00,iy))+k(g(A00,ix),g(A22,iy))+nu*(k(g(A02.T,ix),g(A02,iy))+k(g(A02,ix),g(A02.T,iy)))+2*(1-nu)*k(g(A11,ix),g(A11,iy))
        w,V=la.eigh((S+S.T)/2)
        for q in range(len(w)):
            if w[q]>1e-3: out.append((np.sqrt(w[q])*4,ix,iy,V[:,q].reshape(len(ix),len(iy))))   # side 2 -> side 1: x4
out.sort(key=lambda o:o[0]); lam=np.array([o[0] for o in out[:K]]); print(np.round(lam[:14],2),'(Leissa nu=.3: 13.47 19.60 24.27 34.80 34.80 61.09 61.09 63.69 69.27 77.17)')
x=(np.arange(n)+.5)/n*2-1; B=np.array([L.legval(x,c[i]) for i in range(P)])
Z=np.array([np.einsum('ab,ax,by->yx',C,B[ix],B[iy],optimize=True) for _,ix,iy,C in out[:K]])
# degenerate (odd,even)/(even,odd) pairs: a real square plate held at a corner-symmetric point shows sum and difference
i=0
while i<K-1:
    if abs(lam[i+1]/lam[i]-1)<1e-5: a,b=Z[i],Z[i+1]; s=np.sign((a*b.T).sum()); b=b*(s or 1); Z[i],Z[i+1]=(a+b)/2**.5,(a-b)/2**.5; i+=1
    i+=1
Z/=np.sqrt((Z**2).mean((1,2),keepdims=True)); Z.astype('<f4').tofile('build/modes.f32'); np.savetxt('build/lambda.txt',lam)
from PIL import Image
t=np.zeros((8*130,16*130),np.uint8)
for i in range(128): z=np.abs(Z[i,::4,::4]); t[i//16*130:i//16*130+128,i%16*130:i%16*130+128]=255*np.exp(-(z/.16)**2)
Image.fromarray(t).save('build/figures.png')

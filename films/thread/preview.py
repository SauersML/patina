import numpy as np,sys
from PIL import Image
import os
R=os.path.dirname(os.path.abspath(__file__)); z=np.load(R+'/build/card.npz'); L=z['lift']; B=z['bro']; P=len(L); W=1920
im=np.zeros((P,W,3)); th=(np.arange(W)%16)
dye=np.array([[.15,.22,.45],[.8,.12,.05],*[[.75,.42,.06]]*5,*[[.6,.55,.45]]*4,*[[.15,.4,.5]]*3,[.1,.14,.3],[.5,.45,.4]])
im[:]=np.array([.02,.03,.09]); m=L[:,th].astype(bool); im[m]=dye[np.broadcast_to(th,(P,W))[m]]*.5
C={1:[.95,.62,.15],2:[.8,.78,.7],3:[.8,.1,.04]}
def glyph(im,p,cx,h,hw,c):
    H=int(h*.6)+1; Wd=int(hw)+1; dy,dx=np.mgrid[-H:H+1,-Wd:Wd+1]; w=abs(dx)/hw; y=dy/h
    yc=.12+.62*w-1.15*w*w; th=.02+.17*np.maximum(1-w,0)**.6
    m=(abs(y-yc)<th)&(w<1)|((dx/(.12*hw))**2+((y-.03)/.42)**2<1)|((y<-.2)&(y>-.56)&(abs(w-(.05-(y+.2)*.55))<.06))
    for j,i in zip(*np.nonzero(m)):
        a=int(p)+j-H+int(h/2); b=int(cx)+i-Wd
        if 0<=a<P and 0<=b<W: im[a,b]=c
for p,x,d,c,v,s in B[np.argsort(B[:,4])]:
    h=max(4,d); hw=h*1.45*s
    for sg in(-1,1): glyph(im,p,960+sg*(x*860+8),h,hw,C[int(c)])
im=im[::-1]; I=Image.fromarray((np.clip(im,0,1)**(1/2.2)*255).astype(np.uint8)); I.resize((1280,int(P*2/3)),Image.LANCZOS).save(R+'/build/cloth.png')

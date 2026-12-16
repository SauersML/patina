#!/usr/bin/env python3
"""score.py - the loom card, the camera's marks and the light, for thread.asm. Run gen.py first."""
import sys,os,struct,numpy as np
R=os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0,R+'/../tools')
from score import *
R=os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0,R)
z=np.load(R+'/build/card.npz'); lift=z['lift']; bro=z['bro']; T=z['T']; chord=z['chord']; P=len(lift); NB_=P//16
SEC=T[-1]+8.0; L=Lanes(SEC); t=L.t; n=L.n
pk=lambda s: np.interp(s,T,np.arange(P+1),left=-1.0,right=P-1+.0)      # seconds -> pick (float)
# before the first pick the loom stands still at the end of a cycle; after the last it stays
T0=pk(t); T0=np.where(t<T[0],-1+.0*t,T0); T0=np.minimum(T0,P-1+.25)
sh=.5/FPS; T1=np.minimum(pk(t+sh),P-1+.25); T1=np.where(t+sh<T[0],-1,T1)
L.add('T',T0); L.add('dT',T1-T0)
Ts=smooth(np.clip(T0,-1,P),.0)                                        # the camera rides on this
B=lambda b: float(np.interp(b*16,np.arange(P+1),T)) if b<=NB_ else T[-1]+(b-NB_)*1.85                    # bar -> seconds
sec=lambda b: B(b)
# ------------------------------------------------------------------------------------------------ shots
# each: (from bar, to bar, keys). A key: (bar, cx, dy, dist, elev deg, azim deg, roll, fov deg, focus shift, aperture px, light az, light el, light power, spot radius)
# the target is (cx, fell + dy); the camera stands dist away at that elevation, azim 0 looks up the warp, away from the weaver
import shots
cam={k:np.zeros(n) for k in 'ox oy oz rx ry rz ux uy uz fx fy fz vx vy vz foc ap lx ly lz li lr tx ty steps spp wide reed key2 upl'.split()}
def ease(u): return u*u*(3-2*u)
def pose(s,shot):
    ks=shot['keys']; bs=[B(k[0]) for k in ks]; v=np.array([k[1:] for k in ks],float); s=np.clip(s,bs[0],bs[-1])
    i=int(np.clip(np.searchsorted(bs,s,'right')-1,0,max(len(bs)-2,0)))
    if len(bs)==1: return v[0]
    if shot.get('spline'):                                            # Catmull-Rom in time: no stops at the marks
        def tan(j):
            if j==0 or j==len(bs)-1: return np.zeros(v.shape[1])
            return (v[j+1]-v[j-1])/(bs[j+1]-bs[j-1])
        h=bs[i+1]-bs[i]; u=(s-bs[i])/h; a,b=v[i],v[i+1]; ta,tb=tan(i)*h,tan(i+1)*h
        return (2*u**3-3*u**2+1)*a+(u**3-2*u**2+u)*ta+(-2*u**3+3*u**2)*b+(u**3-u**2)*tb
    u=(s-bs[i])/(bs[i+1]-bs[i]); u=u if shot.get('linear') else ease(u); return v[i]*(1-u)+v[i+1]*u
def place(s,shot):
    cx,dy,ld,el,az,roll,fov,df,ap,laz,lel,li,lr=pose(s,shot); dist=np.exp(ld) if shot.get('log',1) else ld
    fell=float(np.clip(pk(s),-1,P-1)) if s>=T[0] else -1.
    if 'hold' in shot: fell=shot['hold']
    el,az,roll=np.radians([el,az,roll]); tgt=np.array([cx,fell+dy,0.])
    f=np.array([np.sin(az)*np.cos(el),np.cos(az)*np.cos(el),-np.sin(el)]); o=tgt-f*dist
    r=np.array([np.cos(az),-np.sin(az),0.]); u=np.cross(r,f); r,u=r*np.cos(roll)+u*np.sin(roll),u*np.cos(roll)-r*np.sin(roll)
    k=np.tan(np.radians(fov)/2); laz,lel=np.radians([laz,lel])
    return o,r*k,u*k,f,dist*(1+df),ap,np.array([np.sin(laz)*np.cos(lel),np.cos(laz)*np.cos(lel),np.sin(lel)]),li,lr,tgt
KP=pulse(t,T[np.nonzero(lift[:,0]&(np.r_[0,lift[:-1,0]]==0))[0]],1.,.055)          # the treadle comes down and the whole frame feels it
for i in range(n):
    s=t[i]; sh_=([shots.SHOTS[0]]+[q for q in shots.SHOTS if B(q['a'])<=s+1e-6])[-1]
    o,r,u,f,foc,ap,l,li,lr,tg=place(s,sh_); o2=place(s+sh,sh_)[0]; o=o-u/np.linalg.norm(u)*.0016*KP[i]*np.linalg.norm(o-tg)*(T0[i]<71*16)
    for k,v in zip('ox oy oz rx ry rz ux uy uz fx fy fz vx vy vz foc ap lx ly lz li lr tx ty steps spp wide reed key2 upl'.split(),
        [*o,*r,*u,*f,*(o2-place(s,sh_)[0]),foc,ap,*l,li,lr,tg[0],tg[1],(lambda e: 4 if e>62 else 5 if e>44 else 6 if e>36 else 7 if e>27 else 9)(np.degrees(np.arcsin(-f[2]))),sh_.get('spp',4),sh_.get('wide',0),sh_.get('reed',1),sh_.get('key2',.2),sh_.get('upl',1)]): cam[k][i]=v
for k,v in cam.items(): L.add(k,v)
L.add('fade',keys(t,*[(0,0),(.4,0),(2.4,1),(T[P-1]+4.9,1),(T[P-1]+8.6,0),(SEC+1,0)]))
TL=T[P-1]                                                             # the last pick. Then the cloth moves
L.add('wa',np.full(n,620.)); L.add('wp',np.clip((t-TL-.35)/3.9,0,1)*1.24); L.add('wb',keys(t,(0,7),(TL-9,7),(TL,11),(SEC+1,11))); L.add('wq',t*1.35)
# ---- what each warp is doing: how recently it sounded, and how hard it still rings
for v in range(16):
    ps=np.nonzero(lift[:,v])[0]; on=T[ps]
    ring=.55 if v in range(2,7) else .3
    if v==2: long=np.isin(ps//16,range(39,43))
    L.add(f'vib{v}',pulse(t,on+.0,np.where((ps//16>=39)&(ps//16<43),1.6,.42),ring))
    act=np.zeros(n)
    for a in on: act=np.maximum(act,np.where(t>=a-.12,np.exp(-np.maximum(t-a,0)/1.1),0))
    L.add(f'act{v}',smooth(act,.05))
L.add('beat',pulse(t,T[:-1],1.,.06))
L.add('kick',pulse(t,T[np.nonzero(lift[:,0])[0]],1.,.12))
save(R+'/build/score.bin',L,titles=[title('ii   thread',**shots.TITLE)])
# ---- the card itself, appended: lifts, weft dyes, birds; its place goes in the header's spare words
base=np.array([.016,.026,.085]); tint={7:[1,1,1],4:[.8,1.05,1.15],0:[1.15,.95,1.1],2:[.75,1.15,1.05],9:[1.35,.9,1.05],11:[.85,1.1,1.2],3:[2.6,.75,.95],5:[2.2,.8,.85]}
rg=np.random.default_rng(3); weft=np.array([base*tint[int(chord[p//16])]*(1+.10*rg.normal())*(1.5 if p%16==0 else 1) for p in range(P)],np.float32)
with open(R+'/build/score.bin','r+b') as f:
    f.seek(0,2); o=f.tell(); o+=-o%64; f.seek(o)
    f.write((lift.astype(np.uint32)@(1<<np.arange(16,dtype=np.uint32))).astype('<u4').tobytes()); o2=f.tell(); f.write(weft.astype('<f4').T.tobytes()); o3=f.tell(); b=bro[np.argsort(bro[:,4],kind='stable')]; f.write(b.astype('<f4').tobytes())
    f.seek(32); f.write(struct.pack('<5I',o,o2,o3,P,len(bro)))
with open(R+'/build/lanes.inc','a') as f: f.write(f'%define NPICK {P}\n')

#!/usr/bin/env python3
"""score.py - what the music tells the ice: the weather, the light each voice carries in its own arm, and the camera."""
import json,os,sys,subprocess,hashlib,numpy as np
D=os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0,D+'/../tools')
from score import *; from weather import weather,NF
if not os.path.exists(f'{D}/build/ev.json'): subprocess.run([sys.executable,f'{D}/ice.py'],check=True)
ev=json.load(open(f'{D}/build/ev.json')); L=Lanes(146.8); n=L.n; t=L.t; W=weather(ev)[:n]
R=smooth(np.loadtxt(f'{D}/radius.txt')[:n],.6)
for k,nm in enumerate('steps rho beta alpha theta kappa mu gamma tip'.split()): L.add(nm,W[:,k])
main=[e for e in ev if e[7]==0]
# every note of the round leaves a terrace in the thickness of the ice that is growing while it sounds
on={}
for b,d,r,v,j,ph,k,kd in main: on.setdefault(round(b,2),[]).append(v)
L.add('ring',sum(np.where(t>=b,np.exp(-np.maximum(t-b,0)/.55),0)*min(sum(v),2)*.16 for b,v in on.items() if b<84))
# arm j glows where the ice is that grew when the first voice sang what voice j sings now: 8 j seconds ago
tau=np.zeros((6,n)); amp=np.zeros((6,n))
for b,d,r,v,j,ph,k,kd in main:
    if b<84: x=t-b; amp[j]=np.maximum(amp[j],np.where((x>=-.05)&(x<d+1.5),v*np.minimum((x+.05)/.12,1)*(.35+.65*np.exp(-np.maximum(x,0)/1.4))*np.exp(-np.maximum(x-d,0)/.35),0)); 
for j in range(6): tau[j]=(t-8*j)*30-4
def read(j,t0,a):                                       # the reading: from the centre to the tip in the 8 s of a phrase
    global tau,amp
    x=t-t0; m=(x>-.3)&(x<10); tau[j][m]=(6+84*np.clip(x[m]/8,0,1.02)**1.0)*30; e=np.zeros(n)
    for b in (0,3,4,6): y=x-b; e=np.maximum(e,np.where(y>=0,np.minimum(y/.12,1)*(.45+.55*np.exp(-np.maximum(y,0)/1.2)),0))
    amp[j][m]=(e*a*np.clip((9.6-x)/1.6,0,1))[m]
read(0,98,1.25); read(3,98,1.0)
for j in range(6): read(j,109+j,2.2)
x=t-132; m=x>-.3; tau[0][m]=(6+84*np.clip(x[m]/6.4,0,1.02))*30; e=np.zeros(n)     # the last question goes out along one arm and stays at its tip
for b in (0,3,4,6): e=np.maximum(e,np.where(x>=b,np.minimum((x-b)/.12,1)*(.5+.5*np.exp(-np.maximum(x-b,0)/1.4)),0))
amp[0][m]=(e*7*np.clip((15.5-x)/3,0,1))[m]
for j in range(6): L.add(f'tau{j}',tau[j])
for j in range(6): L.add(f'amp{j}',amp[j])
L.add('front',keys(t,(0,0),(84,0),(87.5,2900),(147,2900))); L.add('flash',keys(t,(0,0),(83.99,0),(84.3,1.),(97,1.),(97.5,0.),(147,0)))
# ---- camera: cuts are lists of (t0,t1,{lane: keys})
cam={k:np.zeros(n) for k in 'cx cy s rot kx ky'.split()}
def shot(a,b,ang,fol,s,rot,kx=(0,0),ky=(0,0),off=(0,0)):
    m=(t>=a)&(t<b); u=np.clip((t[m]-a)/(b-a),0,1); e=u; g=lambda p:p[0]+(p[1]-p[0])*e
    an=np.radians(g(ang)); f=g(fol); r=R[m]*f; cam['cx'][m]=r*np.cos(an); cam['cy'][m]=r*np.sin(an); cam['s'][m]=np.exp(g(np.log(s))); cam['rot'][m]=np.radians(g(rot)); cam['kx'][m]=g(kx); cam['ky'][m]=g(ky)
    c,sn=np.cos(cam['rot'][m]),np.sin(cam['rot'][m]); X=off[0]*cam['s'][m]; Y=off[1]*cam['s'][m]; cam['cx'][m]-=c*X-sn*Y; cam['cy'][m]-=sn*X+c*Y
T1=lambda *a:a
shot(0,20,   (0,0),(0,0),   (.062,.115),(8,22),   off=(0,-60))
shot(20,34,  (0,0),(.80,.86),(.052,.060),(24,34),  (.00016,.00020),(-.00026,-.00032),off=(120,0))
shot(34,48,  (90,90),(.62,.74),(.105,.120),(-14,-4), (-.00012,-.00012),(.00030,.00034))
shot(48,60,  (120,120),(.88,.95),(.060,.072),(98,86),(.00022,.00030),(.00012,.00012),off=(150,-40))
shot(60,70,  (30,30),(.80,.74),(.14,.20),(-24,-32))
shot(70,84,  (0,0),(.93,.955),(.080,.115),(-28,-38),(-.0002,-.00026),(-.0001,-.0001),off=(-170,30))
shot(84,98,  (0,0),(0,0),   (.93,1.05),(4,16))
shot(98,109, (0,0),(0,0),   (.30,.42),(-20,-14),(.00006,.0001),(-.0002,-.0002))
shot(109,123,(0,0),(0,0),   (.98,1.20),(16,40),(.00006,.0001),(.0002,.00026))
shot(123,147,(0,0),(0,0),   (1.20,6.6),(40,74),(.0001,.0002),(.00026,.00034))
for k,v in cam.items(): L.add(k,v)
# ---- light: one cold window behind, up to the left; one warm lamp low on the other side
br=np.interp(t,[0,3,8,20,48,70,80,81.5,83.8,84.05,86,96,98,109,123,140,145.2,146.6],[0,.6,1.,1.1,1.3,1.4,1.5,.7,.16,.4,.55,.6,.9,1.,1.3,1.2,.35,.3])
L.add('key',br); L.add('warm',keys(t,(0,0),(8,.1),(20,.5),(48,.6),(80,.9),(83.8,.1),(84,.4),(87,1),(98,.8),(147,.9)))
L.add('kang',smooth(np.interp(t,[0,20,48,84,98,123,147],[0,.25,-.25,.35,.0,.35,.5]),2.))
L.add('film',keys(t,(0,0),(84,0),(87,1.),(94,.75),(99,.0),(147,.0)))
L.add('ringl',keys(t,(0,0),(83.95,0),(84.1,1.),(90,.8),(97.4,.0),(110,0),(122,.12),(132,.35),(147,.5)))
L.add('mist',keys(t,(0,0),(2,0),(6,1),(83,1),(92,0),(147,0)))
L.add('fdist',np.where(t<123,4.2,cam['s'])); L.add('famt',np.where(t<123,keys(t,(0,0),(3,0),(12,.4),(80,.5),(83.8,.2),(84.2,.25),(96,.5),(147,.5)),keys(t,(0,.4),(123,.4),(129,1.4),(140.2,1.6),(143.6,0),(147,0))))
L.add('fx',np.where(t<123,cam['cx']*2.2,0)); L.add('fy',np.where(t<123,cam['cy']*2.2,0)); L.add('fblur',np.where(t<123,420.,15.))
L.add('dof',np.where((t>=20)&(t<84)|(t>=98)&(t<109),66.,np.where((t>=109)&(t<123),34.,0)))
L.add('fade',keys(t,(0,1),(143.2,1),(146.3,0),(147,0)))
L.add('grow',np.gradient(R)*30)
ttl=[title('iv   ice',y=860,size=44,t_in=1.4,t_out=6.2,level=.38)]
save(f'{D}/build/score.bin',L,titles=ttl)
h=hashlib.md5(np.stack(L.d[:10],1).tobytes()).hexdigest(); q='/tmp/ice_ck/hash'
if os.path.isdir('/tmp/ice_ck') and (not os.path.exists(q) or open(q).read()!=h):
    for f in os.listdir('/tmp/ice_ck'): os.remove(f'/tmp/ice_ck/{f}')
    open(q,'w').write(h); print('weather changed: checkpoints cleared')

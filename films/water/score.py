#!/usr/bin/env python3
"""score.py - what the music tells the picture: every note a raindrop (time, size, place), the light, the shots."""
import sys,os,json,subprocess,numpy as np
H=os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0,H+'/../tools')
from score import *
os.makedirs(H+'/build',exist_ok=True)
subprocess.run([sys.executable,H+'/compose.py'],check=True)
subprocess.run([sys.executable,H+'/compose.py'],check=True,env=dict(os.environ,SKETCH='1'),stdout=subprocess.DEVNULL); T=json.load(open(H+'/build/marks.json'))
LX,LY,D=3.2,1.8,.25
def place(p):
    """pitch decides the place: the note's name is the angle (E at the left, then clockwise by semitones),
    its height is the distance from the middle. Low notes fall near the centre, high ones by the edge."""
    a=np.radians(200-30*((p-4)%12)); r=.10+.90*np.clip((p-22)/84,0,1); return LX/2+.93*LX/2*r*np.cos(a),LY/2+.90*LY/2*r*np.sin(a)
with open(H+'/build/places.inc','w') as f:
    for i,p in enumerate((76,78,83,81,80)): x,y=place(p); f.write(f'%define PLX{i} {x:.5f}\n%define PLY{i} {y:.5f}\n')
ev=events(H+'/build/sketch.song',H+'/build/events.json')['events']; ch={}
raw=[e for e in ev if e['type']=='on']
rng=np.random.default_rng(3); rows=[]
for e in raw:
    p=float(e['note']); v=float(e['vel']); t=e['t']; x,y=place(p); s=.35 if t<T['S'] or t>T['C'] else 1.
    x+=rng.normal(0,.006+.030*(s==1.)); y+=rng.normal(0,.006+.030*(s==1.))
    R=(.027+(.0060-.027)*np.clip((p-24)/76,0,1))*(.75+.6*v); hh=(.004+.030*v)*(R/.012)**.35
    rows.append((t,R,hh,v,0,x,y,v*(1.3-.5*np.clip((p-24)/76,0,1))))
SEC=T['END']+6.5; L=Lanes(SEC); t=L.t
# ---- shots: (start, name, eye0, eye1, target0, target1, tan(half fov), aperture, focus or None, {options})
c=(LX/2,LY/2); top=lambda x,y,h:((x,y,h),(x,y+.0001,0)); FULL=dict(sw=(-.24,-.10,3.9),fw=(-.05,-.028,3.3))
def P(p): return place(p)
E5,Fs,B5,A5,Gs=(P(p) for p in (76,78,83,81,80))
S=json.load(open(H+'/build/shots.json')) if False else []
def windows(s):
    """the patch of water and of floor this framing can see (both ends of its move), with room for the slant of the sun"""
    X=[];Y=[];FX=[];FY=[]
    for e,g in zip(s['e'],s['g']):
        e=np.array(e,float); f=np.array(g,float)-e; f/=np.linalg.norm(f); up=np.array([0,0,1.]) if s.get('upz') else np.array([0,1.,0])
        r=np.cross(f,up); r/=np.linalg.norm(r); u=np.cross(r,f)
        for a in np.linspace(-1,1,9):
            for b in np.linspace(-1,1,9):
                q=f+r*a*s['tf']*16/9+u*b*s['tf']; q/=np.linalg.norm(q)
                if s.get('under'):
                    if q[2]<.05: q[2]=.05
                    p=e+q*(-e[2]/q[2]); X+=[p[0]]; Y+=[p[1]]; w=q.copy(); w[2]=-w[2]; h=p+w*(D/-w[2])*1.0; FX+=[h[0]]; FY+=[h[1]]
                else:
                    if q[2]>-.02: q[2]=-.02
                    p=e+q*(-e[2]/q[2]); k=q/1.333; k[2]=-np.sqrt(1-k[0]**2-k[1]**2); h=p+k*(D/-k[2]); X+=[p[0]]; Y+=[p[1]]; FX+=[h[0]]; FY+=[h[1]]
    fx0,fx1,fy0,fy1=max(-.05,min(FX)-.04),min(LX+.05,max(FX)+.04),max(-.03,min(FY)-.04),min(LY+.03,max(FY)+.04)
    fw=max(fx1-fx0,(fy1-fy0)*16/9,.3); fc=((fx0+fx1)/2,(fy0+fy1)/2)
    if fw>2.7: F=FULL['fw']
    else: F=(fc[0]-fw/2,fc[1]-fw*9/32,fw)
    x0,x1=max(-.35,min(min(X),F[0])-.02),min(LX+.35,max(max(X),F[0]+F[2]+.09)+.02); y0,y1=max(-.1,min(min(Y),F[1])-.02),min(LY+.29,max(max(Y),F[1]+F[2]*9/16+.21)+.02)
    sw=max(x1-x0,(y1-y0)*16/9); G=FULL['sw'] if sw>3.5 else ((x0+x1)/2-sw/2,(y0+y1)/2-sw*9/32,sw)
    return G,F
def shot(t0,name,e0,e1,g0,g1,tf,apt=0,foc=None,**k): S.append(dict(t=t0,name=name,e=(e0,e1),g=(g0,g1),tf=tf,apt=apt,foc=foc,**k))
exec(open(H+'/shots.py').read())
S.sort(key=lambda s:s['t'])
cols={k:np.zeros(L.n) for k in 'ex ey ez tx ty tz fov upz apt foc under relief spp shot swx swy sww fwx fwy fww'.split()}
for i,s in enumerate(S):
    a=s['t']; b=S[i+1]['t'] if i+1<len(S) else SEC; m=(t>=a-1e-6)&(t<b-1e-6); u=(t[m]-a)/(b-a); u=u if s.get('lin') else u*u*(3-2*u)*.6+u*.4
    e=[s['e'][0][j]+(s['e'][1][j]-s['e'][0][j])*u for j in range(3)]; g=[s['g'][0][j]+(s['g'][1][j]-s['g'][0][j])*u for j in range(3)]
    for k,v in zip(('ex','ey','ez','tx','ty','tz'),e+g): cols[k][m]=v
    fd=np.sqrt(sum((x-y)**2 for x,y in zip(e,g))); cols['foc'][m]=s['foc'] or fd; cols['fov'][m]=s['tf']; cols['apt'][m]=s['apt']; cols['upz'][m]=s.get('upz',0)
    cols['under'][m]=s.get('under',0); cols['relief'][m]=s.get('relief',0); cols['spp'][m]=s.get('spp',4); cols['shot'][m]=i
    sw,fw=windows(s); s['w']=(sw,fw)
    for k,v in zip(('swx','swy','sww'),sw): cols[k][m]=v
    for k,v in zip(('fwx','fwy','fww'),fw): cols[k][m]=v
for k,v in cols.items(): L.add(k,v)
LT={k:keys(t,*v) for k,v in LIGHT.items()}
for k,v in LT.items(): L.add(k,v+FLASH.get(k,0)*flash(t))
save(H+'/build/score.bin',L,events=rows,titles=[title('iii   water',x=960,y=560,t_in=1.0,t_out=5.6,level=.55)])
print({k:round(v,1) for k,v in T.items()}); print('\n'.join(f"  {s['name']:8} frame {int(s['t']*30+.999):5}  water {s['w'][0][2]:.2f} m  floor {s['w'][1][2]:.2f} m" for s in S))

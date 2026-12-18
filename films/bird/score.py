#!/usr/bin/env python3
"""score.py - what the strings tell the flock. Reads build/notes.json (compose.py) and writes build/score.bin + lanes.inc.

The flock has a spine of eight nodes: v1 v2 v3 v4 a1 a2 c1 c2. Every change of harmony turns the flock, and node k turns when
desk k plays its new note. The birds steer for the nearest stretch of spine; everything else they do is each other."""
import json,os,sys
import numpy as np
D=os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0,D+'/../tools')
from score import *
J=json.load(open(D+'/build/notes.json')); S=J['sec']; T_END=J['end']+3; STR=J['strike']; PEAK=J['peak']; FS=J['fsharp']; POUR=S['pour']
L=Lanes(T_END); t=L.t; n=L.n; rng=np.random.default_rng(11)
nodes=['v1','v2','v3','v4','a1','a2','c1','c2']
on={d:np.array(sorted(x['t'] for x in J['notes'] if x['desk']==d)) for d in nodes}
def K(*kv): return keys(t,*kv)
# ------------------------------------------------------------------ turns: (first onset, direction of travel, seconds per desk)
turns=[(S['one']+5.3,0,.0),(17.5,0,.0)]
bt=lambda b0,k,per: np.interp(b0+k*per,[0,1],[0,1])
g0,g1=S['gather'],S['turn']
for k in range(4): turns.append((g0+(g1-g0)*(k*2+.02)/8,k%2,.22))
turns+= [(a,w,s*.93) for a,w,s in J['wave']]
turns+= [(STR-.25,0,.03),(STR+3.6,1,.12),(STR+6.8,0,.15)]
a0,a1=S['all'],S['peak']
for k in range(8): turns.append((a0+(a1-a0)*k/8,k%2,.17))
turns+= [(a1,0,.12),(a1+3.9,1,.12),(a1+6.3,0,.12),(PEAK,1,.10),(PEAK+2.6,0,.1)]
turns.sort()
# ------------------------------------------------------------------ the leader: constant speed, a new heading at every turn, always near home
V0=10.5; SUB=4; dt=1/FPS/SUB; N8=8
home=np.array([0.,52.,330.])
box=np.array([62.,17.,58.])
nt=n*SUB; tt=np.arange(nt)*dt
P=np.zeros((nt,3)); H=np.zeros((nt,3)); p=np.array([-30.,16.,112.]); h=np.array([1.,.05,-.2]); h/=np.linalg.norm(h); hd=h.copy(); ti=0
tl=[a for a,_,_ in turns]
for i in range(nt):
    if ti<len(tl) and tt[i]>=tl[ti]:
        nx=tl[ti+1] if ti+1<len(tl) else tl[ti]+6
        d=min(nx-tl[ti],6.)*V0; best=None                                  # pick the heading whose leg ends best placed, but really turns
        for a in np.linspace(-np.pi,np.pi,48,endpoint=False):
            for e in (-.32,-.12,.1,.3):
                u=np.array([np.cos(a)*np.cos(e),np.sin(e),np.sin(a)*np.cos(e)]); q=(p+u*d*.8-(home if tt[i]>S['gather']+10 else np.array([2,17.,112.])))/(box if tt[i]>S['gather']+10 else np.array([17.,3.5,14.])); c=h@u
                s=(np.maximum(abs(q)-.35,0)**2).sum()*4+1.6*abs(c+.25)+.5*abs(u[2])+.12*rng.random()
                if best is None or s<best[0]: best=(s,u)
        hd=best[1]; ti+=1
    w=2.6 if ti>6 else 1.3                                                    # rad/s
    ax=np.cross(h,hd); sn=np.linalg.norm(ax); an=np.arctan2(sn,h@hd)
    if an>1e-4:
        if sn<1e-3: ax=np.array([0,1.,0]); sn=1
        ax=ax/sn; r=min(w*dt*min(1,an/.35+.05),an); h=h*np.cos(r)+np.cross(ax,h)*np.sin(r)+ax*(ax@h)*(1-np.cos(r)); h/=np.linalg.norm(h)
    q=np.clip((tt[i]-(S['gather']-6))/20,0,1); q=q*q*(3-2*q); hm=np.array([2,17.,112.])*(1-q)+home*q       # the first ones are near us; the crowd is farther off
    p=p+h*V0*dt; p=p+(hm-p)*np.array([.22,.3,.22] if q<1 else [.02,.05,.02])*dt; P[i]=p; H[i]=h
# ------------------------------------------------------------------ delays: node k hears turn j this much after its first desk
dl=np.zeros((nt,N8)); 
for j,(a,w,s) in enumerate(turns):
    b=turns[j+1][0] if j+1<len(turns) else 1e9
    m=(tt>=a)&(tt<b); o=np.arange(N8) if w==0 else np.arange(N8)[::-1]; dl[m]=o*s*1.25
kk=np.hanning(int(.8/dt)); kk/=kk.sum()
for k in range(N8): dl[:,k]=np.convolve(np.pad(dl[:,k],len(kk)//2,'edge'),kk,'same')[len(kk)//2:len(kk)//2+nt]
def at(A,ts): return np.stack([np.interp(ts,tt,A[:,c]) for c in range(3)],1)
def KS(*kv):
    return np.interp(tt,t,keys(t,*kv))
# ------------------------------------------------------------------ formation: a ribbon of length LEN along AX, bent by BEND, twisted by TW
LEN=KS((0,8),(g0,16),(g0+18,46),(g1,74),(g1+8,130),(g1+15,84),(g1+22,160),(STR-3,80),(STR-.3,62),(STR+2.5,88),(STR+7,56),(S['inside'],70),(a0,96),(a0+8,165),(a0+15,96),(a0+22,175),(a1,112),(PEAK,140),(POUR,70),(POUR+4,60),(T_END,60))
phi=KS((0,.0),(g0,.3),(g1,-.4),(g1+14,.5),(STR,.1),(S['inside'],-.2),(a0,.35),(a0+16,-.5),(a1,.2),(PEAK,-.15),(T_END,.1))
az=KS((0,.2),(g1,-.5),(g1+16,.7),(STR,.0),(a0,.6),(a0+18,-.5),(PEAK,.2),(T_END,0))
bend=KS((0,.1),(g0,.2),(g1,.45),(g1+9,-.5),(g1+20,.6),(STR,.0),(a0,-.4),(a0+12,.6),(a0+24,-.6),(PEAK,.35),(POUR,0),(T_END,0))
tw=KS((0,0),(g1,1.),(g1+12,2.8),(STR-2,1.4),(STR+8,.8),(a0,1.6),(a0+16,3.6),(PEAK,2.4),(POUR,.3),(T_END,0))
roll=.25+.35*np.sin(tt*.11)+.9*np.sin(tt*.043+1)
AX=np.stack([np.cos(phi)*np.cos(az),np.sin(phi),np.cos(phi)*np.sin(az)],1); UP=np.array([0,1.,0]); SD=np.cross(AX,UP); SD/=np.linalg.norm(SD,axis=1)[:,None]; NV=np.cross(SD,AX)
s8=(np.arange(8)-3.5)/7
RT=KS((0,4),(g0,10),(g0+16,24),(g1,32),(g1+8,20),(g1+16,34),(g1+23,22),(STR,38),(a0,34),(a0+8,22),(a0+16,40),(a0+24,26),(a1,38),(PEAK,46),(POUR,22),(POUR+5,12),(T_END,12))
RN=KS((0,3),(g0,4),(g1,6),(STR-2,7),(STR,9),(a0,6),(a1,7),(PEAK,9),(POUR,7),(T_END,6))
C=[];VC=[];BN=[];R1=[];R2=[]
strike=KS((0,0),(STR-.15,0),(STR+.9,1),(STR+2.4,1),(STR+5.4,0),(T_END,0))                        # the falcon opens the middle
for k in range(8):
    ts=np.clip(tt-dl[:,k],0,None); c=at(P,ts); v=at(H,ts)*V0; s=s8[k]
    off=AX*(LEN*s)[:,None]+NV*(LEN*bend*(4*s*s-.33)*.5)[:,None]+SD*(LEN*.16*np.sin(s*5+tt*.31))[:,None]+NV*(LEN*.09*np.sin(s*7-tt*.47))[:,None]
    off=off+(AX*(np.sign(s)*46*(1-.6*abs(s)))+UP*(np.sign(s)*13))*strike[:,None]
    ps=(4 if 0 else 1); q=c+off; q[:,1]=np.maximum(q[:,1],KS((0,13),(g0,16),(g0+12,24),(T_END,24)))
    a=roll+tw*s; b=NV*np.cos(a)[:,None]+SD*np.sin(a)[:,None]
    C.append(q);VC.append(v);BN.append(b); pr=(1-.55*abs(2*s)**2.2)*(1+.35*np.sin(s*9+tt*.23)); pr=pr*(1-.55*strike*(abs(s)<.2)); R1.append(RT*pr); R2.append(RN*(.75+.25*pr))
# ------------------------------------------------------------------ the pour: the spine becomes a funnel into the reed bed
RB=np.array([14.,1.5,300.]); u=np.clip((tt-POUR)/2.6,0,1); u=u*u*(3-2*u)
for k in range(8):
    f=k/7; fun=np.stack([RB[0]+(1-f)**2*52*np.sin(tt*.8+.6)+11*np.sin(f*5.5+tt*1.9)*(1-f),RB[1]+62*(1-f)**1.35+0*tt,RB[2]+(1-f)**2*24*np.cos(tt*.45)],1)
    j=min(k+1,7); g=(k+1)/7; nxt=np.stack([RB[0]+max(1-g,0)**2*52*np.sin(tt*.8+.6)+11*np.sin(g*5.5+tt*1.9)*max(1-g,0),RB[1]+62*max(1-g,0)**1.35-(6 if k==7 else 0)+0*tt,RB[2]+max(1-g,0)**2*24*np.cos(tt*.45)],1)
    d=nxt-fun; d/=np.linalg.norm(d,axis=1)[:,None]+1e-6
    C[k]=C[k]*(1-u)[:,None]+fun*u[:,None]; VC[k]=VC[k]*(1-u)[:,None]+d*(15*u)[:,None]; R1[k]=R1[k]*(1-u)+(2.2+17*(1-f)**2.4)*u; R2[k]=R2[k]*(1-u)+(2.2+11*(1-f)**2.4)*u
if __name__=='__main__':
    dec=slice(None,None,SUB)
    for k in range(8):
        v=np.gradient(C[k],dt,axis=0); q=np.linalg.norm(v,axis=1)[:,None]; VC[k]=v*np.minimum(1,(14+8*u[:,None])/np.maximum(q,1e-3))*.85+VC[k]*.15; dn=KS((0,0),(POUR+6.,0),(POUR+9.,1),(T_END,1))[:,None]; VC[k]=VC[k]*(1-dn)+np.array([0,-20.,0])*dn
    for nm_,A in (('NX',[c[dec,0] for c in C]),('NY',[c[dec,1] for c in C]),('NZ',[c[dec,2] for c in C]),('UX',[c[dec,0] for c in VC]),('UY',[c[dec,1] for c in VC]),('UZ',[c[dec,2] for c in VC]),
                 ('RT',[c[dec] for c in R1]),('RN',[c[dec] for c in R2]),('BX',[c[dec,0] for c in BN]),('BY',[c[dec,1] for c in BN]),('BZ',[c[dec,2] for c in BN])):
        for k in range(8): L.add(f'{nm_}{k}',A[k][:n])
    cen=np.mean(C,0)[dec][:n]
    # -------------------------------------------------------------- how many birds: a few, then hundreds, then a hundred thousand
    NMAX=float(os.environ.get('NBIRDS',98304))
    cnt=np.exp(np.interp(t,[0,5.2,9,15,18,g0,g0+7,g0+15,g0+24,g1,g1+8,g1+18,STR,1e3],np.log([5,11,19,30,70,260,1400,7000,24000,46000,72000,92000,NMAX,NMAX]))); cnt[t<5.0]=0
    L.add('nact',np.floor(cnt)); L.add('CX',cen[:,0]); L.add('CY',cen[:,1]); L.add('CZ',cen[:,2]); L.add('khom',K((0,3),(g0+8,7),(g1+4,6.5),(g1+12,1.6),(STR-1,2.4),(STR,0),(STR+2.6,.3),(STR+5,4.2),(a0,1.3),(a1,1.5),(POUR,1.5),(POUR+2,0),(T_END,0)))
    side=np.where((np.floor(t/7.3)%2)==0,-1.,1.); L.add('SX',cen[:,0]+side*K((0,44),(g0-3,48),(g0+7,92),(g1,112),(STR,135),(T_END,140))); L.add('SY',cen[:,1]+K((0,-2),(g0,-3),(g0+8,-14))+K((0,3),(g0,4),(g0+8,9))*np.sin(t*1.3)); L.add('SZ',cen[:,2]+K((0,8),(g0,12),(g0+8,40))*np.sin(t*.77)); L.add('SR',K((0,5),(g0,9),(g0+15,16),(g1,24),(T_END,26))); VS=np.stack([-side*11.,0*t,0*t],1); near=[(17.6,-9,3.5,9,.9),(g0+10.6,11,3,8,.5),(g0+15.4,-12,4,10,.35),(g0+21.,8,3.,7,.25),(g1+2.2,-10,4,9,.2),(g1+9.6,12,3.,8,.2)]
    for a,x,y,z,w in near:
        m=(t>=a)&(t<a+w); e=np.array([x,y,z]); v=cen[m]-e; v/=np.linalg.norm(v,axis=1)[:,None]; VS[m]=v*11.5
        for nm_,c in (('SX',x),('SY',y),('SZ',z),('SR',4.)): L.d[L.names.index(nm_)][m]=c
    for c,nm_ in enumerate(('SV','SVY','SVZ')): L.add(nm_,VS[:,c])
    # -------------------------------------------------------------- the birds' manners
    L.add('ksep',K((0,6),(T_END,6))); L.add('rsep',K((0,1.0),(g0+15,.8),(g1,.62),(S['inside']-1.5,.62),(S['inside']+2,1.1),(a0-1,1.1),(a0+3,.62),(POUR,.62),(POUR+2.2,.36),(T_END,.36))); L.add('rho0',K((0,.6),(g1,.95),(S['inside']-1.5,.95),(S['inside']+2,.34),(a0-1,.34),(a0+3,.95),(POUR,.95),(POUR+2.2,4.5),(T_END,4.5))); L.add('kprs',K((0,9),(POUR,9),(POUR+2.2,5),(T_END,5))); L.add('kcom',K((0,.7),(T_END,.7))); L.add('jit',K((0,9),(g0,24),(T_END,24)))
    L.add('kali',K((0,2.6),(T_END,2.6))); L.add('kcen',K((0,5),(g1,6),(T_END,6))); L.add('kgui',K((0,.7),(g1,1.5),(STR,.6),(a0,1.5),(POUR,1.3),(POUR+3,3.2),(T_END,3.2)))
    L.add('torn',K((0,.5),(g1,1.0),(POUR,.9),(POUR+3,.3),(T_END,.3))); L.add('kin',K((0,.7),(g1,.55),(POUR,.6),(POUR+2.4,2.6),(T_END,2.2)))
    L.add('knoi',K((0,1.5),(g1,7),(STR,6),(a0,7.5),(PEAK,8),(POUR,3),(T_END,2))); L.add('v0',K((0,10),(g1,10.5),(POUR,11),(POUR+3,20),(T_END,20))); L.add('land',np.where(t>POUR+.8,1,0))
    # -------------------------------------------------------------- the falcon: high, then down through the middle on the strike, away low
    j=int(STR*FPS); tgt=cen[j]; f0=tgt+np.array([-70,60,-10.]); f1=tgt+np.array([60,-20,14.])
    q=np.clip((t-(STR-2.1))/2.1,0,None); fx=np.where(q[:,None]<=1,f0+(tgt-f0)*(q**1.7)[:,None],tgt+(f1-tgt)*np.minimum((q-1)*1.05,4)[:,None]); fx=np.stack([smooth(fx[:,c],.09) for c in range(3)],1); fv=np.gradient(fx,axis=0)*FPS
    for c,nm_ in enumerate('XYZ'): L.add('F'+nm_,fx[:,c]); L.add('FV'+nm_,fv[:,c])
    L.add('amax',K((0,25),(STR-.8,25),(STR-.3,46),(STR+1.5,40),(STR+4,25),(T_END,25))); L.add('fswp',K((0,.0),(STR-2.2,.1),(STR-1.4,.85),(STR+.5,.8),(STR+1.6,.1),(T_END,.1))); L.add('fear',K((0,0),(STR-1.6,0),(STR-.6,1),(STR+2.2,1),(STR+4,0),(T_END,0)))
    exec(open(D+'/shots.py').read())
    save(D+'/build/score.bin',L,titles=[title('v   bird',y=405,t_in=1.,t_out=5.6,level=.42)])

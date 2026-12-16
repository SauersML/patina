#!/usr/bin/env python3
"""ice.py - writes ice.song. One line, six voices, one arm each.

The line is a round of six 8-beat phrases; phrase 1 is the motif (1 2 5 4, 3:1:2:2), phrase 2 the motif at the fifth, phrase 6
its mirror. A voice enters every 8 beats, so once all six are in, every bar holds all six phrases at once and stacks into
B F# C#  |  A C# E G# C#  |  E D F# A C#  |  F# C E G B D : each chord pure (just ratios chosen per slot, not per scale).
Turning the crystal by one arm and moving the round on by one phrase are the same operation.
No D# anywhere, not even as an overtone: the fifth partial is left out of every voice (the third comes home in film V)."""
import itertools,json,os,random,sys
from fractions import Fraction as F
import numpy as np
D=os.path.dirname(os.path.abspath(__file__)); B4=440*2**(2/12); random.seed(6)
P=[[(1,3),(F(9,8),1),(F(3,2),2),(F(4,3),2)],            # the motif
   [(F(3,2),3),(F(27,16),1),(F(9,4),2),(2,2)],          # at the fifth
   [(F(9,4),6),(F(12,5),2)],                            # the summit, held
   [(None,4),(F(9,5),2),(F(8,5),2)],                    # breath, and down
   [(F(3,2),3),(F(27,20),1),(F(6,5),2),(F(16,15),2)],   # descent to the C natural
   [(1,3),(F(9,10),1),(F(27,40),2),(F(3,4),2)]]         # the motif's mirror
VEL=[.62,.72,.60,.58,.60,.54]
T0,CY,END,CHORD,LAST=8,8,80,84,146
def at(ph,b):
    t=0
    for r,d in P[ph]:
        if t<=b<t+d: return r and F(r)
        t+=d
# ---- every vertical of the full round
def rough(fs,am):                                       # Plomp-Levelt, Sethares' fit
    s=0
    for (f,a),(g,b) in itertools.combinations(zip(fs,am),2):
        lo=min(f,g); x=.24*abs(f-g)/(.0207*lo+18.96); s+=a*b*(np.exp(-3.51*x)-np.exp(-5.75*x))
    return s
if __name__=='__main__' and '-v' in sys.argv:
    for b in (0,3,4,6):
        v=sorted(at(k,b) for k in range(6) if at(k,b)); w=[]
        for x,y in itertools.combinations(v,2):
            q=y/x
            while q>=2: q/=2
            w.append((max(q.numerator,q.denominator),str(q)))
        fs=[float(r)*B4*k for r in v for k in (1,2,3,4)]; am=[a for r in v for a in (1,.3,.15,.05)]
        print(f'beat {b}:',' '.join(str(x) for x in v),'| worst',max(w)[1],f'| roughness {rough(fs,am):.3f}')
ev=[]                                                   # (beat,dur,ratio,vel,voice,phrase,slot,kind)
def add(tr,b,d,r,v): tr.append((b,d,float(r)*B4,v))
S=[[] for _ in range(6)]; W=[[] for _ in range(6)]; cel=[]; bass=[]; low=[]
for j in range(6):
    st=T0+CY*j; ph=0; t=st
    while t<END:
        cyc=(t-T0)//CY; b=t; lap=(t-st)//(CY*6)
        for k,(r,d) in enumerate(P[ph]):
            if r:
                h=random.gauss(0,.012); swell=(.62,.68,.74,.80,.88,.96,1.0,1.08,1.2)[cyc]; v=VEL[ph]*swell*(1.0 if k in(0,2) else .86)*random.uniform(.95,1.05)
                if j==0 and cyc==0: v*=1.25
                hold=d+(1.2 if b+d>=END else 0)
                add(S[j],b+h,hold,r,min(v,1)); add(W[j],b+h,hold,r,min(v*.9,1)); ev.append((b,hold,float(r),v,j,ph,k,0))
                if cyc>=7: add(S[j],b+h+.02,hold,r*2,min(v*.55,1))                     # the glass an octave up: colder
                if cyc>=7 and k!=1: add(W[(j+3)%6],b+h,hold,F(r)/2,min(v*.6,1))         # and an octave down: wider
            b+=d
        t+=CY; ph=(ph+1)%6
# ---- celesta: the six arms in turn, one after another round the crystal, each on the note its own voice is holding
for cyc,step in ((6,.5),(7,1/3),(8,.25)):
    n=round(CY/step)
    for i in range(n):
        b=i*step; j=i%6; r=at((cyc-j)%6,b)
        if r is None: continue
        if cyc==6 and i%6 in(1,4): continue
        t=T0+CY*cyc+b; v=(.34+.12*(cyc-6)+.10*b/CY)*(1.25 if b in(0,3,4,6) else 1)*random.uniform(.85,1.1)
        o=2 if float(r)>1.7 else 4
        add(cel,t+random.gauss(0,.006),step*2,r*o,v); ev.append((t,step*2,float(r*o),v,j,(cyc-j)%6,0,1))
# ---- the ground
bass+=[(1.0,47.0,B4/16,.75)]
for cyc in (5,6,7,8):
    for b,r,d in ((0,F(1,8),3),(3,F(9,80),1),(4,F(3,20),2),(6,F(2,15),2)):
        if cyc==5: 
            if b==0: bass.append((T0+CY*5,8.0,B4/16,.75))
            continue
        add(bass,T0+CY*cyc+b,d+(1.0 if cyc==8 and b==6 else 0),r,.6+.08*(cyc-6))
# ---- the one chord: overtones 8 9 12 14 18 22 of one low B, all six arms at the same instant; the fifth partial is missing
RAD=[1,F(9,8),F(3,2),F(7,4),F(9,4),F(11,4)]
for j,r in enumerate(RAD):
    add(S[j],CHORD,9,r,.56 if j<5 else .34); add(S[j],CHORD+.015*j,9,r*2,.40 if j<5 else .18); add(W[j],CHORD,10.5,r,.62 if j<5 else .34); ev.append((CHORD,10.5,float(r),1.,j,6,0,0))
bass.append((CHORD,14,B4/16,.85)); bass.append((CHORD,12,B4/8,.6)); bass.append((CHORD,11,B4*3/16,.36))
for i,r in enumerate((4,F(9,2),6,7,8,9,12)):            # the upper partials light one by one
    t=CHORD+1.5+i*.75; add(cel,t,2,r,.42-.03*i); ev.append((t,2,float(r),.4,i%6,6,1,1))
# ---- the reading: motif against mirror on opposite arms, then the motif in stretto one beat apart round all six arms
def phrase(j,ph,t,o,v,scale=1,bow=True,mark=1):
    b=t
    for k,(r,d) in enumerate(P[ph]):
        if r:
            vv=v*(1 if k in(0,2) else .85)*random.uniform(.96,1.04); h=random.gauss(0,.015); add(S[j],b+h,d*scale,r*o,vv)
            if bow: add(W[j],b+h,d*scale,r*o,vv*.8)
            ev.append((b,d*scale,float(r*o),vv,j,ph,k,0))
        b+=d*scale
phrase(0,0,98,1,.6); phrase(3,5,98,1,.42)
OC=[1,2,1,2,1,2]
for j in range(6): phrase(j,0,109+j,OC[j],.52-.03*j,bow=j%2==0)
bass.append((98,28,B4/16,.62))
# ---- falling: the line comes apart into single flakes, then asks once more and is not answered
for t,j,r,v in ((123.5,2,F(9,2),.3),(125.6,5,3,.26),(127.2,1,4,.24),(129.4,4,F(9,4),.26),(130.6,0,6,.18)): add(S[j],t,3,r,v); ev.append((t,3,float(r),v,j,6,0,0))
phrase(0,0,132,2,.62,bow=False); 
W[0].append((132,3,B4*1,.42)); W[0].append((136,2,B4*1.5,.44)); W[0].append((138,5,B4*4/3,.5)); bass.append((126.5,13,B4/16,.45))
# ---- rime: the sound of growing, a tick for a grain of ice, thick when the arms race and gone in the silences
rime=[]; t=9.
while t<122:
    dens=np.interp(t,[9,24,48,56,64,72,79,81,83.9,84,86,95,100,122],[.5,1.2,2.5,5,8,11,13,3,.2,9,6,2,.8,.2]); t+=random.expovariate(dens)
    rime.append((t,.05,random.uniform(4200,11500),random.uniform(.12,.5)**1.2))
# ---- text
def lane(ns):
    out=[]
    for b,d,f,v in sorted(ns): out.append(f'>{max(b,0):.4f} {f:.3f}hz:{d:.3f}@{min(max(v,.02),1):.3f}')
    return '\n'.join(out)
A=[f'''# ice - film IV of None of Them Knows. Written by ice.py; edit that.
bpm 60
gate 0.98
tail 4
modes gls 1:5.5:1 2.003:3.4:0.26 3.001:2.2:0.10 4.004:1.5:0.05 6.01:0.8:0.03 2.756:0.16:0.20 8.93:0.06:0.07 13.3:0.03:0.03
modes frost 1:0.045:1 1.47:0.03:0.7 1.91:0.02:0.5
modes cel 1:2.2:1 3.997:0.7:0.20 8.01:0.22:0.10 10.7:0.05:0.10
partials wet 1 2:0.30:0.3 3:0.13:-0.4 4:0.07:0.5 6:0.035:-0.6 7:0.012:0.7 8:0.02:0.8 9:0.01:-0.8
partials ground 1 2:0.42 3:0.17:0.1 4:0.07:-0.2 6:0.03:0.3 7:0.02:-0.3
partials aurora '''+' '.join(f'{k}:{(1 if k<9 else 1.25)/k**.55:.3f}:{(-1)**k*min(1,k/14):.2f}' for k in range(4,65) if k%5),
'''automate reverb_decay
0.93
automate reverb_wet
0.42 >80 0.42 0.55:4@smooth 0.55:16 0.46:8@smooth
automate reverb_tone
9000
automate reverb_lowcut
170
automate reverb_pre
0.045''']
for j in range(6):
    pan=.78*np.cos(np.radians(60*j+30))
    A.append(f'track s{j+1} modal=gls modal_hard=0.17 modal_spread=0.25 modal_mute=0.35 release=2.5 pan={pan*.85:.2f} gain=0.80 reverb_send=0.5\n'+lane(S[j]))
    A.append(f'track w{j+1} additive=wet attack=0.55 release=1.7 add_tilt=0 add_width=0.35 pan={-pan*.3:.2f} gain=0.24 reverb_send=0.6\n'+lane(W[j]))
A.append('track cel modal=cel modal_hard=0.30 modal_spread=0.5 stereo=1.6 gain=0.5 reverb_send=0.55\n'+lane(cel))
A.append('track bass additive=ground attack=1.6 release=2.6 add_tilt=0 gain=0.42 reverb_send=0.05\n'+lane(bass))
A.append(f'track aur additive=aurora attack=0.35 release=5 add_tilt=0 add_width=1 stereo=1.6 gain=0.40 reverb_send=0.5\n>{CHORD} {B4/8:.3f}hz:9@0.8')
A.append('track rime modal=frost modal_hard=0.5 modal_spread=0.9 stereo=1.6 gain=0.14 reverb_send=0.7\n'+lane(rime))
A.append('automate limit\n-4.1\nlimit_holds samples') # the limiter this film was mixed with
A.append('automate aur.add_partials\n6 >84 6 60:4@smooth 60:3 8:7@smooth')
A.append('automate aur.add_tilt\n0.4 >84 0.4 -0.1:4@smooth 0.8:8@smooth')
# the lake: a flexural wave in the sheet runs ahead of itself, high first (three times, in the silences)
A.append('track lake additive attack=0.001 release=0.25 add_partials=3 add_tilt=1.5 pan=-0.5 stereo=1.4 gain=0.12 reverb_send=0.95\n>5.6 3400hz:0.42@0.35>-40 >82.4 4200hz:0.5@0.6>-44 >122.2 3000hz:0.42@0.3>-38')
A.append('automate lake.bend_curve\n0.75')
if '--only' in sys.argv:                                 # audition some tracks: --only s,w
    k=tuple(sys.argv[sys.argv.index('--only')+1].split(',')); keep=lambda a:not a.startswith('track ') or a.split()[1].rstrip('123456') in k
    names=[a.split()[1] for a in A if a.startswith('track ') and not keep(a)]
    open('/tmp/ice/only.song','w').write('\n\n'.join(a for a in A if keep(a) and not any(a.startswith(f'automate {n}.') for n in names))+'\n'); sys.exit()
if __name__=='__main__':
    open(f'{D}/ice.song','w').write('\n\n'.join(A)+'\n'); os.makedirs(f'{D}/build',exist_ok=True); json.dump(sorted(ev),open(f'{D}/build/ev.json','w')); print(len(ev),'events')

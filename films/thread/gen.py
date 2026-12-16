#!/usr/bin/env python3
"""gen.py - writes thread.song and build/card.npz: the piece and its loom card are one table.

Time is counted in picks (sixteenths). 16 warp voices (one threading repeat) are lifted or not on every pick; a lifted warp
is a sounding note. The brocade is a supplementary weft: melodic notes are inlaid as small birds at x = their pitch (low at the
centre line, high at the selvedges, mirrored left and right), y = their time. The register the piece plays in, over its
whole form, is the outline of a swallow. No note knows that. Where notes leave a gap in it, more birds are laid (see NOTES)."""
import numpy as np, os
R=os.path.dirname(os.path.abspath(__file__)); rng=np.random.default_rng(20)
BPM=130.; S16=60/BPM/4; NB=76; P=NB*16; LEAD=1.3
# ---- the clock: the loom gets up to speed over bar 0, runs, and stops over the last bar
iv=np.full(P,S16); r=(S16/1.15)**(1/15); iv[:16]=1.15*r**np.arange(16)
RIT=14; q=(1.25/S16)**(1/(RIT-1)); iv[-RIT-1:-1]=S16*q**np.arange(RIT); iv[-1]=1.0
T=LEAD+np.concatenate([[0],np.cumsum(iv)])            # T[p] = seconds of pick p
def tm(p): return float(np.interp(p,np.arange(P+1),T)) if p<=P else T[-1]+(p-P)*S16
# ---- voices and harmony
K,BA,P0,M0,H0,TI,SN=0,1,2,7,11,14,15
N=dict(C=0,Db=1,Cs=1,D=2,Eb=3,E=4,F=5,Fs=6,G=7,Ab=8,A=9,Bb=10,B=11)
CH={'G':('G',['G','A','B','D']),'Gs':('G',['G','A','C','D']),'G5':('G',['G','A','D']),'Em':('E',['E','G','A','B','D']),'C':('C',['C','D','E','G','B']),
    'D':('D',['D','E','G','A','Fs']),'D7':('D',['D','G','A','C','E']),'Am':('A',['A','B','C','E','G']),'Bm':('B',['B','D','Fs','A','E']),'GB':('B',['G','B','D','A']),
    'A':('A',['A','B','Cs','E','G']),'Eb':('Eb',['Eb','F','G','Bb','D']),'F':('F',['F','G','A','C','D'])}
prog={}
def H(a,s):
    for i,c in enumerate(s.split()): prog[a+i]=c
H(0,'G5 G5 G5 G5 G5 Em Em C C')
H(9,'G Gs Em D7 C C D D7'); H(17,'GB Gs C C Em D7 D D7'); H(25,'A D7 Bm D7 C C D D7')   # where the motif's fourth falls, the chord makes room for it
H(33,'C C Em Em Am Am Gs G5 G5 G5'); H(43,'Em Em C C Am Am Bm Bm C C D D7')
H(55,'C C D D Em D7 GB GB Eb Eb F F G Gs D7 D7'); H(71,'C C G5 G5 G5')
ch=[prog[b] for b in range(NB)]
def pcs(b): return [N[x] for x in CH[ch[min(b,NB-1)]][1]]
def root(b): return N[CH[ch[min(b,NB-1)]][0]]
def near(m,pc,lo=0,hi=127):
    c=[k for k in range(max(lo,int(m)-14),min(hi,int(m)+14)+1) if k%12 in pc]; return min(c,key=lambda k:(abs(k-m),k))
def voices(tg,pc):
    out=[]
    for t in tg:
        c=[k for k in range(int(t)-9,int(t)+10) if k%12 in pc and k not in out and (not out or k>out[-1])]; out.append(min(c,key=lambda k:abs(k-t)))
    return out
lift=np.zeros((P,16),np.uint8); notes={}; bro=[]; 
def nt(tr,p,m,d,v,hum=.004): notes.setdefault(tr,[]).append((max(0,tm(p)+rng.normal(0,hum)*(16<=p<P-16)),m,max(.03,tm(p+d)-tm(p)),float(np.clip(v*(1+rng.normal(0,.06)),.03,1))))
def warp(v,p,tr,m,d,vel,**k): lift[p:min(P,p+max(1,int(d))),v]=1; nt(tr,p,m,d,vel,**k)
BREATH=lambda p: p//16 in(16,32) and p%16>=(12 if p//16==16 else 8)
STOP=lambda p: p//16==24                                                   # one bar: everything stops dead but the bass and one thread
def bird(p,m,d,col,vel=.7,size=1.): bro.append((p,m,d,col,vel,size))
def lerp(p,*kv): return float(np.interp(p,[k*16 for k,_ in kv],[v for _,v in kv]))
GOLD,BONE,RED=1,2,3
EXP=1.3
X=lambda m:(max(m-34,0)/57.)**EXP                 # pitch -> distance from the centre line (0..1)
def Mx(x): return 34+57*max(x,0)**(1/EXP)
# ---- the swallow. b = bars, x = 0..1 from the centre line. The register of the piece lives inside this outline
LE=[(.09,66.2),(.14,67.2),(.21,68.0),(.29,67.9),(.38,66.8),(.48,64.4),(.58,61.2),(.68,57.6),(.78,53.6),(.87,49.6),(.94,46.2),(1.,43.0)]      # leading edge
TE=[(.09,49.0),(.13,51.4),(.18,53.0),(.25,54.0),(.33,54.3),(.43,53.8),(.54,52.4),(.65,50.5),(.76,48.2),(.86,46.0),(.94,44.2),(1.,42.8)]         # trailing edge
BODY=[(23,.026),(27,.040),(33,.048),(40,.064),(47,.086),(54,.108),(60,.118),(65,.110),(68,.090),(70,.078),(71.5,.074),(72.8,.060),(73.7,.034),(74.4,.008)]
pl=lambda t,u: float(np.interp(u,[a for a,_ in t],[c for _,c in t]))
def smooth_(t,n=200):                                                     # round the corners of a hand-drawn line
    a=np.linspace(t[0][0],t[-1][0],n); y=np.interp(a,[q for q,_ in t],[c for _,c in t]); k=np.hanning(17); k/=k.sum(); y2=np.convolve(np.pad(y,8,'reflect',reflect_type='odd'),k,'valid'); return list(zip(a,y2))
LE,TE,BODY=smooth_(LE),smooth_(TE),smooth_(BODY)
wing=lambda b,x: x>=.05 and x<=1 and pl(TE,x)<=b<=pl(LE,x)
body=lambda b,x: BODY[0][0]<=b<=BODY[-1][0] and x<=pl(BODY,b)
inside=lambda b,x: wing(b,x) or body(b,x)
_xs=np.linspace(.05,1,400); _le=np.array([pl(LE,x) for x in _xs]); _te=np.array([pl(TE,x) for x in _xs])
def span(b):                                                              # what the wing holds open at time b
    q=_xs[(_te<=b)&(_le>=b)]; return (float(q.min()),float(q.max())) if len(q) else None
tailx=lambda b: .042+.24*max(0,(27-b)/26)**1.6                           # outer edge of the fork
tailw=lambda b: .052*np.clip((b-3)/22,0,1)**1.2                           # and how broad each feather is
# ---- the three interlocking warps. Phases restart where the form locks
locks=[0,9*16,17*16,25*16,33*16,43*16,55*16,63*16,71*16]
m5=[0,2,None,1,3,4,2,None,1,3]; m5=[[0],[2],[],[1],[4]]; m5b=[[0],[2],[1],[3],[4]]
m7=[[0],[],[2],[1],[],[3],[]]; m7b=[[0],[2],[],[1],[3],[],[2]]
m12=[[0],[],[],[1],[],[],[2],[],[1],[],[],[]]; m12b=[[0],[],[1],[],[2],[],[],[1],[],[2],[],[1]]
for p in range(P-1):
    b=p//16; k=p-max(l for l in locks if l<=p); s=p%16; pc=pcs(b)
    pv=voices([55,59,62,66,69],pc); mv=voices([67,71,74,78],pc); hv=voices([79,83,88],pc); acc=1.25 if s in(0,12) and b%2==0 or s in(0,8) and b%2 else 1.
    # 5: plucked strings
    if b==0:
        if p%5==0: warp(P0,p,'pluck',55,3,.62)
        if p%5==3 and p>7: warp(P0+2,p,'pluck',62,2,.4)
    elif b<38 or b>=45:
        g=lerp(p,(1,.5),(4,.62),(9,.56),(17,.55),(25,.7),(33,.62),(38,.3),(45,.28),(54,.7),(55,.56),(71,.5),(75.9,.35))
        if b>=73:                                                   # threads come off one by one
            keep={73:{0,2,4},74:{0,2},75:{0}}[b]
        else: keep={0,1,2,3,4} if not 36<=b<38 else {0,2}
        if STOP(p): keep={0}
        for v in (m5b if 25<=b<33 or 55<=b<71 else m5)[k%5]:
            if v in keep: warp(P0+v,p,'pluck',pv[v],2.2,g*acc*(1 if v else 1.1))
    # 7: mallets
    if (3<=b<37 or 47<=b<74) and not STOP(p):
        g=lerp(p,(3,.3),(5,.55),(9,.55),(33,.5),(37,.2),(47,.2),(54,.62),(55,.44),(71,.4),(74,.2))
        for v in (m7b if 17<=b<33 or 55<=b<71 else m7)[k%7]: warp(M0+v,p,'mallet',mv[v],1.6,g*acc)
    # 12: high strings
    if (5<=b<35 or 49<=b<72) and not STOP(p):
        g=lerp(p,(5,.25),(8,.5),(33,.45),(35,.15),(49,.15),(54,.5),(55,.42),(71,.4),(72,.2))
        for v in (m12b if 25<=b<33 or 55<=b<71 else m12)[k%12]: warp(H0+v,p,'high',hv[v],1.5,g*acc)
# ---- bass: dances round the root, always lands on one
FLIP=[(0,2.6,0,1.),(3,2.2,12,.8),(6,2.6,0,.9),(9,2.2,7,.75),(12,1.6,12,.85),(14,1.6,10,.75)]        # threes over the bar: the downbeat turns over
bp=[[(0,3,0,1.),(3,2,12,.7),(6,2,0,.85),(10,1.4,7,.7),(12,1.4,12,.75),(14,1.6,10,.7)],[(0,2.5,0,1.),(3,1.4,0,.7),(6,3,12,.8),(9,1,7,.6),(11,2.4,0,.8),(14,1.7,5,.75)]]
def bassroot(b): m=24+root(b); return m+12 if m<31 else m
for b in range(NB):
    m=bassroot(b); g=lerp(b*16,(0,0),(7,.55),(9,.5),(17,.62),(24,.8),(25,.8),(32.9,.88),(33,.7),(43,.55),(54,.8),(55,1.),(71,.85))
    if b in(7,8): nt('bass',b*16,m,14,.5); lift[b*16:b*16+14,BA]=1
    elif 9<=b<35 or 50<=b<71:
        full=b>=11 and b<33 or b>=55
        for (s,d,iv2,v) in (FLIP if 25<=b<29 else bp[b%2]):
            if b==54 and s>=8 or BREATH(b*16+s): continue
            if not full and s not in(0,6,11,12): continue
            q=m+iv2
            if iv2 in(7,10,5): q=near(m+iv2,pcs(b))
            if s==14 and b+1<NB: q=near(bassroot(b+1)+(2 if b%4==1 else -2),[0,2,4,6,7,9,11] if ch[b] not in('Eb','F') else [0,2,3,5,7,9,10])
            warp(BA,b*16+s,'bass',q,d,g*v); b>=16 and bird(b*16+s,min(q,int(np.interp(b,[16,20,33,50,57,68,71],[34,36.2,38.7,37,41,41,38]))),4+6*v*v,RED,v)
    elif 35<=b<39 or 43<=b<50: # the body thins to a held string
        if b%2==1 or b>=43: d=30 if b<43 else 15; nt('drone',b*16,m if b<39 or b>=43 else 31,d,.5); lift[b*16:b*16+d-1,BA]=1; [bird(b*16+j,m if b<39 or b>=43 else 31,9,RED) for j in range(0,d-2,8)]
# ---- the tail: a tenor line coming down for twenty bars, the outer streamers closing on the body
ten=[60,62,59,57,59,57,55,57,54,55,52,54,52,50,52,50,48,50,47,48,45,47,43,45,43,40,43,42,40,38,40,36,38,36]
p=16; i=0; tail=[]
while p<25*16:
    b=p//16; u=min(1,(p/16-1)/16); d=[12,4,8,8][i%4]; tgt=66-28*u**.85+[0,1,2.5,-.5][i%4]; m=near(tgt,pcs(b),31,66)
    if b<17: nt('tenor',p,m,d*1.08,.55+.2*(i%4==0)+.1*(b>8)); tail.append((p,m,d))
    p+=d; i+=1
# ---- the motif, hidden: four accents on a high glass, one statement every two bars
MO=[(0,12,0),(12,4,2),(16,8,7),(24,8,5)]
for b in range(9,33,2):
    for s,d,iv2 in MO:
        m=79+iv2; warp(SN,b*16+s,'glint',m,2,.5+.12*(b>=25)); bird(b*16+s,m,5,BONE,.6)
# ---- melody of the middle: answers the hidden motif, over the bar
mel=[(17,[(6,2,71),(8,4,74),(12,2,76),(14,6,74),(22,2,71),(24,6,69)]),(19,[(4,2,67),(6,2,71),(8,6,76),(14,2,74),(16,10,71)]),
     (21,[(6,2,71),(8,4,74),(12,2,79),(14,6,78),(22,2,74),(24,6,69)]),(23,[(4,2,69),(6,2,74),(8,4,78),(12,3.5,76)]),
     (25,[(0,6,76),(6,2,74),(8,6,73),(14,2,71),(16,6,72),(22,2,74),(24,8,76)]),(27,[(0,6,78),(6,2,76),(8,6,74),(14,2,73-0),(16,6,74),(22,2,76),(24,8,79)]),
     (29,[(0,6,79),(6,2,78),(8,6,76),(14,2,74),(16,6,76),(22,2,78),(24,8,79)]),(31,[(0,4,81),(4,4,79),(8,4,78),(12,4,76),(16,4,79),(20,4,74),(24,6,81)])]
for b,l in mel:
    for s,d,m in l:
        if m==73: m=71
        nt('voice',b*16+s,m,d*.96,.58+.2*(b>=25)); bird(b*16+s,m,d*.8+1.5,BONE,.6)
        if b>=25: nt('voice',b*16+s,near(m-8,pcs(b+(s>15))),d*.96,.42)
# ---- two threads: the motif laid bare, in canon a fifth and five picks apart
for rep in range(2):
    for s,d,iv2 in MO:
        a=(39+2*rep)*16+s; warp(BA,a,'solo',43+iv2,d,.8); [bird(a+j,36+iv2*.5,8,RED,.8,.9) for j in range(0,d,6)]
        c=a+5
        if c<43*16: warp(P0,c,'solo2',62+iv2,d-1,.55)
    for e in (6,20,29): warp(P0,(39+2*rep)*16+e,'solo2',74,2,.22)
# ---- the wings. The register opens from the very top, comes down and in, and fills
last={}
for p in range(43*16,int(68*16)):
    b=p/16; q=span(b); s=p%16
    if q is None or 54.5<=b<55: continue                                  # the loom holds its breath
    a,c=q; u=min(1,(b-43)/12); wd=c-a; pc=pcs(p//16); nl=max(1,int(np.ceil(wd/.27)))
    for l in range(nl):
        if rng.random()>(.3+.5*u if b<55 else .72) and s%4: continue
        lo=a+wd*l/nl; hi=a+wd*(l+1)/nl; per=[6,5,7,4][l%4]; ph=((p*(1 if l%2 else -1)+l*3)%per)/per
        m=near(Mx(lo+(hi-lo)*ph),pc,31,91); opts=[k for k in range(31,92) if k%12 in pc and lo-.01<=X(k)<=hi+.01]
        if opts and p-last.get(m,-99)<10: m=min(opts,key=lambda k:(last.get(k,-99),abs(k-m)))
        if p-last.get(m,-99)<7 and s%4: continue
        x=X(m); last[m]=p
        if x>c+.02 or x<.05: continue
        v=(.22+.5*u)*(1.2 if s%4==0 else .85)*(1-.25*x)*(1 if b<66 else .8)
        if 55<=b and 62<=m<=88: v*=.45                                    # inside the tune's own octave and a half they give way
        if x>.14: nt('wing%d'%(l%2),p,m,2.5,v)
        bird(p,m,11,BONE,v,1.)
# ---- the tune, full-throated, in the gold weft
tune=[(55,[(0,12,79),(12,4,81),(16,8,86),(24,8,84)]),(57,[(0,12,81),(12,4,83),(16,8,88),(24,8,86)]),(59,[(0,12,79),(12,4,81),(16,8,86),(24,4,84),(28,4,81)]),
      (61,[(0,8,83),(8,4,81),(12,4,79),(16,8,81),(24,4,78),(28,4,79)]),(63,[(0,12,79),(12,4,81),(16,8,86),(24,8,84)]),(65,[(0,12,84),(12,4,86),(16,8,91),(24,8,89)]),
      (67,[(0,12,79),(12,4,81),(16,8,86),(24,8,84)]),(69,[(0,4,86),(4,4,84),(8,4,81),(12,4,79),(16,4,74),(20,4,72),(24,4,69),(28,4,67)])]
for b,l in tune:
    for s,d,m in l:
        nt('tune',b*16+s,m-12,d*.98,.85); nt('tune',b*16+s,m,d*.98,.6); nt('bells',b*16+s,m,d,.6)
        for k in(m-12,m): bird(b*16+s,k,max(d,8)*1.25,GOLD,1.2,1.15)
# ---- the counter-melody under it
ctr=[(55,[(8,4,64),(12,4,67),(16,6,71),(22,2,69),(24,8,67)]),(57,[(8,4,66),(12,4,69),(16,6,74),(22,2,71),(24,8,69)]),(59,[(8,4,67),(12,4,71),(16,6,74),(22,2,76),(24,8,71)]),(61,[(8,4,67),(12,4,71),(16,8,74),(24,8,74)]),
     (63,[(8,4,67),(12,4,70),(16,6,74),(22,2,72),(24,8,70)]),(65,[(8,4,69),(12,4,72),(16,6,77),(22,2,76),(24,8,72)]),(67,[(8,4,71),(12,4,74),(16,6,79),(22,2,78),(24,8,74)]),(69,[(0,8,72),(8,8,67),(16,8,64),(24,8,60)])]
for b,l in ctr:
    for s,d,m in l: nt('ctr',b*16+s,m,d*.97,.6); bird(b*16+s,m,11,GOLD,.9,1.)
# ---- the head: the bass has the tune, alone, and the loom slows
for b,o in((71,0),(73,0)):
    for s,d,iv2 in MO: 
        nt('bass',b*16+s,31+iv2,d*.95,.95 if b==71 else .8); nt('head',b*16+s,43+iv2,d*.95,.6); lift[b*16+s:b*16+s+d-1,BA]=1
        for j in range(0,d,4): bird(b*16+s+j,31+iv2,8,RED,1.,1.1)
        if b==71: bird(b*16+s,43+iv2-7,8,GOLD,.8,1.)
nt('bass',75*16,31,15,.7); lift[75*16,BA]=1; [bird(75*16+j,31,s,RED,1.,z) for j,s,z in((0,9,1.),(5,8,.8),(9,6,.6))]
# ---- the last pick: an open fifth, the ninth inside it, no third
for tr,m,v in(('pluck',55,.7),('solo',43,.8),('head',50,.5),('mallet',69,.35),('high',86,.3),('glint',79,.55),('solo2',62,.5)): nt(tr,P-1,m,44,v,hum=.02)
nt('drone',75*16+8,31,40,.5); nt('pad',P-1,55,30,.35); nt('pad',P-1,62,30,.3); nt('pad',P-1,69,30,.22)
# ---- the drum kit is the loom: treadle and shed, shuttle, batten
rolls=[]
for p in range(P):
    b=p//16; s=p%16; e=lerp(p,(0,.9),(1,.5),(9,.6),(33,.5),(39,.28),(43,.3),(54.4,.75),(55,.7),(71,.55),(74,.6),(76,.9)); hold=54.5<=p/16<55
    if hold: e=.42                                                  # half a bar of the bare loom, nothing lifted
    br=BREATH(p) or hold
    if STOP(p): continue
    if p<P-1 or True:
        # every pick has its stick; the beam lands where the ear counts, and there is air round it
        groove=9<=b<33 or 55<=b<71; w=(1.,.0,.42,.0) if groove else (1.,.4,.62,.4)
        if b==0 or b>=75: w=(1,1,1,1)
        if w[s%4]: nt('batten',p,43 if s%8==0 else 50 if s%4==0 else 55,1,e*w[s%4] if 1<=b<75 else .85,hum=.002)
        nt('shed',p-.45 if p else 0,(91 if p%2 else 86) if b%2 else (86 if p%2 else 93),.4,e*.6*((.5 if s%4==3 else .3) if groove else 1.1 if p%2 else .8),hum=.003)
        if p and (not groove or s%4 in(0,3)): nt('whirr',p-.5,60,.45,(.35+.5*e)*(.6 if groove else 1.),hum=.001)
    if (9<=b<33 or 55<=b<71 or 50<=b<54) and not br:
        kv=lerp(p,(9,.42),(13,.52),(17,.6),(25,.76),(33,.85),(50,.6),(55,1.),(71,1.)); kp=(0,3,6,9,12,14) if 25<=b<29 else (0,4,8,12) if b<50 or b>=55 else (0,8)
        if s in kp or 25<=b<29 and 0 or (s==14 and b%4==3) or (s==10 and b%2 and b>=17): lift[p,K]=1; nt('kick',p,'BD',.5,.95*kv if s in(0,8) else .85*kv if s in kp else .5*kv,hum=.001)
    if 7<=b<9 and s in(0,8): lift[p,K]=1; nt('kick',p,'BD',.5,.45)
    if (5<=b<35 or 49<=b<71) and not hold:
        g=lerp(p,(5,.15),(9,.3),(17,.4),(25,.55),(32.9,.7),(33,.4),(35,.1),(49,.15),(54,.6),(55,.6),(71,.5))
        if s%4==2: lift[p,TI]=1; nt('hat','x' and p,'CH' if s!=14 or b<17 else 'OH',.25,g*1.25)
        elif s%2: lift[p,TI]=s in(3,7,11,15); nt('hat',p,'CH',.25,g*(.75 if s%4==3 else .5))
    if (13<=b<33 or 55<=b<71) and s in((6,14) if 25<=b<29 else (4,12)) and not br: nt('clap',p,'CP',.5,.62 if b<55 else .8); lift[p,SN]=1
    if (17<=b<33 or 55<=b<71) and s in(7,9,15) and (s+b)%3: nt('clap',p,'RS',.25,.32); lift[p,SN]=1
    if 53<=b<55 and not hold and (s%2==0 or b==54): nt('clap',p,'SD',.25,.2+.5*(p/16-53)/1.5); lift[p,SN]=1
# ---- pads
padc={}
for b in range(9,NB,1):
    if b>=75: continue
    if b>9 and ch[b]==ch[b-1] and b not in(43,55,63,71): continue
    e=b+1
    while e<75 and ch[e]==ch[b] and e not in(43,55,63,71): e+=1
    if 39<=b<43: continue
    v=lerp(b*16,(9,.22),(17,.35),(25,.5),(32.9,.6),(33,.45),(38,.25),(43,.25),(53,.7),(55,.8),(71,.5),(75,.2)); vs=voices([55,62,67,71] if b<55 else [55,62,67,74],pcs(b))
    for m in vs: nt('pad',b*16,m,(e-b)*16-(.5 if e!=25 else 16.5) if b!=53 and b!=54 else (54.5-b)*16,v,hum=.012)
# ================================================================ the brocade: the notes laid out as birds
CELL=860.; out=[]; grid={}
def free(p,x,dx,dy):                                                      # nobody else within an ellipse of dx warps, dy picks
    X0=x*CELL; gx,gy=int(X0//40),int(p//20)
    return all(((X0-a)/dx)**2+((p-c)/dy)**2>=1 for i in(-1,0,1) for j in(-1,0,1) for a,c in grid.get((gx+i,gy+j),()))
def lay(p,x,d,c,v,z): out.append((p,x,d,c,v,z)); grid.setdefault((int(x*CELL//40),int(p//20)),[]).append((x*CELL,p))
def dens(x): return 20+17*x**1.6, 7.5+8.5*x**1.6                          # close at the shoulder, single birds at the tips
def colour(p,x,c): 
    b=p/16
    if x<=pl(BODY,b)+.012: return RED if b>67.2 else c                    # the throat
    return c
# the outline first, then the notes, then what rings between them
for t,sg in((LE,-1),(TE,1)):
    q=[(x*CELL,b*16) for x,b in t if x>=.10]; acc=1e9; px,py=q[0]
    for x,y in q:
        acc+=np.hypot((x-px)/1.,(y-py)*1.7); px,py=x,y; k=22+14*(x/CELL)**1.5
        if acc>=k: acc=0; lay(y-6 if sg<0 else y+5,max(0,x-3)/CELL,11,BONE,.8,1.)
for b,x in BODY[::4]: 
    if b<48 and free(b*16,x,15,8): lay(b*16,x*.93,9,GOLD if rng.random()<(48-b)/22 else BONE,.8,.9)
edge_birds=len(out)
for p,m,d,c,v,z in sorted(bro,key=lambda q:-q[4]):
    b=p/16; x=X(m); flock=c==BONE and b<33
    if c==RED:                                                            # the bass is the body: held to the spine, any width of it
        w=pl(BODY,min(b,74)); x=w*.9*((m*7.3+p*.618)%1)
        for _ in range(8):
            if free(p,x,17,7.5): break
            x=w*.9*rng.random()
        else: continue
        if 23<=b<74.2: lay(p,x,11,colour(p,x,GOLD if rng.random()<(48-b)/22 else BONE),v,1.)
        continue
    if flock: continue
    x=abs(x+rng.normal(0,.010)); y=p
    if not inside(b,x) or not inside(b+.35,x): continue
    dx,dy=dens(x); k=1.25 if d>12 else .92
    if free(y,x,dx*k,dy*k): lay(y,x,d,colour(p,x,c),v,z)
note_birds=len(out)-edge_birds
for k in range(29*16,int(74.0*16),9):                                     # the spine
    if free(k,0,14,7): lay(k,0,10,RED if k>67.2*16 else GOLD if rng.random()<(48-k/16)/22 else BONE,.5,.95)
for n_ in range(60000):                                                   # sympathetic strings: small birds where two notes left a gap
    x=rng.random()**1.2; b=rng.uniform(23,74)
    if not(inside(b,x) and inside(b+.3,x) and inside(b-.2,x)): continue
    dx,dy=dens(x); p=b*16
    if free(p,x,dx,dy): lay(p,x,10+1.5*rng.random(),colour(p,x,GOLD if rng.random()<max(.07,(x<.13)*(48-b)/22) else BONE),.4,.95)
# the streamers: each long note of the tenor and its ringing, two feathers that part under the body
y=1.2
while y<27.5:
    lay(y*16,tailx(y),8+2*min(1,y/14),GOLD,.8,1.); y+=(7.2+2.2*min(1,y/16))/16
for n_ in range(16000):
    b=rng.uniform(4,28.5); x=tailx(b)-rng.random()*tailw(b)
    if x>0 and free(b*16,x,17,7.5): lay(b*16,x,9.5,GOLD,.6,.95)
# the others, far off: the middle voice, one small bird to a long note
far=[(p,m) for p,m,d,c,v,z in bro if c==BONE and p<33*16 and d>=6]
for i,(p,m) in enumerate(far):
    x=.50+.46*((m-66)/16.); 
    if free(p,x,46,22): lay(p,x,7.5+2.5*(p/16-9)/24,BONE,.6,1.05)
# ================================================================ write the song
def bt(t): return t*2     # bpm 120
end=T[-1]
import sys; sys.path.insert(0,R); import mix
def write(path,b0=None,b1=None,only=None):
    """the whole piece, or bars b0..b1 of some tracks (an audition)"""
    t0=0 if b0 is None else max(0,tm(b0*16)-.05); t1=1e9 if b1 is None else tm(b1*16)
    o=[f'# Thread. Written by gen.py: do not edit by hand. The clock is seconds x 2 (bpm 120); the music runs at {BPM:g}.\nbpm 120\ngate 1\ntail {4.5 if b0 is None else 1.5}\n',mix.globals_(lambda b:bt(max(0,tm(b*16)-t0)))]
    use=[tr for tr in mix.TRACKS if any(t0<=n[0]<t1 for n in notes.get(tr,())) and (only is None or tr in only)]
    for tr in use:
        L=[f'>{bt(t-t0):.4f} {m}:{bt(d):.4f}@{v:.3f}' for t,m,d,v in sorted(notes[tr],key=lambda n:n[0]) if t0<=t<t1]
        if not L: continue
        line=mix.TRACKS[tr] if 'tune' in use else ' '.join(w for w in mix.TRACKS[tr].split() if not w.startswith('duck'))
        o.append(f'track {tr} {line} gain={mix.GAIN[tr]*mix.MASTER:.4f}'); o+=[' '.join(L[i:i+8]) for i in range(0,len(L),8)]; o.append('')
        for k_,v_ in mix.LANES.get(tr,{}).items(): o.append(f'automate {tr}.{k_}\n{v_ if not callable(v_) else v_(lambda b:bt(max(0,tm(b*16)-t0)))}')
    if 'whirr' in use:                                  # the shuttle crosses the field once a pick
        w=['automate whirr.pan','-0.8']
        for p in range(1,P):
            a,b_=bt(tm(p-.5)-t0),bt(tm(p)-t0)
            if a>0 and a<bt(t1-t0): w.append(f'>{a:.4f} {-.8 if p%2 else .8} {.8 if p%2 else -.8}:{b_-a:.4f}')
        o.append('\n'.join(w))
    open(path,'w').write('\n'.join(o)+'\n')
if __name__=='__main__':
    write(R+'/thread.song')
    np.savez(R+'/build/card.npz',lift=lift,bro=np.array(out,np.float32),T=T,chord=np.array([root(b) for b in range(NB)]))
    print(f'{P} picks, {sum(map(len,notes.values()))} notes, {len(out)} birds ({note_birds} laid by one wing or bass note each, {edge_birds} on the outline), ends {end:.1f} s; lifts per voice {lift.sum(0).tolist()}')

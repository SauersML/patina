#!/usr/bin/env python3
"""compose.py - the music of film V, bird. Writes build/bird.song and build/notes.json (every note in seconds, per desk).

Rules of the piece
  D minor / dorian. The note F# (or Gb) does not exist until the last page. test() enforces it.
  Motif: D E A G (3:1:2:2). It is always left hanging, or answered wrongly (F natural).
  Eight desks from high to low are the eight nodes of the flock's spine; a change of harmony is never struck together,
  it passes from desk to desk, and score.py turns the flock's spine with the same delays.
Beats are musical; the tempo map (with rubato) turns them into seconds, and the song file runs at bpm 60, so 1 beat = 1 s there."""
import json,os,random,sys
import numpy as np
D=os.path.dirname(os.path.abspath(__file__)); os.makedirs(D+'/build',exist_ok=True)
rnd=random.Random(5)
PC=dict(C=0,D=2,E=4,F=5,G=7,A=9,B=11)
def m(n):
    a={'#':1,'b':-1}.get(n[1],0); return 12*(int(n[1+(a!=0):])+1)+PC[n[0]]+a
def nm(p): return ['C','C#','D','Eb','E','F','F#','G','Ab','A','Bb','B'][p%12]+str(p//12-1)
# ---- form, in beats
SEC=dict(one=0,gather=22,turn=54,falcon=86,inside=102,all=114,peak=146,pour=158,empty=168)
# ---- tempo: (beat, bpm), linear in between; breaths are the dips
TEMPO=[(0,56),(18,55),(21.5,48),(22,58),(36,61),(37.5,57),(38.5,61),(52,60),(53.9,50),(54,63),(69,66),(70,61),(71,66),(84,68),(85.8,60),(86,72),(98,76),(101.5,54),(102,60),(112,58),(113.8,50),
       (114,60),(130,64),(142,64),(145.8,52),(146,54),(152,50),(156,46),(157.9,40),(158,66),(166,84),(168,60),(200,60)]
_b=np.arange(0,200,.01); _s=np.concatenate([[0],np.cumsum(.01*60/np.interp(_b+.005,[b for b,_ in TEMPO],[t for _,t in TEMPO]))])[:-1]
def sec(b): return float(np.interp(b,_b,_s))
DESKS=['v1','v2','v3','v4','v5','a1','a2','c1','c2','cb']           # nodes 0..7 of the spine are v1 v2 v3 v4 a1 a2 c1 c2; v5 doubles, cb is the ground
N={d:[] for d in DESKS}
def add(d,b,dur,p,v,**k): N[d].append(dict(b=b,d=dur,p=m(p) if isinstance(p,str) else p,v=v,**k))
def line(d,b,txt,v,**k):
    """'D5:3 E5:1 | R:2 A5:2+' ; '+' = slur into this note is off (new bow). v may be (from,to)."""
    t=[x for x in txt.split() if x!='|']; L=[]; 
    for x in t:
        n,_,u=x.partition(':'); new=u.endswith('+'); L.append((n,float(u.rstrip('+') or 1),new))
    T=sum(u for _,u,_ in L); c=0; first=True
    for n,u,new in L:
        vv=v if not isinstance(v,tuple) else v[0]+(v[1]-v[0])*c/max(T-u,1e-6)
        if n!='R': add(d,b+c,u,n,vv,slur=not(first or new),**k); first=False
        else: first=True
        c+=u
    return b+c
# =========================================================================== one: a few birds
line('v1',5,'D5:3 E5:1 | A5:2 G5:3.5',(.16,.22),solo=1)
line('v1',14,'D5:3 E5:1 | A5:2 G5:2.6',(.2,.26),solo=1)
line('v2',15,'D5:3 E5:1 | A5:2 G5:1 E5:1.4',(.15,.2),solo=1)            # a moment late, and slightly changed
line('v3',16.5,'A4:3 B4:1 | E5:2 D5:1.6',(.14,.2),solo=1)               # at the fifth
# =========================================================================== gather: the canon over a falling ground
g=SEC['gather']
ground=['D','C','Bb','A','G','F','Eb','A']
bl=['D3','C3','Bb2','A2','G2','F2','Eb2','A2']
for i,p in enumerate(bl):
    v=.2+.035*i
    add('c2',g+4*i+(.0),4,p,v,slur=i%2==1,sw=1.5)
    if i>=2: add('cb',g+4*i+.12,3.9,m(p)-12 if m(p)-12>=28 else m(p),v*.95,slur=False,sw=1.5)
A8='D5:3 E5:1 | A5:2 G5:2+ | G5:1+ F5:1 E5:1 D5:1 | E5:3+ C5:1 | D5:3+ E5:1 | C6:2+ Bb5:2 | A5:1.5+ G5:.5 F5:1 G5:1 | E5:4+'
line('v1',g,A8,(.36,.66))
line('v2',g+1.5,'D5:3 E5:1 | A4:2 G5:2+ | G5:1+ F5:1 D5:1.5 | E5:2.5+ G4:1 | A4:3+ Bb4:1 | G5:2+ F5:2 | F5:1.5+ Eb5:.5 D5:1 Bb4:1 | D5:2+ C#5:1.5',(.27,.50))
line('v3',g+7,'A4:3 C5:1 | E5:1.5 D5:1.5 C5:1+ | C5:2.5+ A4:1 | Bb4:3+ A4:1 | A4:2+ D5:2 | C5:2+ Bb4:1 G4:1 | A4:3+',(.2,.4))
line('v4',g+12,'C5:3 A4:1 | Bb4:3+ G4:1 | A4:2+ F4:2 | G4:2+ Bb4:2 | A4:2+ A4:2+',(.22,.38))
line('v5',g+16,'G4:3 A4:1 | F4:2+ D4:2 | Eb4:2+ D4:2 | E4:4+',(.2,.36))
line('a1',g+9,'D4:3 | E4:2+ A3:2 | D4:3+ E4:1 | F4:2+ D4:2 | G4:1.5+ F4:.5 Eb4:1 D4:1 | D4:2+ C#4:2',(.22,.42))
line('a2',g+13,'A3:3 | G3:3+ Bb3:1 | A3:4+ | Bb3:3+ G3:1 | A3:4+',(.2,.36))
line('c1',g+4,'G3:3 E3:1 | F3:2+ D3:2 | E3:3+ C3:1 | Bb2:2+ D3:2 | C3:2+ F3:2 | G3:3+ Bb3:1 | E3:4+',(.2,.42))
# =========================================================================== turn: harmony passing from desk to desk
t=SEC['turn']
#        v1   v2   v3   v4   v5   a1   a2   c1   c2   cb          one bar each; None = that desk has the tune
CH=[('Dm',  'A5','F5','D5','A4','F4','D4','A3',None,'D3','D2'),
    ('Bb',  'Bb5','F5','D5','Bb4','F4','D4','Bb3',None,'Bb2','Bb1'),
    ('Eb',  'Bb5','G5','Eb5','Bb4','G4','Eb4','Bb3',None,'Eb3','Eb2'),
    ('Cm',  'C6','G5','Eb5','C5','G4','Eb4','C4',None,'C3','C2'),
    ('G',   'D6','B5','G5','D5','B4','G4',None,'D3','G2','G1'),
    ('Am',  'E6','C6','A5','E5','C5','A4',None,'E3','A2','A1'),
    ('F',   'F6','C6','A5','F5','C5','A4',None,'C3','F2','F1'),
    ('A',   'E6','C#6','A5','E5','C#5','A4',None,'E3','A2','A1')]
order=[range(10),range(9,-1,-1)]                                          # the turn comes from the top, then from the bottom, ...
WAVE=[]                                                                   # (beat, first desk to last, seconds per desk) for score.py
for i,(name,*ps) in enumerate(CH):
    o=list(order[i%2]); st=[.20,.18,.17,.15,.14,.12,.10,.09][i]
    WAVE.append((t+4*i,i%2,st))
    for k,j in enumerate(o):
        if ps[j] is None: continue
        d=DESKS[j]; b=t+4*i+k*st*(0 if j==9 else 1)
        o2=list(order[(i+1)%2]); e=t+4*(i+1)+(o2.index(j)*[.20,.18,.17,.15,.14,.12,.10,.09,.09][i+1] if j!=9 and i<7 else 0)
        p=ps[j]; nxt=CH[i+1][1+j] if i<7 else None
        add(d,b,e-b,p,.36+.028*i,slur=False,sw=5.,acc=1)
# the tune of the turning bars: tenor register, celli then violas
line('c1',t-.0,'D3:3 E3:1 | A3:2 G3:2 | G3:1+ F3:1 Eb3:2 | Eb3:2+ D3:1 C3:1',(.74,.82),tune=1)
line('a2',t+16,'D4:3 E4:1 | A4:2 G4:2 | G4:1+ F4:1 C4:2 | E4:3+ A3:1',(.80,.90),tune=1)
# =========================================================================== falcon: one note, struck, split, healed
f=SEC['falcon']
uni=dict(v1='A5',v2='A5',v3='A4',v4='A4',v5='A4',a1='A4',a2='A3',c1='A3',c2='A2',cb='A1')
for k,(d,p) in enumerate(uni.items()): add(d,f+k*.06,3.7-k*.06,p,(.2),slur=False,cres=10)
hi=dict(v1='Bb5:1.5 C6:1 D6:1 Eb6:1.5 F6:1 E6:2',v2='A5:1.5 Bb5:1 C6:1 D6:1.5 D6:1 C6:2',v3='E5:1.5 F5:1 G5:1 A5:1.5 Bb5:1 A5:2',v4='Eb5:1.5 F5:1 G5:1 G5:1.5 G5:1 G5:2',v5='Eb5:1.5 D5:1 Eb5:1 F5:1.5 F5:1 E5:2')
lo=dict(a1='A3:1.5 G3:1 F3:1 Eb3:1.5 D3:1 C3:2',a2='Eb3:1.5 D3:1 C3:1 C3:4.5',c1='A2:1.5 G2:1 F2:1 Eb2:1.5 D2:1 C2:2',c2='Eb2:1.5 D2:1 C2:1 C2:4.5',cb='Eb2:1.5 D2:1 C2:1 Bb1:1.5 A1:3')
for k,(d,x) in enumerate(hi.items()): line(d,f+4+.05*k,x.replace(' ','+ '),(.58,.38),sw=2.,acc=1,pont=1)
for k,(d,x) in enumerate(lo.items()): line(d,f+4+.05*k,x.replace(' ','+ '),(.58,.38),sw=2.,acc=1)
# healing: both choirs come home to one D and A, a desk at a time, from the inside out
heal=[('a1','D4',12.0),('v5','D4',12.3),('v4','D4',12.6),('a2','A3',12.9),('v3','A4',13.1),('c1','D3',13.3),('v2','D5',13.6),('c2','D3',13.8),('v1','A5',14.0)]
for d,p,b in heal: add(d,f+b,16.4-b,p,.36,slur=False,cres=-9)
# =========================================================================== inside: the canon at arm's length
q=SEC['inside']
add('c2',q+.3,11.4,'D3',.2,slur=False); add('a2',q+.6,11.0,'A3',.2,slur=False)
mot=[('v1',74+12,1.0,0.5),('v2',74,.75,1.2),('v3',69,.8,2.1),('v4',74,.55,3.0),('v5',67,.65,3.8),('a1',62,.9,1.7),('c1',57,1.1,4.6)]
IV=[0,2,7,5]                                                              # D E A G ; each singer at its own speed
for d,root,u,st in mot:
    b=q+st; n=0; 
    while True:
        k=n%4; dur=u*[1.5,.5,1,1][k]
        if b+dur>q+11.6: break
        sh=0 if (n//4)%3!=2 else (5 if root<80 else -5)
        x=(b-q)/12
        add(d,b,dur*(.93 if k==3 else 1),root+IV[k]+sh,.14+.2*x+.03*rnd.random(),slur=k>0,close=1); b+=dur; n+=1
        if k==3: b+=u*(.5 if x>.5 else 1.)*[.5,1,.75][(n//4)%3]
# =========================================================================== all: everything singing in the middle
a=SEC['all']
G=['D3','C3','Bb2','A2','G2','F2','Eb2','E2']
for i,p in enumerate(G):
    v=.5+.05*i
    add('c2',a+4*i,4,p,v,slur=False,sw=2); lowp=m(p)-12
    add('cb',a+4*i+.05,3.95,lowp if lowp>=28 else m(p),v,slur=False,sw=2)
line('v1',a,'D5:3 E5:1 | A5:2+ G5:2 | G5:1+ F5:1 E5:1 D5:1 | E5:3+ C5:1 | D5:3+ E5:1 | C6:2+ Bb5:2 | A5:1.5+ G5:.5 A5:1 Bb5:1 | C6:2+ C#6:2',(.62,1.0))
line('v2',a+1,'D4:3 E4:1 | A4:2+ G4:2 | G4:1+ F4:1 E4:1 D4:1 | E4:2+ E5:2 | D5:2+ D5:2 | C5:2+ Bb4:2 | A4:1+ G4:1 A4:1 Bb4:1 | G5:3+',(.5,.88))
line('v3',a,'A4:4 | C5:2+ E5:2 | D5:3+ F5:1 | C5:2+ B4:1 A4:1 | Bb4:3+ G4:1 | F5:2+ D5:2 | G5:2+ F5:2 | G5:2+ A5:2',(.5,.86))
line('v4',a+.5,'F4:3.5 | E4:2+ C5:2 | Bb4:4+ | A4:2+ G4:2 | G4:2+ Bb4:2 | A4:2+ F4:2 | Eb5:2+ C5:2 | E5:2+ E5:2',(.48,.84))
line('v5',a,'D4:4 | G4:4+ | F4:2+ A4:2 | E4:4+ | D4:2+ G4:2 | F4:4+ | Bb4:2+ A4:2 | C5:2+ A4:2',(.48,.82))
line('a1',a,'D4:2 F4:2 | E4:4+ | D4:2+ C4:2 | C4:2+ E4:2 | Bb3:2+ D4:2 | C4:2+ D4:2 | Eb4:2+ G4:2 | G4:2+ G4:2',(.5,.86))
line('a2',a,'A3:3 B3:1 | C4:2+ G3:2 | F3:2+ A3:2 | A3:4+ | G3:2+ Bb3:2 | A3:2+ Bb3:2 | C4:2+ Eb4:2 | C4:2+ C#4:2',(.5,.86))
# the celli climb while the ground falls: contrary motion through the whole stretch
line('c1',a,'D3:2 F3:2 | G3:2+ A3:2 | Bb3:3+ A3:1 | C4:3+ B3:1 | Bb3:2+ D4:2 | F4:2+ D4:2 | G4:1.5+ F4:.5 Eb4:2 | E4:2+ G4:2',(.56,.92),tune=1)
# peak: the motif, broad, in everyone; and the wrong answer
k=SEC['peak']
PK=[#  beat dur  v1   v2   v3   v4   v5   a1   a2   c1   c2   cb
  (0,3,'D6','D5','Bb5','F5','D5','F4','Bb3','D4','Bb2','Bb1'),
  (3,1,'E6','E5','G5','E5','C5','G4','C4','E4','C3','C2'),
  (4,2,'A6','A5','D6','F5','D5','A4','D4','F4','D3','D2'),
  (6,2,'G6','G5','D6','D5','Bb4','G4','D4','Bb3','G2','G1'),
  (8,3.8,'F6','F5','D6','A5','D5','F4','Bb3','D4','Bb2','Bb1')]
for b,u,*ps in PK:
    for j,p in enumerate(ps): add(DESKS[j],k+b+.02*j*(j<9),u-.02*j*(j<9)+(.0),p,1.0,slur=False,acc=1,boost=2.2,sw=1.5 if b<8 else 0,cres=-7 if b==8 else 0)
# =========================================================================== pour: one scale, every desk at its own speed (Paert's bell is a roost)
r=SEC['pour']; SC=[62,60,58,57,55,53,52]                                    # D C Bb A G F E
def scale(top,n):
    o=[]; i={x%12:j for j,x in enumerate(SC)}[top%12]; octv=(top-SC[i])//12
    for _ in range(n): o.append(SC[i]+12*octv); i+=1; 
    return o
def down(top,lowest):
    pcs=[2,0,10,9,7,5,4]; p=top; o=[]
    while p>=lowest:
        if p%12 in pcs: o.append(p)
        p-=1
    return o
for d,top,low,u,st in [('v1',m('E6'),m('A3'),.25,0),('v2',m('E5'),m('A3'),.42,.1),('v3',m('C6'),m('G3'),.3,.2),('v4',m('A5'),m('G3'),.36,.3),('v5',m('E5'),m('G3'),.5,.2),('a1',m('A4'),m('D3'),.55,.3),('a2',m('D4'),m('C3'),.7,.1),('c1',m('E4'),m('D2'),.5,0),('c2',m('A3'),m('D2'),.8,0),('cb',m('A2'),m('D1')+2,1.0,0)]:
    ps=down(top,low); b=r+st; n=len(ps)
    for j,p in enumerate(ps):
        x=(b-r)/9.5
        if x>.98: break
        w=u*(1.35-.6*x); add(d,b,w,p,max(.10,.92*(1-x)**1.3),slur=j%6!=0,fall=1); b+=w
    N[d][-1]['d']+=.3
# =========================================================================== empty: the question once more, alone. and then the only note
e=SEC['empty']
line('v1',e+4.5,'D5:3 E5:1 | A5:2 G5:3.6',(.15,.17),solo=1); N['v1'][-1]['let']=1   # the bow leaves as the G is reached, and it dies away
FSH=e+4.5+12.0                                                             # after the G has died away
add('v1',FSH,11,'F#5',.26,solo=1,slur=False,last=1)
add('a1',FSH+3.5,7.5,'A3',.09,slur=False,last=1); add('c1',FSH+3.2,8,'D3',.17,slur=False,last=1)
END=FSH+15
# =========================================================================== checks, humanising, writing
def test():
    for d,L in N.items():
        L.sort(key=lambda n:n['b'])
        for x in L: assert x['p']%12!=6 or x['b']>=FSH,(d,x)
        for x,y in zip(L,L[1:]):
            if x['b']+x['d']>y['b']+1e-6: x['d']=y['b']-x['b']                 # one bow, one line
            assert x['d']>.02,(d,x,y)
test()
rows=[]
for d,L in N.items():
    drift=0.
    for i,x in enumerate(L):
        drift=.7*drift+rnd.gauss(0,.009)
        t0=sec(x['b'])+ (0 if x.get('last') else drift+rnd.gauss(0,.006)); t1=sec(x['b']+x['d'])
        if d=='cb': t0-=.22*max(0,1-x['v']/.6)                                     # a bass string takes its time to speak softly: begin early
        x['t']=max(t0,.02); x['e']=t1
    for x,y in zip(L,L[1:]):
        if y['b']-(x['b']+x['d'])<.03: x['e']=y['t']                          # legato lines stay joined after the humanising
        else: x['e']=min(x['e'],y['t']-.02)
    for x in L: rows.append(dict(desk=d,**x))
rows.sort(key=lambda x:x['t'])
json.dump(dict(notes=rows,sec={k:sec(v) for k,v in SEC.items()},wave=[(sec(b),w,s) for b,w,s in WAVE],fsharp=sec(FSH),end=sec(END),strike=sec(f+4),peak=sec(k+8)),open(D+'/build/notes.json','w'))
if __name__=='__main__':
    print({k:round(sec(v),1) for k,v in SEC.items()},'F#',round(sec(FSH),1),'end',round(sec(END),1),len(rows),'notes')
    # vertical check: what sounds on each half beat
    if '-v' in sys.argv:
        for b in np.arange(0,sec(END),1.0):
            s=sorted({x['p'] for x in rows if x['t']<=b<x['e']}); print(f'{b:6.1f}',' '.join(nm(p) for p in s))
# =========================================================================== the song file
# Two kinds of player: soloists (the full violin model) for the lines that are alone or at arm's length, and sections
# (players=N) for everything that is a crowd. If the engine has no sections yet, one player stands in for each desk.
import subprocess,tempfile
PAT=os.environ.get('PATINA',os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),'target/fast/examples/bounce'))
def has_sections():
    p=tempfile.mktemp('.song'); open(p,'w').write('bpm 60\ntrack a viola players=4\nD4:1\n')
    return subprocess.run([PAT,p,'--export-events',p+'.json'],capture_output=True).returncode==0
SEC_OK=has_sections()
def level(v): return 17*np.log10(max(v,.03))+(0 if v>.3 else 5*np.log10(v/.3))        # what a bow's velocity means, dB
def expr(L,T,step=.08):
    """level in dB along the line: velocity is the bow, sw a swell inside the note, cres a crescendo (dB) through it"""
    t=np.arange(0,T,step); y=np.full(len(t),-90.)
    for x in L:
        i=(t>=x['t']-step)&(t<=x['e']+step); u=np.clip((t[i]-x['t'])/max(x['e']-x['t'],.05),0,1); dB=level(x['v'])
        sw=x.get('sw',0); dB=dB+sw*(np.sin(np.pi*.5*np.minimum(u/.36,1))-1)-sw*.8*np.clip((u-.4)/.6,0,1)
        if x.get('acc'): dB=dB+2.0*np.exp(-u*6)
        c=x.get('cres',0); dB=dB+(c*u if c<0 else c*(u**1.6))
        if x.get('last'): dB=dB+(-4.5*(1-np.minimum(u/.25,1))-9*np.clip((u-.45)/.55,0,1)**1.5)      # it opens, and then it is simply let go
        y[i]=np.maximum(y[i],dB) if x.get('slur') else dB
    on=np.where(y>-89)[0]; y=np.interp(np.arange(len(t)),on,y[on]); k=np.hanning(5); k/=k.sum(); return t,np.convolve(np.pad(y,2,'edge'),k,'valid')
def lane(o,name,t,g,tol=.25,db=True):
    s=[f'{g[0]:.4f}']; last=0; o.append('automate '+name)
    for i in range(1,len(t)):
        far=abs(20*np.log10(max(g[i],1e-4)/max(g[last],1e-4)))>tol if db else abs(g[i]-g[last])>tol
        if far or i-last>25 or i==len(t)-1: s.append(f'{g[i]:.4f}:{t[i]-t[last]:.3f}'); last=i
    for i in range(0,len(s),12): o.append(' '.join(s[i:i+12]))
FAM=dict(v='violin',a='viola',c='cello',cb='contrabass')
PLAYERS=dict(v1=12,v2=10,v3=8,v4=8,v5=8,a1=8,a2=8,c1=8,c2=6,cb=6)
PAN=dict(v1=-.55,v2=-.38,v3=-.18,v4=-.05,v5=.10,a1=.26,a2=.38,c1=.48,c2=.32,cb=.16)
SPAN=dict(v1=-.22,v2=-.62,v3=.16,v4=-.8,v5=.45,a1=.66,a2=.5,c1=.85,c2=.3,cb=.2)
TRIM=json.load(open(D+'/trim.json')) if os.path.exists(D+'/trim.json') else {}
BASE=dict(v1=3,v2=1.5,v3=.5,v4=0,v5=0,a1=-.5,a2=1,c1=2.5,c2=0,cb=2.5)
def tracks():
    R={}
    for x in rows:
        k=('s_' if (x.get('solo') or x.get('close')) else 'q_' if x.get('last') else '')+x['desk']; R.setdefault(k,[]).append(dict(x))
    return R
def tok(x,prev,solo,fam):
    du=x['e']-x['t']; v=x['v']; vb=0 if (du<.3 or v<.1) else .06+.17*v
    if x.get('last'): vb=.11
    if fam in ('cello','contrabass'): vb*=.75
    sl='L' if x.get('slur') and prev is not None and x['t']-prev<.03 else ''
    mod=sl+('t' if v<.2 and not x.get('close') else '')
    lv=lambda q: min(1,max(.05,q))
    if solo: dyn=f'@{lv(.16+.84*v):.2f}'
    else:
        c=x.get('cres',0); a=v; b=v*10**(c/26)
        if c>0: mod+='%'; dyn=f'@{lv(a*.55):.2f}>{lv(b):.2f}'
        elif c<0: dyn=f'@{lv(a):.2f}>{lv(b):.2f}'
        else: dyn=f'@{lv(a):.2f}'
        if x.get('pont'): mod+='P'
    c='-3c' if x.get('last') and x['p']%12==6 else ''                          # with the bow's own -11 cents: a pure third over the D that comes in under it
    return f">{x['t']:.4f} {nm(x['p'])}{c}:{.0001 if x.get('let') else du:.4f}{mod}v{vb:.2f}{dyn}"
def song(path):
    T=sec(END)+7; Z=lambda k: sec(SEC[k])
    o=['# None of Them Knows, V: bird. Written by compose.py; edit that.','bpm 60','gate 1','tail 6','body cathedral','automate body_mix',
      '0.36 >%.2f 0.36 0.30:4 >%.2f 0.30 0.40:3 >%.2f 0.40 0.34:6 >%.2f 0.34 0.48:4'%(Z('turn'),Z('inside'),Z('all'),Z('pour')+3)]
    for k,L in tracks().items():
        solo=k.startswith('s_'); d=k.split('_')[-1]; fam=FAM[d if d=='cb' else d[0]]; one=solo or k.startswith('q_')
        if solo and d[0]=='v': o.append(f"track {k} violin=strad vln_human=0.6 pan={SPAN[d]} eq_high=3 eq_high_freq=7000")
        else: o.append(f"track {k} {fam} players={1 if one else PLAYERS[d]} stage={0 if one else .5} vln_human=0.45 pan={(SPAN if one else PAN)[d]}"+(' vln_ring=long' if fam in ('cello','contrabass') else '')+' vln_stroke=light'+(' vln_body=hollow' if fam=='violin' else '')+(' eq_high=5 eq_high_freq=6500' if d[0]=='v' else ' eq_high=3 eq_high_freq=6000' if d[0]=='a' else ''))
        w=[]; prev=None
        for x in L: w.append(tok(x,prev,solo and d[0]=='v',fam)); prev=x['e']
        for i in range(0,len(w),6): o.append(' '.join(w[i:i+6]))
        g=TRIM.get(k,0)+(0 if one else BASE[d])
        if solo and d[0]=='v':                                                   # a soloist: the room comes to her
            t,y=expr(L,T); y=y+18; lane(o,f'{k}.gain',t,np.clip(10**((y*.45+g)/20),0,4))
        else: o.append(f'automate {k}.gain'); o.append(f'{10**(g/20):.4f}')
        if not one:                                                              # swells belong to the bow
            t=np.arange(0,T,.08); y=np.zeros(len(t))
            for x in L:
                i=(t>=x['t'])&(t<x['e']); u=np.clip((t[i]-x['t'])/max(x['e']-x['t'],.05),0,1); sw=x.get('sw',0)*1.25
                y[i]=sw*(np.sin(np.pi*.5*np.minimum(u/.38,1))-1)*.9-sw*.75*np.clip((u-.45)/.55,0,1)+(2.2*np.exp(-u*6) if x.get('acc') else 0)+x.get('boost',0)
            kk=np.hanning(6); kk/=kk.sum(); y=np.convolve(np.pad(y,3,'edge'),kk,'same')[3:-3]
            lane(o,f'{k}.vln_dyn',t,np.clip(.75*10**(y/19),.1,1),.35)
            if d!='cb': o.append(f'automate {k}.vln_mute'); o.append('0.55 >%.2f 0.55 0:9 >%.2f 0 0.35:3 >%.2f 0.35 0:4'%(Z('turn')-9,Z('inside')-2.5,Z('all')-3))
    # ---- wings that are strings: sixteen violins whispering a tremolo, each at its own speed (no desk, so the flock does not follow it)
    a,b,p0,p1=Z('inside')+.2,Z('all')-.2,Z('pour')+.3,Z('pour')+6.5
    o.append('track wings violin players=16 stage=1 vln_human=0.8 vln_stroke=light vln_body=hollow vel=0.5 eq_low=-6 eq_low_freq=300'); m_=(a+b)/2
    o.append(f'>{a:.2f} [D5 E5 A5]:{m_-a:.2f}%t [D5 G5 A5]:{b-m_:.2f}%t >{p0:.2f} [A4 D5 A5]:{p1-p0:.2f}%t')
    o.append('automate wings.vln_dyn'); o.append(f'0 >{a:.2f} 0 0.34:{(m_-a):.2f} 0.22:1.5 0.42:{b-m_-2:.2f} 0:.4 >{p0:.2f} 0 0.5:1.2 0:{p1-p0-1.3:.2f}')
    # ---- air and wings: noise through a moving filter, two sides that never agree
    t=np.arange(0,T,.12); S=lambda k: sec(SEC[k]); rn=np.random.default_rng(3)
    def kv(*p): 
        x=[a for a,_ in p]; return np.interp(t,x,[b for _,b in p])
    st=sec(SEC['falcon']+4)
    for side,pan in (('l',-.8),('r',.8)):
        ph=rn.random(4)*9; gust=.5+.5*np.sin(t*.31+ph[0])*np.sin(t*.173+ph[1])
        beat=.72+.28*np.sin(t*2*np.pi*.9+ph[2])*np.sin(t*1.7+ph[3])
        air=kv((0,.0),(2.5,.034),(S('gather'),.020),(S('gather')+20,0),(S('pour')+6,0),(S('empty')+2,.012),(sec(FSH)-1,.010),(sec(FSH)+1,.004),(sec(END),.006),(sec(END)+4,0),(T,.0))*(.4+.6*gust)
        wing=kv((0,0),(S('turn'),0),(st-.6,0),(st+.5,.10),(st+2.5,.02),(S('inside')-.5,.02),(S('inside')+.6,.07),(S('all')-.6,.055),(S('all')+.5,.02),(S('peak')-8,.03),(S('peak')+2,.11),(S('pour'),.13),(S('pour')+3.5,.30),(S('pour')+6.5,.20),(S('empty')+.2,.05),(S('empty')+2.6,.0),(T,0))*beat
        fc=kv((0,380),(S('gather'),420),(st-1,900),(st+.4,3800),(st+3,1500),(S('inside')+.6,2600),(S('all'),2200),(S('peak'),1800),(S('pour'),2200),(S('pour')+3.5,4600),(S('empty'),1300),(S('empty')+3,420),(T,380))*(1+.18*np.sin(t*1.1+ph[1]))
        o.append(f"track air_{side} patch=init vel=0.8 pan={pan}"); o.append(f"[C3]:{T-1:.2f}")
        for p,v in (('osc1_level',0),('noise_osc',1),('attack',.05),('release',.3),('noise_mode',0),('noise_res',.12),('cutoff',14000),('hpf',16)): o.append(f'automate air_{side}.{p}'); o.append(str(v))
        lane(o,f'air_{side}.noise_cutoff',t,fc,.6); lane(o,f'air_{side}.gain',t,np.clip((air*20+wing*26),1e-4,4),.5)
    open(path,'w').write('\n'.join(o)+'\n'); print('written',path)
if __name__=='__main__': song(D+'/build/bird.song')

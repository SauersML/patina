#!/usr/bin/env python3
"""compose.py - WATER, for solo piano. Writes water.song. Every note here is one raindrop in the picture.

The tune walks all the way round one note, G#, and never sounds it: E F# B A leaps over it every time.
  I    the tune, in E, over a bass that comes down by step (overcast)
  II   rain: figuration that thickens from drops you can count to a surface you cannot (storm)
  III  the same four notes land in the same four places, but the ground has moved to C (gold)
"""
import random, re, os
HERE=os.path.dirname(os.path.abspath(__file__)); R=random.Random(5)
N={'C':0,'D':2,'E':4,'F':5,'G':7,'A':9,'B':11}
def m(s):
    k=N[s[0]]; i=1
    while s[i] in '#b': k+=1 if s[i]=='#' else -1; i+=1
    return k+12*(int(s[i:])+1)
def nm(p): return ['C','C#','D','D#','E','F','F#','G','G#','A','A#','B'][p%12]+str(p//12-1)
notes=[]      # (beat, dur, midi, vel, voice)
tempo=[]      # (beat, bpm) breakpoints, linear between
pedals=[]     # beats where the pedal changes
def put(b,d,p,v,voice): notes.append([b,d,m(p) if isinstance(p,str) else p,v,voice])
def line(b0,txt,v,voice,lead=0.,arc=0.):
    """'E5:1.5 F#5:.5 B5 A5'  ; note@delta changes velocity; '_' rests"""
    b=b0; t=txt.split(); 
    for i,k in enumerate(t):
        dv=0.
        if '@' in k: k,a=k.split('@'); dv=float(a)
        p,_,d=k.partition(':'); d=float(d or 1)
        if p!='_': put(b-lead+R.gauss(0,.006),d,p,v+dv+R.gauss(0,.012),voice)
        b+=d
def hits(b0,txt,v,voice,hold,fall=.0):
    """'E2:0 B2:1 F#3:1.5' : placed notes, each ringing until beat b0+hold"""
    for i,k in enumerate(txt.split()):
        dv=0.
        if '@' in k: k,a=k.split('@'); dv=float(a)
        p,_,o=k.partition(':'); o=float(o or 0)
        put(b0+o+R.gauss(0,.009),hold-o,p,v+dv-fall*(i>0)+R.gauss(0,.014),voice)

# ------------------------------------------------------------------------------ I  overcast
T0=5.0                                        # beats of still water before the first drop
b=T0
# the figure alone, twice as slow, in silence
line(b,'E5:3 F#5:1@-.05 B5:2@.05 A5:3@-.03',.36,'tune'); pedals+=[b]
tempo+=[(0,50),(b,50),(b+3,52),(b+6,50),(b+8,40)]
b+=8
# the first ground under it: the A is already there; the hand finds what it was standing on
hits(b,'F#2:0 C#3:.14 E3:.30 G#3:1.5@-.04',.25,'left',4); line(b+2,'C#5:1@-.06 E5:1@-.08',.30,'tune')
pedals+=[b]; tempo+=[(b,44),(b+2,50),(b+3.4,46)]
hits(b+4,'B1:0 F#2:.5 A2:1 E3:1.5@-.03',.23,'left',4)
pedals+=[b+4]; tempo+=[(b+4,48),(b+6,46),(b+8,38)]
b+=8
A=b
def bar(i,tune,left,v=.42,lv=.27,ped=(0,),inner=None,q=(56,60,58,54),hold=4.,start=None):
    s=(A if start is None else start)+4*i
    line(s,tune,v,'tune',lead=.02)
    for j,p in enumerate(ped):
        e=ped[j+1] if j+1<len(ped) else hold
        sel=[k for k in left.split() if p<=float(k.split('@')[0].split(':')[1])<e]
        for k in sel:
            a,_,dv=k.partition('@'); n,o=a.split(':'); o=float(o)
            put(s+o+R.gauss(0,.009),e-o,n,lv+(float(dv) if dv else 0)+(.03 if o==p else -.02)+R.gauss(0,.014),'left')
        pedals.append(s+p)
    if inner: line(s,inner,lv+.03,'inner')
    for j,x in enumerate(q): tempo.append((s+j,x))
    return s
# first strain: bass E C# A F# B | G# A F# B
bar(0,'E5:1.5 F#5:.5@-.05 B5@.06 A5@.02',       'E2:0 B2:1 F#3:1.5 G#3:2.5',      .43,.26,q=(50,56,57,55))
bar(1,'A5:2@-.04 F#5@-.05 E5@-.07',             'C#2:0 G#2:.5 E3:1 B3:1.5 D#4:2.5@-.02',.41,.25,q=(54,57,56,53))
bar(2,'B4:1.5 C#5:.5@-.03 F#5@.05 E5',          'A1:0 E2:.5 C#3:1 G#3:1.5 B3:2.5',.41,.26,q=(54,58,59,56))
bar(3,'E5:2@-.05 C#5:.5@-.06 B4:.5@-.08 F#4@-.1','F#2:0 C#3:.5 A3:1 B1:2 F#2:2.5 E3:3 D#3:3.5@-.05',.38,.25,ped=(0,2),q=(55,57,53,47))
bar(4,'E5:1.5 F#5:.5@-.04 B5@.07 C#6@.10',      'G#2:0 E3:.5 B3:1 F#4:1.5 E4:2.5',.47,.29,q=(55,60,62,61))
bar(5,'E6:1.5@.09 D#6:.5@.02 B5@.0 F#5@-.05',   'A1:0 E2:.5 B2:1 G#3:1.5 C#4:2 B3:3',.50,.31,q=(57,62,61,58))
bar(6,'A5:1.5@.02 B5:.5@-.01 E5@-.03 F#5@-.05', 'F#2:0 C#3:.5 E3:1 A3:1.5 G#2:3 E3:3.5',.44,.28,ped=(0,3),q=(57,59,56,53))
bar(7,'F#5:3@-.04',                             'B1:0 F#2:.5 C#3:1 E3:1.5 A3:2 D#3:3@-.07',.38,.25,q=(52,52,47,37))
# second strain: the same tune, the bass now sinks by semitones: E D# D C# (then up from A#) B
bar(8,'E5:1.5@-.02 F#5:.5@-.05 B5@.03 A5',      'E2:0 B2:.5 F#3:1 B3:1.5 G#3:2 D#4:2.5 B3:3 F#3:3.5',.43,.26,q=(50,58,60,60))
bar(9,'A5:1.5@.02 B5:.5@.01 F#5 E5@-.03',       'D#2:0 B2:.5 F#3:1 A3:1.5 C#4:2 A3:2.5 F#3:3 B2:3.5',.44,.27,q=(60,62,61,60))
bar(10,'B4:1.5@.02 C#5:.5 F#5@.07 E5@.03',      'D2:0 A2:.5 F#3:1 C#4:1.5 E4:2 C#4:2.5 A3:3 F#3:3.5',.45,.28,q=(60,63,63,61))
bar(11,'E5@-.02 C#5@-.04 A5:1.5@.08 F#5:.5@.0', 'C#2:0 G#2:.5 E3:1 B3:1.5 E4:2 B3:2.5 G#3:3 E3:3.5',.47,.29,q=(60,64,64,63))
bar(12,'E5:1.5@.02 F#5:.5@.0 B5@.09 E6@.14',    'A#1:0 E2:.5 C#3:1 G#3:1.5 B3:2 E4:2.5 C#4:3 G#3:3.5',.51,.33,q=(62,66,66,63))
bar(13,'D#6:1.5@.12 C#6:.5@.05 B5:2@.0',        'B1:0 E3:.5 F#3:1 G#3:1.5 B3:2 F#3:2.5 E3:3 B2:3.5',.51,.33,q=(58,62,60,56))
bar(14,'A5:4@-.05',                             'B1:0 A2:.5 E3:1 C4:1.5@.02 F#3:2 A2:3@-.06',.44,.27,q=(54,54,50,44))
# ------------------------------------------------------------------------------ II  rain
S=A+60
def ladder(pcs,lo,hi):
    c=[N[x[0]]+(x[1:].count('#')-x[1:].count('b')) for x in pcs.split()]; return [p for p in range(lo,hi+1) if any((p-k)%12==0 for k in c)]
last={}
def figure(b0,beats,rate,pcs,lo,hi,v0,v1,shape,period,seed,phase=0.,swing=.0):
    """a hand running in waves over the chord. shape: interlocking steps along the ladder; period: beats per wave"""
    L=ladder(pcs,lo,hi); n=int(round(beats*rate)); r=random.Random(seed)
    for i in range(n):
        if i==0 and phase: continue
        t=i/rate+phase/rate; u=((b0+t)/period)%1.; w=1-abs(2*u-1); w=w*w*(3-2*w)
        x=w*(len(L)-1-max(shape)); p=L[max(0,min(len(L)-1,int(x)+shape[i%len(shape)]))]
        if last.get(seed)==p: p=L[max(0,min(len(L)-1,L.index(p)+(1 if i%2 else -1)))]
        last[seed]=p; k=t/beats; v=v0+(v1-v0)*k+(.05 if i%int(max(1,rate))==0 else 0)+.05*(w-.5)+r.gauss(0,.022)
        bt=b0+t+r.gauss(0,.10/rate)
        if r.random()<.965: put(max(b0,bt),beats-t+.05,p,max(.05,v),'rain')
#        bars chord tones                    bass         bpm
storm=[('E F# G# B D#',     'E2 B2',      60),   # still E: the first drops
       ('E F# G# A# B D#',  'E2 B2',      63),   # a lydian A#: the light goes strange
       ('C# E F# G# B D#',  'C#2 G#2',    66),
       ('A B C# D# E G#',   'A1 E2',      68),
       ('F# A B C# E G#',   'F#1 C#2',    69),
       ('G A B C# D F#',    'G1 D2',      70),   # up a semitone, out of the key
       ('Bb C D E F A',     'Bb1 F2',     71),   # by minor thirds: the same E is on top each time
       ('Db Eb F G Ab C',   'Db2 Ab2',    72),
       ('E F# G# B D',      'E1 B1 E2',   70),   # E again, but as a dominant of nothing
       ('B C# E F# A',      'B0 B1 F#2',  64),   # the wave stands up
       ('B C E F# A',       'B0 B1',      60)]
dyn=[.13,.16,.20,.25,.29,.34,.41,.47,.54,.64,.62,.10]
I1=[0,2,1,3,2,4,3,1]; I2=[0,3,1,4,2,5]; I3=[0,2,4,1,3]
# quick first drops, over the end of the A
for o,p,v in ((57.3,'F#6',.15),(58.35,'B6',.13),(58.9,'E6',.14),(59.45,'C7',.12),(59.7,'A6',.13)): put(A+o,2.,p,v,'rain')
for i,(pcs,bass,q) in enumerate(storm):
    s=S+4*i; v0,v1=dyn[i],dyn[i+1] if i+1<len(storm) else dyn[i]; pedals.append(s); tempo+=[(s,q)]
    for j,p in enumerate(bass.split()): put(s+j*.03,4.05,p,.24+v0*.95-(.04 if j else 0),'left')
    fv=lambda k:(v0*k,v1*k)
    if i==0:
        figure(s,1,2,pcs,76,95,.13,.14,I2,3.1,1); figure(s+1,1,3,pcs,74,95,.13,.14,I2,3.1,1)
        figure(s+2,2,4,pcs,71,97,.14,.16,I1,3.1,1)
    elif i==1: figure(s,4,6,pcs,68,98,*fv(.95),I1,2.7,1)
    else:
        figure(s,4,6 if i==2 else 8,pcs,66,96,*fv(.9),I1,2.6 if i<6 else 1.9,1)
        figure(s,4,3 if i==2 else 4 if i<5 else 6,pcs,52,79,*fv(.85),I2,3.7,2,phase=.5)
        if i>=4: figure(s,4,5 if i<7 else 7,pcs,80,105,*fv(.62),I3,1.7,3,phase=.4)
        if i>=7: figure(s,4,6,pcs,45,71,*fv(.8),I1,2.3,4,phase=.3)
# the tune inside the rain: larger drops, three times as slow
def big(b,txt,v,octs=()):
    line(b,txt,v,'tune')
    for o,dv in octs:
        for x in [n for n in notes if n[4]=='tune' and b-.2<=n[0]<b+16]:
            if x[4]=='tune' and not x[5:]: notes.append([x[0]+.012,x[1],x[2]+o,max(.05,x[3]+dv),'tune','oct'])
big(S+8,'E5:3 F#5:1 B5:2@.03 A5:2@.02',.42)
big(S+16,'E5:3@.02 F#5:1 B5:2@.06 A5:2@.05',.50)
big(S+24,'E6:3 D6:1 C6:2 G5:2',.58,((-12,-.08),))
big(S+32,'E6:1.5@-.02 F#6:.5 G#5:2@-.2',.66,((-12,-.06),))
notes=[n for n in notes if not (n[4]=='tune' and n[2]%12==8 and n[0]>=S)]      # never that note
big(S+36,'E6:1.5@.04 F#6:.5@.04 B6:2@.10 A6:4@.08',.78,((-12,.0),(-24,-.08)))
tempo+=[(S+40,58),(S+42,52),(S+44,46)]
# the wave falls: the run comes down out of the A, thins, stops
C=S+44
L=ladder('B C E F# A',45,93)[::-1]; x=0.; t=0.; i=0
while t<3.4 and i<len(L):
    put(C+t,5.2-t,L[i],max(.10,.50-.14*t-.012*i+(.03 if i%4==0 else 0)),'rain'); t+=.075+.012*i; i+=1
put(C,6.,'B0',.58,'left'); put(C+.02,6.,'B1',.50,'left'); pedals.append(C)
tempo+=[(C,56),(C+3,48),(C+5,40)]
# after the rain: what still drips from the branch
for o,p,v in ((4.1,'E6',.17),(5.35,'A5',.15),(5.75,'B6',.10),(7.3,'F#6',.12)): put(C+o,3.5,p,v,'drip')
pedals.append(C+6); tempo+=[(C+9,44)]
# ------------------------------------------------------------------------------ III  gold: the ground is C
G=C+8.7
def g(i,*a,**k): return bar(i,*a,start=G,**k)
g(0,'E5:1.5@.0 F#5:.5@-.05 B5@.05 A5@.0',        'C2:0@.05 G2:.12 D3:1.5@-.02 B3:2.5@-.04',.42,.27,q=(44,50,50,48))
g(1,'A5:2@-.05 F#5@-.06 E5@-.08',                'C2:0@-.02 G2:1 E3:1.5 B3:2.5@-.04',.39,.23,q=(48,51,50,47))
g(2,'B4:1.5 C5:.5@-.02 F#5@.05 E5@.0',           'A1:0 E2:.5 C3:1.5 G3:2.5',.41,.24,q=(48,52,53,50))
g(3,'E5:2@-.04 D5:.5@-.06 C5:.5@-.07 B4@-.09',   'F#2:0 C3:.5 A3:1.5 B1:2 A2:2.5 F#3:3 ',.37,.23,ped=(0,2),q=(49,50,46,39))
g(4,'E5:1.5 F#5:.5@-.04 B5@.07 C#6@.09',         'E2:0@.03 B2:.5 G#3:1.5 F#4:2.5@-.02',.43,.25,q=(44,51,54,52))      # C#: home, and it is warm
g(5,'B5:2.5@.03 F#5:.5@-.05 A5@-.02',            'E2:0@-.02 C3:1 A3:1.5 E4:2.5@-.04',.39,.23,q=(50,51,48,42))       # minor plagal over E
pedals.append(G+24)
hits(G+24,'E2:0 B2:.6@-.02 F#3:1.4@-.04',.22,'left',14)
line(G+26,'E5:3@.0 F#5:1@-.05 B5:2@.0 A5:8@-.05',.31,'tune')
tempo+=[(G+24,46),(G+26,46),(G+29,46),(G+32,42),(G+34,40),(G+42,40)]
put(G+36.8,6.,'E6',.12,'tune')                    # the last drop: where the answer should be, only E
END=G+42
# ------------------------------------------------------------------------------ out
notes.sort(key=lambda n:n[0]); pedals=sorted(set(pedals))
def flow(b): return 1.05 if b<A else 1.13 if b<S else 1.06 if b<C else 1.12     # the whole breath a little quicker
tempo=[(b,q*flow(b)) for b,q in tempo]
def f(x): return ('%.4f'%x).rstrip('0').rstrip('.')
def lane(kv):
    kv=sorted(kv); o=[f(kv[0][1])]; pb=kv[0][0]
    if pb>0: o.append('R:'+f(pb))
    for (a,_),(c,v) in zip(kv,kv[1:]):
        o.append(f'{f(v)}:{f(max(c-a,.001))}')
    return ' '.join(o)
def nextped(b):
    for p in pedals:
        if p>b+.12: return p
    return END
notes.sort(key=lambda n:n[0]); last={}
for n in notes:                                   # one keyboard: a key cannot go down twice at once
    n[1]=max(.12,min(n[1],nextped(n[0])-n[0]+.04)); q=last.get(n[2])
    if q and q[0]+q[1]>n[0]-.03: q[1]=max(.03,n[0]-.03-q[0])
    last[n[2]]=n
notes=[n for n in notes if n[1]>.02]
if os.environ.get('ONLY'): notes=[n for n in notes if n[4] in os.environ['ONLY'].split(',')]      # listen to one hand
PIANO=not os.environ.get('SKETCH')
# the picture keeps the written dynamics; the hammers get them bent to this piano's 35 dB
TOUCH=dict(tune=(.47,.36),inner=(.36,.45),left=(.34,.42),rain=(.21,.50),drip=(.34,.5))
if PIANO:
    for n in notes: a,k=TOUCH[n[4]]; n[3]=a+k*n[3]
out=['# water - written by compose.py; edit that, not this','bpm 50','gate 1','tail 10','','automate bpm',lane(tempo),'']
out+=open(HERE+'/mix.txt').read().splitlines()+['']
if PIANO:
    k0=len(out); lanes=[]
    out+=['automate pno.pno_res',lane([(0,1.2),(S,1.2),(S+16,1.8),(C+4,1.8),(G,1.3),(END,1.5)]),'']
    out.append('# the foot: up as the harmony changes, down again just after'); out.append('automate pno.pno_pedal'); t=['0']; now=0.
    for i,p in enumerate(pedals):
        up=p+.02; dn=p+(.16 if p<S else .10)
        if up>now: t+=['>'+f(up),'0:0.04']
        t+=['>'+f(dn),'1:0.06']; now=dn+.06
    t+=['>'+f(END+1.5),'1','>'+f(END+4),'0:2.5']; out.append(' '.join(t)); out.append('')
    out+=['automate pno.pno_corda',lane([(0,.5),(A,.25),(S-1,.5),(S+20,0),(C+3,0),(C+4,.5),(G+24,.5),(END,.6)]),'']
    lanes=out[k0:]; out=out[:k0]+[open(HERE+'/piano.txt').read().strip()]
else: out.append('track pno string=strike str_decay=6'); lanes=[]
out.append(' '.join(f'>{f(n[0])} {nm(n[2])}:{f(n[1])}@{f(min(1,max(.04,n[3])))}' for n in notes)); out.append(''); out+=lanes
glass=HERE+'/glass.txt'
if PIANO and os.path.exists(glass):
    out+=[l.replace('$G',f(G)).replace('$CO',f(G+24)).replace('$END',f(END)) for l in open(glass).read().splitlines()]
open(HERE+('/build/only.song' if os.environ.get('ONLY') else '/water.song' if PIANO else '/build/sketch.song'),'w').write('\n'.join(out)+'\n')
def marks():
    kv=sorted(tempo); 
    def sec(b):
        s=0.; 
        for (a,x),(c,y) in zip(kv,kv[1:]+[(1e9,kv[-1][1])]):
            e=min(b,c); 
            if c<=a: continue
            if b<=a: break
            ye=x+(y-x)*(e-a)/(c-a); s+=(e-a)*60/((x+ye)/2)
        return s
    k=dict(T0=T0,A=A,A2=A+32,S=S,PK=S+36,C=C,G=G,CO=G+24,LAST=G+36.8,END=END); k.update({f'A{i}b':A+4*i for i in range(15)}); k.update({f'S{i}b':S+4*i for i in range(11)}); k.update({f'G{i}b':G+4*i for i in range(6)})
    print(f'{len(notes)} notes; I {sec(T0):.1f}s tune {sec(A):.1f}s  strain2 {sec(A+32):.1f}  II {sec(S):.1f}  peak {sec(S+36):.1f}  break {sec(C):.1f}  III {sec(G):.1f}  last {sec(G+36.8):.1f}  end {sec(END):.1f}')
    return {a:sec(b) for a,b in k.items()}
if __name__=='__main__':
    import json; json.dump(marks(),open(HERE+'/build/marks.json','w'))

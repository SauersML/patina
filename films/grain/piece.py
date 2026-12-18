"""piece.py - Grain, as one list of gestures. compose.py turns it into the song, score.py into the picture.
Seconds are beats (bpm 60). Bows name the plate's own mode; strikes name a place on the plate."""
import numpy as np
SEC=142
D5,E5,A5,G5,D6=48,49,65,60,88                    # which figure of the 17 Hz steel plate sings which note
# (start, length, note, mode, loudness, swell-in, fade-out)
BOW=[(10.5,12.0,'D5',D5,.62,3.0,4.0),(22.0,6.5,'E5',E5,.60,1.8,2.5),(28.0,13.5,'A5',A5,.72,2.5,4.0),(41.0,13.0,'G5',G5,.66,2.5,4.5),
     (62.0,8.0,'D5',D5,.55,2.0,2.5),(66.0,8.0,'A5',A5,.50,2.5,2.5),(74.0,8.0,'E5',E5,.62,2.0,2.5),(77.0,9.0,'G5',G5,.66,2.5,2.0),
     (107.5,25.0,'D6',D6,.40,6.0,7.0)]
# low bed under the melody: root of the harmony, struck soft: (t, note, vel, x, y, hardness)
GONG=[(6.8,'D2',.42,.5,.5,.05),(10.5,'D2',.50,.42,.61,.08),(22.0,'C2',.50,.36,.44,.08),(28.0,'F2',.55,.61,.38,.08),(35.0,'Bb1',.50,.44,.55,.06),(41.0,'Eb2',.55,.57,.63,.08),(48.0,'D2',.55,.5,.42,.06)]
# the dance: five against three on small plates, thickening
rng=np.random.default_rng(11); HIT=[]
def dance():
    s=54.0; q=.25
    pat5=[1,0,0,1,0]; pat3=[1,0,0]; pat7=[1,0,1,0,0,1,0]
    n5=['D4','A4','E4','G4']; n3=['D3','D3','C3','D3','F3','Eb3']; n7=['D5','E5','A5','G5','D5']
    i=0; a=b=c=0
    while s+i*q<94.0:
        t=s+i*q; g=np.clip((t-54)/40,0,1); lv=.42+.50*g**1.3
        h=lambda e=.012: float(t+rng.normal(0,e*.6))
        if i%8==0: HIT.append((h(),'D2' if i%32<16 else 'Bb1' if i%32<24 else 'C2',lv*.95,.5+rng.normal(0,.08),.5+rng.normal(0,.08),.10,'deep')) 
        if pat3[i%3]: HIT.append((h(),n3[a%6],lv*(.9 if i%6 else 1.),.33,.62,.25,'mid')); a+=1
        if t>=62 and pat5[i%5]: HIT.append((h(),n5[b%4],lv*.8,.68,.35,.45,'high')); b+=1
        if t>=74 and pat7[i%7]: HIT.append((h(),n7[c%5],lv*.62,.24,.27,.7,'tiny')); c+=1
        if t>=84: HIT.append((h(),'D3' if i%2 else 'A2',.16+.6*((t-84)/10)**2,.5,.5,.18,'mid'))
        i+=1
dance()
ROLL=[(float(t),'D1',float(.10+.44*((t-86)/10)**2),float(.5+.2*np.sin(k*2.4)),float(.5+.2*np.cos(k*2.4)),.12) for k,t in enumerate(86+10*np.linspace(0,1,27)**.8)][:-1]
CLIMAX=96.0
BIG=[(CLIMAX,'D1',.88,.47,.45,.18),(CLIMAX+.02,'A2',.72,.3,.4,.3)]
END=[(107.5,'D2',.40,.5,.5,.05),(121.0,'Bb1',.26,.42,.58,.04)]
# off screen, two larger plates bowed so softly they are only air under the last note: (start, length, note, loudness)
UNDER=[(112.0,25.0,'D3',.30),(115.5,22.5,'A3',.24),(120.0,18.5,'D4',.17)]
TICKS=[1.5,2.9,3.7,4.25,4.6,4.85]; LAST_TICK=138.6

#!/usr/bin/env python3
"""clear.py - how far the tune stands above everything else in the third-octaves it lives in, note by note (bars 55-71)."""
import subprocess,numpy as np,gen,mix
from scipy.io import wavfile; from scipy import signal
a,b=gen.tm(55*16),gen.tm(71*16)
def r(flag,out): subprocess.run(['nice','-n','8',mix.BOUNCE,gen.R+'/thread.song',out,flag,'tune,bells','--range',f'{a:.3f}s..{b:.3f}s','--no-normalize'],check=True,capture_output=True,cwd=gen.R+'/../..'); return wavfile.read(out)
sr,x=r('--solo','/tmp/tu.wav'); _,y=r('--mute','/tmp/re.wav'); D=[]
for t,m,d,v in sorted(gen.notes['tune']):
    if m<72 and any(abs(t-q[0])<.05 and q[1]>m for q in gen.notes['tune']): continue
    i=int((t-a)*sr); j=int((t-a+min(d,.6))*sr); w=np.hanning(j-i)[:,None]; L=[]
    X,Y=[abs(np.fft.rfft(z[i:j]*w,1<<16,axis=0))**2 for z in(x,y)]; f=np.fft.rfftfreq(1<<16,1/sr)
    for o in(-12,0,12):
        c=440*2**((m+o-69)/12); k=(f>c*2**(-1/6))&(f<c*2**(1/6)); L.append(10*np.log10(X[k].sum()/Y[k].sum()))
    D.append(L); print(f'{(t-a)/(16*gen.S16)+55:5.1f} {m}  '+' '.join(f'{q:5.1f}' for q in L))
D=np.array(D); print('median',np.median(D,0).round(1),' best band per note: median',np.median(D.max(1)).round(1),'min',D.max(1).min().round(1))

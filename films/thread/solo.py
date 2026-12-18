#!/usr/bin/env python3
"""solo.py B0 B1 [track ..] - audition: each track alone over some bars, how loud it is and where its energy lies."""
import sys,subprocess,numpy as np,os
from scipy.io import wavfile; from scipy import signal
import gen,mix
def kw(y,ax=0):
    y=signal.lfilter([1.53512485958697,-2.69169618940638,1.19839281085285],[1,-1.69065929318241,.73248077421585],y,axis=0)
    return signal.lfilter([1,-2,1],[1,-1.99004745483398,.99007225036621],y,axis=0)
def render(b0,b1,only,name):
    p=f'{gen.R}/build/{name}'; gen.write(p+'.song',b0,b1,only)
    r=subprocess.run(['nice','-n','5',mix.BOUNCE,p+'.song',p+'.wav','--no-normalize'],cwd=os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),capture_output=True,text=True)
    if r.returncode: print(r.stderr[-300:]); return None
    sr,x=wavfile.read(p+'.wav'); return sr,x.astype(np.float32)
def loud(sr,x):
    h=int(.4*sr); e=np.array([(kw(x)[i:i+h]**2).mean(0).sum() for i in range(0,len(x)-h,h//2)]) if 0 else None
    k=(kw(x)**2).sum(1); e=np.convolve(k,np.ones(h)/h,'valid')[::h//4]; L=-.691+10*np.log10(e+1e-12); g=L>max(-70,L.max()-20); return -.691+10*np.log10((10**((L[g]+.691)/10)).mean()+1e-12)
if __name__=='__main__':
    b0,b1=float(sys.argv[1]),float(sys.argv[2]); tr=sys.argv[3:] or [t for t in mix.TRACKS if t in gen.notes]
    for t in tr:
        if not any(gen.tm(b0*16)<=n[0]<gen.tm(b1*16) for n in gen.notes[t]): continue
        r=render(b0,b1,[t],'solo')
        if r is None: continue
        sr,x=r; f,P=signal.welch(x.mean(1),sr,nperseg=8192); P/=P.sum()+1e-20; b=[(20,60),(60,120),(120,250),(250,500),(500,2e3),(2e3,5e3),(5e3,1e4),(1e4,2e4)]
        print(f'{t:8s} {loud(sr,x):6.1f} LUFS peak {20*np.log10(abs(x).max()+1e-9):6.1f}  '+' '.join(f'{10*np.log10(P[(f>=a)&(f<c)].sum()+1e-9):4.0f}' for a,c in b),flush=True)

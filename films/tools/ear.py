#!/usr/bin/env python3
"""ear.py - 'listen' to a WAV. usage: ear.py in.wav [out.png] [--from s] [--to s]
Writes a picture (log spectrogram, loudness, chroma, stereo) and prints numbers:
LUFS-ish loudness per section, band balance, crest, stereo correlation, clicks, DC."""
import sys,argparse,numpy as np
from scipy import signal
from scipy.io import wavfile
import matplotlib; matplotlib.use('Agg'); import matplotlib.pyplot as plt
p=argparse.ArgumentParser();p.add_argument('wav');p.add_argument('png',nargs='?');p.add_argument('--from',dest='a',type=float,default=0);p.add_argument('--to',dest='b',type=float)
o=p.parse_args(); sr,x=wavfile.read(o.wav)
x=x.astype(np.float32)/(32768. if x.dtype==np.int16 else 1.)
if x.ndim==1:x=np.stack([x,x],1)
x=x[int(o.a*sr):int(o.b*sr) if o.b else None]; n=len(x); m=x.mean(1); s=(x[:,0]-x[:,1])/2
def kw(y):
    y=signal.lfilter([1.53512485958697,-2.69169618940638,1.19839281085285],[1,-1.69065929318241,.73248077421585],y,axis=0)
    return signal.lfilter([1,-2,1],[1,-1.99004745483398,.99007225036621],y,axis=0)
e=(kw(x)**2).sum(1); h=sr//10; e=np.add.reduceat(e,np.arange(0,n-n%h,h))/h
mom=-.691+10*np.log10(np.convolve(e,np.ones(4)/4,'same')+1e-12); st=-.691+10*np.log10(np.convolve(e,np.ones(30)/30,'same')+1e-12)
g=mom>-70; k=10**(mom/10); g2=g&(mom>10*np.log10(k[g].mean()+1e-12)-10) if g.any() else g
L=10*np.log10(k[g2].mean()) if g2.any() else -99
pk=20*np.log10(abs(x).max()+1e-9); rms=10*np.log10((x**2).mean()+1e-12)
print(f'{n/sr:.1f}s  integrated {L:.1f} LUFS  peak {pk:.1f} dBFS  crest {pk-rms:.1f} dB  short-term range {np.percentile(st[g],5) if g.any() else -99:.1f}..{np.percentile(st[g],99) if g.any() else -99:.1f}')
f,P=signal.welch(m,sr,nperseg=16384); T=P.sum()+1e-20
bands=[(20,60,'sub'),(60,120,'bass'),(120,250,'low-mid'),(250,500,'mid-lo'),(500,2000,'mid'),(2000,5000,'presence'),(5000,10000,'treble'),(10000,20000,'air')]
print('bands dB re total: '+'  '.join(f'{nm} {10*np.log10(P[(f>=a)&(f<b)].sum()/T+1e-12):.0f}' for a,b,nm in bands))
print(f'stereo corr {np.corrcoef(x[:,0],x[:,1])[0,1]:.2f}  side/mid {10*np.log10((s**2).mean()/((m**2).mean()+1e-12)+1e-12):.1f} dB  L/R balance {10*np.log10((x[:,0]**2).mean()/((x[:,1]**2).mean()+1e-12)):.1f} dB  DC {m.mean():.5f}')
d=abs(np.diff(m,2)); med=signal.medfilt(np.maximum.reduceat(d,np.arange(0,len(d),256)),9); c=np.maximum.reduceat(d,np.arange(0,len(d),256)); q=np.where(c>12*med+.02)[0]
print(f'possible clicks: {len(q)} '+' '.join(f'{o.a+i*256/sr:.2f}s' for i in q[:12]))
sec=max(5,round(n/sr/16)); print('per %ds loudness: '%sec+' '.join(f'{v:.0f}' for v in [st[i:i+sec*10].mean() for i in range(0,len(st),sec*10)]))
F,t,S=signal.stft(m,sr,nperseg=8192,noverlap=8192-2048); A=abs(S)**2
ch=np.zeros((12,A.shape[1])); ok=(F>55)&(F<3000); pc=np.round(69+12*np.log2(np.maximum(F,1)/440)).astype(int)%12
for b in np.where(ok)[0]: ch[pc[b]]+=A[b]
nm='C C# D D# E F F# G G# A A# B'.split(); tot=ch.sum(1); od=np.argsort(-tot)[:7]; print('pitch classes: '+' '.join(f'{nm[i]}:{tot[i]/tot.sum():.2f}' for i in od))
if o.png:
    fig,ax=plt.subplots(4,1,figsize=(16,11),height_ratios=[5,1.6,1.6,1],sharex=True,constrained_layout=True); t=t+o.a
    ed=np.geomspace(25,20000,400); idx=np.searchsorted(F,ed).clip(1,len(F)-1); D=10*np.log10(A[idx]+1e-12)
    ax[0].pcolormesh(t,ed,D,cmap='magma',vmin=D.max()-85,vmax=D.max()-5,shading='nearest',rasterized=True); ax[0].set_yscale('log'); ax[0].set_ylabel('Hz')
    tt=np.arange(len(mom))/10+o.a; ax[1].plot(tt,mom,lw=.6,c='.6'); ax[1].plot(tt,st,c='C3'); ax[1].set_ylim(-60,0); ax[1].set_ylabel('LUFS'); ax[1].grid(alpha=.3)
    ax[2].pcolormesh(t,np.arange(12),(ch/(ch.max(0)+1e-9)),cmap='viridis',shading='nearest',rasterized=True); ax[2].set_yticks(range(12),nm,fontsize=7)
    w=np.arange(0,n,h); w=w[:-1]; sm=[np.log10((s[i:i+h]**2).mean()+1e-9)-np.log10((m[i:i+h]**2).mean()+1e-9) for i in w]; ax[3].plot(w/sr+o.a,10*np.array(sm)); ax[3].set_ylim(-40,6); ax[3].set_ylabel('S/M dB'); ax[3].grid(alpha=.3)
    fig.savefig(o.png,dpi=70)

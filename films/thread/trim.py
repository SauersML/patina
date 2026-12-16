#!/usr/bin/env python3
"""trim.py x.wav - set the true peak (4x oversampled) to -1.1 dBTP."""
import sys,numpy as np
from scipy.io import wavfile; from scipy import signal
sr,x=wavfile.read(sys.argv[1]); y=x.astype(np.float64)/32768; tp=max(abs(signal.resample_poly(y[max(0,k-999):k+sr*10+999],4,1,axis=0)).max() for k in range(0,len(y),sr*10)); g=10**(-1.1/20)/tp
r=np.random.default_rng(1); d=(r.random(y.shape)-r.random(y.shape)); wavfile.write(sys.argv[1],sr,np.clip(np.round(y*g*32768+d),-32768,32767).astype(np.int16)); print(f'true peak {20*np.log10(tp):.2f} -> -1.10 dBTP ({20*np.log10(g):+.2f} dB)')

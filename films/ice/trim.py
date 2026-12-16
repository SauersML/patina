"""trim.py - bring a rendered WAV to -1.2 dB true peak (4x oversampled)"""
import sys,numpy as np
from scipy.io import wavfile
from scipy import signal
p=sys.argv[1]; sr,x=wavfile.read(p); x=x.astype('f4'); tp=max(abs(signal.resample_poly(x[max(i-999,0):i+sr*10+999],4,1,axis=0)).max() for i in range(0,len(x),sr*10))
g=10**(-1.2/20)/tp; wavfile.write(p,sr,(x*g).astype('f4')); print(f'true peak {20*np.log10(tp):.2f} -> -1.20 dBTP')

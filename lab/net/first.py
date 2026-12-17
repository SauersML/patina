"""first.py FOLDER PATINA   does it run, how slow is it, what does patina print"""
import subprocess
import sys
import time
from pathlib import Path

import numpy as np
import soundfile as sf

sys.path.insert(0, str(Path(__file__).resolve().parent))
import neural as NN

D, P = Path(sys.argv[1]), sys.argv[2]
takes = sorted(q for q in (D / 'vocadito').rglob('*.wav') if '__MACOSX' not in str(q))
print([(p.name, sf.info(p).samplerate, sf.info(p).channels, round(sf.info(p).duration, 1)) for p in takes][:40])
x, sr = sf.read(takes[3])
print(takes[3].name, sr, x.shape)
sf.write(D / 'short.wav', x[sr * 2:sr * 7], sr, subtype='FLOAT')
r = subprocess.run([P, D / 'short.wav'], capture_output=True, text=True)
print(r.stdout[:5000], r.stderr[-800:])
r = subprocess.run([P, D / 'short.wav', 'pitch=+50c', '--curve', '--out', D / 'up.wav'], capture_output=True, text=True)
print(r.stdout[:9000], r.stderr[-800:])
r = subprocess.run([P, D / 'short.wav', '--edit', '2 pitch=+100c', '--out', D / 'one.wav'], capture_output=True, text=True)
print(r.stdout[:3000], r.stderr[-800:])
x, sr = sf.read(D / 'short.wav')
x = x if x.ndim == 1 else x[:, 0]
t = time.time()
V = NN.Vocoder(D / 'bigvgan')
print(f'model loaded in {time.time() - t:.1f} s, {sum(p.numel() for p in V.net.parameters()) / 1e6:.0f} million numbers', flush=True)
one = lambda t: 1.
f0 = lambda t: 200.
t = time.time()
y, _ = NN.retune(x[:sr * 2], one, f0, V, everything=True)
print(f'2 s of sound in {time.time() - t:.1f} s')
n = len(y) // 512 * 512 - 4096
a, b = x[4096:n], y[4096:n]
S = lambda v: np.abs(np.stack([np.fft.rfft(v[i:i + 2048] * np.hanning(2048)) for i in range(0, len(v) - 2048, 512)]))
print('copy, no change: log spectrum distance dB', round(float(np.mean(np.sqrt(np.mean((NN.db(S(a) + 1e-3) - NN.db(S(b) + 1e-3)) ** 2, 1)))), 2), '| level', round(float(NN.db(NN.rms(b)) - NN.db(NN.rms(a))), 2))
import resource
print('peak memory GB', resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1e6)

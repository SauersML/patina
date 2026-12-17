"""Per half bar: level and bands. Per section: how often each chord note swells in a beat. Then clicks and peak."""
import sys

import numpy as np
import soundfile as sf
from scipy.signal import butter, hilbert, resample_poly, sosfiltfilt

BANDS = [(28, 60), (60, 120), (120, 400), (400, 2000), (2000, 9000)]
A, T, S, U, B, END = 0, 16, 22, 25, 28, 48
bpm = lambda b: 144 if b < T else 144 * (20 / 144) ** ((b - T) / (S - T)) if b < S else 48 if b < U else 20 * (144 / 20) ** ((b - U) / (B - U)) if b < B else 144
STEP = 1 / 64; GRID = np.arange(0, END + 4, STEP); TIME = np.concatenate([[0], np.cumsum([60 / bpm(b + STEP / 2) * STEP for b in GRID])])[:-1]
at = lambda b: float(np.interp(b, GRID, TIME)); db = lambda x: 20 * np.log10(max(float(np.sqrt(np.mean(np.square(x)))), 1e-6))
for f in sys.argv[1:]:
    x, sr = sf.read(f, always_2d=True); m = x.mean(1); cut = lambda a, z, y: y[int(at(a) * sr):int(at(z) * sr)]
    pk = 20 * np.log10(np.abs(resample_poly(x, 4, 1, axis=0)).max()); side = db((x[:, 0] - x[:, -1]) / 2) - db(m)
    print(f'{f}: {len(m) / sr:.2f} s, peak {pk:.1f} dB, whole {db(m):.1f}, sides {side:.1f}'); Y = [sosfiltfilt(butter(4, b, 'band', fs=sr, output='sos'), m) for b in BANDS]
    print('  beat    at s   all | ' + ' '.join(f'{a}-{b}'.rjust(9) for a, b in BANDS))
    for b in [*range(0, 16, 4), *range(16, 28), *range(28, 48, 2)]:
        e = b + (4 if b < 16 else 1 if b < 28 else 2); name = 'A' if b < T else 'tuning' if b < S else 'still' if b < U else 'slip' if b < B else 'big'
        print(f'  {b:4d} {at(b):7.2f} {db(cut(b, e, m)):6.1f} | ' + ' '.join(f'{db(cut(b, e, y)):9.1f}' for y in Y) + f'  {name}')
    for name, a, z in (('A', 0, 4), ('tuning', 16, 21.9), ('still', 22.2, 24.8), ('slip', 25, 27.5), ('big', 28, 32)):
        row = []
        for note, hz in (('G2', 98), ('D3', 147), ('G3', 196), ('D4', 294), ('G4', 392)):
            y = np.abs(hilbert(sosfiltfilt(butter(2, [hz * .82, hz * 1.2], 'band', fs=sr, output='sos'), m))); g = np.linspace(a, z, 2048, endpoint=False); e = np.interp(np.interp(g, GRID, TIME), np.arange(len(y)) / sr, y)
            p = np.abs(np.fft.rfft((e - e.mean()) * np.hanning(2048), 16384)); k = int(p[4:].argmax()) + 4; row.append(f'{note} {k * 2048 / 16384 / (z - a):5.2f} a beat, depth {(np.percentile(e, 97) - np.percentile(e, 3)) / (np.percentile(e, 97) + np.percentile(e, 3)):.2f}')
        print(f'  {name:7s}' + ' | '.join(row))
    bend = np.abs(np.diff(m, 2)); w = int(.004 * sr); hot = np.flatnonzero((bend > 9 * (np.sqrt(np.convolve(bend ** 2, np.ones(w) / w, 'same')) + 1e-5)) & (bend > .02)); print('  possible clicks at', sorted({round(h / sr, 1) for h in hot})[:12])

"""Render every sketch/*.synth at both ends and between, and measure. Runs on GitHub's machine.
usage: bench.py BOUNCE SKETCHDIR OUT"""
import glob
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

import numpy as np
import soundfile as sf
from scipy import signal

BOUNCE, SRC, OUT = sys.argv[1:4]
HZ = {'A1': 55.0, 'A2': 110.0, 'A3': 220.0, 'A4': 440.0, 'E5': 659.26}
STATIC = 'together={x} wake=0.02'


def song(block, name, line, notes, lane=''):
    return f'bpm 60\ngate 0.98\ntail 3\n\n{block.replace("NAME", name)}\ntrack it synth={name} gain=0.5 {line}\n{notes}\n{lane}\n'


def jobs(path):
    name = os.path.splitext(os.path.basename(path))[0]
    block = open(path).read()
    out = []
    for x in (0, 0.25, 0.5, 0.75, 1):
        out.append((name, f'A2-{x}', 'A2', song(block, name, STATIC.format(x=x), 'A2:10')))
    for n in ('A1', 'A4', 'E5'):
        for x in (0, 1):
            out.append((name, f'{n}-{x}', n, song(block, name, STATIC.format(x=x), f'{n}:10')))
    for x in (0, 1):
        out.append((name, f'chord-{x}', None, song(block, name, STATIC.format(x=x), '[A2 E3 A3 C4]:10')))
    out.append((name, 'key', 'way', song(block, name, '', 'A2:10')))
    out.append((name, 'way', 'way', song(block, name, 'wake=0.02', '[A1 A2 E3 C4]:16', 'automate it.together\n0 R:3 1:10')))
    return out


def render(job):
    name, tag, _, text = job
    p = f'{OUT}/{name}-{tag}'
    open(p + '.song', 'w').write(text)
    r = subprocess.run([BOUNCE, p + '.song', p + '.wav', '--no-normalize'], capture_output=True, text=True)
    said = [l for l in (r.stdout + r.stderr).splitlines() if 'warn' in l.lower() or 'error' in l.lower() or 'heavy' in l.lower() or f'{name}' in l]
    return p, r.returncode, said if r.returncode == 0 else [(r.stdout + r.stderr)[-600:]]


def weigh(x, sr):
    """K-weighting of BS.1770."""
    def shelf(f0, g, q):
        a, w = 10 ** (g / 40), 2 * np.pi * f0 / sr
        al, c = np.sin(w) / (2 * q), np.cos(w)
        b = [a * ((a + 1) + (a - 1) * c + 2 * np.sqrt(a) * al), -2 * a * ((a - 1) + (a + 1) * c), a * ((a + 1) + (a - 1) * c - 2 * np.sqrt(a) * al)]
        d = [(a + 1) - (a - 1) * c + 2 * np.sqrt(a) * al, 2 * ((a - 1) - (a + 1) * c), (a + 1) - (a - 1) * c - 2 * np.sqrt(a) * al]
        return np.array(b) / d[0], np.array(d) / d[0]
    b, a = shelf(1681.97, 4.0, 0.7072)
    x = signal.lfilter(b, a, x, axis=0)
    w = 2 * np.pi * 38.135 / sr
    al, c = np.sin(w) / (2 * 0.5003), np.cos(w)
    return signal.lfilter(np.array([(1 + c) / 2, -(1 + c), (1 + c) / 2]) / (1 + al), [1, -2 * c / (1 + al), (1 - al) / (1 + al)], x, axis=0)


db = lambda p: 10 * np.log10(np.maximum(p, 1e-20))
lufs = lambda y: -0.691 + db((y ** 2).mean(0).sum())
BANDS = [(40, 120), (120, 300), (300, 900), (900, 2500), (2500, 5000), (5000, 12000)]


def note(mono, sr, f0):
    f, p = signal.welch(mono, sr, nperseg=32768, noverlap=24576)
    lines, cents = [], []
    for k in range(1, 25):
        c = k * f0
        if c > 8000:
            break
        half = max(3.0, 0.012 * c)
        near = p[(f > c - half) & (f < c + half)].mean()
        if k * 0.012 < 0.2:
            gap = p[((f > c - 0.5 * f0 - half) & (f < c - 0.5 * f0 + half)) | ((f > c + 0.5 * f0 - half) & (f < c + 0.5 * f0 + half))].mean()
            lines.append(db(near / gap))
        if k <= 4:
            m = (f > c * 2 ** (-50 / 1200)) & (f < c * 2 ** (50 / 1200))
            q = np.maximum(p[m] - np.median(p[m]) * 0.0, 0)
            cents.append(1200 * np.log2((f[m] * q).sum() / q.sum() / c))
    # how much it repeats: at its own period, and at any period from 60 to 900 Hz
    n = int(0.12 * sr)
    own, best = [], []
    for s in range(0, len(mono) - n, n):
        w = mono[s:s + n] * np.hanning(n)
        F = np.fft.rfft(w, 4 * n)
        r = np.fft.irfft(np.abs(F) ** 2)
        h = np.fft.irfft(np.abs(np.fft.rfft(np.hanning(n), 4 * n)) ** 2)
        r = r[:n // 2] / r[0] / (h[:n // 2] / h[0])
        a, b = int(sr / f0 / 1.02), int(sr / f0 * 1.02) + 2
        own.append(r[a:b].max())
        lo, hi = int(sr / 900), int(sr / 60)
        j = lo + int(np.argmax(r[lo:hi]))
        best.append((r[j], sr / j))
    return lines, cents, np.median(own), np.median([b[0] for b in best]), [b[1] for b in best]


def measure(p, tag, what):
    x, sr = sf.read(p + '.wav', always_2d=True)
    if x.shape[1] == 1:
        x = np.repeat(x, 2, 1)
    y = weigh(x, sr)
    peak = db(np.abs(signal.resample_poly(x, 4, 1, axis=0)).max() ** 2)
    if what == 'way':
        step = int(0.5 * sr)
        run = [lufs(y[s:s + step]) for s in range(0, min(len(y), 16 * sr) - step, step)]
        bright = []
        for s in range(0, min(len(y), 16 * sr) - step, step):
            f, q = signal.welch(x[s:s + step].mean(1), sr, nperseg=4096)
            bright.append((f * q).sum() / q.sum())
        print(f'  {tag:9s} each half second, LUFS: ' + ' '.join(f'{v:.0f}' for v in run) + f' | peak {peak:.1f}')
        print(f'  {"":9s} centre of the spectrum, Hz:  ' + ' '.join(f'{v:.0f}' for v in bright))
        return
    a, b = 2 * sr, int(9.5 * sr)
    mono, y = x[a:b].mean(1), y[a:b]
    f, q = signal.welch(x[a:b], sr, nperseg=8192, axis=0)
    q = q.sum(1)
    total = q[(f > 30) & (f < 16000)].sum()
    bands = ' '.join(f'{db(q[(f >= lo) & (f < hi)].sum() / total):6.1f}' for lo, hi in BANDS)
    short = [lufs(y[s:s + sr // 20]) for s in range(0, len(y) - sr // 20, sr // 20)]
    mid = signal.sosfiltfilt(signal.butter(4, [1000, 2500], 'band', fs=sr, output='sos'), mono)
    grain = (mid ** 4).mean() / (mid ** 2).mean() ** 2
    same = np.corrcoef(x[a:b].T)[0, 1]
    print(f'  {tag:9s} {lufs(y):6.1f} LUFS peak {peak:5.1f} | bands {bands} | wavers {np.std(short):.1f} dB, grain {grain:.1f}, ears {same:.2f}', end='')
    if what:
        lines, cents, own, best, where = note(mono, sr, HZ[what])
        print(f' | repeats {own:.2f} (any {best:.2f}, {np.median(where):.0f} Hz) | cents ' + ' '.join(f'{c:+.0f}' for c in cents))
        print(f'  {"":9s} partials over the gaps, dB: ' + ' '.join(f'{v:.0f}' for v in lines))
    else:
        print()
    third = 1000 * 2 ** (np.arange(-14, 12) / 3)
    if tag in ('A2-0', 'A2-1', 'A2-0.5', 'chord-0', 'chord-1'):
        print(f'  {"":9s} thirds from {third[0]:.0f} Hz: ' + ' '.join(f'{db(q[(f >= t / 1.122) & (f < t * 1.122)].sum() / total):.0f}' for t in third))


os.makedirs(OUT, exist_ok=True)
bad = 0
for path in sorted(glob.glob(SRC + '/*.synth')):
    todo = jobs(path)
    with ThreadPoolExecutor(4) as pool:
        done = list(pool.map(render, todo))
    print(f'== {os.path.basename(path)} | bands 40-120-300-900-2500-5000-12000 Hz')
    said = sorted({l for _, _, s in done for l in s})
    for l in said[:6]:
        print('  said:', l)
    for (name, tag, what, _), (p, code, _) in zip(todo, done):
        if code:
            bad += 1
            print(f'  {tag}: exit {code}')
            continue
        measure(p, tag, what)
        x, sr = sf.read(p + '.wav', always_2d=True)
        sf.write(p + '.flac', x, sr, subtype='PCM_16')
        os.remove(p + '.wav')
sys.exit(1 if bad else 0)

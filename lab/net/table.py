"""table.py FOLDER PATINA OUT MINUTES PART PARTS   public singing (vocadito), some notes of each take moved by 20, 50, 100 and 200 cents, up and down in turn:
patina's own engine against the vocoder, on the same target line (patina's), measured with measure.py. The rule for "better" stands there.
Takes in a fixed random order until the time is up; within a take everything is done or nothing counts."""
import json
import re
import subprocess
import sys
import time
from pathlib import Path

import numpy as np
import scipy.signal as sg
import soundfile as sf

sys.path.insert(0, str(Path(__file__).resolve().parent))
import measure as ME
import neural as NN

D, P, OUT, LIMIT = Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3]), float(sys.argv[4]) * 60
T0, SR = time.time(), NN.SR
SHIFTS, TRIPS, SECS, PER_TAKE = (20, 50, 100, 200), (50, 100), 6., 2
W = D / 'work'
W.mkdir(exist_ok=True)
KEYS = ('landing', 'throat', 'air', 'rough', 'shimmer', 'trip', 'seam')


def patina(x, edits, name):
    """patina tune with these edits: sound, notes, curve"""
    sf.write(W / f'{name}-in.wav', x, SR, subtype='FLOAT')
    c = [P, str(W / f'{name}-in.wav')]
    for e in edits:
        c += ['--edit', e]
    if edits:
        c += ['--curve', '--out', str(W / f'{name}.wav')]
    r = subprocess.run(c, capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(r.stderr[-500:])
    notes = [(int(m[1]), float(m[2]), float(m[3])) for m in re.finditer(r'^\s*(\d+)\s+@([\d.]+)s\.\.([\d.]+)s', r.stdout, re.M)]
    curve = []
    if '\nout_s\t' in '\n' + r.stdout:
        for l in r.stdout[r.stdout.index('out_s\t'):].splitlines()[1:]:
            q = l.split('\t')
            if len(q) == 6 and '-' not in (q[3], q[4]):
                curve.append((float(q[1]), float(q[3]), float(q[4])))
    y = None
    if edits:
        y, _ = sf.read(W / f'{name}.wav')
        y = y[:, 0]
        y = np.pad(y, (0, max(0, len(x) - len(y))))[:len(x)]
    return y, notes, np.array(curve)


def lines(curve):
    """ratio and sung pitch as functions of time; no change where nothing is sung"""
    t, cents = curve[:, 0], (curve[:, 2] - curve[:, 1]) * 100
    hz = 440 * 2 ** ((curve[:, 1] - 69) / 12)

    def ratio(q):
        k = np.searchsorted(t, q)
        near = min(abs(t[min(k, len(t) - 1)] - q), abs(t[max(0, k - 1)] - q))
        return 2 ** (np.interp(q, t, cents) / 1200) if near < .021 else 1.
    return ratio, lambda q: float(np.interp(q, t, hz))


takes = sorted((q for q in (D / 'vocadito').rglob('*.wav') if '__MACOSX' not in str(q)), key=lambda q: q.name)
order = np.random.default_rng(1).permutation(len(takes))[int(sys.argv[5])::int(sys.argv[6])]
V = NN.Vocoder(D / 'bigvgan')
low = sg.butter(6, 7000, fs=SR, output='sos')
rows, skipped = [], []
for k in order:
    if time.time() - T0 > LIMIT:
        break
    began = time.time()
    x, sr = sf.read(takes[k])
    assert sr == SR
    x = x if x.ndim == 1 else x[:, 0]
    _, notes, _ = patina(x, [], 'whole')
    good = [q for q in notes if q[2] - q[1] >= .3]
    if len(good) < 4:
        skipped.append(takes[k].name)
        continue
    a = max(0, good[len(good) // 3][1] - .5)                       # a window from the take's first third on
    x = x[int(a * SR):int((a + SECS) * SR)]
    _, notes, _ = patina(x, [], 'part')
    good = [q for q in notes if q[2] - q[1] >= .3 and q[1] > .3 and q[2] < len(x) / SR - .4][::2][:PER_TAKE]
    if not good:
        skipped.append(takes[k].name)
        continue
    mine = []
    try:
        for cents in SHIFTS:
            sign = [1 if (i + k) % 2 else -1 for i in range(len(good))]
            p, _, curve = patina(x, [f'{q[0]} pitch={s * cents:+d}c' for q, s in zip(good, sign)], 'p')
            ratio, f0 = lines(curve)
            b, done = NN.retune(x, ratio, f0, V, context=12)
            h = b.copy()
            for q in done:                                         # only the tone under 7 kHz is new, the air above stays as sung
                i, j = int(q['start'] * SR), int(q['end'] * SR)
                i0, j0 = max(0, i - 2000), min(len(x), j + 2000)
                h[i0:j0] = sg.sosfiltfilt(low, b[i0:j0]) + x[i0:j0] - sg.sosfiltfilt(low, x[i0:j0])
            out = dict(patina=p, vocoder=b, below7k=h)
            if cents == SHIFTS[0]:                                  # the model's own colour: same stretches, no change of pitch
                z = NN.retune(x, lambda q: 1., f0, V, context=12, spans=[(q['start'], q['end']) for q in done])[0]
                out['copy'] = z
            back = dict(out)
            if cents in TRIPS:
                back['patina'] = patina(p, [f'@{q[1] + .02:.2f}s..{q[2] - .02:.2f}s pitch={-s * cents:+d}c' for q, s in zip(good, sign)], 'back')[0]
                back['vocoder'] = NN.retune(b, lambda q: 1 / ratio(q), lambda q: f0(q) * ratio(q), V, context=12)[0]
            sf.write(OUT / f'{takes[k].stem}-{cents}-raw.flac', x, SR, subtype='PCM_24')
            for n, y in out.items():
                sf.write(OUT / f'{takes[k].stem}-{cents}-{n}.flac', np.clip(y, -1, 1), SR, subtype='PCM_24')
                r = ratio if n != 'copy' else (lambda q: 1.)
                for q, s in zip(good, sign):
                    m = ME.note(x, y, back[n], f0, r, q[1], q[2])
                    if m:
                        if n == 'below7k' or (n != 'copy' and cents not in TRIPS):
                            m['trip'] = np.nan
                        mine.append(dict(take=takes[k].stem, cents=s * cents, size=cents, engine=n, start=q[1], end=q[2], **m))
    except Exception as e:
        print('left out:', takes[k].name, repr(e)[:300], flush=True)
        continue
    rows += mine
    (OUT / 'rows.json').write_text(json.dumps(rows))
    print(f'{takes[k].stem}: {len(good)} notes, {time.time() - began:.0f} s; seams {[(q["shift_in"], q["shift_out"], round(q["level"], 1)) for q in done]}', flush=True)
print('no long notes:', skipped)

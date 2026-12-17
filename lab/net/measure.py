"""measure.py   how much a moved note was hurt, against the untouched take. Written before any result was seen; the independent ruler comes later and counts more.

THE RULE, fixed on 17 December before the first run: the vocoder is worth using at a size (20, 50, 100, 200 cents, each judged for itself; set at 04:06, before any result) only if there it is better
than patina's own engine in at least two of throat / roughness / round trip, by more than the spread between takes (paired, two standard errors),
and worse by that much in none of them, nor in landing or seams. Copying through the model without any change ("copy", 0 cents) shows its own colour.
The round trip is only measured at 50 and 100 cents; at 20 and 200 it takes both of the other two."""
import numpy as np

import neural as NN

SR = NN.SR


def follow(x, guess, times, span=1.5):
    """period by normalised cross-correlation within `span` semitones of guess(t); returns Hz and the correlation at the peak"""
    hz, peak = [], []
    for t in times:
        g = guess(t)
        lo, hi = int(SR / (g * 2 ** (span / 12))), int(np.ceil(SR / (g / 2 ** (span / 12))))
        w = int(2.5 * SR / g)
        c = int(t * SR) - (w + hi) // 2
        if c < 0 or c + w + hi + 2 > len(x):
            hz.append(np.nan), peak.append(np.nan)
            continue
        a = x[c:c + w] - x[c:c + w].mean()
        s = []
        for d in range(lo - 1, hi + 2):
            b = x[c + d:c + d + w] - x[c + d:c + d + w].mean()
            s.append(a @ b / np.sqrt((a @ a) * (b @ b) + 1e-20))
        s = np.array(s)
        k = int(np.clip(s.argmax(), 1, len(s) - 2))
        p, q, r = s[k - 1:k + 2]
        z = .5 * (p - r) / (p - 2 * q + r) if p - 2 * q + r else 0.
        hz.append(SR / (lo - 1 + k + np.clip(z, -1, 1))), peak.append(min(.9999, q - .25 * (p - r) * z))
    return np.array(hz), np.array(peak)


def mags(x, times):
    p = np.pad(x, (NN.N, NN.N))
    return [np.abs(np.fft.rfft(p[int(t * SR) + NN.N // 2:int(t * SR) + NN.N // 2 + NN.N] * NN.WIN)) for t in times]


def note(raw, out, back, f0, ratio, a, b):
    """one moved note between a and b seconds (its written edges); `back` is out moved home again by the same engine"""
    core = np.arange(a + .06, b - .06, .01)
    if len(core) < 6:
        return None
    new = lambda t: f0(t) * ratio(t)
    want = np.array([new(t) for t in core])
    hz, tone = follow(out, new, core)
    _, tone0 = follow(raw, f0, core)
    ok = ~np.isnan(hz) & ~np.isnan(tone0)
    if ok.sum() < 6:
        return None
    hnr = lambda q: 10 * np.log10(np.clip(q, .01, .9999) / (1 - np.clip(q, .01, .9999)))
    band = (NN.FREQ > 150) & (NN.FREQ < 5000)
    high = (NN.FREQ > 5000) & (NN.FREQ < 14000)
    M0, M1, M2 = mags(raw, core), mags(out, core), mags(back, core)
    E0 = np.array([NN.db(NN.envelope(m, f0(t))) for m, t in zip(M0, core)])
    E1 = np.array([NN.db(NN.envelope(m, new(t))) for m, t in zip(M1, core)])
    E2 = np.array([NN.db(NN.envelope(m, f0(t))) for m, t in zip(M2, core)])
    d = E1 - E0
    level = d[:, band].mean(1, keepdims=True)
    amp = lambda x: np.array([NN.db(NN.rms(x[int((t - .5 / g) * SR):int((t + .5 / g) * SR)])) for t, g in zip(core, want)])
    wobble = lambda v: np.mean(np.abs(np.diff(v - np.convolve(np.pad(v, 3, 'edge'), np.ones(7) / 7, 'valid'))))
    return dict(landing=float(np.median(np.abs(1200 * np.log2(hz[ok] / want[ok])))),
                throat=float(np.sqrt((d - level)[:, band] ** 2).mean()),
                air=float(np.abs(d[:, high].mean())),
                rough=float(np.mean(hnr(tone0[ok]) - hnr(tone[ok]))),
                shimmer=float(wobble(amp(out)) - wobble(amp(raw))),
                trip=float(np.sqrt((((E2 - E0) - (E2 - E0)[:, band].mean(1, keepdims=True))[:, band] ** 2).mean(1)).mean()),
                seam=max(jump(out, q) - jump(raw, q) for q in (a, b)))


def jump(x, t, reach=.04):
    """the largest step of the short spectrum (6 ms, over 1 kHz) near t against the usual step around it, dB"""
    n, h = 256, 64
    i = int((t - .12) * SR)
    if i < 0 or int((t + .12) * SR) + n > len(x):
        return 0.
    s = np.array([NN.db(np.abs(np.fft.rfft(x[q:q + n] * np.hanning(n))[6:90]) + 1e-5) for q in range(i, int((t + .12) * SR), h)])
    step = np.sqrt((np.diff(s, axis=0) ** 2).mean(1))
    at = (np.arange(len(step)) + 1) * h / SR - .12 + n / 2 / SR
    return float(20 * np.log10(step[np.abs(at) < reach].max() / np.median(step)))

"""Slow enough to count: the sounds that need an exact phase.

A quarter note is 55 Hz / 32. A chord of 4 : 6 : 7 : 9 (A E G B) starts at 220 Hz for the 4 and sinks seven octaves;
at the bottom its 4 is four strokes a bar. All voices share one phase, so they meet on the bar.
In the groove the kick is every 32nd cycle of the sub: when the bass falls, the kick walks slower.
Beats: 0 a blow on D, 8 the blow on A that sinks, 28 the landing, 60 the last blow.
"""
import numpy as np
import soundfile as sf
from scipy.signal import butter, sosfilt

SR = 48000
BEAT = 32 / 55
BAR = 4 * BEAT
FALL, LAND, LAST, END = 8, 28, 60, 72
N = int((END * BEAT) * SR)
T = np.arange(N) / SR
at = lambda beat: beat * BEAT
rng = np.random.default_rng(7)
CHORDS = [(4, (6, 7, 9)), (3.5, (6, 7, 9)), (3, (6, 7, 9)), (8 / 3, (16 / 3, 6, 8))]      # A, G, E, D: kick, then the three metals, per bar


def band(x, lo, hi):
    return sosfilt(butter(2, [lo, hi], "band", fs=SR, output="sos"), x)


def metal(f0, ratios, taus, gains, noise, lo, hi, ntau, length, drop=0.0):
    t = np.arange(int(length * SR)) / SR
    y = np.zeros(len(t))
    for r, tau, g in zip(ratios, taus, gains):
        f = f0 * r * rng.uniform(0.998, 1.002)
        ph = f * t + f * drop * 0.012 * (1 - np.exp(-t / 0.012))
        y += g * rng.uniform(0.75, 1.2) * np.sin(2 * np.pi * ph) * np.exp(-t / tau)
    y += noise * band(rng.normal(size=len(t)), lo, hi) * np.exp(-t / ntau)
    y *= np.clip(t / 0.0004, 0, 1) * np.clip((t[-1] - t) / 0.01, 0, 1)
    return y / np.abs(y).max()


SHORT = [0.08, 0.16, 0.3, 0.55, 1.0]
KINDS = {
    0: dict(f0=110, ratios=[1, 2, 2.76, 5.4], taus=[.10, .06, .05, .03], gains=[1, .5, .35, .2], noise=.25, lo=300, hi=3000, ntau=.004, length=.5, drop=2.0),
    1: dict(f0=165, ratios=[1, 1.503, 2.76, 4.2, 5.4, 8.93], taus=[.17, .13, .10, .07, .05, .03], gains=[1, .45, .6, .3, .35, .2], noise=.35, lo=500, hi=5000, ntau=.005, length=.8, drop=0.6),
    2: dict(f0=770, ratios=[1, 1.47, 2.09, 2.76, 3.9, 5.4], taus=[.12, .08, .07, .05, .04, .03], gains=[1, .6, .5, .5, .3, .25], noise=.3, lo=2000, hi=9000, ntau=.004, length=.6),
    3: dict(f0=1980, ratios=[1, 1.34, 1.79, 2.41, 3.27, 4.1], taus=[.05, .04, .045, .035, .03, .025], gains=[.5, .5, .7, .8, .7, .5], noise=.8, lo=5000, hi=15000, ntau=.014, length=.3),
}
GRAINS = {k: [[metal(**{**d, "taus": [q * s for q in d["taus"]], "length": max(.05, d["length"] * s)}) for _ in range(5)] for s in SHORT] for k, d in KINDS.items()}
PAN = {0: 0.0, 1: -0.35, 2: 0.45, 3: -0.12}
LOUD = {0: .55, 1: .50, 2: .30, 3: .22}


def put(buf, t, y, g, pan):
    i = int(round(t * SR))
    if i < 0 or i >= len(buf):
        return
    y = y[: len(buf) - i]
    a = (pan + 1) * np.pi / 4
    buf[i:i + len(y), 0] += y * g * np.cos(a) * 2 ** .5
    buf[i:i + len(y), 1] += y * g * np.sin(a) * 2 ** .5


# ---- the sinking: one phase for all, in bars
def sink(curve):
    m = (T >= at(FALL)) & (T < at(LAND))
    x = (T[m] - at(FALL)) / (at(LAND) - at(FALL))
    y = np.clip((x - 0.09) / 0.91, 0, 1) ** curve
    octaves = 7 * (0.5 + 0.5 * np.cos(np.pi * y))
    rate = 2 ** octaves / BAR
    return m, rate, np.cumsum(rate) / SR


goal = round(sink(0.8)[2][-1])
a, b = 0.6, 1.1
for _ in range(50):                                   # the curve that lands with a whole number of bars counted
    c = (a + b) / 2
    a, b = (c, b) if sink(c)[2][-1] < goal else (a, c)
m, rate, phase = sink(c)
print(f"curve {c:.4f}, cycles {phase[-1]:.4f}, goal {goal}")
tm = T[m]
chord, strokes = np.zeros((N, 2)), np.zeros((N, 2))
for k, n in enumerate((4, 6, 7, 9)):
    f, p = n * rate, n * phase
    dull = np.interp(np.log2(f), np.log2([14, 60, 110, 200, 500]), [.05, .10, .35, 1.6, 3.0])
    level = np.interp(np.log2(f), np.log2([13, 40, 90, 500]), [0, .75, 1.0, .8])
    y = np.zeros(len(p))
    for h in range(1, 61):
        w = np.exp(-(h - 1) * dull) / h ** .8 * np.clip((7000 - h * f) / 3000, 0, 1)
        y += w * np.sin(2 * np.pi * h * p)
    s = tm - at(FALL)
    y *= level * np.clip(s / .003, 0, 1) * (.45 + .55 * np.exp(-s / 1.1)) * (1.0, .8, .6, .5)[k]
    q = (0, -.5, .5, .15)[k] * np.clip(s / 3, 0, 1)
    ang = (q + 1) * np.pi / 4
    chord[m, 0] += .16 * y * np.cos(ang) * 2 ** .5
    chord[m, 1] += .16 * y * np.sin(ang) * 2 ** .5
    for j in range(1, int(p[-1] + 1e-6)):
        i = int(np.searchsorted(p, j))
        r = f[min(i, len(f) - 1)]
        g = np.interp(np.log2(r), np.log2([1.7, 16, 60]), [1, 1, 0]) * min(1, 6 / r) ** .5
        if g <= 0:
            continue
        size = max([z for z, q_ in enumerate(SHORT) if KINDS[k]["taus"][0] * q_ <= 1.3 / r] or [0])
        put(strokes, tm[0] + i / SR, GRAINS[k][size][rng.integers(5)], LOUD[k] * g * rng.uniform(.85, 1), PAN[k])


# ---- the groove: every blow starts all counts, the high ones die first
def groove(name, times=1, dying=(4.0, 2.6, 1.6), again=0.0):
    out = strokes.copy()
    for c_ in range(4):
        t0 = at(LAND + 8 * c_)
        for k, n in enumerate(CHORDS[c_][1], 1):
            n = n * times
            accents = {1: (1, .6, .75), 2: (1, .62), 3: (1, .5, .6)}[k]
            for j in range(int(np.ceil(2 * n - 1e-9))):
                s = 4 * j / n
                g = np.exp(-s / dying[k - 1]) + (again * np.exp(-(s - 4) / (dying[k - 1] * .5)) if s >= 4 - 1e-9 else 0)
                g *= accents[j % len(accents)] * LOUD[k]
                if g > .004:
                    put(out, t0 + s * BEAT, GRAINS[k][-1][rng.integers(5)], g, PAN[k] * (1 if j % 2 else .7))
    sf.write(f"{name}.wav", out.astype(np.float32), SR, subtype="FLOAT")
    print(name, "peak", round(float(np.abs(out).max()), 3))


groove("metal-a")
groove("metal-b", times=2, dying=(2.4, 1.6, 1.1), again=.6)
groove("metal-c", dying=(6.0, 3.0, 1.2), again=.55)

# ---- kick and sub are one oscillator: 32 cycles of the bass from kick to kick
low = np.zeros(N)
kicks = []
for c_ in range(4):
    n = CHORDS[c_][0]
    i0, i1 = int(round(at(LAND + 8 * c_) * SR)), int(round(at(LAND + 8 * c_ + 8) * SR))
    s = np.arange(i1 - i0) / SR
    count = s / BAR * n
    since = (count % 1) * BAR / n
    y = np.sin(2 * np.pi * (32 * count + 5 * (1 - np.exp(-since / .021))))
    env = .50 + .50 * np.exp(-since / .13)
    env *= np.clip(since / .0015, 0, 1) * np.clip((BAR / n - since) / .012, 0, 1)
    env *= np.clip((i1 - i0 - np.arange(i1 - i0)) / (.006 * SR), 0, 1)
    low[i0:i1] = np.tanh(1.7 * y * env) / np.tanh(1.7)
    kicks += [i0 / SR + j * BAR / n for j in range(int(np.ceil(2 * n - 1e-9)))]
for t in kicks:
    i = int(round(t * SR))
    z = np.arange(int(.02 * SR)) / SR
    low[i:i + len(z)] += .22 * band(rng.normal(size=len(z)), 1500, 7000) * np.exp(-z / .0025)
# the last strokes of the sinking already have a body
f4, p4 = 4 * rate, 4 * phase
for j in range(1, int(p4[-1] + 1e-6)):
    i = int(np.searchsorted(p4, j))
    r = f4[min(i, len(f4) - 1)]
    if r < 9:
        z = np.arange(int(.35 * SR)) / SR
        y = np.sin(2 * np.pi * (55 * z + 4 * (1 - np.exp(-z / .02)))) * np.exp(-z / min(.11, .5 / r)) * np.clip(z / .001, 0, 1)
        g = .75 * np.interp(np.log2(r), np.log2([1.7, 9]), [1, .15])
        i += int(tm[0] * SR)
        low[i:i + len(z)] += g * y[: max(0, min(len(z), int(at(LAND) * SR) - i))].copy() if i + len(z) <= at(LAND) * SR else 0
sf.write("low.wav", (.6 * np.stack([low, low], 1)).astype(np.float32), SR, subtype="FLOAT")

# ---- the backbeat: a sheet of steel, once a bar
snare = np.zeros((N, 2))
for q in range(8):
    z = np.arange(int(.6 * SR)) / SR
    y = sum(g * np.sin(2 * np.pi * (f * z + f * .004 * (1 - np.exp(-z / .01)))) * np.exp(-z / tau) for f, g, tau in ((220, .9, .09), (331, .5, .08), (607, .35, .10), (926, .3, .12), (1391, .25, .10), (2333, .2, .08)))
    for side in (0, 1):
        h = band(rng.normal(size=len(z)), 1400, 12000) * (np.exp(-z / .075) + .25 * np.exp(-z / .2))
        w = (y * .5 + .75 * h) * np.clip(z / .0005, 0, 1) * np.clip((z[-1] - z) / .02, 0, 1)
        i = int(round(at(LAND + 4 * q + 2) * SR))
        snare[i:i + len(w), side] += .5 * np.tanh(1.5 * w)
sf.write("steel.wav", snare.astype(np.float32), SR, subtype="FLOAT")

# ---- the blows: the chord as a bell, over a low hum
bell = np.zeros((N, 2))


def blow(beat, bass, tones, loud, hum, skip=False, long=1.0):
    z = np.arange(int(min(7.0, END * BEAT - at(beat)) * SR)) / SR
    for side in (0, 1):
        y = np.zeros(len(z))
        for j, f in enumerate(tones):
            for o_, g in ((1, 1.0), (2, .35), (3, .12)):
                if skip and o_ == 1:
                    continue
                split = (.23 + .11 * j) * (1 if side else -1)
                y += .16 * g * (.9 ** j) * np.sin(2 * np.pi * (f * o_ + split) * z) * np.exp(-z / (long * 2.3 / (o_ * (1 + .12 * j))))
        for r, g, tau in ((10.3, .10, .9), (13.7, .09, .6), (18.9, .08, .45), (25.3, .06, .3), (33.1, .05, .2), (44.7, .04, .12)):
            y += g * np.sin(2 * np.pi * 110 * r * (1 + .0007 * side) * z + r) * np.exp(-z / tau)
        y += .25 * band(rng.normal(size=len(z)), 700, 6000) * np.exp(-z / .006)
        y += hum * np.sin(2 * np.pi * bass * z) * np.exp(-z / 1.5) * np.clip(z / .004, 0, 1)
        y *= loud * np.clip(z / .0006, 0, 1) * np.clip((z[-1] - z) / .3, 0, 1)
        i = int(round(at(beat) * SR))
        bell[i:i + len(y), side] += y[: N - i]


A = 55.0
blow(0, A * 2 / 3, [A * 8 / 3, A * 4, A * 6], .8, .5)
blow(FALL, A, [A * 4, A * 6, A * 7, A * 9], .9, .55, skip=True)
for c_, (bass, tones) in enumerate(((A, (4, 6, 7, 9)), (A * 7 / 8, (3.5, 6, 7, 9)), (A * 3 / 4, (3, 6, 7, 9)), (A * 2 / 3, (8 / 3, 4, 6, 8)))):
    blow(LAND + 8 * c_, bass, [A * q for q in tones], .75, 0)
blow(LAST, A, [A * 4, A * 6, A * 7, A * 9], 1.0, .9, long=1.2)
sf.write("bell.wav", bell.astype(np.float32), SR, subtype="FLOAT")
sf.write("sinking.wav", chord.astype(np.float32), SR, subtype="FLOAT")
for n_, x_ in (("low", low), ("steel", snare), ("bell", bell), ("sinking", chord)):
    print(n_, "peak", round(float(np.abs(x_).max()), 3))

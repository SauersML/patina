"""Made-up singers whose ideal is known: the same throat, breath and
unevenness sung directly at another pitch."""
import numpy as np
from numba import njit
from scipy.signal import resample_poly

SR = 44100
OV = 8

VOWELS = {
    "a": [730, 1090, 2440, 3400, 4500], "o": [500, 850, 2500, 3300, 4300],
    "e": [480, 1900, 2550, 3500, 4600], "i": [300, 2250, 3000, 3600, 4700],
    "u": [330, 800, 2300, 3200, 4300], "A": [850, 1250, 2850, 3900, 4900],
}


def tract(vowel):
    f = list(VOWELS[vowel]) + [5500 + 1000 * k for k in range(15)]
    b = [60 + 0.035 * x if x < 5000 else 150 + 0.05 * x for x in f]
    return np.array(f, float), np.array(b, float)


@njit(cache=True)
def sing(n, sr, f0, amp, form, band, which, oq, tilt, breath, jit, shim, rasp,
         rnd, noise):
    """n oversampled samples; f0, amp sampled per sample; form[v], band[v]
    the vowels, `which` a slow line between vowel 0 and 1."""
    y = np.zeros(n)
    nf = form.shape[1]
    z1 = np.zeros(nf)
    z2 = np.zeros(nf)
    a1 = np.zeros(nf)
    a2 = np.zeros(nf)
    g = np.zeros(nf)
    marks = []
    t = 0.0
    cyc = 0
    period = sr / f0[0]
    level = 1.0
    tl = 0.0
    lp = np.exp(-2 * np.pi * tilt / sr)
    for i in range(n):
        if i % 64 == 0:
            w = which[i]
            for k in range(nf):
                fc = form[0, k] * (1 - w) + form[1, k] * w
                bw = band[0, k] * (1 - w) + band[1, k] * w
                r = np.exp(-np.pi * bw / sr)
                a1[k] = 2 * r * np.cos(2 * np.pi * fc / sr)
                a2[k] = -r * r
                g[k] = 1 - a1[k] - a2[k]
        t += 1.0
        if t >= period:
            t -= period
            cyc += 1
            q = cyc % 4096
            period = sr / f0[i]
            level = 1.0 + shim * rnd[q, 0]
            period *= 1.0 + jit * rnd[q, 1]
            if rasp > 0:
                s = 1.0 if cyc % 2 == 0 else -1.0
                level *= 1.0 + s * rasp
                period *= 1.0 + s * 0.12 * rasp
        te = oq * period
        flow = 0.0
        if t < te:
            u = t / te
            dg = (2 * u - 3 * u * u) * 6.75
            if t + 1.0 >= te:
                marks.append(i)
            open_ = 6.75 * u * u * (1 - u)
        else:
            dg = 0.0
            open_ = 0.0
        # as loud at every pitch: the closing slope is per second
        tl = lp * tl + (1 - lp) * dg * level
        flow = tl + breath * noise[i] * (0.35 + 0.65 * open_)
        v = flow * amp[i]
        for k in range(nf):
            o = g[k] * v + a1[k] * z1[k] + a2[k] * z2[k]
            z2[k] = z1[k]
            z1[k] = o
            v = o
        y[i] = v
    return y, np.array(marks)


SINGERS = {
    # name: f0, oq, tilt, breath, jitter, shimmer, rasp, vowels
    "low": (110, 0.55, 3500, 0.010, 0.002, 0.02, 0.0, "oa"),
    "tenor": (185, 0.60, 3000, 0.015, 0.002, 0.02, 0.0, "ea"),
    "alto": (270, 0.60, 3000, 0.015, 0.002, 0.02, 0.0, "ou"),
    "high": (520, 0.65, 2500, 0.015, 0.002, 0.02, 0.0, "aA"),
    "breathy": (220, 0.80, 1200, 0.120, 0.004, 0.03, 0.0, "ae"),
    "raspy": (150, 0.55, 3500, 0.060, 0.008, 0.06, 0.16, "ao"),
}


def line(name, secs=3.2):
    """The sung pitch in cents round the singer's middle, with drift and
    vibrato, and the loudness: three notes with an s and a t between."""
    n = int(secs * SR * OV)
    t = np.arange(n) / (SR * OV)
    drift = 25 * np.sin(2 * np.pi * 0.45 * t + 1) + 12 * np.sin(2 * np.pi * 1.3 * t)
    vib = 35 * np.sin(2 * np.pi * 5.5 * t) * np.clip((t % 1.1 - 0.4) / 0.2, 0, 1)
    step = np.where(t < 1.1, 0, np.where(t < 2.2, 200, -100)).astype(float)
    k = int(0.05 * SR * OV)
    step = np.convolve(np.pad(step, k, "edge"), np.hanning(k) / np.hanning(k).sum(), "same")[k:-k]
    amp = np.ones(n)

    def gate(a, b, r=0.012):
        return np.clip(np.maximum((a - t) / r + 0.0, (t - b) / r), 0, 1)
    amp *= gate(1.02, 1.14) * gate(2.12, 2.24)
    amp *= np.clip((t - 0.05) / 0.03, 0, 1) * np.clip((secs - 0.1 - t) / 0.08, 0, 1)
    return t, drift + vib + step, amp


def voice(name, move, seed=1, secs=3.2):
    """The singer at its own pitch moved by `move(t)` cents. Returns the
    sound, the closures (seconds), f0 per 1/SR and the loudness."""
    f, oq, tilt, breath, jit, shim, rasp, vow = SINGERS[name]
    t, cents, amp = line(name, secs)
    f0 = f * 2 ** ((cents + move(t)) / 1200)
    rng = np.random.default_rng(seed)
    n = len(t)
    noise = rng.standard_normal(n) * np.sqrt(OV)
    rnd = np.clip(rng.standard_normal((4096, 2)), -2.5, 2.5)
    fa, ba = tract(vow[0])
    fb, bb = tract(vow[1])
    which = 0.5 - 0.5 * np.cos(np.pi * np.clip((t % 1.1) / 0.9, 0, 1))
    y, marks = sing(n, float(SR * OV), f0, amp, np.stack([fa, fb]), np.stack([ba, bb]),
                    which, oq, float(tilt), breath, jit, shim, rasp, rnd, noise)
    y = resample_poly(y, 1, OV)
    # as bright as real singing: about -50 dB at 10 kHz
    Y = np.fft.rfft(y)
    Y *= 1 + (np.fft.rfftfreq(len(y), 1 / SR) / 3000) ** 2
    y = np.fft.irfft(Y, len(y))
    # the consonants stand where they stand, whatever the pitch
    crng = np.random.default_rng(99)
    m = len(y)
    s = crng.standard_normal(m)
    S = np.fft.rfft(s)
    fr = np.fft.rfftfreq(m, 1 / SR)
    S *= np.exp(-0.5 * ((fr - 6500) / 1800) ** 2) + 0.05
    s = np.fft.irfft(S, m)
    s /= np.sqrt(np.mean(s ** 2))
    tt = np.arange(m) / SR
    e = np.clip((tt - 1.03) / 0.015, 0, 1) * np.clip((1.13 - tt) / 0.015, 0, 1)
    b = np.where(tt > 2.2, np.exp(-(tt - 2.2) / 0.006), 0)
    level = np.sqrt(np.mean(y ** 2))
    y = y / level * 0.1 + 0.04 * s * e + 0.15 * s * b
    return y, marks / (SR * OV), f0[::OV][:m], amp[::OV][:m]

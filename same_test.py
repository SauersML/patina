"""The Rust tests' own chords through the Python prototype: is the Rust worse, or is the test too strict?"""
import numpy as np
from operate import *
from bench import dist
R = 44100.0; M = (1 << 64) - 1; TAU = 2 * np.pi; LEN = int(3 * R)
def string(n, level, seed, length=LEN):
    out = np.zeros(length); t = np.arange(length - n.on) / R
    for h in range(1, 40):
        f = n.law(h)
        if f > 8000: break
        r = [(seed * 1000 + h) * 0x9E3779B97F4A7C15 & M]
        def dice():
            r[0] = ((r[0] ^ (r[0] >> 29)) * 0xBF58476D1CE4E5B9) & M
            return (r[0] >> 11) / (1 << 53)
        size = level / h * (0.3 + 0.7 * dice()); phase = TAU * dice(); t60 = (3 + 2 * dice()) / (1 + 0.1 * h)
        out[n.on:] += size * np.exp(-6.9 * t / t60) * np.cos(TAU * f * t + phase)
    return out
def voice(key, on): return Note(int(on * R), LEN, 440 * 2 ** ((key - 69) / 12), 6e-5)
apart = lambda a, b: 10 * np.log10((np.sum((a - b) ** 2) + 1e-30) / (np.sum(a ** 2) + 1e-30))
def case(keys, k, cents, gain):
    notes = [voice(m, 0.1 + 0.012 * i) for i, m in enumerate(keys)]
    parts = [string(n, 0.1, i + 1) for i, n in enumerate(notes)]; x = sum(parts)
    moved = voice(keys[k], 0.1 + 0.012 * k); moved.f0 *= 2 ** (cents / 1200)
    new = string(moved, 0.1 * gain, k + 1); want = x - parts[k] + new
    fit = operate(x[:, None], notes); y = edit(fit, {k: (cents, gain)})[:, 0]
    alone = operate(parts[k][:, None], [notes[k]]); best = x - parts[k] + edit(alone, {0: (cents, gain)})[:, 0]
    return x, want, y, best, fit, parts, notes
if __name__ == "__main__":
    for name, a in (("minor", ([52, 56, 59], 1, -100., 1.)), ("mute", ([50, 57, 62, 66], 3, 0., 0.))):
        x, want, y, best, fit, parts, notes = case(*a); e = y - want
        print(name, "before %.1f  python %.1f  best %.1f dB;  as heard: before %.1f after %.1f best %.1f" % (apart(want, x), apart(want, y), apart(want, best), dist(x, want), dist(y, want), dist(best, want)))
        est, _ = split(fit, len(x)); print("  SI-SDR", [round(si_sdr(q, p), 1) for q, p in zip(est, parts)])
        P = np.abs(np.fft.rfft(e)) ** 2; W = np.sum(np.abs(np.fft.rfft(want)) ** 2); df = R / LEN; f0 = notes[a[1]].f0
        for lo in range(0, 3000, 100):
            v = P[int(lo / df):int((lo + 100) / df)].sum() / W
            if v > 0.003: print("   %4d-%4d Hz  %.1f dB" % (lo, lo + 100, 10 * np.log10(v)), " mine:", [(h, round(notes[a[1]].law(h))) for h in range(1, 15) if lo <= notes[a[1]].law(h) < lo + 100], "others:", [(j, h, round(q.law(h))) for j, q in enumerate(notes) if j != a[1] for h in range(1, 15) if lo <= q.law(h) < lo + 100])
        ms = np.sum(e[:int(.1 * R) + 2000] ** 2) / np.sum(e ** 2); print("   share of the error in the first 45 ms: %.2f" % ms)

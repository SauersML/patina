"""The effects of a numpy/scipy vocal chain: EQ, de-esser, two compressors, drive, crushed copy, rooms, ping-pong echo"""
import numpy as np
from scipy.signal import butter, sosfiltfilt, sosfilt, resample_poly, fftconvolve
from scipy.ndimage import uniform_filter1d, gaussian_filter1d, maximum_filter1d, minimum_filter1d
SR = 48000; BPM = 140; BT = 60 / BPM
KW = ([1.53512485958697, -2.69169618940638, 1.19839281085285], [1, -1.69065929318241, .73248077421585]), ([1, -2, 1], [1, -1.99004745483398, .99007225036621])
db = lambda x: 20 * np.log10(np.maximum(np.abs(x), 1e-9))
un = lambda d: 10 ** (np.asarray(d, float) / 20)
hz = lambda m: 440 * 2 ** ((np.asarray(m, float) - 69) / 12)
S = lambda b: int(round(b * BT * SR))
def sos(x, f, k, o=2, zero=False): q = butter(o, f, k, fs=SR, output='sos'); return (sosfiltfilt if zero else sosfilt)(q, x, axis=0)
hp = lambda x, f, o=2, z=False: sos(x, f, 'high', o, z)
lp = lambda x, f, o=2, z=False: sos(x, f, 'low', o, z)
bp = lambda x, a, b, o=2, z=False: sos(x, [a, b], 'band', o, z)
def rms(x, sec): return np.sqrt(np.maximum(uniform_filter1d(np.square(x), max(1, int(sec * SR)), mode='constant'), 0) + 1e-14)
def drive(x, g): return resample_poly(np.tanh(g * resample_poly(x, 4, 1, axis=0)), 1, 4, axis=0)[:len(x)] / np.tanh(g)
def curve(x, pts, taps=8191):
    """linear phase EQ through (Hz, dB) points on a log axis"""
    f = np.fft.rfftfreq(taps - 1, 1 / SR); p = sorted(pts); g = un(np.interp(np.log(np.maximum(f, 5)), np.log([a for a, _ in p]), [b for _, b in p])); h = np.roll(np.fft.irfft(g), taps // 2)[:taps - 1] * np.hanning(taps - 1)
    if x.ndim == 1: return fftconvolve(x, h)[taps // 2:taps // 2 + len(x)]
    return np.stack([fftconvolve(x[:, c], h)[taps // 2:taps // 2 + len(x)] for c in range(x.shape[1])], 1)
def bell(*b):
    """points for curve() from bells (Hz, dB, octaves) and shelves ('hi' or 'lo', Hz, dB)"""
    f = np.geomspace(15, 24000, 240); g = np.zeros(240)
    for q in b:
        if q[0] == 'hi': g += q[2] / (1 + np.exp(-np.log2(f / q[1]) * 5))
        elif q[0] == 'lo': g += q[2] / (1 + np.exp(np.log2(f / q[1]) * 5))
        else: g += q[1] * np.exp(-.5 * (np.log2(f / q[0]) / (q[2] / 2)) ** 2)
    return list(zip(f, g))
def kweight(x):
    from scipy.signal import lfilter
    for b, a in KW: x = lfilter(b, a, x, axis=0)
    return x
def lufs(x): k = kweight(x if x.ndim > 1 else np.stack([x, x], 1)); return -.691 + 10 * np.log10(np.square(k).mean(0).sum() + 1e-12)
def fades(x, a=.004, b=.012): x = np.array(x, float); a = min(len(x) // 2, int(a * SR)); b = min(len(x) // 2, int(b * SR)); r = lambda n: .5 - .5 * np.cos(np.pi * np.arange(n) / max(1, n)); x[:a] = (x[:a].T * r(a)).T; x[len(x) - b:] = (x[len(x) - b:].T * r(b)[::-1]).T; return x
def comp(x, thr, ratio, att, rel, knee=6., look=.002, key=None, peak=True):
    """feed-forward compressor at 1 ms steps; returns the gain curve"""
    k = np.abs(x if key is None else key); k = k.max(1) if k.ndim > 1 else k; h = SR // 1000; m = len(k) // h + 1; k = np.pad(k, (0, m * h - len(k))).reshape(m, h); L = db(k.max(1) if peak else np.sqrt(np.square(k).mean(1)) * 1.414); o = L - thr
    g = np.where(o < -knee / 2, 0, np.where(o > knee / 2, o, (o + knee / 2) ** 2 / (2 * knee))) * (1 - 1 / ratio); a, r = np.exp(-1 / (att * 1000)), np.exp(-1 / (rel * 1000)); y = np.empty(m); c = 0.
    for i, v in enumerate(g): c = v + (c - v) * (a if v > c else r); y[i] = c
    return un(-np.interp(np.arange(len(x)), np.arange(m) * h + h / 2 - look * SR, y))
def plosive(y):
    lo = lp(y, 130, 2, True); r = rms(lo, .03); m = np.percentile(rms(bp(y, 200, 2000, 2, True), .03), 80); g = np.minimum(1, .28 * m / (r + 1e-9)); return y - lo * (1 - uniform_filter1d(g, 700))
def deess(y, thr, lo=4800, most=11):
    """only the band above lo is turned down, and only while it is louder than the voice band by more than thr allows"""
    hi = hp(y, lo, 4, True); a = db(rms(bp(y, 5000, 10500, 2, True), .005)); b = db(maximum_filter1d(rms(bp(y, 300, 4000, 2, True), .03), int(.16 * SR))); g = np.clip(a - b - thr, 0, most) * .85; g = uniform_filter1d(maximum_filter1d(g, int(.006 * SR)), int(.006 * SR)); return y - hi * (1 - un(-g)), float((g > 1).mean())
def resonances(y, most=5., lo=2300, hi=9500):
    """cuts narrow peaks that stand still above their surroundings, frame by frame"""
    w = 2048; h = 512; W = np.hanning(w + 1)[:-1]; z = np.pad(y, (w, w)); F = np.fft.rfft(np.lib.stride_tricks.sliding_window_view(z, w)[::h] * W, axis=1); f = np.fft.rfftfreq(w, 1 / SR); P = np.abs(F) ** 2 + 1e-12; P = gaussian_filter1d(P, 6, axis=0); lf = np.log2(np.maximum(f, 20)); gr = np.arange(np.log2(1200), np.log2(16000), 1 / 24); Q = np.stack([np.interp(gr, lf, r) for r in 10 * np.log10(P)]); a = gaussian_filter1d(Q, 2.6, axis=1); b = gaussian_filter1d(Q, 13, axis=1); c = np.clip((a - b - 2.5) * .8, 0, most); c *= ((gr > np.log2(lo)) & (gr < np.log2(hi)))[None]; G = un(-np.stack([np.interp(lf, gr, r, 0, 0) for r in c])); R = np.fft.irfft(F * G, axis=1) * W; o = np.zeros(len(z) + w)
    for i in range(len(R)): o[i * h:i * h + w] += R[i]
    return (o / 1.5)[w:w + len(y)]
def room_ir(T, pre, lo, hi, seed, dark=.45, dense=.0):
    n = int(T * SR); t = np.arange(n) / SR; r = np.random.default_rng(seed); z = r.normal(size=(n, 2)); a = lp(z, 1500) * np.exp(-6.9 * t / T)[:, None]; b = (hp(lp(z, 5500), 1500)) * np.exp(-6.9 * t / (T * (1 - dark * .5)))[:, None]; c = hp(z, 5500) * np.exp(-6.9 * t / (T * (1 - dark)))[:, None]; ir = lp(hp(a + b + .7 * c, lo), hi); at = np.minimum(1, t / .004 + .15)[:, None]; ir = np.concatenate([np.zeros((int(pre * SR), 2)), ir * at]); return ir / np.sqrt((ir ** 2).sum(0))
def conv(x, ir): x = x if x.ndim > 1 else np.stack([x, x], 1); return np.stack([fftconvolve(x[:, c], ir[:, c])[:len(x)] for c in (0, 1)], 1)
def pingpong(x, beats, fb, n, lo=350, hi=4200):
    x = x if x.ndim > 1 else np.stack([x, x], 1); y = np.zeros_like(x); z = x.mean(1); d = S(beats)
    for i in range(1, n + 1):
        z = lp(hp(z, lo, 1), hi, 1); m = len(x) - d * i
        if m > 0: g = fb ** (i - 1); p = .85 if i % 2 else -.85; y[d * i:, 0] += z[:m] * g * np.sqrt((1 - p) / 2); y[d * i:, 1] += z[:m] * g * np.sqrt((1 + p) / 2)
    return y

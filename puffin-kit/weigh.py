"""weigh.py NAME PHRASE.wav KEYS.wav MARKS.json OUT.json: one patch, measured. numpy + scipy; rim.py is glass-gnome's."""
import json, sys
import numpy as np
from scipy import signal
from scipy.io import wavfile
import rim
name, phrase, keys, marks, out = sys.argv[1:6]
def read(p):
    sr, x = wavfile.read(p)
    x = x.astype(float) if x.dtype.kind == "f" else x / float(2 ** (8 * x.dtype.itemsize - 1))
    return sr, x if x.ndim == 2 else np.stack([x, x], 1)
db = lambda v: float(10 * np.log10(max(v, 1e-12)))
def kweight(x, sr):
    def shelf(f0, g, q):
        a = 10 ** (g / 40); w = 2 * np.pi * f0 / sr; al = np.sin(w) / (2 * q); c = np.cos(w); s = 2 * np.sqrt(a) * al
        b = [a * ((a + 1) + (a - 1) * c + s), -2 * a * ((a - 1) + (a + 1) * c), a * ((a + 1) + (a - 1) * c - s)]
        d = [(a + 1) - (a - 1) * c + s, 2 * ((a - 1) - (a + 1) * c), (a + 1) - (a - 1) * c - s]
        return np.array(b) / d[0], np.array(d) / d[0]
    b, a = shelf(1681.97, 3.99984, .7071752); x = signal.lfilter(b, a, x, axis=0)
    w = 2 * np.pi * 38.135 / sr; al = np.sin(w) / (2 * .5003270); c = np.cos(w)
    return signal.lfilter(np.array([(1 + c) / 2, -(1 + c), (1 + c) / 2]) / (1 + al), np.array([1 + al, -2 * c, 1 - al]) / (1 + al), x, axis=0)
def loudness(x, sr):
    e = (kweight(x, sr) ** 2).sum(1); c = np.r_[0, np.cumsum(e)]
    def win(s, hop=.1):
        n = int(s * sr); i = np.arange(0, max(1, len(e) - n), int(hop * sr)); return (c[i + n] - c[i]) / n if len(e) > n else np.array([e.mean()])
    m = win(.4); L = -.691 + 10 * np.log10(np.maximum(m, 1e-12)); k = L > -70
    if not k.any(): return -99.0, -99.0
    k &= L > -.691 + 10 * np.log10(m[k].mean()) - 10
    return float(-.691 + 10 * np.log10(m[k].mean())), float(L.max())
M = json.load(open(marks))[name]; r = {"name": name, "keys": M["keys"]}
sr, x = read(phrase)
r["lufs"], r["momentary"] = loudness(x, sr)
r["peak"] = float(20 * np.log10(np.abs(signal.resample_poly(x, 4, 1, axis=0)).max() + 1e-12))
mid, side = x.mean(1), (x[:, 0] - x[:, 1]) / 2
r["side"] = db((side ** 2).mean() / max((mid ** 2).mean(), 1e-12)); r["finite"] = bool(np.isfinite(x).all()); r["seconds"] = len(x) / sr
f, P = signal.welch(x.T, sr, nperseg=1 << 14); P = P.sum(0)
r["bands"] = {n: db(P[(f >= a) & (f < b)].sum() / P.sum()) for n, a, b in (("sub", 20, 60), ("low", 60, 200), ("lowmid", 200, 600), ("mid", 600, 2000), ("high", 2000, 6000), ("air", 6000, 16000))}
sr, k = read(keys); a = float(M["set"].get("attack", .003)); r["notes"] = []
hf = lambda f0: signal.butter(4, min(max(5000, 8 * f0), 14000), "high", fs=sr, output="sos")
for n, t, hold, v in M["marks"]:
    q = rim.note(k, sr, n, t, hold, a, M["gap"]); q["v"] = v
    # a click: the loudest 2 ms of treble round the start and round the letting go, against the note's own peak
    f0 = 440 * 2 ** ((n - 69) / 12); seg = k[max(0, int((t - .05) * sr)):int((t + hold + M["gap"]) * sr)]
    h = (signal.sosfilt(hf(f0), seg, axis=0) ** 2).sum(1); w = np.convolve(h, np.ones(96) / 96, "same"); pk = max((seg ** 2).sum(1).max() / 2, 1e-12)
    off = int((hold + .05) * sr); q["click_off"] = db(w[off - 240:off + 960].max() / pk) - db(np.median(w[off - 4800:off - 480]) / pk); q["click_off_at"] = db(w[off - 240:off + 960].max() / pk)
    ff, pp = rim.power(k[int(t * sr):int((t + min(hold, 1.2)) * sr)], sr); sp = rim.specific(ff, pp); q["shape"] = [round(float(v), 2) for v in sp[::4] / max(sp.sum(), 1e-9) * 1000]      # loudness by ear band
    b = k[int(t * sr):int((t + hold) * sr)]; q["lean"] = db((b[:, 0] ** 2).sum()) - db((b[:, 1] ** 2).sum())      # dB to the left
    q["click_on_at"] = db(w[:int(.06 * sr)].max() / pk)
    r["notes"].append(q)
json.dump(r, open(out, "w"))

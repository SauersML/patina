"""rim.py WAV NAME MARKS.json OUT.json: one row per note. numpy + scipy.
Loudness: ISO 226:2003 contours as ear weight (at 60 phon), ERB-wide excitation, exponent 0.3; full scale sine = 97 dB SPL,
so a patch at -20 LUFS sits near 75 to 80 dB. A 1 kHz tone reads its own level in phon. Sharpness after von Bismarck (1974)."""
import json, sys
import numpy as np
from scipy import signal
from scipy.io import wavfile
F = np.array([20,25,31.5,40,50,63,80,100,125,160,200,250,315,400,500,630,800,1000,1250,1600,2000,2500,3150,4000,5000,6300,8000,10000,12500])
AF = np.array([.532,.506,.480,.455,.432,.409,.387,.367,.349,.330,.315,.301,.288,.276,.267,.259,.253,.250,.246,.244,.243,.243,.243,.242,.242,.245,.254,.271,.301])
LU = np.array([-31.6,-27.2,-23,-19.1,-15.9,-13,-10.3,-8.1,-6.2,-4.5,-3.1,-2,-1.1,-.4,0,.3,.5,0,-2.7,-4.1,-1,1.7,2.5,1.2,-2.1,-7.1,-11.2,-10.7,-3.1])
TF = np.array([78.5,68.7,59.5,51.1,44,37.5,31.5,26.5,22.1,17.9,14.4,11.4,8.6,6.2,4.4,3,2.2,2.4,3.5,1.7,-1.3,-4.2,-6,-5.4,-1.5,6,12.6,13.9,12.3])
def contour(phon):
    a = 4.47e-3 * (10 ** (.025 * phon) - 1.15) + (.4 * 10 ** ((TF + LU) / 10 - 9)) ** AF
    return 10 / AF * np.log10(a) - LU + 94
WEIGHT = lambda f: np.interp(np.log(np.maximum(f, 20)), np.log(np.r_[F, 16000, 20000]), np.r_[60 - contour(60), -25, -60])
def erbn(f): return 21.4 * np.log10(1 + .00437 * f)
EC = np.arange(1.5, 41, .25)
FC = (10 ** (EC / 21.4) - 1) / .00437
BARK = 13 * np.arctan(.00076 * FC) + 3.5 * np.arctan((FC / 7500) ** 2)
def excite(f, p):                                              # roex(p) filters, both sides 4 f / ERB
    erb = 24.7 * (.00437 * FC + 1)
    keep = p > p.max() * 1e-10
    f, p = f[keep], p[keep]
    g = np.abs(f[None] - FC[:, None]) / FC[:, None] * (4 * FC / erb)[:, None]
    return ((1 + g) * np.exp(-g)) @ p
def specific(f, p):                                            # p: mean square per bin, full scale sine = 0.5
    w = p * 10 ** ((WEIGHT(f) + 100) / 10)
    q = max(1, len(f) // 40000)
    return np.maximum(excite(f, w), 1e-9) ** .3
_one = None
def loud(f, p):
    global _one
    if _one is None:
        k = np.array([1000.0]); _one = specific(k, np.array([.5 * 10 ** (-37 / 10)])).sum() / 4       # 60 phon is 4 sone
        s = specific(k, np.array([.5 * 10 ** (-37 / 10)])); loud.sharp = (s * bismarck() * BARK).sum() / s.sum()
    n = specific(f, p); sone = n.sum() / _one
    return 40 + 10 * np.log2(max(sone, 1e-3)), (n * bismarck() * BARK).sum() / n.sum() / loud.sharp
def bismarck(): return np.where(BARK < 15.8, 1.0, .15 * np.exp(.42 * (BARK - 15.8)) + .85)
def db(x): return 10 * np.log10(np.maximum(x, 1e-20))
def power(x, sr, n=None):
    w = signal.windows.blackmanharris(len(x)); n = n or max(len(x), 1 << 16)
    return np.fft.rfftfreq(n, 1 / sr), sum(np.abs(np.fft.rfft(c * w, n)) ** 2 for c in x.T) / (w ** 2).sum() * 2 / n
def rms_env(m, n):
    c = np.cumsum(np.r_[0.0, m]); lo = np.maximum(np.arange(len(m)) - n // 2, 0); hi = np.minimum(np.arange(len(m)) + n - n // 2, len(m))
    return (c[hi] - c[lo]) / (hi - lo)
def note(x, sr, midi, t, hold, attack, gap):
    f0 = 440 * 2 ** ((midi - 69) / 12)
    a = max(0, int((t - .12) * sr)); s = x[a:int((t + hold) * sr)]
    if len(s) < sr // 4 or np.abs(s).max() < 1e-6: return {"midi": midi, "silent": True}
    e = rms_env((s ** 2).sum(1), int(sr * max(2 / f0, .002))); pk = e.max()
    on = int(np.argmax(e > pk * 1e-3)); rise = e[on:]
    r = {"midi": midi, "attack": float((np.argmax(rise > .81 * pk) - np.argmax(rise > .01 * pk)) / sr * 1000)}
    s = s[on:]; b0 = int(min(max(.03, 2.5 * attack), .5 * hold) * sr); body = s[b0:b0 + int(1.2 * sr)]
    # loudest 200 ms, ear weighted
    e2 = rms_env((s ** 2).sum(1), int(.2 * sr)); k = int(np.argmax(e2)); L = s[max(0, k - int(.1 * sr)):][:int(.2 * sr)]
    f, p = power(L, sr); r["phon"], r["sharp"] = map(float, loud(f, p)); r["rms"] = float(db((L ** 2).sum(1).mean()))
    f, p = power(body, sr, 1 << 18); res = 4 * sr / len(body)
    # partials of f0 (and of f0/2: subs and lower octaves), the pitch, what is neither
    band = np.abs(f - f0) < max(res, .03 * f0); near = band & (p > p[band].max() * 1e-2)
    lines = np.flatnonzero(band & (np.abs(f - f0) < max(res, .06 * f0)) & (p > p[band].max() * 1e-2) & (p >= np.r_[p[1:], 0]) & (p >= np.r_[0, p[:-1]]))
    r["wide_hz"] = float(f[lines[-1]] - f[lines[0]]) if len(lines) else 0.0      # outermost lines within 20 dB of the strongest
    ff = (f[near] * p[near]).sum() / p[near].sum(); r["cents"] = float(1200 * np.log2(ff / f0))
    own = [h for h in range(1, int(20000 / f0) + 1)]
    lev = [float(db(p[np.abs(f - h * ff) < max(res * 1.2, .02 * h * f0)].sum() * f[1] / f[1])) for h in own[:16]]
    r["partials"] = [round(v - max(lev), 1) for v in lev]; r["fund"] = lev[0]
    inside = np.zeros(len(f), bool)
    for h in range(1, int(40000 / f0) + 1):                    # half-integers too: a sub or an octave below is music
        c = h * ff / 2; inside |= np.abs(f - c) < max(res * 1.2, .012 * c)
    use = (f > 30) & (f < 20000); r["rest"] = float(db(p[use & ~inside].sum() / p[use].sum())) if (use & ~inside).any() else None
    r["under"] = float(db(p[(f > 30) & (f < .45 * f0)].sum() / p[use].sum())); r["cent"] = float((f[use] * np.sqrt(p[use])).sum() / np.sqrt(p[use]).sum())
    pl, _ = loud(f[use & ~inside], p[use & ~inside]) if (use & ~inside).any() else (0, 0); r["rest_phon"] = float(pl)
    # beating of the band round the fundamental: rate and depth (dB, peak to peak of the slow envelope)
    n = int(sr / f0 * 6) | 1; w = np.hanning(n); tt = np.arange(len(body)) / sr
    z = [signal.fftconvolve(c * np.exp(-2j * np.pi * ff * tt), w / w.sum(), "valid") for c in body.T]
    A = db(sum(np.abs(c) ** 2 for c in z))[::max(1, sr // 2000)]
    if len(A) > 200:
        A = signal.detrend(A); r["beat_db"] = float(np.percentile(A, 97) - np.percentile(A, 3))
        lin = 10 ** (A / 20); lin -= lin.mean(); S = np.abs(np.fft.rfft(lin * np.hanning(len(lin)), 1 << 15)) ** 2
        fr = np.fft.rfftfreq(1 << 15, max(1, sr // 2000) / sr); g = (fr > 1.2) & (fr < 200)
        r["beat_hz"] = float((fr[g] * S[g]).sum() / S[g].sum())
    # after the key is let go: ms until 20 dB down
    off = x[int((t + hold - .03) * sr):int((t + hold + gap) * sr)]; er = db(rms_env((off ** 2).sum(1), int(.02 * sr))); er -= er[int(.015 * sr)]
    down = np.flatnonzero(er < -20); r["release"] = float(down[0] / sr * 1000 - 30) if len(down) else None
    # decay, thump under the note at the start, brightness in the first 20 ms against later
    ed = db(rms_env((s ** 2).sum(1), int(.03 * sr))); k = int(np.argmax(ed)); l = ed[k:] - ed[k]
    i, j = np.argmax(l < -3), np.argmax(l < -18)
    r["t60"] = float(-60 / np.polyfit(np.arange(i, j) / sr, l[i:j], 1)[0]) if j > i + 50 else None
    sos = signal.butter(4, .5 * f0, fs=sr, output="sos"); lowp = signal.sosfilt(sos, s[:int(.08 * sr)], axis=0)
    r["thump"] = float(db((lowp ** 2).sum(1).max()) - db(2 * (L ** 2).sum(1).mean()))
    c = [power(s[i:j], sr) for i, j in ((0, int(.02 * sr)), (int(.1 * sr), int(.3 * sr)))]
    r["cent_t"] = [float((f[u] * np.sqrt(p[u])).sum() / np.sqrt(p[u]).sum()) for f, p in c for u in [(f > 30) & (f < 20000)]]
    return r
if __name__ == "__main__":
    wav, name, marks, out = sys.argv[1:5]
    sr, x = wavfile.read(wav); x = x.astype(float) if x.dtype.kind == "f" else x / float(2 ** (8 * x.dtype.itemsize - 1))
    x = x if x.ndim == 2 else np.stack([x, x], 1); m = json.load(open(marks))[name]
    json.dump({"name": name, "kind": m["kind"], "set": m["set"], "sr": sr,
               "notes": [note(x, sr, n, t, h, float(m["set"].get("attack", .003)), m["gap"]) for n, t, h in m["marks"]]}, open(out, "w"))

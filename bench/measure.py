"""How far a moved voice is from the same singer singing it there."""
import numpy as np
from scipy.signal import butter, sosfiltfilt

SR = 44100
BANDS = [(80, 1000), (1000, 4000), (4000, 10000)]


def frames(f0, amp, hop=0.01, clear=0.045):
    """Places in the held voice, clear of the consonants."""
    ok = amp >= 0.999
    k = int(clear * SR)
    c = np.concatenate([[0], np.cumsum(~ok)])
    n = len(amp)
    return np.array([i for i in range(k, n - k, int(hop * SR)) if c[i + k] == c[i - k]])


def harmonics(y, f0, at, top=5000, cycles=5):
    N = 8192
    out = []
    for i in at:
        f = f0[i]
        h = int(cycles * SR / f / 2)
        s = y[max(0, i - h):i + h + 1]
        X = np.abs(np.fft.rfft(s * np.hanning(len(s)), N))
        k = np.arange(1, int(top / f) + 1)
        L = np.max([np.interp((k + d) * f * N / SR, np.arange(len(X)), X)
                    for d in np.linspace(-0.12, 0.12, 7)], axis=0)
        out.append(20 * np.log10(L + 1e-9))
    return out


def level_error(a, b, floor=50):
    d = []
    for u, v in zip(a, b):
        w = v > v.max() - floor
        d.append(np.mean(np.abs(u - v)[w]))
    return float(np.mean(d))


def periodic(y, f0, at):
    """How like the next cycle (and the one after it) every place is, in
    three bands, in dB: like over unlike."""
    out = []
    for lo, hi in BANDS:
        z = sosfiltfilt(butter(4, [lo, hi], "band", fs=SR, output="sos"), y)
        for lag in (1, 2):
            r = []
            for i in at:
                T = SR / f0[i]
                h = int(1.0 * T)
                best = -1
                a = z[i - h:i + h]
                for L in range(int(lag * T) - 3, int(lag * T) + 5):
                    if i + h + L >= len(z):
                        continue
                    b = z[i - h + L:i + h + L]
                    best = max(best, 2 * np.dot(a, b) / (np.dot(a, a) + np.dot(b, b) + 1e-12))
                r.append(best)
            r = np.clip(np.array(r), 0.001, 0.99999)
            out.append(10 * np.log10(r / (1 - r)))
    return out


def ears(y, win=0.008, hop=0.002):
    """Log level in 24 bands every 2 ms."""
    n = int(win * SR)
    h = int(hop * SR)
    w = np.hanning(n)
    m = (len(y) - n) // h
    idx = np.arange(n)[None] + h * np.arange(m)[:, None]
    P = np.abs(np.fft.rfft(y[idx] * w, 1024)) ** 2
    f = np.fft.rfftfreq(1024, 1 / SR)
    e = 21.4 * np.log10(1 + 0.00437 * f)
    c = np.linspace(e[2], 21.4 * np.log10(1 + 0.00437 * 14000), 24)
    B = np.maximum(0, 1 - np.abs(e[None] - c[:, None]) / (c[1] - c[0]))
    return 10 * np.log10(P @ B.T + 1e-9)


def smooth(E, n):
    k = np.hanning(n + 2)[1:-1]
    k /= k.sum()
    return np.apply_along_axis(lambda c: np.convolve(np.pad(c, n // 2, "edge"), k, "valid"), 0, E)[:len(E)]


def compare(y, truth, f0, amp):
    n = min(len(y), len(truth))
    y, truth = y[:n], truth[:n]
    at = frames(f0[:n], amp[:n])
    r = {"levels": level_error(harmonics(y, f0, at), harmonics(truth, f0, at))}
    a, b = periodic(y, f0, at), periodic(truth, f0, at)
    for j, nm in enumerate(["low1", "low2", "mid1", "mid2", "air1", "air2"]):
        r[nm] = float(np.mean(a[j]) - np.mean(b[j]))
    # the most uneven places: the lowest 2 % of the likeness below 4 kHz
    r["worst"] = float(np.percentile(a[2], 2) - np.percentile(b[2], 2))
    A, B = ears(y), ears(truth)
    m = min(len(A), len(B))
    A, B = A[:m], B[:m]
    s, t = smooth(A, 21), smooth(B, 21)
    fr = np.arange(m) * int(0.002 * SR) + int(0.004 * SR)
    c = np.clip(fr, 0, n - 1)
    held = amp[c] >= 0.999
    edge = ~held & (np.maximum(s, t).max(1) > -40)
    r["colour"] = float(np.mean(np.abs(s - t)[held]))
    r["edges"] = float(np.mean(np.abs(s - t)[edge]))
    # flutter within 40 ms, loudness of each band about its slow line
    r["flutter"] = float(np.mean(np.std((A - s)[held], 0) - np.std((B - t)[held], 0)))
    r["air_level"] = float(np.mean((s - t)[held][:, 17:]))
    return r

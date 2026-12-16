"""The golden ears: numbers for what ears complain about. numpy + scipy.

whole(x)            a mix: loudness, peaks, clipping, holes, width, spectrum
hit(x, t0, t1)      one struck sound: attack, transient, brightness over time,
                    decay per octave, pitch drop, ringing modes
note(x, t0, d, f0)  one pitched note: tuning, inharmonicity, partial decays,
                    what is not a partial (noise, aliasing), vibrato, roughness
repeats(x, times)   the machine-gun test: how much equal hits differ

Everything runs at 48 kHz on float arrays of shape (frames, 2). The same code
measures patina and the reference recordings, so the two compare.
"""
import numpy as np
from scipy import signal
from scipy.io import wavfile

SR = 48000
OCTAVES = [63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]
BANDS = [("sub", 20, 60), ("low", 60, 250), ("lomid", 250, 1000),
         ("mid", 1000, 4000), ("high", 4000, 10000), ("air", 10000, 20000)]


def db(power):
    return 10 * np.log10(np.maximum(power, 1e-20))


def load(path):
    rate, x = wavfile.read(path)
    if x.dtype.kind == "i":
        x = x / float(2 ** (8 * x.dtype.itemsize - 1))
    x = np.asarray(x, float)
    x = np.stack([x, x], 1) if x.ndim == 1 else np.repeat(x, 2, 1)[:, :2] if x.shape[1] == 1 else x[:, :2]
    if rate != SR:
        g = np.gcd(rate, SR)
        x = signal.resample_poly(x, SR // g, rate // g, axis=0)
    return x


# ---- loudness (ITU-R BS.1770-4) -------------------------------------------

def k_weight(x):
    x = signal.lfilter([1.53512485958697, -2.69169618940638, 1.19839281085285],
                       [1, -1.69065929318241, 0.73248077421585], x, axis=0)
    return signal.lfilter([1, -2, 1], [1, -1.99004745483398, 0.99007225036621], x, axis=0)


def loudness(x):
    """(integrated, loudest 400 ms) in LUFS; short sounds are padded."""
    if len(x) < 2 * SR // 5:
        x = np.pad(x, ((0, 2 * SR // 5 - len(x)), (0, 0)))
    e = np.cumsum(np.vstack([np.zeros(2), k_weight(x) ** 2]), axis=0)
    at = np.arange(0, len(x) - 2 * SR // 5 + 1, SR // 10)
    p = (e[at + 2 * SR // 5] - e[at]).sum(1) / (2 * SR // 5)
    level = -0.691 + db(p)
    kept = level > -70
    if not kept.any():
        return -120.0, float(level.max())
    kept &= level > -0.691 + db(p[kept].mean()) - 10
    return float(-0.691 + db(p[kept].mean())), float(level.max())


# ---- a whole mix ----------------------------------------------------------

def whole(x):
    bad = int((~np.isfinite(x)).sum())
    x = np.nan_to_num(x, posinf=0, neginf=0)
    a = np.abs(x).max(1)
    peak = a.max() if len(a) else 0.0
    if peak < 1e-6:
        return {"bad": bad, "peak": -120.0, "lufs": -120.0, "secs": len(x) / SR, "silent": True}
    integrated, momentary = loudness(x)
    true = max(np.abs(signal.resample_poly(x[i:i + 10 * SR], 4, 1, axis=0)).max()
               for i in range(0, len(x), 10 * SR))
    # flat tops: three or more equal samples near the peak
    flat = 0
    for c in x.T:
        same = (np.abs(np.diff(c)) < 1e-7) & (np.abs(c[1:]) > 0.7 * peak)
        flat += int((same[1:] & same[:-1] & ~np.r_[False, same[:-2]]).sum())
    hop = SR // 20
    rms = np.sqrt((x[:len(x) // hop * hop] ** 2).sum(1).reshape(-1, hop).mean(1) / 2)
    loud = rms > peak * 1e-3
    quiet = np.flatnonzero(np.diff(np.r_[1, (rms > 1e-4).astype(int), 1]))
    holes = [(s * hop / SR, (e - s) * hop / SR) for s, e in zip(quiet[::2], quiet[1::2])]
    f, p = signal.welch(x, SR, nperseg=8192, axis=0)
    p = p.sum(1)
    mid, side = x.sum(1) / 2, (x[:, 0] - x[:, 1]) / 2
    total = p[(f >= 20) & (f < 20000)].sum()
    return {
        "bad": bad, "secs": len(x) / SR, "lufs": integrated, "momentary": momentary,
        "peak": float(db(peak ** 2)), "true": float(db(true ** 2)),
        "crest": float(db(peak ** 2) - db((rms[loud] ** 2).mean())),
        "over": int((a >= 0.9999).sum()), "flat": flat, "dc": float(np.abs(x.mean(0)).max()),
        "hole": max(holes, key=lambda h: h[1], default=(0.0, 0.0)),
        "width": float(db((side ** 2).mean()) - db((mid ** 2).mean())),
        "bands": [float(db(p[(f >= lo) & (f < hi)].sum() / total)) for _, lo, hi in BANDS],
    }


# ---- pieces ---------------------------------------------------------------

def envelope(m, ms):
    n = max(1, int(SR * ms / 1000))
    c = np.cumsum(np.r_[0.0, m ** 2])
    lo, hi = np.maximum(np.arange(len(m)) - n // 2, 0), np.minimum(np.arange(len(m)) + n - n // 2, len(m))
    return np.sqrt((c[hi] - c[lo]) / (hi - lo))


def both(seg, ms):
    """Envelope of a stereo sound from the energy of both sides. Added as waves, the sides of a
    piano cancel on single partials (pluck-pixie found it)."""
    return np.sqrt(np.mean([envelope(c, ms) ** 2 for c in seg.T], 0))


def spectrum(seg, w, n):
    """Power spectrum, the mean of the sides' own."""
    return np.mean([np.abs(np.fft.rfft(c * w, n)) ** 2 for c in seg.T], 0)


def centroid(m, a, b):
    """Magnitude-weighted mean frequency of m (one side, or both) between a and b seconds, Hz."""
    s = m[int(a * SR):int(b * SR)]
    if len(s) < 64 or np.abs(s).max() < 1e-6:
        return np.nan
    s = s if s.ndim == 2 else s[:, None]
    X = np.sqrt(spectrum(s, np.hanning(len(s)), max(4096, len(s))))
    f = np.linspace(0, SR / 2, len(X))
    use = (f > 20) & (f < 20000)
    return float((f[use] * X[use]).sum() / X[use].sum())


def t60(level, start_db=-3.0, span=25.0):
    """Seconds per 60 dB from a falling level in dB, one value a sample:
    a line through start_db .. start_db - span under the peak."""
    k = int(np.argmax(level))
    l = level[k:] - level[k]
    a = np.argmax(l < start_db)
    b = np.argmax(l < start_db - span)
    if a == 0 or b <= a + 8:
        return np.nan
    t = np.arange(a, b, max(1, (b - a) // 2000))
    s = -60 / np.polyfit(t / SR, l[t], 1)[0]
    return float(s) if 0 < s < 60 else np.nan


def quiet_start(sos, m, lead=()):
    """zero-phase filter for a sound that is cut at its first loud sample. Without anything in front,
    sosfiltfilt mirrors the sound at the cut, and that step reads as bass (tom-cat found it); with
    silence in front the cut itself is a step and reads as treble under a kick. So the sound's own
    beginning, `lead`, goes in front, and silence before that."""
    lead = np.asarray(lead)[-(SR // 5):]
    return signal.sosfiltfilt(sos, np.r_[np.zeros(SR // 5 - len(lead)), lead, m])[SR // 5:]


def octave(m, centre, lead=()):
    hi = min(centre * 2 ** 0.5, SR / 2 * 0.95)
    return quiet_start(signal.butter(4, [centre / 2 ** 0.5, hi], "band", fs=SR, output="sos"), m, lead)


def decays(m, lead=()):
    """T60 per octave: backward-integrated energy, cut where the sound ends
    or meets its own noise floor. nan where the band falls less than 28 dB,
    or is 45 dB under the strongest band from the start."""
    out = []
    ys = [octave(m, c, lead) for c in OCTAVES]
    early = [(y[:SR // 10] ** 2).sum() for y in ys]
    for c, y, p in zip(OCTAVES, ys, early):
        if p < max(early) * 10 ** -4.5:
            out.append(np.nan)
            continue
        e = envelope(y, 5 + 1000 / c) ** 2
        floor = np.median(e[-len(e) // 10:])
        live = np.flatnonzero(e > max(4 * floor, e.max() * 1e-6))
        end = live[-1] + 1 if len(live) else len(e)
        s = np.cumsum((y[:end] ** 2)[::-1])[::-1]
        out.append(t60(db(s)))
    return out


def start_of(m, under=35.0):
    a = np.abs(m)
    return int(np.argmax(a > a.max() * 10 ** (-under / 20)))


def modes(m, a, b, count=6, lo=30):
    """The strongest spectral lines between a and b seconds: [(Hz, dB)]."""
    s = m[int(a * SR):int(b * SR)]
    if len(s) < 256:
        return []
    n = 1 << 17
    X = db(np.abs(np.fft.rfft(s * np.hanning(len(s)), n)) ** 2)
    k0 = int(lo * n / SR)
    X[:k0] = -200
    wide = max(3, int(1.5 * n / len(s)))
    top, _ = signal.find_peaks(X, distance=wide, prominence=6)
    top = sorted(top, key=lambda k: -X[k])[:count]
    return [(float(k * SR / n), float(X[k] - X[top[0]])) for k in top if X[k] > X[top[0]] - 60]


def hiss(m, a=0.01, b=0.2):
    """The noise in a hit without its ringing lines: (Hz where it is strongest, dB of the
    8 kHz octave over the 1 kHz octave). Third octaves, each as wide as its median bin is loud:
    a line is a few bins and does not move the median. Let b end with the sound: after it there is
    only the file's own floor, and that has a colour too."""
    s = m[int(a * SR):int(b * SR)]
    if len(s) < 960:
        return [np.nan, np.nan]
    n = max(len(s), 4096)
    X = np.abs(np.fft.rfft(s * np.hanning(len(s)), n)) ** 2
    f = np.arange(len(X)) * SR / n
    mid = 1000 * 2 ** (np.arange(-3, 13) / 3)                          # 500 Hz to 16 kHz
    p = np.array([np.median(X[(f >= c / 2 ** (1 / 6)) & (f < c * 2 ** (1 / 6))]) * c for c in mid])
    sm = np.convolve(np.r_[p[0], p, p[-1]], [0.25, 0.5, 0.25], "valid")
    return [float(mid[np.argmax(sm)]), float(db(p[11:14].sum()) - db(p[2:5].sum()))]


# ---- one struck sound -----------------------------------------------------

def hit(x, t0, t1):
    seg = x[max(0, int((t0 - 0.004) * SR)):int(t1 * SR)]
    m = seg.mean(1)
    if len(m) < 512 or np.abs(m).max() < 1e-5:
        return None
    o = start_of(m)
    lead, m, seg = m[:o], m[o:], seg[o:]
    e = envelope(np.r_[np.zeros(SR // 200), m], 1.0)[SR // 200 - 24:]   # from half a window before it
    k = int(np.argmax(e))
    rise = e[:k + 1]
    slow = db(envelope(m, 20) ** 2)
    slow -= slow.max()
    last = lambda d: float(np.flatnonzero(slow > -d)[-1] / SR * 1000)
    kw = k_weight(np.stack([m, m], 1))[:, 0] ** 2
    part = lambda a, b: db(kw[int(a * SR):int(b * SR)].mean() if len(kw) > a * SR + 8 else 0)
    low = quiet_start(signal.butter(4, 400, fs=SR, output="sos"), m, lead)
    ph = np.unwrap(np.angle(signal.hilbert(low)))
    pitch = []
    for t in (0.004, 0.010, 0.020, 0.040, 0.080, 0.160):
        a, b = int(max(0, t - 0.003 - t / 8) * SR), int((t + 0.003 + t / 8) * SR)
        pitch.append(float((ph[b] - ph[a]) / (b - a) * SR / 2 / np.pi) if b < len(ph) else np.nan)
    mid, side = m, (seg[:, 0] - seg[:, 1]) / 2
    return {
        "lufs": loudness(seg)[1], "peak": float(db(np.abs(seg).max() ** 2)),
        "attack": float((np.argmax(rise >= 0.9 * e[k]) - np.argmax(rise >= 0.1 * e[k])) / SR * 1000),
        "top": max(0, k - 24) / SR * 1000,
        "punch": float(part(0, 0.03) - part(0.05, 0.2)),
        "bright": [centroid(m, a, b) for a, b in ((0, .005), (.01, .03), (.05, .1), (.2, .4))],
        "t20": last(20), "t40": last(40),
        "decay": decays(m, lead), "pitch": pitch, "modes": modes(m, 0.03, 0.35), "hiss": hiss(m, b=min(0.2, last(40) / 1000)),
        "width": float(db((side ** 2).mean()) - db((mid ** 2).mean())),
        "bands": [float(b - max(bb)) for bb in [[db((octave(m[:SR // 4], c, lead) ** 2).mean()) for c in OCTAVES]] for b in bb],
    }


def fall(m, d=40):
    """ms until a sound is d dB down for good, in 20 ms steps of loudness."""
    e = db(envelope(m, 20) ** 2)
    return float(np.flatnonzero(e > e.max() - d)[-1] / SR * 1000)


def repeats(x, times, length=0.1):
    """Equal strikes, compared: spread of level (dB) and of brightness (%),
    and in three bands how much of a hit is not in the hit before it (dB:
    -100 is a copy, a machine gun; near 0 nothing is shared but the level)."""
    n = int(length * SR)
    m = x.mean(1)
    cuts = []
    for t in times:
        a = max(0, int((t - 0.004) * SR))
        s = m[a:a + n + SR // 20]
        if len(s) < n + SR // 20 or np.abs(s).max() < 1e-5:
            continue
        cuts.append(s)
    if len(cuts) < 3:
        return None
    bands = []
    for lo, hi in ((None, 300), (300, 3000), (3000, None)):
        sos = signal.butter(3, hi or lo, "low" if lo is None else "high", fs=SR, output="sos") if None in (lo, hi) \
            else signal.butter(3, [lo, hi], "band", fs=SR, output="sos")
        y = [signal.sosfilt(sos, c) for c in cuts]
        rest = []
        for a, b in zip(y, y[1:]):
            aa, pad = a[:n], np.r_[np.zeros(144), b]                  # +-3 ms
            c = signal.correlate(pad, aa, "valid", "fft")[:289]
            e = np.cumsum(np.r_[0.0, pad ** 2])
            lag = int(np.argmax(c * np.abs(c) / np.maximum(e[n:n + 289] - e[:289], 1e-20)))
            bb = pad[lag:lag + n]
            g = (aa @ bb) / max(aa @ aa, 1e-20)
            rest.append(db(((bb - g * aa) ** 2).sum() / max((bb ** 2).sum(), 1e-20)))
        bands.append(float(np.median(rest)))
    level = [db((c[:n] ** 2).mean()) for c in cuts]
    bright = [centroid(c, 0, length) for c in cuts]
    noise, gap = [], min(np.diff(times)) - 0.02                # one hit's noise is luck, the mean of all is steadier
    for t in times:
        s = m[max(0, int((t - 0.004) * SR)):int((t + gap) * SR)]
        if len(s) and np.abs(s).max() > 1e-5:
            s = s[start_of(s):]
            noise.append(hiss(s, b=min(0.2, fall(s) / 1000))[1])
    noise = [v for v in noise if np.isfinite(v)] or [np.nan]
    return {"level_sd": float(np.std(level)), "bright_sd": float(100 * np.std(bright) / np.mean(bright)), "new": bands, "hiss": [float(np.mean(noise)), float(np.std(noise))]}


# ---- one pitched note -----------------------------------------------------

def f0_near(seg, guess, cents=80):
    """The fundamental near `guess`: the peak of a harmonic product over the
    first partials, refined on the strongest of them."""
    n = 1 << 18
    s = seg[:n]
    X = np.sqrt(spectrum(s, np.hanning(len(s)), n))
    c = guess * 2 ** (np.linspace(-cents, cents, 4 * cents + 1) / 1200)
    score = np.zeros(len(c))
    for k in range(1, 7):
        if guess * k < SR * 0.45:
            score += np.sqrt(np.interp(c * k, np.arange(len(X)) * SR / n, X)) / k ** 0.5
    return float(c[np.argmax(score)])


def note(x, t0, held, guess, struck=True):
    seg = x[max(0, int((t0 - 0.004) * SR)):int((t0 + held) * SR)]
    if len(seg) < SR // 5 or np.abs(seg).max() < 1e-5:
        return None
    seg = seg[start_of(np.abs(seg).max(1)):]
    m = seg[:, int(np.argmax((seg ** 2).sum(0)))]              # the louder side, for what needs a wave: vibrato, roughness
    n = int(SR * max(3.0, 1000 / guess) / 1000)
    e = both(np.r_[np.zeros((n, 2)), seg], 1000 * n / SR)[n - n // 2:]
    # struck: 10 to 90 % of the peak. Bowed or blown, which may swell for seconds:
    # 10 to 50 % (-6 dB) of the level the note settles at
    full = e.max() if struck else np.median(e[int(0.3 * SR):SR]) if len(e) > SR // 2 else e.max()
    reach = 0.9 if struck else 0.5
    body = seg[int(0.05 * SR) if struck else int(0.3 * SR):][:int(1.2 * SR)]
    if len(body) < SR // 8:
        body = seg
    f0 = f0_near(body, guess)
    n = 1 << 18
    w = signal.windows.blackmanharris(len(body))
    X = spectrum(body, w, n)
    f = np.arange(len(X)) * SR / n
    res = 4 * SR / len(body)                       # half the window's main lobe
    B, base, found = 0.0, f0, []
    for h in range(1, 41):
        want = h * base * np.sqrt(1 + B * h * h)
        if want > 0.42 * SR:
            break
        near = np.abs(f - want) < max(res * 0.6, min(0.02 * want, 0.4 * f0))
        i = np.flatnonzero(near)
        j = i[np.argmax(X[i])]
        ring = (np.abs(f - want) < 0.5 * f0) & (np.abs(f - f[j]) > res)
        if X[j] > 30 * np.median(X[ring]) and X[j] > 1e-9 * X.max():
            found.append((h, float(f[j]), float(db(X[j]))))
        if struck and len(found) >= 4:             # (f/h)^2 = base^2 (1 + B h^2)
            hh = np.array([p[0] for p in found], float)
            y = np.array([(p[1] / p[0]) ** 2 for p in found])
            s, c = np.polyfit(hh ** 2, y, 1)
            B, base = max(0.0, s / c), np.sqrt(max(c, 1e-9))
    top = max((p[2] for p in found), default=0.0)
    # everything that is not a partial, between 1.5 f0 and 20 kHz
    inside = np.zeros(len(f), bool)
    for h in range(1, int(20000 / f0) + 1):
        want = h * base * np.sqrt(1 + B * h * h)
        inside |= np.abs(f - want) < max(res * 1.2, 0.012 * want)
    use = (f > 1.5 * f0) & (f < 20000)
    rest = float(db(X[use & ~inside].sum() / X[(f > 0.5 * f0) & (f < 20000)].sum())) if (use & ~inside).any() else np.nan
    t = np.arange(len(m)) / SR
    ring = []
    for h, fh, _ in found[:10]:                    # each partial on its own
        size = min(len(m) // 2 * 2 - 1, int(3 * SR / f0) | 1)
        y = sum(np.abs(signal.fftconvolve(c * np.exp(-2j * np.pi * fh * t), np.hanning(size) / np.hanning(size).sum(), "same")) ** 2
                for c in seg.T)
        ring.append(t60(db(y), -2, 20) if struck else np.nan)
    vib = (np.nan, np.nan)
    if not struck and found and len(m) > SR:
        h, fh, _ = max(found[:6], key=lambda p: p[2])
        z = signal.fftconvolve(m * np.exp(-2j * np.pi * fh * t), np.hanning(2048) / 1024, "same")[int(.4 * SR):min(len(m) - SR // 4, 3 * SR):48]
        c = 1200 / np.log(2) * np.diff(np.unwrap(np.angle(z))) * 1000 / 2 / np.pi / fh
        c = signal.detrend(signal.sosfiltfilt(signal.butter(2, 12, fs=1000, output="sos"), c))
        C = np.abs(np.fft.rfft(c * np.hanning(len(c)), 8192))
        fr = np.arange(len(C)) * 1000 / 8192
        band = (fr > 3) & (fr < 9)
        vib = (float(fr[band][np.argmax(C[band])]), float(np.std(c) * 8 ** 0.5))     # width, peak to peak, as the studies count it
    return {
        "lufs": loudness(seg)[1], "f0": f0,
        "cents": float(1200 * np.log2((found[0][1] if found and found[0][0] == 1 else base) / guess)) if found else np.nan, "B": float(B) if struck else np.nan,
        "attack": float((np.argmax(e >= reach * full) - np.argmax(e >= 0.1 * full)) / SR * 1000),
        "bright": [centroid(seg, a, b) for a, b in ((0, .05), (.1, .3), (.5, 1.), (1.5, 2.5))],
        "partials": [(h, round(d - top, 1)) for h, _, d in found[:16]],
        "ring": ring, "decay": t60(db(both(seg, 50) ** 2), -2, 20) if struck else np.nan,
        "rest": rest, "vibrato": vib, "rough": roughness(body[:, int(np.argmax((body ** 2).sum(0)))]),
    }


def roughness(m):
    """Vassilakis (2001) on the 40 strongest lines, amplitudes relative to
    their sum, so it does not follow loudness."""
    s = m[:SR // 2]
    p = modes(s, 0, len(s) / SR, 40, 40)
    if len(p) < 2:
        return 0.0
    f, a = np.array([q[0] for q in p]), 10 ** (np.array([q[1] for q in p]) / 20)
    a = a / a.sum()
    i, j = np.triu_indices(len(f), 1)
    lo, d = np.minimum(f[i], f[j]), np.abs(f[i] - f[j])
    small, both = np.minimum(a[i], a[j]), a[i] + a[j]
    s = 0.24 / (0.0207 * lo + 18.96)
    return float(1000 * ((a[i] * a[j]) ** 0.1 * 0.5 * (2 * small / both) ** 3.11 * both
                         * (np.exp(-3.5 * s * d) - np.exp(-5.75 * s * d))).sum())


def null(a, b):
    """Largest difference under the peak, dB; None when bit-identical."""
    if a.shape == b.shape and np.array_equal(a, b):
        return None
    n = min(len(a), len(b))
    return float(db(np.abs(a[:n] - b[:n]).max() ** 2) - db(max(np.abs(a).max(), np.abs(b).max()) ** 2))

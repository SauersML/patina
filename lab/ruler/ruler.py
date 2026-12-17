"""The ruler for a tuned voice: how much was it hurt, against its own raw take? numpy and scipy only.

    ruler.py RAW.wav TUNED.wav NOTES.json        NOTES: [{"start", "len" (seconds), "pitch" (sung, MIDI), "shift" (asked, cents)}]

Both files hold the same performance; one constant delay between them is found and taken out. A note that was moved in time carries "to", its
new start (and "to_end", else its end goes with the next note if that follows at once, and stays if not). In between time is stretched evenly,
but what is sung up to 120 ms before a note or after its end (at most half the pause) goes along with it: its consonants.
All numbers: 0 = as in the raw take, further from 0 = worse. What they are, and where they come from:

  land      |heard move - asked move| of a note, cents
  line      how much the way inside a note was bent besides the move (spread of tuned minus raw pitch), cents
  follow    share of the move that the throat went along: 0 stays, 1 = chipmunk. Envelopes: CheapTrick (Morise 2015)
  throat    distance of the note's envelope from the raw one, 200 to 5000 Hz, over half an octave each, level taken out, dB
  air       level of 6 to 12 kHz against the rest of the note, dB, signed (minus = duller)
  c_level   consonants and breaths: level against the notes, dB, absolute
  c_place   their place, ms
  c_form    their spectrum over time, 5 ms and octaves, dB
  gap       sound that stands on in the first 150 ms after the voice stops and isn't in the raw take (echo, tail), dB
  jitter    ppq5, %, tuned minus raw;  shimmer  apq5, %, tuned minus raw  (as in Praat's voice report)
  hnr       harmonics to noise, dB, raw minus tuned (plus = rougher);  buzz  the same from 2 to 5.5 kHz, signed (minus = too clean)
  step      fastest 15 ms of the way between two notes, beyond what the sung slide would need, cents
  slide     20 to 80 % time of the way between two notes, |tuned - raw|, ms
  old       the old pitch under the new one: how far it stands over the same place on the other side, dB
  tear      largest loss of regular pulses near a note's edge (doubled or missing pulse), 0 to 1
  click     largest new burst above 3 kHz near a note's edge, dB
  loud      level of a note against the take's median, |tuned - raw|, dB
"""
import json
import struct
import sys

import numpy as np
from scipy import ndimage, signal

HOP = 0.005
MEASURES = "land line follow throat air c_level c_place c_form gap jitter shimmer hnr buzz step slide old tear click loud".split()


# ---------- reading
def read(path):
    """mono float64, rate: 16, 24, 32 bit whole numbers or 32 bit float"""
    b = open(path, "rb").read()
    i, fmt = 12, None
    while i + 8 <= len(b):
        k, n = b[i:i + 4], struct.unpack("<I", b[i + 4:i + 8])[0]
        d = b[i + 8:i + 8 + n]
        if k == b"fmt ":
            code, ch, rate, _, _, bits = struct.unpack("<HHIIHH", d[:16])
            code = struct.unpack("<H", d[24:26])[0] if code == 0xFFFE else code
        if k == b"data":
            if code == 3:
                x = np.frombuffer(d[:len(d) // 4 * 4], "<f4" if bits == 32 else "<f8").astype(float)
            elif bits == 24:
                q = np.frombuffer(d[:len(d) // 3 * 3], np.uint8).reshape(-1, 3).astype(np.int32)
                x = ((q[:, 0] | q[:, 1] << 8 | q[:, 2] << 16) ^ 0x800000) - 0x800000
                x = x / 2.0**23
            else:
                x = np.frombuffer(d[:len(d) // (bits // 8) * (bits // 8)], f"<i{bits // 8}") / 2.0**(bits - 1)
            return x[:len(x) // ch * ch].reshape(-1, ch).mean(1), rate
        i += 8 + n + (n & 1)
    raise ValueError("no sound in " + str(path))


def write(path, x, rate):
    d = np.asarray(x, "<f4").tobytes()
    h = b"RIFF" + struct.pack("<I", 36 + len(d)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 3, 1, rate, rate * 4, 4, 32)
    open(path, "wb").write(h + b"data" + struct.pack("<I", len(d)) + d)


# ---------- pitch
def corr(x, rate, frames, lags, wide):
    """normalised correlation of x with itself, symmetric around each frame's centre: frames x lags"""
    pad = int(lags[-1] + wide * rate)
    z = np.pad(x, pad)
    h = max(2, int(wide * rate / 2))
    at = np.round(frames * rate).astype(int) + pad
    at = np.clip(at, h + lags[-1], len(z) - h - lags[-1] - 1)
    e = np.concatenate([[0.0], np.cumsum(z * z)])
    out = np.empty((len(frames), len(lags)), np.float32)
    for j, g in enumerate(lags):
        a, b = g // 2, g - g // 2
        c = np.concatenate([[0.0], np.cumsum(z[:len(z) - g] * z[g:])])  # c[n]: products of z[i] and z[i + g] with i < n
        s = c[at - a + h] - c[at - a - h]
        u, v = e[at - a + h] - e[at - a - h], e[at + b + h] - e[at + b - h]
        out[:, j] = s / np.sqrt(u * v + 1e-12)
    return out


def peak(r, lags, lo, hi):
    """the best lag of every row between lo and hi, with a parabola, and its height"""
    m = np.where((lags[None] >= lo[:, None]) & (lags[None] <= hi[:, None]), r, -2)
    j = np.clip(m.argmax(1), 1, len(lags) - 2)
    k = np.arange(len(r))
    a, b, c = r[k, j - 1], r[k, j], r[k, j + 1]
    d = a - 2 * b + c
    p = np.where(d < 0, 0.5 * (a - c) / np.where(d < 0, d, 1), 0).clip(-1, 1)
    return lags[j] + p, b - 0.25 * (a - c) * p


class Voice:
    """what the ruler reads of one take, on a common clock; guide: expected pitch per frame, MIDI"""

    def __init__(self, x, rate, guide, span=4.0, t=None):
        self.x, self.rate = x, rate
        self.t = np.arange(len(guide)) * HOP if t is None else t
        q = max(1, round(rate / 15000))
        lo, hi = 440 * 2 ** ((guide - span - 69) / 12), 440 * 2 ** ((guide + span - 69) / 12)
        xs, rs = signal.resample_poly(x, 1, q), rate / q
        lags = np.arange(max(3, int(rs / hi.max()) - 1), int(rs / lo.min()) + 3)
        r = corr(xs, rs, self.t, lags, 0.022)
        lag, self.r = peak(r, lags, rs / hi, rs / lo)
        self.f = rs / lag
        self.midi = 69 + 12 * np.log2(self.f / 440)
        short = corr(xs, rs, self.t, lags, 0.011)
        self.r_short = peak(short, lags, 0.94 * lag, 1.06 * lag)[1]
        self.quick = 69 + 12 * np.log2(rs / peak(short, lags, 0.75 * lag, 1.33 * lag)[0] / 440)  # for slides: a long window makes a slide of a hard step
        s2, r2 = (signal.resample_poly(x, 1, 2), rate / 2) if rate > 40000 else (x, rate)
        sos = signal.butter(4, [2000, 5500], "band", fs=r2, output="sos")
        lags2 = np.arange(max(3, int(r2 / hi.max()) - 1), int(r2 / lo.min()) + 3)
        self.r_high = peak(corr(signal.sosfiltfilt(sos, s2), r2, self.t, lags2, 0.022), lags2, 0.97 * r2 / self.f, 1.03 * r2 / self.f)[1]
        self.level = self.db(x, 0.02)
        self.top = np.quantile(self.level, 0.95)
        self.sung = (self.r > 0.8) & (self.level > self.top - 40)

    def db(self, x, wide, at=None):
        c = np.concatenate([[0.0], np.cumsum(x * x)])
        at = np.round((self.t if at is None else at) * self.rate).astype(int)
        h = max(1, int(wide * self.rate / 2))
        a, b = np.clip(at - h, 0, len(x)), np.clip(at + h, 0, len(x))
        return 10 * np.log10((c[b] - c[a]) / np.maximum(b - a, 1) + 1e-12)


def to_db(r):
    r = np.clip(r, 0.01, 0.9999)
    return 10 * np.log10(r / (1 - r))


# ---------- the throat
def cheaptrick(x, rate, at, f0, nfft):
    """the spectral envelope at one moment, dB (Morise, CheapTrick, 2015)"""
    h = int(round(1.5 * rate / f0))
    k = np.arange(-h, h + 1)
    i = int(round(at * rate)) + k
    if i[0] < 0 or i[-1] >= len(x):
        return None
    w = 0.5 * np.cos(np.pi * k / (1.5 * rate / f0)) + 0.5
    w /= np.sqrt((w * w).sum())
    s = x[i] * w
    s -= w * s.mean() / w.mean()
    p = np.abs(np.fft.rfft(s, nfft)) ** 2
    df = rate / nfft
    m = int(f0 / df) + 1
    fr = np.arange(len(p)) * df
    p[:m] += np.interp(f0 - fr[:m], fr, p)
    # mean over two thirds of f0
    c = np.concatenate([[0.0], np.cumsum(np.concatenate([p[1:m + 2][::-1], p, p[-2:-m - 3:-1]]))])
    e = np.arange(len(c)) - 0.5 - (m + 1)
    a = np.arange(len(p))
    s = (np.interp(a + f0 / 3 / df, e, c) - np.interp(a - f0 / 3 / df, e, c)) / (2 * f0 / 3 / df)
    q = np.fft.irfft(np.log(np.maximum(s, 1e-14)))
    tau = np.minimum(np.arange(nfft), nfft - np.arange(nfft)) / rate
    q *= np.sinc(f0 * tau) * (1.3 - 0.3 * np.cos(2 * np.pi * f0 * tau))
    return 10 / np.log(10) * np.fft.rfft(q).real


GRID = 100 * 2 ** (np.arange(0, 7.01 * 48) / 48)  # 48 steps an octave, 100 Hz to 12.8 kHz


def envelope(v, frames):
    nfft = 4096
    fr = np.arange(nfft // 2 + 1) * v.rate / nfft
    e = [cheaptrick(v.x, v.rate, v.t[i], v.f[i], nfft) for i in frames]
    e = [np.interp(np.minimum(GRID, v.rate / 2 * 0.95), fr, a) for a in e if a is not None]
    return np.mean(e, 0) if len(e) >= 3 else None


# ---------- cycles
def cycles(v, a, b):
    """length and height of every cycle between two moments"""
    x, rate = v.x, v.rate
    T = rate / np.interp(a, v.t, v.f)
    i = int(a * rate)
    c = i + int(np.argmax(np.abs(x[i:i + int(T) + 1])))
    ts, hs = [], []
    while True:
        T = rate / np.interp(c / rate, v.t, v.f)
        h, lo, hi = int(T / 2), int(0.8 * T), int(1.2 * T) + 1
        if c + hi + h + 1 >= b * rate or c - h < 0 or c + hi + h + 1 >= len(x):
            break
        u, s = x[c - h:c + h], x[c + lo - h:c + hi + h]
        e = np.concatenate([[0.0], np.cumsum(s * s)])
        r = np.correlate(s, u, "valid") / np.sqrt((e[2 * h:] - e[:-2 * h]) * (u @ u) + 1e-15)
        j = int(np.clip(r.argmax(), 1, len(r) - 2))
        d = r[j - 1] - 2 * r[j] + r[j + 1]
        ts.append(lo + j + (0.5 * (r[j - 1] - r[j + 1]) / d if d < 0 else 0))
        hs.append(u.max() - u.min())
        c += lo + j
    return np.array(ts), np.array(hs)


def wobble5(q):
    """mean distance from the mean of five neighbours, % of the mean: ppq5 of lengths, apq5 of heights"""
    return 100 * np.abs(q[2:-2] - np.convolve(q, np.ones(5) / 5, "valid")).mean() / q.mean() if len(q) >= 9 else np.nan


# ---------- the old pitch under the new one
def under(v, frames, move):
    """how far a line at the old pitch stands over its mirror image on the other side of the new harmonics, dB"""
    t = np.arange(v.t[frames[0]], v.t[frames[-1]], 1 / v.rate)
    ph = np.concatenate([[0.0], np.cumsum(np.interp(t, v.t, v.f))[:-1]]) / v.rate
    M = ph[-1]
    if M < 16:
        return np.nan
    per = 96
    want = np.interp(np.arange(int(M * per)) / per, ph, t) * v.rate
    y = ndimage.map_coordinates(v.x, [want], order=3)
    w = signal.windows.blackmanharris(len(y))
    p = np.abs(np.fft.rfft(y * w, 4 * len(y))) ** 2
    res = per / (4 * len(y))  # one bin, in harmonics
    ratio, wide = 2 ** (-move / 1200) - 1, 4.5 / M
    old, other = [], []
    for k in range(1, int(min(30, 6000 / np.median(v.f[frames])))):
        d = k * ratio
        if not wide < abs(d) < 0.5:
            continue
        band = lambda c: p[max(0, int((c - 1.2 / M) / res)): int((c + 1.2 / M) / res) + 2].max()
        own = band(k)
        old.append(band(k + d) / own)
        other.append(band(k - d) / own)
    if len(old) < 3:
        return np.nan
    return float(10 * np.log10((np.median(old) + 1e-7) / (np.median(other) + 1e-7)))


# ---------- everything together
def lag_of(x, y, rate):
    """the one delay of y against x, in samples, within 60 ms"""
    m, n = int(0.06 * rate), 1 << int(np.ceil(np.log2(len(x) + len(y))))
    sos = signal.butter(2, 1500, "high", fs=rate, output="sos")
    a, b = signal.sosfilt(sos, x), signal.sosfilt(sos, y)
    k = signal.windows.hann(int(0.03 * rate))  # wider than a pulse of the voice, or a new pitch pulls the delay along
    ea, eb = (np.sqrt(np.maximum(signal.fftconvolve(q * q, k / k.sum(), "same"), 0)) for q in (a, b))
    cc = lambda p, q: np.fft.irfft(np.conj(np.fft.rfft(p, n)) * np.fft.rfft(q, n), n)
    c = cc(ea - ea.mean(), eb - eb.mean())
    s = int(np.argmax(np.concatenate([c[-m:], c[:m + 1]]))) - m
    w = cc(a, b)
    near = np.arange(s - int(0.003 * rate), s + int(0.003 * rate) + 1)
    fine = near[int(np.argmax(np.abs(w[near])))]
    alike = abs(w[fine]) / np.sqrt((a @ a) * (b @ b) + 1e-15)
    return int(fine) if alike > 0.5 else s


def lag_along(x, y, rate, line):
    """the same where notes were moved in time: loudness above 1.5 kHz, every ms, along the time line; whole ms"""
    sos = signal.butter(2, 1500, "high", fs=rate, output="sos")
    m, k = 60, np.arange(int(1000 * len(x) / rate)) / 1000
    e = []
    for q, t in ((x, k), (y, line(k)[:, None] + np.arange(-m, m + 1) / 1000)):
        c = np.concatenate([[0.0], np.cumsum(signal.sosfilt(sos, q) ** 2)])
        a, b = (np.clip(np.round((t + d) * rate).astype(int), 0, len(q)) for d in (-0.008, 0.008))
        e.append(np.sqrt(np.maximum(c[b] - c[a], 0)))
    u, v = e[0] - e[0].mean(), e[1] - e[1].mean(0)
    return (int(np.argmax(u @ v / np.sqrt((v * v).sum(0) + 1e-15))) - m) * rate // 1000


def runs(on, least):
    e = np.flatnonzero(np.diff(np.concatenate([[0], on.astype(int), [0]])))
    return [(a, b) for a, b in e.reshape(-1, 2) if b - a >= least]


def when(notes):
    """the time line: every moment of the raw take to its moment in the tuned one"""
    a, b = [], []
    for q, w in zip(notes, notes[1:] + [None]):
        end = q["start"] + q["len"]
        a.append(q["start"])
        b.append(q.get("to", q["start"]))
        rest = 1.0 if w is None else w["start"] - end
        if rest > 0.05:
            m, to = min(0.12, rest / 2 - 0.005), q.get("to_end", end)
            room = 1.0 if w is None else w.get("to", w["start"]) - to
            if room > 0.01:  # else the next note was moved up to this one: the pause is gone
                m = min(m, room / 2 - 0.004)
                a += [end, end + m]
                b += [to, to + m]
                if w is not None:
                    a.append(w["start"] - m)
                    b.append(w.get("to", w["start"]) - m)
    keep = np.concatenate([[True], np.diff(a) > 1e-3])
    a, b = np.array(a)[keep], np.array(b)[keep]
    if (np.diff(b) <= 0).any():
        raise ValueError("a note was moved past its neighbour")
    return lambda t: np.where(t < a[0], t + b[0] - a[0], np.where(t > a[-1], t + b[-1] - a[-1], np.interp(t, a, b)))


def measure(x, y, rate, notes, eq=False, lag=None):
    """x raw, y tuned; notes as in the head of this file. eq: a fixed colour, read from the notes left alone, is taken out of the
    envelopes: only for a file with effects on it, because it also hides a tuner that makes everything duller. Returns {"notes": [...], "borders": [...], "consonants": [...], "all": {...}}"""
    notes = sorted(notes, key=lambda q: q["start"])
    line = when(notes)
    if lag is None:
        lag = lag_along(x, y, rate, line) if any("to" in q for q in notes) else lag_of(x, y, rate)
    s = lag
    y = y[s:] if s >= 0 else np.concatenate([np.zeros(-s), y])
    y = np.pad(y, (0, max(0, len(x) - len(y))))[:len(x)]
    n = int(len(x) / rate / HOP)
    t = np.arange(n) * HOP
    st, en = np.array([q["start"] for q in notes]), np.array([q["start"] + q["len"] for q in notes])
    pi, sh = np.array([q["pitch"] for q in notes], float), np.array([q["shift"] for q in notes], float)
    knots, val, val2 = [], [], []
    for a, b, p, c in zip(st, en, pi, sh):
        knots += [a + 0.01, b - 0.01]
        val += [p, p]
        val2 += [c, c]
    X = Voice(x, rate, np.interp(t, knots, val))
    soft = ndimage.median_filter(np.where(X.sung, X.midi, np.interp(t, knots, val)), 9)
    Y = Voice(y, rate, soft + np.interp(t, knots, val2) / 100, span=3.0, t=line(t))
    both = X.sung & Y.sung
    gain = float(np.median((Y.level - X.level)[X.sung])) if X.sung.any() else 0.0
    d = (Y.midi - X.midi) * 100
    rows, env = [], []
    for a, b, c in zip(st, en, sh):
        m = min(0.03, (b - a) / 5)
        core = np.flatnonzero((t >= a + m) & (t <= b - m) & both)
        o = {"start": float(a), "len": float(b - a), "asked": float(c)}
        rows.append(o)
        env.append((None, None))
        if len(core) < 6:
            continue
        o["move"] = float(np.median(d[core]))
        o["land"] = abs(o["move"] - c)
        o["line"] = float(np.quantile(d[core], 0.84) - np.quantile(d[core], 0.16)) / 2
        o["loud"] = abs(float(np.median((Y.level - X.level)[core])) - gain)
        o["hnr"] = float(np.median(to_db(X.r[core]) - to_db(Y.r[core])))
        o["buzz"] = float(np.median(to_db(X.r_high[core]) - to_db(Y.r_high[core])))
        env[-1] = envelope(X, core[::2]), envelope(Y, core[::2])
        for u, w in runs(np.isin(np.arange(n), core), 16):
            (tx, hx), (ty, hy) = cycles(X, t[u], t[w - 1]), cycles(Y, Y.t[u], Y.t[w - 1])
            o.setdefault("j", []).append((wobble5(ty) - wobble5(tx), wobble5(hy) - wobble5(hx), w - u))
        if "j" in o:
            j = np.array([q for q in o.pop("j") if np.isfinite(q[0] + q[1])]).reshape(-1, 3)
            if len(j):
                o["jitter"], o["shimmer"] = (float(np.average(j[:, i], weights=j[:, 2])) for i in (0, 1))
        if abs(o["move"]) >= 25:
            u, w = max(runs(np.isin(np.arange(n), core), 1), key=lambda q: q[1] - q[0])
            o["old"] = under(Y, np.arange(u, w), o["move"])
    # the throat
    ok = [i for i in range(len(rows)) if env[i][0] is not None and env[i][1] is not None]
    body = (GRID >= 200) & (GRID <= 5000)
    air = (GRID >= 6000) & (GRID <= 12000)
    D = {i: env[i][1] - env[i][0] for i in ok}
    D = {i: q - q[body].mean() for i, q in D.items()}
    still = [i for i in ok if abs(rows[i]["asked"]) < 1]
    colour = np.median([D[i] for i in still], 0) if eq and len(still) >= 3 else np.zeros(len(GRID))
    shares = np.arange(-1.0, 2.001, 0.05)
    costs = {}
    for i in ok:
        q = D[i] - colour
        wide = ndimage.uniform_filter1d(q, 24)[body]  # finer differences come from where the overtones happen to lie
        rows[i]["throat"] = float(np.sqrt(np.mean((wide - wide.mean()) ** 2)))
        rows[i]["air"] = float(q[air].mean() - q[body].mean()) if rate > 24000 else np.nan
        mv = rows[i]["move"]
        if abs(mv) >= 25:
            c = []
            for g in shares:
                e = np.interp(np.log2(GRID) - g * mv / 1200, np.log2(GRID), env[i][0])
                z = (env[i][1] - colour - e)[body]
                c.append(z.var())
            costs[i] = np.array(c)
    # consonants and breaths, and the quiet places
    lo, hi = max(0, st[0] - 0.4), min(len(x) / rate, en[-1] + 0.4)
    here = (t >= lo) & (t <= hi)
    floor = np.quantile(X.level[here], 0.02)
    loud = X.level > max(X.top - 50, floor + 6)
    rough = ndimage.median_filter(X.r, 5) < 0.6
    cons = []
    bands = [(500, 1000), (1000, 2000), (2000, 4000), (4000, 8000), (8000, 16000)]
    bands = [q for q in bands if q[1] < rate / 2 * 0.98]
    Cx, Cy = ([np.concatenate([[0.0], np.cumsum(signal.sosfiltfilt(signal.butter(3, q, "band", fs=rate, output="sos"), v.x) ** 2)]) for q in bands] for v in (X, Y))

    def tiles(C, at):
        """level of every band in 5 ms at these moments, dB"""
        a, b = (np.clip(np.round((at + d) * rate).astype(int), 0, len(C[0]) - 1) for d in (-0.0025, 0.0025))
        return np.array([10 * np.log10((c[b] - c[a]) / np.maximum(b - a, 1) + 1e-12) for c in C])
    ms = int(n * HOP / 0.001)
    hp = signal.butter(3, 1500, "high", fs=rate, output="sos")
    fine = {X: np.arange(ms) * 0.001, Y: line(np.arange(ms) * 0.001)}
    ex = 10 ** (X.db(signal.sosfiltfilt(hp, x), 0.004, fine[X]) / 20)
    yh = signal.sosfiltfilt(hp, y)
    for a, b in runs(rough & loud & here, 6):
        k = np.arange(a, b)
        Bx = tiles(Cx, t[k])
        use = Bx > Bx.max() - 40
        if use.sum() < 6:
            continue
        # it is looked for as it was sung, not stretched, up to 40 ms around where the time line puts its middle
        m, mid = 40, (t[a] + t[b - 1]) / 2
        by = float(line(mid)) - mid
        i, j = max(int(t[a] * 1000) - 15, 0), min(int(t[b - 1] * 1000) + 20, ms)
        u, off = ex[i:j] - ex[i:j].mean(), 0
        clear = u.std() > 0.15 * ex[i:j].mean()
        if clear:
            ey = 10 ** (Y.db(yh, 0.004, np.arange(i - m, j + m) * 0.001 + by) / 20)
            r = np.array([np.corrcoef(u, ey[q:q + j - i])[0, 1] for q in range(2 * m + 1)])
            clear = np.nanmax(r) > 0.5
            off = int(np.nanargmax(r)) - m if clear else 0
        at = t[k] + by + off * 0.001
        z = (tiles(Cy, at) - gain - Bx)[use]
        g = float(np.median(Y.db(y, 0.02, at) - X.level[k])) - gain
        o = {"start": float(t[a]), "len": float((b - a) * HOP), "c_level": abs(g), "c_form": float(np.sqrt(np.mean(np.clip(z - np.median(z), -20, 20) ** 2)))}
        if u.std() > 0.15 * ex[i:j].mean() and abs(float(line(t[b - 1]) - line(t[a])) - (t[b - 1] - t[a])) < 0.002:  # a place only where the line isn't stretched
            o["c_place"] = float(abs(off)) if clear else float(m)
        cons.append(o)
    after, near = [], ndimage.maximum_filter1d(X.level, 9)
    base = max(X.top - 60, floor)
    for a, b in runs(here & (X.level > X.top - 25), 10):
        k = np.arange(b + 4, min(b + 30, n))
        k = k[near[k] < X.level[max(a, b - 10):b].max() - 15]
        after += list(np.maximum(0, np.maximum((Y.level - gain)[k], base) - np.maximum(near[k], base)))
    gap = float(np.mean(after)) if len(after) > 20 else np.nan
    # between two notes, and at the edges
    borders = []
    fast = lambda p, k: np.abs(p[k + 3] - p[k]).max()
    way_of = {v: np.interp(np.arange(n), np.flatnonzero(v.sung), 100 * v.quick[v.sung]) for v in (X, Y)}
    for i in range(len(rows) - 1):
        b = (en[i] + st[i + 1]) / 2
        if st[i + 1] - en[i] > 0.05 or "move" not in rows[i] or "move" not in rows[i + 1]:
            continue
        # a step so hard that no pitch can be read on it must not drop out: there the way goes straight from the last to the next reading
        far = np.flatnonzero((t > max(b - 0.25, st[i])) & (t < min(b + 0.25, en[i + 1])) & X.sung)
        k = np.flatnonzero((t > max(b - 0.12, st[i])) & (t < min(b + 0.12, en[i + 1])))
        if len(k) < 24 or not X.sung[k].all() or Y.sung[k].mean() < 0.6:
            continue
        px, py = (ndimage.median_filter(way_of[v][k], 3) for v in (X, Y))
        q = np.arange(len(k) - 3)
        ends = lambda p: np.median(p[-6:]) - np.median(p[:6])
        sx, sy = ends(px), ends(py)
        need = fast(px, q) * max(1.0, min(3.0, abs(sy) / max(abs(sx), 30)))
        o = {"at": float(b), "step": float(max(0, fast(py, q) - need)), "moved": bool(sh[i] or sh[i + 1])}

        def way(p, s):
            z = (p - np.median(p[:6])) / s
            up, dn = np.flatnonzero(z >= 0.8), np.flatnonzero(z <= 0.2)
            if not len(up) or not len(dn):
                return np.nan
            u = up[up > dn[0]][0] if (up > dn[0]).any() else up[0]
            return (u - dn[dn < u][-1]) * HOP * 1000 if (dn < u).any() else np.nan
        if min(abs(sx), abs(sy)) > 80 and sx * sy > 0:
            wx, wy = (ndimage.median_filter(way_of[v][far], 3) for v in (X, Y))
            if min(abs(ends(wx)), abs(ends(wy))) > 40:
                o["slide"] = abs(way(wy, ends(wy)) - way(wx, ends(wx)))
        borders.append(o)
    hp = signal.butter(3, 3000, "high", fs=rate, output="sos")
    hx, hy = (v.db(signal.sosfiltfilt(hp, v.x), 0.001, fine[v]) for v in (X, Y))
    flo = np.quantile(hx, 0.95) - 40
    burst = np.maximum(hy - gain, flo) - np.maximum(ndimage.maximum_filter1d(hx, 15), flo)
    loss = ndimage.minimum_filter1d(X.r_short, 5) - Y.r_short
    for a, b, o in zip(st, en, rows):
        z = [burst[int(max(0, (e - 0.04) * 1000)): int((e + 0.04) * 1000)] for e in (a, b)]
        o["click"] = float(max(0, *(q.max() for q in z if len(q))))
        k = np.flatnonzero(((np.abs(t - a) < 0.05) | (np.abs(t - b) < 0.05)) & X.sung & (ndimage.minimum_filter1d(X.r_short, 5) > 0.7))
        if len(k):
            o["tear"] = float(max(0, loss[k].max()))
    out = {"notes": rows, "borders": borders, "consonants": cons, "costs": costs, "shares": shares, "gap": gap, "lag_ms": 1000 * s / rate, "gain_db": gain, "colour": colour}
    out["all"] = summary(out)
    return out


def follow(costs, shares):
    if not costs:
        return np.nan
    c = sum(np.minimum(q - q.min(), 25) for q in costs)
    j = int(np.clip(np.argmin(c), 1, len(c) - 2))
    d = c[j - 1] - 2 * c[j] + c[j + 1]
    return float(shares[j] + (0.05 * 0.5 * (c[j - 1] - c[j + 1]) / d if d > 0 else 0))


def summary(o, pick=lambda r: True):
    """one number per measure: means over the notes, consonants or borders"""
    mean = lambda rows, k: float(np.mean(v)) if (v := [r[k] for r in rows if k in r and np.isfinite(r[k])]) else np.nan
    notes = [r for r in o["notes"] if pick(r)]
    a = {k: mean(notes, k) for k in ("land", "line", "throat", "air", "jitter", "shimmer", "hnr", "buzz", "old", "tear", "click", "loud")}
    a.update({k: mean(o["consonants"], k) for k in ("c_level", "c_place", "c_form")})
    a.update({k: mean(o["borders"], k) for k in ("step", "slide")})
    a["gap"] = o["gap"]
    a["follow"] = follow([c for i, c in o["costs"].items() if pick(o["notes"][i])], o["shares"])
    return {k: a[k] for k in MEASURES}


if __name__ == "__main__":
    x, rate = read(sys.argv[1])
    y, ry = read(sys.argv[2])
    if ry != rate:
        y = signal.resample_poly(y, rate // np.gcd(rate, ry), ry // np.gcd(rate, ry))
    o = measure(x, y, rate, json.load(open(sys.argv[3])))
    print(f"delay {o['lag_ms']:.2f} ms, level {o['gain_db']:+.1f} dB, {len(o['notes'])} notes, {len(o['consonants'])} consonants and breaths, {len(o['borders'])} slides")
    for k, v in o["all"].items():
        print(f"  {k:<8} {v:8.2f}")

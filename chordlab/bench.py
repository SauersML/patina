"""The exact test: chords summed from single notes, so every note, and the chord with one note changed, is known.
    bench.py SET [case substring]    SET: rp rg (real piano, guitar), later ps pn pg pf (patina's own)"""
import sys, time, os, numpy as np
from operate import *
from scipy.signal import fftconvolve
hz = lambda m: 440 * 2 ** ((m - 69) / 12)
SECS = 3.0
NOTES = {}
def stem(inst, m):
    if not NOTES:
        for f in ("notes.npz", "own.npz"):
            if os.path.exists(f):
                NOTES.update(np.load(f))
    return NOTES[f"{inst}-{m}"].astype(float)
rng = np.random.default_rng(5)
ir = np.zeros(SR // 2); ir[0] = 1; t = np.arange(SR // 2); ir += rng.standard_normal(len(ir)) * np.exp(-6.9 * t / (0.45 * SR)) * (t > 300) * 0.012
# name: notes, dB, ms, which note moves, by how many semitones
CASES = {
    "third":        ([52, 56], [0, 0], [0, 0], 1, -1),
    "fifth":        ([50, 57], [0, 0], [0, 0], 1, -1),
    "fifth-low":    ([50, 57], [0, 0], [0, 0], 0, +1),
    "octave":       ([52, 64], [0, 0], [0, 0], 1, -1),
    "octave-low":   ([52, 64], [0, 0], [0, 0], 0, +1),
    "minor":        ([52, 56, 59], [0, 0, 0], [0, 0, 0], 1, -1),
    "minor-strum":  ([52, 56, 59], [0, 0, 0], [0, 18, 33], 1, -1),
    "quiet-third":  ([52, 56, 59], [0, -10, 0], [0, 12, 22], 1, -1),
    "loud-third":   ([52, 56, 59], [0, 6, 0], [0, 12, 22], 1, -1),
    "root":         ([52, 56, 59], [0, 0, 0], [0, 12, 22], 0, -1),
    "fifth-in-3":   ([52, 56, 59], [0, 0, 0], [0, 12, 22], 2, +1),
    "open4":        ([50, 57, 62, 66], [0, 0, 0, 0], [0, 10, 21, 30], 3, -1),
    "open4-oct":    ([50, 57, 62, 66], [0, 0, 0, 0], [0, 10, 21, 30], 2, -1),
    "seventh":      ([50, 57, 60, 66], [0, 0, 0, 0], [0, 10, 21, 30], 2, +1),
    "minor-room":   ([52, 56, 59], [0, 0, 0], [0, 12, 22], 1, -1),
    "wide-room":    ([50, 57, 62, 66], [0, 0, 0, 0], [0, 10, 21, 30], 3, -1),
}


def bands(x):
    n, h = 4096, 1024
    w = np.hanning(n); fr = np.lib.stride_tricks.sliding_window_view(np.pad(x, (n // 2, n)), n)[::h] * w
    p = np.abs(np.fft.rfft(fr, axis=1)) ** 2
    f = np.arange(p.shape[1]) * SR / n
    edges = np.concatenate([np.arange(60, 700, 24.0), 700 * 2 ** (np.arange(0, 41) / 12)])
    k = np.searchsorted(f, edges)
    return np.stack([p[:, a:max(b, a + 1)].sum(1) for a, b in zip(k[:-1], k[1:])], 1)


def dist(a, b):
    """Mean level difference in dB over the time-frequency cells that can be heard in either."""
    A, B = bands(a), bands(b); top = max(A.max(), B.max())
    fl = np.maximum(np.maximum(A, B).max(1, keepdims=True) * 1e-4, top * 1e-6)
    heard = np.maximum(A, B) > fl
    d = np.abs(10 * np.log10((A + fl) / (B + fl)))
    return float(d[heard].mean())


def level(x, f, a=1500, n=SR):
    """dB at each frequency, in a 1 s window (main lobe +-2 Hz)."""
    w = np.hanning(n); y = x[a:a + n]; y = np.pad(y, (0, n - len(y))) * w
    X = np.abs(np.fft.rfft(y, 2 * n)); df = SR / (2 * n)
    return np.array([20 * np.log10(X[max(0, int(q / df) - 5):int(q / df) + 7].max() / w.sum() * 2 + 1e-9) for q in np.atleast_1d(f)])


def make(inst, case):
    keys, db, ms, k, semi = CASES[case]
    def lay(m, i):
        y = np.zeros(int(SECS * SR)); a = int(ms[i] * SR / 1000); s = stem(inst, m) * 10 ** (db[i] / 20); y[a:] = s[:len(y) - a]
        return fftconvolve(y, ir)[:len(y)] if "room" in case else y
    return keys, [lay(m, i) for i, m in enumerate(keys)], lay(keys[k] + semi, k), [100 + int(v * SR / 1000) for v in ms], k, semi


def run(inst, case, out=None):
    keys, stems, new, on, k, semi = make(inst, case)
    x = sum(stems); true = x - stems[k] + new
    t0 = time.time()
    notes = [Note(o - 10, len(x), hz(m), 1e-4) for o, m in zip(on, keys)]; refine(x, notes)
    fit = operate(x[:, None], notes); t1 = time.time()
    cents = 1200 * np.log2(hz(keys[k] + semi) / hz(keys[k]))
    got = edit(fit, {k: (cents, 1.0)})[:, 0]
    mute = edit(fit, {k: (0.0, 0.0)})[:, 0]
    # the best this kind of edit can do: the true note, alone, moved by the same means
    alone = operate(stems[k][:, None], [Note(on[k] - 10, len(x), notes[k].f0, notes[k].B)])
    best = x - stems[k] + edit(alone, {0: (cents, 1.0)})[:, 0]
    est, _ = split(fit, len(x))
    # the old note's own partials: gone? the others' partials: untouched?
    n = notes[k]; r = 2 ** (cents / 1200)
    oth = np.concatenate([q.law(np.arange(1, 60)) for j, q in enumerate(notes) if j != k]); mine = n.law(np.arange(1, 60)); moved = mine * r
    far = lambda f, g, d: np.min(np.abs(f[:, None] - g[None]), 1) > d
    hs = mine[(mine < 4000) & far(mine, oth, 12) & far(mine, moved, 12)][:12]
    pw = lambda v: 10 * np.log10(np.sum(10 ** (v / 10)) + 1e-12)
    ghost = pw(level(mute, hs)) - pw(level(x, hs)) if len(hs) else np.nan
    of = oth[(oth < 4000)]; of = of[far(of, moved, 12)]
    L0, L1 = level(best, of), level(got, of); keep = L0 > L0.max() - 40
    sh = ~far(of, mine, 5)
    rms = lambda v: float(np.sqrt(np.mean(v ** 2))) if len(v) else np.nan
    row = dict(case=case, sdr=[round(si_sdr(e, s), 1) for e, s in zip(est, stems)], f0=[round(1200 * np.log2(q.f0 / hz(m)), 1) for q, m in zip(notes, keys)],
               before=dist(x, true), after=dist(got, true), best=dist(best, true), vs_best=dist(got, best), ghost=ghost, muted=dist(mute, x - stems[k]),
               clear=rms((L1 - L0)[keep & ~sh]), shared=rms((L1 - L0)[keep & sh]), secs=t1 - t0)
    if out:
        os.makedirs(out, exist_ok=True); g = 0.5 / max(np.abs(v).max() for v in (x, got, true, best))
        from scipy.io import wavfile
        for name, v in (("1-before", x), ("2-after", got), ("3-really-played", true), ("4-best-possible", best), ("5-muted", mute), ("6-really-without", x - stems[k])):
            wavfile.write(f"{out}/{name}.wav", SR, (v * g * 32767).astype(np.int16))
    return row


if __name__ == "__main__":
    inst = sys.argv[1]; pick = sys.argv[2] if len(sys.argv) > 2 else ""
    print(f"{inst:<14}{'before':>7}{'after':>7}{'best':>7}{'vs best':>8}{'muted':>7}{'ghost':>7}{'clear':>7}{'shared':>7}{'secs':>6}  SI-SDR per note   (dB; {inst})")
    rows = []
    for c in CASES:
        if pick in c:
            r = run(inst, c); rows.append(r)
            print(f"{c:<14}{r['before']:7.1f}{r['after']:7.1f}{r['best']:7.1f}{r['vs_best']:8.1f}{r['muted']:7.1f}{r['ghost']:7.1f}{r['clear']:7.1f}{r['shared']:7.1f}{r['secs']:6.1f}  {r['sdr']}", flush=True)
    print(f"{'mean':<14}" + "".join(f"{np.nanmean([r[k] for r in rows]):{w}.1f}" for k, w in (("before", 7), ("after", 7), ("best", 7), ("vs_best", 8), ("muted", 7), ("ghost", 7), ("clear", 7), ("shared", 7), ("secs", 6))))

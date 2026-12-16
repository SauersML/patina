"""The table yawn with its harmonics shifted against each other: how low does its peak get, and what does the engine's last
stage make of it then? phases.py [quick]

A phase set is chosen by its peak alone, over all 33 cycles and all lengths a band can have; the false tones are looked at
afterwards. Every phase set but the last is the same for all cycles, so a place between two cycles stays as full as they are.
The false tones: the note from the formula through tanh at 44.1 and 48 kHz against 384 kHz, judged by lab/stage/map.py.
"""
import importlib.util, json, math, os, sys
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
QUICK = "quick" in sys.argv[1:]
sys.argv = ["map.py", "-", "-", "-", "-"]
spec = importlib.util.spec_from_file_location("the_map", os.path.join(HERE, "map.py"))
M = importlib.util.module_from_spec(spec); spec.loader.exec_module(M)

K = np.arange(1, 513.0)
N = 8192
PLACES = np.arange(33) / 32
CUTS = (512, 256, 128, 64, 45, 32, 22, 16, 11, 8, 5, 3, 2, 1)
OUT = 0.2 * 10 ** (-4.07 / 20)          # the table's 1 at the last stage, init at volume 0.751 (run 9b4a)
# What Patina's own saw has at that note, 44.1 / 48 kHz, dB over the mask (run 9b4a): the limit above C5
SAW = {78: (2, 0), 84: (3, 2), 90: (6, 1), 96: (5, 2), 102: (7, 5), 108: (13, 10)}


def amps(p):
    r = K / (2 * 2 ** (4 * p))
    near = 2 / (r + 1 / r)
    even = np.where(K % 2 == 0, 0.25 + 0.75 * p, 1.0)
    top = np.maximum((K - 200) / 100, 0)
    a = (0.3 + 8 * near ** 12) / (1 + r * r / 16) * even / (K * (1 + top * top))
    return a * math.sqrt(2 / (3 * (a * a).sum()))


A = np.array([amps(p) for p in PLACES])


def cycles(a, turn):
    c = np.zeros((len(a), N), complex)
    c[:, 1:513] = a * np.exp(1j * turn)
    return (np.fft.ifft(c, axis=1) * N).imag


def peaks(turn):
    """The highest peak of any cycle at any length; the highest at full length; where cycles start; what is lost halfway."""
    top = max(np.abs(cycles(A * (K <= cut), turn)).max() for cut in CUTS)
    y = cycles(A, turn)
    p = (y ** 2).mean(1)
    half = (((y[1:] + y[:-1]) / 2) ** 2).mean(1) / ((p[1:] + p[:-1]) / 2)
    return top, np.abs(y).max(), np.abs(y[:, 0]).max(), 10 * math.log10(half.min())


def log_sweep(a):       # each octave of harmonics a turns later than the one below
    return -2 * np.pi * a * (K * np.log2(K) - K / math.log(2))


def quadratic(m):       # Schroeder's formula for m equal harmonics
    return -np.pi * K * K / m


def by_place():         # Schroeder's formula for each cycle's own spectrum
    p = A ** 2 / (A ** 2).sum(1, keepdims=True)
    n = np.cumsum(p, 1)
    return -2 * np.pi * np.concatenate([np.zeros((len(A), 1)), np.cumsum(n, 1)[:, :-1]], 1)


def signs(turn, start):  # only upright or upside down: every cycle still starts at zero
    return np.where(np.cos(turn + start) >= 0, 0.0, np.pi)


def weights(step):
    """The harmonics a note reads at this step: the table's bands (src/wavetable.rs, 2cbbdb7f) and their fade."""
    bands, top, last = [], 512.0, None
    while top >= 1:
        if int(top) != last:
            bands.append(int(top))
        last = int(top)
        top *= 0.7937005259841 if last > 64 else 0.8908987181404
    i = next(i for i, h in enumerate(bands) if 2 * h * step <= 1)
    fade = max(0.0, (2 * bands[i] * step - 0.97) / 0.03)
    return (K <= bands[i]) * (1 - fade) + (K <= (bands[i + 1] if i + 1 < len(bands) else 0)) * fade


def note(n, place, turn, rate, gain):
    f0 = 440 * 2 ** ((n - 69) / 12)
    a = A[round(place * 32)] * weights(f0 / rate)
    ph = 0.137 + f0 / rate * np.arange(int(0.44 * rate))
    y = np.zeros(len(ph))
    for k in np.nonzero(a)[0]:
        y += a[k] * np.sin(2 * np.pi * (((k + 1) * ph) % 1.0) + turn[k])
    y = np.tanh(gain * OUT * y)
    return np.stack([y, y], 1)


def rows(name, turn, notes, gain=1.0):
    """The map's rows for one phase set, and the bar on them."""
    got = {}
    for place in (0.25, 0.5, 0.75, 1):
        t = turn[round(place * 32)] if turn.ndim == 2 else turn
        for n in notes:
            ref = M.spectrum(note(n, place, t, M.REF, gain), M.REF, 0.02)
            g = M.grown(ref)
            got[place, n] = [M.judge(M.spectrum(note(n, place, t, r, gain), r, 0.02), ref, g)["audible"] for r in (44100, 48000)]
    print(f"{name}, volume {0.751 * gain:.3f}: dB over the mask, 44.1/48 kHz")
    print("  place " + "".join(str(n).rjust(9) for n in notes))
    for place in (0.25, 0.5, 0.75, 1):
        print(f"  {place:5} " + "".join(("%.0f/%.0f" % tuple(got[place, n])).rjust(9) for n in notes))
    limit = lambda n, i: 0 if n <= 72 else SAW[n][i]
    worst = max((v[i] - limit(n, i), v[i], place, n, (44100, 48000)[i]) for (place, n), v in got.items() for i in (0, 1))
    print("  %s: %+.1f dB past its limit (%+.1f at place %s, note %d, %d Hz)" % (("KEEPS the bar" if worst[0] <= 0 else "MISSES the bar",) + worst))
    return [[p, n] + v for (p, n), v in got.items()]


if __name__ == "__main__":
    steps = np.arange(0.1, 3.0, 0.5 if QUICK else 0.01)
    lengths = np.arange(8, 513, 126 if QUICK else 4)
    starts = (0.0, np.pi / 2) if QUICK else np.arange(8) * np.pi / 8
    kinds = {
        "sweep by octaves": [(f"{a:.2f} turns an octave", log_sweep(a)) for a in steps],
        "Schroeder, one for all": [(f"for {m} harmonics", quadratic(m)) for m in lengths],
        "signs of the sweep": [(f"{a:.2f} turns, from {s:.2f}", signs(log_sweep(a), s)) for a in steps for s in starts],
        "signs of Schroeder's": [(f"{m} harmonics, from {s:.2f}", signs(quadratic(m), s)) for m in lengths for s in starts],
    }
    found = {"today, all in one phase": ("", np.zeros(512))}
    for kind, tries in kinds.items():
        found[kind] = min(tries, key=lambda t: peaks(t[1])[0])
    found["Schroeder, each place its own"] = ("", by_place())
    print("peak of the table (a saw of the same power has 1); at the last stage it is %.4f times that" % OUT)
    print("phases".ljust(62) + "any length    full  at stage    start  lost halfway, dB")
    for kind, (what, turn) in found.items():
        t, f, s, h = peaks(turn)
        print(f"{kind}: {what}".ljust(62) + f"{t:10.2f}{f:8.2f}{t * OUT:10.3f}{s:9.2f}{h:10.2f}")
    notes = (72, 84, 108) if QUICK else tuple(range(24, 109, 6))
    out = {k: {"what": w, "turn": np.asarray(t).tolist()} for k, (w, t) in found.items() if k != "Schroeder, each place its own"}
    for kind, (what, turn) in found.items():
        for gain in ((1.0,) if QUICK else (1.0, 0.5 / 0.751)):
            r = rows(f"{kind} {what}".strip(), turn, notes, gain)
            if kind in out:
                out[kind][f"rows at {0.751 * gain:.3f}"] = r
    if not QUICK:
        json.dump(out, open("phases.json", "w"))

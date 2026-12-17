"""Proof of ruler.py on public singing: good takes damaged on purpose, in rising strengths.

RULE, written 17 December before any number was seen. Takes 1 to 20 may be used to repair the ruler; takes 21 to 40 are the proof, run once
with the finished ruler. For every kind of damage there is one measure that has to see it.
  1. Order: in at least 90 % of the takes the measure rises from the weakest to the strongest damage, and its middle over the takes
     rises at every single step.
  2. Nothing changed: the same file gives 0 in every measure (under 0.01); the same take later by 3.7 ms, 5 dB softer and with noise 70 dB
     under it gives less than a quarter of what the weakest seen damage gives. So do whole phrases moved in time, when the ruler is told
     (added at 3:36, still before any number).
  3. Smallest strength seen: the weakest one whose middle over the takes is above the 95 % point of the row "tuned well".
  4. "Tuned well" is Praat's PSOLA with the same moves: its values are the floor every tuner has to be read against.
A measure that fails is named as failed, and is not used for the verdict on the pair.
Changed at 4:05 after takes 1 to 4 (allowed: they belong to the first half): "follow" and "old" exist only where a note was moved, so for them
point 2 is left out; what is sung close to a note moves with it (time line); gap looks right after the voice stops; throat over half octaves;
new kinds of damage for the measures that had none: air, line, shimmer, loud, slide.
Changed at 4:28 after takes 5 to 7: the delay search is blind to single pulses;  a fixed colour is no longer taken out (it hid "air"); consonants are read as sung wherever they lie, and have
a place only where the time line isn't stretched; a step on which no pitch can be read counts instead of dropping out; slides are read over 250 ms.

    prove.py FOLDER_WITH_VOCADITO FIRST LAST OUT.json [WORKERS]
    prove.py report OUT.json [OUT.json ...]"""
import csv
import json
import multiprocessing
import pathlib
import sys

import numpy as np
import parselmouth
import pyworld
from parselmouth.praat import call
from scipy import ndimage, signal

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import ruler as R


def take(folder, i):
    f = pathlib.Path(folder)
    x, rate = R.read(next(f.rglob(f"vocadito_{i}.wav")))
    rng = np.random.default_rng(1000 + i)
    notes = []
    for r in csv.reader(open(next(f.rglob(f"vocadito_{i}_notesA1.csv")))):
        s, hz, d = map(float, r[:3])
        if d < 0.06:
            continue
        c = float(rng.choice([-1, 1]) * rng.uniform(25, 400)) if rng.random() < 0.5 else 0.0  # a coin for every note, all sizes alike
        notes.append({"start": s, "len": d, "pitch": 69 + 12 * np.log2(hz / 440), "shift": round(c, 1)})
    end = min(len(x) / rate, 22.0)
    notes = [q for q in notes if q["start"] + q["len"] < end - 0.3]
    for a, b in zip(notes, notes[1:]):
        a["len"] = min(a["len"], b["start"] - a["start"])
    return x[:int(end * rate)], rate, [q for q in notes if q["len"] > 0.05]


def voice(x, rate, notes):
    n = int(len(x) / rate / R.HOP)
    t = np.arange(n) * R.HOP
    k = [e for q in notes for e in (q["start"] + 0.01, q["start"] + q["len"] - 0.01)]
    return R.Voice(x, rate, np.interp(t, k, [q["pitch"] for q in notes for _ in (0, 1)]))


def moves(v, notes, blend=0.06, extra=0.0):
    """the asked move at every frame, cents; between touching notes over `blend` seconds"""
    m = np.zeros(len(v.t))
    for q in notes:
        m[(v.t >= q["start"] - 0.02) & (v.t < q["start"] + q["len"] + 0.02)] = q["shift"] + (extra if q["shift"] else 0)
    return ndimage.uniform_filter1d(m, max(1, int(blend / R.HOP))) if blend else m


def psola(x, rate, v, cents):
    s = parselmouth.Sound(x, rate)
    man = call(s, "To Manipulation", 0.01, 60, 1100)
    tier = call("Create PitchTier", "p", 0, s.duration)
    for i in np.flatnonzero(v.sung):
        call(tier, "Add point", float(v.t[i]), float(v.f[i] * 2 ** (cents[i] / 1200)))
    call([tier, man], "Replace pitch tier")
    y = call(man, "Get resynthesis (overlap-add)").values[0]
    return np.pad(y, (0, max(0, len(x) - len(y))))[:len(x)]


def world(x, rate, v, cents, share=0.0, clean=0.0):
    """analysis and resynthesis (WORLD); the throat goes along with `share` of the move; `clean` takes the breath out of the tone"""
    f0 = np.where(v.sung, v.f, 0.0).astype(float)
    t = v.t.astype(float)
    sp = pyworld.cheaptrick(x, f0, t, rate)
    ap = pyworld.d4c(x, f0, t, rate)
    k = np.arange(sp.shape[1])
    if share:
        for i in np.flatnonzero(f0):
            sp[i] = np.exp(np.interp(k * 2 ** (-share * cents[i] / 1200), k, np.log(sp[i])))
    ap = np.where(f0[:, None] > 0, ap * (1 - clean) + 1e-4 * clean, ap)
    y = pyworld.synthesize(f0 * 2 ** (cents / 1200), sp, ap, rate, R.HOP * 1000)
    return np.pad(y, (0, max(0, len(x) - len(y))))[:len(x)]


def mask(v, on, rate, n):
    return np.interp(np.arange(n) / rate, v.t, ndimage.uniform_filter1d(on.astype(float), 3))


def smear(y, rate, ms, rng):
    """phases thrown about in windows of this length: the sound of a phase vocoder on an s or a t"""
    n = int(rate * ms / 1000) // 2 * 2
    f, t, z = signal.stft(y, rate, nperseg=n, noverlap=n * 3 // 4)
    return signal.istft(np.abs(z) * np.exp(2j * np.pi * rng.random(z.shape)), rate, nperseg=n, noverlap=n * 3 // 4)[1][:len(y)]


def slur(y, rate, v, pct, rng):
    """every cycle a little early or late: roughness"""
    t = np.arange(0, len(y) / rate, 1 / 150)
    w = np.interp(np.arange(len(y)) / rate, t, rng.normal(0, pct / 100 / 150, len(t)))
    return np.interp(np.arange(len(y)) + w * rate, np.arange(len(y)), y)


def edges(y, rate, notes, v, size, kind):
    y = y.copy()
    top = 10 ** (v.top / 20)
    for q in notes:
        i = int(q["start"] * rate) + int(0.008 * rate)
        if kind == "click":
            y[i:] = y[i:]
            y[i:i + 24] += 10 ** (size / 20) * top * np.hanning(24) * np.where(np.arange(24) % 4 < 2, 1, -1)
        else:  # one cycle twice, mixed in with this share
            T = int(rate / np.interp(q["start"] + 0.03, v.t, v.f))
            i = int((q["start"] + 0.025) * rate)
            d = int(0.45 * T)
            w = np.hanning(2 * T)
            if i + 2 * T + d < len(y):
                y[i + d:i + d + 2 * T] += size * w * y[i:i + 2 * T]
    return y


def cases(x, rate, notes, v, rng):
    """name, strength, sound, notes as they were asked"""
    c = moves(v, notes)
    good = psola(x, rate, v, c)
    rough = (~v.sung) & (v.r < 0.7)
    m = mask(v, rough, rate, len(x))
    yield "same file", 0, x, [{**q, "shift": 0.0} for q in notes]
    soft = np.concatenate([np.zeros(int(0.0037 * rate)), x])[:len(x)] * 10 ** (-5 / 20)
    yield "same, later and softer", 0, soft + rng.normal(0, x.std() * 10 ** (-75 / 20), len(x)), [{**q, "shift": 0.0} for q in notes]
    z, late = np.zeros(len(x)), []
    first = 0
    for i, q in enumerate(notes):  # whole phrases earlier or later by up to 70 ms, cut in the middle of rests: must read like the same file
        end = q["start"] + q["len"]
        if i + 1 == len(notes) or notes[i + 1]["start"] - end > 0.25:
            by = float(rng.uniform(-0.07, 0.07))
            a = 0 if first == 0 else int((notes[first - 1]["start"] + notes[first - 1]["len"] + notes[first]["start"]) / 2 * rate)
            b = len(x) if i + 1 == len(notes) else int((end + notes[i + 1]["start"]) / 2 * rate)
            k = int(by * rate)
            u, w = max(a, -k), min(b, len(x) - k)
            ramp = np.minimum(1, np.minimum(np.arange(w - u), np.arange(w - u)[::-1]) / 400)
            z[u + k:w + k] += x[u:w] * ramp
            late += [{**r, "shift": 0.0, "to": r["start"] + k / rate, "to_end": r["start"] + r["len"] + k / rate} for r in notes[first:i + 1]]
            first = i + 1
    yield "same, phrases moved", 0, z, late
    yield "tuned well", 0, good, notes
    for e in (5, 10, 20, 40):
        yield "land", e, psola(x, rate, v, moves(v, notes, extra=e)), notes
    for g in (0, 0.25, 0.5, 1.0):
        yield "follow", g, world(x, rate, v, c, share=g), notes
    for e in (1, 2, 4, 8):  # a throat colour that changes from note to note
        y = good.copy()
        for q in notes:
            if q["shift"]:
                i, j = int(q["start"] * rate), int((q["start"] + q["len"]) * rate)
                b, a = signal.iirpeak(float(rng.uniform(800, 2500)), 2.0, rate)
                y[i:j] += (10 ** (e / 20) - 1) * signal.lfilter(b, a, y[i:j]) * np.minimum(1, np.minimum(np.arange(j - i), np.arange(j - i)[::-1]) / 200)
        yield "throat", e, y, notes
    for e in (1.5, 3, 6, 12):
        yield "c_level", e, good * (1 - m) + good * m * 10 ** (-e / 20), notes
    for e in (5, 10, 20, 30):
        yield "c_place", e, good * (1 - m) + np.concatenate([np.zeros(int(e / 1000 * rate)), good * m])[:len(x)], notes
    for e in (10, 20, 40, 80):
        yield "c_form", e, good * (1 - m) + smear(good, rate, e, rng) * m, notes
    n, at = len(x), np.arange(len(x)) / rate
    for e in (-2, -4, -8, -16):
        yield "air", e, good + (10 ** (e / 20) - 1) * signal.sosfiltfilt(signal.butter(2, 6000, "high", fs=rate, output="sos"), good), notes
    for e in (5, 10, 20, 40):
        yield "line", e, psola(x, rate, v, c + e * np.sqrt(2) * np.sin(2 * np.pi * 4.3 * v.t)), notes
    for e in (2, 4, 8, 16):  # every cycle a little louder or softer
        T = np.cumsum(np.interp(at, v.t, v.f)) / rate
        yield "shimmer", e, good * (1 + e / 100 * rng.normal(0, 1, int(T[-1]) + 2)[T.astype(int)] * mask(v, v.sung, rate, n)), notes
    for e in (1, 2, 4, 8):
        g = np.zeros(len(v.t))
        for q in notes:
            g[(v.t >= q["start"]) & (v.t < q["start"] + q["len"])] = e * rng.choice([-1, 1])
        yield "loud", e, good * 10 ** (np.interp(at, v.t, ndimage.uniform_filter1d(g, 5)) / 20), notes
    for e in (60, 120, 240, 480):  # the whole pitch line made slower: every slide gets longer
        yield "slide", e, psola(x, rate, v, c + 100 * (ndimage.uniform_filter1d(np.where(v.sung, v.midi, np.interp(v.t, v.t[v.sung], v.midi[v.sung])), int(e / 1000 / R.HOP)) - v.midi)), notes
    for e in (0.5, 1, 2, 4):
        yield "jitter", e, slur(good, rate, v, e, rng), notes
    for e in (-30, -24, -18, -12):
        yield "hnr", e, good + rng.normal(0, 1, len(x)) * mask(v, v.sung, rate, len(x)) * 10 ** ((np.interp(np.arange(len(x)) / rate, v.t, v.level) + e) / 20), notes
    for e in (0.0, 0.5, 0.9, 1.0):
        yield "buzz", e, world(x, rate, v, c, clean=e), notes
    for e in (100, 40, 20, 5):  # one long glide laid over every move, down to a hard step; the sung slide is cut out in the same measure
        p = v.midi.copy()
        n = max(1, int(e / 1000 / R.HOP))
        flat = np.interp(v.t, [z for q in notes for z in (q["start"], q["start"] + q["len"])], [q["pitch"] + q["shift"] / 100 for q in notes for _ in (0, 1)])
        for q in notes:
            flat[(v.t >= q["start"]) & (v.t < q["start"] + q["len"])] = q["pitch"] + q["shift"] / 100
        yield "step", e, psola(x, rate, v, 100 * (ndimage.uniform_filter1d(flat, n) - p)), notes
    for e in (-40, -30, -20, -10):
        yield "old", e, good + x * 10 ** (e / 20), notes
    for e in (-36, -30, -24, -18):
        yield "gap", e, good + 10 ** (e / 20) * np.concatenate([np.zeros(int(0.06 * rate)), good])[:len(x)], notes
    for e in (0.1, 0.2, 0.4, 0.8):
        yield "tear", e, edges(good, rate, notes, v, e, "tear"), notes
    for e in (-40, -30, -20, -10):
        yield "click", e, edges(good, rate, notes, v, e, "click"), notes


def praat_says(x, rate, a, b):
    s = parselmouth.Sound(x[int(a * rate):int(b * rate)], rate)
    p = call(s, "To PointProcess (periodic, cc)", 60, 1100)
    h = call(s, "To Harmonicity (cc)", 0.01, 60, 0.1, 1.0)
    return (100 * call(p, "Get jitter (ppq5)", 0, 0, 0.0001, 0.02, 1.3), 100 * call([s, p], "Get shimmer (apq5)", 0, 0, 0.0001, 0.02, 1.3, 1.6), call(h, "Get mean", 0, 0))


def one(job):
    folder, i = job
    x, rate, notes = take(folder, i)
    v = voice(x, rate, notes)
    rng = np.random.default_rng(i)
    out = []
    for name, e, y, asked in cases(x, rate, notes, v, rng):
        o = R.measure(x, y, rate, asked)
        out.append({"take": i, "case": name, "e": e, "lag": o["lag_ms"], **{"m_" + k: a for k, a in o["all"].items()},
                    "moved_only": R.summary(o, lambda r: abs(r["asked"]) > 1)})
    known = []
    for q in notes:
        if q["len"] > 0.35:
            a, b = q["start"] + 0.06, q["start"] + q["len"] - 0.06
            ts, hs = R.cycles(v, a, b)
            k = (v.t > a) & (v.t < b)
            known.append([R.wobble5(ts), R.wobble5(hs), float(np.median(R.to_db(v.r[k]))), *praat_says(x, rate, a, b)])
    return out, known


def run():
    folder, a, b, to = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
    with multiprocessing.Pool(int(sys.argv[5]) if len(sys.argv) > 5 else 4) as pool:
        got = pool.map(one, [(folder, i) for i in range(a, b + 1)], chunksize=1)
    rows, known = [r for g, _ in got for r in g], [k for _, g in got for k in g]
    short = lambda o: {k: short(v) if isinstance(v, dict) else round(v, 3) if isinstance(v, float) else v for k, v in o.items()}
    json.dump({"rows": [short(r) for r in rows], "known": known}, open(to, "w"))


def report(files):
    got = [json.load(open(f)) for f in files]
    rows = [r for g in got for r in g["rows"]]
    known = np.array([k for g in got for k in g["known"]], float)
    known = known[np.isfinite(known).all(1)]
    print(f"takes {sorted({r['take'] for r in rows})}; against Praat's own voice report on {len(known)} long notes (rank correlation, middle ours, middle Praat's):")
    from scipy.stats import spearmanr
    for j, n in enumerate(("jitter ppq5 %", "shimmer apq5 %", "harmonics to noise dB")):
        print(f"  {n:<24} {spearmanr(known[:, j], known[:, j + 3])[0]:.2f}  {np.median(known[:, j]):7.2f} {np.median(known[:, j + 3]):7.2f}")
    kinds = list(dict.fromkeys((r["case"], r["e"]) for r in rows))
    mid = lambda c, e, k: float(np.nanmedian([r["m_" + k] for r in rows if r["case"] == c and r["e"] == e]))
    print("\nmiddle over the takes\n" + " " * 28 + " ".join(f"{k:>7}" for k in R.MEASURES))
    for c, e in kinds:
        print(f"{c[:22]:<22}{e:>6}" + " ".join(f"{mid(c, e, k):7.2f}" for k in R.MEASURES))
    print("\nverdict by the rule")
    sign = {"buzz": -1, "air": -1}
    good = {k: [sign.get(k, 1) * r["m_" + k] for r in rows if r["case"] == "tuned well"] for k in R.MEASURES}
    for c in dict.fromkeys(c for c, _ in kinds):
        if c not in R.MEASURES:
            continue
        es = [e for q, e in kinds if q == c]
        s = sign.get(c, 1)
        at = {e: {r["take"]: s * r["m_" + c] for r in rows if r["case"] == c and r["e"] == e} for e in es}
        rise = np.mean([at[es[-1]][i] > at[es[0]][i] for i in at[es[0]] if np.isfinite(at[es[0]][i] + at[es[-1]][i])])
        ms = [s * mid(c, e, c) for e in es]
        line = np.nanquantile(good[c], 0.95)
        seen = [e for e, q in zip(es, ms) if q > line]
        null = max(abs(mid("same, later and softer", 0, c)), abs(mid("same, phrases moved", 0, c)))
        weak = min([q for q in ms if q > line], default=np.nan)
        ok = rise >= 0.9 and all(np.diff(ms) > 0) and bool(seen) and (c in ("follow", "old") or null < weak / 4)
        old = "" if c not in ("follow", "old") else "  [under the first rule: FAIL, because it has no value where no note was moved]"
        if c == "shimmer":
            old = "  [information only: agrees too little with Praat's]"
        print(f"  {c:<8} {'PASS' if ok else 'FAIL'}  rises in {rise:.0%}, steps {' '.join(f'{q:.2f}' for q in ms)}, seen from {seen[0] if seen else 'none'}, nothing changed {null:.3f}, 95 % point of tuned well {line:.2f}{old}")
    print("\nmoves in these takes: a coin for every note, 25 to 400 cents, all sizes alike. The very first run (takes 1 to 4) had other shares: 55 % moved, a quarter of them far.")
    print("floor: Praat's PSOLA with the same moves, middle over the takes, moved notes only")
    print("  " + ", ".join(f"{k} {np.nanmedian([r['moved_only'][k] for r in rows if r['case'] == 'tuned well']):.2f}" for k in R.MEASURES))


if __name__ == "__main__":
    report(sys.argv[2:]) if sys.argv[1] == "report" else run()

"""One yardstick for real instruments and for patina. numpy + scipy, ears.py beside it.

    yard.py struck FILE.wav NAME C4 [t0] [held]    piano, guitar, harp: partials
    yard.py bar    FILE.wav NAME C4 [t0] [held]    bars and bells: whatever modes ring
    yard.py blown  FILE.wav NAME C4 [t0] [held]    winds: the held part
Prints a few lines a note; with YARD_JSON=path appends the numbers there.
"""
import json, os, sys
import numpy as np
from scipy import signal
import ears

SR = ears.SR
TIMES = [0.03, 0.1, 0.3, 1.0, 2.0, 4.0, 8.0]


def hz(n):
    s = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}[n[0]] + n.count("#") - n[1:].count("b")
    return 440 * 2 ** ((s + 12 * (int(n.strip("ABCDEFG#b")) + 1) - 69) / 12)


def follow(m, f, width):
    """Level of the line at f over time, dB, through a window `width` s long."""
    z = m * np.exp(-2j * np.pi * f * np.arange(len(m)) / SR)
    n = int(width * SR) | 1
    w = np.hanning(n)
    return ears.db(np.abs(signal.fftconvolve(z, w / w.sum(), "same")) ** 2) + 6.0


def slope(level, a, b, floor):
    """T60 between a and b seconds, where the line stands clear of the floor."""
    i, j = int(a * SR), min(int(b * SR), len(level) - SR // 50)
    if j - i < SR // 20:
        return np.nan
    l = level[i:j]
    ok = l > floor + 8
    if ok.sum() < 0.6 * len(l):
        return np.nan
    s = np.polyfit(np.arange(i, j)[ok][::50] / SR, l[ok][::50], 1)[0]
    return -60 / s if s < -0.3 else np.inf


def cut(x, t0, held):
    m = x[int(max(0, t0) * SR):int((t0 + held) * SR)].mean(1)
    o = ears.start_of(m, 30)
    return m[o:]


def n(v, d=1):
    return "." if v is None or np.isnan(v) else "inf" if np.isinf(v) else f"{v:.{d}f}"


def common(m):
    e = ears.envelope(m, 2.0)
    k = int(np.argmax(e[:SR // 2]))
    w = ears.db(ears.envelope(m, 50) ** 2)
    bands = [ears.db((ears.octave(m[:SR // 10], c) ** 2).mean()) for c in ears.OCTAVES]
    return {
        "lufs": ears.loudness(np.stack([m, m], 1))[1], "attack_ms": 1000 * float(k - np.argmax(e[:k + 1] >= 0.1 * e[k])) / SR,
        "bright": [ears.centroid(m, a, b) for a, b in ((0, .02), (.02, .1), (.1, .3), (.5, 1.), (1.5, 2.5))],
        "level": [float(w[int(t * SR)] - w.max()) if t * SR < len(w) else np.nan for t in TIMES],
        "bands": [float(b - max(bands)) for b in bands],
    }


def struck(m, guess):
    r = ears.note(np.stack([m, m], 1), 0.004, len(m) / SR, guess, True)
    out = common(m) | {"cents": r["cents"], "B": r["B"] * 1e4, "rest": r["rest"], "f0": r["f0"]}
    f0, B = r["f0"], max(r["B"], 0.0)
    width = max(0.04, 3 / f0)
    floor = lambda l: float(np.median(l[-SR // 4:])) if len(m) > 12 * SR else -200.0
    rows = []
    spec_n = 1 << 18
    body = m[int(.05 * SR):int(1.25 * SR)]
    X = np.abs(np.fft.rfft(body * np.hanning(len(body)), spec_n))
    base = f0 / np.sqrt(1 + B)
    for h in range(1, 25):
        want = h * base * np.sqrt(1 + B * h * h)
        if want > 15000:
            break
        a, b = int(want * 0.985 * spec_n / SR), int(want * 1.015 * spec_n / SR) + 1
        f = (a + int(np.argmax(X[a:b]))) * SR / spec_n
        l = follow(m, f, width)
        fl = floor(l)
        at = [float(l[int(t * SR)]) if t * SR < len(l) else np.nan for t in TIMES]
        rows.append({"f": f, "at": at, "early": slope(l, .05, .55, fl), "late": slope(l, 2.0, 6.0, fl), "all": slope(l, .05, 3.0, fl)})
    top = max(q["at"][1] for q in rows)
    for q in rows:
        q["at"] = [v - top for v in q["at"]]
    out["partials"] = rows
    # what is under the fundamental in the first 60 ms: the knock
    s = m[:int(.06 * SR)]
    S = np.abs(np.fft.rfft(s * np.hanning(len(s)), 1 << 16)) ** 2
    f = np.arange(len(S)) * SR / (1 << 16)
    out["knock"] = float(ears.db(S[(f > 30) & (f < 0.6 * f0)].sum()) - ears.db(S.sum())) if f0 > 100 else np.nan
    return out


def bar(m, guess):
    out = common(m)
    rows = []
    lines = {}
    for a, b, count in ((0.3, 2.0, 6), (0.01, 0.4, 14), (0.0, 0.06, 10)):
        for f, d in ears.modes(m, a, min(b, len(m) / SR), count, 0.4 * guess):
            skirt = 4 / (min(b, len(m) / SR) - a)              # the window's main lobe
            if not any(abs(f - g) < max(skirt, .01 * g) for g in lines):
                lines[f] = d
    for f in sorted(lines):
        l = follow(m, f, max(0.02, 4 / f))
        i = int(np.argmax(l[:SR // 5]))
        w = l[i:]
        rows.append({"f": f, "ratio": f / guess, "peak": float(l[i]), "t60": ears.t60(w, -2, 20), "late": ears.t60(w, -20, 20)})
    top = max(q["peak"] for q in rows)
    rows = [q | {"peak": q["peak"] - top} for q in rows if q["peak"] > top - 60]
    out["modes"] = rows
    return out


def blown(m, guess):
    m2 = np.stack([m, m], 1)
    r = ears.note(m2, 0.004, len(m) / SR, guess, False)
    e = ears.envelope(m, 10)
    held = m[int(.4 * SR):int(min(len(m) / SR - .3, 2.4) * SR)]
    k = np.flatnonzero(e > .7 * np.median(e[int(.4 * SR):-int(.3 * SR)]))[0]
    return common(m) | {"cents": r["cents"], "rest": r["rest"], "partial_db": [d for _, d in r["partials"]], "vibrato": r["vibrato"],
                        "speak_ms": 1000 * k / SR, "centroid": ears.centroid(held, 0, len(held) / SR), "rough": r["rough"]}


def tell(kind, name, note, r):
    print(f"{kind} {name} {note}  {n(r['lufs'])} LUFS  attack {n(r['attack_ms'])} ms  bright {' '.join(n(v, 0) for v in r['bright'])}"
          f"  level@{'/'.join(str(t) for t in TIMES)} {' '.join(n(v) for v in r['level'])}")
    print(f"    first 100 ms by octave 63..16k: {' '.join(n(v, 0) for v in r['bands'])}")
    if kind == "struck":
        p = r["partials"]
        print(f"    cents {n(r['cents'])}  B {n(r['B'], 2)}e-4  rest {n(r['rest'])}  knock {n(r['knock'])}")
        print(f"    partials @0.1 s: {' '.join(n(q['at'][1], 0) for q in p)}")
        print(f"    partials @1 s:   {' '.join(n(q['at'][3], 0) for q in p)}")
        print(f"    T60 early (.05-.55): {' '.join(n(q['early']) for q in p[:12])}")
        print(f"    T60 late  (2-6):     {' '.join(n(q['late']) for q in p[:12])}")
    elif kind == "bar":
        for q in r["modes"]:
            print(f"    {q['f']:8.1f} Hz  x{q['ratio']:6.3f}  {q['peak']:6.1f} dB  T60 {n(q['t60'], 2)} then {n(q['late'], 2)}")
    else:
        print(f"    cents {n(r['cents'])}  noise {n(r['rest'])}  speaks in {n(r['speak_ms'], 0)} ms  centroid {n(r['centroid'], 0)}  vibrato {n(r['vibrato'][0])} Hz {n(r['vibrato'][1], 0)} c")
        print(f"    partials: {' '.join(n(v, 0) for v in r['partial_db'])}")


def measure(kind, path, name, note, t0=0.0, held=1e9):
    m = cut(ears.load(path), t0, held)
    r = {"struck": struck, "bar": bar, "blown": blown}[kind](m, hz(note))
    tell(kind, name, note, r)
    if os.environ.get("YARD_JSON"):
        with open(os.environ["YARD_JSON"], "a") as f:
            f.write(json.dumps({"kind": kind, "name": name, "note": note} | r, default=float) + "\n")
    return r


if __name__ == "__main__":
    kind, path, name, note = sys.argv[1:5]
    measure(kind, path, name, note, *map(float, sys.argv[5:7]))

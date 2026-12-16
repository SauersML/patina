"""When was a strum struck? A trial: predict the sound from the moment before.   surprise.py SET...
What rings is a sum of slowly fading tones, and a linear predictor that has learned the time before a strum goes on predicting it. A new stroke it can't predict, even where the level
does not rise. For every strum of the 28 takes and the 64 single chords: found minus true first stroke, ms. The predictor is told a moment up to 40 ms off (at random, five times each).
Settings: order, learning time (s), and at what part of the rise in dB the stroke is taken to begin. A string struck again is damped 8 ms before its new stroke, as in all takes."""
import sys

import numpy as np
from scipy.signal import firwin, oaconvolve

sets, sys.argv = sys.argv[1:], sys.argv[:1]
import last_strums as S
from bench import CASES, SR, make

CUT = 4
rate = SR / CUT
low = firwin(127, 0.8 * rate / 2, fs=SR)
rng = np.random.default_rng(3)
BEFORE, AFTER = 0.06, 0.09


def thin(x):
    return oaconvolve(x, low, "same")[::CUT]


def surprise(y, told, order, learn):
    """error of the prediction in dB, a value a sample from told - BEFORE to told + AFTER"""
    a, b = int((told - BEFORE) * rate), int((told + AFTER) * rate)
    n = int(learn * rate)
    s = np.concatenate([np.zeros(max(0, n + order - a)), y[max(0, a - n - order) : b]])
    R = np.lib.stride_tricks.sliding_window_view(s, order + 1)
    A, v = R[:, :-1], R[:, -1]
    G = A[:n].T @ A[:n]
    G[np.diag_indices(order)] += 1e-7 * np.trace(G) / order + 1e-12
    e = (v - A @ np.linalg.solve(G, A[:n].T @ v[:n]))[n:] ** 2
    w = int(0.002 * rate)
    e = np.convolve(e, np.ones(w) / w, "full")[: len(e)]  # looks back only, so nothing is seen early
    return 10 * np.log10(e + 1e-14)


def begin(d, part):
    base = np.median(d[: int(0.02 * rate)])
    # the first rise that is worth it: up to 6 dB under the highest of what comes
    top = int(np.argmax(d > d.max() - 6))
    level = base + part * (d[top] - base)
    k = top
    while k > 0 and d[k] > level:
        k -= 1
    return k / rate - BEFORE, d[top] - base


SETTINGS = [(o, l) for o in (32, 64, 128) for l in (0.06, 0.12)]
PARTS = (0.3, 0.5, 0.7)
found, rise = {}, {}
for inst in sets:
    todo = []
    for name, (strums, key, which, semi) in S.TAKES.items():
        stay, old, _, _ = S.make_take(inst, strums, key, which, semi)
        y = thin(stay + sum(old))
        todo += [(y, t + 100 / SR, "first strum" if i == 0 else "later strum", f"{name} {t}") for i, (t, _, _) in enumerate(strums)]
    for case in CASES:
        _, stems, _, on, _, _ = make(inst, case)
        todo.append((thin(sum(stems)), min(on) / SR, "single", case))
    for y, true, kind, name in todo:
        row = []
        for told in true + np.append(rng.uniform(-0.04, 0.04, 4), 0):
            for o, l in SETTINGS:
                d = surprise(y, told, o, l)
                for p in PARTS:
                    t, r = begin(d, p)
                    v = 1000 * (told + t - true)
                    found.setdefault((o, l, p), {}).setdefault((inst, kind), []).append(v)
                    if (o, l, p) == (64, 0.12, 0.5):
                        row.append(f"{v:+.1f}")
                        rise.setdefault((inst, kind), []).append(r)
        if kind == "later strum":
            print(f"  {inst} {name:<22} " + " ".join(row), flush=True)
print("\nrise of the surprise at the stroke, dB, order 64, 0.12 s: lowest, middle")
for k, v in rise.items():
    print(f"  {k[0]} {k[1]:<12} {min(v):5.1f} {np.median(v):5.1f}")
print("\norder, learned s, part | first strums and single chords: middle, within 2 ms, 5 ms, worst | later strums: the same | later strums set by set: middle, worst")
for key, by in found.items():
    out = []
    for kinds in (("first strum", "single"), ("later strum",)):
        v = np.concatenate([np.array(x) for k, x in by.items() if k[1] in kinds])
        out.append(f"{np.median(v):+5.1f} {np.mean(np.abs(v) <= 2):4.0%} {np.mean(np.abs(v) <= 5):4.0%} {v[np.argmax(np.abs(v))]:+6.1f}")
    per = "  ".join(f"{i} {np.median(by[i, 'later strum']):+.1f} {max(by[i, 'later strum'], key=abs):+.1f}" for i in sets)
    print(f"  {key[0]:3d} {key[1]:.2f} {key[2]} | " + " | ".join(out) + " | " + per)

"""Six made-up singers, every move, every engine, against the singer singing
it there.

Written down before the first number (17 Dec 2026):
- "floor" is the same singer singing it there with another breath and other
  unevenness: nobody can ask for less.
- A new engine wins if, over the moves up to 100 cents and `tuned`, it is
  nearer to the truth than today's on the average of the singers in levels,
  colour, |mid1|, |air1|, |flutter| and |worst|, and for no singer worse than
  today's by more than 0.3 dB in levels or colour, or 1 dB in the others.
- Nothing asked, nothing changed: the take comes back to rounding.
"""
import json
import os
import sys
from concurrent.futures import ProcessPoolExecutor

import numpy as np

import engines as E
import measure as M
import voices as V

SR = 44100


def tuned(t):
    """What a correction does: the slow drift out, every note to its place,
    60 ms from one to the next."""
    drift = 25 * np.sin(2 * np.pi * 0.45 * t + 1) + 12 * np.sin(2 * np.pi * 1.3 * t)
    a = 0.5 + 0.5 * np.tanh((t - 1.1) / 0.015)
    b = 0.5 + 0.5 * np.tanh((t - 2.2) / 0.015)
    return -drift + 25 + a * (-60 - 25) + b * (120 + 60)


def const(c):
    return lambda t: np.full_like(np.asarray(t, float), c)


MOVES = {"+20": const(20), "-20": const(-20), "+50": const(50), "-50": const(-50),
         "+100": const(100), "-100": const(-100), "tuned": tuned,
         "+200": const(200), "-200": const(-200),
         "+300": const(300), "-300": const(-300), "-500": const(-500), "-700": const(-700)}
SMALL = ("+20", "-20", "+50", "-50", "+100", "-100", "tuned")
if os.environ.get("MOVES"):
    MOVES = {k: MOVES[k] for k in os.environ["MOVES"].split(",")}


def engines():
    e = {"today": lambda *a: E.psola(*a)}
    for spec in os.environ.get("HEADS", "head:").split(";"):
        nm, _, kw = spec.partition(":")
        kw = eval("dict(" + kw + ")")
        e[nm] = lambda *a, kw=kw: E.head(*a, **kw)
    return e


def one(job):
    name, mv = job
    move = MOVES[mv]
    x, ms, f0x, amp = V.voice(name, const(0))
    truth, _, f0t, _ = V.voice(name, move)
    other, _, _, _ = V.voice(name, move, seed=2)
    n = len(x)
    # voiced where the voice sounds
    on = np.flatnonzero(np.diff(np.concatenate([[0], (amp > 0.05).astype(int), [0]])))
    runs = [(a, b) for a, b in zip(on[::2], on[1::2]) if b - a > 0.05 * SR]
    vm = ms * SR
    rows = {"floor": M.compare(other, truth, f0t, amp)}
    for nm, eng in engines().items():
        y, info = eng(x, vm, runs, lambda p: move(np.asarray(p) / SR))
        rows[nm] = M.compare(y, truth, f0t, amp) | info
    return name, mv, rows


def main():
    jobs = [(s, m) for m in MOVES for s in V.SINGERS]
    x, ms, _, amp = V.voice("tenor", const(0))
    on = np.flatnonzero(np.diff(np.concatenate([[0], (amp > 0.05).astype(int), [0]])))
    runs = list(zip(on[::2], on[1::2]))
    for nm, eng in engines().items():
        y, _ = eng(x, ms * SR, runs, lambda p: 0.0 * np.asarray(p))
        print("nothing asked:", nm, "largest difference %.1e" % np.abs(y - x).max())
    with ProcessPoolExecutor(4) as ex:
        res = list(ex.map(one, jobs))
    keys = ["levels", "colour", "edges", "low1", "mid1", "mid2", "air1", "air2",
            "flutter", "worst", "air_level", "splices", "slip_ms"]
    print("%-6s %-8s %-10s " % ("move", "singer", "engine") + " ".join("%7s" % k[:7] for k in keys))
    tot = {}
    for name, mv, rows in res:
        for nm, r in rows.items():  # LIMIT
            if not os.environ.get("SHORT"):
                print("%-6s %-8s %-10s " % (mv, name, nm)
                      + " ".join("%7.2f" % r[k] if k in r else "      -" for k in keys))
            group = "small" if mv in SMALL else mv
            tot.setdefault((group, nm), []).append([abs(r[k]) for k in keys[:11]])
    print("\nmean of the sizes")
    for (g, nm), v in tot.items():
        print("%-6s %-8s %-10s " % (g, "all", nm) + " ".join("%7.2f" % z for z in np.mean(v, 0)))
    # for each engine, the singer it does worst against today's
    print("\nworst singer against today's, moves up to 100 cents")
    small = [r for r in res if r[1] in SMALL]
    for nm in list(small[0][2])[2:]:
        out = []
        for k in keys[:11]:
            per = {}
            for name, mv, rows in small:
                per.setdefault(name, []).append(abs(rows[nm][k]) - abs(rows["today"][k]))
            who = max(per, key=lambda q: np.mean(per[q]))
            out.append("%s %+.2f %s" % (k, np.mean(per[who]), who))
        print("%-10s" % nm, "; ".join(out))
    if len(sys.argv) > 1:
        json.dump(res, open(sys.argv[1], "w"))


if __name__ == "__main__":
    main()

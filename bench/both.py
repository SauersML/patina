"""The real code of every engine on made-up singers (against the singer singing
it there) and on real takes (against the take).

both.py ENG VOCADITO [first] [count]     the rule is in takes.py
"""
import csv
import os
import subprocess
import sys
import time
from concurrent.futures import ProcessPoolExecutor

import numpy as np
import soundfile as sf

import measure as M
import run as R
import voices as V

SR = 44100
HOP = 256
eng, voc = sys.argv[1:3]
first = int(sys.argv[3]) if len(sys.argv) > 3 else 1
count = int(sys.argv[4]) if len(sys.argv) > 4 else 12
NAMES = open("names.txt").read().split()
UNTIL = float(os.environ.get("UNTIL", "inf"))
T = os.environ.get("TMPDIR", "/tmp")
SIZES = eval(os.environ.get("SIZES", "[20, -50, 100, -100, 200, -200, 300, -300, -500, -700]"))
MADE = os.environ.get("MADE", "-20,+50,-100,tuned,+200,-200,+300,-500,-700").split(",")


def go(key, x, f0, cents):
    b = f"{T}/{os.getpid()}-{key}"
    n = len(x) // HOP + 2
    at = np.minimum(np.arange(n) * HOP, len(x) - 1)
    np.asarray(x, "<f4").tofile(b + ".x")
    np.asarray(f0[at], "<f4").tofile(b + ".f")
    np.asarray(cents(at / SR), "<f4").tofile(b + ".c")
    subprocess.run([eng, b + ".x", b + ".f", b + ".c", str(HOP), b], check=True)
    return {k: np.fromfile(f"{b}.{k}.f32", "<f4").astype(float) for k in NAMES}


def made(job):
    name, mv = job
    if time.time() > UNTIL:
        return "made", name, mv, {}
    move = R.MOVES[mv]
    x, _, f0, amp = V.voice(name, R.const(0))
    truth, _, f0t, _ = V.voice(name, move)
    other, _, _, _ = V.voice(name, move, seed=2)
    ys = go(f"{name}{mv}", x, np.where(amp > 0.05, f0, 0), move)
    rows = {"floor": M.compare(other, truth, f0t, amp)}
    for k, y in ys.items():
        rows[k] = M.compare(y, truth, f0t, amp)
    return "made", name, mv, rows


def real(job):
    i, c = job
    if time.time() > UNTIL:
        return "real", i, c, {}
    x, r = sf.read(f"{voc}/Audio/vocadito_{i}.wav")
    x = x if x.ndim == 1 else x.mean(1)
    assert r == SR
    x = x[:25 * SR]
    t, f = np.array([[float(a), float(b)] for a, b in
                     csv.reader(open(f"{voc}/Annotations/F0/vocadito_{i}_f0.csv"))]).T
    j = np.clip(np.searchsorted(t, np.arange(len(x)) / SR), 0, len(t) - 1)
    f0 = np.where(f[j] > 50, f[j], 0)
    on = (f0 > 0).astype(float)
    at = M.frames(f0, on, hop=0.02)
    A = M.ears(x)
    As = M.smooth(A, 21)
    P = [np.mean(p) for p in M.periodic(x, f0, at)]
    fr = np.clip(np.arange(len(A)) * int(0.002 * SR) + int(0.004 * SR), 0, len(x) - 1)
    h = on[fr] > 0
    # within 30 ms of where the voice begins or ends, and outside it
    near = np.convolve(h.astype(float), np.ones(31) / 31, "same")
    edge = (near > 0.01) & (near < 0.99)
    L = M.harmonics(x, f0, at)
    rows = {}
    for k, y in go(f"{i}{c}", x, f0, R.const(c)).items():
        B = M.ears(y)
        Bs = M.smooth(B, 21)
        d = Bs - As
        loud = np.maximum(As, Bs) > -45
        q = {"colour": np.mean(np.abs(d)[h][loud[h]]), "edges": np.mean(np.abs(d)[edge][loud[edge]]),
             "outside": np.mean(np.abs(d)[~h][loud[~h]]) if loud[~h].any() else 0.0,
             "air": np.mean(d[h][:, 17:][loud[h][:, 17:]]),
             "flutter": np.mean(np.std((B - Bs)[h], 0) - np.std((A - As)[h], 0))}
        # the harmonics against a line through the sung ones, in dB
        r = 2 ** (c / 1200)
        e = []
        for u, v in zip(M.harmonics(y, f0 * r, at), L):
            n = np.arange(1, len(u) + 1) * r
            w = np.interp(n, np.arange(1, len(v) + 1), v)
            ok = (w > w.max() - 45) & (n < len(v))
            e.append(np.mean(np.abs(u - w)[ok]))
        q["env"] = np.mean(e)
        for nm, a, b in zip(("low1", "low2", "mid1", "mid2", "air1", "air2"),
                            M.periodic(y, f0 * r, at), P):
            q[nm] = np.mean(a) - b
        rows[k] = q
    return "real", i, c, rows


def table(res, keys, sizes, names):
    print("%-8s %-10s " % ("move", "engine") + " ".join("%8s" % k[:8] for k in keys))
    for s in sizes:
        group = s if isinstance(s, tuple) else (s,)
        label = "small" if len(group) > 1 else str(s)
        rs = [r for _, _, m, r in res if m in group and r]
        for nm in names:
            v = [np.mean([abs(r[nm][k]) for r in rs]) for k in keys] if rs else []
            won = [sum(abs(r[nm][k]) < abs(r["today"][k]) for r in rs) for k in keys] if rs else []
            print("%-8s %-10s " % (label, nm) + " ".join("%8.3f" % x for x in v)
                  + ("" if nm in ("today", "floor") else "   nearer in " + " ".join("%d" % w for w in won) + " of %d" % len(rs)))


def signed(res, keys, sizes, names):  # SIGNED
    print("with their signs")
    for s in sizes:
        rs = [r for _, _, m, r in res if m == s and r]
        for nm in names:
            print("%-8s %-10s " % (s, nm) + " ".join("%8.3f" % np.mean([r[nm][k] for r in rs]) for k in keys))


def main():
    jobs = [("made", (s, m)) for m in MADE for s in V.SINGERS] if first == 1 else []
    jobs += [("real", (i, c)) for i in range(first, first + count) for c in SIZES]
    with ProcessPoolExecutor(4) as ex:
        res = list(ex.map(call, jobs))
    if first == 1:
        m = [r for r in res if r[0] == "made"]
        print("made-up singers against the truth; done", sum(bool(r[3]) for r in m), "of", len(m))
        print("the smallest anyone can ask for is the row floor")
        table(m, ["levels", "colour", "edges", "low1", "mid1", "mid2", "air1", "air2", "flutter", "worst", "air_level"],
              [("-20", "+50", "-100", "tuned")] + [m for m in MADE if m not in ("-20", "+50", "-100", "tuned")], ["floor"] + NAMES)
    r = [r for r in res if r[0] == "real"]
    print("real takes", first, "to", first + count - 1, "against the take; done", sum(bool(q[3]) for q in r), "of", len(r))
    table(r, ["env", "air", "flutter", "mid1", "air1", "edges", "outside", "colour", "low1", "mid2", "air2"],
          [(20, -50, 100, -100)] + SIZES, NAMES)
    signed(r, ["air", "flutter", "low1", "mid1", "mid2", "air1", "air2"], SIZES, NAMES)


def call(j):
    try:
        return (made if j[0] == "made" else real)(j[1])
    except Exception as e:
        print("failed:", j, repr(e)[:200], flush=True)
        return j[0], *j[1], {}


if __name__ == "__main__":
    main()

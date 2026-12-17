"""Where in the spectrum and in time a moved voice leaves the truth."""
import sys

import numpy as np

import engines as E
import measure as M
import run as R
import voices as V

SR = 44100
for name, mv in [a.split(",") for a in sys.argv[1:]]:
    move = R.MOVES[mv]
    x, ms, _, amp = V.voice(name, R.const(0))
    truth, _, f0t, _ = V.voice(name, move)
    on = np.flatnonzero(np.diff(np.concatenate([[0], (amp > 0.05).astype(int), [0]])))
    runs = list(zip(on[::2], on[1::2]))
    B = M.smooth(M.ears(truth), 21)
    fr = np.arange(len(B)) * int(0.002 * SR) + int(0.004 * SR)
    held = amp[np.clip(fr, 0, len(amp) - 1)] >= 0.999
    print(name, mv, "\nlevel    ", " ".join("%5.0f" % v for v in B[held].mean(0)))
    A0 = M.smooth(M.ears(x), 21)
    print("take-true", " ".join("%5.1f" % v for v in (A0[:len(B)] - B)[held].mean(0)))
    for nm, eng in R.engines().items():
        y, info = eng(x, ms * SR, runs, lambda p: move(np.asarray(p) / SR))
        A = M.smooth(M.ears(y), 21)[:len(B)]
        print("%-9s" % nm, " ".join("%5.1f" % v for v in (A - B)[held].mean(0)))
        e = np.abs(A - B).mean(1)
        e[~held & (np.maximum(A, B).max(1) < -40)] = 0
        w = np.argsort(e)[::-1]
        pick = []
        for i in w:
            if all(abs(i - j) > 20 for j in pick):
                pick.append(i)
            if len(pick) == 8:
                break
        print("   worst places (s: dB):", ", ".join("%.3f: %.1f" % (i * 0.002, e[i]) for i in pick), info)

"""What a change does to the first 100 ms after a strum's first stroke.   after_stroke.py NAME=BOX,NAME=BOX,... SET...
The 28 takes of last_strums.py, every program with the times it hears itself. dB; the first two: the error's worst 20 ms under all that sounds, so lower is better.
  old    a note of an earlier strum is muted: what is wrong while the next strum begins (only strums that aren't changed themselves)
  own    a note of this very strum is muted: is its attack gone, and nothing else?  (its pick noise stays in the recording, so this never gets very low)
  moved  a note of this very strum is moved: mean difference in level from the strum really played that way, in windows of 23 ms; lower is better"""
import sys

import numpy as np

boxes = dict(p.split("=") for p in sys.argv.pop(1).split(","))
sets = sys.argv[1:]
sys.argv[1:] = [next(iter(boxes.values()))] * 2
import last_bench as L
import last_strums as S
from bench import SR, hz

SPAN = 4410


def cells(x):
    n, h = 1024, 128
    p = np.abs(np.fft.rfft(np.lib.stride_tricks.sliding_window_view(np.pad(x, (n // 2, n)), n)[::h] * np.hanning(n), axis=1)) ** 2
    f = np.arange(p.shape[1]) * SR / n
    k = np.unique(np.searchsorted(f, np.concatenate([np.arange(60, 700, 60.0), 700 * 2 ** (np.arange(0, 21) / 6)])))
    return np.stack([p[:, a:b].sum(1) for a, b in zip(k[:-1], k[1:])], 1)


def near(y, true):
    a, b = cells(y), cells(true)
    floor = np.maximum(np.maximum(a, b).max(1, keepdims=True) * 1e-4, 1e-12)
    d = np.abs(10 * np.log10((a + floor) / (b + floor)))
    return float(d[np.maximum(a, b) > floor].mean())


def one(inst, name):
    strums, key, which, semi = S.TAKES[name]
    stay, old, new, on = S.make_take(inst, strums, key, which, semi)
    x, true, out = stay + sum(old), stay + sum(new), []
    for box in boxes.values():
        L.BOX = box
        ear = S.hear_take(x, strums)
        mine = [i for i, e in enumerate(ear) if abs(12 * np.log2(e[2] / hz(key))) < 0.6]
        ks = [min(mine, key=lambda i: abs(ear[i][0] - o)) for o in on]
        moved, muted = S.edit_take(box, x, ear, ks, 100 * semi, 1), S.edit_take(box, x, ear, ks, 0, 0)
        ring, own, off = [], [], []
        for i, (t, _, _) in enumerate(strums):
            a = int(t * SR) + 100
            if i in which:
                own.append(S.worst(muted, stay, x, a, a + SPAN))
                off.append(near(moved[a - 441 : a + SPAN], true[a - 441 : a + SPAN]))
            elif any(np.sum(s[a - 2646 : a] ** 2) > 0 for s in old):
                ring.append(S.worst(muted, stay, x, a, a + SPAN))
        out.append([max(ring, default=np.nan), max(own), float(np.mean(off))])
    print(f"{name:<16}" + "".join("".join(f"{v:7.1f}" if j < 2 else f"{v:7.2f}" for v in r) for j, r in enumerate(np.array(out).T)), flush=True)
    return np.array(out).T


for inst in sets:
    print(f"{inst:<16}" + "".join(f"{n:>7}" for n in boxes) * 3 + "     (old, own, moved)", flush=True)
    R = np.array([one(inst, t) for t in S.TAKES])
    print(f"{'mean':<16}" + "".join("".join(f"{v:7.2f}" for v in r) for r in np.nanmean(R, 0)) + "\n", flush=True)

"""How far off are the times the tuner hears?   how_far_off.py BOX SET...
Every note of the 28 takes with several strums and of the 16 single chords: heard minus true start, ms, in the order the strings are struck.
A stem's attack is at its sample 100, where it reaches 2 % of its peak. "+" behind a number: that note begins a later strum."""
import sys

import numpy as np

sys.argv.insert(2, sys.argv[1])  # last_strums reads two programs
import last_bench as L
import last_strums as S
from bench import CASES, SR, hz, make

L.BOX = sys.argv[1]
same = lambda e, m: abs(12 * np.log2(e[2] / hz(m))) < 0.6
every = {}


def off(ear, m, on):
    mine = [e for e in ear if same(e, m) and abs(e[0] - on) < 0.1 * SR]
    return (min(mine, key=lambda e: abs(e[0] - on))[0] - on) / SR * 1000 if mine else None


def said(name, inst, rows):
    print(f"  {name:<16}" + " | ".join(" ".join("  --" if v is None else f"{v:+4.0f}" for v in r) for r in rows), flush=True)
    for k, r in enumerate(rows):
        for j, v in enumerate(r):
            if v is not None:
                every.setdefault((inst, "first strum" if k == 0 else "later strum", j), []).append(v)


for inst in sys.argv[3:]:
    print(f"{inst}: heard minus true, ms, string by string; | between strums", flush=True)
    for name, (strums, key, which, semi) in S.TAKES.items():
        stay, old, new, on = S.make_take(inst, strums, key, which, semi)
        ear = S.hear_take(stay + sum(old), strums)
        said(name, inst, [[off(ear, m, int((t + S.MS[j] / 1000) * SR) + 100) for j, m in enumerate(struck)] for t, struck, _ in strums])
        print(f"{'':18}{len(ear)} notes heard, {sum(len(s) for _, s, _ in strums)} struck")
    for case in CASES:
        keys, stems, new, on, k, semi = make(inst, case)
        said(case, inst, [[off(L.hear(sum(stems), keys), m, o) for m, o in zip(keys, on)]])
print("\nall together: how many, middle, 10 and 90 percent, earliest and latest, ms")
for k in sorted(every):
    v = np.array(every[k])
    print(f"  {k[0]} {k[1]}, string {k[2] + 1}: {len(v):3d}  {np.median(v):+5.1f}  {np.percentile(v, 10):+5.1f} {np.percentile(v, 90):+5.1f}  {v.min():+5.1f} {v.max():+5.1f}")
v = np.abs(np.concatenate([np.array(x) for x in every.values()]))
print(f"  every note: {len(v)}, within 2 ms {np.mean(v <= 2):.0%}, within 5 ms {np.mean(v <= 5):.0%}, more than 10 ms off {np.mean(v > 10):.0%}, more than 20 {np.mean(v > 20):.0%}")

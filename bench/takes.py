"""Real singing (vocadito, CC BY 4.0) moved by two builds of the tuner. No
truth here: what a move should leave alone is held against the take itself.

takes.py OLD NEW VOCADITO OUT [count] [first]

Written down before any of these takes was measured (17 Dec 2026):
- Takes 1 to 12 choose (the filter's length, the edges). Takes 13 to 40
  confirm, once, with the finished build.
- What counts are the moves up to a semitone and scale=chromatic: the next
  note of a major or minor scale is at most a semitone away, so an ordinary
  correction moves no further. Every size is printed in a row of its own.
- The new build is better if on the confirming takes, over those moves, it is
  nearer to the take on the average and in more than half of the takes in
  env, |air|, |flutter|, |mid1| and |air1|; if edges are not worse than
  today's on the average; and if jitter (0.05 %), shimmer (0.05 dB) and the
  notes' error (0.5 cents) are not worse by more than that.
- Where a larger move is worse than today's in env or edges, it is said so.
"""
import csv
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

import numpy as np
import soundfile as sf

import measure as M

SR = 44100
UNTIL = float(os.environ.get("UNTIL", "inf"))  # begin nothing new after it
MOVES = ["pitch=+0.2", "pitch=-0.5", "pitch=+1", "pitch=-1", "scale=chromatic", "pitch=+3", "pitch=-5"]
old, new, voc, out = sys.argv[1:5]
count = int(sys.argv[5]) if len(sys.argv) > 5 else 12
first = int(sys.argv[6]) if len(sys.argv) > 6 else 1


def load(p):
    x, r = sf.read(p)
    x = x if x.ndim == 1 else x.mean(1)
    assert r == SR, r
    return x


def held(i, n):
    """f0 and a mask of the held voice, from the marks made by hand."""
    t, f = [], []
    for row in csv.reader(open(f"{voc}/Annotations/F0/vocadito_{i}_f0.csv")):
        t.append(float(row[0]))
        f.append(float(row[1]))
    t, f = np.array(t), np.array(f)
    s = np.arange(n) / SR
    j = np.clip(np.searchsorted(t, s), 0, len(t) - 1)
    return np.maximum(f[j], 0), (f[j] > 50).astype(float)


def numbers(text):
    r = {}
    m = re.search(r"envelope distance from the take ([\d.]+)", text)
    r["env"] = float(m[1]) if m else np.nan
    for k, pat in [("jit", r"jitter ([\d.]+)% -> ([\d.]+)%"), ("shim", r"shimmer ([\d.]+) -> ([\d.]+)"),
                   ("hnr", r"HNR ([\d.-]+) -> ([\d.-]+)")]:
        m = re.search(pat, text)
        r[k] = float(m[2]) - float(m[1]) if m else np.nan
    m = re.search(r"correlation with the take ([\d.-]+) \(worst ([\d.-]+)", text)
    r["breath"] = float(m[1]) if m else np.nan
    m = re.search(r"mean \|error\| ([\d.]+) cents", text)
    r["cents"] = float(m[1]) if m else np.nan
    return r


def one(job):
    i, mv = job
    if time.time() > UNTIL:
        return i, mv, {}
    x = load(f"{voc}/Audio/vocadito_{i}.wav")
    f0, on = held(i, len(x))
    at = M.frames(f0, on, hop=0.02)
    A = M.ears(x)
    As = M.smooth(A, 21)
    base = M.periodic(x, f0, at)
    rows = {}
    for nm, exe in (("today", old), ("new", new)):
        o = f"{out}/{i} {mv.replace('=', '_')} {nm}.wav"
        t0 = time.time()
        r = subprocess.run([exe, f"{voc}/Audio/vocadito_{i}.wav", mv, "--out", o],
                           capture_output=True, text=True)
        if r.returncode:
            print("failed:", i, mv, nm, r.stderr[-300:])
            continue
        q = numbers(r.stdout)
        q["secs"] = time.time() - t0
        y = load(o)[:len(x)]
        y = np.pad(y, (0, len(x) - len(y)))
        B = M.ears(y)
        n = min(len(A), len(B))
        Bs = M.smooth(B, 21)
        fr = np.clip(np.arange(n) * int(0.002 * SR) + int(0.004 * SR), 0, len(x) - 1)
        h = on[fr] > 0
        d = (Bs - As)[:n]
        loud = np.maximum(As, Bs)[:n] > -45
        q["colour"] = np.mean(np.abs(d)[h][loud[h]])
        q["edges"] = np.mean(np.abs(d)[~h][loud[~h]]) if (loud[~h]).any() else np.nan
        q["air"] = np.mean(d[h][:, 17:][loud[h][:, 17:]])
        q["flutter"] = np.mean(np.std((B[:n] - Bs[:n])[h], 0) - np.std((A[:n] - As[:n])[h], 0))
        st = float(mv.split("=")[1]) if mv.startswith("pitch") else 0.0
        p = M.periodic(y, f0 * 2 ** (st / 12), at)
        for k, a, b in zip(("low1", "low2", "mid1", "mid2", "air1", "air2"), p, base):
            q[k] = np.mean(a) - np.mean(b)
        rows[nm] = q
        if not (i in (2, 9) and mv in MOVES[:5]):
            os.truncate(o, 0)
    return i, mv, rows


def main():
    jobs = [(i, mv) for i in range(first, first + count) for mv in MOVES]
    with ThreadPoolExecutor(4) as ex:
        res = list(ex.map(one, jobs))
    print("takes with both builds:", sum(len(r) == 2 for _, _, r in res), "of", len(res))
    keys = ["env", "colour", "edges", "air", "flutter", "low1", "mid1", "mid2", "air1", "jit",
            "shim", "hnr", "breath", "cents", "secs"]
    print("%-16s %-6s " % ("move", "build") + " ".join("%7s" % k for k in keys))
    for mv in MOVES:
        for nm in ("today", "new"):
            v = [r[nm] for _, m, r in res if m == mv and nm in r]
            print("%-16s %-6s " % (mv, nm) + " ".join("%7.3f" % np.nanmean([q[k] for q in v]) for k in keys))
        both = [r for _, m, r in res if m == mv and len(r) == 2]
        print("%-16s %-6s " % ("", "takes+") + " ".join(
            "%7s" % ("%d/%d" % (sum(abs(r["new"][k]) < abs(r["today"][k]) for r in both), len(both)))
            for k in keys))


if __name__ == "__main__":
    main()

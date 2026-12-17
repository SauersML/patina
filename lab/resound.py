"""resound.py FOLDER: lab only. Patina's own samples of a take (late.c has kept them) against what was recorded of them: does the recording follow them
exactly outside the holes, and at every hole: did Patina's sound go on underneath, or did it stand still there with the song?"""
import os
import re
import subprocess
import sys

import numpy as np

from holes import RATE, holes

out = sys.argv[1]
b = np.loadtxt(os.path.join(out, "blocks.csv"), delimiter=",", ndmin=2)
own = np.fromfile(os.path.join(out, "samples.f32"), np.float32)
own = own[: len(own) // 2 * 2].reshape(-1, 2)
film = os.path.join(out, "film.mov")
raw = subprocess.run(["ffmpeg", "-v", "error", "-i", film, "-map", "0:a", "-f", "f32le", "-ar", str(RATE), "-ac", "2", "-"], capture_output=True, check=True).stdout
rec = np.frombuffer(raw, np.float32).reshape(-1, 2)
marks = __import__("json").load(open(os.path.join(out, "marks.json")))
began = marks["began"] + (marks.get("late") or 0)
if os.path.exists(os.path.join(out, "dry.txt")):
    print("the output ran dry %s times, from the start of the program on" % open(os.path.join(out, "dry.txt")).read().strip())
print("Patina's own: %.2f s, %d blocks with %.2f s; recorded: %.2f s" % (len(own) / RATE, len(b), b[:, 4].sum() / RATE, len(rec) / RATE), flush=True)

first = np.concatenate([[0], np.cumsum(b[:, 4])])[:-1]  # where in its own samples each block begins
due = b[:, 2]
W, R = 16384, 6000  # so long a piece, looked for so far to both sides
A, B = own.mean(axis=1).astype(np.float64), rec.mean(axis=1).astype(np.float64)
found = holes(film)
bad = np.zeros(len(B) + 1, np.int64)
for a, n in found:
    bad[max(a - 200, 0): a + n + 200] = 1
bad = np.concatenate([[0], np.cumsum(bad)])


def piece(at, guess):
    """The place in Patina's own samples (with a fraction) of the recording's W samples from `at`, how loud, and what is left over."""
    x = B[at: at + W]
    lo = int(guess) - R
    if lo < 0 or lo + W + 2 * R > len(A) or np.sqrt(np.mean(x * x)) < 1e-4:
        return None
    y = A[lo: lo + W + 2 * R]
    size = 1 << 16
    c = np.fft.irfft(np.fft.rfft(y, size) * np.conj(np.fft.rfft(x, size)), size)[: 2 * R + 1]
    energy = np.concatenate([[0], np.cumsum(y * y)])
    c = c / np.sqrt(np.maximum(energy[W: W + 2 * R + 1] - energy[: 2 * R + 1], 1e-12) * np.sum(x * x))
    k = int(np.argmax(c))
    if not 0 < k < 2 * R:
        return None
    p = (c[k - 1] - c[k + 1]) / (2 * (c[k - 1] - 2 * c[k] + c[k + 1]))
    place = lo + k + p
    # (moved by the fraction in the spectrum, with room at both ends; then what a plain factor leaves over)
    lo2, more = lo + k - 512, W + 1024
    if lo2 < 0 or lo2 + more > len(A):
        return None
    f = np.fft.rfftfreq(more)
    z = np.fft.irfft(np.fft.rfft(A[lo2: lo2 + more]) * np.exp(2j * np.pi * f * p), more)[512: 512 + W]
    z, x = z[256:-256], x[256:-256]
    g = np.dot(z, x) / np.dot(z, z)
    return place, g, 10 * np.log10(np.sum((x - g * z) ** 2) / np.sum(x * x)), c[k]


late = None
seen = []
for at in range(0, len(B) - W, W // 2):
    if bad[at + W] - bad[at]:
        continue
    i = np.searchsorted(due, began + at / RATE)
    if not 0 < i < len(due):
        continue
    guess = first[i] - (due[i] - began - at / RATE) * RATE
    got = piece(at, guess if late is None else guess + late)
    if got and got[3] > 0.9:
        late = got[0] - guess
        seen.append((at, got[0], got[1], got[2], got[3]))
seen = np.array(seen)
if not len(seen):
    raise SystemExit("NOTHING FOUND AGAIN")
off = seen[:, 1] - seen[:, 0]
print("found again: %d pieces of %.2f s; how alike: middle %.5f, least %.5f; left over: middle %.1f dB, worst %.1f dB; loudness x %.4f (%.4f to %.4f)" % (
    len(seen), W / RATE, np.median(seen[:, 4]), seen[:, 4].min(), np.median(seen[:, 3]), seen[:, 3].max(), np.median(seen[:, 2]), seen[:, 2].min(), seen[:, 2].max()))
print("the recording against Patina's own samples: it begins at %.1f ms of them and ends %.1f ms further back than without a stop" % (
    1000 * off[0] / RATE, 1000 * (off[0] - off[-1]) / RATE), flush=True)
steps = np.abs(np.diff(off))
jumps = [(seen[i + 1][0] / RATE, off[i + 1] - off[i]) for i in np.nonzero(steps > 2)[0]]
print("from one piece to the next the place moves by at most %.2f samples; over 2 samples: %d times %s" % (
    steps.max() if len(steps) else 0, len(jumps), ["%.2f s: %+.0f" % j for j in jumps[:12]]))
# Every single sample, with one and the same shift for the whole take: nothing left out, nothing twice, nothing moved, or it shows here
shift = int(round(np.median(off)))
a, e = max(0, -shift), min(len(rec), len(own) - shift)
d = np.abs(rec[a:e].astype(np.float64) - np.clip(own[a + shift: e + shift], -1, 1)).max(axis=1) * 32768
wrong = np.nonzero(d > 2)[0]
runs = np.split(wrong, np.nonzero(np.diff(wrong) > 480)[0] + 1) if len(wrong) else []
print("SAMPLE BY SAMPLE, shifted by %d: %.2f s of %.2f s compared; differs by at most %.1f steps of 16 bits, by more than 2 in %d samples, in %d places %s" % (
    shift, (e - a) / RATE, len(rec) / RATE, d.max(), len(wrong), len(runs), ["%.3f s, %.1f ms" % ((r[0] + a) / RATE, 1000 * (r[-1] - r[0] + 1) / RATE) for r in runs[:12]]), flush=True)
print("AT EVERY HOLE (holes with nothing found again between them are taken together)")
groups = []
for a, n in found:
    if groups and not ((seen[:, 0] >= groups[-1][-1][0] + groups[-1][-1][1]) & (seen[:, 0] + W <= a)).any():
        groups[-1].append((a, n))
    else:
        groups.append([(a, n)])
goes_on = stood = 0
for g in groups:
    before, after = seen[seen[:, 0] + W <= g[0][0]], seen[seen[:, 0] >= g[-1][0] + g[-1][1]]
    if not len(before) or not len(after):
        print("   %8.3f s: too near the end" % (g[0][0] / RATE))
        continue
    moved = (before[-1][1] - before[-1][0]) - (after[0][1] - after[0][0])
    whole = sum(n for _, n in g)
    goes_on += whole - moved
    stood += moved
    print("   %8.3f s: %d holes, %6.1f ms of silence; Patina's song stood still for %6.1f ms of it" % (g[0][0] / RATE, len(g), 1000 * whole / RATE, 1000 * moved / RATE))
if not found:
    print("   there is none")
print("TOGETHER: for %.0f ms Patina's sound went on underneath and could be put back exactly; for %.0f ms the song itself stood still" % (
    1000 * goes_on / RATE, 1000 * stood / RATE))

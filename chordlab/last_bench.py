"""The 16 chords through the Rust, told only which chord it is, as a song tells it.   last_bench.py BOX SET...
Mean dB from the chord really played that way: unchanged, edited by the older version (Python), edited by the Rust, and the
best this kind of edit can do (the note alone, moved by the Rust). muted: from the chord without the note.
others: what the partials of the notes nobody changed moved, r.m.s. and worst, where no changed partial is within 12 Hz."""
import os, subprocess, sys, tempfile, numpy as np
from bench import *
BOX, T = sys.argv[1] if len(sys.argv) > 1 else "", tempfile.mkdtemp()

def call(*a):
    r = subprocess.run([BOX, *map(str, a)], capture_output=True, text=True); assert r.returncode == 0, r.stderr
    return r.stdout
def hear(x, keys):
    x.astype("<f4").tofile(T + "/x")
    got = [tuple(map(float, l.split())) for l in call("hear", T + "/x", SR, "0:" + ",".join(map(str, keys))).splitlines()]
    assert len(got) == len(keys), (keys, got)
    return sorted(got, key=lambda v: v[2])
def change(x, notes, k, cents, gain):
    """notes: (on, off, f0, B)"""
    x.astype("<f4").tofile(T + "/x")
    call("change", T + "/x", SR, T + "/y", *(f"{int(a)} {int(b)} {f} {B} {cents if i == k else 0} {gain if i == k else 1}" for i, (a, b, f, B) in enumerate(notes)))
    return np.fromfile(T + "/y", "<f4").astype(float)
def chord(inst, case, old=True):
    """Everything there is to hear about one chord. The older version (Python) takes most of the time."""
    keys, stems, new, on, k, semi = make(inst, case); cents = 100.0 * semi
    x = sum(stems); gone = x - stems[k]; ear = hear(x, keys)
    notes = [Note(o - 10, len(x), hz(m), 1e-4) for o, m in zip(on, keys)]; refine(x, notes)
    c = dict(x=x, true=gone + new, gone=gone, ear=ear, notes=notes, k=k, cents=cents,
             new=change(x, ear, k, cents, 1), mute=change(x, ear, k, 0, 0), best=gone + change(stems[k], [ear[k]], 0, cents, 1))
    if old:
        fit = operate(x[:, None], notes); c.update(old=edit(fit, {k: (cents, 1.0)})[:, 0], old_mute=edit(fit, {k: (0.0, 0.0)})[:, 0])
    return c
def others(c):
    n = c["notes"]; k = c["k"]; h = np.arange(1, 60); mine = n[k].law(h); mine = np.concatenate([mine, mine * 2 ** (c["cents"] / 1200)])
    f = np.concatenate([q.law(h) for j, q in enumerate(n) if j != k]); f = f[f < 4000]; f = f[np.min(np.abs(f[:, None] - mine[None]), 1) > 12]
    if not len(f): return np.nan, np.nan                                        # an octave: every partial of the others lies on a changed one
    a, b = level(c["x"], f), level(c["new"], f); d = (b - a)[a > a.max() - 40]
    return float(np.sqrt(np.mean(d ** 2))), float(np.abs(d).max())

if __name__ == "__main__":
    for inst in sys.argv[2:]:
        R = []; print(f"{inst:<14}{'unchanged':>10}{'older':>7}{'rust':>7}{'best':>7}{'muted':>7}{'older':>7}{'others':>8}{'worst':>7}   heard: ms, cents off", flush=True)
        for c in CASES:
            v = chord(inst, c); o = others(v)
            r = [dist(v[q], v["true"]) for q in ("x", "old", "new", "best")] + [dist(v["mute"], v["gone"]), dist(v["old_mute"], v["gone"]), *o]; R.append(r)
            print(f"{c:<14}" + "".join(f"{q:{w}.2f}" for q, w in zip(r, (10, 7, 7, 7, 7, 7, 8, 7))) + "   " + " ".join(f"{(e[0] - n.on) / SR * 1000:+.0f}ms {1200 * np.log2(e[2] / n.f0):+.1f}c" for e, n in zip(v["ear"], v["notes"])), flush=True)
        print(f"{'mean':<14}" + "".join(f"{q:{w}.2f}" for q, w in zip(np.nanmean(R, 0), (10, 7, 7, 7, 7, 7, 8, 7))) + "\n", flush=True)

"""The files to listen to, edited by the Rust, all of a folder at one gain.   last_wavs.py BOX OUT SET...
SET: ps pn pg pf, patina's own notes, need no recording. rp rg (Iowa) and gs (GuitarSet) are recordings: only on the Mac.
The played strum has more notes than a song line takes, so there the notes are given and not heard."""
import os, sys, numpy as np
from scipy.io import wavfile
import last_bench as L
from operate import *
from bench import dist, hz

def write(folder, files):
    os.makedirs(folder, exist_ok=True); g = 0.5 / max(np.abs(v).max() for v in files.values())
    for name, v in files.items(): wavfile.write(f"{folder}/{name}.wav", SR, np.round(v * g * 32767).astype(np.int16))
    top = {n: 20 * np.log10(np.sqrt(np.mean((v * g) ** 2))) for n, v in files.items()}
    print(os.path.basename(folder), " ".join(f"{n} {v:.1f}" for n, v in top.items()), "dB r.m.s.", flush=True)

out, sets = sys.argv[2], sys.argv[3:]
for inst, case, name in (
    ("ps", "open4", "patina-guitar-D-to-Dminor"), ("pn", "minor-strum", "patina-nylon-major-to-minor"), ("pg", "minor-strum", "patina-piano-major-to-minor"),
    ("pf", "open4", "patina-felt-D-to-Dminor"), ("pg", "octave", "weak-spot-patina-piano-octave"), ("rp", "minor-strum", "real-piano-major-to-minor"),
    ("rg", "minor-strum", "real-guitar-major-to-minor"), ("rg", "open4", "real-guitar-D-to-Dminor"), ("rp", "octave", "weak-spot-real-piano-octave"),
):
    if inst not in sets: continue
    c = L.chord(inst, case)
    write(f"{out}/{name}", {"1-before": c["x"], "2-after": c["new"], "3-really-played": c["true"], "4-best-possible": c["best"], "5-muted": c["mute"], "6-really-without": c["gone"], "7-after-older-version": c["old"], "8-muted-older-version": c["old_mute"]})
    print(f"   from the really played one: before {dist(c['x'], c['true']):.1f}, older {dist(c['old'], c['true']):.1f}, now {dist(c['new'], c['true']):.1f}, best {dist(c['best'], c['true']):.1f} dB", flush=True)

if "gs" not in sets: sys.exit()
# one played strum (GuitarSet), a channel a string: E major to E minor
from strum import load
from take import start
s, strings = load("00_SS1"); a, b = int(7.0 * SR), int(8.4 * SR); s = s[a:b]; x = s.sum(1); ns = []
for q, l in enumerate(strings):
    for t, d, p in l:
        on, off = int(t * SR) - a, int((t + d) * SR) - a
        if off > 2000 and on < b - a - 4000:
            n = Note(max(on, 0), min(off, b - a), hz(p), 5e-5); n.string, n.key = q, p; ns.append(n)
for n in ns:
    if n.on > 0: n.on = max(0, start(x, n, [o for o in ns if o is not n and o.on < n.on + 3000 and o.off > n.on], max(0, n.on - 1200), n.on + 1800))
    o = [m for m in ns if m is not n and m.on < n.off and m.off > n.on]
    z = [Note(max(n.on, *[m.on for m in o if m.on < n.on + 3000] or [0]), n.off, n.f0, n.B)] + [Note(0, len(x), m.f0, m.B) for m in o]
    refine(x, z); n.f0, n.B = z[0].f0, z[0].B
k = min(range(len(ns)), key=lambda i: abs(ns[i].key - 56) + (0 if ns[i].on > 2000 else 5))
of = lambda l: [(n.on, n.off, n.f0, n.B) for n in l]
own = s[:, ns[k].string]; mine = [n for n in ns if n.string == ns[k].string]; j = mine.index(ns[k]); rest = x - own
old = operate(x[:, None], ns)
f = {"1-before": x, "2-after": L.change(x, of(ns), k, -100, 1), "3-best-possible": rest + L.change(own, of(mine), j, -100, 1), "4-muted": L.change(x, of(ns), k, 0, 0),
     "5-really-without": rest + L.change(own, of(mine), j, 0, 0), "6-after-older-version": edit(old, {k: (-100.0, 1.0)})[:, 0]}
write(f"{out}/played-strum-E-to-Eminor", f)
print(f"   {len(ns)} notes; from the same edit on that string alone: before {dist(x, f['3-best-possible']):.1f}, older {dist(f['6-after-older-version'], f['3-best-possible']):.1f}, now {dist(f['2-after'], f['3-best-possible']):.1f} dB")

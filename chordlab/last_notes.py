"""Patina's own single notes, for a check on sounds that no setting was chosen on: rendered here, cut into own.npz.
    last_notes.py PATINA"""
import subprocess, sys, numpy as np
from scipy.io import wavfile
from scipy.signal import resample_poly
NAMES = "C C# D D# E F F# G G# A A# B".split()
out = {}
for code, track, lo, hi in (("ps", "guitar=steel", 40, 76), ("pn", "guitar=nylon", 40, 76), ("pg", "piano", 36, 84), ("pf", "piano=felt", 36, 84)):
    # note k starts at 1 + 5 k seconds
    line = "R:1 " + " ".join(f"{NAMES[m % 12]}{m // 12 - 1}:4.0@0.9 R:1.0" for m in range(lo, hi + 1))
    open(f"{code}.song", "w").write(f"bpm 60\ngate 1\ntail 2\nautomate reverb_wet\n0\ntrack it {track}\n{line}\n")
    subprocess.run([sys.argv[1], "--play", f"{code}.song", "--render", f"{code}.wav", "--no-normalize"], check=True, stdout=subprocess.DEVNULL)
    sr, x = wavfile.read(f"{code}.wav")
    x = x.astype(np.float64).mean(1); x *= 0.5 / np.abs(x).max()
    for k, m in enumerate(range(lo, hi + 1)):
        a = int((1 + 5 * k) * sr); y = x[a - 480:a + int(3.2 * sr)]
        y = y if sr == 44100 else resample_poly(y, 147, 160)
        e = np.abs(y); on = int(np.argmax(e > 0.02 * e.max()))
        out[f"{code}-{m}"] = y[max(0, on - 100):][:3 * 44100].astype(np.float32)
    assert sr in (44100, 48000), sr
    print("patina's own", code, hi - lo + 1, "notes,", sr, "Hz", flush=True)
np.savez("own.npz", **out)

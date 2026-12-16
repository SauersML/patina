"""All real single notes in one file: onset at sample 100, 3 s, rumble filtered."""
import numpy as np, os
import scalpel as S
from scipy.signal import butter, sosfiltfilt
HP = butter(4, 55, 'high', fs=44100, output='sos'); out = {}
for inst, ks in (("rp", range(36, 77)), ("rg", range(50, 78))):
    for m in ks:
        s = "E" if m < 48 else "D" if m < 55 else "G" if m < 60 else "B" if m < 64 else "_E"
        p = f"real/piano-mf-{m}.npy" if inst == "rp" else f"real/guitar-{s}-{m}.npy"
        if not os.path.exists(p) or (inst == "rg" and 71 < m < 75): continue
        x = np.load(p).astype(float); x = sosfiltfilt(HP, x) if inst == "rg" else x
        e = np.sqrt(np.convolve(x ** 2, np.ones(88) / 88, 'same')); top = int(np.argmax(e > 0.3 * e[:88200].max()))
        while e[top + 4410:top + 8820].mean() < 0.05 * e.max(): top += 2205 + int(np.argmax(e[top + 2205:] > 0.3 * e[:88200].max()))   # a click before the note
        a = top
        while a > 0 and e[a] > 0.03 * e.max() and top - a < 1500: a -= 22
        if a > 2000: print(inst, m, 'starts late', a)
        out[f"{inst}-{m}"] = x[max(0, a - 100):][:3 * 44100].astype(np.float32)
np.savez("notes.npz", **out); print(len(out))

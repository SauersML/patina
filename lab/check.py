"""A made-up line of word pairs, rendered to the end: how late is the second vowel after its note?"""
import subprocess
import sys
import wave

import numpy as np

FIRST = ["AA", "OW", "AY", "AA-N", "AA-F", "AA-T"]
SECOND = {"S-AA": 0.105, "T-AA": 0.067}
GAPS = [0.08, 0.12, 0.15, 0.18, 0.22, 0.3]
pairs = [(a, b, g) for b in SECOND for a in FIRST for g in GAPS]
line = " ".join(f"A2:0.5={a} R:{g} A2:0.7={b} R:{0.8 - g:.2f}" for a, b, g in pairs)
open("check.song", "w").write(f"bpm 60\ngate 1\nset reverb_wet=0\nset vox_vibrato=0\ntrack v vox vel=0.85\n  {line}\n")
r = subprocess.run([sys.argv[1], "--play", "check.song", "--render", "check.wav", "--bits", "16"], capture_output=True, text=True)
print((r.stdout + r.stderr)[-500:])
with wave.open("check.wav") as f:
    rate, ch = f.getframerate(), f.getnchannels()
    x = np.frombuffer(f.readframes(f.getnframes()), "<i2").reshape(-1, ch).mean(1) / 32768
spec = np.fft.rfft(x)
hz = np.fft.rfftfreq(len(x), 1 / rate)
x = np.fft.irfft(spec / (1 + (hz / 700) ** 6), len(x))
w = int(0.005 * rate)
rms = lambda a, b: np.sqrt(np.mean(x[int(a * rate):int(b * rate)].reshape(-1)[: (int(b * rate) - int(a * rate)) // w * w].reshape(-1, w) ** 2, axis=1))
print("ms after its note; each column a gap: " + " ".join(f"{g * 1000:5.0f}" for g in GAPS))
for b, lead in SECOND.items():
    for a in FIRST:
        row, first, depth = [], [], []
        for g in GAPS:
            t = 2 * pairs.index((a, b, g))
            note = t + 0.5 + g
            e = rms(note - lead, note + 0.45)
            vowel = np.median(e[-30:])
            low = int(np.argmin(e[: int((lead + 0.2) / 0.005)]))      # inside the consonant: nothing under 700 Hz
            depth.append(e[low] / vowel)
            row.append((low + np.flatnonzero(e[low:] > 0.4 * vowel)[0]) * 5 - lead * 1000)
            e = rms(t + 0.3, note)
            first.append(np.flatnonzero(e > 0.25 * np.median(e[:20]))[-1] * 5 + 5 - 200)
        print(f"{a:5} then {b}: vowel late {' '.join(f'{v:5.0f}' for v in row)}   first word sounds on after its note {' '.join(f'{v:5.0f}' for v in first)}   quietest {max(depth):.2f} of the vowel")

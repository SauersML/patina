"""A strum of patina's own steel guitar, and the same recording with one note moved: E major, E minor. 5 s each.   pair.py PATINA
1.wav is the take through a chords= track with nothing changed, 2.wav the same track with G#3 turned into G3. One gain for both. 3-really-minor.wav is the minor
chord really strummed, to measure against (not for the listener). Prints what can be measured."""
import os
import subprocess
import sys

import numpy as np
from scipy.io import wavfile

HEAD = "bpm 60\ngate 1\ntail 2\n"
DRY = "automate reverb_wet\n0\n"
STRUM = "track gtr guitar=steel vel=0.75 reverb_send=0.12\nR:0.5 {}:5=D.........\n"
TAKE = "track gtr chords=strum.wav at=0\ntune gtr chord @1s E2,B2,E3,G#3\n"
os.makedirs("out", exist_ok=True)


def render(name, text):
    with open(name + ".song", "w") as f:
        f.write(HEAD + text)
    r = subprocess.run([sys.argv[1], "--play", name + ".song", "--render", name + ".wav", "--no-normalize"], capture_output=True, text=True)
    print(name, "|", " / ".join(l for l in (r.stdout + r.stderr).splitlines() if "tune" in l or "warn" in l or "rror" in l))
    assert r.returncode == 0, r.stderr[-1500:]
    sr, x = wavfile.read(name + ".wav")
    x = x.astype(float) / (np.iinfo(x.dtype).max if x.dtype.kind == "i" else 1)
    return sr, x.reshape(len(x), -1)


sr, strum = render("strum", STRUM.format("0221xx"))
_, minor = render("minor", STRUM.format("0220xx"))
_, one = render("one", DRY + TAKE)
_, two = render("two", DRY + TAKE + "tune gtr @1s:G#3 pitch=G3\n")
a, n, fade = int(0.35 * sr), 5 * sr, int(0.6 * sr)
end = np.ones(n)
end[-fade:] = np.linspace(1, 0, fade) ** 2
cut = {k: x[a : a + n] * end[:, None] for k, x in (("1", one), ("2", two), ("3-really-minor", minor), ("strum", strum))}
db = lambda v: 20 * np.log10(np.sqrt(np.mean(v**2)) + 1e-12)
print("r.m.s. dB:", {k: round(db(v), 2) for k, v in cut.items()}, "peak:", {k: round(float(np.abs(v).max()), 3) for k, v in cut.items()})
# the track plays its take as it is, up to a gain
g = np.sum(cut["1"] * cut["strum"]) / np.sum(cut["strum"] ** 2)
print(f"chords= track without a change against the strum itself: gain {20 * np.log10(abs(g) + 1e-12):.2f} dB, rest {db(cut['1'] - g * cut['strum']) - db(cut['1']):.1f} dB")


def line(x, f):
    """dB at a frequency over the second 0.3 to 2.3"""
    y = x[int(0.3 * sr) : int(2.3 * sr)].mean(1)
    y = y * np.hanning(len(y))
    k = int(round(f * len(y) / sr))
    return 20 * np.log10(np.abs(np.fft.rfft(y))[k - 4 : k + 5].max() + 1e-12)


hz = lambda m: 440 * 2 ** ((m - 69) / 12)
for what, m in (("G#3", 56), ("G3", 55)):
    print(what, "partials 1, 2, 3, 5:", {k: [round(line(v, h * hz(m)), 1) for h in (1, 2, 3, 5)] for k, v in cut.items() if k != "strum"})
gain = 0.7 / max(np.abs(cut[k]).max() for k in "12")
for k in ("1", "2", "3-really-minor"):
    wavfile.write(f"out/{k}.wav", sr, (cut[k] * gain * 32767).round().clip(-32768, 32767).astype(np.int16))
print(f"gain for all: {20 * np.log10(gain):.1f} dB, {sr} Hz, {n / sr} s each")

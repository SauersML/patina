"""highpass_two.py WORK INPUT: two questions about songs/already-there, from the finished renders in INPUT/keep.
1. Does the passage of mixer-newt's pair (82.75 to 89.75 s) hold a pad note that today plays through a wrong high-pass? The pads' own
   pitches one by one, now against repaired: a note at 900 Hz instead of 16 is 17 dB down at C#5, 25 at A4, 31 at F#4 and more below.
2. The pair for a listener where the melody lies open, at its own loudness: today's fault is the loudness."""
import os
import random
import sys

import numpy as np

from highpass_bands import CENTRES, RATE, load, look, loudness, write

work, keep = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]) + "/keep"
os.makedirs(f"{work}/pairs", exist_ok=True)
now, fixed = (np.array(load(f"{keep}/already-there-{s}.wav"), float) for s in ("fault", "fixed"))
BEAT = 60 / 92  # (the tempo holds until beat 292)
db = lambda q, p: 10 * np.log10((q + 1e-20) / (p + 1e-20))
cut = lambda x, a, b: x[int(a * RATE):int(b * RATE)]

print("=== 82.75 to 89.75 s, thirds of an octave: how far now is over the repaired one, and in brackets how far the third lies under the whole")
a, b = (look(cut(x, 82.75, 89.75)) for x in (now, fixed))
p, q = a[0].mean(axis=0), b[0].mean(axis=0)
print("  " + "  ".join(f"{c:.0f}: {db(x, y):+.1f} ({db(y, q.sum()):.0f})" for c, x, y in zip(CENTRES, p, q)))
print(f"  loudness: now {loudness(a[1]):.1f}, repaired {loudness(b[1]):.1f} LUFS")

HZ = {n: 440 * 2 ** ((k - 69) / 12) for n, k in dict(D2=38, G2=43, A2=45, B2=47, D3=50, E3=52, **{"F#3": 54}, B3=59, **{"C#4": 61}, D4=62, E4=64, **{"F#4": 66}, G4=67, A4=69, B4=71, **{"C#5": 73}, D5=74).items()}
CHORDS = [("pad1", 120, 7.84, "A2 E3 C#4"), ("pad2", 121, 6, "E4 A4 C#5"), ("pad1", 128, 7.84, "D2 A2 F#3"), ("pad2", 129, 6, "F#4 A4 C#5"), ("pad1", 136, 7.84, "G2 D3 B3"),
          ("pad1", 240, 7.84, "B2 F#3 D4"), ("pad1", 256, 7.84, "D2 A2 F#3")]


def line(x, hz):
    """The power within 1.5 % of a pitch and of its double and triple."""
    w = x * np.hanning(len(x))[:, None]
    s = (np.abs(np.fft.rfft(w, axis=0)) ** 2).sum(axis=1) / len(x)
    f = np.fft.rfftfreq(len(x), 1 / RATE)
    return [s[(f > k * hz * 0.985) & (f < k * hz * 1.015)].sum() for k in (1, 2, 3)]


print("=== the pads' own pitches while they are held: now against repaired in dB, at the pitch, its double and its triple. Beats 240 and 256 are there to show what a lost one looks like")
low = {}
for track, beat, length, notes in CHORDS:
    t0, t1 = (beat + 1) * BEAT, (beat + length - 0.5) * BEAT
    cells = []
    for n in notes.split():
        d = [db(x, y) for x, y in zip(line(cut(now, t0, t1), HZ[n]), line(cut(fixed, t0, t1), HZ[n]))]
        low.setdefault(beat, []).append(d[0])
        cells.append(f"{n} " + "/".join(f"{v:+.1f}" for v in d))
    print(f"  {track} beat {beat} ({beat * BEAT:.1f} s): " + "   ".join(cells))
if min(low[240]) > -15 or min(low[256]) > -15:
    sys.exit("NOT AS EXPECTED: beats 240 and 256 don't show the lost notes, so the lines above prove nothing")

at, long = 163.8, 15
a, b = cut(now, at, at + long), cut(fixed, at, at + long)
la, lb = (loudness(look(x)[1]) for x in (a, b))
turn = min(10 ** ((-16 - max(la, lb)) / 20), 0.89 / max(np.abs(a).max(), np.abs(b).max()))
fade = np.minimum(1, np.minimum(np.arange(len(a)), np.arange(len(a))[::-1]) / 480)[:, None]
order = [("as it is now", a), ("repaired", b)]
random.SystemRandom().shuffle(order)
for n, (_, x) in enumerate(order, 1):
    write(f"{work}/pairs/melody-{n}.wav", x * fade * turn)
key = (f"melody: songs/already-there from {at} s, 15 s. 1 is {order[0][0]}, 2 is {order[1][0]}. In the song: now {la:.1f}, repaired {lb:.1f} LUFS. "
       f"NOT matched in loudness, because the loudness is the fault: both turned by the same {20 * np.log10(turn):+.1f} dB.")
open(f"{work}/pairs/KEY.txt", "w").write(key + "\n")
print("=== THE PAIR\n" + key)

"""owed_songs.py CPUS WORK BOUNCE: Grain and singing-plate as they are today, and with each repair and both, by sample and by ear.
Pairs for a listener, equally loud, called 1 and 2 by chance, where an ear would notice most: today against both repairs; and for the drawer,
today against 6829f952 alone, as it is and with what the leading may give back."""
import os
import random
import subprocess
import sys

import numpy as np

from highpass_bands import CUT, RATE, compare, load, look, loudness, write

cpus, work, exe = int(sys.argv[1]), os.path.abspath(sys.argv[2]), os.path.abspath(sys.argv[3])
# PLATE_LAB: the leading's limit, how much it may give back on top, 1 for the late start, 1 if what it took isn't forgotten
WAYS = {"today": "1e300,0,1,0", "mallet": "1e300,0,0,0", "burst": "0.02,0,1,0", "burst-back": "0.02,0.05,1,1", "both": "0.02,0,0,0", "both-back": "0.02,0.05,0,1"}
PAIRS = [("mallet", "both"), ("today", "mallet"), ("today", "burst"), ("today", "burst-back"), ("burst", "burst-back"), ("today", "both"), ("today", "both-back"), ("both", "both-back")]
os.makedirs(f"{work}/songs", exist_ok=True)
os.makedirs(f"{work}/pairs", exist_ok=True)
db = lambda x: 20 * np.log10(max(float(x), 1e-12))
rms = lambda x: np.sqrt(np.mean(np.square(x, dtype=np.float64)))
key = []
print("\n=== the songs. burst: 6829f952; mallet: the mallet's repair without 6829f952; both: 99c2648e, the two together; back: what the leading took may come back, up to 0.05")
for song in ("films/grain/grain.song", "songs/singing-plate.song"):
    name = os.path.basename(song)[:-5]
    takes = {}
    for way, lab in WAYS.items():
        out = f"{work}/songs/{name}-{way}.wav"
        if not os.path.exists(out):
            r = subprocess.run([exe, song, out[:-4] + ".part.wav", "--no-normalize", "--threads", str(cpus)], capture_output=True, text=True, errors="replace", env={**os.environ, "PLATE_LAB": lab})
            if r.returncode:
                sys.exit(f"DID NOT RUN: {name} {way}: {r.stderr[-300:]}")
            os.replace(out[:-4] + ".part.wav", out)
        takes[way] = np.array(load(out))
    seen = {w: look(x) for w, x in takes.items()}
    print(f"{name}: " + ", ".join(f"{w} {loudness(s[1]):.1f} LUFS peak {db(np.abs(takes[w]).max()):.1f}" for w, s in seen.items()))
    for a, b in PAIRS:
        x, y = takes[a], takes[b]
        if x.shape == y.shape and np.array_equal(x.view("u4"), y.view("u4")):
            print(f"  {a} against {b}: the same to the bit")
            continue
        n = min(len(x), len(y))
        d = x[:n].astype(np.float64) - y[:n]
        c = compare(seen[a], seen[b])
        level = rms(x)
        over = sum(rms(d[i:i + RATE // 10]) > level * 10 ** (-35 / 20) for i in range(0, n, RATE // 10)) / 10
        print(f"  {a} against {b}: difference {db(rms(d) / level):.1f} dB under the song, {over:.1f} s over -35; by ear {c['louder']:+.2f} LU, "
              f"thirds of an octave {c['thirds']:.2f} / {c['most']:.1f} dB, most from {c['at']:.1f} s ({c['there']:.2f} dB)")
    for other in ("both", "burst", "burst-back"):
        c = compare(seen["today"], seen[other])
        if c["thirds"] == 0:
            continue
        cut = {w: np.array(takes[w][int(c["at"] * RATE):int((c["at"] + CUT) * RATE)], float) for w in ("today", other)}
        loud = {w: loudness(look(x)[1]) for w, x in cut.items()}
        aim = min(*loud.values(), -16.0)
        order = list(cut)
        random.SystemRandom().shuffle(order)
        down = 0.89 / max(0.89, *(np.abs(x * 10 ** ((aim - loud[w]) / 20)).max() for w, x in cut.items()))
        for i, w in enumerate(order, 1):
            x = cut[w] * 10 ** ((aim - loud[w]) / 20) * down
            x *= np.minimum(1, np.minimum(np.arange(len(x)), np.arange(len(x))[::-1]) / 480)[:, None]
            write(f"{work}/pairs/{name}-{other}-{i}.wav", x)
        key.append(f"{name}-{other}: 1 is {order[0]}, 2 is {order[1]} (from {c['at']:.1f} s; {', '.join(f'{w} {l:.1f} LUFS' for w, l in loud.items())} before they were made equal)")
open(f"{work}/pairs/KEY.txt", "w").write("\n".join(key) + "\n")
print("\n".join(key))

"""highpass_more.py CPUS WORK INPUT: what the averages over a whole song hid. From the finished renders in INPUT/keep, nothing is rendered.
A card that a song has pushed up to 900 Hz stays there for whoever gets it next, so a song can lose its end and still be as loud on average.
Lists every song with ten seconds in which now and the repair are 3 LU or more apart, the level of three songs ten seconds at a time, and
writes pairs at their own loudness (both turned by the same amount) to WORK/pairs."""
import concurrent.futures as cf
import glob
import os
import random
import sys

import numpy as np

from highpass_bands import CUT, HOP, RATE, load, look, loudness, write

TEN = int(10 * RATE / HOP)
CLOSE = ("already-there", "bird", "thread")
lufs = lambda p: -0.691 + 10 * np.log10(p + 1e-12)


def levels(keep, name):
    """Now and repaired, ten seconds at a time, and each as a whole."""
    a, b = (look(load(f"{keep}/{name}-{s}.wav"))[1] for s in ("fault", "fixed"))
    n = min(len(a), len(b))
    rows = [(i * HOP / RATE, float(lufs(a[i:i + TEN].mean())), float(lufs(b[i:i + TEN].mean()))) for i in range(0, n, TEN)]
    return name, rows, loudness(a), loudness(b)


def pair(work, keep, name, at, chance):
    """Fifteen seconds of both, their own loudness kept, called 1 and 2 by chance."""
    a, b = (np.array(load(f"{keep}/{name}-{s}.wav")[int(at * RATE):int((at + CUT) * RATE)], float) for s in ("fault", "fixed"))
    la, lb = (loudness(look(x)[1]) for x in (a, b))
    turn = min(10 ** ((-16 - max(la, lb)) / 20), 0.89 / max(np.abs(a).max(), np.abs(b).max()))
    fade = np.minimum(1, np.minimum(np.arange(len(a)), np.arange(len(a))[::-1]) / 480)[:, None]
    order = [("as it is now", a), ("repaired", b)]
    chance.shuffle(order)
    for n, (_, x) in enumerate(order, 1):
        write(f"{work}/pairs/own-{name}-{at:.0f}s-{n}.wav", x * fade * turn)
    return (f"own-{name}-{at:.0f}s: 1 is {order[0][0]}, 2 is {order[1][0]} (from {at:.1f} s; now {la:.1f}, repaired {lb:.1f} LUFS in the song, "
            f"both turned by {20 * np.log10(turn):+.1f} dB)")


def main():
    cpus, work, keep = int(sys.argv[1]), os.path.abspath(sys.argv[2]), os.path.abspath(sys.argv[3]) + "/keep"
    os.makedirs(f"{work}/pairs", exist_ok=True)
    names = sorted(os.path.basename(p)[:-10] for p in glob.glob(f"{keep}/*-fixed.wav"))
    names = [n for n in names if os.path.exists(f"{keep}/{n}-fault.wav")]
    missing = [n for n in CLOSE if n not in names]
    if missing or len(names) < 40:
        sys.exit(f"DID NOT RUN: {len(names)} songs in keep/, missing: {missing}")
    with cf.ProcessPoolExecutor(cpus) as pool:
        got = {r[0]: r[1:] for r in pool.map(levels, [keep] * len(names), names)}
    print(f"=== {len(names)} songs; those with ten seconds that are 3 LU or more apart (only where the song is within 20 LU of its own loudness)")
    for n in names:
        rows, a, b = got[n]
        far = [(t, x, y) for t, x, y in rows if max(x, y) > max(a, b) - 20 and abs(y - x) >= 3]
        if far:
            t, x, y = max(far, key=lambda r: abs(r[2] - r[1]))
            print(f"{n}: {10 * len(far)} s of {10 * len(rows)}, most from {t:.0f} s: now {x:.1f}, repaired {y:.1f} LUFS; at {' '.join(f'{r[0]:.0f}' for r in far)} s")
    for n in CLOSE:
        rows, a, b = got[n]
        print(f"=== {n}: LUFS from each second on, now -> repaired; the whole {a:.1f} -> {b:.1f}")
        print("  " + "  ".join(f"{t:.0f}: {x:.1f} -> {y:.1f}" for t, x, y in rows))
    # the first job's pair said -53.6 and -24.4 LUFS from 158.4 s
    a, b = (loudness(look(load(f"{keep}/already-there-{s}.wav")[int(158.4 * RATE):int(173.4 * RATE)])[1]) for s in ("fault", "fixed"))
    if abs(a + 53.6) > 0.3 or abs(b + 24.4) > 0.3:
        sys.exit(f"NOT AS EXPECTED: from 158.4 s {a:.1f} and {b:.1f} LUFS, not -53.6 and -24.4")
    chance = random.SystemRandom()
    # already-there where the repaired song is loudest among what is ten apart; the bird at its beginning and where it is furthest apart
    rows = got["already-there"][0]
    places = [("already-there", max((r for r in rows if r[2] - r[1] >= 10), key=lambda r: r[2])[0]), ("bird", 2.0)]
    rows, a, b = got["bird"]
    heard = [r for r in rows if max(r[1:]) > max(a, b) - 30]
    places.append(("bird", max(heard, key=lambda r: abs(r[2] - r[1]))[0]))
    key = [pair(work, keep, n, t, chance) for n, t in dict.fromkeys(places)]
    with open(f"{work}/pairs/KEY.txt", "w") as f:
        f.write("\n".join(key) + "\n")
    print("=== PAIRS at their own loudness\n" + "\n".join(key))


if __name__ == "__main__":
    main()

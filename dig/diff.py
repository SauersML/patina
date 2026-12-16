"""How far apart are two renders of one song?   python diff.py BEFORE.wav AFTER.wav NAME
Float WAVs of equal length. Levels in dBFS; "under" is the difference against the music in the same 100 ms."""
import struct
import sys

import numpy as np


def read(path):
    b = open(path, "rb").read()
    at, fmt = 12, None
    while at + 8 <= len(b):
        name, size = b[at : at + 4], struct.unpack("<I", b[at + 4 : at + 8])[0]
        if name == b"fmt ":
            fmt = struct.unpack("<HHIIHH", b[at + 8 : at + 24])
        if name == b"data":
            assert fmt[5] == 32, fmt
            return np.frombuffer(b[at + 8 : at + 8 + size], "<f4").reshape(-1, fmt[1]).astype(float), fmt[2]
        at += 8 + size + (size & 1)
    raise SystemExit("no data in " + path)


def db(x):
    return 20 * np.log10(np.maximum(x, 1e-12))


(a, sr), (b, _) = read(sys.argv[1]), read(sys.argv[2])
name = sys.argv[3]
if len(a) != len(b):
    raise SystemExit(f"DIFF {name}: {len(a)} and {len(b)} frames")
d = b - a
if not d.any():
    print(f"DIFF {name}: the same to the bit")
    raise SystemExit
first = np.flatnonzero(d.any(axis=1))[0] / sr
n = sr // 10
k = len(a) // n
rms = lambda x: np.sqrt((x[: k * n].reshape(k, -1) ** 2).mean(axis=1))
diff, music = db(rms(d)), db(rms(a))
under = diff - music
heard = music > -60
print(f"DIFF {name}: from {first:.2f} s; peak {db(np.abs(d).max()):.1f} dBFS, whole {db(np.sqrt((d**2).mean())):.1f} dBFS, music {db(np.sqrt((a**2).mean())):.1f}")
for limit in (-60, -50, -40, -35, -30, -20):
    hit = heard & (under > limit)
    longest = run = 0
    for h in hit:
        run = run + 1 if h else 0
        longest = max(longest, run)
    print(f"  over {limit} dB against the music: {hit.sum() / 10:.1f} s of {k / 10:.1f}, {longest / 10:.1f} s at a time")
for i in np.argsort(np.where(heard, under, -999))[::-1][:12]:
    print(f"  {i / 10:7.1f} s: {under[i]:6.1f} dB under the music (difference {diff[i]:.1f}, music {music[i]:.1f} dBFS)")

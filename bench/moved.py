"""How far two renders of a song lie apart: moved.py SONG...  (SONG-before.wav, SONG-mine.wav, SONG-both.wav)"""
import struct, sys
import numpy as np


def load(path):
    d, at = open(path, "rb").read(), 12
    while at < len(d):
        name, size = d[at:at + 4], struct.unpack("<I", d[at + 4:at + 8])[0]
        if name == b"fmt ":
            kind, channels, rate, _, _, bits = struct.unpack("<HHIIHH", d[at + 8:at + 24])
        if name == b"data":
            raw = d[at + 8:at + 8 + size]
        at += 8 + size + size % 2
    assert bits == 32, bits
    return rate, np.frombuffer(raw, "<f4").reshape(-1, channels).astype(float)


db = lambda x: 20 * np.log10(max(x, 1e-300))
rms = lambda x: float(np.sqrt(np.mean(x ** 2)))
print("| song | against before | seconds | peak | largest difference, dB under the peak | rms of the difference, dB under the song's | loudest 50 ms of it, dB under the same 50 ms |")
print("|---|---|--:|--:|--:|--:|--:|")
for song in sys.argv[1:]:
    rate, a = load(f"{song}-before.wav")
    for other in ("mine", "both"):
        b = load(f"{song}-{other}.wav")[1]
        assert a.shape == b.shape, (a.shape, b.shape)
        d, n = b - a, rate // 20
        peak = np.abs(a).max()
        cut = lambda x: np.sqrt((x[:len(x) // n * n].reshape(-1, n * x.shape[1]) ** 2).mean(1))
        sa, sd = cut(a), cut(d)
        heard = sa > 1e-3 * peak
        worst = (sd[heard] / sa[heard]).max()
        same = " (the same samples)" if not d.any() else ""
        print(f"| {song} | {other}{same} | {len(a) / rate:.0f} | {peak:.3f} | {db(peak) - db(np.abs(d).max()):.1f} | {db(rms(a)) - db(rms(d)):.1f} | {-db(worst):.1f} |")

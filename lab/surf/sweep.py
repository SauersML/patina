"""sweep.py WAV...: loudness and brightness along a render, and its sharpest corner.

One column per twelfth of the file: A-weighted level in dB against the file's
loudest, and the A-weighted centre of the spectrum in Hz. "corner" is the largest
second difference of a sample over the 99.9th percentile of them all: a click
stands far above it, a bright wave does not. "crest" is peak over RMS.
"""
import sys
import numpy as np


def samples(path):
    b, at, kind = open(path, "rb").read(), 12, None
    while at < len(b):
        name, size = b[at:at + 4], int.from_bytes(b[at + 4:at + 8], "little")
        if name == b"fmt ":
            kind, ch = np.frombuffer(b, "<u2", 2, at + 8)
            rate, bits = int(np.frombuffer(b, "<u4", 1, at + 12)[0]), int(np.frombuffer(b, "<u2", 1, at + 22)[0])
        if name == b"data":
            assert (kind, bits) == (3, 32), f"{path}: format {kind}, {bits} bits"
            return np.frombuffer(b, "<f4", size // 4, at + 8).reshape(-1, ch).astype(float), rate
        at += 8 + size + size % 2


def weight(f):
    f2 = f * f
    return 1.2589 * 12194 ** 2 * f2 ** 2 / (
        (f2 + 20.6 ** 2) * np.sqrt((f2 + 107.7 ** 2) * (f2 + 737.9 ** 2)) * (f2 + 12194 ** 2))


for path in sys.argv[1:]:
    x, rate = samples(path)
    level, bright = [], []
    for part in np.array_split(x, 12):
        w = np.hanning(len(part))[:, None]
        p = (np.abs(np.fft.rfft(part * w, axis=0)) ** 2).sum(1)
        f = np.fft.rfftfreq(len(part), 1 / rate)
        p = p * weight(f) ** 2 / len(part) ** 2
        level.append(10 * np.log10(p.sum() + 1e-30))
        bright.append((p * f).sum() / (p.sum() + 1e-30))
    d = np.abs(np.diff(x, 2, axis=0)).max(1)
    rms = np.sqrt((x ** 2).mean())
    print(path.rsplit("/", 1)[-1])
    print("  level dB " + "".join(f"{v - max(level):7.1f}" for v in level))
    print("  bright Hz" + "".join(f"{v:7.0f}" for v in bright))
    print(f"  corner {d.max() / np.percentile(d, 99.9):.1f} at {np.argmax(d) / rate:.3f} s, "
          f"crest {np.abs(x).max() / rms:.1f}, offset {np.abs(x.mean(0)).max():.5f}")

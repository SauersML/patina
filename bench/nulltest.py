#!/usr/bin/env python3
"""Null test of two WAV renders (16-bit PCM or 32-bit float): sample count,
bit identity, and the largest difference relative to the larger peak.

    python3 bench/nulltest.py a.wav b.wav
"""
import struct
import sys


def read(path):
    with open(path, "rb") as f:
        b = f.read()
    assert b[:4] == b"RIFF" and b[8:12] == b"WAVE", path
    i, fmt, data = 12, None, None
    while i + 8 <= len(b):
        cid, n = b[i:i + 4], struct.unpack("<I", b[i + 4:i + 8])[0]
        body = b[i + 8:i + 8 + n]
        if cid == b"fmt ":
            fmt = struct.unpack("<HHIIHH", body[:16])
        elif cid == b"data":
            data = body
        i += 8 + n + (n & 1)
    tag, _, _, _, _, bits = fmt
    if tag in (3, 0xFFFE) and bits == 32:
        return data, struct.unpack("<%df" % (len(data) // 4), data)
    if bits == 16:
        return data, [v / 32768.0 for v in struct.unpack("<%dh" % (len(data) // 2), data)]
    raise SystemExit(f"{path}: format {tag}/{bits} bits")


def main():
    (ra, a), (rb, b) = read(sys.argv[1]), read(sys.argv[2])
    if ra == rb:
        print(f"null: bit-identical ({len(a)} samples)")
        return
    if len(a) != len(b):
        print(f"null: lengths differ, {len(a)} vs {len(b)} samples")
        sys.exit(1)
    peak = max(max(abs(x) for x in a), max(abs(x) for x in b), 1e-30)
    d = max(abs(x - y) for x, y in zip(a, b))
    import math
    db = 20 * math.log10(d / peak) if d > 0 else float("-inf")
    print(f"null: max |a-b| {d:.3e}, {db:.1f} dB under the peak ({len(a)} samples)")


main()

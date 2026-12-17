"""Draw a patch's phrase for docs/patches.md: scripts/patch_pictures.py OUT_DIR phrase.wav...
OUT_DIR/tin-bell.png from tin-bell.wav (`patina patches tin-bell --render tin-bell.wav`). Time runs right, pitch up, eight octaves from
A0; brighter is louder. Three window lengths, so low notes are sharp in pitch and high ones in time. numpy only."""
import os
import struct
import sys
import zlib

import numpy as np

W, H, FLOOR = 480, 120, -66.0
# verdigris over old copper
STOPS = [(0, "0c1416"), (.25, "3a2a22"), (.5, "8a5433"), (.75, "4fae97"), (1, "f3f0df")]
RGB = np.array([[int(c[i:i + 2], 16) for i in (0, 2, 4)] for _, c in STOPS])
PALETTE = np.stack([np.interp(np.linspace(0, 1, 32), [s for s, _ in STOPS], RGB[:, k]) for k in range(3)], 1).round().astype("u1")


def read(path):
    data = open(path, "rb").read()
    at, fmt = 12, None
    while at < len(data):
        name, size = data[at:at + 4], struct.unpack("<I", data[at + 4:at + 8])[0]
        body = data[at + 8:at + 8 + size]
        if name == b"fmt ":
            fmt = struct.unpack("<HHIIHH", body[:16])
        if name == b"data":
            kind, channels, rate, _, _, bits = fmt
            x = np.frombuffer(body, "<f4") if bits == 32 else np.frombuffer(body, "<i2") / 32768
            return rate, x.reshape(-1, channels).mean(1).astype(float)
        at += 8 + size + size % 2


def picture(rate, x):
    rows = 27.5 * 2 ** ((H - .5 - np.arange(H)) * 8 / H)
    level = np.zeros((H, W))
    for size, lo, hi in ((16384, 0, 250), (4096, 250, 1500), (1024, 1500, 1e9)):
        mine = np.flatnonzero((rows >= lo) & (rows < hi))
        window = np.hanning(size) * 2 / size * 2
        padded = np.r_[np.zeros(size // 2), x, np.zeros(size)]
        starts = np.linspace(0, len(x) - 1, W * 2).astype(int)
        for c, s in enumerate(starts):
            spectrum = np.abs(np.fft.rfft(padded[s:s + size] * window))
            f = np.arange(len(spectrum)) * rate / size
            for r in mine:
                a, b = np.searchsorted(f, [rows[r] * 2 ** (-4 / H), rows[r] * 2 ** (4 / H)])
                v = spectrum[a:b].max() if b > a else np.interp(rows[r], f, spectrum)
                level[r, c // 2] = max(level[r, c // 2], v)
    # a little treble lift, as the ear has
    db = 20 * np.log10(level + 1e-9) + 3 * np.log2(rows / 440)[:, None]
    return np.clip((db - db.max() - FLOOR) / -FLOOR, 0, 1)


def png(path, shade):
    pixels = (shade * 31).round().astype("u1")
    raw = b"".join(b"\0" + row.tobytes() for row in pixels)
    chunk = lambda n, d: struct.pack(">I", len(d)) + n + d + struct.pack(">I", zlib.crc32(n + d))
    head = struct.pack(">IIBBBBB", W, H, 8, 3, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"PLTE", PALETTE.tobytes()) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


if __name__ == "__main__":
    out, *paths = sys.argv[1:]
    os.makedirs(out, exist_ok=True)
    for path in paths:
        name = os.path.basename(path).split(".")[0]
        rate, x = read(path)
        png(f"{out}/{name}.png", picture(rate, x))

"""Which songs and films does the fix change, and where? who.py OUT [JOBS], after pairs.sh OUT (it uses its two builds).

Every song whole, before and after: identical to the bit, or the change of level per octave, dB. Each WAV is
deleted once it is measured, except 20 seconds of the film Thread (47 to 67 s: bass, lead and drums)."""
import os, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
import numpy as np

OUT = os.path.abspath(sys.argv[1]); JOBS = int(sys.argv[2]) if len(sys.argv) > 2 else 4
OCT = [31, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]
TREE = f"{OUT}/before"
SONGS = sorted(f"songs/{f}" for f in os.listdir(f"{TREE}/songs") if f.endswith(".song")) + \
        [f"films/{d}/{d}.song" for d in ("grain", "ice", "thread", "water")]


def samples(path):
    raw = np.memmap(path, np.uint8, "r"); at = 12
    while bytes(raw[at:at + 4]) != b"data":
        if bytes(raw[at:at + 4]) == b"fmt ":
            assert raw[at + 8] in (3, 254) and raw[at + 22] == 32, "not 32-bit float"
        at += 8 + int(raw[at + 4:at + 8].view("<u4")[0])
    n = int(raw[at + 4:at + 8].view("<u4")[0])
    return at + 8, raw, np.frombuffer(raw[at + 8:at + 8 + n].tobytes(), "<f4").reshape(-1, 2)


def octaves(x):
    n = 8192; p = np.zeros(n // 2 + 1)
    for i in range(0, len(x) - n, n):
        p += (np.abs(np.fft.rfft(x[i:i + n] * np.hanning(n)[:, None], axis=0)) ** 2).sum(1)
    f = np.fft.rfftfreq(n, 1 / 48000)
    return np.array([p[(f >= c / 2 ** .5) & (f < c * 2 ** .5)].sum() for c in OCT]) + 1e-12


def one(song):
    slug = song.replace("/", "-")[:-5]; wav = {}
    try:
        for side in ("before", "after"):
            wav[side] = f"{OUT}/who-{slug}-{side}.wav"
            r = subprocess.run([f"{OUT}/target-{side}/release/examples/bounce", song, wav[side], "--no-normalize", "--threads", "1"],
                               cwd=f"{OUT}/{side}", capture_output=True, text=True)
            if r.returncode:
                return f"{song}\tcannot play\t{(r.stderr.strip().splitlines() or ['?'])[-1][:120]}"
        (h, raw, a), (_, _, b) = samples(wav["before"]), samples(wav["after"])
        if song.startswith("films/thread"):
            for side, x in (("before", a), ("after", b)):
                import struct
                y = x[47 * 48000:67 * 48000].astype("<f4").tobytes()
                head = b"RIFF" + struct.pack("<I", 36 + len(y)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 3, 2, 48000, 384000, 8, 32) + b"data" + struct.pack("<I", len(y))
                open(f"{OUT}/6-film-thread-{side}.wav", "wb").write(head + y)
        if len(a) == len(b) and np.array_equal(a.view("<u4"), b.view("<u4")):
            return f"{song}\tidentical"
        n = min(len(a), len(b)); x = octaves(a[:n]); y = octaves(b[:n]); loud = 10 * np.log10(x / x.max())
        shift = 10 * np.log10(y / x)
        return f"{song}\tchanges\t" + " ".join("." if l < -70 else f"{s:+.1f}" for s, l in zip(shift, loud)) + ("" if len(a) == len(b) else "\tLENGTH")
    finally:
        for p in wav.values():
            if os.path.exists(p):
                os.remove(p)


if __name__ == "__main__":
    with ThreadPoolExecutor(JOBS) as pool, open(f"{OUT}/who.txt", "w") as f:
        print("song\tverdict\t" + " ".join(map(str, OCT)) + " Hz, after against before, dB (. = 70 dB under the loudest octave)", file=f, flush=True)
        for line in pool.map(one, SONGS):
            print(line, flush=True); print(line, file=f, flush=True)

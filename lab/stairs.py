"""stairs.py BASE HEAD OUT: clicks at the block edges of a host's automation, before and after.

A block is 512 frames. At each edge the knob jumps, so a click is a burst above 5 kHz in the first 1.5 ms that is at
least twice (6 dB) the strongest 1.5 ms in the rest of that block. "edge over rest" is the mean of that burst's level
over the mean of the rest, in dB: 0 when nothing happens at the edges.
"""
import sys, wave
import numpy as np

RATE, BLOCK, FRAME = 48000, 512, 72

def load(path):
    return np.fromfile(path, "<f4").reshape(-1, 2)

def high(x, hz=5000):
    f = np.fft.rfftfreq(len(x), 1 / RATE)
    return np.fft.irfft(np.fft.rfft(x) * (1 / (1 + (hz / np.maximum(f, 1)) ** 8)), len(x))

def edges(x):
    """(clicks, blocks, edge over rest in dB, loudest burst in dBFS)"""
    h = high(x.mean(1))[RATE // 2 // BLOCK * BLOCK:]            # after the note's own attack
    n = len(h) // BLOCK - 1
    # (8 frames early: the filters here and in the engine smear a little)
    b = h[BLOCK - 8:][:n * BLOCK].reshape(n, BLOCK)[:, :BLOCK // FRAME * FRAME].reshape(n, -1, FRAME)
    p = (b ** 2).mean(2) + 1e-14
    first, rest = p[:, 0], p[:, 1:]
    clicks = (first > 4 * rest.max(1)) & (first > 1e-10)         # over -100 dBFS
    db = lambda v: 10 * np.log10(v)
    return int(clicks.sum()), n, db(first.mean() / rest.mean()), db(first.max())

def save(path, x, gain):
    with wave.open(path, "wb") as w:
        w.setnchannels(2); w.setsampwidth(2); w.setframerate(RATE)
        w.writeframes((np.clip(x * gain, -1, 1) * 32767).astype("<i2").tobytes())

def main(base, head, out):
    import glob, os
    order = [l.split('"')[1] for l in open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "stairs.rs"))
             if l.startswith('    ("') and l.rstrip().endswith("),")]
    print(f"{'knob':16} {'clicks before':>14} {'after':>6} {'smooth':>7} {'still':>6}   edge over rest, dB: before after smooth   loudest burst, dBFS: before after")
    total = [0, 0, 0, 0]
    for knob in order:
        got = [load(f"{side}/{knob}.{what}.f32") for side, what in
               ((base, "stairs"), (head, "stairs"), (base, "smooth"), (base, "still"))]
        assert all(np.isfinite(g).all() for g in got), knob
        e = [edges(g) for g in got]
        same = "  identical" if np.array_equal(got[0], got[1]) else ""
        silent = "  SILENT" if np.abs(got[0]).max() < 1e-4 else ""
        total = [t + x[0] for t, x in zip(total, e)]
        print(f"{knob:16} {e[0][0]:>8}/{e[0][1]:<5} {e[1][0]:>6} {e[2][0]:>7} {e[3][0]:>6} {e[0][2]:>27.1f} {e[1][2]:5.1f} {e[2][2]:6.1f} {e[0][3]:>29.0f} {e[1][3]:5.0f}{same}{silent}")
    print("all", *total)
    os.makedirs(out, exist_ok=True)
    a, b = load(f"{base}/listen.f32"), load(f"{head}/listen.f32")
    rms = [np.sqrt((x ** 2).mean()) for x in (a, b)]
    g = 0.7 / max(np.abs(a).max(), np.abs(b).max() * rms[0] / rms[1])
    save(f"{out}/before.wav", a, g)
    save(f"{out}/after.wav", b, g * rms[0] / rms[1])
    print(f"listen: levels {20*np.log10(rms[0]):.2f} and {20*np.log10(rms[1]):.2f} dB, matched")

if __name__ == "__main__":
    main(*sys.argv[1:])

"""pair.py BASE HEAD OUT: the pairs for listening, equally loud, as 24-bit WAV, and what separates before from after."""
import os, sys, wave
import numpy as np
import stairs

stairs.BLOCK = 1024
RATE = stairs.RATE

def save(path, x):
    assert np.abs(x).max() < 1
    with wave.open(path, "wb") as w:
        w.setnchannels(2); w.setsampwidth(3); w.setframerate(RATE)
        v = np.round(x * 8388607).astype("<i4").reshape(-1, 1)
        w.writeframes(v.view("u1").reshape(-1, 4)[:, :3].tobytes())

def main(base, head, out):
    os.makedirs(out, exist_ok=True)
    rms = lambda x: np.sqrt((x ** 2).mean())
    db = lambda v: 20 * np.log10(max(v, 1e-9))
    print("name                 level before, after (dB)   clicks at block edges before, after   edge over rest (dB) before, after   loudest burst over 5 kHz (dB under the peak) before, after")
    for file in sorted(f for f in os.listdir(base) if f.endswith(".f32")):
        a, b = (stairs.load(f"{side}/{file}").astype(float) for side in (base, head))
        assert a.shape == b.shape and np.isfinite(a).all() and np.isfinite(b).all() and rms(a) > 1e-3, file
        levels = db(rms(a)), db(rms(b))
        b *= rms(a) / rms(b)
        gain = 0.7 / max(np.abs(a).max(), np.abs(b).max())
        a, b = a * gain, b * gain
        p, q = stairs.edges(a), stairs.edges(b)
        name = file[:-4]
        print(f"{name:20} {levels[0]:7.2f} {levels[1]:7.2f} {p[0]:14}/{p[1]} {q[0]:5}/{q[1]} {p[2]:22.1f} {q[2]:6.1f} {p[3] - db(0.7):26.0f} {q[3] - db(0.7):5.0f}" + ("   IDENTICAL" if np.array_equal(a, b) else ""))
        save(f"{out}/{name}-before.wav", a)
        save(f"{out}/{name}-after.wav", b)

if __name__ == "__main__":
    main(*sys.argv[1:])

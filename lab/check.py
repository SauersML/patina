"""What the listening files hold, as numbers. Fails when a needed one is silent."""
import sys, wave
from pathlib import Path
import numpy as np

NEEDED = {"patina-sings", "readme-python", "steered-voices"}
ok = True
for path in sorted(Path("out").glob("*.wav")):
    with wave.open(str(path)) as w:
        rate, x = w.getframerate(), np.frombuffer(w.readframes(w.getnframes()), "<i2")
    x = x.reshape(-1, 2) / 32768
    n = rate // 4
    quarters = x[: len(x) // n * n].reshape(-1, n, 2)
    level = np.sqrt((quarters ** 2).mean(axis=1)) + 1e-9
    db = 20 * np.log10(np.hypot(*level.T))
    print(f"\n{path.stem}: {len(x) / rate:.1f} s, {np.mean(db > -50):.0%} of it sounds")
    print("  level, dB per 1/4 s:", " ".join(f"{d:.0f}" for d in db))
    peaks = []
    for q in quarters:
        s = np.abs(np.fft.rfft(q.sum(axis=1) * np.hanning(n), 8 * n))
        lo, hi = int(60 * 8 * n / rate), int(500 * 8 * n / rate)
        peaks.append((lo + s[lo:hi].argmax()) * rate / (8 * n))
    print("  strongest line 60-500 Hz:", " ".join(f"{p:.0f}" for p in peaks))
    if path.stem in NEEDED:
        NEEDED.discard(path.stem)
        if db.max() < -40:
            ok = False
            print("  SILENT")
if NEEDED:
    print("MISSING:", *NEEDED)
sys.exit(0 if ok and not NEEDED else 1)

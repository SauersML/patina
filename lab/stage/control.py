"""Does songs.py find what is known? The table's three notes at the level they had in run 9b4a, where the map found +16, +13
and +18 dB at 48 kHz; the same notes 26 dB lower, where it found nothing; and the ruler against the map's own."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np
import phases as P
import songs as S

r = S.Ruler(2.5)
p = np.abs(np.random.default_rng(1).normal(size=len(r.F))) / (1 + r.F / 300) ** 2
same = np.abs(r.threshold(p[None], 80.0)[0] - P.M.threshold(p, 80.0)).max()
print(f"the ruler against map.py's: {same:.1e} dB apart", "" if same < 1e-6 else "NOT THE SAME")
for place, n, want in ((1, 72, 16), (0.75, 84, 13), (0.25, 108, 18)):
    f0 = 440 * 2 ** ((n - 69) / 12)
    a = P.A[round(place * 32)] * P.weights(f0 / 48000)
    ph = 0.137 + f0 / 48000 * np.arange(96000)
    x = P.OUT * sum(a[k] * np.sin(2 * np.pi * (((k + 1) * ph) % 1.0)) for k in np.nonzero(a)[0])
    x = np.stack([x, x], 1)
    loud, soft = S.analyse(x, 1), S.analyse(x * 0.04 / 0.751, 1)
    print(f"place {place}, note {n}: {loud['75']['worst']:+.1f} dB (the map: {want:+d}), 26 dB lower {soft['75']['worst']:+.1f}; "
          f"yardstick {loud['yardstick']:+.1f}")

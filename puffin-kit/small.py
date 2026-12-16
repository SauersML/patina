"""small.py WAV...: float WAVs become 16 bit in place, so they travel."""
import sys
import numpy as np
from scipy.io import wavfile
for p in sys.argv[1:]:
    sr, x = wavfile.read(p)
    if x.dtype.kind == "f": wavfile.write(p, sr, (np.clip(x, -1, 1) * 32767).round().astype("<i2"))

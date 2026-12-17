"""same.py NAMES.txt WEIGHED_DIR PREVIEW_DIR: does `patina patches NAME --render` play what was measured? The loudest difference
between the preview and the kit's phrase, against the phrase's own peak."""
import sys
import numpy as np
from scipy.io import wavfile
def read(p):
    sr, x = wavfile.read(p); x = x.astype(float) if x.dtype.kind == "f" else x / float(2 ** (8 * x.dtype.itemsize - 1))
    return sr, x if x.ndim == 2 else np.stack([x, x], 1)
for n in open(sys.argv[1]).read().split():
    try: (a, x), (b, y) = read(f"{sys.argv[2]}/{n}.phrase.wav"), read(f"{sys.argv[3]}/{n}.wav")
    except Exception as e: print(f"preview {n}: NOT COMPARED, {e}"); continue
    k = min(len(x), len(y)); d = np.abs(x[:k] - y[:k]).max() / max(np.abs(x).max(), 1e-9)
    print(f"preview {n}: {20 * np.log10(max(d, 1e-9)):.0f} dB apart at most, {abs(len(x) / a - len(y) / b):.2f} s longer or shorter" + ("" if d < .003 and a == b else "   DIFFERS"))

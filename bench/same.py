"""Are two float WAVs the same, sample for sample?"""
import sys, numpy as np
def load(p):
    b = open(p, "rb").read(); i = b.index(b"data"); return np.frombuffer(b[i + 8:], "<f4")
name, a, b = sys.argv[1], load(sys.argv[2]), load(sys.argv[3])
assert len(a) == len(b) and np.isfinite(a).all() and np.abs(a).max() > 1e-3, (len(a), len(b))
d = np.abs(a.astype(float) - b)
print(f"| {name} | {len(a)} | {(d > 0).sum()} | {20 * np.log10(d.max() / np.abs(a).max()) if d.any() else float('-inf'):.1f} |")

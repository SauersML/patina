"""How strong a sound is, place by place: power in 607 channels, 50 times a second.

Low down the windows are long, because two bass notes are 3 Hz apart, and one short view beside them
tells when a drum hits. High up they are short and the channels wide.
"""
import numpy as np
import torch
from scipy.io import wavfile

RATE, HOP = 48_000, 960
FPS = RATE / HOP
# window, from Hz, to Hz, channels (None: every bin)
VIEWS = [(16384, 27, 260, None), (4096, 27, 500, None), (8192, 260, 2100, None), (4096, 2100, 5000, 124), (2048, 5000, 16000, 48)]


def load(path):
    rate, x = wavfile.read(path)
    if x.dtype != np.float32:
        x = x.astype(np.float32) / np.iinfo(x.dtype).max
    if x.ndim == 1:
        x = np.stack([x, x], 1)
    if rate != RATE:
        from scipy.signal import resample_poly
        from math import gcd
        g = gcd(rate, RATE)
        x = resample_poly(x, RATE // g, rate // g, axis=0).astype(np.float32)
    return torch.from_numpy(np.ascontiguousarray(x.T[:2]))


def layout():
    """For each channel: its view, its middle in Hz, and how many independent looks one frame of it is worth."""
    view, hz, worth = [], [], []
    for v, (win, low, high, n) in enumerate(VIEWS):
        bins = np.arange(int(np.ceil(low * win / RATE)), int(high * win / RATE) + 1)
        f = bins * RATE / win
        if n is None:
            groups = [[i] for i in range(len(bins))]
        else:
            edge = np.geomspace(f[0], f[-1] * 1.0001, n + 1)
            groups = [g for g in (np.flatnonzero((f >= a) & (f < b)) for a, b in zip(edge, edge[1:])) if len(g)]
        # a Hann window is about 0.375 of its length wide in power, and 1.5 bins
        look = min(1.0, HOP / (0.375 * win))
        for g in groups:
            view.append(v), hz.append(float(f[g].mean())), worth.append(look * max(1.0, len(g) / 1.5) ** 0.5 / 1.5)
    return np.array(view), np.array(hz, np.float32), np.array(worth, np.float32)


VIEW, HZ, WORTH = layout()
F = len(HZ)


def power(x):
    """(2, samples) -> (F, frames), frame t around t * HOP."""
    out = []
    for win, low, high, n in VIEWS:
        w = torch.hann_window(win)
        p = 0
        for ch in x:
            z = torch.stft(ch, win, HOP, window=w, center=True, pad_mode="constant", return_complex=True)
            p = p + (z.real**2 + z.imag**2) / 2
        p = p / (w.sum() / 2) ** 2  # a full sine reads 1
        a, b = int(np.ceil(low * win / RATE)), int(high * win / RATE) + 1
        p = p[a:b]
        if n is not None:
            f = np.arange(a, b) * RATE / win
            edge = np.geomspace(f[0], f[-1] * 1.0001, n + 1)
            rows = [p[torch.from_numpy(g)].mean(0) for g in (np.flatnonzero((f >= l) & (f < h)) for l, h in zip(edge, edge[1:])) if len(g)]
            p = torch.stack(rows)
        out.append(p)
    frames = min(p.shape[1] for p in out)
    return torch.cat([p[:, :frames] for p in out]).float()

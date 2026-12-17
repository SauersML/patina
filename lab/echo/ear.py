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


def power(x, block=512):
    """(2, samples) -> (F, frames), frame t around t * HOP. In blocks, so that an hour fits."""
    frames = x.shape[1] // HOP + 1
    out = torch.empty(F, frames)
    half = VIEWS[0][0] // 2
    x = torch.nn.functional.pad(x, (half, half + HOP))
    row = 0
    for win, low, high, n in VIEWS:
        w = torch.hann_window(win)
        a, b = int(np.ceil(low * win / RATE)), int(high * win / RATE) + 1
        groups = None
        if n is not None:
            f = np.arange(a, b) * RATE / win
            edge = np.geomspace(f[0], f[-1] * 1.0001, n + 1)
            groups = [torch.from_numpy(g) for g in (np.flatnonzero((f >= l) & (f < h)) for l, h in zip(edge, edge[1:])) if len(g)]
        rows = len(groups) if groups else b - a
        for t in range(0, frames, block):
            m = min(block, frames - t)
            start = half + t * HOP - win // 2
            piece = x[:, start:start + (m - 1) * HOP + win].unfold(1, win, HOP) * w
            z = torch.fft.rfft(piece)[:, :, a:b]
            p = (z.real**2 + z.imag**2).mean(0).T / (w.sum() / 2) ** 2  # a full sine reads 1
            out[row:row + rows, t:t + m] = torch.stack([p[g].mean(0) for g in groups]) if groups else p
        row += rows
    return out

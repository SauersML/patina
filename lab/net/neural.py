"""neural.py   a new pitch line for a sung take through BigVGAN v2 (NVIDIA, MIT, code and weights), only where the pitch changes.

Per frame the take is read faster or slower around the frame's centre, so every harmonic lands on the new pitch with its shape intact; then the
spectral envelope (the throat) of the untouched frame is put back, and the vocoder turns the mel spectrum into sound. Everything outside the moved
stretches is the take itself, sample for sample."""
import sys
from pathlib import Path

import numpy as np
import scipy.signal as sg

SR, N, HOP, PAD = 44100, 2048, 512, 768      # the model's own frame: 2048 long, every 512, centred at 512 m + 256
WIN = sg.get_window('hann', N)
FREQ = np.arange(N // 2 + 1) * SR / N
db = lambda v: 20 * np.log10(np.maximum(np.abs(v), 1e-9))


class Vocoder:
    def __init__(self, folder):
        import json

        import librosa
        import torch
        sys.path.append(str(folder))
        from bigvgan import BigVGAN
        from env import AttrDict
        h = AttrDict(json.loads((Path(folder) / 'config.json').read_text()))
        assert (h.sampling_rate, h.n_fft, h.hop_size, h.win_size) == (SR, N, HOP, N), h
        self.torch, self.h = torch, h
        self.mel = librosa.filters.mel(sr=SR, n_fft=N, n_mels=h.num_mels, fmin=h.fmin, fmax=h.fmax).astype(np.float64)
        self.net = BigVGAN(h, use_cuda_kernel=False)
        self.net.load_state_dict(torch.load(Path(folder) / 'bigvgan_generator.pt', map_location='cpu', weights_only=True)['generator'])
        self.net.remove_weight_norm()
        self.net.eval()

    def __call__(self, magnitudes):
        """frames x bins -> sound, 512 samples a frame"""
        m = np.log(np.maximum(self.mel @ np.sqrt(magnitudes.T ** 2 + 1e-9), 1e-5)).astype(np.float32)
        with self.torch.inference_mode():
            return self.net(self.torch.from_numpy(m)[None])[0, 0].numpy().astype(np.float64)


def envelope(mag, f0):
    """CheapTrick's smoothing (Morise 2015) on a spectrum with resolved harmonics: power averaged over 2/3 f0, then the log smoothed over one f0"""
    p = mag ** 2 + 1e-14
    full = np.concatenate([p, p[-2:0:-1]])
    k = max(1, int(round(f0 * 2 / 3 / (SR / N))))
    smooth = np.real(np.fft.ifft(np.fft.fft(full) * np.fft.fft(np.roll(np.pad(np.ones(k) / k, (0, N - k)), -(k // 2)))))
    c = np.real(np.fft.ifft(np.log(np.maximum(smooth, 1e-14))))
    q = np.minimum(np.arange(N), N - np.arange(N)) / SR
    c *= np.sinc(f0 * q) * (1.3 - .3 * np.cos(2 * np.pi * f0 * q))
    return np.exp(np.real(np.fft.fft(c))[:N // 2 + 1] / 2)


def spectra(x, ratio, f0, first, count, keep=True):
    """magnitudes of `count` frames from frame `first` on; ratio and f0 are functions of time in seconds"""
    fine = sg.resample_poly(x, 4, 1)
    out = np.zeros((count, N // 2 + 1))
    for j in range(count):
        centre = (first + j) * HOP + HOP // 2
        t = centre / SR
        r, f = float(ratio(t)), float(f0(t))
        at = np.arange(N) - N // 2
        read = lambda s: np.interp((centre + at * s) * 4, np.arange(len(fine)), fine, left=0., right=0.) if s != 1 else np.pad(x, (N, N))[centre + N // 2:centre + N // 2 + N]
        y = np.abs(np.fft.rfft(read(r) * WIN))
        if keep and abs(r - 1) > 1e-5 and f > 0:
            e = envelope(np.abs(np.fft.rfft(read(1) * WIN)), f)
            y *= np.clip(e / np.interp(FREQ / r, FREQ, e), .1, 10)
        out[j] = y
    return out


def best_shift(ref, y, at, half, period, around=0, reach=.55):
    """how many samples later y has to be read around `at` to swing with ref"""
    a, b = max(0, at - half), min(len(ref), at + half)
    if rms(ref[a:b]) < 1e-5:
        return 0
    w = np.hanning(b - a)
    r = int(period * reach)
    score = []
    for d in range(around - r, around + r + 1):
        q = y[np.clip(np.arange(a, b) + d, 0, len(y) - 1)]
        score.append((ref[a:b] * w @ q) / np.sqrt((w @ q ** 2) * (w @ ref[a:b] ** 2) + 1e-20) - .02 * abs(d - around) / r)
    return int(np.argmax(score)) - r + around


rms = lambda v: np.sqrt(np.mean(v ** 2) + 1e-20)


def quiet(x, at, way, loud, reach=.12, under=25):
    """the first sample from `at` on (way -1: backwards) where 6 ms are `under` dB below `loud`, or None"""
    w = int(.006 * SR)
    for k in range(0, int(reach * SR), w // 3):
        c = at + way * k
        if c - w // 2 < 0 or c + w // 2 > len(x):
            return c if 0 <= c <= len(x) else None
        if db(rms(x[c - w // 2:c + w // 2])) < loud - under:
            return c
    return None


def stretches(ratio, end, floor=.3):
    """where the pitch changes by more than `floor` cents, in seconds"""
    t = np.arange(0, end, .002)
    on = np.abs(1200 * np.log2(np.array([ratio(q) for q in t]))) > floor
    edge = np.flatnonzero(np.diff(np.concatenate([[0], on.astype(int), [0]])))
    return [(t[a], t[min(b, len(t) - 1)]) for a, b in edge.reshape(-1, 2) if b - a > 5]


def retune(x, ratio, f0, voc, context=24, keep=True, everything=False, spans=None):
    """the take with its new pitch line; returns it and what was replaced"""
    out, done = x.copy(), []
    spans = [(0., len(x) / SR)] if everything else spans or stretches(ratio, len(x) / SR)
    for a, b in spans:
        first = max(0, int(a * SR) // HOP - context)
        count = min(len(x) // HOP, int(np.ceil(b * SR / HOP)) + context) - first
        y = voc(spectra(x, ratio, f0, first, count, keep))
        i, j = int(a * SR), min(int(b * SR), first * HOP + len(y), len(x))
        ref = x[first * HOP:first * HOP + len(y)]
        y = y[:len(ref)]
        if everything:
            out[first * HOP:first * HOP + len(y)] = y
            continue
        i, j = i - first * HOP, j - first * HOP
        pa, pb = (SR / max(60., float(f0(t)) or 60.) for t in (a, b))
        loud = db(rms(ref[i:j]))
        qi, qj = quiet(ref, i, -1, loud), quiet(ref, j, 1, loud)
        i, j = i if qi is None else qi, j if qj is None else min(qj, len(y))
        if qi is None:
            da = best_shift(ref, y, i, int(1.5 * pa), pa)
            db_ = best_shift(ref, y, j, int(1.5 * pb), pb, da) if qj is None else da
        else:
            da = db_ = best_shift(ref, y, j, int(1.5 * pb), pb) if qj is None else 0
        n = np.arange(i, j)
        warp = n + da + (db_ - da) * (n - i) / max(1, j - i)
        z = np.interp(warp, np.arange(len(y)), y)
        fa, fb = (min(int(2 * p) if q is None else int(.004 * SR), (j - i) // 3) for p, q in ((pa, qi), (pb, qj)))
        w = np.ones(j - i)
        w[:fa] = np.sin(np.linspace(0, np.pi / 2, fa)) ** 2
        w[-fb:] = np.cos(np.linspace(0, np.pi / 2, fb)) ** 2
        s = first * HOP
        out[s + i:s + j] = x[s + i:s + j] * (1 - w) + z * w
        done.append(dict(quiet=(qi is not None, qj is not None), start=(s + i) / SR, end=(s + j) / SR, shift_in=da, shift_out=db_, level=float(db(rms(z)) - db(rms(x[s + i:s + j])))))
    return out, done

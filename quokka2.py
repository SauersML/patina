"""Does arp2 come out? quokka2.py BEFORE_DIR AFTER_DIR [START_SECONDS]: each folder has one WAV per track (arp2.wav and all the
others) from the same run, where the tracks leave their strips. START is where beat 64 lies in the files (whole song: 40.0; cut: 0).
Needs ears.py beside it. 'heard' is patina listen's formula (Moore, Glasberg, Baer 1997, ERB bands)."""
import os
import sys
import numpy as np
from scipy import signal
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ears
SR, db = 48000, ears.db
START = float(sys.argv[3]) if len(sys.argv) > 3 else 0.0


def tracks(d):
    out = {}
    for f in sorted(os.listdir(d)):
        if f.endswith('.wav') and f.split('.')[0].split('-')[-1] not in ('mix', 'master'):
            x = ears.load(os.path.join(d, f))
            out[f[:-4]] = x[int(START * SR):int((START + 20.57) * SR)]
    n = min(map(len, out.values()))
    own = [k for k in out if k.split('-')[-1] == 'arp2']
    assert len(own) == 1, ('no single arp2 track in', d, list(out))
    rest = sum(out[k][:n] for k in out if k != own[0])
    loud = sorted(((ears.loudness(v)[0], k) for k, v in out.items()), reverse=True)
    print('  %s: %s' % (d.rstrip('/').split('/')[-1], ', '.join('%s %.1f' % (k, l) for l, k in loud if l > -70)), 'LUFS')
    return out[own[0]][:n], rest


print('1. THE TRACKS, 64 to 96')
old_, rb = tracks(sys.argv[1])
new_, ra = tracks(sys.argv[2])
n = min(len(rb), len(ra))
old_, rb, new_, ra = old_[:n], rb[:n], new_[:n], ra[:n]
W = {'before': {'lufs': ears.loudness(rb + old_)[0]}, 'after': {'lufs': ears.loudness(ra + new_)[0]}}
print('  sum of the tracks: before %.2f, after %.2f LUFS; without arp2 %.2f and %.2f; arp2 alone %.2f and %.2f' % (
    W['before']['lufs'], W['after']['lufs'], *(ears.loudness(z)[0] for z in (rb, ra, old_, new_))))

# note times: 96 bpm, over the last 16 beats 96 - 10 smoothstep
g = np.linspace(0, 16, 16001)
p = g / 16
c = np.r_[0, np.cumsum(60 / (96 - 10 * (3 * p ** 2 - 2 * p ** 3)))[:-1] * .001]
beats = np.arange(64) * .5
T = np.where(beats < 16, beats * .625, 10 + np.interp(beats - 16, g, c))
F = np.array([v for pair in ((329.63, 440.0), (261.63, 349.23), (329.63, 392.0), (293.66, 392.0)) for v in pair * 8])
for name, z in (('old', old_), ('new', new_)):
    env = ears.both(signal.sosfiltfilt(signal.butter(4, 230, 'high', fs=SR, output='sos'), z, axis=0), 3)
    off = []
    for q in T:
        i = int(q * SR)
        v = env[max(0, i - 1200):i + 2400]
        off.append(np.argmax(np.diff(v[::48])) - min(i, 1200) / 48)
    print('  %s arp2 starts where the score says: %+.0f ms in the middle, %+.0f to %+.0f | alone %.1f LUFS' % (name, np.median(off), min(off), max(off), ears.loudness(z)[0]))

BANDS = 38
number = lambda f: 21.4 * np.log10(1 + .00437 * f)
hz = lambda m: (10 ** (m / 21.4) - 1) / .00437
C = hz(np.arange(BANDS) + 1.5)
P = 4 * C / (24.7 * (1 + .00437 * C))
G = np.abs(C[None] - C[:, None]) / C[:, None]
spread = (1 + P[:, None] * G) * np.exp(-P[:, None] * G)
spread /= spread.sum(1, keepdims=True)
kk = C / 1000
quiet = 3.64 * kk ** -.8 - 6.5 * np.exp(-.6 * (kk - 3.3) ** 2) + 1e-3 * kk ** 4


def left(e, o, hides=.5):
    Q, A = 2.36, 4.72
    e, o = e * Q, o * Q
    h = hides * o + Q
    m = lambda x: (x + A) ** .2
    with np.errstate(divide='ignore', invalid='ignore'):
        v = m(e + o) - A ** .2 - (m(o + h) - m(Q)) * (h / e) ** .3
    return np.where(e <= h, 0, np.maximum(np.nan_to_num(v), 0))


def power(x, N, at):
    """one-sided power per bin, both sides added, windows centred on the samples `at`"""
    w = np.hanning(N + 1)[:N]
    x = np.pad(x, ((N, N), (0, 0)))
    f = np.stack([x[i + N - N // 2:i + N + N // 2] for i in at])
    return (np.abs(np.fft.rfft(f * w[None, :, None], axis=1)) ** 2).sum(2) * 2 / (N * N * .375)


def bands(P, N):
    q = np.clip(number(np.arange(N // 2 + 1) * SR / N).astype(int), 1, None) - 1
    out = np.zeros((len(P), BANDS))
    for i in range(BANDS):
        out[:, i] = P[:, (q == i) & (np.arange(N // 2 + 1) > 0)].sum(1)
    return out


gain = 10 ** ((75 - (W['before']['lufs'] + .691) - quiet) / 10)
excite = lambda P, N: gain * (bands(P, N) @ spread.T)


def parts(N, at):
    """excitation of the old arp2, the new one, and what plays beside each"""
    return tuple(excite(power(z, N, at), N) for z in (old_, new_, rb, ra))


print('\n3. HOW MUCH OF ARP2 IS LEFT (patina listen says 0 % and 20 %)')
at = np.arange(0, n, 2048)
old, new, cb, ca = parts(4096, at)
place = np.minimum(np.searchsorted(np.r_[T[8::8], 1e9], at / SR, 'right'), 7)
for name, s, r in (('before', old, cb), ('after', new, ca)):
    al, le = left(s, 0 * r).sum(1), left(s, r).sum(1)
    le2 = left(s, r, .25).sum(1)
    print('  %-26s %5.1f %%  (a more generous ear, hidden only from 6 dB under: %5.1f %%) | per four beats: %s' % (
        name, 100 * le.sum() / al.sum(), 100 * le2.sum() / al.sum(), ' '.join('%3.0f' % (100 * le[place == q].sum() / al[place == q].sum()) for q in range(8))))

print('\n4. THE 64 ATTACKS (first 43 ms of each note, at the note\'s own pitch against everything else there)')
at = (T * SR).astype(int) + 1024
old, new, cb, ca = parts(2048, at)
for name, s, r, f0 in (('before', old, cb, F), ('after', new, ca, 4 * F)):
    i = np.clip(number(f0).astype(int) - 1, 0, BANDS - 1)
    j = np.arange(64)
    snr = db(s[j, i]) - db(r[j, i])
    fr = left(s, r).sum(1) / left(s, 0 * r).sum(1)
    print('  %-6s own pitch against the rest: middle %+.1f dB, %+.1f to %+.1f | over -3 dB: %d, over -6: %d, over 0: %d | some of it left: %d, over 5 %%: %d, over 15 %%: %d of 64' % (
        name, np.median(snr), snr.min(), snr.max(), (snr > -3).sum(), (snr > -6).sum(), (snr > 0).sum(), (fr > 0).sum(), (fr > .05).sum(), (fr > .15).sum()))
    print('         by pitch: ' + ' | '.join('%4.0f Hz %+.1f dB' % (q, np.median(snr[f0 == q])) for q in np.unique(f0)))
    weak = np.flatnonzero(snr < -3) if name == 'after' else np.flatnonzero(snr > -3)
    print('         %s at beats: %s' % ('hidden' if name == 'after' else 'heard', ' '.join('%.1f' % (64 + beats[q]) for q in weak[:20]) or 'none'))

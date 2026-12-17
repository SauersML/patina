"""rain6.py BOUNCE v1 v2 ...: does `tone` do anything, is a drop ever louder than its stroke, and is the rain a reverb of the same length?
Renders its own songs beside cb<v>.patch, four at a time, and empties each recording once it is measured."""
import os, re, subprocess, sys
from multiprocessing import Pool
import numpy as np, soundfile as sf
from scipy.signal import butter, sosfiltfilt, lfilter, hilbert
from scipy.ndimage import median_filter
db = lambda v: 10 * np.log10(np.maximum(v, 1e-20)); BOUNCE, V = sys.argv[1], sys.argv[2:]
bar = 'E1:0.75 E1:0.25 R:0.5 B1:0.5 E1:0.5 G1:0.75 D2:0.25 E1:0.5'; two = f'  {bar}\n  {bar}\n  E1:0.5\n'
NOTES = 'C1 D1 E1 F1 G1 A1 B1 C2 D2 E2 F1 D1'.split(); STEP = 8.0
def heard(x, r):
    for f0, G, Q, shelf in ((1681.9745, 3.99984, .7071752, 1), (38.13547, 0, .5003270, 0)):
        K = np.tan(np.pi * f0 / r); a = 1 + K / Q + K * K
        if shelf: g = 10 ** (G / 20); B = g ** .4996667741545416; b = [(g + B * K / Q + K * K) / a, 2 * (K * K - g) / a, (g - B * K / Q + K * K) / a]
        else: b = [1, -2, 1]
        x = lfilter(b, [1, 2 * (K * K - 1) / a, (1 - K / Q + K * K) / a], x, axis=0)
    return x
def render(name, text):
    # a version is a patch and a limit: f:1.4 is cbf.patch with LAB_CAP=1.4
    v = re.search(r'synth=cb(\w)(?::([\d.]+))?(?::([\d.]+))?', text); text = text.replace(v[0], 'synth=cb' + v[1])
    open(name + '.song', 'w').write(text); p = subprocess.run([BOUNCE, name + '.song', name + '.wav', '--no-normalize'], capture_output=True, text=True, env=dict(os.environ, LAB_CAP=v[2] or '99', LAB_DENSE=v[3] or '1'))
    if p.returncode: raise SystemExit(f'BROKEN {name}: ' + (p.stdout + p.stderr)[-600:])
    x, r = sf.read(name + '.wav', always_2d=True); os.truncate(name + '.wav', 0); return x, r
def tone(a):
    v, t = a; x, r = render(f't6-{v}-{int(100 * t)}', f'bpm 100\ntail 8\nautomate reverb_wet\n0\n\ntrack d synth=cb{v} burst=1 tone={t}\n' + two)
    m = x.mean(1); w = int(.4 * r); rows = []
    for i in range(0, len(m) - w, w // 4):
        P = np.abs(np.fft.rfft(m[i:i + w] * np.hanning(w))) ** 2; q = np.fft.rfftfreq(w, 1 / r); rows.append((P.sum(), P[(q >= 2500) & (q < 5000)].sum() / (P.sum() + 1e-30)))
    e = np.array(rows); on = e[:, 0] > e[:, 0].max() / 100; P = np.abs(np.fft.rfft(m)) ** 2; q = np.fft.rfftfreq(len(m), 1 / r); part = lambda a, b: float(db(P[(q >= a) & (q < b)].sum() / P[q > 20].sum()))
    fr = np.abs(np.fft.rfft(m[:int(5.1 * r)])) ** 2; fq = np.fft.rfftfreq(int(5.1 * r), 1 / r); gr = e[:int(4.7 * 10)]; band = e[:, 0] * e[:, 1]; late = float(db(band[int(5.4 * 10):].max() / np.median(gr[:, 0])))
    U = P * (q > 200) * (q < 12000); c = np.cumsum(U) / U.sum(); l = float(-.691 + db((heard(x, r)[:int(5.1 * r)] ** 2).sum(1).mean()))
    return f'TONE {v:9s} {t:4.2f} | 200-1k {part(200, 1000):6.1f}  1-2k5 {part(1000, 2500):6.1f}  2k5-5k {part(2500, 5000):6.1f} | above 200 Hz: middle {q[np.searchsorted(c, .5)]:5.0f} Hz, mean {(U * q).sum() / U.sum():5.0f} Hz, upper tenth from {q[np.searchsorted(c, .9)]:5.0f} Hz | 2k5-5k at worst, while loud {float(db(e[on, 1].max())):6.1f}, in the groove {float(db(gr[gr[:, 0] > gr[:, 0].max() / 100, 1].max())):6.1f} (all of it {float(db(fr[(fq >= 2500) & (fq < 5000)].sum() / fr[fq > 20].sum())):6.1f}), after it against the groove {late:6.1f}, anywhere {float(db(e[:, 1].max())):6.1f} | {l:.1f} LUFS'
def single(a):
    v, b, t = a; H = []
    for on, off in (('strokes', 'rains'), ('rains', 'strokes')):
        x, r = render(f's6-{v}-{int(100 * b)}-{int(100 * t)}-{on}', f'bpm 60\ngate 0.1\ntail 8\nautomate reverb_wet\n0\n\ntrack d synth=cb{v} burst={b} tone={t} {on}=1 {off}=0\n  ' + ' '.join(f'{n}:{STEP:g}' for n in NOTES) + '\n')
        h = (heard(x, r) ** 2).sum(1); H.append(np.concatenate([[0], np.cumsum(np.pad(h, (0, max(0, int(len(NOTES) * STEP * r) + 1 - len(h)))))]))
    out = []
    for win in (.125, .25):
        w = int(win * r); d = []
        for i in range(len(NOTES)):
            s = int(i * STEP * r); L = [db((c[s + w:s + int(STEP * r)] - c[s:s + int(STEP * r) - w]) / w) for c in H]; d.append(L[1][int(.15 * r):].max() - L[0].max())
        out.append(f'{win * 1000:.0f} ms: worst {max(d):+5.1f} ({NOTES[int(np.argmax(d))]}), middle {np.median(d):+5.1f}, louder {sum(y > 0 for y in d):2d}/12')
    return f'DROP {v:9s} burst {b:4.2f} tone {t:3.1f} | drop against its stroke, dB, in ' + ' | '.join(out)
def tail(a, made=None):
    name, text = a; x, r = made or render(name, text); at = int((4.8 + .35) * r); e = (x ** 2).sum(1)[at:]; s = np.cumsum(e[::-1])[::-1]; s = db(s / s[0]); T = [float(np.argmax(s < -k) / r) for k in (10, 20)]
    env = np.abs(hilbert(sosfiltfilt(butter(4, [200, 6000], 'band', fs=r, output='sos'), x.mean(1)))); n = int(.004 * r); env = np.convolve(env, np.ones(n) / n, 'same'); out = []
    for a0, a1 in ((.4, 4.8), (5.2, 7.2)):
        u = 20 * np.log10(env[int(a0 * r):int(a1 * r)][::n] + 1e-7); d = u - median_filter(u, 151, mode='nearest'); out.append(np.percentile(d, 95) - np.median(d))
    return f'TAIL {name:14s} | falls by 10 dB in {T[0]:.2f} s, by 20 dB in {T[1]:.2f} s | single drops out of the bed: groove running {out[0]:.1f} dB, after it {out[1]:.1f} dB'
def level(a):
    v, t = a; o = []
    for b in (0, .25, .5, .75, 1):
        x, r = render(f'l6-{v}-{int(100 * b)}-{int(100 * t)}', f'bpm 60\ngate 0.1\ntail 4\nautomate reverb_wet\n0\n\ntrack d synth=cb{v} burst={b} tone={t}\n  E1:0.5\n'); c = np.concatenate([[0], np.cumsum((heard(x, r) ** 2).sum(1))]); w = int(.4 * r); o.append(-.691 + float(db((c[w:] - c[:-w]).max() / w)))
    return f'LEVEL {v:9s} tone {t:3.1f} | loudest 400 ms on E1, burst 0/.25/.5/.75/1: ' + ' '.join(f'{y:6.1f}' for y in o) + ' LUFS'
def long(a):
    from scipy.signal import fftconvolve
    v, rt = a; x, r = render(f'dry-{rt}', head + f'0\n\ntrack d synth=cb{v} burst=0\n' + two); n = int(rt * r); d = np.random.default_rng(1); h = d.standard_normal((n, 2)) * np.exp(-6.9078 * np.arange(n) / n)[:, None]; h /= np.sqrt((h ** 2).sum(0))
    y = np.pad(x, ((0, max(0, int(14 * r) - len(x))), (0, 0))); return tail((f'plain-{rt:g}s', None), (y + fftconvolve(y, h, axes=0)[:len(y)], r))
def carry(a):
    v, t = a; o = []
    for on, off in (('strokes', 'rains'), ('rains', 'strokes')):
        x, r = render(f'c6-{v}-{int(100 * t)}-{on}', head + f'0\n\ntrack d synth=cb{v} burst=1 tone={t} {on}=1 {off}=0\n' + two); n = int(4.8 * r); o.append((-.691 + float(db((heard(x, r)[:n] ** 2).sum(1).mean())), -.691 + float(db((sosfiltfilt(butter(2, 200, 'high', fs=r, output='sos'), heard(x, r)[:n], axis=0) ** 2).sum(1).mean()))))
    return f'CARRY {v:9s} tone {t:3.1f} | groove: strokes {o[0][0]:6.1f}, rain {o[1][0]:6.1f} LUFS, rain against strokes {o[1][0] - o[0][0]:+5.1f} dB; above 200 Hz {o[1][1] - o[0][1]:+5.1f} dB'
def go(j): return j[0](j[1])
head = 'bpm 100\ntail 8\nautomate reverb_wet\n'
J = [(tone, (v, t)) for v in V for t in (0, .25, .5, .75, 1)] + [(single, (v, b, t)) for v in V for b, t in [(b, 1) for b in (.25, .4, .5, .6, .7, .8, .9, 1)] + [(1, .5), (1, 0)]]
J += [(level, (v, 1)) for v in V] + [(long, (V[0], rt)) for rt in (6, 7, 8, 9, 10)] + [(carry, (v, t)) for v in V for t in (.5, .9)] + [(tail, (f'rain-{v}', head + f'0\n\ntrack d synth=cb{v} burst=1\n' + two)) for v in V]
with Pool(4) as p:
    for l in p.imap(go, J): print(l, flush=True)

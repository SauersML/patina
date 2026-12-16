"""cut.py SONGS: 15 s of each song where before and after differ most, once as they come out, once equally loud.
Reads SONGS/NAME-before.wav and -after.wav, writes SONGS/pairs/."""
import os, struct, sys, wave
import numpy as np
D = sys.argv[1]; os.makedirs(D + '/pairs', exist_ok=True)


def load(p):
    b = open(p, 'rb').read(); i = 12
    while i < len(b) - 8:
        k, n = b[i:i + 4], struct.unpack('<I', b[i + 4:i + 8])[0]
        if k == b'fmt ': tag, ch, fs, _, _, bits = struct.unpack('<HHIIHH', b[i + 8:i + 24])
        if k == b'data': d = b[i + 8:i + 8 + n]; break
        i += 8 + n + (n & 1)
    if bits == 32: x = np.frombuffer(d, '<f4').astype(float)
    elif bits == 16: x = np.frombuffer(d, '<i2') / 32768
    else:
        a = np.frombuffer(d, np.uint8).reshape(-1, 3).astype(np.int32)
        x = ((a[:, 0] | a[:, 1] << 8 | a[:, 2] << 16) << 8 >> 8) / 2 ** 23
    return x.reshape(-1, ch), fs


def lufs(x, fs):
    n = len(x); z = np.exp(-2j * np.pi * np.fft.rfftfreq(n, 1 / fs) / fs)
    def bq(f0, q, g=None):
        k = np.tan(np.pi * f0 / fs); a0 = 1 + k / q + k * k; b = [1, -2, 1]
        if g is not None:
            vh = 10 ** (g / 20); vb = vh ** 0.4996667741545416
            b = [(vh + vb * k / q + k * k) / a0, 2 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0]
        return (b[0] + b[1] * z + b[2] * z * z) / (1 + 2 * (k * k - 1) / a0 * z + (1 - k / q + k * k) / a0 * z * z)
    h = bq(1681.974450955533, 0.7071752369554196, 3.999843853973347) * bq(38.13547087602444, 0.5003270373238773)
    y = np.fft.irfft(np.fft.rfft(x, axis=0) * h[:, None], n, axis=0) ** 2; w, s = int(.4 * fs), int(.1 * fs)
    c = np.vstack([np.zeros(y.shape[1]), np.cumsum(y, 0)]); st = np.arange(0, n - w, s)
    e = ((c[st + w] - c[st]) / w).sum(1); L = -0.691 + 10 * np.log10(e + 1e-20)
    if not (L > -70).any(): return -99.0
    r = -0.691 + 10 * np.log10(e[L > -70].mean()) - 10
    return -0.691 + 10 * np.log10(e[(L > -70) & (L > r)].mean())


def save(p, x, fs):
    v = np.round(np.clip(x, -1, 1 - 2 ** -23) * 2 ** 23).astype('<i4').reshape(-1); b = v.view(np.uint8).reshape(-1, 4)[:, :3]
    with wave.open(p, 'wb') as w: w.setnchannels(x.shape[1]); w.setsampwidth(3); w.setframerate(fs); w.writeframes(b.tobytes())


db = lambda v: 20 * np.log10(v + 1e-12)
for name in sorted({f[:-11] for f in os.listdir(D) if f.endswith('-before.wav')}):
    (a, fs), (b, _) = (load(f'{D}/{name}-{s}.wav') for s in ('before', 'after'))
    n = min(len(a), len(b)); a, b = a[:n], b[:n]
    print(f'{name}: {n/fs:.1f} s, whole {lufs(a, fs):.1f} / {lufs(b, fs):.1f} LUFS, peak {db(abs(a).max()):.1f} / {db(abs(b).max()):.1f} dBFS')
    h = fs // 2; k = n // h
    ea, eb, ed = (np.sqrt((x[:k * h].reshape(k, -1) ** 2).mean(1)) for x in (a, b, a - b))
    print('   level per 5 s, before:', ' '.join(f'{db(np.sqrt((ea[i:i+10]**2).mean())):.0f}' for i in range(0, k, 10)))
    print('   level per 5 s, after: ', ' '.join(f'{db(np.sqrt((eb[i:i+10]**2).mean())):.0f}' for i in range(0, k, 10)))
    if not ed.any(): print('   the same to the bit, no pair'); continue
    # where the two are furthest apart, counting only what is loud enough to hear
    d = ed / (np.maximum(ea, eb) + 0.02 * max(ea.max(), eb.max())); m = min(30, k)
    i = int(np.argmax([d[j:j + m].mean() for j in range(k - m + 1)])) * h; z = min(n, i + 15 * fs)
    env = np.ones(z - i); e = fs // 100; env[:e] = np.linspace(0, 1, e); e = fs // 2; env[-e:] = np.cos(np.linspace(0, np.pi / 2, e)) ** 2
    A, B = a[i:z] * env[:, None], b[i:z] * env[:, None]; la, lb = lufs(A, fs), lufs(B, fs)
    print(f'   pair from {i/fs:.1f} to {z/fs:.1f} s: {la:.1f} / {lb:.1f} LUFS, peak {db(abs(A).max()):.1f} / {db(abs(B).max()):.1f} dBFS')
    # as they come out: one gain for both, so that the louder one peaks at -1 dBFS
    g = 10 ** (-1 / 20) / max(abs(A).max(), abs(B).max())
    save(f'{D}/pairs/{name}-as-it-comes-before.wav', A * g, fs); save(f'{D}/pairs/{name}-as-it-comes-after.wav', B * g, fs)
    goal = min(-18.0, la - db(abs(A).max()) - 1, lb - db(abs(B).max()) - 1)
    for s, x, l in (('before', A, la), ('after', B, lb)):
        save(f'{D}/pairs/{name}-equally-loud-{s}.wav', x * 10 ** ((goal - l) / 20), fs)
    print(f'   as it comes: both turned by {db(g):+.1f} dB; equally loud: {goal:.1f} LUFS')

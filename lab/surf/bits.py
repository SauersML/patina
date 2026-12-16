"""The yawn table, operation for operation as src/wavetable.rs does it, and its checksum. No sine of anybody's library."""
import re, struct, math, time, numpy as np
RS = "src/"
T = [int(h, 16) for h in re.findall(r"0x[0-9a-f]{16}", open(RS + "lanes.rs").read())[:32]]
b2f = lambda b: struct.unpack("<d", struct.pack("<Q", b))[0]; f2b = lambda f: struct.unpack("<Q", struct.pack("<d", f))[0]
f32 = lambda x: float(np.float32(x))
def exp2(x):
    S = 6755399441055744.0 / 32.0; kd = x + S; k = f2b(kd); r = x - (kd - S); s = b2f((T[k % 32] + (k << 47)) % 2**64)
    return f32(((0.05550361559341535 * r + 0.2402284522445722) * (r * r) + (0.6931471806916203 * r + 1.0)) * s)
TAU, PI = 2 * math.pi, math.pi
def sine(x):
    x = x - 1.0 if x > 0.75 else 0.5 - x if x > 0.25 else x
    t = TAU * x; term = s = t
    for n in range(1, 11):
        m = float(2 * n); term *= -t * t / (m * (m + 1.0)); s += term
    return s
def yawn(k, p):
    centre = 2.0 * exp2(f32(4.0 * f32(p))); r = k / centre; near = 2.0 / (r + 1.0 / r); n3 = near * near * near; hump = n3 * n3 * n3 * n3
    open_ = 1.0 / (1.0 + r * r / 16.0); even = 0.25 + 0.75 * p if k % 2.0 == 0.0 else 1.0; top = max((k - 200.0) / 100.0, 0.0)
    return (0.3 + 8.0 * hump) * open_ * even / (k * (1.0 + top * top))
C, H, L = 33, 512, 4096
def transform(re_, im, sines):
    n = len(re_); lg = n.bit_length() - 1; j = np.array([int(format(i, f"0{lg}b")[::-1], 2) for i in range(n)]); re_, im = re_[j], im[j]; half = 1
    while half < n:
        turn = np.arange(half) * (L // (2 * half)); c, s = sines[turn + L // 4], sines[turn]; R, I = re_.reshape(-1, 2 * half), im.reshape(-1, 2 * half)
        a0, a1, b0, b1 = R[:, :half].copy(), I[:, :half].copy(), R[:, half:].copy(), I[:, half:].copy()
        x = b0 * c; y = b1 * s; u = x - y; x = b0 * s; y = b1 * c; v = x + y
        R[:, half:], I[:, half:], R[:, :half], I[:, :half] = a0 - u, a1 - v, a0 + u, a1 + v; half *= 2
    return re_, im
t0 = time.time(); sines = np.array([sine(i / L) for i in range(L)]); cyc = [[yawn(float(k), c / (C - 1)) for k in range(1, H + 1)] for c in range(C)]
for c, cy in enumerate(cyc):
    power = 0.0
    for a in cy: power += a * a
    hf = 0.5 * math.sqrt(2.0 / (3.0 * power)); cyc[c] = [hf * a for a in cy]
top, last, total, h, bands = float(H), None, 0, 0, 0
while top >= 1.0:
    m = int(top)
    if m != last:
        bands += 1; ln = (8 if m > 128 else 16) * max(m, 16); ln = 1 << (ln - 1).bit_length(); out = []
        for q in range(0, C, 2):
            z = [np.zeros(ln), np.zeros(ln)]; pair = cyc[q:q + 2]
            for part, cy in enumerate(pair):
                for i, a in enumerate(cy[:m]):
                    k, turned = i + 1, 1 - part; x = k / ln; cu = sine(0.5 * x) / (PI * x); a = a / (cu * cu * cu * cu); a = a if i % 2 == 0 else -a; a = -a if part == 0 else a
                    z[turned][k] += a; z[turned][ln - k] -= a
            z = transform(z[0], z[1], sines)
            for part in range(len(pair)): w = z[part].astype("<f4"); out += [w[-1:], w, w[:2]]
        v = np.concatenate(out); total += len(v)
        for b in v.view("<u4").tolist(): h = ((h ^ b) * 0x100000001b3) & (2**64 - 1)
    last = m; top *= 0.7937005259841 if m > 64 else 0.8908987181404
print(f"{bands} bands, {total} points, {total * 4 / 1e6:.2f} MB, checksum {h:#x}, {time.time() - t0:.1f} s")

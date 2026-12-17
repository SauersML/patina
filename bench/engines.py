"""Two ways to move a voice. Both get the take, its marks (samples), the
voiced runs, and cents to add as a function of the take's sample."""
import numpy as np
from numba import njit

SR = 44100
TAPS = 24
PH = 512


def _table():
    half = TAPS // 2
    tab = np.zeros((PH + 1, TAPS))
    for p in range(PH + 1):
        x = np.arange(TAPS) - half + 1 - p / PH
        w = 0.42 + 0.5 * np.cos(np.pi * x / half) + 0.08 * np.cos(2 * np.pi * x / half)
        r = np.sinc(x) * np.where(np.abs(x) <= half, w, 0)
        tab[p] = r / r.sum()
    return tab


TAB = _table()


@njit(cache=True)
def read(x, pos, tab):
    k = int(np.floor(pos))
    u = (pos - k) * PH
    ph = min(int(u), PH - 1)
    u -= ph
    b = k - TAPS // 2 + 1
    acc = 0.0
    for t in range(TAPS):
        j = b + t
        if 0 <= j < len(x):
            acc += (tab[ph, t] * (1 - u) + tab[ph + 1, t] * u) * x[j]
    return acc


def all_marks(vm, runs, n, u=0.005 * SR):
    """Voiced marks with unvoiced ones every 5 ms in the gaps."""
    out = []
    cur = 0.0
    for a, b in runs:
        ms = [m for m in vm if a <= m < b]
        if len(ms) < 3:
            continue
        gap = ms[0] - cur
        k = max(1, int(np.ceil(gap / u)))
        out += [(cur + gap * i / k, 0) for i in range(k)]
        out += [(m, 1) for m in ms]
        cur = ms[-1] + (ms[-1] - ms[-2])
    gap = n - cur
    k = max(1, int(np.ceil(gap / u)))
    out += [(cur + gap * i / k, 0) for i in range(k)]
    return np.array([m for m, _ in out]), np.array([v for _, v in out])


def psola(x, vm, runs, cents):
    """Patina's `render` on main 57da2757, with no change of time."""
    pos, voi = all_marks(vm, runs, len(x))
    n = len(x)
    starts = [(i, pos[i]) for i in range(1, len(pos)) if voi[i] and not voi[i - 1]]
    gs = []
    t = 0.0
    c = 0
    while t < n + 1:
        while c < len(starts) and starts[c][1] <= t + 1e-6:
            c += 1
        st = starts[c] if c < len(starts) else None
        m = int(np.argmin(np.abs(pos - t)))
        if st:
            m = min(m, st[0] - 1)
        gap = pos[m + 1] - pos[m] if m + 1 < len(pos) else pos[m] - pos[m - 1]
        if voi[m]:
            r = 2 ** (cents(pos[m]) / 1200)
            src, cr, step = pos[m], gap, gap / r
            k = m - 1
            while k >= 0 and not voi[k]:
                k -= 1
            cl = pos[m] - pos[k] if k >= 0 else np.inf
        else:
            src, cl, cr, step = t, np.inf, np.inf, min(gap, 2048.0)
        gs.append((t, src, cl, cr))
        step = max(step, 1.0)
        if st and st[1] - t < step + 1e-6:
            t = st[1]
        elif st and not voi[m] and st[1] - t < 2 * step:
            t += 0.5 * (st[1] - t)
        else:
            t += step
    y = np.zeros(n)
    _lay(x, y, np.array(gs), TAB)
    return y, {}


@njit(cache=True)
def _lay(x, y, g, tab):
    for i in range(len(g)):
        t = g[i, 0]
        nx = g[i + 1, 0] - t if i + 1 < len(g) else np.inf
        pv = t - g[i - 1, 0] if i > 0 else nx
        if not np.isfinite(nx):
            nx = pv
        l = min(pv, g[i, 2])
        r = min(nx, g[i, 3])
        for n in range(max(0, int(np.ceil(t - l))), min(len(y), int(np.ceil(t + r)))):
            d = n - t
            w = 0.5 * (1 + np.cos(np.pi * d / (l if d < 0 else r)))
            if w > 0:
                y[n] += w * read(x, g[i, 1] + d, tab)


# --------------------------------------------------------------- read head

def tone_line(vm, runs, cents, n, ramp=0.010 * SR):
    """Speed of the read head per take sample, and the length of the cycle
    there: the ratio inside a voiced run, easing to 1 just outside it."""
    i = np.arange(n, dtype=float)
    v = np.zeros(n)
    for a, b in runs:
        v = np.maximum(v, np.clip(np.minimum((i - a) / ramp + 1, (b - i) / ramp + 1), 0, 1))
    speed = 2 ** (cents(i) * v / 1200)
    cyc = np.full(n, 0.005 * SR)
    for a, b in runs:
        ms = vm[(vm >= a) & (vm < b)]
        if len(ms) > 2:
            d = np.diff(ms)
            s = (i >= a) & (i < b)
            cyc[s] = np.interp(i[s], 0.5 * (ms[1:] + ms[:-1]), d)
    return speed, cyc, v


@njit(cache=True)
def _likeness(x, p, q, h):
    """How alike the take is round p and round q, within h samples: 1 - the
    energy of the difference over the energy of both."""
    a = int(round(p))
    b = int(round(q))
    d = 0.0
    e = 1e-12
    for k in range(-h, h + 1):
        if 0 <= a + k < len(x) and 0 <= b + k < len(x):
            u = x[a + k]
            w = x[b + k]
            d += (u - w) * (u - w)
            e += u * u + w * w
    return 1 - d / e


@njit(cache=True)
def _head(x, speed, want, cyc, v, vm, out_n, tab, fade, quiet, mu, reach):
    """The path of the read head: position per output sample, and where it
    goes on after a splice."""
    n = len(x)
    y = np.zeros(out_n)
    path = np.zeros(out_n)
    p = 0.0
    old = -1.0           # the place it left, while fading
    left = 0
    total = 1
    nj = 0
    mi = 0               # next mark
    i_last = -1
    rho = 1.0
    for t in range(out_n):
        k = min(max(int(p), 0), n - 1)
        sp = speed[k]
        c = cyc[k]
        # once in every cycle, at its quiet place, ask which cycle to go on in
        while mi < len(vm) and vm[mi] < p:
            mi += 1
        if left == 0 and v[k] == 0 and p != t:
            rho = max(0.0, _likeness(x, p, t, int(0.5 * c)))
            old = p
            p = float(t)
            total = max(8, int(c))
            left = total
            mi = 0
            while mi < len(vm) and vm[mi] < p:
                mi += 1
        # phase since the last mark
        if left == 0 and abs(sp - 1) + abs(p - t) > 1e-9:
            ask = False
            skip = 1 - sp / want[k]  # of a cycle, in every cycle
            if mi > 0 and mi < len(vm) and vm[mi] - vm[mi - 1] < 2.2 * c:
                cl = vm[mi] - vm[mi - 1]
                if p - vm[mi - 1] >= (quiet + max(0.0, -skip)) * cl and i_last != mi:
                    ask = True
                    i_last = mi
            slip = p - t
            if ask:
                best = (slip / c) ** 2 if skip == 0 else 1e9
                bj = 0
                h = int(0.5 * c)
                for j in range(-reach, reach + 1):
                    a = mi - 1 + j
                    if (j == 0 and skip == 0) or a < 0 or a >= len(vm):
                        continue
                    q = vm[a] + (p - vm[mi - 1]) + skip * cl
                    if abs(vm[a] - vm[mi - 1]) > (abs(j) + 0.6) * c:
                        continue
                    s2 = q - t
                    if (s2 / c) ** 2 + 0.02 >= best:
                        continue
                    cost = (s2 / c) ** 2 + mu * (1 - _likeness(x, p, q, h)) + 0.02
                    if cost < best:
                        best = cost
                        bj = j
                if bj != 0 or skip != 0:
                    old = p
                    p = vm[mi - 1 + bj] + (p - vm[mi - 1]) + skip * cl
                    rho = max(0.0, _likeness(x, old, p, h))
                    room = min(fade, 1.0 - quiet - abs(skip)) if skip != 0 else fade
                    total = max(8, int(max(room, 0.1) * c / sp))
                    left = total
                    nj += 1
                    mi = max(0, mi + bj - 1)
                    while mi < len(vm) and vm[mi] < p:
                        mi += 1
                    i_last = mi
        path[t] = p
        if left > 0:
            w = 0.5 + 0.5 * np.cos(np.pi * (1 - left / total))  # of the old
            # as strong as either, however alike the two are
            g = 1 / np.sqrt(w * w + (1 - w) * (1 - w) + 2 * w * (1 - w) * rho)
            y[t] = g * (w * read(x, old, tab) + (1 - w) * read(x, p, tab))
            old += sp
            left -= 1
        else:
            y[t] = read(x, p, tab)
        # outside the voice the head drifts back to the clock
        k = min(max(int(p), 0), n - 1)
        p += speed[k]
    return y, path, nj


def levels(x, vm, runs, cyc, at, grid_u=200.0, cycles=3.0, K=None):
    """Log level of every harmonic of the voice round the places `at`."""
    N = 4096
    fr = SR / N
    out = []
    f0s = []
    for p in at:
        c = cyc[min(max(int(p), 0), len(cyc) - 1)]
        half = int(cycles * c / 2)
        a = int(round(p))
        idx = np.arange(a - half, a + half + 1)
        seg = np.where((idx >= 0) & (idx < len(x)), x[np.clip(idx, 0, len(x) - 1)], 0)
        w = 0.5 + 0.5 * np.cos(np.pi * (idx - a) / (half + 1))
        X = np.abs(np.fft.rfft(seg * w, N)) ** 2
        f0 = SR / c
        k = np.arange(1, int(SR / 2 / f0) + 1)
        # the strongest line within a tenth of the spacing
        L = np.full(len(k), -np.inf)
        for d in np.linspace(-0.1, 0.1, 5):
            L = np.maximum(L, np.interp((k + d) * f0 / fr, np.arange(len(X)), X))
        out.append(10 * np.log10(L + 1e-14))
        f0s.append(f0)
    return out, np.array(f0s)


def throat(y, path, x, vm, runs, cyc, speed, voiced, hop=0.005, avg=3, shape="line",
           cycles=3.0, wide=0.0, own=False, lift=0.0, cut=0.0):
    """Give every place of the moved sound the colour the take has there:
    each 10 ms piece through a short filter, E(f) / E(f / speed)."""
    H = int(hop * SR)
    N = 4096
    f = np.fft.rfftfreq(N, 1 / SR)
    cen = np.arange(0, len(y) + H, H)
    ps = path[np.minimum(cen, len(y) - 1)]
    # the colour is the voice's: just outside a run, the one at its edge
    inside = np.zeros(len(x), bool)
    for a, b in runs:
        c = int(cyc[(a + b) // 2])
        inside[a + c:b - c] = True
    ok = np.flatnonzero(inside)
    if len(ok):
        j = np.clip(np.searchsorted(ok, ps), 1, len(ok) - 1)
        near = np.where(ps - ok[j - 1] < ok[j] - ps, ok[j - 1], ok[j])
        ps_m = np.where(inside[np.clip(ps.astype(int), 0, len(x) - 1)], ps, near)
    else:
        ps_m = ps
    L, f0s = levels(x, vm, runs, cyc, ps_m, cycles=cycles)
    win = 0.5 + 0.5 * np.cos(np.pi * np.arange(-H, H + 1) / H)
    out = y.copy()
    for i, c in enumerate(cen):
        sp = speed[min(max(int(ps[i]), 0), len(speed) - 1)]
        if abs(sp - 1) < 1e-7:
            continue
        lo, hi = max(0, i - avg), min(len(L), i + avg + 1)
        m = min(len(L[j]) for j in range(lo, hi))
        ww = np.array([1 - abs(j - i) / (avg + 1) for j in range(lo, hi)])
        ww *= np.array([abs(f0s[j] / f0s[i] - 1) < 0.2 for j in range(lo, hi)])
        E = sum(w * L[j][:m] for w, j in zip(ww, range(lo, hi))) / ww.sum()
        if wide:
            E = _wide(E, wide)
        k = f / f0s[i]
        if own:
            # what each harmonic lacks at its new place, read between them
            n = np.arange(1, m + 1)
            g = _between(_between(E, n * sp, shape) - E, k / sp, shape)
        else:
            g = _between(E, k, shape) - _between(E, k / sp, shape)
        g = np.clip(g, -24, 24) * np.log(10) / 20
        q = np.fft.irfft(g, N)
        q[1:N // 2] *= 2
        q[N // 2 + 1:] = 0
        if lift:
            T = lift * SR / f0s[i]
            u = np.arange(N) / T
            q *= np.where(u < 1, 0.5 + 0.5 * np.cos(np.pi * np.clip(u, 0, 1)), 0)
        h = np.fft.irfft(np.exp(np.fft.rfft(q, N)), N)
        h[0] -= 1
        if cut:
            # over before the pulse after next
            u = np.arange(N) / (cut * SR / f0s[i])
            h *= np.where(u < 0.5, 1, np.where(u < 1, 0.5 - 0.5 * np.cos(2 * np.pi * u), 0))
        seg = np.zeros(N)
        a = c - H
        idx = np.arange(a, a + 2 * H + 1)
        ok = (idx >= 0) & (idx < len(y))
        seg[:2 * H + 1][ok] = (y[np.clip(idx, 0, len(y) - 1)] * win)[ok]
        r = np.fft.irfft(np.fft.rfft(seg) * np.fft.rfft(h), N)
        r = r[:3000]
        j = np.arange(a, a + 3000)
        ok = (j >= 0) & (j < len(y))
        out[j[ok]] += r[ok]
    return out


def _wide(E, s):
    """Levels averaged over what the ear hears as one: s of the harmonic's
    number to each side."""
    n = np.arange(len(E))
    out = np.empty(len(E))
    for k in n:
        h = 1 + s * (k + 1)
        j = n[max(0, int(k - h)):int(k + h) + 2]
        w = np.clip(1 - np.abs(j - k) / h, 0, 1)
        out[k] = (w * E[j]).sum() / w.sum()
    return out


def _between(E, k, shape):
    """The level at harmonic number k (not whole), read from whole ones."""
    n = np.arange(1, len(E) + 1)
    if shape == "line":
        return np.interp(k, n, E)
    # a smooth curve through the levels (Catmull-Rom)
    e = np.concatenate([[E[0], E[0]], E, [E[-1], E[-1], E[-1]]])
    u = np.clip(k, 1, len(E))
    i = np.floor(u).astype(int)
    d = u - i
    p0, p1, p2, p3 = e[i], e[i + 1], e[i + 2], e[i + 3]
    return p1 + 0.5 * d * (p2 - p0 + d * (2 * p0 - 5 * p1 + 4 * p2 - p3 + d * (3 * (p1 - p2) + p3 - p0)))


def head(x, vm, runs, cents, fade=0.5, quiet=0.45, mu=1.0, reach=2, colour="line",
         avg=3, cycles=3.0, ramp=0.0001, wide=0.0, own=False, lift=0.0, cut=0.0, cap=1e9):
    n = len(x)
    speed, cyc, v = tone_line(vm, runs, cents, n, ramp * SR)
    want = speed
    top = 2 ** (min(cap, 5000) / 1200)
    speed = np.clip(want, 1 / top, top) if cap < 5000 else want
    y, path, nj = _head(x, speed, want, cyc, v, vm, n, TAB, fade, quiet, mu, reach)
    info = {"splices": int(nj), "slip_ms": float(np.max(np.abs(path - np.arange(n)))) / SR * 1e3}
    if colour:
        y = throat(y, path, x, vm, runs, cyc, speed, v, avg=avg, shape=colour, cycles=cycles,
                   wide=wide, own=own, lift=lift, cut=cut)
    return y, info

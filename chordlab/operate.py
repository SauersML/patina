"""Chord in, notes out: fit the lines, then share out the lines that several notes stand on."""
import numpy as np
from scipy.ndimage import uniform_filter1d
import scalpel as S
from scalpel import Fit, Note, lines, refine, add, D, SR

W0 = 2 * D / 3                                             # sum of a hat squared: what noise of variance 1 leaves in a knot
smooth = lambda p, k: uniform_filter1d(p, k, axis=-1, mode="nearest")


class Part:
    """One note's partial: envelope c on knots from the note's own onset grid (that of its line), at w."""
    def __init__(self, line, on, w, c, share):
        self.line, self.on, self.w, self.c, self.share = line, on, w, c, share


def guess(known, h, k0, K, slope0=-2.0):
    """log |c|^2 that partial h should have, from what is known of the note {h': (first knot, log power, trust)}: a straight
    line in log h through the neighbours, leaning towards the usual fall of 6 dB an octave. Also how far to trust it."""
    hs = np.array(list(known)); trust = np.array([known[q][2] for q in hs])
    w = trust * np.exp(-np.abs(hs - h) / 2.0)
    keep = w > 1e-3 * w.max(); hs, w = hs[keep], w[keep]
    lp = np.stack([np.interp(np.arange(K) + k0, np.arange(len(v)) + s, v) for s, v, _ in (known[q] for q in hs)])
    xh = np.log(hs / h); sw = w.sum(); mx = (w * xh).sum() / sw; my = (w[:, None] * lp).sum(0) / sw
    lean = 0.1 * sw
    slope = (((w * (xh - mx))[:, None] * (lp - my)).sum(0) + lean * slope0) / ((w * (xh - mx) ** 2).sum() + lean)
    return my - slope * mx, sw / (sw + 1)


def beats(c, a, rot, kappa=0.3):
    """One complex size per member for the whole note, from c = sum of z_q sqrt(a_q) rot_q: the beats and the different decays
    tell members apart (common amplitude modulation, Li, Woodruff & Wang 2009). Also how well they can be told apart (0..1)."""
    tot = np.mean(np.abs(c) ** 2, 1); tot = smooth(tot, 9) + 1e-9 * tot.max()
    A = np.sqrt(a / tot) * rot
    ind = max(1.0, 0.1 * SR / D) * kappa ** 2              # knots that repeat each other
    G = A.conj() @ A.T
    z = np.linalg.solve(G / ind + np.eye(len(a)), A.conj() @ (c / np.sqrt(tot)[:, None]) / ind)
    d = np.sqrt(np.diag(G).real + 1e-20); off = np.abs(G / d / d[:, None] - np.eye(len(a)))
    return z, 1 - off.max(1)


def by_beats(fit, notes, c):
    """A note that hides under another (the upper one of an octave) has no clear partial to tell its pitch by.
    Its beats against the other do: the f0 and B under which two steady partials explain every shared line best."""
    clear = np.zeros(len(notes), int)
    for l in fit.lines:
        if len(l.members) == 1 and l.members[0][1] <= 12:
            clear[l.members[0][0]] += 1
    for k in np.where(clear < 3)[0]:
        me = notes[k]
        if me.sure >= 3:
            continue
        use = []
        for i, l in enumerate(fit.lines):
            mine = [h for q, h, _ in l.members if q == k]
            if mine and mine[0] <= 8 and len(l.members) == 2:
                K = fit.nk[i]; tot = np.mean(np.abs(c[i, :K]) ** 2, 1); tot = smooth(tot, 9) + 1e-9 * tot.max()
                t = np.arange(K) * D
                keep = t >= max(notes[q].on for q, _, _ in l.members) - l.on + 2 * D
                other = next(w for q, _, w in l.members if q != k)
                y = c[i, :K] / np.sqrt(tot)[:, None] * np.exp(-1j * (other - l.w) * t)[:, None]
                # late, quiet knots say little
                g = np.sqrt(tot / tot.max()) ** 0.5
                use.append((mine[0], other, (y * g[:, None])[keep], g[keep], t[keep]))
        if not use:
            continue

        def miss(f0, B):
            e = 0.0
            for h, other, y, g, t in use:
                r = np.exp(1j * (2 * np.pi * h * f0 * np.sqrt(1 + B * h * h) / SR - other) * t)
                a, b, n = np.sum(g * g), np.sum(g * g * r), len(t)
                det = (a + 1) ** 2 - abs(b) ** 2
                p, q = (g[:, None] * y).sum(0), ((g * r.conj())[:, None] * y).sum(0)
                u, v = ((a + 1) * p - b * q) / det, ((a + 1) * q - b.conj() * p) / det
                e += np.sum(np.abs(y - (g[:, None] * (u + r[:, None] * v))) ** 2) / np.sum(np.abs(y) ** 2)
            return e
        best = (miss(me.f0, me.B), me.f0, me.B)
        for step, span in ((0.5, 8), (0.1, 5)):                # cents
            mid = best
            for d in np.arange(-span, span + 1) * step * (1.5 if step == 0.5 else 1):
                for B in ((0, 2e-5, 5e-5, 1e-4, 1.5e-4, 2e-4, 3e-4, 4e-4, 5.5e-4, 7e-4) if step == 0.5 else mid[2] * np.array([.8, .9, 1, 1.1, 1.2])):
                    f0 = mid[1] * 2 ** (d / 1200); e = miss(f0, B)
                    if e < best[0]:
                        best = (e, f0, B)
        me.f0, me.B = best[1:]
    for l in fit.lines:
        l.members = [(k, h, 2 * np.pi * notes[k].law(h) / SR) if clear[k] < 3 else (k, h, w) for k, h, w in l.members]


def share(fit, notes, c, rounds=2):
    """Every line's envelope handed out to its members."""
    pw = smooth(np.mean(np.abs(c) ** 2, 2), 9) + 1e-9 * np.mean(np.abs(c) ** 2, 2).max()
    base = min(l.on for l in fit.lines)
    first = [int(round((l.on - base) / D)) for l in fit.lines]
    known = [{} for _ in notes]
    parts = [{} for _ in notes]
    crowd = []
    for i, l in enumerate(fit.lines):
        K = fit.nk[i]
        if len(l.members) == 1:
            k, h, w = l.members[0]
            known[k][h] = (first[i], np.log(pw[i, :K]), 1.0)
            parts[k][h] = Part(i, l.on, w, c[i, :K], np.ones(K))
            continue
        alive = np.stack([np.arange(K) >= int(round((notes[k].on - l.on) / D)) for k, _, _ in l.members]).astype(float)
        rot = np.stack([np.exp(1j * (w - l.w) * np.arange(K) * D) for _, _, w in l.members])
        crowd.append((i, l, K, alive, rot, pw[i, :K]))
        a = pw[i, :K] / alive.sum(0) * alive
        z, told = beats(c[i, :K], a, rot)
        for q, (k, h, _) in enumerate(l.members):
            if told[q] > 0.3:
                known[k][h] = (first[i], np.log(a[q] * np.mean(np.abs(z[q]) ** 2) + 1e-12 * pw[i, :K]), told[q] ** 2)
    for i, l, K, alive, rot, tot in crowd:
        own = [{h_: v for h_, v in known[k].items() if h_ != h} for k, h, _ in l.members]
        g = [guess(o, h, first[i], K) if o else (np.log(tot / 4), 0.3) for o, (_, h, _) in zip(own, l.members)]
        G = np.stack([v for v, _ in g]); trust = np.array([t for _, t in g])[:, None]
        a = np.exp(np.minimum(G, np.log(tot) + 3)) * alive + 1e-3 * tot * alive
        for _ in range(20):                                    # what is there, split; each share drawn to what its neighbours say
            got = tot * a / a.sum(0)
            a = np.exp((1 - trust) * np.log(got + 1e-20) + trust * G) * alive + 1e-3 * tot * alive
        a = tot * a / a.sum(0)
        z, told = beats(c[i, :K], a, rot)
        est = (np.sqrt(a) * rot)[:, :, None] * z[:, None, :]
        left = c[i, :K][None] - est.sum(0)[None]
        p = np.mean(np.abs(est) ** 2, 2) + 0.05 * a + 1e-30; s = p / p.sum(0)
        est = est + s[:, :, None] * left
        for q, (k, h, w) in enumerate(l.members):
            parts[k][h] = Part(i, l.on, l.w, est[q], s[q])
    return parts


OPT = dict(tau=0.5, passes=2, merge=5.0, floor=1e-4)
def operate(x, notes, verbose=False):
    tau, passes, merge = OPT["tau"], OPT["passes"], OPT["merge"]
    fit = Fit(x, lines(notes, len(x), merge), tau)
    P0 = smooth(np.mean(np.abs(fit.rhs / (0.5 * D)) ** 2, 2), 9)
    floor = 1e-9 * P0.max()
    amp2, s2, c = P0, np.full(P0.shape, np.mean(x ** 2) * 1e-3 + 1e-12), None
    for k in range(passes):
        c = fit.solve(np.sqrt(amp2 + floor), s2, c=c)
        amp2 = smooth(np.mean(np.abs(c) ** 2, 2), 9)
        loud = np.zeros_like(amp2)                             # -40 dB under what sounds there: no model is better than that
        for i, l in enumerate(fit.lines):
            near = np.abs(fit.f - fit.f[i]) < 200
            for j in np.where(near)[0]:
                q = np.arange(fit.K) + int(round((l.on - fit.lines[j].on) / D)); ok = (q >= 0) & (q < fit.K)
                loud[i] += np.where(ok, amp2[j][np.clip(q, 0, fit.K - 1)], 0) / 2
        s2 = np.maximum(smooth(np.mean(np.abs(fit.rho) ** 2, 2), 5) / W0, OPT["floor"] * loud + 1e-12)
        if verbose:
            print("pass", k, "cg", fit.iters, "gap", ["%.0e" % g for g in fit.gap])
    fit.c = c
    by_beats(fit, notes, c)
    fit.parts = share(fit, notes, c)
    return fit


def sound(parts, n, ch=1, ratio=1.0, gain=1.0):
    out = np.zeros((n, ch))
    for p in parts.values():
        add(out, p.on, p.w * ratio, p.c * gain)
    return out


def split(fit, n):
    out = [sound(p, n, fit.x.shape[1]) for p in fit.parts]
    return out, fit.x[:n] - sum(out)


def edit(fit, changes):
    """changes {note: (cents, gain)}. A line nobody touches stays as it was recorded, bit for bit."""
    n, ch = len(fit.x), fit.x.shape[1]
    diff = np.zeros((n, ch))
    on = [[] for _ in fit.lines]
    for k, ps in enumerate(fit.parts):
        for h, p in ps.items():
            on[p.line].append((k, p))
    for i, l in enumerate(fit.lines):
        if not any(k in changes for k, _ in on[i]):
            continue
        add(diff, l.on, l.w, -fit.c[i, :fit.nk[i]])
        # two partials nobody can tell apart came out in step, so their levels add up to too little: give each its due
        e = sum(np.sum(np.abs(p.c) ** 2) for _, p in on[i])
        up = np.sqrt(np.clip(np.sum(np.abs(fit.c[i, :fit.nk[i]]) ** 2) / (e + 1e-30), 1, 4)) if len(on[i]) > 1 else 1.0
        for k, p in on[i]:
            cents, g = changes.get(k, (0.0, 1.0))
            if g > 0:
                add(diff, p.on, p.w * 2 ** (cents / 1200), p.c * g * up)
    return fit.x + diff


def si_sdr(est, ref):
    est, ref = est.ravel(), ref.ravel()
    a = np.dot(est, ref) / (np.dot(ref, ref) + 1e-20)
    return float(10 * np.log10(np.sum((a * ref) ** 2) / (np.sum((est - a * ref) ** 2) + 1e-20)))

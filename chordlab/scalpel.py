"""The scalpel: takes a chord apart into its notes, by a joint least-squares fit of every partial.

A note is a set of partials. Partial h of a note sits at h f0 sqrt(1 + B h^2); its complex envelope is a chain of
hat functions D apart that starts at the note's onset. All partials of all notes are fitted together, so partials
that lie close (or on top of each other) are shared out by the fit and not cut by a filter. The prior on an envelope
is a Gaussian process: size a(t) (from the note's own clear partials), correlation time tau. That is the Vold-Kalman
order tracker (Vold & Leuridan 1993; Feldbauer & Hoeldrich, DAFx 2000) with a prior in the manner of
Badeau's HR-NMF (2011) and the partial-overlap work of Virtanen & Klapuri (2002) and Li, Woodruff & Wang (2009).
"""
import numpy as np
from scipy.sparse import csr_matrix
from scipy.ndimage import median_filter
from scipy.linalg import cholesky_banded, cho_solve_banded

SR = 44100
D = 441            # knot spacing, samples
FMAX = 200.0       # partials further apart than this do not see each other
CLUSTER = 12.0
WIDE = 6
AGAIN = 4
TOP = 10000.0      # partials above this stay in the rest


class Note:
    def __init__(self, on, off, f0, B=0.0):
        self.on, self.off, self.f0, self.B = int(on), int(off), float(f0), float(B)
        self.sure = 0                      # clear partials its pitch rests on

    def law(self, h):
        return h * self.f0 * np.sqrt(1 + self.B * h * h)


# ---------------------------------------------------------------- where the partials are

def spectrum(x, a, n, pad=4):
    w = np.hanning(n + 1)[:n]
    s = np.zeros(n); y = x[a:a + n]; s[:len(y)] = y
    return np.abs(np.fft.rfft(s * w, pad * n)) / w.sum() * 2, SR / (pad * n)


def peak(S, df, f, reach):
    lo, hi = int((f - reach) / df), int((f + reach) / df) + 2
    if lo < 1 or hi >= len(S) - 1:
        return None
    k = lo + int(np.argmax(S[lo:hi]))
    if k in (lo, hi - 1) or S[k] < S[k - 1] or S[k] < S[k + 1]:
        return None
    a, b, c = np.log(S[k - 1:k + 2] + 1e-12)
    d = 0.5 * (a - c) / (a - 2 * b + c)
    return (k + d) * df, np.exp(b - 0.25 * (a - c) * d)


def refine(x, notes, reach=35.0):
    """f0 and B of every note from its clear partials in a long window, from the lowest partials up."""
    a = max(n.on for n in notes) + int(0.03 * SR)
    end = min(min(n.off for n in notes), len(x))
    n = min(int(1.0 * SR), end - a)
    s, df = spectrum(x, a, n)
    res = 2.0 * SR / n                    # half the main lobe of the window
    m = int(60 / df)
    floor = 5 * median_filter(s, 2 * m + 1, mode="nearest")
    for top in (4, 6, 10, 16, 25, 40):
        for k, me in enumerate(notes):
            others = np.concatenate([m.law(np.arange(1, int(TOP / m.f0) + 1)) for j, m in enumerate(notes) if j != k] or [np.zeros(1)])
            hs, fs, ws = [], [], []
            for h in range(1, top + 1):
                f = me.law(h)
                if f > 6000 or np.min(np.abs(others - f)) < 1.5 * res:
                    continue
                cents = reach if top == 4 else 12.0
                p = peak(s, df, f, max(3 * df, min(f * cents / 1731, 0.4 * me.f0)))
                if p is None or p[1] < floor[int(f / df)]:
                    continue
                hs.append(h); fs.append(p[0]); ws.append(p[1] / floor[int(f / df)])
            if not hs:
                continue
            hs, fs, ws = np.array(hs, float), np.array(fs), np.array(ws)
            w = np.sqrt(np.minimum(ws, 30)) * np.minimum(hs, 8)
            fit_B = len(hs) >= 5 and hs.max() >= 8
            keep = np.ones(len(hs), bool)
            for _ in range(4):
                y = (fs / hs) ** 2
                if fit_B and keep.sum() >= 4:
                    c = np.linalg.lstsq(np.stack([np.ones(len(hs)), hs ** 2], 1)[keep] * w[keep, None], y[keep] * w[keep], rcond=None)[0]
                    f0, B = np.sqrt(c[0]), np.clip(c[1] / c[0], 0, 5e-3)
                else:
                    f0, B = np.sqrt(np.average(y[keep] / (1 + me.B * hs[keep] ** 2), weights=w[keep])), me.B
                err = 1200 * np.log2(fs / (hs * f0 * np.sqrt(1 + B * hs ** 2)))
                new = np.abs(err) < max(2.5, 2.5 * np.median(np.abs(err[keep])))
                if new.sum() < min(2, len(hs)):
                    break
                keep = new
            if abs(1200 * np.log2(f0 / me.f0)) < 60:
                me.f0, me.B, me.sure = f0, B, int(keep.sum())
    return notes


def onset(x, a, b):
    """Where the sound starts between samples a and b: the steepest rise of the level, in 1 ms steps, dated by its foot."""
    e = np.sqrt(np.convolve(x[a:b] ** 2, np.ones(44) / 44, "same")) + 1e-6 * np.abs(x).max()
    return a + int(np.argmax(e > 0.15 * np.percentile(e, 99)))


# ---------------------------------------------------------------- the fit

def hat_table(delta, first_p, first_q, dw):
    """K = sum b(t) b(t - delta) exp(j dw t), hats D wide each side; a first hat has no left half."""
    t = (np.arange(-D, D, 7) + 3.5)[None, :]
    bp = np.clip(1 - np.abs(t) / D, 0, None) * ((t >= 0) | (not first_p))
    bq = np.clip(1 - np.abs(t - delta) / D, 0, None) * ((t >= delta) | (not first_q))
    return 7 * np.sum(bp * bq * np.exp(1j * dw[:, None] * t), 1)


class Line:
    """What stands at one place in the spectrum: one partial, or several too close to be told apart by a filter."""
    def __init__(self, on, off, w, members):
        self.on, self.off, self.w, self.members = on, off, w, members      # members: (note, h, rad/sample)


def lines(notes, end, merge=5.0, top=TOP):
    ps = sorted((n.law(h), k, h) for k, n in enumerate(notes) for h in range(1, 400) if n.law(h) < min(top, 0.45 * SR))
    groups = []
    for p in ps:
        if groups and p[0] - groups[-1][-1][0] < merge and all(p[1] != q[1] for q in groups[-1]):
            groups[-1].append(p)
        else:
            groups.append([p])
    out = []
    for g in groups:
        low = min(g, key=lambda p: p[2])                       # the lowest partial number is as a rule the loudest
        out.append(Line(min(notes[k].on for _, k, _ in g), max(min(notes[k].off, end) for _, k, _ in g),
                        2 * np.pi * low[0] / SR, [(k, h, 2 * np.pi * f / SR) for f, k, h in g]))
    return out


class Fit:
    """All `lines` in x (samples, channels)."""

    def __init__(self, x, ls, tau=0.5):
        self.x, self.lines, self.tau = x if x.ndim == 2 else x[:, None], ls, tau
        self.P = len(ls)
        self.w = np.array([l.w for l in ls]); self.f = self.w * SR / (2 * np.pi)
        self.nk = np.array([max(3, (min(l.off, len(x)) - l.on) // D + 1) for l in ls])
        self.K = int(self.nk.max())
        self.live = np.arange(self.K)[None, :] < self.nk[:, None]
        self._gram(); self.rhs = self.look(self.x)

    # carriers start at phase 0 at each note's onset
    def look(self, x):
        """The inner product of x with every hat of every partial."""
        P, K = self.P, self.K
        rhs = np.zeros((P, K, x.shape[1]), complex)
        u = (np.arange(D) / D)
        for on, m in sorted({(l.on, int(k) - 1) for l, k in zip(self.lines, self.nk)}):
            idx = [i for i in range(P) if self.lines[i].on == on and self.nk[i] - 1 == m]
            seg = np.zeros((m * D, x.shape[1])); y = x[on:on + m * D]; seg[:len(y)] = y
            seg = seg.reshape(m, D, -1)
            for i in idx:
                e = np.exp(-1j * self.w[i] * np.arange(D))
                rot = np.exp(-1j * self.w[i] * D * np.arange(m))[:, None]
                rhs[i, :m] += np.einsum("mdc,d->mc", seg, e * (1 - u)) * rot
                rhs[i, 1:m + 1] += np.einsum("mdc,d->mc", seg, e * u) * rot
        return rhs

    def _gram(self):
        """Couplings: for every pair of near partials and every lag between their knots, a K-long array."""
        self.pairs = []
        for i in range(self.P):
            for j in range(self.P):
                if abs(self.f[i] - self.f[j]) > FMAX:
                    continue
                ni, nj = self.lines[i], self.lines[j]
                dw = self.w[j] - self.w[i]
                u = abs(dw) * SR / (2 * np.pi) / FMAX            # Parzen's taper: cut off bluntly, the matrix would not stay positive
                taper = 1 - 6 * u ** 2 + 6 * u ** 3 if u < 0.5 else 2 * (1 - u) ** 3
                shift = nj.on - ni.on                         # knot m' of j sits at shift + (m' - m) D from knot m of i
                l0 = int(np.floor(-shift / D))
                for lag in range(l0 - 2, l0 + 4):              # m' = m + lag
                    delta = shift + lag * D
                    if abs(delta) >= 2 * D:
                        continue
                    m = np.arange(self.K); q = m + lag
                    ok = (q >= 0) & (q < self.K) & self.live[i] & np.where((q >= 0) & (q < self.K), self.live[j][np.clip(q, 0, self.K - 1)], False)
                    if not ok.any():
                        continue
                    # phase of (theta_j - theta_i) at knot m of i
                    ph = np.exp(1j * (dw * (m * D) - self.w[j] * shift))
                    ph = ph * taper
                    g = 0.5 * hat_table(delta, False, False, np.array([dw]))[0] * ph
                    for a, b, which in ((True, False, m == 0), (False, True, q == 0), (True, True, (m == 0) & (q == 0))):
                        if (which & ok).any():
                            g = np.where(which, 0.5 * hat_table(delta, a, b, np.array([dw]))[0] * ph, g)
                    self.pairs.append((i, j, lag, np.where(ok, g, 0)))
        I = np.concatenate([i * self.K + np.arange(max(0, -l), min(self.K, self.K - l)) for i, j, l, g in self.pairs])
        J = np.concatenate([j * self.K + np.arange(max(0, -l), min(self.K, self.K - l)) + l for i, j, l, g in self.pairs])
        V = np.concatenate([g[max(0, -l):min(self.K, self.K - l)] for i, j, l, g in self.pairs])
        self.G = csr_matrix((V, (I, J)), (self.P * self.K,) * 2)

    def apply(self, c):
        return (self.G @ c.reshape(-1, c.shape[2])).reshape(c.shape)

    def prior(self, ia, tau=None):
        """Tridiagonal precision of g(t) / ia(t), g with correlation exp(-|t|/tau)."""
        tau = self.tau if tau is None else tau
        r = np.exp(-D / SR / np.broadcast_to(tau, (self.P,)))[:, None]
        q = 1 - r ** 2
        inner = self.live.copy(); inner[:, 0] = False
        inner &= np.arange(self.K)[None, :] != (self.nk - 1)[:, None]
        self.diag = np.where(self.live, np.where(inner, (1 + r ** 2) / q, 1 / q) * ia ** 2, 1.0)
        self.off = np.zeros((self.P, self.K))
        self.off[:, :-1] = np.where(self.live[:, 1:], -r / q * ia[:, 1:] * ia[:, :-1], 0)

    def lam(self, c):
        o = self.off[..., None]
        out = self.diag[..., None] * c
        out[:, :-1] += o[:, :-1] * c[:, 1:]; out[:, 1:] += o[:, :-1] * c[:, :-1]
        return out

    def solve(self, amp, s2, tau=None, it=30, c=None, again=None, tol=1e-4):
        """Posterior mean of the envelopes. amp (P, K): expected size, s2 (P, K): noise variance per sample."""
        self.prior(np.sqrt(2 * s2) / amp, tau)
        # preconditioner: clusters of partials closer than 12 Hz, solved exactly
        order = np.argsort(self.f); groups, cur = [], [order[0]]
        for i in order[1:]:
            if self.f[i] - self.f[cur[-1]] < CLUSTER and len(cur) < WIDE:
                cur.append(i)
            else:
                groups.append(cur); cur = [i]
        groups.append(cur)
        fac = []
        for gr in groups:
            s = len(gr); near = self._of(gr); bw = s * (max([1] + [abs(l) for *_, l, _ in near]) + 1)
            ab = np.zeros((bw + 1, s * self.K), complex)       # lower form: ab[r - c, c]
            for k, i in enumerate(gr):
                ab[0, k::s] += self.diag[i]
                ab[s, k::s] += self.off[i]
            for i, j, lag, g in near:
                m = np.arange(max(0, -lag), min(self.K, self.K - lag))
                r_, c_ = m * s + gr.index(i), (m + lag) * s + gr.index(j)
                low = r_ >= c_
                np.add.at(ab, ((r_ - c_)[low], c_[low]), g[m][low])
            fac.append((gr, cholesky_banded(ab, lower=True, check_finite=False)))

        def M(r):
            z = np.empty_like(r)
            for gr, L in fac:
                y = r[gr].transpose(1, 0, 2).reshape(-1, r.shape[2])
                z[gr] = cho_solve_banded((L, True), y, check_finite=False).reshape(self.K, len(gr), -1).transpose(1, 0, 2)
            return z

        b0 = np.vdot(self.rhs, M(self.rhs)).real
        self.iters = 0

        def cg(r):
            c = np.zeros_like(r); z = M(r); d = z.copy(); rz = np.vdot(r, z).real; stop = 1e-3 * rz
            for _ in range(it):
                if rz < max(stop, 0.1 * tol * b0):
                    break
                Ad = self.apply(d) + self.lam(d); al = rz / np.vdot(d, Ad).real
                c += al * d; r = r - al * Ad; z = M(r); new = np.vdot(r, z).real
                d = z + new / rz * d; rz = new; self.iters += 1
            return c
        # The tables leave out far partials and mirror images. So their solution is only a direction: the length of each
        # step comes from the signal itself, and the error can only fall (flexible conjugate gradients).
        n = len(self.x)
        c = np.zeros_like(self.rhs) if c is None else c.copy()
        r = self.look(self.x - self.synth(c, n)) - self.lam(c)
        self.gap, old = [], None
        for _ in range(again or AGAIN):
            d = cg(r)
            if old is not None:
                d = d - np.vdot(old[1], d).real / old[2] * old[0]
            Ad = self.look(self.synth(d, n)) + self.lam(d)
            dAd = np.vdot(d, Ad).real
            al = np.vdot(d, r).real / dAd
            c += al * d; r = r - al * Ad; old = (d, Ad, dAd)
            self.gap.append(float(np.vdot(r, M(r)).real / b0))
            if self.gap[-1] < tol:
                break
        self.rho = self.look(self.x - self.synth(c, len(self.x)))
        return c * self.live[..., None]

    def _of(self, gr):
        s = set(gr)
        return [p for p in self.pairs if p[0] in s and p[1] in s]

    def synth(self, c, n):
        out = np.zeros((n, c.shape[2]))
        for i, l in enumerate(self.lines):
            add(out, l.on, l.w, c[i, :self.nk[i]])
        return out


def add(out, on, w, c):
    """One partial, envelope c (knots, channels), carrier w rad/sample from phase 0 at sample `on`."""
    m = len(c) - 1
    if w > 0.95 * np.pi or m < 1:
        return
    u = (np.arange(D) / D)[None, :, None]
    e = np.exp(1j * w * np.arange(D))[None, :, None]; rot = np.exp(1j * w * D * np.arange(m))[:, None, None]
    y = ((c[:m, None] * (1 - u) + c[1:, None] * u) * e * rot).real.reshape(m * D, -1)
    b = min(len(out), on + m * D)
    out[on:b] += y[:b - on]

"""The solver again: conjugate gradients on the recording itself, helped by groups of neighbouring lines solved exactly.
No table of far couplings, so no taper that falsifies the near ones."""
import numpy as np, scalpel as S
from scalpel import D, SR
from scipy.linalg import cholesky_banded, cho_solve_banded
def hat_table(delta, first_p, first_q, dw):
    """The exact sum over samples: only then is a group's matrix surely positive."""
    t = np.arange(-D, D); bp = (1 - np.abs(t) / D) * ((t >= 0) | (not first_p)); bq = np.clip(1 - np.abs(t - delta) / D, 0, None) * ((t >= delta) | (not first_q))
    return np.array([np.sum(bp * bq * np.exp(1j * dw[0] * t))])
ORDER = 1; GAIN = 1.0; WIDE = 12; TOL = 1e-6; MOST = 40; LOG = None
def groups(f, idx):
    """Split at the widest gap until no group is larger than WIDE."""
    if len(idx) <= WIDE: return [list(idx)]
    g = np.diff(f[idx]); n = len(idx); u = np.arange(1, n) / n
    k = int(np.argmax(g * np.minimum(1, 4 * np.minimum(u, 1 - u)))) + 1
    return groups(f, idx[:k]) + groups(f, idx[k:])
def _gram(self):
    self.groups = groups(self.f, np.argsort(self.f)); self.near = []
    for gr in self.groups:
        near = []
        for i in gr:
            for j in gr:
                ni, nj = self.lines[i], self.lines[j]; dw = np.array([self.w[j] - self.w[i]]); shift = nj.on - ni.on; l0 = int(np.floor(-shift / D))
                for lag in range(l0 - 1, l0 + 3):
                    delta = shift + lag * D
                    if abs(delta) >= 2 * D: continue
                    m = np.arange(self.K); q = m + lag; qq = np.clip(q, 0, self.K - 1)
                    ok = (q >= 0) & (q < self.K) & self.live[i] & self.live[j][qq]
                    if not ok.any(): continue
                    ph = np.exp(1j * (dw * (m * D) - self.w[j] * shift)); g = 0.5 * hat_table(delta, False, False, dw)[0] * ph
                    for a, b, which in ((True, False, m == 0), (False, True, q == 0), (True, True, (m == 0) & (q == 0))):
                        if (which & ok).any(): g = np.where(which, 0.5 * hat_table(delta, a, b, dw)[0] * ph, g)
                    near.append((i, j, lag, np.where(ok, g, 0)))
        self.near.append(near)
def prior(self, ia, tau=None):
    """Precision of g(t) / ia(t): bands[l][i, k] ties knots k and k + l. ORDER 1: g forgets itself over tau, with corners.
    ORDER 2: critically damped, so g is smooth and has 40 dB less at 40 Hz."""
    r = np.exp(-D / SR / self.tau); a = np.array([1, -r] if ORDER == 1 else [1, -2 * r, r * r]); n = len(a) - 1
    var = 1 - r * r if n == 1 else (1 - r * r) ** 3 / (1 + r * r)
    self.bands = [np.zeros((self.P, self.K)) for _ in range(n + 1)]
    for i, K in enumerate(self.nk):
        if n == 1: self.bands[0][i, 0] += 1
        else:
            q = 2 * r / (1 + r * r); self.bands[0][i, :2] += 1 / (1 - q * q); self.bands[1][i, 0] -= q / (1 - q * q)
        for u in range(n + 1):
            for v in range(u + 1): self.bands[u - v][i, n - u:K - u] += a[u] * a[v] / var     # innovation k holds knots k - u and k - v
    for l, b in enumerate(self.bands): b[:, :self.K - l] *= ia[:, :self.K - l] * ia[:, l:]
    self.bands[0] = np.where(self.live, self.bands[0], 1.0)
def lam(self, c):
    out = self.bands[0][..., None] * c
    for l, b in enumerate(self.bands[1:], 1):
        out[:, :-l] += b[:, :-l, None] * c[:, l:]; out[:, l:] += b[:, :-l, None] * c[:, :-l]
    return out
def solve(self, amp, s2, tau=None, c=None, **_):
    self.prior(np.sqrt(2 * GAIN * s2) / amp); fac = []
    for gr, near in zip(self.groups, self.near):
        s = len(gr); bw = s * (max([1] + [abs(l) for *_, l, _ in near]) + 1); ab = np.zeros((bw + 1, s * self.K), complex)
        for k, i in enumerate(gr):
            for l, b in enumerate(self.bands): ab[l * s, k::s] += b[i]
        for i, j, lag, g in near:
            m = np.arange(max(0, -lag), min(self.K, self.K - lag)); r_, c_ = m * s + gr.index(i), (m + lag) * s + gr.index(j); low = r_ >= c_
            np.add.at(ab, ((r_ - c_)[low], c_[low]), g[m][low])
        fac.append(cholesky_banded(ab, lower=True, check_finite=False))
    def M(r):
        z = np.empty_like(r)
        for gr, L in zip(self.groups, fac):
            z[gr] = cho_solve_banded((L, True), r[gr].transpose(1, 0, 2).reshape(-1, r.shape[2]), check_finite=False).reshape(self.K, len(gr), -1).transpose(1, 0, 2)
        return z
    n = len(self.x); b0 = np.vdot(self.rhs, M(self.rhs)).real
    c = np.zeros_like(self.rhs) if c is None else c.copy(); left = self.look(self.x - self.synth(c, n)); r = left - self.lam(c)
    z = M(r); d = z.copy(); rz = np.vdot(r, z).real; self.gap = [rz / b0]
    while self.gap[-1] > TOL and len(self.gap) <= MOST:
        G = self.look(self.synth(d, n)); Ad = G + self.lam(d); al = rz / np.vdot(d, Ad).real
        c += al * d; left -= al * G; r -= al * Ad; z = M(r); new = np.vdot(r, z).real; d = z + new / rz * d; rz = new; self.gap.append(rz / b0)
        if LOG: LOG(self, c)
    self.rho = left; self.iters = len(self.gap) - 1
    return c * self.live[..., None]
S.Fit._gram, S.Fit.solve, S.Fit.prior, S.Fit.lam = _gram, solve, prior, lam

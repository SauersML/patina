// src/plate/ritz.rs
//
//! The eigenmodes of a free rectangular Kirchhoff plate, and the coupling
//! coefficients that make a thin one nonlinear (von Karman).
//!
//! A free plate has no closed-form modes. They are found the way Ritz found
//! Chladni's figures: write the shape as a sum of known functions, ask for
//! the stationary points of the energy
//!
//!   U = D/2 int (w_xx^2 + w_yy^2 + 2 nu w_xx w_yy + 2 (1 - nu) w_xy^2)
//!   T = rho h omega^2 / 2 int w^2
//!
//! and solve the symmetric eigenproblem that falls out. The free edge's
//! conditions (no bending moment, no shear) are natural ones, so any complete
//! smooth basis will do; products of Legendre polynomials are orthonormal
//! (the mass matrix is the identity) and converge fast.
//!
//! The plate has unit area, u and v run 0..1 across it, its sides are
//! sqrt(aspect) and 1/sqrt(aspect), and every shape is normalised to
//! int phi^2 = 1. A mode's frequency number is lambda = omega a^2 sqrt(rho h
//! / D) for the square of side a, the number Leissa tabulates.
//!
//! The plate's mirror symmetries split the problem into four (even or odd
//! across each axis), and a square's diagonal symmetry splits two of those
//! again, so the matrices stay small and symmetric modes never mix.
//!
//! A square plate's even-odd modes come in pairs of exactly one frequency:
//! f(x, y) and f(y, x). Any mixture of a pair is a mode too; the ones sand
//! shows are the sum and the difference, with a nodal line down a diagonal,
//! as when the plate is held at a point on it. The set holds the sum, then
//! the difference (the instrument pulls their frequencies a hair apart).

use std::sync::{Arc, Mutex};

/// Modes a plate is solved for. Free-plate modes are about as dense as
/// 1.05 per fundamental at every height (Weyl: lambda / 4 pi of them), so
/// 360 reach some 320 times the fundamental.
pub const PLATE_MODES: usize = 360;
/// The lowest of them that bend and stretch the plate nonlinearly.
pub const NL_MODES: usize = 256;
/// Airy stress functions carried (see `Coupling`).
pub const NL_STRESSES: usize = 20;
/// Polynomials along each side.
const DEGREE: usize = 60;
/// The even ones of them, or the odd ones: a mode is made of one or the other.
const HALF: usize = DEGREE / 2;
/// Poisson's ratio of the metals here.
pub const NU: f64 = 0.33;

// ---------------------------------------------------------------------------
// Polynomials
// ---------------------------------------------------------------------------

/// The Legendre polynomials orthonormal on 0..1 and their first two
/// derivatives (in u), degrees 0..n, at u.
fn legendre(n: usize, u: f64) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let x = 2.0 * u - 1.0;
    let (mut p, mut d, mut dd) = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    for k in 0..n {
        let kf = k as f64;
        match k {
            0 => p[0] = 1.0,
            1 => {
                p[1] = x;
                d[1] = 1.0;
            }
            _ => {
                p[k] = ((2.0 * kf - 1.0) * x * p[k - 1] - (kf - 1.0) * p[k - 2]) / kf;
                // P'_k = P'_{k-2} + (2k - 1) P_{k-1}, and once more
                d[k] = d[k - 2] + (2.0 * kf - 1.0) * p[k - 1];
                dd[k] = dd[k - 2] + (2.0 * kf - 1.0) * d[k - 1];
            }
        }
    }
    for k in 0..n {
        let s = ((2 * k + 1) as f64).sqrt();
        p[k] *= s;
        d[k] *= 2.0 * s; // du = dx / 2
        dd[k] *= 4.0 * s;
    }
    (p, d, dd)
}

/// Gauss-Legendre nodes and weights on 0..1 (Newton on P_n).
fn gauss(n: usize) -> (Vec<f64>, Vec<f64>) {
    let (mut u, mut w) = (vec![0.0; n], vec![0.0; n]);
    for i in 0..n {
        let mut x = -(std::f64::consts::PI * (i as f64 + 0.75) / (n as f64 + 0.5)).cos();
        let mut dp = 1.0;
        for _ in 0..100 {
            let (mut a, mut b) = (1.0, x);
            for k in 2..=n {
                let kf = k as f64;
                (a, b) = (b, ((2.0 * kf - 1.0) * x * b - (kf - 1.0) * a) / kf);
            }
            dp = n as f64 * (x * b - a) / (x * x - 1.0);
            let dx = b / dp;
            x -= dx;
            if dx.abs() < 1e-15 {
                break;
            }
        }
        u[i] = 0.5 * (x + 1.0);
        w[i] = 1.0 / ((1.0 - x * x) * dp * dp);
    }
    (u, w)
}

/// The one-dimensional energy integrals over 0..1: int p_i'' p_j'',
/// int p_i'' p_j and int p_i' p_j', each n x n.
fn integrals(n: usize) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let (u, w) = gauss(n + 2);
    let (mut a, mut b, mut c) = (vec![0.0; n * n], vec![0.0; n * n], vec![0.0; n * n]);
    for (&u, &w) in u.iter().zip(&w) {
        let (p, d, dd) = legendre(n, u);
        for i in 0..n {
            for j in 0..n {
                a[i * n + j] += w * dd[i] * dd[j];
                b[i * n + j] += w * dd[i] * p[j];
                c[i * n + j] += w * d[i] * d[j];
            }
        }
    }
    (a, b, c)
}

// ---------------------------------------------------------------------------
// The symmetric eigenproblem
// ---------------------------------------------------------------------------

/// Eigenvalues (ascending) and eigenvectors (one a row) of the symmetric
/// n x n `a`: Householder reduction to tridiagonal form, then implicit QL,
/// after EISPACK's TRED2 and TQL2. The reduction starts from the last row, so
/// a matrix whose large entries are at the bottom right (these are: a high
/// polynomial's bending energy grows like the eighth power of its degree)
/// keeps the small eigenvalues' accuracy.
fn eigh(mut a: Vec<f64>, n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut e = vec![0.0; n];
    let mut tau = vec![0.0; n];
    // a's rows keep the Householder vectors: row i's first i entries
    for i in (1..n).rev() {
        let (head, tail) = a.split_at_mut(i * n);
        let v = &mut tail[..i];
        if v[..i - 1].iter().all(|x| *x == 0.0) {
            e[i] = v[i - 1];
            continue;
        }
        let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let alpha = if v[i - 1] > 0.0 { -norm } else { norm };
        e[i] = alpha;
        v[i - 1] -= alpha;
        let t = 2.0 / dot(v, v);
        tau[i] = t;
        // p = t A v, over the full symmetric leading block
        let mut p: Vec<f64> = (0..i).map(|r| t * dot(&head[r * n..r * n + i], v)).collect();
        let k = 0.5 * t * dot(&p, v);
        for (p, v) in p.iter_mut().zip(v.iter()) {
            *p -= k * v;
        }
        for r in 0..i {
            let (vr, pr) = (v[r], p[r]);
            for ((a, &pc), &vc) in head[r * n..r * n + i].iter_mut().zip(&p).zip(v.iter()) {
                *a -= vr * pc + pr * vc;
            }
        }
    }
    let mut d: Vec<f64> = (0..n).map(|i| a[i * n + i]).collect();
    // the eigenvectors are z's rows: z starts as the reduction, transposed
    let mut z = vec![0.0; n * n];
    for i in 0..n {
        z[i * n + i] = 1.0;
    }
    for i in 1..n {
        if tau[i] == 0.0 {
            continue;
        }
        let v = &a[i * n..i * n + i];
        for r in 0..i {
            let row = &mut z[r * n..r * n + i];
            let s = tau[i] * dot(row, v);
            for (x, v) in row.iter_mut().zip(v) {
                *x -= s * v;
            }
        }
    }
    e.copy_within(1.., 0);
    e[n - 1] = 0.0;
    for l in 0..n {
        for _ in 0..200 {
            let mut m = l;
            while m + 1 < n && e[m].abs() > f64::EPSILON * (d[m].abs() + d[m + 1].abs()) {
                m += 1;
            }
            if m == l {
                break;
            }
            let mut g = (d[l + 1] - d[l]) / (2.0 * e[l]);
            let mut r = g.hypot(1.0);
            g = d[m] - d[l] + e[l] / (g + r.copysign(g));
            let (mut s, mut c, mut p) = (1.0, 1.0, 0.0);
            let mut i = m;
            let mut split = false;
            while i > l {
                i -= 1;
                let f = s * e[i];
                let b = c * e[i];
                r = f.hypot(g);
                e[i + 1] = r;
                if r == 0.0 {
                    d[i + 1] -= p;
                    e[m] = 0.0;
                    split = true;
                    break;
                }
                s = f / r;
                c = g / r;
                g = d[i + 1] - p;
                r = (d[i] - g) * s + 2.0 * c * b;
                p = s * r;
                d[i + 1] = g + p;
                g = c * r - b;
                let (lo, hi) = z.split_at_mut((i + 1) * n);
                for (x, y) in lo[i * n..].iter_mut().zip(hi[..n].iter_mut()) {
                    let f = *y;
                    *y = s * *x + c * f;
                    *x = c * *x - s * f;
                }
            }
            if split {
                continue;
            }
            d[l] -= p;
            e[l] = g;
            e[m] = 0.0;
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| d[i].total_cmp(&d[j]));
    let vals = order.iter().map(|&i| d[i]).collect();
    let mut vecs = Vec::with_capacity(n * n);
    for &i in &order {
        vecs.extend_from_slice(&z[i * n..(i + 1) * n]);
    }
    (vals, vecs)
}

/// A dot product eight abreast (one running sum would keep it scalar).
#[inline]
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = [0.0f64; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f64 = ca.remainder().iter().zip(cb.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in ca.zip(cb) {
        for j in 0..8 {
            s[j] += x[j] * y[j];
        }
    }
    s.iter().sum::<f64>() + rest
}

fn transpose(c: &[f64], n: usize) -> Vec<f64> {
    (0..n * n).map(|k| c[(k % n) * n + k / n]).collect()
}

// ---------------------------------------------------------------------------
// The modes
// ---------------------------------------------------------------------------

/// A mode's symmetry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// even or odd across each axis: 1 if odd across x, plus 2 if odd across y
    Single(u8),
    /// (f(x, y) + f(y, x)) / sqrt 2: a node runs down the anti-diagonal
    Sum,
    /// (f(x, y) - f(y, x)) / sqrt 2: a node runs down the diagonal
    Difference,
}

impl Kind {
    /// The polynomials its coefficients go with, in u and in v: 0 the even
    /// ones, 1 the odd ones.
    fn odd(self) -> (usize, usize) {
        match self {
            Kind::Single(class) => (class as usize & 1, class as usize >> 1),
            Kind::Sum | Kind::Difference => (1, 0),
        }
    }
}

/// One mode: frequency number, symmetry and polynomial coefficients.
#[derive(Clone, Debug)]
pub struct Mode {
    pub lambda: f64,
    pub kind: Kind,
    /// coefficient of p_i(u) p_j(v) at i * DEGREE + j. A pair's halves both
    /// hold f(x, y), the one odd across x.
    coef: Arc<Vec<f64>>,
    /// The same, HALF by HALF, without the rows and columns that its symmetry
    /// leaves empty.
    tight: Arc<Vec<f64>>,
}

/// A plate's modes, lowest first, and its nonlinear couplings.
pub struct PlateModes {
    pub aspect: f64,
    pub modes: Vec<Mode>,
    pub coupling: Coupling,
    /// every mode along the plate's edge, EDGE points a side (`bowing`)
    edge: std::sync::OnceLock<Vec<((f64, f64), Vec<f64>)>>,
}

/// Points along a side where a bow or a finger may go.
const EDGE: usize = 60;

/// The polynomials at one place, the even ones and the odd ones.
type Halves = [[f64; HALF]; 2];

fn halves(u: f64) -> Halves {
    let (p, _, _) = legendre(DEGREE, u);
    [0, 1].map(|odd| std::array::from_fn(|k| p[2 * k + odd]))
}

impl Mode {
    /// f(u, v), and f(v, u) if it is one of a pair.
    fn parts(&self, pu: &Halves, pv: &Halves) -> (f64, f64) {
        let (i, j) = self.kind.odd();
        let across = match self.kind {
            Kind::Single(_) => 0.0,
            _ => tight(&self.tight, &pv[i], &pu[j]),
        };
        (tight(&self.tight, &pu[i], &pv[j]), across)
    }

    fn join(&self, (f, across): (f64, f64)) -> f64 {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        match self.kind {
            Kind::Single(_) => f,
            Kind::Sum => s * (f + across),
            Kind::Difference => s * (f - across),
        }
    }
}

fn sides(aspect: f64) -> (f64, f64) {
    (aspect.sqrt(), 1.0 / aspect.sqrt())
}

/// (lambda, coefficients) of one symmetry class, the lowest `keep` elastic
/// modes. `swap` is the square's diagonal symmetry: 0 none, 1 even, -1 odd.
fn solve_class(
    ints: &(Vec<f64>, Vec<f64>, Vec<f64>),
    aspect: f64,
    (px, py): (usize, usize),
    swap: i32,
    keep: usize,
) -> Vec<(f64, Vec<f64>)> {
    let n = DEGREE;
    let (lx, ly) = sides(aspect);
    let (a, b, c) = ints;
    let (kx, ky, kxy) = (lx.powi(-4), ly.powi(-4), (lx * ly).powi(-2));
    let k = |i: usize, j: usize, r: usize, s: usize| -> f64 {
        let x = if j == s { a[i * n + r] * kx } else { 0.0 };
        let y = if i == r { a[j * n + s] * ky } else { 0.0 };
        x + y
            + kxy
                * (NU * (b[i * n + r] * b[s * n + j] + b[r * n + i] * b[j * n + s])
                    + 2.0 * (1.0 - NU) * c[i * n + r] * c[j * n + s])
    };
    // the basis: a round corner of degrees rather than the square (a plane
    // wave in any direction needs about the same total), softest first
    let mut basis: Vec<(usize, usize)> = (px..n)
        .step_by(2)
        .flat_map(|i| (py..n).step_by(2).map(move |j| (i, j)))
        .filter(|&(i, j)| i * i + j * j <= n * n && (swap == 0 || i < j || (i == j && swap > 0)))
        .collect();
    basis.sort_by(|p, q| k(p.0, p.1, p.0, p.1).total_cmp(&k(q.0, q.1, q.0, q.1)));
    let m = basis.len();
    let sw = swap as f64;
    // swap-symmetric functions: (p_i p_j +- p_j p_i) / sqrt 2
    let norm = |i, j| if i == j { 0.5 } else { std::f64::consts::FRAC_1_SQRT_2 };
    let mut mat = vec![0.0; m * m];
    for (r, &(i, j)) in basis.iter().enumerate() {
        for (s, &(p, q)) in basis.iter().enumerate().take(r + 1) {
            let v = if swap == 0 {
                k(i, j, p, q)
            } else {
                2.0 * norm(i, j) * norm(p, q) * (k(i, j, p, q) + sw * k(i, j, q, p))
            };
            mat[r * m + s] = v;
            mat[s * m + r] = v;
        }
    }
    let (vals, vecs) = eigh(mat, m);
    vals.iter()
        .enumerate()
        .filter(|(_, v)| **v > 1.0) // the rigid motions have no frequency
        .take(keep)
        .map(|(r, v)| {
            let mut coef = vec![0.0; n * n];
            for (&(i, j), &x) in basis.iter().zip(&vecs[r * m..(r + 1) * m]) {
                if swap == 0 {
                    coef[i * n + j] = x;
                } else {
                    coef[i * n + j] += norm(i, j) * x;
                    coef[j * n + i] += sw * norm(i, j) * x;
                }
            }
            // the sign is the solver's whim: fix it so the far corner is up
            let end = |k: usize| ((2 * k + 1) as f64).sqrt();
            let corner: f64 = (0..n * n).map(|q| coef[q] * end(q / n) * end(q % n)).sum();
            if corner < 0.0 {
                coef.iter_mut().for_each(|c| *c = -*c);
            }
            (v.sqrt(), coef)
        })
        .collect()
}

impl PlateModes {
    /// The plate of this aspect ratio (its x side over its y side), with its
    /// lowest `count` modes. Solving takes about a second, so each shape is solved once a process.
    pub fn get(aspect: f64, count: usize) -> Arc<PlateModes> {
        static CACHE: Mutex<Vec<((u64, usize), Arc<PlateModes>)>> = Mutex::new(Vec::new());
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, p)) = cache.iter().find(|(k, _)| *k == (aspect.to_bits(), count)) {
            return p.clone();
        }
        let p = Arc::new(PlateModes::solve(aspect, count.min(PLATE_MODES), NL_MODES, NL_STRESSES));
        cache.push(((aspect.to_bits(), count), p.clone()));
        p
    }

    fn solve(aspect: f64, count: usize, nl: usize, stresses: usize) -> PlateModes {
        let ints = integrals(DEGREE);
        let mut modes: Vec<Mode> = Vec::new();
        let mut add = |set: Vec<(f64, Vec<f64>)>, kinds: &[Kind]| {
            let (i, j) = kinds[0].odd(); // (a pair's halves have the same)
            for (lambda, coef) in set {
                let at = |k: usize| coef[(2 * (k / HALF) + i) * DEGREE + 2 * (k % HALF) + j];
                let tight: Vec<f64> = (0..HALF * HALF).map(at).collect();
                let (tight, coef) = (Arc::new(tight), Arc::new(coef));
                modes.extend(kinds.iter().map(|&kind| Mode { lambda, kind, coef: coef.clone(), tight: tight.clone() }));
            }
        };
        if (aspect - 1.0).abs() < 1e-9 {
            for (p, class) in [(0, 0u8), (1, 3u8)] {
                for swap in [1, -1] {
                    add(solve_class(&ints, 1.0, (p, p), swap, count), &[Kind::Single(class)]);
                }
            }
            add(solve_class(&ints, 1.0, (1, 0), 0, count), &[Kind::Sum, Kind::Difference]);
        } else {
            for class in 0..4u8 {
                let p = ((class & 1) as usize, (class >> 1) as usize);
                add(solve_class(&ints, aspect, p, 0, count), &[Kind::Single(class)]);
            }
        }
        modes.sort_by(|a, b| a.lambda.total_cmp(&b.lambda)); // (stable: Sum before Difference)
        modes.truncate(count);
        // never half a pair
        if modes.last().map_or(false, |m| m.kind == Kind::Sum) {
            modes.pop();
        }
        let mut p = PlateModes {
            aspect,
            modes,
            coupling: Coupling::default(),
            edge: Default::default(),
        };
        p.coupling = Coupling::solve(&p, nl, stresses);
        p
    }

    pub fn len(&self) -> usize {
        self.modes.len()
    }

    /// Every mode along the edge. Worked out once, and slowly: a plate asks
    /// for it when it is made, not in the middle of its first bowed note.
    pub fn edge(&self) -> &[((f64, f64), Vec<f64>)] {
        self.edge.get_or_init(|| {
            (0..4 * EDGE)
                .map(|k| {
                    let t = (k % EDGE) as f64 / (EDGE - 1) as f64;
                    let at = [(t, 0.0), (1.0, t), (1.0 - t, 1.0), (0.0, 1.0 - t)][k / EDGE];
                    (at, self.at(at.0, at.1))
                })
                .collect()
        })
    }

    /// How a player bows mode `m`: the bow on the edge, along the side
    /// nearest (x, y), where the mode moves most, and two fingers on the
    /// edge where it does not move at all, at the pair of its nodes where its
    /// neighbours in pitch move most.
    pub fn bowing(&self, m: usize, x: f64, y: f64) -> ((f64, f64), Vec<(f64, f64)>) {
        let edge = self.edge();
        let gaps = [y, 1.0 - x, 1.0 - y, x];
        let side = (0..4).min_by(|&a, &b| gaps[a].total_cmp(&gaps[b])).unwrap();
        // (not the very corner: a bow would slip off)
        let bow = edge[side * EDGE + 2..(side + 1) * EDGE - 2]
            .iter()
            .max_by(|a, b| a.1[m].abs().total_cmp(&b.1[m].abs()))
            .unwrap()
            .0;
        let near: Vec<usize> = (m.saturating_sub(8)..(m + 9).min(self.len())).filter(|&j| j != m).collect();
        let nodes: Vec<usize> = (1..edge.len())
            .filter(|&k| k % EDGE != 0 && edge[k].1[m] * edge[k - 1].1[m] <= 0.0)
            .map(|k| if edge[k].1[m].abs() < edge[k - 1].1[m].abs() { k } else { k - 1 })
            .collect();
        let score = |a: usize, b: usize| -> f64 {
            let worst = near.iter().map(|&j| edge[a].1[j].powi(2) + edge[b].1[j].powi(2)).fold(f64::MAX, f64::min);
            worst - 20.0 * (edge[a].1[m].powi(2) + edge[b].1[m].powi(2))
        };
        let mut best = (f64::MIN, None);
        for (i, &a) in nodes.iter().enumerate() {
            for &b in &nodes[i..] {
                let s = score(a, b);
                if s > best.0 {
                    best = (s, Some([a, b]));
                }
            }
        }
        // (only now to the last digit: a node takes longer than the search)
        let fingers = best.1.into_iter().flatten().map(|k| self.node_between(m, edge[k].0, k)).collect();
        (bow, fingers)
    }

    /// The node of mode m within a step of an edge point, by bisection.
    fn node_between(&self, m: usize, at: (f64, f64), k: usize) -> (f64, f64) {
        let h = 1.0 / (EDGE - 1) as f64;
        let along = k / EDGE % 2 == 1;
        let point = |t: f64| if along { (at.0, t) } else { (t, at.1) };
        let t = if along { at.1 } else { at.0 };
        let still = halves(if along { at.0 } else { at.1 });
        let value = |t: f64| {
            let (mode, moving) = (&self.modes[m], halves(t));
            mode.join(if along { mode.parts(&still, &moving) } else { mode.parts(&moving, &still) })
        };
        for (mut lo, mut hi) in [((t - h).max(0.0), t), (t, (t + h).min(1.0))] {
            let a = value(lo);
            if a * value(hi) > 0.0 {
                continue;
            }
            for _ in 0..30 {
                let mid = 0.5 * (lo + hi);
                if a * value(mid) > 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            return point(0.5 * (lo + hi));
        }
        at
    }

    /// Every mode's shape at one point (u, v in 0..1).
    pub fn at(&self, u: f64, v: f64) -> Vec<f64> {
        // (a bow lands on a point of the edge, where every mode is known)
        if let Some(known) = self.edge.get().and_then(|edge| edge.iter().find(|point| point.0 == (u, v))) {
            return known.1.clone();
        }
        let (pu, pv) = (halves(u), halves(v));
        let mut parts = (0.0, 0.0);
        let shape = self.modes.iter().map(|m| {
            // (a difference comes right after its sum, and is made of the same)
            if m.kind != Kind::Difference {
                parts = m.parts(&pu, &pv);
            }
            m.join(parts)
        });
        shape.collect()
    }

    /// One mode's shape on a g x g grid, row by row from v = 0, sampled at
    /// the centres of the cells.
    pub fn grid(&self, mode: usize, g: usize) -> Vec<f32> {
        let n = DEGREE;
        let p: Vec<Vec<f64>> = (0..g).map(|i| legendre(n, (i as f64 + 0.5) / g as f64).0).collect();
        let t = transpose(&self.modes[mode].coef, n);
        // summed over the polynomials in u, for each column of the grid
        let part: Vec<Vec<f64>> = p
            .iter()
            .map(|pu| (0..n).map(|j| dot(&t[j * n..(j + 1) * n], pu)).collect())
            .collect();
        let f: Vec<f64> = (0..g * g).map(|k| dot(&part[k % g], &p[k / g])).collect();
        let s = std::f64::consts::FRAC_1_SQRT_2;
        (0..g * g)
            .map(|k| {
                let across = f[(k % g) * g + k / g];
                (match self.modes[mode].kind {
                    Kind::Single(_) => f[k],
                    Kind::Sum => s * (f[k] + across),
                    Kind::Difference => s * (f[k] - across),
                }) as f32
            })
            .collect()
    }
}

/// `bilinear` for a mode's `tight` coefficients. It leaves out only zeros, and
/// adds the rest in `bilinear`'s order (every other of its eight sums is empty),
/// so the result is the same to the bit. Five rows go side by side: in one row
/// alone every addition waits for the one before it.
fn tight(c: &[f64], pu: &[f64; HALF], pv: &[f64; HALF]) -> f64 {
    const ROWS: usize = 5;
    const FOURS: usize = HALF / 4 * 4;
    const { assert!(HALF % ROWS == 0) };
    let mut rows = [0.0f64; HALF];
    for (c, rows) in c.as_chunks::<HALF>().0.chunks_exact(ROWS).zip(rows.chunks_exact_mut(ROWS)) {
        let mut s = [[0.0f64; 4]; ROWS];
        for k in (0..FOURS).step_by(4) {
            for (s, c) in s.iter_mut().zip(c) {
                for j in 0..4 {
                    s[j] += c[k + j] * pv[k + j];
                }
            }
        }
        for ((row, s), c) in rows.iter_mut().zip(s).zip(c) {
            let rest: f64 = c[FOURS..].iter().zip(&pv[FOURS..]).map(|(x, y)| x * y).sum();
            *row = s.iter().sum::<f64>() + rest;
        }
    }
    rows.iter().zip(pu).map(|(row, p)| p * row).sum()
}

fn bilinear(c: &[f64], pu: &[f64], pv: &[f64]) -> f64 {
    let n = pu.len();
    (0..n).map(|i| pu[i] * dot(&c[i * n..(i + 1) * n], pv)).sum()
}

// ---------------------------------------------------------------------------
// The nonlinear couplings
// ---------------------------------------------------------------------------

/// Bent by more than a fraction of its thickness, a plate must also stretch.
/// The stretching is held by an in-plane stress (the Airy function F), the
/// stress pulls on the bending, and every mode is coupled to every other: the
/// von Karman equations. In modal form (M. Ducceschi and C. Touze's
/// treatment of gongs and cymbals), with w in units of the thickness,
///
///   q'' + omega^2 q = - omega_0^2 6 (1 - nu^2) sum_k (s_k / Z_k) H^k q
///   s_k = q . H^k q,   H^k_pq = int Psi_k L(phi_p, phi_q)
///   L(f, g) = f_xx g_yy + f_yy g_xx - 2 f_xy g_xy
///
/// with omega_0 = omega / lambda. Psi_k are the modes of a CLAMPED plate, Z_k
/// their biharmonic eigenvalues (an edge free to move in its plane holds no
/// stress, which reads F = F_n = 0). The force is minus the gradient of
/// omega_0^2 6 (1 - nu^2) sum s_k^2 / (4 Z_k), a potential that is never
/// negative.
///
/// What is approximate: 1/Z_k falls fast, so only the first NL_STRESSES
/// stress functions are kept, and only the lowest NL_MODES modes take part.
/// A converged simulation carries hundreds of each.
#[derive(Default)]
pub struct Coupling {
    /// The nonlinear basis: parity eigenfunctions, class by class, so every
    /// H^k is a few dense blocks. `slots[i]` says what coordinate i is.
    pub slots: Vec<Slot>,
    pub class_start: [usize; 5],
    pub stresses: Vec<Stress>,
    /// The slots as sums, branchless for the loop that runs every sample:
    /// coordinate i is w0 q[m0] + w1 q[m1]...
    pub gather: Vec<Mix>,
    /// ...and mode m's share of a force on the coordinates, likewise
    pub scatter: Vec<Mix>,
}

/// w0 x[i0] + w1 x[i1].
#[derive(Clone, Copy, Default)]
pub struct Mix {
    pub i: [u32; 2],
    pub w: [f32; 2],
}

/// Sixteen coefficients abreast. Every class is padded to whole lanes, so the
/// sums that run every sample (kernel.rs) have no odd ends.
#[derive(Clone, Copy)]
#[repr(C, align(64))]
pub struct Lane(pub [f32; 16]);

/// A coordinate of the nonlinear basis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slot {
    Mode(usize),
    /// f(x, y) = (sum + difference) / sqrt 2 of these two
    PairXy(usize, usize),
    /// f(y, x) = (sum - difference) / sqrt 2
    PairYx(usize, usize),
    /// padding
    Empty,
}

/// One stress function's coupling.
pub struct Stress {
    pub z: f64,
    /// A block off the diagonal stands for its transpose too.
    pub blocks: Vec<Block>,
}

/// The coupling of one class's modes (rows) to another's (columns). A smooth
/// stress ties a mode only to those of nearly its own wavevector, so most of a
/// block is next to nothing: only its tiles of 8 rows by a lane of 16 columns
/// that matter are kept (KEEP of each stress's sum of squares). What is left
/// out is left out of the energy too, so the plate stays a conservative one.
pub struct Block {
    pub row: usize,
    pub col: usize,
    /// for each 8 rows, where its tiles end
    pub ends: Vec<usize>,
    /// each tile's column lane
    pub lanes: Vec<usize>,
    /// 8 lanes a tile, a row each
    pub tiles: Vec<Lane>,
    /// the same on its side, two columns a lane (`turned`)
    pub turned: Vec<Lane>,
}

/// Every tile's columns, two after each other in a lane: what is summed along
/// the rows goes eight rows abreast this way.
pub fn turned(tiles: &[Lane]) -> Vec<Lane> {
    let side = |t: &[Lane], k: usize| Lane(std::array::from_fn(|i| t[i % 8].0[2 * k + i / 8]));
    tiles.chunks_exact(8).flat_map(|t| (0..8).map(move |k| side(t, k))).collect()
}

/// How much of each stress's coupling the kept tiles hold.
const KEEP: f64 = 0.96;

impl Coupling {
    fn solve(p: &PlateModes, nl: usize, stresses: usize) -> Coupling {
        let mut nl = nl.min(p.modes.len());
        if nl > 0 && p.modes[nl - 1].kind == Kind::Sum {
            nl -= 1;
        }
        if nl == 0 || stresses == 0 {
            return Coupling::default();
        }
        let n = DEGREE;
        let (lx, ly) = sides(p.aspect);
        let mut by_class: [Vec<Slot>; 4] = Default::default();
        for m in 0..nl {
            match p.modes[m].kind {
                Kind::Single(c) => by_class[c as usize].push(Slot::Mode(m)),
                Kind::Sum => {
                    by_class[1].push(Slot::PairXy(m, m + 1));
                    by_class[2].push(Slot::PairYx(m, m + 1));
                }
                Kind::Difference => {}
            }
        }
        // Modes of near wavevectors side by side (along a Hilbert curve
        // through the wavevectors), so that what matters falls in few tiles
        let place = |s: &Slot| -> u64 {
            let (m, turned) = match *s {
                Slot::Mode(m) | Slot::PairXy(m, _) => (m, false),
                Slot::PairYx(m, _) => (m, true),
                Slot::Empty => return u64::MAX,
            };
            let c = &p.modes[m].coef;
            // (a swap-symmetric mode is half (i, j), half (j, i): fold it)
            let fold = matches!(p.modes[m].kind, Kind::Single(_)) && (p.aspect - 1.0).abs() < 1e-9;
            let (mut x, mut y) = (0.0, 0.0);
            for k in 0..n * n {
                let (i, j) = ((k / n) as f64, (k % n) as f64);
                let (i, j) = if fold { (i.max(j), i.min(j)) } else { (i, j) };
                x += c[k] * c[k] * i;
                y += c[k] * c[k] * j;
            }
            let (x, y) = if turned { (y, x) } else { (x, y) };
            hilbert((x / n as f64 * 255.0) as u64, (y / n as f64 * 255.0) as u64)
        };
        for class in &mut by_class {
            class.sort_by_key(place);
            class.resize(class.len().next_multiple_of(16), Slot::Empty);
        }
        // Every product that is not zero by symmetry is even across both
        // axes: a quarter of the plate, times four, is the whole integral
        let nq = 64;
        let (qu, qw) = gauss(nq);
        let half = nq / 2;
        let ev: Vec<_> = qu[..half].iter().map(|&u| legendre(n, u)).collect();
        // w_xx, w_yy, w_xy of a coordinate at the quadrature points
        let curvatures = |c: &[f64]| -> [Vec<f64>; 3] {
            let field = |du: usize, dv: usize, k: f64| -> Vec<f64> {
                let pick = |e: &'_ (Vec<f64>, Vec<f64>, Vec<f64>), d: usize| -> Vec<f64> {
                    match d {
                        0 => e.0.clone(),
                        1 => e.1.clone(),
                        _ => e.2.clone(),
                    }
                };
                let vs: Vec<Vec<f64>> = ev.iter().map(|e| pick(e, dv)).collect();
                let mut out = Vec::with_capacity(half * half);
                for e in &ev {
                    let pu = pick(e, du);
                    let mut row = vec![0.0; n];
                    for i in 0..n {
                        for (r, c) in row.iter_mut().zip(&c[i * n..(i + 1) * n]) {
                            *r += pu[i] * c;
                        }
                    }
                    out.extend(vs.iter().map(|v| k * dot(&row, v)));
                }
                out
            };
            [
                field(2, 0, 1.0 / (lx * lx)),
                field(0, 2, 1.0 / (ly * ly)),
                field(1, 1, 1.0 / (lx * ly)),
            ]
        };
        let fields: Vec<Vec<[Vec<f64>; 3]>> = by_class
            .iter()
            .map(|slots| {
                slots
                    .iter()
                    .map(|s| match *s {
                        Slot::Mode(m) | Slot::PairXy(m, _) => curvatures(&p.modes[m].coef),
                        Slot::PairYx(m, _) => curvatures(&transpose(&p.modes[m].coef, n)),
                        Slot::Empty => std::array::from_fn(|_| vec![0.0; half * half]),
                    })
                    .collect()
            })
            .collect();
        let out = clamped(p.aspect, stresses)
            .into_iter()
            .map(|(z, class, coef, nc)| {
                let cl: Vec<Vec<f64>> = qu[..half].iter().map(|&u| combine_clamped(&legendre(nc + 4, u).0, nc)).collect();
                // Psi times the weights (and the four quarters)
                let psi: Vec<f64> = (0..half * half)
                    .map(|k| {
                        let (a, b) = (k / half, k % half);
                        4.0 * qw[a] * qw[b] * bilinear(&coef, &cl[a], &cl[b])
                    })
                    .collect();
                let mut dense = Vec::new();
                for ra in 0..4usize {
                    let rb = ra ^ class;
                    if rb < ra {
                        continue;
                    }
                    let mut block: Vec<f32> = Vec::with_capacity(fields[ra].len() * fields[rb].len());
                    for a in &fields[ra] {
                        let w: Vec<Vec<f64>> =
                            a.iter().map(|f| f.iter().zip(&psi).map(|(x, y)| x * y).collect()).collect();
                        for b in &fields[rb] {
                            block.push((dot(&w[0], &b[1]) + dot(&w[1], &b[0]) - 2.0 * dot(&w[2], &b[2])) as f32);
                        }
                    }
                    dense.push((ra, rb, block));
                }
                let blocks = tile(dense, &by_class, &p.modes);
                Stress { z, blocks }
            })
            .collect();
        let mut class_start = [0; 5];
        for c in 0..4 {
            class_start[c + 1] = class_start[c] + by_class[c].len();
        }
        let slots = by_class.concat();
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let mut scatter = vec![Mix::default(); p.modes.len()];
        let gather = slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let i = i as u32;
                match *slot {
                    Slot::Mode(m) => {
                        scatter[m] = Mix { i: [i, 0], w: [1.0, 0.0] };
                        Mix { i: [m as u32, 0], w: [1.0, 0.0] }
                    }
                    Slot::PairXy(a, b) => {
                        (scatter[a].i[0], scatter[a].w[0]) = (i, s);
                        (scatter[b].i[0], scatter[b].w[0]) = (i, s);
                        Mix { i: [a as u32, b as u32], w: [s, s] }
                    }
                    Slot::PairYx(a, b) => {
                        (scatter[a].i[1], scatter[a].w[1]) = (i, s);
                        (scatter[b].i[1], scatter[b].w[1]) = (i, -s);
                        Mix { i: [a as u32, b as u32], w: [s, -s] }
                    }
                    Slot::Empty => Mix::default(),
                }
            })
            .collect();
        Coupling {
            slots,
            class_start,
            stresses: out,
            gather,
            scatter,
        }
    }
}

/// Keep the tiles that matter of one stress's dense blocks.
fn tile(dense: Vec<(usize, usize, Vec<f32>)>, by_class: &[Vec<Slot>; 4], modes: &[Mode]) -> Vec<Block> {
    // what an entry is worth: H_pq grows with both modes' lambda, as a mode's
    // curvature does for a given energy
    let worth = |s: &Slot| match *s {
        Slot::Mode(m) | Slot::PairXy(m, _) | Slot::PairYx(m, _) => 1.0 / modes[m].lambda,
        Slot::Empty => 0.0,
    };
    let mut sizes = Vec::new();
    let mut total = 0.0;
    for (n, (a, b, block)) in dense.iter().enumerate() {
        let w = by_class[*b].len();
        for t in 0..by_class[*a].len() / 8 {
            for l in 0..w / 16 {
                let mut e = 0.0;
                for r in 0..8 {
                    for c in 0..16 {
                        let v = block[(8 * t + r) * w + 16 * l + c] as f64;
                        // (an entry and its mirror fall in different tiles on
                        // the diagonal: the worth is symmetric, and so is what
                        // is kept, below)
                        e += (v * worth(&by_class[*a][8 * t + r]) * worth(&by_class[*b][16 * l + c])).powi(2);
                    }
                }
                sizes.push((e, n, t, l));
                total += e;
            }
        }
    }
    sizes.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<Vec<bool>> =
        dense.iter().map(|(a, b, _)| vec![false; by_class[*a].len() / 8 * (by_class[*b].len() / 16)]).collect();
    let mut sum = 0.0;
    for (e, n, t, l) in sizes {
        if sum >= KEEP * total {
            break;
        }
        sum += e;
        let (a, b, _) = &dense[n];
        let w = by_class[*b].len() / 16;
        kept[n][t * w + l] = true;
        if a == b {
            // the mirror image: rows 16 l .. 16 l + 16, the lane holding t's rows,
            // and with it the other half of this tile's own 16 x 16 square
            for (t, l) in [(t ^ 1, l), (2 * l, t / 2), (2 * l + 1, t / 2)] {
                kept[n][t * w + l] = true;
            }
        }
    }
    dense
        .into_iter()
        .zip(kept)
        .map(|((row, col, block), kept)| {
            let w = by_class[col].len();
            let mut b = Block { row, col, ends: Vec::new(), lanes: Vec::new(), tiles: Vec::new(), turned: Vec::new() };
            for t in 0..by_class[row].len() / 8 {
                for l in (0..w / 16).filter(|l| kept[t * (w / 16) + l]) {
                    b.lanes.push(l);
                    b.tiles.extend((0..8).map(|r| Lane(block[(8 * t + r) * w + 16 * l..][..16].try_into().unwrap())));
                }
                b.ends.push(b.lanes.len());
            }
            b.turned = turned(&b.tiles);
            b
        })
        .collect()
}

/// Where a point of a 256 x 256 square falls along Hilbert's curve.
fn hilbert(mut x: u64, mut y: u64) -> u64 {
    let mut d = 0;
    let mut s = 128;
    while s > 0 {
        let (rx, ry) = ((x & s > 0) as u64, (y & s > 0) as u64);
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                (x, y) = (255 - x, 255 - y);
            }
            (x, y) = (y, x);
        }
        s /= 2;
    }
    d
}

/// J. Shen's clamped combinations of Legendre polynomials, from the n + 4
/// orthonormal ones at a point (or their derivatives): each vanishes with its
/// slope at both edges.
fn combine_clamped(p: &[f64], n: usize) -> Vec<f64> {
    // (the combination is of the plain P_k: undo the normalisation)
    let raw = |k: usize| p[k] / ((2 * k + 1) as f64).sqrt();
    (0..n)
        .map(|j| {
            let k = 2.0 * j as f64;
            raw(j) - 2.0 * (k + 5.0) / (k + 7.0) * raw(j + 2) + (k + 3.0) / (k + 7.0) * raw(j + 4)
        })
        .collect()
}

/// The lowest `count` modes of the clamped plate: (biharmonic eigenvalue,
/// parity class, coefficients over the clamped basis, its size a side).
fn clamped(aspect: f64, count: usize) -> Vec<(f64, usize, Vec<f64>, usize)> {
    let n = 24;
    let (lx, ly) = sides(aspect);
    let (u, w) = gauss(n + 6);
    let (mut a, mut c, mut m) = (vec![0.0; n * n], vec![0.0; n * n], vec![0.0; n * n]);
    for (&u, &w) in u.iter().zip(&w) {
        let (p, d, dd) = legendre(n + 4, u);
        let (p, d, dd) = (combine_clamped(&p, n), combine_clamped(&d, n), combine_clamped(&dd, n));
        for i in 0..n {
            for j in 0..n {
                a[i * n + j] += w * dd[i] * dd[j];
                c[i * n + j] += w * d[i] * d[j];
                m[i * n + j] += w * p[i] * p[j];
            }
        }
    }
    let mut out = Vec::new();
    for class in 0..4usize {
        let basis: Vec<(usize, usize)> = ((class & 1)..n)
            .step_by(2)
            .flat_map(|i| ((class >> 1)..n).step_by(2).map(move |j| (i, j)))
            .collect();
        let s = basis.len();
        let (mut k, mut g) = (vec![0.0; s * s], vec![0.0; s * s]);
        for (r, &(i, j)) in basis.iter().enumerate() {
            for (q, &(x, y)) in basis.iter().enumerate() {
                k[r * s + q] = a[i * n + x] * m[j * n + y] * lx.powi(-4)
                    + m[i * n + x] * a[j * n + y] * ly.powi(-4)
                    + 2.0 * c[i * n + x] * c[j * n + y] * (lx * ly).powi(-2);
                g[r * s + q] = m[i * n + x] * m[j * n + y];
            }
        }
        // K v = Z G v through G's Cholesky factor: L^-1 K L^-T
        for i in 0..s {
            for j in 0..=i {
                let sum = g[i * s + j] - dot(&g[i * s..i * s + j], &g[j * s..j * s + j]);
                g[i * s + j] = if i == j { sum.sqrt() } else { sum / g[j * s + j] };
            }
        }
        let solve_rows = |x: &mut [f64]| {
            for r in 0..s {
                let x = &mut x[r * s..(r + 1) * s];
                for i in 0..s {
                    x[i] = (x[i] - dot(&g[i * s..i * s + i], &x[..i])) / g[i * s + i];
                }
            }
        };
        solve_rows(&mut k);
        let mut t = transpose(&k, s);
        solve_rows(&mut t);
        let (vals, vecs) = eigh(t, s);
        for (r, &z) in vals.iter().enumerate().take(count) {
            let mut x = vecs[r * s..(r + 1) * s].to_vec();
            for i in (0..s).rev() {
                x[i] /= g[i * s + i];
                for j in 0..i {
                    x[j] -= g[i * s + j] * x[i];
                }
            }
            let mut coef = vec![0.0; n * n];
            for (&(i, j), &x) in basis.iter().zip(&x) {
                coef[i * n + j] = x;
            }
            out.push((z, class, coef, n));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.truncate(count);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The square's first modes against Leissa's free plate, and the
    /// clamped plate's first eigenvalue (35.99, any textbook).
    #[test]
    fn free_square_matches_the_published_values() {
        let t = std::time::Instant::now();
        let p = PlateModes::get(1.0, PLATE_MODES);
        println!("solved in {:.2} s", t.elapsed().as_secs_f64());
        let got: Vec<f64> = p.modes.iter().map(|m| m.lambda).collect();
        println!("{:.3?}", &got[..24]);
        println!("last {:.1}, {} modes", got[got.len() - 1], got.len());
        if let Ok(path) = std::env::var("PLATE_LAMBDA") {
            let want: Vec<f64> = std::fs::read_to_string(path).unwrap().lines().map(|l| l.trim().parse().unwrap()).collect();
            let worst = want.iter().zip(&got).map(|(w, g)| (g / w - 1.0).abs()).fold(0.0, f64::max);
            println!("against {} lambdas of the file: worst {:.2e}", want.len(), worst);
        }
        for (k, want) in [13.47, 19.60, 24.27, 34.80, 34.80, 61.09].iter().enumerate() {
            // (tabulated at nu = 0.3, solved at 0.33: a percent or two apart)
            assert!((got[k] / want - 1.0).abs() < 0.025, "mode {}: {} against {}", k + 1, got[k], want);
        }
        assert!(p.len() >= 200);
        let z = clamped(1.0, 4);
        assert!((z[0].0.sqrt() - 35.985).abs() < 0.01, "clamped {}", z[0].0.sqrt());
    }

    /// Orthonormal shapes, and a pair's halves with their diagonal nodes.
    #[test]
    fn shapes_are_orthonormal_and_pairs_are_diagonal() {
        let p = PlateModes::get(1.0, PLATE_MODES);
        let g = 128;
        let shapes: Vec<Vec<f32>> = (0..24).map(|m| p.grid(m, g)).collect();
        for a in 0..24 {
            for b in 0..=a {
                let ip = shapes[a].iter().zip(&shapes[b]).map(|(x, y)| (*x * *y) as f64).sum::<f64>() / (g * g) as f64;
                assert!((ip - if a == b { 1.0 } else { 0.0 }).abs() < 0.03, "{} {}: {}", a, b, ip);
            }
        }
        let (on, anti) = (p.at(0.3, 0.3), p.at(0.3, 0.7));
        for (m, mode) in p.modes.iter().enumerate() {
            match mode.kind {
                Kind::Difference => assert!(on[m].abs() < 1e-9),
                Kind::Sum => assert!(anti[m].abs() < 1e-9),
                _ => {}
            }
        }
    }

    /// Played live, a note starts in the audio callback: too late to work out
    /// the edge there.
    #[test]
    fn the_edge_is_ready_before_the_first_note() {
        use crate::plate::{Metal, PlateInstrument, PlateSpec};
        // (24 modes: no other test asks for those)
        let spec = PlateSpec { metal: Metal::Bronze, aspect: 1.0, root: None, modes: 24 };
        let p = PlateInstrument::new(&spec, 48000.0);
        assert!(p.modes.edge.get().is_some());
    }

    /// A mode's shape at a point, every coefficient of it, zeros too.
    fn spelled_out(mode: &Mode, (u, v): (f64, f64)) -> f64 {
        let (pu, pv) = (legendre(DEGREE, u).0, legendre(DEGREE, v).0);
        mode.join((bilinear(&mode.coef, &pu, &pv), bilinear(&mode.coef, &pv, &pu)))
    }

    /// Without the zeros every mode has the same shape, to the bit: on a
    /// square, where modes come in pairs, and on an oblong, where none do.
    #[test]
    fn a_mode_is_the_same_without_its_zeros() {
        for aspect in [1.0, 1.4] {
            let p = PlateModes::get(aspect, PLATE_MODES);
            for at in [(0.3, 0.1), (0.71, 0.64), (0.0, 0.47), (1.0, 1.0)] {
                let shape = p.at(at.0, at.1);
                for (m, mode) in p.modes.iter().enumerate() {
                    let want = spelled_out(mode, at);
                    assert!(shape[m] == want, "aspect {aspect}, mode {m} at {at:?}: {} for {want}", shape[m]);
                }
            }
        }
    }

    /// What the edge knows is what the plate would work out, to the bit, and
    /// the fingers land where the bowed mode stands still.
    #[test]
    fn a_bow_looks_before_it_lands() {
        let p = PlateModes::get(1.0, PLATE_MODES);
        p.edge();
        for m in (0..p.len()).step_by(23) {
            let (bow, fingers) = p.bowing(m, 0.3, 0.1);
            let slowly: Vec<f64> = p.modes.iter().map(|mode| spelled_out(mode, bow)).collect();
            assert!(p.at(bow.0, bow.1) == slowly, "mode {m}, bowed at {bow:?}");
            for finger in fingers {
                let moves = spelled_out(&p.modes[m], finger);
                assert!(moves.abs() < 1e-6, "mode {m} moves by {moves} under the finger at {finger:?}");
            }
        }
    }

    /// Weyl: a plate's modes number about lambda / 4 pi, plus an edge term.
    /// A lost or doubled class would show here.
    #[test]
    fn mode_count_follows_weyl() {
        let p = PlateModes::get(1.0, PLATE_MODES);
        let n = p.len();
        let ratio = n as f64 / (p.modes[n - 1].lambda / (4.0 * std::f64::consts::PI));
        println!("count over Weyl's first term {:.3}", ratio);
        assert!((1.0..1.25).contains(&ratio), "{}", ratio);
    }
}

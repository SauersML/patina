// src/tune/chords/fit.rs
//
// Every partial of every sounding note, fitted together.
//
// A line is one place in the spectrum: a carrier of fixed frequency under a
// complex envelope, a chain of hat functions 10 ms apart that begins at its
// note's onset. All lines are fitted to the recording at once by least
// squares, so partials a few Hz apart are told apart by the fit and not cut
// by a filter. This is the Vold-Kalman order tracker (Vold & Leuridan 1993;
// as a least-squares problem: Feldbauer & Hoeldrich, DAFx 2000) with a
// Gaussian prior on each envelope: its size is what the line was found to
// have, and it is smooth, a critically damped string of knots (the idea of
// Badeau's high-resolution NMF, WASPAA 2011). A partial that could change
// faster would pass for its neighbour 40 Hz away.
//
// The normal equations are solved by conjugate gradients, every step measured
// on the recording. Groups of neighbouring lines, solved exactly, point the
// way, so a few steps are enough.

use std::f64::consts::TAU;
use std::ops::{Add, AddAssign, Mul, Sub, SubAssign};

/// Knots a second.
pub const KNOTS: f64 = 100.0;
/// How long an envelope remembers itself, seconds.
const MEMORY: f64 = 0.12;
/// No model of a string is better than this: -20 dB, as a power.
const DOUBT: f64 = 1e-2;
/// What sounds this near a line counts for its doubt, Hz.
const NEAR: f64 = 200.0;
/// A line this far under the loudest is left in the recording: -90 dB.
const QUIET: f64 = 1e-9;
/// Lines solved exactly together, at most, of those that sound at once.
const GROUP: usize = 12;
/// The solver stops when a step would explain this little of the sound, or
/// after so many steps.
const ENOUGH: f64 = 1e-6;
const STEPS: usize = 40;

/// A complex number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct C(pub f64, pub f64);

impl C {
    pub fn cis(a: f64) -> C {
        C(a.cos(), a.sin())
    }
    pub fn conj(self) -> C {
        C(self.0, -self.1)
    }
    pub fn power(self) -> f64 {
        self.0 * self.0 + self.1 * self.1
    }
}
impl Add for C {
    type Output = C;
    fn add(self, o: C) -> C {
        C(self.0 + o.0, self.1 + o.1)
    }
}
impl Sub for C {
    type Output = C;
    fn sub(self, o: C) -> C {
        C(self.0 - o.0, self.1 - o.1)
    }
}
impl Mul for C {
    type Output = C;
    fn mul(self, o: C) -> C {
        C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
}
impl Mul<f64> for C {
    type Output = C;
    fn mul(self, k: f64) -> C {
        C(self.0 * k, self.1 * k)
    }
}
impl AddAssign for C {
    fn add_assign(&mut self, o: C) {
        *self = *self + o;
    }
}
impl SubAssign for C {
    fn sub_assign(&mut self, o: C) {
        *self = *self - o;
    }
}

/// The real part of <a, b>.
fn dot(a: &[C], b: &[C]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x.0 * y.0 + x.1 * y.1).sum()
}

fn axpy(y: &mut [C], k: f64, x: &[C]) {
    for (y, x) in y.iter_mut().zip(x) {
        *y += *x * k;
    }
}

/// One place in the spectrum, and the partials that stand on it.
#[derive(Clone, Debug)]
pub struct Line {
    /// First sample and number of knots.
    pub on: usize,
    pub knots: usize,
    /// Radians a sample. The carrier's phase is `w t`, t the sample's index.
    pub w: f64,
    /// (note, partial number, its own radians a sample)
    pub members: Vec<(usize, usize, f64)>,
}

/// A line's hats and carrier over one knot spacing.
struct Wave {
    d: usize,
    /// falling and rising half-hat times the carrier: re, im, re, im
    t: [Vec<f32>; 4],
}

impl Wave {
    fn new(w: f64, d: usize) -> Wave {
        let mut t: [Vec<f32>; 4] = std::array::from_fn(|_| Vec::with_capacity(d));
        for i in 0..d {
            let (e, u) = (C::cis(w * i as f64), i as f64 / d as f64);
            for (v, x) in t
                .iter_mut()
                .zip([e.0 * (1.0 - u), e.1 * (1.0 - u), e.0 * u, e.1 * u])
            {
                v.push(x as f32);
            }
        }
        Wave { d, t }
    }
}

/// Sum of a[i] b[i], in lanes the compiler can vectorize.
fn inner(a: &[f32], b: &[f32]) -> f64 {
    let mut s = [0.0f32; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = ca
        .remainder()
        .iter()
        .zip(cb.remainder())
        .map(|(x, y)| x * y)
        .sum();
    for (x, y) in ca.zip(cb) {
        for k in 0..8 {
            s[k] += x[k] * y[k];
        }
    }
    (s.iter().sum::<f32>() + rest) as f64
}

/// Add envelope `c` (a value a knot) on a carrier to `out`: phase `phase`
/// at sample `on`, `w` radians a sample.
pub fn add(out: &mut [f32], on: usize, w: f64, phase: f64, c: &[C], d: usize) {
    if w < 0.95 * std::f64::consts::PI {
        lay(out, on, w, phase, c, &Wave::new(w, d));
    }
}

fn lay(out: &mut [f32], on: usize, w: f64, phase: f64, c: &[C], wave: &Wave) {
    let d = wave.d;
    for m in 0..c.len().saturating_sub(1) {
        let a = on + m * d;
        if a >= out.len() {
            break;
        }
        let rot = C::cis(phase + w * (m * d) as f64);
        let (p, q) = (c[m] * rot, c[m + 1] * rot);
        let k = [p.0 as f32, -p.1 as f32, q.0 as f32, -q.1 as f32];
        let end = (a + d).min(out.len());
        let [t0, t1, t2, t3] = &wave.t;
        for ((((o, a), b), e), f) in out[a..end].iter_mut().zip(t0).zip(t1).zip(t2).zip(t3) {
            *o += k[0] * a + k[1] * b + k[2] * e + k[3] * f;
        }
    }
}

/// The inner product of `x` with every hat of every line.
fn look(x: &[f32], lines: &[Line], waves: &[Wave], d: usize) -> Vec<C> {
    let mut out = Vec::new();
    for (l, wave) in lines.iter().zip(waves) {
        let first = out.len();
        out.resize(first + l.knots, C::default());
        let c = &mut out[first..];
        let t = &wave.t;
        for m in 0..l.knots - 1 {
            let a = l.on + m * d;
            if a >= x.len() {
                break;
            }
            let s = &x[a..(a + d).min(x.len())];
            let n = s.len();
            let rot = C::cis(-l.w * a as f64);
            c[m] += C(inner(s, &t[0][..n]), -inner(s, &t[1][..n])) * rot;
            c[m + 1] += C(inner(s, &t[2][..n]), -inner(s, &t[3][..n])) * rot;
        }
    }
    out
}

/// Half the sum over samples of two hats' product under a carrier of `dw`,
/// the second hat `delta` after the first. `first`, `last`: a line's first hat
/// has no left half and its last no right half. An exact sum: only then is a group's matrix surely positive.
fn overlap(delta: isize, first: [bool; 2], last: [bool; 2], dw: f64, d: isize) -> C {
    let hat = |t: isize| 1.0 - t.abs() as f64 / d as f64;
    let half = |none: bool| if none { 0 } else { d };
    let from = (-half(first[0])).max(delta - half(first[1]));
    let to = half(last[0]).min(delta + half(last[1]));
    let (mut e, turn) = (C::cis(dw * from as f64), C::cis(dw));
    let mut s = C::default();
    for t in from..to {
        s += e * (hat(t) * hat(t - delta));
        e = e * turn;
    }
    s * 0.5
}

/// Lines that follow each other share a lane: each line's first knot on their
/// common clock, its lane, and how many lanes that takes.
fn lanes(ids: &[usize], lines: &[Line], d: usize) -> (Vec<usize>, Vec<usize>, usize) {
    let first = ids.iter().map(|&i| lines[i].on).min().unwrap();
    let start: Vec<usize> = ids.iter().map(|&i| (lines[i].on - first) / d).collect();
    let mut order: Vec<usize> = (0..ids.len()).collect();
    order.sort_by_key(|&q| start[q]);
    let (mut lane, mut free) = (vec![0; ids.len()], Vec::new());
    for q in order {
        let end = start[q] + lines[ids[q]].knots;
        match free.iter().position(|&f| f <= start[q]) {
            Some(k) => (lane[q], free[k]) = (k, end),
            None => {
                lane[q] = free.len();
                free.push(end);
            }
        }
    }
    (start, lane, free.len())
}

/// Neighbouring lines, solved exactly. Knots of one moment stand side by
/// side, so the matrix is a narrow band: row r holds column r - k at k.
struct Group {
    ids: Vec<usize>,
    start: Vec<usize>,
    lane: Vec<usize>,
    lanes: usize,
    rows: usize,
    width: usize,
    /// The inner products of the lines' hats.
    own: Vec<C>,
}

impl Group {
    fn new(ids: Vec<usize>, lines: &[Line], d: usize) -> Group {
        let (start, lane, s) = lanes(&ids, lines, d);
        let ends = ids.iter().zip(&start).map(|(&i, s)| lines[i].knots + s);
        let width = 3 * s;
        let rows = ends.max().unwrap() * s;
        let mut own = vec![C::default(); rows * width];
        let step = d as isize;
        for (p, &i) in ids.iter().enumerate() {
            for (q, &j) in ids.iter().enumerate() {
                let (a, b) = (&lines[i], &lines[j]);
                let dw = b.w - a.w;
                for back in (if lane[q] > lane[p] { 1 } else { 0 })..3 {
                    // knot m of a, and knot m + lag of b, `back` places before it
                    let lag = start[p] as isize - start[q] as isize - back as isize;
                    let delta = b.on as isize - a.on as isize + lag * step;
                    let from = (-lag).max(0);
                    let to = (b.knots as isize - lag).min(a.knots as isize);
                    if delta.abs() >= 2 * step || from >= to {
                        continue;
                    }
                    let whole = overlap(delta, [false; 2], [false; 2], dw, step);
                    for m in from as usize..to as usize {
                        let n = m as isize + lag;
                        let first = [m == 0, n == 0];
                        let last = [m + 1 == a.knots, n + 1 == b.knots as isize];
                        let g = if first == [false; 2] && last == [false; 2] {
                            whole
                        } else {
                            overlap(delta, first, last, dw, step)
                        };
                        let row = (m + start[p]) * s + lane[p];
                        own[row * width + back * s + lane[p] - lane[q]] =
                            g * C::cis(dw * (a.on + m * d) as f64);
                    }
                }
            }
        }
        // a place no line fills
        for row in own.chunks_exact_mut(width) {
            if row[0].0 == 0.0 {
                row[0] = C(1.0, 0.0);
            }
        }
        Group {
            ids,
            start,
            lane,
            lanes: s,
            rows,
            width,
            own,
        }
    }

    /// The Cholesky factor of the group's matrix with its prior; the
    /// diagonal is kept as its inverse.
    fn factor(&self, at: &[usize], lines: &[Line], prior: &Prior) -> Vec<C> {
        let (s, w) = (self.lanes, self.width);
        let mut a = self.own.clone();
        for (q, &i) in self.ids.iter().enumerate() {
            for m in 0..lines[i].knots {
                let row = ((m + self.start[q]) * s + self.lane[q]) * w;
                for l in 0..=m.min(2) {
                    a[row + l * s] += C(prior[l][at[i] + m - l], 0.0);
                }
            }
        }
        for r in 0..self.rows {
            let (above, row) = a.split_at_mut(r * w);
            let row = &mut row[..w.min(r + 1)];
            for k in (1..row.len()).rev() {
                let other = &above[(r - k) * w..][..w];
                let mut v = row[k];
                for (x, y) in row[k + 1..].iter().zip(&other[1..]) {
                    v -= *x * y.conj();
                }
                row[k] = v * other[0].0;
            }
            let v = row[0].0 - row[1..].iter().map(|x| x.power()).sum::<f64>();
            row[0] = C(1.0 / v.max(1e-30).sqrt(), 0.0);
        }
        a
    }

    /// Solve for this group's knots of `r`, into `z`.
    fn solve(&self, l: &[C], at: &[usize], lines: &[Line], r: &[C], z: &mut [C]) {
        let (s, w) = (self.lanes, self.width);
        let place = |q: usize, m: usize| (m + self.start[q]) * s + self.lane[q];
        let mut y = vec![C::default(); self.rows];
        for (q, &i) in self.ids.iter().enumerate() {
            for m in 0..lines[i].knots {
                y[place(q, m)] = r[at[i] + m];
            }
        }
        for k in 0..self.rows {
            let row = &l[k * w..][..w.min(k + 1)];
            let mut v = y[k];
            for (q, x) in row.iter().enumerate().skip(1) {
                v -= *x * y[k - q];
            }
            y[k] = v * row[0].0;
        }
        for k in (0..self.rows).rev() {
            let row = &l[k * w..][..w.min(k + 1)];
            let v = y[k] * row[0].0;
            y[k] = v;
            for (q, x) in row.iter().enumerate().skip(1) {
                y[k - q] -= x.conj() * v;
            }
        }
        for (q, &i) in self.ids.iter().enumerate() {
            for m in 0..lines[i].knots {
                z[at[i] + m] = y[place(q, m)];
            }
        }
    }
}

/// Split lines, sorted by frequency, at their widest gaps, until no group
/// takes more than GROUP lanes. A gap near an end counts less.
fn split(ids: &[usize], lines: &[Line], d: usize, out: &mut Vec<Vec<usize>>) {
    if lanes(ids, lines, d).2 <= GROUP {
        out.push(ids.to_vec());
        return;
    }
    let n = ids.len() as f64;
    let worth = |k: usize| {
        let u = k as f64 / n;
        (lines[ids[k]].w - lines[ids[k - 1]].w) * (4.0 * u.min(1.0 - u)).min(1.0)
    };
    let k = (1..ids.len())
        .max_by(|&a, &b| worth(a).total_cmp(&worth(b)))
        .unwrap();
    split(&ids[..k], lines, d, out);
    split(&ids[k..], lines, d, out);
}

/// The prior's precision: `[l][k]` ties knots k and k + l.
type Prior = [Vec<f64>; 3];

pub struct Fit<'a> {
    x: &'a [Vec<f32>],
    pub lines: Vec<Line>,
    rate: f64,
    /// Samples between knots.
    pub d: usize,
    waves: Vec<Wave>,
    /// Where each line's knots begin in the long vector of all of them.
    at: Vec<usize>,
    total: usize,
    groups: Vec<Group>,
    /// The envelopes, one long vector a channel.
    pub c: Vec<Vec<C>>,
}

impl<'a> Fit<'a> {
    /// `x`: the recording, a vector a channel. Lines nobody could hear are left out.
    pub fn new(x: &'a [Vec<f32>], mut lines: Vec<Line>, rate: f64) -> Fit<'a> {
        let d = (rate / KNOTS).round() as usize;
        let loud: Vec<f64> = lines
            .iter()
            .map(|l| {
                let (one, t) = (std::slice::from_ref(l), [Wave::new(l.w, d)]);
                let peak = |x: &Vec<f32>| {
                    look(x, one, &t, d)
                        .iter()
                        .map(|c| c.power())
                        .fold(0.0, f64::max)
                };
                x.iter().map(peak).fold(0.0, f64::max)
            })
            .collect();
        let quiet = QUIET * loud.iter().copied().fold(0.0, f64::max);
        let mut loud = loud.iter();
        lines.retain(|_| *loud.next().unwrap() > quiet);
        let mut at = Vec::with_capacity(lines.len());
        let mut total = 0;
        for l in &lines {
            at.push(total);
            total += l.knots;
        }
        let waves = lines.iter().map(|l| Wave::new(l.w, d)).collect();
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_by(|&a, &b| lines[a].w.total_cmp(&lines[b].w));
        let mut groups = Vec::new();
        if !order.is_empty() {
            split(&order, &lines, d, &mut groups);
        }
        let groups = groups
            .into_iter()
            .map(|g| Group::new(g, &lines, d))
            .collect();
        Fit {
            x,
            rate,
            d,
            waves,
            at,
            total,
            groups,
            c: vec![vec![C::default(); total]; x.len()],
            lines,
        }
    }

    /// Line i's part of a long vector.
    pub fn of<'v, T>(&self, v: &'v [T], i: usize) -> &'v [T] {
        &v[self.at[i]..self.at[i] + self.lines[i].knots]
    }

    fn look(&self, x: &[f32]) -> Vec<C> {
        look(x, &self.lines, &self.waves, self.d)
    }

    /// The lines `c`, sung.
    fn sound(&self, c: &[C]) -> Vec<f32> {
        let mut out = vec![0.0; self.x[0].len()];
        for (i, l) in self.lines.iter().enumerate() {
            let phase = l.w * l.on as f64;
            lay(&mut out, l.on, l.w, phase, self.of(c, i), &self.waves[i]);
        }
        out
    }

    /// Every line's envelope is critically damped noise of the size given.
    fn prior(&self, size: &[f64], noise: &[f64]) -> Prior {
        let r = (-1.0 / (KNOTS * MEMORY)).exp();
        let step = [1.0, -2.0 * r, r * r];
        let news = (1.0 - r * r).powi(3) / (1.0 + r * r);
        let near = 2.0 * r / (1.0 + r * r); // how alike two neighbours are
        let mut p: Prior = std::array::from_fn(|_| vec![0.0; self.total]);
        for (&a, l) in self.at.iter().zip(&self.lines) {
            for k in [a, a + 1] {
                p[0][k] += 1.0 / (1.0 - near * near);
            }
            p[1][a] -= near / (1.0 - near * near);
            for k in a + 2..a + l.knots {
                for u in 0..3 {
                    for v in 0..=u {
                        p[u - v][k - u] += step[u] * step[v] / news;
                    }
                }
            }
        }
        let w: Vec<f64> = noise
            .iter()
            .zip(size)
            .map(|(n, s)| (2.0 * n / s).sqrt())
            .collect();
        for (l, p) in p.iter_mut().enumerate() {
            for (k, p) in p.iter_mut().enumerate().take(self.total.saturating_sub(l)) {
                *p *= w[k] * w[k + l];
            }
        }
        p
    }

    /// Power a knot of every line, smoothed over 90 ms, the mean of the channels.
    pub fn power(&self, c: &[Vec<C>]) -> Vec<f64> {
        let mean: Vec<f64> = (0..self.total)
            .map(|k| c.iter().map(|c| c[k].power()).sum::<f64>() / c.len() as f64)
            .collect();
        self.smooth(&mean, 4)
    }

    /// Mean over `h` knots either side, inside each line, its ends held.
    fn smooth(&self, v: &[f64], h: usize) -> Vec<f64> {
        let mut out = Vec::with_capacity(v.len());
        for i in 0..self.lines.len() {
            let v = self.of(v, i);
            let end = v.len() - 1;
            out.extend((0..=end).map(|k| {
                (0..=2 * h)
                    .map(|q| v[(k + q).saturating_sub(h).min(end)])
                    .sum::<f64>()
                    / (2 * h + 1) as f64
            }));
        }
        out
    }

    /// Fit twice: once with the sizes as they look, once with the sizes found.
    pub fn run(&mut self) {
        let hat = 2.0 * self.d as f64 / 3.0;
        let seen: Vec<Vec<C>> = self.x.iter().map(|x| self.look(x)).collect();
        let half = 2.0 / self.d as f64;
        let mut size = self.power(&seen);
        size.iter_mut().for_each(|p| *p *= half * half);
        let floor = 1e-9 * size.iter().fold(0.0, |a: f64, &b| a.max(b)) + 1e-18;
        let n: usize = self.x.iter().map(|x| x.len()).sum();
        let mean = self.x.iter().flatten().map(|x| (x * x) as f64).sum::<f64>() / n.max(1) as f64;
        let mut noise = vec![mean * 1e-3 + 1e-12; self.total];
        for _ in 0..2 {
            let clock = std::time::Instant::now();
            size.iter_mut().for_each(|p| *p += floor);
            let prior = self.prior(&size, &noise);
            let factors: Vec<Vec<C>> = self
                .groups
                .iter()
                .map(|g| g.factor(&self.at, &self.lines, &prior))
                .collect();
            let (factored, mut left) = (clock.elapsed(), Vec::new());
            for ch in 0..self.x.len() {
                let (c, r) = self.solve(ch, &seen[ch], &prior, &factors);
                self.c[ch] = c;
                left.push(r);
            }
            if std::env::var("CHORD_TELL").is_ok() {
                let short = self.lines.iter().filter(|l| l.knots < 12).count();
                eprintln!("tell: {} lines, {short} short, {} groups, factors {:.0} ms, steps {:.0} ms", self.lines.len(), self.groups.len(), 1e3 * factored.as_secs_f64(), 1e3 * (clock.elapsed() - factored).as_secs_f64());
            }
            size = self.power(&self.c);
            let around = self.around(&size);
            noise = self.power(&left);
            for (n, a) in noise.iter_mut().zip(around) {
                *n = (*n / hat).max(DOUBT * a + 1e-12);
            }
        }
    }

    /// The mean square of all that sounds near each line, a knot at a time.
    fn around(&self, size: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; self.total];
        for (i, a) in self.lines.iter().enumerate() {
            let out = &mut out[self.at[i]..][..a.knots];
            for (j, b) in self.lines.iter().enumerate() {
                if (a.w - b.w).abs() > NEAR * TAU / self.rate {
                    continue;
                }
                let lag = ((a.on as f64 - b.on as f64) / self.d as f64).round() as isize;
                let size = self.of(size, j);
                for (k, o) in out.iter_mut().enumerate() {
                    let there = k.checked_add_signed(lag).and_then(|k| size.get(k));
                    *o += 0.5 * there.unwrap_or(&0.0);
                }
            }
        }
        out
    }

    /// The most likely envelopes, and what the recording has left at each knot.
    fn solve(&self, ch: usize, seen: &[C], prior: &Prior, factors: &[Vec<C>]) -> (Vec<C>, Vec<C>) {
        let lean = |c: &[C]| -> Vec<C> {
            let mut out: Vec<C> = c.iter().zip(&prior[0]).map(|(c, p)| *c * *p).collect();
            for l in 1..3 {
                for k in 0..self.total.saturating_sub(l) {
                    out[k] += c[k + l] * prior[l][k];
                    out[k + l] += c[k] * prior[l][k];
                }
            }
            out
        };
        let quick = |r: &[C]| -> Vec<C> {
            let mut z = vec![C::default(); self.total];
            for (g, l) in self.groups.iter().zip(factors) {
                g.solve(l, &self.at, &self.lines, r, &mut z);
            }
            z
        };
        let enough = ENOUGH * dot(seen, &quick(seen));
        let mut c = self.c[ch].clone();
        let rest: Vec<f32> = self.x[ch]
            .iter()
            .zip(self.sound(&c))
            .map(|(x, s)| x - s)
            .collect();
        let mut left = self.look(&rest);
        let mut need = left.clone();
        axpy(&mut need, -1.0, &lean(&c));
        let mut way = quick(&need);
        let mut worth = dot(&need, &way);
        let mut steps = 0;
        for _ in 0..STEPS {
            steps += 1;
            if worth <= enough {
                break;
            }
            let heard = self.look(&self.sound(&way));
            let mut full = heard.clone();
            axpy(&mut full, 1.0, &lean(&way));
            let k = worth / dot(&way, &full);
            axpy(&mut c, k, &way);
            axpy(&mut left, -k, &heard);
            axpy(&mut need, -k, &full);
            let next = quick(&need);
            let new = dot(&need, &next);
            way.iter_mut()
                .zip(&next)
                .for_each(|(w, n)| *w = *n + *w * (new / worth));
            worth = new;
        }
        if std::env::var("CHORD_TELL").is_ok() {
            eprintln!("tell: {steps} steps");
        }
        (c, left)
    }
}

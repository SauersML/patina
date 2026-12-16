// src/piano/string.rs
//
// One key: its unison of strings on the bridge, the hammer that strikes
// them, and the bank of decaying modes they become.
//
// The strings. Each string of the unison vibrates across the board
// (vertically, as the hammer drives it) and along it; near every partial
// that makes a small family of oscillators at almost one frequency. They
// share the bridge: when one string pushes it, the bridge moves and drags
// the others (Weinreich 1977). In a frame turning at the partial's
// frequency the family obeys
//
//     da/dt = (D - s b b^T) a + h F(t),     s = (T/L) Y(w)
//
// D: each member's detuning and own loss, s: a string's tension over its
// length times the board's admittance, b: how firmly each member stands on
// the bridge, h: how the hammer shares itself among them. Diagonal plus
// rank one, so its modes come from a polynomial of degree four at most, and
// v = (D - lambda)^-1 b. Nothing about the decay is drawn by hand: strings
// moving together push the bridge together and die fast, what is left
// moving against each other barely moves it and sings on. The double decay,
// the beats and their irregularity from partial to partial all fall out.
//
// The hammer. A mass on a felt spring F = K (u^p + tau d(u^p)/dt), solved
// against the moving string at four times the sample rate, implicitly (the
// force and the compression it causes agree at every step). Harder blows
// compress the felt into its stiff range, so contact shortens and the
// spectrum opens by itself. A blow lasts a few milliseconds; its force is
// kept and played into the bank, and from then on the note is nothing but
// decaying modes: one complex rotation each per sample.
//
// Longitudinal waves. A string that swings wide is stretched twice a cycle;
// the stretch travels as a sound wave along the wire and rings its own
// resonances (the "phantom" partials at sums of the ordinary ones). Low
// strings feed the square of their bridge force to a few such resonances.

use super::board::{tilt_db, Board, BLOCK};
use super::scale::{ratio, KeyScale, Preset, LAST_DAMPER};
use crate::rng::{self, Rng};
use std::f64::consts::PI;

/// Modes worked abreast.
pub const G: usize = 32;
/// Lanes summed abreast.
const L: usize = 16;
/// The longest a hammer stays, s.
const BLOW_S: f64 = 0.032;
/// Oscillators per partial, at most: three strings and their sway.
const FAM: usize = 4;
/// Partials of the sympathetic bank per group of G.
const SYMP_PER_GROUP: usize = G / 2;
/// Bridge force below which a mode is let go, N (a loud note is tens of N),
/// before the board's own weakness at that frequency is counted.
const HUSH: f64 = 2.5e-5;
/// Longitudinal resonances.
const LONG: usize = 8;

// --- a little complex arithmetic -------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct C(pub f64, pub f64);
impl std::ops::Add for C {
    type Output = C;
    fn add(self, o: C) -> C {
        C(self.0 + o.0, self.1 + o.1)
    }
}
impl std::ops::Sub for C {
    type Output = C;
    fn sub(self, o: C) -> C {
        C(self.0 - o.0, self.1 - o.1)
    }
}
impl std::ops::Mul for C {
    type Output = C;
    fn mul(self, o: C) -> C {
        C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
}
impl std::ops::Div for C {
    type Output = C;
    fn div(self, o: C) -> C {
        let d = o.0 * o.0 + o.1 * o.1;
        C((self.0 * o.0 + self.1 * o.1) / d, (self.1 * o.0 - self.0 * o.1) / d)
    }
}
impl C {
    fn abs(self) -> f64 {
        self.0.hypot(self.1)
    }
    fn scale(self, k: f64) -> C {
        C(self.0 * k, self.1 * k)
    }
    fn exp(self) -> C {
        let e = self.0.exp();
        C(e * self.1.cos(), e * self.1.sin())
    }
}

/// Modes of D - s b b^T for `m` members: eigenvalues and v = (D - l)^-1 b.
fn family(d: &[C; FAM], b: &[f64; FAM], s: C, m: usize) -> ([C; FAM], [[C; FAM]; FAM]) {
    // Durand-Kerner on the characteristic polynomial, evaluated from its
    // factors; started on a ring round the members
    let mut mid = C(0.0, 0.0);
    for q in d.iter().take(m) {
        mid = mid + q.scale(1.0 / m as f64);
    }
    let size = d.iter().take(m).map(|q| (*q - mid).abs()).fold(s.abs() * m as f64, f64::max).max(1e-9);
    let mut l = [C(0.0, 0.0); FAM];
    for (k, r) in l.iter_mut().enumerate().take(m) {
        let a = 0.7 + 2.0 * PI * k as f64 / m as f64;
        *r = mid + C(a.cos() - 0.4, a.sin()).scale(size);
    }
    let poly = |x: C| -> C {
        let mut all = C(1.0, 0.0);
        for q in d.iter().take(m) {
            all = all * (x - *q);
        }
        for j in 0..m {
            let mut t = s.scale(b[j] * b[j]);
            for (i, q) in d.iter().enumerate().take(m) {
                if i != j {
                    t = t * (x - *q);
                }
            }
            all = all + t;
        }
        all
    };
    for _ in 0..200 {
        let mut moved = 0.0f64;
        for k in 0..m {
            let mut den = C(1.0, 0.0);
            for i in 0..m {
                if i != k {
                    den = den * (l[k] - l[i]);
                }
            }
            if den.abs() < 1e-280 {
                l[k] = l[k] + C(1e-7 * size, 1e-7 * size);
                moved = 1.0;
                continue;
            }
            let step = poly(l[k]) / den;
            l[k] = l[k] - step;
            moved = moved.max(step.abs() / size);
        }
        if moved < 1e-13 {
            break;
        }
    }
    let mut v = [[C(0.0, 0.0); FAM]; FAM];
    for k in 0..m {
        for j in 0..m {
            let mut q = d[j] - l[k];
            if q.abs() < 1e-12 * size {
                q = C(1e-12 * size, 0.0);
            }
            v[k][j] = C(b[j], 0.0) / q;
        }
    }
    (l, v)
}

// --- the bank ---------------------------------------------------------------

#[inline(always)]
fn fma(a: f32, b: f32, c: f32) -> f32 {
    // one rounding where the machine has it, two where it has not: the
    // difference is at the 24th bit
    if cfg!(target_feature = "fma") {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// `N` numbers worked at once. Written out by hand because this one loop is
/// the cost of the whole instrument and the compiler, left to find the lanes
/// itself, shuffles half of them (7x slower, measured). A 512-bit register
/// where the build allows it (`N` is `L` there), else a plain array every
/// target can vectorize.
#[cfg(all(target_arch = "x86_64", target_feature = "avx512f"))]
mod lanes {
    use super::L;
    use std::arch::x86_64::*;
    #[derive(Clone, Copy)]
    pub struct V<const N: usize>(__m512);
    impl<const N: usize> V<N> {
        #[inline(always)]
        pub fn load(a: &[f32]) -> Self {
            let a: &[f32; L] = a.try_into().unwrap();
            // SAFETY: 16 floats behind a checked reference; avx512f is on
            V(unsafe { _mm512_loadu_ps(a.as_ptr()) })
        }
        #[inline(always)]
        pub fn store(self, a: &mut [f32]) {
            let a: &mut [f32; L] = a.try_into().unwrap();
            // SAFETY: as above
            unsafe { _mm512_storeu_ps(a.as_mut_ptr(), self.0) }
        }
        #[inline(always)]
        pub fn all(x: f32) -> Self {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_set1_ps(x) })
        }
        #[inline(always)]
        pub fn add(self, o: Self) -> Self {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_add_ps(self.0, o.0) })
        }
        #[inline(always)]
        pub fn mul(self, o: Self) -> Self {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_mul_ps(self.0, o.0) })
        }
        /// self * b + c
        #[inline(always)]
        pub fn mul_add(self, b: Self, c: Self) -> Self {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_fmadd_ps(self.0, b.0, c.0) })
        }
        /// self * b - c
        #[inline(always)]
        pub fn mul_sub(self, b: Self, c: Self) -> Self {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_fmsub_ps(self.0, b.0, c.0) })
        }
    }
}
#[cfg(not(all(target_arch = "x86_64", target_feature = "avx512f")))]
mod lanes {
    use super::fma;
    #[derive(Clone, Copy)]
    #[repr(align(32))]
    pub struct V<const N: usize>([f32; N]);
    impl<const N: usize> V<N> {
        #[inline(always)]
        fn of(f: impl Fn(usize) -> f32) -> Self {
            let mut v = [0.0; N];
            for (q, v) in v.iter_mut().enumerate() {
                *v = f(q);
            }
            V(v)
        }
        #[inline(always)]
        pub fn load(a: &[f32]) -> Self {
            V(a.try_into().unwrap())
        }
        #[inline(always)]
        pub fn store(self, a: &mut [f32]) {
            a.copy_from_slice(&self.0);
        }
        #[inline(always)]
        pub fn all(x: f32) -> Self {
            V([x; N])
        }
        #[inline(always)]
        pub fn add(self, o: Self) -> Self {
            V::of(|q| self.0[q] + o.0[q])
        }
        #[inline(always)]
        pub fn mul(self, o: Self) -> Self {
            V::of(|q| self.0[q] * o.0[q])
        }
        /// self * b + c
        #[inline(always)]
        pub fn mul_add(self, b: Self, c: Self) -> Self {
            V::of(|q| fma(self.0[q], b.0[q], c.0[q]))
        }
        /// self * b - c
        #[inline(always)]
        pub fn mul_sub(self, b: Self, c: Self) -> Self {
            V::of(|q| fma(self.0[q], b.0[q], -c.0[q]))
        }
    }
}
use lanes::V;

type Pair = ([f32; G], [f32; G]);
type Sums = [[f32; L]; BLOCK];

/// Lanes carried through a block at a time where nothing better is known: all
/// a mode needs should stay in registers, and plain SSE has room for 8.
const W: usize = if cfg!(all(target_arch = "x86_64", not(target_feature = "avx"))) { 8 } else { L };

/// `G` modes turned through a block and summed into `acc`; with a force
/// `x`, driven by it through their gains `g`. The same bits on every path.
fn turn(z: &mut Pair, w: (&[f32; G], &[f32; G]), x: Option<(&[f32; BLOCK], &Pair)>, acc: &mut Sums) {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // SAFETY: the feature is there
        return unsafe { turn_avx2(z, w, x, acc) };
    }
    turn_by::<W>(z, w, x, acc)
}

/// (without the fused multiply-add most of these machines have as well: it
/// would round differently)
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn turn_avx2(z: &mut Pair, w: (&[f32; G], &[f32; G]), x: Option<(&[f32; BLOCK], &Pair)>, acc: &mut Sums) {
    turn_by::<L>(z, w, x, acc)
}

/// `N` lanes through the whole block, then the next `N`. Each of the sums in
/// `acc` still gets its modes in the same order, so `N` changes no bit.
#[inline(always)]
fn turn_by<const N: usize>(z: &mut Pair, w: (&[f32; G], &[f32; G]), x: Option<(&[f32; BLOCK], &Pair)>, acc: &mut Sums) {
    for at in (0..G).step_by(N) {
        let part = at..at + N;
        let sums = at % L..at % L + N;
        let (mut r, mut i) = (V::<N>::load(&z.0[part.clone()]), V::<N>::load(&z.1[part.clone()]));
        let (wr, wi) = (V::load(&w.0[part.clone()]), V::load(&w.1[part.clone()]));
        match x {
            None => {
                for a in acc.iter_mut() {
                    let a = &mut a[sums.clone()];
                    V::load(a).add(r).store(a);
                    (r, i) = (r.mul_sub(wr, i.mul(wi)), r.mul_add(wi, i.mul(wr)));
                }
            }
            Some((x, g)) => {
                let (gr, gi) = (V::load(&g.0[part.clone()]), V::load(&g.1[part.clone()]));
                for (a, &x) in acc.iter_mut().zip(x) {
                    let a = &mut a[sums.clone()];
                    V::load(a).add(r).store(a);
                    let x = V::all(x);
                    (r, i) = (
                        x.mul_add(gr, r.mul_sub(wr, i.mul(wi))),
                        x.mul_add(gi, r.mul_add(wi, i.mul(wr))),
                    );
                }
            }
        }
        r.store(&mut z.0[part.clone()]);
        i.store(&mut z.1[part]);
    }
}

/// Modes in groups of G.
#[derive(Default)]
pub struct Bank {
    w: Vec<Pair>,
    z: Vec<Pair>,
    g: Vec<Pair>,
    /// 1/s the resting damper adds, and the pitch in rad/sample (for bends)
    damp: Vec<[f32; G]>,
    turn: Vec<[f32; G]>,
    /// 1 / (the amplitude below which the mode is let go)^2
    keep: Vec<[f32; G]>,
    pub live: Vec<bool>,
}

struct ModeSpec {
    w: C,
    g: C,
    damp: f64,
    turn: f64,
    hush: f64,
}

impl Bank {
    fn build(&mut self, modes: &[ModeSpec]) {
        let n = modes.len().div_ceil(G);
        let zero = || ([0.0f32; G], [0.0f32; G]);
        self.w = (0..n).map(|_| zero()).collect();
        self.g = (0..n).map(|_| zero()).collect();
        self.damp = vec![[0.0; G]; n];
        self.turn = vec![[0.0; G]; n];
        self.keep = vec![[0.0; G]; n];
        // a bank rebuilt while it rings keeps ringing
        self.z.resize_with(n, zero);
        self.live.resize(n, false);
        for (i, m) in modes.iter().enumerate() {
            let (a, q) = (i / G, i % G);
            self.w[a].0[q] = m.w.0 as f32;
            self.w[a].1[q] = m.w.1 as f32;
            self.g[a].0[q] = m.g.0 as f32;
            self.g[a].1[q] = m.g.1 as f32;
            self.damp[a][q] = m.damp as f32;
            self.turn[a][q] = m.turn as f32;
            self.keep[a][q] = (1.0 / (m.hush * m.hush)) as f32;
        }
    }

    pub fn any_live(&self) -> bool {
        self.live.iter().any(|l| *l)
    }

    /// One block, added to `out`. `damper`: 1/s scale on each mode's own
    /// damping (0 lifted, 1 resting); `bend`: pitch ratio - 1.
    fn run(&mut self, x: Option<&[f32; BLOCK]>, damper: f32, bend: f32, dt: f32, out: &mut [f32; BLOCK]) {
        let mut acc = [[0.0f32; L]; BLOCK];
        let mut any = false;
        for i in 0..self.w.len() {
            if x.is_some() {
                self.live[i] = true;
            }
            if !self.live[i] {
                continue;
            }
            any = true;
            let (mut wr, mut wi) = self.w[i];
            if damper > 0.0 {
                for q in 0..G {
                    let e = self.damp[i][q] * damper * dt;
                    let k = 1.0 / (1.0 + e + 0.5 * e * e);
                    wr[q] *= k;
                    wi[q] *= k;
                }
            }
            if bend != 0.0 {
                for q in 0..G {
                    let (s, c) = (self.turn[i][q] * bend).sin_cos();
                    let (r, m) = (wr[q], wi[q]);
                    wr[q] = r * c - m * s;
                    wi[q] = r * s + m * c;
                }
            }
            let z = &mut self.z[i];
            // a mode that has died among livelier ones is stopped, before
            // its numbers grow too small for the machine to turn cheaply
            for q in 0..G {
                let e = z.0[q] * z.0[q] + z.1[q] * z.1[q];
                let k = if e * self.keep[i][q] > 1e-4 { 1.0 } else { 0.0 };
                z.0[q] *= k;
                z.1[q] *= k;
            }
            match x {
                Some(x) => turn(z, (&wr, &wi), Some((x, &self.g[i])), &mut acc),
                None => {
                    turn(z, (&wr, &wi), None, &mut acc);
                    let mut loud = false;
                    for q in 0..G {
                        loud |= (z.0[q] * z.0[q] + z.1[q] * z.1[q]) * self.keep[i][q] > 1.0;
                    }
                    if !loud {
                        *z = ([0.0; G], [0.0; G]);
                        self.live[i] = false;
                    }
                }
            }
        }
        if any {
            for (o, a) in out.iter_mut().zip(&acc) {
                let mut s = 0.0;
                for q in 0..L / 2 {
                    s += a[q] + a[q + L / 2];
                }
                *o += s;
            }
        }
    }

    pub fn modes_live(&self) -> usize {
        self.live.iter().filter(|l| **l).count() * G
    }
}

// --- the key ----------------------------------------------------------------

/// What the strings are tuned and set to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    /// partial 1, Hz
    pub hz: f64,
    /// scale on the unisons' mistuning
    pub detune: f64,
    /// scale on every ringing time
    pub decay: f64,
    /// una corda: how far the hammer has moved off the first string
    pub corda: f64,
}

/// The work space of a blow, one for the whole instrument.
pub struct Anvil {
    cr: Vec<f64>,
    ci: Vec<f64>,
    f: Vec<f64>,
    fir: Vec<f64>,
}

impl Anvil {
    pub fn new(sr: f64) -> Self {
        let os = oversample(sr);
        // a windowed-sinc low pass at 0.45 of the sample rate
        let n = 10 * os + 1;
        let mut fir: Vec<f64> = (0..n)
            .map(|i| {
                let x = i as f64 - (n - 1) as f64 / 2.0;
                let c = 0.90 / os as f64;
                let s = if x == 0.0 { c } else { (PI * c * x).sin() / (PI * x) };
                s * (0.5 - 0.5 * (2.0 * PI * (i as f64 + 0.5) / n as f64).cos())
            })
            .collect();
        let sum: f64 = fir.iter().sum();
        fir.iter_mut().for_each(|v| *v /= sum);
        Anvil { cr: vec![0.0; 256], ci: vec![0.0; 256], f: vec![0.0; (BLOW_S * sr) as usize * os + 1], fir }
    }
}

fn oversample(sr: f64) -> usize {
    ((192000.0 / sr).round() as usize).clamp(1, 8)
}

/// What a blow did, for the checks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Blow {
    pub peak: f64,
    /// contact time, s
    pub contact: f64,
}

pub struct Key {
    pub midi: usize,
    pub scale: KeyScale,
    pub setup: Setup,
    preset: Preset,
    sr: f64,
    bank: Bank,
    symp: Bank,
    /// per mode of `bank`: its partial, and the string displacement at rest
    /// in the hammer's way per unit of bridge force
    back: Vec<(usize, C)>,
    partials: usize,
    /// per simulated partial: (rad/s, shape at the hammer, loss 1/s, bridge
    /// force per metre)
    sim: Vec<[f64; 4]>,
    /// total mass on the hammer's side, kg (half the struck strings')
    m_sim: f64,
    /// compliance of the partials left out of the simulation, m/N
    c_rest: f64,
    /// the coming force, N, from the current block on
    blow: Vec<f32>,
    blow_at: usize,
    blow_end: usize,
    pub last: Blow,
    /// longitudinal resonances: rotation, state, gain
    long: [[f32; 5]; LONG],
    long_on: bool,
    /// damper: 0 lifted .. 1 resting
    pub damper: f32,
    pub down: bool,
    /// bend, semitones: now, target, step per block
    pub bend: [f32; 3],
    pub own: [f32; BLOCK],
    pub sounding: bool,
}

impl Key {
    pub fn new(midi: usize, scale: KeyScale, setup: Setup, preset: Preset, board: &Board, sr: f64) -> Self {
        let mut k = Key {
            midi,
            scale,
            setup,
            preset,
            sr,
            bank: Bank::default(),
            symp: Bank::default(),
            back: Vec::new(),
            partials: 0,
            sim: Vec::new(),
            m_sim: 1.0,
            c_rest: 0.0,
            blow: vec![0.0; (BLOW_S * sr) as usize + 4 * BLOCK],
            blow_at: 0,
            blow_end: 0,
            last: Blow::default(),
            long: [[0.0; 5]; LONG],
            long_on: false,
            damper: 0.0,
            down: false,
            bend: [0.0; 3],
            own: [0.0; BLOCK],
            sounding: false,
        };
        k.build(setup, board);
        k
    }

    pub fn has_damper(&self) -> bool {
        self.midi <= LAST_DAMPER
    }

    pub fn build(&mut self, setup: Setup, board: &Board) {
        self.setup = setup;
        let (sc, sr) = (self.scale, self.sr);
        let dt = 1.0 / sr;
        let n_str = sc.strings;
        // the ideal string's fundamental, the wire's density, one string
        let f0 = setup.hz / (1.0 + sc.b).sqrt();
        let mu = sc.tension / (2.0 * sc.len * f0).powi(2);
        let m_mode = 0.5 * mu * sc.len;
        // this key's own unison: fixed offsets, as the tuner left them. The
        // three never quite agree, by a third of a cent or so.
        let mut r = Rng::new(rng::seed(40_000 + self.midi as u32));
        let mut cents = [0.0f64; FAM];
        let mut uneven = [1.0f64; FAM];
        for j in 0..n_str {
            cents[j] = r.bipolar() as f64 * 0.42;
            uneven[j] = 1.0 + 0.16 * r.bipolar() as f64;
        }
        let mean = cents.iter().take(n_str).sum::<f64>() / n_str as f64;
        for (j, c) in cents.iter_mut().enumerate().take(n_str) {
            // never dead level, or two members would be one
            *c = (*c - mean + 0.05 * (j as f64 - 0.5 * (n_str - 1) as f64)) * setup.detune.max(0.02);
        }
        // the sway along the board: its own tuning, a weaker foothold on the
        // bridge, a small share of a blow that is never quite square
        let sway = n_str;
        cents[sway] = 0.25 * r.bipolar() as f64 + 0.12;
        let grip = 0.23 + 0.06 * r.bipolar() as f64;
        let slant = 0.17 + 0.05 * r.bipolar() as f64;
        let fam = n_str + 1;
        // una corda: the first of the strings is missed
        let mut struck = [0.0f64; FAM];
        let mut hit = 0.0;
        for j in 0..n_str {
            struck[j] = if j == 0 && n_str > 1 { 1.0 - setup.corda } else { 1.0 };
            hit += struck[j];
        }
        let top = (0.45 * sr).min(16_000.0);
        let mut modes: Vec<(usize, usize, ModeSpec, C)> = Vec::new();
        let mut symp: Vec<ModeSpec> = Vec::new();
        let groups = match self.midi {
            0..=40 => 3,
            41..=52 => 2,
            _ => 1,
        };
        let symp_n = groups * SYMP_PER_GROUP;
        let mut n = 0;
        while n < 128 {
            n += 1;
            let nf = n as f64;
            let f = setup.hz * ratio(nf, sc.b);
            if f > top {
                n -= 1;
                break;
            }
            let w = 2.0 * PI * f;
            let khz = f / 1000.0;
            let (yr, yi) = board.admittance(sc.bridge, f);
            let s = C(yr, yi).scale(sc.tension / sc.len / setup.decay);
            let loss = (sc.loss[0] + sc.loss[1] * khz + sc.loss[2] * khz * khz) / setup.decay;
            let mut d = [C(0.0, 0.0); FAM];
            let mut b = [1.0f64; FAM];
            b[sway] = grip;
            for j in 0..fam {
                // each string's own stiffness and end differ a little too
                let c = cents[j] + 0.10 * setup.detune * r.bipolar() as f64;
                let l = loss * (1.0 + 0.15 * r.bipolar() as f64) * if j == sway { 0.85 } else { 1.0 };
                d[j] = C(-l, w * c * (2f64.ln() / 1200.0));
            }
            let (l, v) = family(&d, &b, s, fam);
            // the wave leaves the hammer near the far end and must cross to
            // the bridge: alternate partials arrive turned over
            let turned = if n % 2 == 1 { 1.0 } else { -1.0 };
            let x = nf * PI * sc.strike;
            let half = 0.5 * nf * PI * sc.width / sc.len;
            let shape = x.sin() * if half > 1e-3 { half.sin() / half } else { 1.0 };
            let pull = sc.tension * nf * PI / sc.len;
            let a = pull / (m_mode * w);
            let damp = if self.has_damper() {
                let node = (nf * PI * 0.135).sin().powi(2);
                6.91 / sc.damp_t60 * (0.3 + 1.4 * node) * (1.0 + 0.5 * (f / 700.0).powf(0.7))
            } else {
                0.0
            };
            let hush = HUSH / 10f64.powf(tilt_db(f, self.preset).min(0.0) / 20.0);
            let mut best: [(f64, usize); FAM] = [(0.0, 0); FAM];
            for k in 0..fam {
                let mut vv = C(0.0, 0.0);
                let mut vh = C(0.0, 0.0);
                let mut vu = C(0.0, 0.0);
                let mut vb = C(0.0, 0.0);
                for j in 0..fam {
                    vv = vv + v[k][j] * v[k][j];
                    vb = vb + v[k][j].scale(b[j]);
                    if j < n_str {
                        vh = vh + v[k][j].scale(struck[j] * uneven[j] / hit);
                        vu = vu + v[k][j].scale(struck[j] / hit);
                    } else {
                        vh = vh + v[k][j].scale(slant);
                    }
                }
                let pole = (C(0.0, w) + l[k]).scale(dt).exp();
                // impulse J on the strings: bridge force Re(-i a shape J e^..)
                let g = (vb * vh / vv) * C(0.0, -a * shape * turned * dt);
                modes.push((
                    k,
                    n,
                    ModeSpec { w: pole, g, damp, turn: w * dt, hush },
                    (vu / vb).scale(turned / pull),
                ));
                let gs = vb * vb / vv;
                best[k] = (gs.abs() / l[k].0.abs().max(1e-3), k);
                if n <= symp_n {
                    symp.push(ModeSpec { w: pole, g: (gs * s).scale(-2.0 * dt), damp, turn: w * dt, hush: hush * 0.4 });
                }
            }
            if n <= symp_n {
                // the two that answer the bridge most
                best[..fam].sort_by(|a, b| b.0.total_cmp(&a.0));
                let at = symp.len() - fam;
                let (p, q) = (best[0].1.min(best[1].1), best[0].1.max(best[1].1));
                symp.swap(at, at + p);
                symp.swap(at + 1, at + q);
                symp.truncate(at + 2);
            }
        }
        self.partials = n;
        // members of a kind together: the fast ones leave as a group
        modes.sort_by_key(|m| {
            let sigma = -m.2.w.0.hypot(m.2.w.1).ln() * sr;
            (((m.1 - 1) / (G / 2)) * 100 + (sigma.log2() * 2.0).clamp(-40.0, 40.0) as usize, m.1, m.0)
        });
        self.back = modes.iter().map(|m| (m.1, m.3)).collect();
        let specs: Vec<ModeSpec> = modes.into_iter().map(|m| m.2).collect();
        self.bank.build(&specs);
        self.symp.build(&symp);
        // the hammer's view: the struck strings as one, partials far past
        // hearing, and what lies beyond as plain give
        let os = oversample(sr) as f64;
        self.sim.clear();
        self.m_sim = hit * m_mode;
        self.c_rest = 0.0;
        for n in 1..=1500usize {
            let nf = n as f64;
            let f = setup.hz * ratio(nf, sc.b);
            let w = 2.0 * PI * f;
            let half = 0.5 * nf * PI * sc.width / sc.len;
            let shape = (nf * PI * sc.strike).sin() * if half > 1e-3 { half.sin() / half } else { 1.0 };
            if self.sim.len() < 224 && f < 0.4 * sr * os {
                let khz = f / 1000.0;
                let loss = sc.loss[0] + sc.loss[1] * khz + sc.loss[2] * khz * khz;
                self.sim.push([w, shape, loss.min(4000.0), sc.tension * nf * PI / sc.len]);
            } else {
                self.c_rest += shape * shape / (self.m_sim * w * w);
            }
        }
        // the wire's own sound waves: slow in a wound string (the copper
        // rides along), five thousand metres a second in plain steel
        self.long_on = self.midi <= 64;
        if self.long_on {
            let m = self.midi as f64;
            let c_l = if m < 36.0 { 2150.0 + 50.0 * (m - 21.0) } else if m < 44.0 { 2900.0 + 60.0 * (m - 36.0) } else { 5050.0 };
            let core = (1.45e-3 - 1.2e-5 * (m - 21.0)).max(1.0e-3);
            let ea = 2.0e11 * PI * 0.25 * core * core;
            let f1 = c_l / (2.0 * sc.len);
            // the pull along the wire reaches the board by the bridge's
            // rocking: a few hundredths of it
            let lean = 0.045 * 0.5 * ea / (sc.tension * sc.tension) / n_str as f64;
            for (k, q) in self.long.iter_mut().enumerate() {
                let kf = k as f64 + 1.0;
                let f = f1 * kf * (1.0 + 0.012 * r.bipolar() as f64);
                let sig = 14.0 + 0.011 * f;
                let (s, c) = (2.0 * PI * f * dt).sin_cos();
                let e = (-sig * dt).exp();
                let g = if f < 0.4 * sr { 2.0 * f1 * lean * dt * kf.powf(-0.4) } else { 0.0 };
                *q = [(e * c) as f32, (e * s) as f32, q[2], q[3], g as f32];
            }
        }
    }

    /// The hammer arrives `offset` samples into the coming block at `speed`
    /// m/s, its felt `hard` times the table's stiffness.
    pub fn strike(&mut self, offset: usize, speed: f64, hard: f64, anvil: &mut Anvil) {
        let os = oversample(self.sr);
        let dt = 1.0 / (self.sr * os as f64);
        let sc = self.scale;
        let n = self.sim.len();
        let (cr, ci) = (&mut anvil.cr[..n], &mut anvil.ci[..n]);
        cr.fill(0.0);
        ci.fill(0.0);
        // where the strings are when it lands: they may still be ringing
        if self.bank.any_live() {
            for (i, &(p, b)) in self.back.iter().enumerate() {
                let (a, q) = (i / G, i % G);
                if !self.bank.live[a] || p > n {
                    continue;
                }
                let mut z = C(self.bank.z[a].0[q] as f64, self.bank.z[a].1[q] as f64);
                let w = C(self.bank.w[a].0[q] as f64, self.bank.w[a].1[q] as f64);
                let ang = w.1.atan2(w.0) * offset as f64;
                let e = w.abs().powi(offset as i32);
                z = z * C(e * ang.cos(), e * ang.sin()) * b;
                cr[p - 1] += z.0;
                ci[p - 1] += z.1;
            }
        }
        const Q: usize = 8;
        let m = n.div_ceil(Q);
        let mut step = [[[0.0f64; Q]; 5]; 32];
        let mut give = self.c_rest;
        for (i, &[w, shape, loss, _]) in self.sim.iter().enumerate() {
            let e = (-loss * dt).exp();
            let (s, c) = (w * dt).sin_cos();
            let k = shape / (self.m_sim * w * w);
            let (a, q) = (i / Q, i % Q);
            step[a][0][q] = e * c;
            step[a][1][q] = e * s;
            step[a][2][q] = shape;
            // a force held through one step
            step[a][3][q] = k * (1.0 - c);
            step[a][4][q] = -k * s;
            give += shape * k * (1.0 - c);
        }
        let mut st = [[[0.0f64; Q]; 2]; 32];
        for i in 0..n {
            st[i / Q][0][i % Q] = cr[i];
            st[i / Q][1][i % Q] = ci[i];
        }
        let mut y0 = 0.0;
        for i in 0..n {
            y0 += cr[i] * self.sim[i][1];
        }
        let (k, p) = (sc.k * hard, sc.p);
        let lag = sc.relax / dt;
        let soft = give + 0.5 * dt * dt / sc.mass;
        let (mut y, mut v) = (y0, speed);
        let (mut u, mut felt_was) = (0.0f64, 0.0f64);
        let (mut peak, mut first, mut last, mut apart) = (0.0f64, usize::MAX, 0usize, 0usize);
        let total = anvil.f.len();
        let mut end = total;
        for t in 0..total {
            let mut free = [0.0f64; Q];
            for a in 0..m {
                let [zr, zi] = &mut st[a];
                let [wr, wi, sh, _, _] = &step[a];
                for q in 0..Q {
                    let (r, i) = (zr[q], zi[q]);
                    zr[q] = r * wr[q] - i * wi[q];
                    zi[q] = r * wi[q] + i * wr[q];
                    free[q] += zr[q] * sh[q];
                }
            }
            let ys: f64 = free.iter().sum();
            let u0 = y + v * dt - ys;
            let mut f = 0.0;
            if u0 > 0.0 {
                // u + soft K((1 + lag) u^p - lag was) = u0, by Newton from
                // the last compression
                u = if u > 0.0 { u.min(u0) } else { 0.5 * u0 };
                for _ in 0..12 {
                    let up1 = u.powf(p - 1.0);
                    let raw = k * ((1.0 + lag) * up1 * u - lag * felt_was);
                    let (fr, df) = if raw > 0.0 { (raw, k * (1.0 + lag) * p * up1) } else { (0.0, 0.0) };
                    let e = u + soft * fr - u0;
                    let nu = (u - e / (1.0 + soft * df)).clamp(0.05 * u, u0);
                    let done = (nu - u).abs() < 1e-9 * u0 + 1e-14;
                    u = nu;
                    f = fr;
                    if done {
                        break;
                    }
                }
                felt_was = u.powf(p);
            } else {
                u = 0.0;
                felt_was = 0.0;
            }
            if f > 0.0 {
                for a in 0..m {
                    let [zr, zi] = &mut st[a];
                    let [_, _, _, gr, gi] = &step[a];
                    for q in 0..Q {
                        zr[q] += f * gr[q];
                        zi[q] += f * gi[q];
                    }
                }
                peak = peak.max(f);
                first = first.min(t);
                last = t;
                apart = 0;
            } else {
                apart += 1;
            }
            y += v * dt - 0.5 * f * dt * dt / sc.mass;
            v -= f * dt / sc.mass;
            anvil.f[t] = f;
            // on its way back and clear of the string for a millisecond
            if first != usize::MAX && v < 0.0 && apart as f64 * dt > 1.2e-3 {
                end = t + 1;
                break;
            }
        }
        if first != usize::MAX {
            self.last = Blow { peak, contact: (last - first + 1) as f64 * dt };
        }
        // to the sample rate, onto whatever force is still coming
        let have = self.blow_end.saturating_sub(self.blow_at);
        self.blow.copy_within(self.blow_at..self.blow_at + have, 0);
        self.blow[have..].fill(0.0);
        self.blow_at = 0;
        let taps = anvil.fir.len();
        let cnt = ((end + taps) / os + 1).min(self.blow.len() - offset);
        for i in 0..cnt {
            let c = i * os;
            let mut s = 0.0;
            for (j, h) in anvil.fir.iter().enumerate() {
                if c >= j && c - j < end {
                    s += h * anvil.f[c - j];
                }
            }
            self.blow[offset + i] += s as f32;
        }
        self.blow_end = have.max(offset + cnt).div_ceil(BLOCK) * BLOCK;
        self.blow_end = self.blow_end.min(self.blow.len() / BLOCK * BLOCK);
        self.sounding = true;
    }

    /// Bridge force of the struck strings over the next block, in `own`.
    pub fn render(&mut self, damper: f32) {
        self.own = [0.0; BLOCK];
        let dt = 1.0 / self.sr as f32;
        let bend = if self.bend[0] == 0.0 { 0.0 } else { (self.bend[0] / 12.0).exp2() - 1.0 };
        if self.blow_at < self.blow_end {
            let x: [f32; BLOCK] = self.blow[self.blow_at..self.blow_at + BLOCK].try_into().unwrap();
            self.blow_at += BLOCK;
            self.bank.run(Some(&x), damper, bend, dt, &mut self.own);
        } else {
            self.bank.run(None, damper, bend, dt, &mut self.own);
        }
        let mut humming = false;
        if self.long_on {
            let mut add = [0.0f32; BLOCK];
            for m in self.long.iter_mut() {
                let [wr, wi, mut zr, mut zi, g] = *m;
                for (a, &o) in add.iter_mut().zip(&self.own) {
                    let r = zr;
                    zr = fma(r, wr, -zi * wi) + g * o * o;
                    zi = fma(r, wi, zi * wr);
                    *a += zi;
                }
                humming |= zr.abs() + zi.abs() > HUSH as f32;
                m[2] = zr;
                m[3] = zi;
            }
            for (o, a) in self.own.iter_mut().zip(&add) {
                *o += a;
            }
        }
        self.sounding = self.blow_at < self.blow_end || self.bank.any_live() || humming;
        if !self.sounding {
            self.long.iter_mut().for_each(|m| (m[2], m[3]) = (0.0, 0.0));
        }
    }

    /// The strings answering the bridge: `x` is the force others put on it.
    pub fn answer(&mut self, x: Option<&[f32; BLOCK]>, damper: f32, out: &mut [f32; BLOCK]) {
        let bend = if self.bend[0] == 0.0 { 0.0 } else { (self.bend[0] / 12.0).exp2() - 1.0 };
        self.symp.run(x, damper, bend, 1.0 / self.sr as f32, out);
    }

    pub fn answering(&self) -> bool {
        self.symp.any_live()
    }

    pub fn modes_live(&self) -> usize {
        self.bank.modes_live() + self.symp.modes_live()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However many lanes go through the block together, and whatever the
    /// processor has, every mode and every sum is what one mode after the
    /// other gives, to the last bit.
    #[test]
    fn modes_turn_the_same_in_any_company() {
        let mut rng = Rng::new(11);
        let mut some = |size: f32| -> [f32; G] { std::array::from_fn(|_| size * rng.bipolar()) };
        let (z, w, g) = ((some(1.0), some(1.0)), (some(0.7), some(0.7)), (some(0.1), some(0.1)));
        let force = [some(3.0), some(3.0)].concat();
        let start: Sums = std::array::from_fn(|_| some(2.0)[..L].try_into().unwrap());
        for x in [None, Some((<&[f32; BLOCK]>::try_from(&force[..]).unwrap(), &g))] {
            let (mut z1, mut acc1) = (z, start);
            for q in 0..G {
                for t in 0..BLOCK {
                    let (r, i) = (z1.0[q], z1.1[q]);
                    acc1[t][q % L] += r;
                    z1.0[q] = fma(r, w.0[q], -(i * w.1[q]));
                    z1.1[q] = fma(r, w.1[q], i * w.0[q]);
                    if let Some((x, g)) = x {
                        z1.0[q] = fma(x[t], g.0[q], z1.0[q]);
                        z1.1[q] = fma(x[t], g.1[q], z1.1[q]);
                    }
                }
            }
            let bits = |z: &Pair, acc: &Sums| -> Vec<u32> {
                z.0.iter().chain(&z.1).chain(acc.iter().flatten()).map(|v| v.to_bits()).collect()
            };
            let one_by_one = bits(&z1, &acc1);
            type Turn = fn(&mut Pair, (&[f32; G], &[f32; G]), Option<(&[f32; BLOCK], &Pair)>, &mut Sums);
            let ways: [(&str, Turn); 3] = [("this machine's", turn), ("plain", turn_by::<W>), ("widest", turn_by::<L>)];
            for (name, turn) in ways {
                let (mut z2, mut acc2) = (z, start);
                turn(&mut z2, (&w.0, &w.1), x, &mut acc2);
                assert!(bits(&z2, &acc2) == one_by_one, "{name}, driven: {}", x.is_some());
            }
        }
    }

    /// The modes of a family reproduce the coupled equations they came from:
    /// a blow on three strings, integrated step by step, against the sum.
    #[test]
    fn family_modes_solve_the_coupled_strings() {
        let d = [C(-0.2, 0.4), C(-0.21, -0.3), C(-0.19, 0.02), C(-0.1, 0.6)];
        let b = [1.0, 1.0, 1.0, 0.2];
        let s = C(1.1, 0.35);
        let h = [0.33, 0.35, 0.32, 0.1];
        let (l, v) = family(&d, &b, s, 4);
        let mut a: Vec<C> = h.iter().map(|x| C(*x, 0.0)).collect();
        let dt = 1e-5;
        let force = |a: &[C]| (0..4).fold(C(0.0, 0.0), |t, j| t + a[j].scale(b[j]));
        for step in 0..=200_000 {
            if step % 50_000 == 0 {
                let t = step as f64 * dt;
                let mut sum = C(0.0, 0.0);
                for k in 0..4 {
                    let mut vv = C(0.0, 0.0);
                    let mut vh = C(0.0, 0.0);
                    let mut vb = C(0.0, 0.0);
                    for j in 0..4 {
                        vv = vv + v[k][j] * v[k][j];
                        vh = vh + v[k][j].scale(h[j]);
                        vb = vb + v[k][j].scale(b[j]);
                    }
                    sum = sum + vb * vh / vv * l[k].scale(t).exp();
                }
                assert!((sum - force(&a)).abs() < 1e-4, "t {t}: {sum:?} {:?}", force(&a));
            }
            let push = s * force(&a);
            for j in 0..4 {
                a[j] = a[j] + (d[j] * a[j] - push.scale(b[j])).scale(dt);
            }
        }
    }
}

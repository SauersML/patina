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
// The hammer (hammer.rs) is solved against the moving string and its force
// played into the bank; from then on the note is nothing but decaying modes:
// one complex rotation each per sample.
//
// Longitudinal waves. A string that swings wide is stretched twice a cycle;
// the stretch travels as a sound wave along the wire and rings its own
// resonances (the "phantom" partials at sums of the ordinary ones). Low
// strings feed the square of their bridge force to a few such resonances.

use super::board::{tilt_db, Board, BLOCK};
use super::scale::{ratio, KeyScale, Preset, LAST_DAMPER};
use crate::hammer::{self, Anvil, Blow, BLOW_S};
use crate::rng::{self, Rng};
use std::f64::consts::PI;

/// Modes worked abreast.
pub const G: usize = 32;
/// Lanes summed abreast.
const L: usize = 16;
/// Oscillators per partial, at most: three strings and their sway.
const FAM: usize = 4;
/// Partials of the sympathetic bank per group of G.
const SYMP_PER_GROUP: usize = G / 2;
/// Bridge force below which a mode is let go, N (a loud note is tens of N),
/// before the board's own weakness at that frequency is counted.
const HUSH: f64 = 2.5e-5;
/// Longitudinal resonances.
const LONG: usize = 8;
/// Partials a key sounds, and partials its hammer meets, at most.
const PARTIALS: usize = 128;
const MET: usize = 224;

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

/// `L` numbers worked at once. Written out by hand because this one loop is
/// the cost of the whole instrument and the compiler, left to find the lanes
/// itself, shuffles half of them (7x slower, measured). A 512-bit register
/// where the build allows it, else a plain array every target can vectorize.
#[cfg(all(target_arch = "x86_64", target_feature = "avx512f"))]
mod lanes {
    use super::L;
    use std::arch::x86_64::*;
    #[derive(Clone, Copy)]
    pub struct V(__m512);
    impl V {
        #[inline(always)]
        pub fn load(a: &[f32]) -> V {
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
        pub fn all(x: f32) -> V {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_set1_ps(x) })
        }
        #[inline(always)]
        pub fn add(self, o: V) -> V {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_add_ps(self.0, o.0) })
        }
        #[inline(always)]
        pub fn mul(self, o: V) -> V {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_mul_ps(self.0, o.0) })
        }
        /// self * b + c
        #[inline(always)]
        pub fn mul_add(self, b: V, c: V) -> V {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_fmadd_ps(self.0, b.0, c.0) })
        }
        /// self * b - c
        #[inline(always)]
        pub fn mul_sub(self, b: V, c: V) -> V {
            // SAFETY: avx512f is on
            V(unsafe { _mm512_fmsub_ps(self.0, b.0, c.0) })
        }
    }
}
#[cfg(not(all(target_arch = "x86_64", target_feature = "avx512f")))]
mod lanes {
    use super::{fma, L};
    #[derive(Clone, Copy)]
    #[repr(align(32))]
    pub struct V([f32; L]);
    impl V {
        #[inline(always)]
        fn of(f: impl Fn(usize) -> f32) -> V {
            let mut v = [0.0; L];
            for (q, v) in v.iter_mut().enumerate() {
                *v = f(q);
            }
            V(v)
        }
        #[inline(always)]
        pub fn load(a: &[f32]) -> V {
            V(a.try_into().unwrap())
        }
        #[inline(always)]
        pub fn store(self, a: &mut [f32]) {
            a.copy_from_slice(&self.0);
        }
        #[inline(always)]
        pub fn all(x: f32) -> V {
            V([x; L])
        }
        #[inline(always)]
        pub fn add(self, o: V) -> V {
            V::of(|q| self.0[q] + o.0[q])
        }
        #[inline(always)]
        pub fn mul(self, o: V) -> V {
            V::of(|q| self.0[q] * o.0[q])
        }
        /// self * b + c
        #[inline(always)]
        pub fn mul_add(self, b: V, c: V) -> V {
            V::of(|q| fma(self.0[q], b.0[q], c.0[q]))
        }
        /// self * b - c
        #[inline(always)]
        pub fn mul_sub(self, b: V, c: V) -> V {
            V::of(|q| fma(self.0[q], b.0[q], -c.0[q]))
        }
    }
}
use lanes::V;

type Pair = ([f32; G], [f32; G]);
type Sums = [[f32; L]; BLOCK];

/// Two rows of `L` modes through a block at once, or one after the other? A
/// mode's next step waits for its last one, and a second row can use the wait,
/// but its numbers may no longer fit the registers. Timed: an M1 is quicker
/// with two (as is AVX2, below), an ARM server and plain SSE with one.
const TWO: bool = cfg!(all(target_vendor = "apple", target_arch = "aarch64"));

/// `G` modes turned through a block and summed into `acc`; with a force
/// `x`, driven by it through their gains `g`. The same bits on every path.
/// (Never inlined: only a function's arguments are known not to overlap, and
/// its registers are its own.)
#[inline(never)]
fn turn(z: &mut Pair, w: (&[f32; G], &[f32; G]), x: Option<(&[f32; BLOCK], &Pair)>, acc: &mut Sums) {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // SAFETY: the feature is there
        return unsafe { turn_avx2(z, w, x, acc) };
    }
    turn_by::<TWO>(z, w, x, acc)
}

/// (without the fused multiply-add most of these machines have as well: it
/// would round differently)
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn turn_avx2(z: &mut Pair, w: (&[f32; G], &[f32; G]), x: Option<(&[f32; BLOCK], &Pair)>, acc: &mut Sums) {
    turn_by::<true>(z, w, x, acc)
}

/// Each of the sums in `acc` gets its modes in the same order either way, so
/// `TWO` changes no bit.
#[inline(always)]
fn turn_by<const TWO: bool>(z: &mut Pair, w: (&[f32; G], &[f32; G]), x: Option<(&[f32; BLOCK], &Pair)>, acc: &mut Sums) {
    let g = x.map(|(_, g)| g);
    for at in (0..G).step_by(if TWO { 2 * L } else { L }) {
        let mut one = Row::of(z, w, g, at);
        let mut two = if TWO { Some(Row::of(z, w, g, at + L)) } else { None };
        match x {
            None => {
                for a in acc.iter_mut() {
                    one.step(a, None);
                    if let Some(two) = &mut two {
                        two.step(a, None);
                    }
                }
            }
            Some((x, _)) => {
                for (a, &x) in acc.iter_mut().zip(x) {
                    let x = Some(V::all(x));
                    one.step(a, x);
                    if let Some(two) = &mut two {
                        two.step(a, x);
                    }
                }
            }
        }
        one.put_back(z);
        if let Some(two) = two {
            two.put_back(z);
        }
    }
}

/// `L` modes on their way through a block, from number `at` on: where they
/// stand, what turns them and what a force adds.
struct Row {
    at: usize,
    r: V,
    i: V,
    wr: V,
    wi: V,
    gr: V,
    gi: V,
}

impl Row {
    #[inline(always)]
    fn of(z: &Pair, w: (&[f32; G], &[f32; G]), g: Option<&Pair>, at: usize) -> Self {
        let part = |a: &[f32; G]| V::load(&a[at..at + L]);
        let (gr, gi) = match g {
            Some(g) => (part(&g.0), part(&g.1)),
            None => (V::all(0.0), V::all(0.0)),
        };
        Row { at, r: part(&z.0), i: part(&z.1), wr: part(w.0), wi: part(w.1), gr, gi }
    }

    /// One sample: into the sums as they stand, then a step on.
    #[inline(always)]
    fn step(&mut self, sums: &mut [f32; L], x: Option<V>) {
        V::load(sums).add(self.r).store(sums);
        let r = self.r.mul_sub(self.wr, self.i.mul(self.wi));
        let i = self.r.mul_add(self.wi, self.i.mul(self.wr));
        (self.r, self.i) = match x {
            Some(x) => (x.mul_add(self.gr, r), x.mul_add(self.gi, i)),
            None => (r, i),
        };
    }

    #[inline(always)]
    fn put_back(self, z: &mut Pair) {
        self.r.store(&mut z.0[self.at..self.at + L]);
        self.i.store(&mut z.1[self.at..self.at + L]);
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

/// `n` of them, the ones there kept, in room for `most`, as many as there can
/// ever be: another tuning may bring more, and it may be the audio thread
/// that asks.
fn fit<T: Clone>(v: &mut Vec<T>, n: usize, most: usize, new: T) {
    if v.capacity() < most {
        v.reserve_exact(most - v.len());
    }
    v.resize(n, new);
}

impl Bank {
    /// Over these modes, of at most `most`.
    fn build<'a>(&mut self, modes: impl ExactSizeIterator<Item = &'a ModeSpec>, most: usize) {
        let (n, most) = (modes.len().div_ceil(G), most.div_ceil(G));
        let zero = ([0.0f32; G], [0.0f32; G]);
        // a bank rebuilt while it rings keeps ringing (place by place: if
        // its modes changed theirs, `stand` puts them right)
        fit(&mut self.z, n, most, zero);
        fit(&mut self.live, n, most, false);
        for v in [&mut self.w, &mut self.g] {
            v.clear();
            fit(v, n, most, zero);
        }
        for v in [&mut self.damp, &mut self.turn, &mut self.keep] {
            v.clear();
            fit(v, n, most, [0.0; G]);
        }
        for (i, m) in modes.enumerate() {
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

    /// Where mode `i` is in its turn.
    fn at(&self, i: usize) -> (f32, f32) {
        let z = &self.z[i / G];
        (z.0[i % G], z.1[i % G])
    }

    /// Stand every mode where `at` says, and wake the groups that ring.
    fn stand(&mut self, at: impl Iterator<Item = (f32, f32)>) {
        self.z.fill(([0.0; G], [0.0; G]));
        for (i, (re, im)) in at.enumerate() {
            self.z[i / G].0[i % G] = re;
            self.z[i / G].1[i % G] = im;
        }
        for (live, z) in self.live.iter_mut().zip(&self.z) {
            *live = z.0.iter().chain(&z.1).any(|v| *v != 0.0);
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

/// Una corda: how squarely the hammer meets each string, the first of them
/// missed, and how many it meets in all.
fn una_corda(corda: f64, strings: usize) -> ([f64; FAM], f64) {
    let mut each = [0.0f64; FAM];
    let mut all = 0.0;
    for (j, s) in each.iter_mut().enumerate().take(strings) {
        *s = if j == 0 && strings > 1 { 1.0 - corda } else { 1.0 };
        all += *s;
    }
    (each, all)
}

/// Mass of a mode of one string with its first partial at `hz`, kg: from the
/// ideal string's fundamental and the wire's density.
fn mode_mass(sc: &KeyScale, hz: f64) -> f64 {
    let f0 = hz / (1.0 + sc.b).sqrt();
    let mu = sc.tension / (2.0 * sc.len * f0).powi(2);
    0.5 * mu * sc.len
}

/// Room to work a key out in, so that a key retuned while it plays needs no
/// memory of its own.
pub struct Desk {
    /// where it goes in the bank (its group, partial and member), the mode,
    /// and what `Key::back` keeps of it
    modes: Vec<([usize; 3], ModeSpec, C)>,
    symp: Vec<ModeSpec>,
    /// the partials as the hammer meets them
    met: Vec<hammer::Mode>,
    /// where each oscillator of a ringing key was, by its number (`Key::back`)
    rang: Vec<(f32, f32)>,
}

impl Default for Desk {
    fn default() -> Self {
        Desk {
            modes: Vec::with_capacity(PARTIALS * FAM),
            symp: Vec::with_capacity(4 * G),
            met: Vec::with_capacity(MET),
            rang: vec![(0.0, 0.0); PARTIALS * FAM],
        }
    }
}

pub struct Key {
    pub midi: usize,
    pub scale: KeyScale,
    pub setup: Setup,
    preset: Preset,
    sr: f64,
    bank: Bank,
    symp: Bank,
    /// per mode of `bank`: which oscillator it is (`FAM` numbers for each
    /// partial, one for each member), and the string displacement at rest in
    /// the hammer's way per unit of bridge force
    back: Vec<(usize, C)>,
    /// each partial it sounds: its frequency, and how the board gives there
    give: Vec<(f64, C)>,
    /// partial 1 when `give` was worked out, and that and una corda when the
    /// hammer was last aimed (see `build`)
    leant: f64,
    aimed: (f64, f64),
    pub blow: Blow,
    /// what an earlier blow still had to give when this one began, N
    owed: Vec<f32>,
    owed_at: usize,
    owed_end: usize,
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
    #[allow(clippy::too_many_arguments)]
    pub fn new(midi: usize, scale: KeyScale, setup: Setup, preset: Preset, board: &Board, anvil: &Anvil, desk: &mut Desk, sr: f64) -> Self {
        let mut k = Key {
            midi,
            scale,
            setup,
            preset,
            sr,
            bank: Bank::default(),
            symp: Bank::default(),
            back: Vec::new(),
            give: Vec::with_capacity(PARTIALS),
            leant: f64::NAN,
            aimed: (f64::NAN, f64::NAN),
            blow: Blow::with_room(MET),
            owed: vec![0.0; (BLOW_S * sr) as usize + 4 * BLOCK],
            owed_at: 0,
            owed_end: 0,
            long: [[0.0; 5]; LONG],
            long_on: false,
            damper: 0.0,
            down: false,
            bend: [0.0; 3],
            own: [0.0; BLOCK],
            sounding: false,
        };
        k.build(setup, board, anvil, desk);
        k
    }

    pub fn has_damper(&self) -> bool {
        self.midi <= LAST_DAMPER
    }

    /// Ask the board how it gives under each partial, partial 1 being `hz`.
    fn lean(&mut self, hz: f64, board: &Board) {
        let (sc, top) = (self.scale, (0.45 * self.sr).min(16_000.0));
        let partials = (1..=PARTIALS).map(|n| hz * ratio(n as f64, sc.b)).take_while(|f| *f <= top);
        self.give.clear();
        self.give.extend(partials.map(|f| {
            let (re, im) = board.admittance(sc.bridge, f);
            (f, C(re, im))
        }));
    }

    /// Aim the hammer at the strings as it sees them: those it hits as one,
    /// partials far past hearing, and what lies beyond as plain give.
    fn aim(&mut self, hz: f64, corda: f64, anvil: &Anvil, met: &mut Vec<hammer::Mode>) {
        let sc = self.scale;
        let mass = una_corda(corda, sc.strings).1 * mode_mass(&sc, hz);
        let mut rest = 0.0;
        met.clear();
        for n in 1..=1500usize {
            let nf = n as f64;
            let f = hz * ratio(nf, sc.b);
            let w = 2.0 * PI * f;
            let half = 0.5 * nf * PI * sc.width / sc.len;
            let shape = (nf * PI * sc.strike).sin() * if half > 1e-3 { half.sin() / half } else { 1.0 };
            if met.len() < MET && f < 0.4 * anvil.rate() {
                let khz = f / 1000.0;
                let loss = sc.loss[0] + sc.loss[1] * khz + sc.loss[2] * khz * khz;
                met.push(hammer::Mode { w, shape, loss: loss.min(4000.0), mass });
            } else {
                rest += shape * shape / (mass * w * w);
            }
        }
        self.blow.aim(anvil, met, rest);
    }

    pub fn build(&mut self, setup: Setup, board: &Board, anvil: &Anvil, desk: &mut Desk) {
        self.part(anvil);
        self.setup = setup;
        // What outlives a rebuild: the board's answers, a long sum for every
        // partial, and the hammer's aim. A knob on the unison or the ringing time
        // moves neither. This is the one place that says what does, and
        // `lean` and `aim` are handed only that: if one of them comes to need
        // more of the setup, it belongs in the comparison too.
        if self.leant != setup.hz {
            self.leant = setup.hz;
            self.lean(setup.hz, board);
        }
        if self.aimed != (setup.hz, setup.corda) {
            self.aimed = (setup.hz, setup.corda);
            self.aim(setup.hz, setup.corda, anvil, &mut desk.met);
        }
        let (sc, sr) = (self.scale, self.sr);
        let dt = 1.0 / sr;
        let n_str = sc.strings;
        let m_mode = mode_mass(&sc, setup.hz);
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
        let (struck, hit) = una_corda(setup.corda, n_str);
        let Desk { modes, symp, rang, .. } = desk;
        modes.clear();
        symp.clear();
        let groups = match self.midi {
            0..=40 => 3,
            41..=52 => 2,
            _ => 1,
        };
        let symp_n = groups * SYMP_PER_GROUP;
        for (n, &(f, y)) in (1usize..).zip(&self.give) {
            let nf = n as f64;
            let w = 2.0 * PI * f;
            let khz = f / 1000.0;
            let s = y.scale(sc.tension / sc.len / setup.decay);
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
                // members of a kind together: the fast ones leave as a group
                let sigma = -pole.abs().ln() * sr;
                let group = ((n - 1) / (G / 2)) * 100 + (sigma.log2() * 2.0).clamp(-40.0, 40.0) as usize;
                modes.push((
                    [group, n, k],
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
        modes.sort_unstable_by_key(|m| m.0);
        // Modes stand in the bank by how fast they die, so another setup may
        // have moved them. A key that still rings takes each one's state to
        // its new place.
        let ringing = self.bank.any_live();
        if ringing {
            rang.fill((0.0, 0.0));
            for (i, b) in self.back.iter().enumerate() {
                rang[b.0] = self.bank.at(i);
            }
        }
        self.back.clear();
        fit(&mut self.back, modes.len(), PARTIALS * fam, (0, C(0.0, 0.0)));
        for (b, m) in self.back.iter_mut().zip(modes.iter()) {
            let [_, partial, member] = m.0;
            *b = ((partial - 1) * FAM + member, m.2);
        }
        self.bank.build(modes.iter().map(|m| &m.1), PARTIALS * fam);
        if ringing {
            self.bank.stand(self.back.iter().map(|b| rang[b.0]));
        }
        self.symp.build(symp.iter(), 2 * symp_n);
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
        self.part(anvil);
        let sc = self.scale;
        let n = self.blow.modes;
        let [cr, ci] = &mut anvil.start;
        cr.fill(0.0);
        ci.fill(0.0);
        // where the strings are when it lands: they may still be ringing
        if self.bank.any_live() {
            for (i, &(who, b)) in self.back.iter().enumerate() {
                let (a, q, p) = (i / G, i % G, who / FAM);
                if !self.bank.live[a] || p >= n {
                    continue;
                }
                let mut z = C(self.bank.z[a].0[q] as f64, self.bank.z[a].1[q] as f64);
                let w = C(self.bank.w[a].0[q] as f64, self.bank.w[a].1[q] as f64);
                let ang = w.1.atan2(w.0) * offset as f64;
                let e = w.abs().powi(offset as i32);
                z = z * C(e * ang.cos(), e * ang.sin()) * b;
                cr[p] += z.0;
                ci[p] += z.1;
            }
        }
        let head = hammer::Head { mass: sc.mass, k: sc.k * hard, p: sc.p, relax: sc.relax };
        self.blow.land(anvil, head, speed, offset);
        self.sounding = true;
    }

    /// Work a blow still in flight out to its end, onto whatever an earlier
    /// one is owed: the hammer is wanted again.
    fn part(&mut self, anvil: &Anvil) {
        if !self.blow.on() {
            return;
        }
        let have = self.owed_end - self.owed_at;
        self.owed.copy_within(self.owed_at..self.owed_end, 0);
        self.owed[have..].fill(0.0);
        self.owed_at = 0;
        self.owed_end = have.max(self.blow.push(anvil, &mut self.owed)).next_multiple_of(BLOCK);
    }

    /// Bridge force of the struck strings over the next block, in `own`.
    pub fn render(&mut self, damper: f32, anvil: &Anvil) {
        self.own = [0.0; BLOCK];
        let dt = 1.0 / self.sr as f32;
        let bend = if self.bend[0] == 0.0 { 0.0 } else { (self.bend[0] / 12.0).exp2() - 1.0 };
        if self.struck() {
            let mut x = [0.0f32; BLOCK];
            if self.owed_at < self.owed_end {
                x.copy_from_slice(&self.owed[self.owed_at..self.owed_at + BLOCK]);
                self.owed_at += BLOCK;
            }
            self.blow.push(anvil, &mut x);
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
        self.sounding = self.struck() || self.bank.any_live() || humming;
        if !self.sounding {
            self.long.iter_mut().for_each(|m| (m[2], m[3]) = (0.0, 0.0));
        }
    }

    /// Whether a hammer's force is still to come.
    fn struck(&self) -> bool {
        self.owed_at < self.owed_end || self.blow.on()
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

    /// Every number a build leaves behind, as bits.
    #[cfg(test)]
    pub fn built(&self) -> Vec<u64> {
        let mut all = self.blow.aimed();
        for bank in [&self.bank, &self.symp] {
            all.push(bank.w.len() as u64);
            for (i, (w, g)) in bank.w.iter().zip(&bank.g).enumerate() {
                for v in [&w.0, &w.1, &g.0, &g.1, &bank.damp[i], &bank.turn[i], &bank.keep[i]] {
                    all.extend(v.iter().map(|x| x.to_bits() as u64));
                }
            }
        }
        for (p, c) in &self.back {
            all.extend([*p as u64, c.0.to_bits(), c.1.to_bits()]);
        }
        for q in &self.long {
            all.extend([q[0], q[1], q[4]].map(|x| x.to_bits() as u64));
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano::scale::key_scale;

    /// A knob turned under a ringing key moves its modes about in the bank,
    /// and every one of them goes on from where it was.
    #[test]
    fn a_ringing_key_keeps_its_partials_through_a_rebuild() {
        let (sr, preset) = (48000.0, Preset::Grand);
        let board = Board::new(preset, 18_000.0);
        let (mut anvil, mut desk) = (Anvil::new(sr), Desk::default());
        let was = Setup { hz: 130.8, detune: 1.0, decay: 1.0, corda: 0.0 };
        for now in [Setup { decay: 1.4, ..was }, Setup { detune: 3.0, ..was }, Setup { hz: 131.5, ..was }] {
            let mut k = Key::new(48, key_scale(48, preset), was, preset, &board, &anvil, &mut desk, sr);
            k.strike(0, 3.0, 1.0, &mut anvil);
            for _ in 0..200 {
                k.render(0.0, &anvil);
            }
            let states = |k: &Key| {
                let mut all: Vec<_> = k.back.iter().enumerate().map(|(i, b)| (b.0, i, k.bank.at(i))).collect();
                all.sort_by_key(|m| m.0);
                all
            };
            let before = states(&k);
            k.build(now, &board, &anvil, &mut desk);
            let after = states(&k);
            let (mut moved, mut ringing) = (0, 0);
            for (b, a) in before.iter().zip(&after) {
                assert_eq!((b.0, b.2), (a.0, a.2), "{now:?}: oscillator {} lost its place", b.0);
                moved += (b.1 != a.1) as usize;
                ringing += (b.2 != (0.0, 0.0)) as usize;
            }
            assert!(moved > 0 && ringing > 50, "{now:?} must move ringing modes: {moved} moved, {ringing} ring");
        }
    }

    /// However many rows go through the block together, and whatever the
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
            let ways: [(&str, Turn); 3] = [("this machine's", turn), ("one row", turn_by::<false>), ("two rows", turn_by::<true>)];
            for (name, turn) in ways {
                let (mut z2, mut acc2) = (z, start);
                turn(&mut z2, (&w.0, &w.1), x, &mut acc2);
                assert!(bits(&z2, &acc2) == one_by_one, "{name}, driven: {}", x.is_some());
            }
        }
    }

    /// `N` samples side by side, each adding its lanes in the order `run` does.
    #[inline(always)]
    fn across<const N: usize>(acc: &Sums, out: &mut [f32; BLOCK]) {
        for (o, a) in out.chunks_exact_mut(N).zip(acc.chunks_exact(N)) {
            let mut two = [[0.0f32; N]; L / 2];
            for (q, two) in two.iter_mut().enumerate() {
                for (two, a) in two.iter_mut().zip(a) {
                    *two = a[q] + a[q + L / 2];
                }
            }
            let mut s = [0.0f32; N];
            for two in &two {
                for (s, v) in s.iter_mut().zip(two) {
                    *s += v;
                }
            }
            for (o, s) in o.iter_mut().zip(&s) {
                *o += s;
            }
        }
    }

    #[inline(always)]
    fn as_now(acc: &Sums, out: &mut [f32; BLOCK]) {
        for (o, a) in out.iter_mut().zip(acc) {
            let mut s = 0.0;
            for q in 0..L / 2 {
                s += a[q] + a[q + L / 2];
            }
            *o += s;
        }
    }

    /// Halves onto halves: fewest steps, other bits.
    #[inline(always)]
    fn folded(acc: &Sums, out: &mut [f32; BLOCK]) {
        for (o, a) in out.iter_mut().zip(acc) {
            let e: [f32; 8] = std::array::from_fn(|q| a[q] + a[q + 8]);
            let f: [f32; 4] = std::array::from_fn(|q| e[q] + e[q + 4]);
            *o += (f[0] + f[2]) + (f[1] + f[3]);
        }
    }

    macro_rules! sums {
        ($($name:ident, $wide:ident: $f:expr;)*) => {$(
            #[inline(never)]
            fn $name(acc: &Sums, out: &mut [f32; BLOCK]) { $f(acc, out) }
            #[cfg(target_arch = "x86_64")]
            #[target_feature(enable = "avx2")]
            #[inline(never)]
            fn $wide(acc: &Sums, out: &mut [f32; BLOCK]) { $f(acc, out) }
        )*};
    }
    sums! {
        now_1, now_2: as_now;
        four_1, four_2: across::<4>;
        eight_1, eight_2: across::<8>;
        sixteen_1, sixteen_2: across::<16>;
        folded_1, folded_2: folded;
    }

    /// Median ns of one call, told its number in a batch of 50.
    fn clock(mut f: impl FnMut(usize)) -> f64 {
        let mut all: Vec<f64> = (0..801)
            .map(|_| {
                let t = std::time::Instant::now();
                for i in 0..50 {
                    f(i);
                }
                t.elapsed().as_nanos() as f64 / 50.0
            })
            .collect();
        all.sort_by(f64::total_cmp);
        all[400]
    }

    #[test]
    fn where_an_answer_goes() {
        use std::hint::black_box as bb;
        let (sr, preset) = (48000.0, Preset::Grand);
        let board = Board::new(preset, 18_000.0);
        let (anvil, mut desk) = (Anvil::new(sr), Desk::default());
        let mut rng = Rng::new(5);
        let x: [f32; BLOCK] = std::array::from_fn(|_| 0.3 * rng.bipolar());
        let mut keys: Vec<Key> = (21..=108)
            .map(|midi| {
                let hz = 440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0);
                let set = Setup { hz, detune: 1.0, decay: 1.0, corda: 0.0 };
                Key::new(midi, key_scale(midi, preset), set, preset, &board, &anvil, &mut desk, sr)
            })
            .collect();
        let mut out = [0.0f32; BLOCK];
        for _ in 0..300 {
            for k in &mut keys {
                k.answer(Some(&x), 0.0, &mut out);
            }
        }
        let groups: usize = keys.iter().map(|k| k.symp.w.len()).sum();
        println!("{} keys, {groups} groups", keys.len());
        for round in 1..=2 {
            println!("round {round}, ns");
            for (name, x) in [("driven", Some(&x)), ("ringing on", None)] {
                for midi in [30usize, 46, 70] {
                    let k = &mut keys[midi - 21];
                    let n = k.symp.w.len();
                    // set back at the start of every batch, or what rings on
                    // would be gone before the clock has finished
                    let start = k.symp.z.clone();
                    let whole = clock(|at| {
                        if at == 0 {
                            k.symp.z.copy_from_slice(&start);
                            k.symp.live.fill(true);
                        }
                        k.answer(bb(x), 0.0, bb(&mut out))
                    });
                    let mut acc = [[0.0f32; L]; BLOCK];
                    let loops = clock(|at| {
                        if at == 0 {
                            k.symp.z.copy_from_slice(&start);
                            acc = [[0.0; L]; BLOCK];
                        }
                        for i in 0..n {
                            let (w, g) = (&k.symp.w[i], &k.symp.g[i]);
                            turn(&mut k.symp.z[i], (&w.0, &w.1), bb(x).map(|x| (x, g)), &mut acc);
                        }
                    });
                    k.symp.z.copy_from_slice(&start);
                    k.symp.live.fill(true);
                    println!("  {name:<10} key {midi}, {n} groups: answer {whole:6.0}, its loops {loops:6.0}, the rest {:6.0}", whole - loops);
                }
            }
            let mut acc: Sums = std::array::from_fn(|_| std::array::from_fn(|_| rng.bipolar()));
            println!("  zeroing the sums {:.0}", clock(|_| *bb(&mut acc) = [[0.0; L]; BLOCK]));
            acc = std::array::from_fn(|_| std::array::from_fn(|_| rng.bipolar()));
            let mut bus = [[0.0f32; BLOCK]; 2];
            println!(
                "  two buses {:.0}",
                clock(|_| {
                    let (t, bus, out) = (bb(0.3f32), bb(&mut bus), bb(&out));
                    for i in 0..BLOCK {
                        bus[0][i] += out[i] * (1.0 - t);
                        bus[1][i] += out[i] * t;
                    }
                })
            );
            type Sum = fn(&Sums, &mut [f32; BLOCK]);
            let ways: [(&str, Sum); 5] = [("as now", now_1), ("4 samples", four_1), ("8 samples", eight_1), ("16 samples", sixteen_1), ("folded", folded_1)];
            let mut first = [0.0f32; BLOCK];
            now_1(&acc, &mut first);
            for (name, f) in ways {
                let mut o = [0.0f32; BLOCK];
                f(&acc, &mut o);
                let same = o.map(f32::to_bits) == first.map(f32::to_bits);
                println!("  sum {name:<10} {:4.0}  {}", clock(|_| f(bb(&acc), bb(&mut o))), if same { "same bits" } else { "other bits" });
            }
            #[cfg(target_arch = "x86_64")]
            if std::is_x86_feature_detected!("avx2") {
                macro_rules! wide {
                    ($($name:literal $f:ident)*) => {$({
                        let mut o = [0.0f32; BLOCK];
                        // SAFETY: the feature is there
                        unsafe { $f(&acc, &mut o) };
                        let same = o.map(f32::to_bits) == first.map(f32::to_bits);
                        let ns = clock(|_| unsafe { $f(bb(&acc), bb(&mut o)) });
                        println!("  AVX2 sum {:<10} {ns:4.0}  {}", $name, if same { "same bits" } else { "other bits" });
                    })*};
                }
                wide!("as now" now_2 "4 samples" four_2 "8 samples" eight_2 "16 samples" sixteen_2 "folded" folded_2);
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

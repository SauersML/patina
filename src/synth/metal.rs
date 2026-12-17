// `metal(pitch, lock)`: struck metal that falls into step with the key.
//
// About 230 tones, as thick as a big cymbal's and no key's overtones. Each is
// pulled by the overtone nearest to it. Its phase against that overtone, phi,
// goes the way of any oscillator that hears another one (Adler, "A Study of
// Locking Phenomena in Oscillators", Proc. IRE 34, 1946):
//
//     phi' = D - K sin(phi)
//
// D is how far the tone lies beside the overtone and K how hard it is pulled.
// While K < D the tone keeps its own pitch and beats against the key, the
// slower the harder it is pulled; at K = D the beat stands still. So nothing
// slides up or down into the chord: the rubbing slows down until it is gone.
//
// With e^(i phi) = u / conj(u) this is linear, u' = (iD u + K conj(u)) / 2,
// and a sample's step is exact: no setting of `lock` can run away or drift,
// and a locked tone is in tune for ever.

use super::play::BLOCK;
use crate::rng;
use std::f64::consts::{PI, TAU};

const LANES: usize = 8;
const GROUPS: usize = 30;
const TONES: usize = LANES * GROUPS;

/// The metal: its lowest tone, the least step to the next, how the steps
/// grow (Hz a Hz), and where it ends.
const LOWEST_HZ: f32 = 43.0;
const STEP_HZ: f32 = 26.0;
const STEP: f32 = 0.012;
const TOP_HZ: f32 = 14_000.0;
/// How loud each of its tones is when it is struck: Hz, dB.
const STRUCK: &[(f32, f32)] = &[
    (40.0, 5.0),
    (80.0, 5.0),
    (160.0, -2.0),
    (400.0, -6.0),
    (1000.0, -9.0),
    (2000.0, -11.0),
    (3200.0, -17.0),
    (5000.0, -13.0),
    (9000.0, -9.0),
    (14_000.0, -14.0),
];
/// How loud the key's overtones are once they stand: Hz, dB.
const STANDS: &[(f32, f32)] = &[
    (40.0, 4.5),
    (110.0, 4.5),
    (220.0, 0.0),
    (440.0, -5.0),
    (900.0, -10.0),
    (1800.0, -17.0),
    (3000.0, -28.0),
    (5000.0, -36.0),
    (9000.0, -50.0),
    (14_000.0, -70.0),
];
/// The ear, roughly (BS.1770): Hz, dB.
const EAR: &[(f32, f32)] = &[(20.0, -14.0), (40.0, -6.0), (80.0, -1.5), (200.0, 0.0), (1000.0, 0.7), (2000.0, 3.0), (4000.0, 4.0)];
/// How loud the blow is and how loud what stands, to that ear.
const BLOW: f32 = 5.3;
const CHORD: f32 = 2.8;
/// While only some of the tones stand, they carry the whole chord: up to this
/// much louder than their share.
const LIFT: f32 = 3.0;
/// 1/T60 of the struck metal = a + b f, f in kHz.
const LOSS: [f32; 2] = [0.05, 0.03];
/// The treble arrives after the blow: this late at 8 kHz, s.
const BLOOM_S: f32 = 0.045;
/// Tones that hold one overtone stay this far apart, cents, and go on moving
/// against each other. Those that hold the note itself hardly do, and less so
/// the lower they are: the ground stands still.
const APART: f32 = 2.5;
/// And each drifts in level, never in pitch, by about this much (1 is all of
/// it) and this slowly, s: so the ground isn't an organ's either.
const SWAY: f32 = 0.07;
const SWAY_S: f32 = 1.5;
/// A tone with further to go than this, semitones, stays metal and dies.
const REACH: f32 = 1.2;
const MOVES_HZ: f32 = 1000.0;
/// Metal far below the key is out of its reach even at `lock` 1, and would ring
/// on under the note. It dies away as the lock rises: at 1 in this long, s
/// (T60). A blow at `lock` 1 still has its weight.
const GONE_S: f32 = 1.5;
/// The bass falls into step last, by this much of `lock`.
const ORDER: f32 = 0.6;
/// The pull at `lock` 1: a little more than a tone half way between two
/// overtones needs.
const PULL: f32 = 1.03;

#[derive(Clone, Copy, Default)]
struct Tones {
    /// The overtone it goes to, Hz, and how far beside it it lies, rad/s.
    home: [f32; LANES],
    beside: [f32; LANES],
    /// How loud struck and how loud once it stands.
    struck: [f32; LANES],
    stands: [f32; LANES],
    /// How much of a struck tone stays when it has locked.
    keeps: [f32; LANES],
    /// 0 for the first to lock, 1 for the last.
    last: [f32; LANES],
    /// How far it wanders while it is loose, rad/s.
    wander: [f32; LANES],
    /// Dying away and arriving: what is left after a block, where it is.
    fade: [f32; LANES],
    ring: [f32; LANES],
    late: [f32; LANES],
    wait: [f32; LANES],
    /// 1 for a tone the key can't catch.
    lost: [f32; LANES],
    /// The drift of its level, and what that follows.
    sway: [f32; LANES],
    push: [f32; LANES],
    /// What each ear gets of it, and of it a quarter turn on.
    left: [f32; LANES],
    left_late: [f32; LANES],
    right: [f32; LANES],
    right_late: [f32; LANES],
    // u, the overtone's own circle, and a sample's turn of it
    x: [f32; LANES],
    y: [f32; LANES],
    re: [f32; LANES],
    im: [f32; LANES],
    cos: [f32; LANES],
    sin: [f32; LANES],
    /// Its part in how loud the chord is to the ear.
    heard: [f32; LANES],
    /// How loud it was at the last block's end.
    loud: [f32; LANES],
}

/// What one `metal()` knows of a note.
pub(super) struct Metal {
    tones: [Tones; GROUPS],
    live: usize,
    rate: f64,
    /// The key it was struck with, Hz, and the one it is at.
    struck_hz: f32,
    hz: f32,
    /// How wild it still is from the blow.
    wild: f32,
    calm: f32,
    /// How much louder the tones that stand are for those that don't yet.
    lift: f32,
    rng: u32,
}

impl Metal {
    pub(super) fn new(rate: f64) -> Self {
        Self {
            tones: [Tones::default(); GROUPS],
            live: 0,
            rate,
            struck_hz: 440.0,
            hz: 0.0,
            wild: 0.0,
            calm: (-(BLOCK as f64) / (0.35 * rate)).exp() as f32,
            lift: 1.0,
            rng: 1,
        }
    }

    /// A blow with the key at `hz`. A soft one (`hit` below 1) has less treble.
    fn strike(&mut self, hz: f32, hit: f32, luck: u32) {
        self.rng = rng::seed(luck.wrapping_add(7));
        let rng = &mut self.rng;
        let block_s = BLOCK as f32 / self.rate as f32;
        let reach = 13_000.0 * hit.powf(1.3);
        let end = TOP_HZ.min(0.45 * self.rate as f32);

        // where the metal's tones lie, and whose each will be
        let (mut at, mut whose, mut near) = ([0.0f32; TONES], [0.0f32; TONES], [0.0f32; TONES]);
        let (mut struck, mut stands) = ([0.0f32; TONES], [0.0f32; TONES]);
        let (mut home, mut moves) = ([0.0f32; TONES], [0.0f32; TONES]);
        let (mut count, mut f) = (0, LOWEST_HZ);
        while count < TONES && f < end {
            let k = (f / hz).round().max(1.0);
            moves[count] = (k * hz / MOVES_HZ).min(1.0) * (0.25 * k - 0.1).min(1.0);
            let apart = 0.8 * APART * (rng::bipolar(rng) + rng::bipolar(rng)) * moves[count];
            let blow = rng::range(rng, 0.4, 1.6) * if rng::unipolar(rng) < 0.5 { -1.0 } else { 1.0 };
            let dull = (1.0 + (f / 13_000.0).powi(2)) / (1.0 + (f / reach).powi(2));
            at[count] = f;
            whose[count] = k;
            home[count] = k * hz * (apart / 1200.0).exp2();
            near[count] = 1.0 / (1.0 + (12.0 * (f / home[count]).log2() / REACH).powi(4));
            struck[count] = curve(STRUCK, f) * blow * dull.sqrt();
            stands[count] = near[count] * blow.abs();
            f += STEP_HZ.max(2.75 + STEP * f) * (1.0 + 0.8 * rng::bipolar(rng));
            count += 1;
        }
        // an overtone is as loud whether one tone holds it or twenty; above
        // the second, each keeps something of how it was struck
        let mut from = 0;
        while from < count {
            let to = (from..count).find(|&i| whose[i] != whose[from]).unwrap_or(count);
            let all = stands[from..to].iter().map(|a| a * a).sum::<f32>().sqrt();
            let own = if whose[from] > 2.0 { 2.0 * (rng::bipolar(rng) + rng::bipolar(rng)) } else { 0.0 };
            for i in from..to {
                stands[i] *= curve(STANDS, home[i]) * decibels(own) / all.max(1e-9);
            }
            from = to;
        }
        // every blow and every key as loud to the ear
        for (loud, at, aim) in [(&mut struck, &at, BLOW), (&mut stands, &home, CHORD)] {
            let heard = loud[..count].iter().zip(at).map(|(a, &f)| (a * curve(EAR, f)).powi(2)).sum::<f32>();
            let gain = aim / heard.sqrt().max(1e-9);
            loud[..count].iter_mut().for_each(|a| *a *= gain);
        }

        self.live = count.div_ceil(LANES);
        for (g, m) in self.tones[..self.live].iter_mut().enumerate() {
            *m = Tones::default();
            for l in 0..LANES {
                let i = g * LANES + l;
                if i >= count {
                    m.x[l] = 1.0;
                    m.re[l] = 1.0;
                    continue;
                }
                let f = at[i];
                m.home[l] = home[i];
                m.beside[l] = (TAU * (f as f64 - home[i] as f64)) as f32;
                (m.struck[l], m.stands[l], m.keeps[l]) = (struck[i], stands[i], near[i]);
                m.last[l] = (600.0 / home[i]).log10().clamp(0.0, 1.0);
                // a plate has more tones up there than are made here: a line
                // half as wide as the gap to the next stands for them
                let width = 0.5 * STEP_HZ.max(2.75 + STEP * f);
                m.wander[l] = (3.0 * std::f32::consts::TAU * width / block_s).sqrt();
                m.fade[l] = (-6.91 * (LOSS[0] + LOSS[1] * f / 1000.0) * block_s).exp();
                m.ring[l] = 1.0;
                m.lost[l] = if (f - home[i]).abs() > 0.5 * hz * PULL { 1.0 } else { 0.0 };
                m.late[l] = (-block_s / (BLOOM_S * (f / 8000.0).sqrt())).exp();
                m.wait[l] = 1.0;
                // the bass in the middle; above it every tone has its place,
                // and reaches the two ears at two angles
                let wide = ((f - 120.0) / 400.0).clamp(0.0, 1.0);
                let side = 0.4 * wide * rng::bipolar(rng);
                let (sin, cos) = (0.5 * std::f32::consts::PI * wide * rng::bipolar(rng)).sin_cos();
                let (left, right) = ((0.5 - side).sqrt(), (0.5 + side).sqrt());
                (m.left[l], m.left_late[l]) = (left * cos, left * sin);
                (m.right[l], m.right_late[l]) = (right * cos, -right * sin);
                (m.y[l], m.x[l]) = (std::f32::consts::PI * rng::unipolar(rng)).sin_cos();
                let scatter = 0.5 * moves[i];
                (m.im[l], m.re[l]) = (scatter * std::f32::consts::PI * rng::bipolar(rng)).sin_cos();
                m.heard[l] = (stands[i] * curve(EAR, home[i])).powi(2);
                // (as if it had drifted for ever: from nothing it takes seconds)
                m.sway[l] = 1.22 * SWAY * (rng::bipolar(rng) + rng::bipolar(rng));
                m.push[l] = m.sway[l] + 1.22 * SWAY * (rng::bipolar(rng) + rng::bipolar(rng));
            }
        }
        (self.struck_hz, self.hz, self.wild, self.lift) = (hz, 0.0, 1.0, LIFT);
    }

    /// The next block, both ears. `hit` counts on the first only.
    pub(super) fn block(&mut self, first: Option<u32>, hz: f32, lock: f32, hit: f32, out: &mut [[f32; BLOCK]; 2]) {
        // (whatever a formula says, NaN too)
        let hz = within(hz, 10.0, 12_000.0);
        let lock = within(lock, 0.0, 1.0);
        if let Some(luck) = first {
            self.strike(hz, within(hit, 0.05, 1.0), luck);
        }
        let ratio = hz / self.struck_hz;
        if hz != self.hz {
            self.hz = hz;
            for m in &mut self.tones[..self.live] {
                for l in 0..LANES {
                    let (sin, cos) = (TAU * m.home[l] as f64 * ratio as f64 / self.rate).sin_cos();
                    (m.sin[l], m.cos[l]) = (sin as f32, cos as f32);
                }
            }
        }
        let highest = 0.46 * self.rate as f32 / ratio;
        let h = (1.0 / self.rate) as f32;
        let most = PI as f32 * hz * PULL;
        self.wild *= self.calm;
        let loose = (0.12 + 0.88 * self.wild).sqrt();
        let lift = self.lift;
        // luck through two slow lowpasses, as strong as SWAY at the end
        let slow = BLOCK as f32 * h / SWAY_S;
        let push = SWAY * (12.0 / slow).sqrt();
        let gone = 6.91 * BLOCK as f32 * h / GONE_S;
        let mut standing = [0.0f32; LANES];
        let mut sum = [[[0.0f32; LANES]; BLOCK]; 2];
        for m in &mut self.tones[..self.live] {
            let (mut p, mut q, mut a, mut from, mut by) =
                ([0.0f32; LANES], [0.0f32; LANES], [0.0f32; LANES], [0.0f32; LANES], [0.0f32; LANES]);
            let mut luck = [0.0f32; LANES];
            luck.iter_mut().for_each(|x| *x = rng::bipolar(&mut self.rng));
            for l in 0..LANES {
                let mine = within(lock * (1.0 + ORDER) - ORDER * m.last[l], 0.0, 1.0);
                let k = most * mine;
                let d = m.beside[l] * ratio + m.wander[l] * loose * (1.0 - mine) * luck[l];
                // cosh and sinh of a sample's step, whichever of the two is
                // the stronger (their series holds both)
                let s = 0.25 * (k * k - d * d) * h * h;
                let cosh = 1.0 + s * (0.5 + s * (1.0 / 24.0 + s * (1.0 / 720.0)));
                let sinh = 0.5 * h * (1.0 + s * (1.0 / 6.0 + s * (1.0 / 120.0 + s * (1.0 / 5040.0))));
                (p[l], q[l], a[l]) = (cosh + k * sinh, cosh - k * sinh, d * sinh);
                // how far it has come: from beating slowly to standing
                let held = within((k / (m.beside[l].abs() * ratio + 1e-3) - 0.75) * 2.0, 0.0, 1.0);
                let held = held * held * (3.0 - 2.0 * held);
                let ring = m.ring[l] * m.fade[l] * (1.0 - gone * mine * m.lost[l]);
                m.ring[l] = if ring > 1e-9 { ring } else { 0.0 };
                let wait = m.wait[l] * m.late[l];
                m.wait[l] = if wait > 1e-9 { wait } else { 0.0 };
                let struck = m.struck[l] * m.ring[l] * (1.0 - m.wait[l]) * (1.0 - held * (1.0 - m.keeps[l]));
                m.push[l] += slow * (push * luck[l] - m.push[l]);
                m.sway[l] += slow * (m.push[l] - m.sway[l]);
                let stands = m.stands[l] * held * lift * (1.0 + m.sway[l]);
                standing[l] += m.heard[l] * held * held;
                let loud = if m.home[l] < highest { (struck * struck + stands * stands).sqrt() } else { 0.0 };
                from[l] = m.loud[l];
                by[l] = (loud - m.loud[l]) / BLOCK as f32;
                m.loud[l] = loud;
            }
            let [lefts, rights] = &mut sum;
            for (i, (left, right)) in lefts.iter_mut().zip(rights).enumerate() {
                let along = (i + 1) as f32;
                for l in 0..LANES {
                    let x = m.x[l] * p[l] - m.y[l] * a[l];
                    let y = m.y[l] * q[l] + m.x[l] * a[l];
                    (m.x[l], m.y[l]) = (x, y);
                    let re = m.re[l] * m.cos[l] - m.im[l] * m.sin[l];
                    let im = m.re[l] * m.sin[l] + m.im[l] * m.cos[l];
                    (m.re[l], m.im[l]) = (re, im);
                    // the overtone's circle turned on by phi
                    let loud = (from[l] + by[l] * along) / (x * x + y * y);
                    let (c, s) = (x * x - y * y, 2.0 * x * y);
                    let (tone, late) = ((re * c - im * s) * loud, (re * s + im * c) * loud);
                    left[l] += tone * m.left[l] + late * m.left_late[l];
                    right[l] += tone * m.right[l] + late * m.right_late[l];
                }
            }
            for l in 0..LANES {
                let u = 1.0 / (m.x[l] * m.x[l] + m.y[l] * m.y[l]).sqrt();
                (m.x[l], m.y[l]) = (m.x[l] * u, m.y[l] * u);
                let c = 1.5 - 0.5 * (m.re[l] * m.re[l] + m.im[l] * m.im[l]);
                (m.re[l], m.im[l]) = (m.re[l] * c, m.im[l] * c);
            }
        }
        let standing = standing.iter().sum::<f32>().sqrt();
        self.lift = (CHORD / standing.max(1e-3)).min(LIFT);
        for (out, sum) in out.iter_mut().zip(&sum) {
            for (o, lanes) in out.iter_mut().zip(sum) {
                *o = lanes.iter().sum();
            }
        }
    }
}

/// Between the two, and `lo` for what is no number (`clamp` would let that by).
#[allow(clippy::manual_clamp)]
#[inline(always)]
fn within(x: f32, lo: f32, hi: f32) -> f32 {
    x.max(lo).min(hi)
}

fn decibels(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

/// A curve of (Hz, dB) at a frequency, as a gain: straight lines in dB an
/// octave.
fn curve(points: &[(f32, f32)], hz: f32) -> f32 {
    let i = points.partition_point(|p| p.0 < hz);
    if i == 0 || i == points.len() {
        return decibels(points[i.min(points.len() - 1)].1);
    }
    let (a, b) = (points[i - 1], points[i]);
    decibels(a.1 + (hz / a.0).ln() / (b.0 / a.0).ln() * (b.1 - a.1))
}

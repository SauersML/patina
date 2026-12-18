// A cymbal as a bank of ringing modes, and the stick that hits it.
//
// A thin bronze plate has about one mode every 25-30 Hz, hundreds in the
// audible range. What makes it a cymbal and not a gong of sines:
//   - each mode dies at its own speed, the top first;
//   - a hard hit bends the plate far enough to couple its modes: energy
//     climbs from the low ones to the high ones over the first
//     milliseconds, so the highs arrive AFTER the stick, and only when
//     it was hit hard;
//   - a soft hit is darker, not only quieter;
//   - the same coupling makes the motion chaotic, so the lines of a loud
//     cymbal smear into a wash and sharpen again as it dies.
// (Fletcher & Rossing, The Physics of Musical Instruments, ch. 20;
// Chaigne, Touzé & Thomas, "Nonlinear vibrations and chaos in gongs and
// cymbals", Acoust. Sci. & Tech. 26, 2005.)
//
// The coupled plate itself is far too dear, so its three effects are put
// in directly: `ring` (energy at the hit), `bloom` (energy arriving over
// ~10 ms, driven by the SQUARE of the hit) and `chaos` (each mode's pitch
// jitters with the plate's loudness). Fitted band by band to recordings of
// a played kit (Virtuosity Drums, CC0): this split follows every band
// above 1 kHz within 1-3 dB over the first second.

use super::{rc_coef, white};
use std::f32::consts::TAU;

const LANES: usize = 8;
const GROUPS: usize = 30;

/// Where each lane's modes sit, -1 left to 1 right, a little to the right on
/// the whole. Neighbours in pitch sit apart, so every octave is spread out.
const SIDES: [f32; LANES] = [
    -0.3575, 0.2675, -0.1075, 0.5175, 0.1425, -0.2325, 0.3925, 0.0175,
];

/// Decay, chaos and pitch move at this pace; the modes run every sample.
const TURNS_PER_S: f32 = 1500.0;

/// Excitation over frequency: kHz, ring dB, bloom dB.
pub(super) type Curve = [(f32, f32, f32)];

/// Eight neighbouring modes, laid out so the compiler steps them together.
#[derive(Clone, Copy, Default)]
struct Modes {
    hz: [f32; LANES],
    // One sample's rotation: at rest, and with this turn's decay and jitter
    cos: [f32; LANES],
    sin: [f32; LANES],
    c: [f32; LANES],
    s: [f32; LANES],
    re: [f32; LANES],
    im: [f32; LANES],
    ring: [f32; LANES],
    bloom: [f32; LANES],
    /// 1 / the square of a mode's share, which is in `ring` and `bloom`:
    /// how much of its energy counts towards the plate's loudness.
    count: [f32; LANES],
}

pub(super) struct Cymbal {
    sample_rate: f32,
    modes: Vec<Modes>,
    rng: u32,
    tune: f32,
    // Noise pushed into the modes: at once, and by way of the bloom's delay
    ring: f32,
    ring_k: f32,
    feed: f32,
    bloom: f32,
    bloom_k: f32,
    /// Keeps a hit's energy the same at every sample rate.
    push: f32,
    // How high the last hit reaches: a low-pass on all that drives the plate
    reach_k: f32,
    reached: f32,
    turn_len: u32,
    until_turn: u32,
    loudness: f32,
    awake: bool,
}

impl Cymbal {
    pub(super) fn new(sample_rate: f32, lowest_hz: f32, curve: &Curve, seed: u32) -> Self {
        let mut rng = crate::rng::seed(seed);
        let mut hz = lowest_hz;
        let mut modes = vec![Modes::default(); GROUPS];
        for m in &mut modes {
            for i in 0..LANES {
                // The plate's own spacing while the ear can count modes,
                // then nine to a critical band, each standing for more
                let gap = (2.75 + 0.012 * hz).max(28.0);
                let share = (gap / 28.0).sqrt() * if rng & 0x100 == 0 { 1.0 } else { -1.0 };
                let (ring, bloom) = at(curve, hz / 1000.0);
                m.hz[i] = hz;
                m.ring[i] = share * ring;
                m.bloom[i] = share * bloom;
                m.count[i] = 1.0 / (share * share);
                // (a draw left over: without it every plate would be another)
                white(&mut rng);
                hz += gap * (1.0 + 0.8 * white(&mut rng));
            }
        }
        let turn_len = (sample_rate / TURNS_PER_S).round().max(1.0) as u32;
        Self {
            sample_rate,
            modes,
            rng,
            tune: 0.0,
            ring: 0.0,
            ring_k: rc_coef(0.0008, sample_rate),
            feed: 0.0,
            bloom: 0.0,
            bloom_k: rc_coef(0.006, sample_rate),
            push: 0.05 * (48000.0 / sample_rate).sqrt(),
            reach_k: 1.0,
            reached: 0.0,
            turn_len,
            until_turn: 0,
            loudness: 0.0,
            awake: false,
        }
    }

    /// Set how high the next hits reach. A soft stick stays longer on the
    /// bronze, and a plate that moves less passes less of its energy up:
    /// both take the treble first. Never called, everything passes.
    pub(super) fn reach(&mut self, hz: f32) {
        self.reach_k = crate::smoothing::one_pole(hz, self.sample_rate);
    }

    pub(super) fn strike(&mut self, ring: f32, bloom: f32) {
        self.ring = (self.ring + ring).min(2.0);
        self.feed = (self.feed + bloom).min(2.0);
        self.until_turn = 0;
        self.awake = true;
    }

    /// How hard the plate moves now: about 1 just after a full hit.
    pub(super) fn level(&self) -> f32 {
        (self.ring + self.bloom + self.loudness).min(1.0)
    }

    pub(super) fn is_awake(&self) -> bool {
        self.awake
    }

    /// Time for a `turn`?
    pub(super) fn turn_due(&self) -> bool {
        self.awake && self.until_turn == 0
    }

    /// Set how the plate behaves until the next turn: `tune` multiplies its
    /// pitch, `chaos` is the jitter of a loud plate (radians a turn), `loss`
    /// gives 1/T60 at a frequency in kHz.
    pub(super) fn turn(&mut self, tune: f32, chaos: f32, loss: impl Fn(f32) -> f32) {
        self.until_turn = self.turn_len;
        if self.tune != tune {
            self.tune = tune;
            for m in &mut self.modes {
                for i in 0..LANES {
                    let w = TAU * (m.hz[i] * tune / self.sample_rate).min(0.45);
                    (m.sin[i], m.cos[i]) = w.sin_cos();
                }
            }
        }
        let jitter = chaos * self.loudness.min(1.0).sqrt() / self.turn_len as f32;
        let mut energy = [0.0f32; LANES];
        for m in &mut self.modes {
            let decay = (-6.91 * loss(m.hz[LANES / 2] * tune / 1000.0) / self.sample_rate).exp();
            let stray: [f32; LANES] = std::array::from_fn(|_| jitter * white(&mut self.rng));
            for i in 0..LANES {
                energy[i] += m.count[i] * (m.re[i] * m.re[i] + m.im[i] * m.im[i]);
                // A little further round or less far, kept on the circle
                let a = stray[i];
                let r = decay * (1.0 - 0.5 * a * a);
                m.c[i] = r * (m.cos[i] - a * m.sin[i]);
                m.s[i] = r * (m.sin[i] + a * m.cos[i]);
            }
        }
        // in units of a full hit's
        self.loudness = (energy.iter().sum::<f32>() / (LANES * GROUPS) as f32).sqrt() * 20.0;
        // 100 dB down the push is over, long before the ringing is: from
        // here `step` leaves it out (and nothing turns denormal)
        for drive in [&mut self.ring, &mut self.feed, &mut self.bloom] {
            if *drive < 1e-5 {
                *drive = 0.0;
            }
        }
        if self.loudness < 1e-4 && self.ring + self.feed + self.bloom == 0.0 {
            for m in &mut self.modes {
                (m.re, m.im) = ([0.0; LANES], [0.0; LANES]);
            }
            (self.loudness, self.reached) = (0.0, 0.0);
            self.awake = false;
        }
    }

    #[inline]
    pub(super) fn step(&mut self) -> (f32, f32) {
        if !self.awake {
            return (0.0, 0.0);
        }
        self.until_turn = self.until_turn.saturating_sub(1);
        if self.ring + self.feed + self.bloom == 0.0 {
            return self.swing::<false>(0.0, 0.0);
        }
        self.bloom += (self.feed - self.bloom) * (1.0 - self.bloom_k);
        self.reached += self.reach_k * (white(&mut self.rng) * self.push - self.reached);
        let (ring, bloom) = (self.reached * self.ring, self.reached * self.bloom);
        self.feed *= self.bloom_k;
        self.ring *= self.ring_k;
        self.swing::<true>(ring, bloom)
    }

    /// Every mode one sample on. This loop is nearly all of a cymbal's
    /// cost: each line fills one array from copies, which the compiler
    /// turns into vector instructions, a plate that is only ringing skips
    /// the push, and the lanes are panned once, after the modes are summed.
    #[inline]
    fn swing<const PUSHED: bool>(&mut self, ring: f32, bloom: f32) -> (f32, f32) {
        let mut sum = [0.0f32; LANES];
        for m in &mut self.modes {
            let (re, im, c, s) = (m.re, m.im, m.c, m.s);
            let mut x: [f32; LANES] = std::array::from_fn(|i| re[i] * c[i] - im[i] * s[i]);
            let y: [f32; LANES] = std::array::from_fn(|i| re[i] * s[i] + im[i] * c[i]);
            if PUSHED {
                let (r, b) = (m.ring, m.bloom);
                for i in 0..LANES {
                    x[i] += ring * r[i] + bloom * b[i];
                }
            }
            for i in 0..LANES {
                sum[i] += x[i];
            }
            (m.re, m.im) = (x, y);
        }
        // left + right stays whole
        let (mut left, mut right) = (0.0, 0.0);
        for (x, side) in sum.iter().zip(SIDES) {
            left += 0.5 * (1.0 - side) * x;
            right += 0.5 * (1.0 + side) * x;
        }
        (left, right)
    }
}

/// The curve at a frequency, as gains; straight lines in dB per octave.
fn at(curve: &Curve, khz: f32) -> (f32, f32) {
    let gain = |db: f32| 10.0f32.powf(db / 20.0);
    let k = curve.partition_point(|p| p.0 < khz);
    if k == 0 || k == curve.len() {
        let end = curve[k.min(curve.len() - 1)];
        return (gain(end.1), gain(end.2));
    }
    let (a, b) = (curve[k - 1], curve[k]);
    let t = (khz / a.0).ln() / (b.0 / a.0).ln();
    (gain(a.1 + t * (b.1 - a.1)), gain(a.2 + t * (b.2 - a.2)))
}

/// Wood on bronze: a few milliseconds of band-limited noise, heard before
/// the plate has answered.
pub(super) struct Stick {
    sample_rate: f32,
    env: f32,
    env_k: f32,
    hp_k: f32,
    lp_k: f32,
    hp: [f32; 2],
    lp: f32,
    density: f32,
}

impl Stick {
    pub(super) fn new(sample_rate: f32) -> Self {
        let pole = |hz: f32| crate::smoothing::one_pole(hz, sample_rate);
        Self {
            sample_rate,
            env: 0.0,
            env_k: rc_coef(0.003, sample_rate),
            hp_k: pole(900.0),
            lp_k: pole(13000.0),
            hp: [0.0; 2],
            lp: 0.0,
            density: (sample_rate / 48000.0).sqrt(),
        }
    }

    /// The same stick with another time constant; 3 ms to begin with.
    pub(super) fn lasting(mut self, seconds: f32) -> Self {
        self.env_k = rc_coef(seconds, self.sample_rate);
        self
    }

    /// Set the corner above which the stick is dull; 13 kHz to begin with.
    pub(super) fn reach(&mut self, hz: f32) {
        self.lp_k = crate::smoothing::one_pole(hz, self.sample_rate);
    }

    pub(super) fn hit(&mut self, level: f32) {
        self.env = level * self.density;
    }

    #[inline]
    pub(super) fn step(&mut self, noise: f32) -> f32 {
        if self.env < 1e-7 {
            (self.hp, self.lp) = ([0.0; 2], 0.0);
            return 0.0;
        }
        let mut x = noise * self.env;
        self.env *= self.env_k;
        for low in &mut self.hp {
            *low += self.hp_k * (x - *low);
            x -= *low;
        }
        self.lp += self.lp_k * (x - self.lp);
        self.lp
    }
}

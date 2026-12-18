// Bronze: a cymbal as 240 ringing modes whose energy climbs.
//
// A stick leaves most of its energy in the low modes. A cymbal is curved
// and thin, so its modes are not independent: they pass energy on to
// higher ones, and the more there is, the faster it goes. That is why a
// crash swells after the hit instead of clicking, why a hard hit is
// brighter and not only louder, and why a roll opens up. (Fletcher &
// Rossing, The Physics of Musical Instruments, ch. 20; Chaigne, Touzé &
// Thomas, "Nonlinear vibrations and chaos in gongs and cymbals", Acoust.
// Sci. & Tech. 26, 2005.)
//
// Coupling every mode to every other is far too dear. Here neighbouring
// groups of eight trade energy the way heat flows, at a rate that grows
// with the energy itself (after Humbert, Josserand, Touzé & Cadot,
// "Phenomenological model for predicting stationary and non-stationary
// spectra of wave turbulence in vibrating plates", Physica D 316, 2016).
// With this one rule and nothing but the strength of the hit changed, one
// crash follows recordings of a played one (Virtuosity Drums, CC0) at three
// strengths from 2 ms to two seconds, 2.5 to 2.7 dB rms off from 400 Hz to
// 17 kHz (measured in a C copy of this file). Their paper has the flow go
// with the square of the energy, as in flat plates. For this crash the
// power makes little difference.

use super::{rc_coef, white};
use std::f32::consts::TAU;

const LANES: usize = 8;
const GROUPS: usize = 30;

/// Energy, decay and wander move at this pace; the modes run every sample.
const TURNS_PER_S: f32 = 1500.0;
/// How readily bronze passes energy up.
const CLIMB: f32 = 200.0;
/// The stick stays on for a third of a millisecond: its push falls 6 dB an
/// octave from here.
const PUSH_HZ: f32 = 450.0;
/// A full hit is as fitted. One with less `reach` loses its treble above
/// `reach` times this.
pub(super) const REACH_KHZ: f32 = 13.0;
/// A group with less energy than this is silent. (The loudest one of a full
/// crash has about 0.2.)
const SILENCE: f32 = 1e-12;

/// What a cymbal is made of.
pub(super) struct Alloy {
    pub(super) lowest_hz: f32,
    /// How loud the air hears each mode: kHz, dB.
    pub(super) voice: &'static [(f32, f32)],
    /// 1/T60 = a + b f, f in kHz.
    pub(super) loss: [f32; 2],
    /// How far each line is blurred when the plate is quiet. A plate has
    /// more modes than are modelled here; the blur stands for the rest.
    pub(super) blur: f32,
    /// The same for the lines below about 2 kHz, which the blur hardly
    /// reaches. A thin plate has more modes there, too, than are modelled.
    pub(super) haze: f32,
    /// Low modes answer equal hits alike, high ones never do: the stick does
    /// not land in quite the same place. At this many kHz about a third of
    /// the pattern returns, and less and less above.
    pub(super) steady: f32,
    pub(super) seed: u32,
}

/// Where on the plate the stick lands: how well it wakes each mode.
pub(super) type Spot = [[f32; LANES]; GROUPS];

/// Eight neighbouring modes, laid out so the compiler steps them together.
#[derive(Clone, Copy, Default)]
struct Modes {
    khz: [f32; LANES],
    hz: [f32; LANES],
    // One sample's rotation: at rest, and with this turn's decay and wander
    cos: [f32; LANES],
    sin: [f32; LANES],
    c: [f32; LANES],
    s: [f32; LANES],
    re: [f32; LANES],
    im: [f32; LANES],
    /// How hard the stick pushes each.
    push: [f32; LANES],
    left: [f32; LANES],
    right: [f32; LANES],
    /// The two before the modes too high for the sample rate are taken out.
    sides: [[f32; LANES]; 2],
    /// This cymbal's own pattern of a hit, and how much of it returns.
    habit: [f32; LANES],
    same: f32,
    blur: [f32; LANES],
    /// 1/T60, and what is kept of the energy in one turn.
    loss: f32,
    fade: f32,
    /// The energy each mode should have, and the band it stands for, kHz.
    book: f32,
    band: f32,
    /// How fast energy climbs from here to the next group.
    climb: f32,
}

pub(super) struct Bronze {
    sample_rate: f32,
    modes: Vec<Modes>,
    /// The groups still ringing. The top ones fall silent first.
    live: usize,
    blur: f32,
    rng: u32,
    push: f32,
    push_k: f32,
    turn_len: u32,
    turn_s: f32,
    until_turn: u32,
    level: f32,
    /// A hand on the edge: what it adds to 1/T60.
    pub(super) hand: f32,
}

impl Bronze {
    pub(super) fn new(sample_rate: f32, alloy: &Alloy, board: u32) -> Self {
        let mut rng = crate::rng::seed(alloy.seed + 10 * board);
        let turn_len = (sample_rate / TURNS_PER_S).round().max(1.0);
        let turn_s = turn_len / sample_rate;
        let mut hz = alloy.lowest_hz;
        let mut modes = vec![Modes::default(); GROUPS];
        for m in &mut modes {
            let from = hz;
            for i in 0..LANES {
                // The plate's own spacing while the ear can count modes,
                // then nine to a critical band, each standing for more
                let gap = (2.75 + 0.012 * hz).max(28.0);
                let khz = hz / 1000.0;
                (m.khz[i], m.hz[i]) = (khz, hz);
                m.blur[i] = (gap - 20.0) / 80.0 + alloy.haze * (28.0 / gap).powi(2);
                m.habit[i] = white(&mut rng);
                // Scattered between the speakers; left + right stays whole
                let loud = at(alloy.voice, khz) * (gap / 14.0).sqrt();
                let side = 0.08 + 0.5 * white(&mut rng);
                m.sides[0][i] = 0.5 * loud * (1.0 - side);
                m.sides[1][i] = 0.5 * loud * (1.0 + side);
                hz += gap * (1.0 + 0.8 * white(&mut rng));
            }
            let khz = m.khz.iter().sum::<f32>() / LANES as f32;
            let [a, b] = alloy.loss;
            m.loss = a + khz * b;
            m.same = (-khz / alloy.steady).exp();
            m.band = (hz - from) / 1000.0;
        }
        for g in 1..GROUPS {
            let (low, high) = (middle(&modes[g - 1]), middle(&modes[g]));
            let between = 0.5 * (low + high);
            modes[g - 1].climb = 0.5 * CLIMB * between * between / (high - low) * turn_s;
        }
        let mut plate = Self {
            sample_rate,
            modes,
            live: 0,
            blur: alloy.blur,
            rng,
            push: 0.0,
            push_k: rc_coef(1.0 / (TAU * PUSH_HZ), sample_rate),
            turn_len: turn_len as u32,
            turn_s,
            until_turn: 0,
            level: 0.0,
            hand: 0.0,
        };
        plate.tune(1.0);
        plate.damp(1.0);
        plate
    }

    /// Every mode at `ratio` times its own pitch. It rings as long as before,
    /// and a hit wakes it as much: the push moves along.
    pub(super) fn tune(&mut self, ratio: f32) {
        self.push_k = rc_coef(1.0 / (TAU * PUSH_HZ * ratio), self.sample_rate);
        for m in &mut self.modes {
            for i in 0..LANES {
                let hz = m.hz[i] * ratio;
                (m.sin[i], m.cos[i]) = (TAU * hz / self.sample_rate).sin_cos();
                let heard = hz < 0.45 * self.sample_rate;
                (m.left[i], m.right[i]) = if heard { (m.sides[0][i], m.sides[1][i]) } else { (0.0, 0.0) };
            }
        }
    }

    /// `by` times its own losses: at 2 it rings half as long.
    pub(super) fn damp(&mut self, by: f32) {
        for m in &mut self.modes {
            m.fade = (-13.8 * by * m.loss * self.turn_s).exp();
        }
    }

    /// A place to hit: `wakes` says how well it wakes a mode, by its kHz.
    pub(super) fn spot(&self, wakes: impl Fn(f32) -> f32) -> Spot {
        std::array::from_fn(|g| self.modes[g].khz.map(&wakes))
    }

    /// The mode nearest to a frequency, as (group, lane).
    pub(super) fn nearest(&self, khz: f32) -> (usize, usize) {
        let off = |(g, i): (usize, usize)| (self.modes[g].khz[i] - khz).abs();
        (0..GROUPS)
            .flat_map(|g| (0..LANES).map(move |i| (g, i)))
            .min_by(|&a, &b| off(a).total_cmp(&off(b)))
            .unwrap_or_default()
    }

    /// Hit it. Whatever still rings goes on ringing. `reach` is how high the
    /// hit gets, as a part of what a full one does: a soft tip stays on the
    /// bronze longer, which takes the treble first.
    pub(super) fn strike(&mut self, hit: f32, reach: f32, spot: &Spot) {
        for (m, spot) in self.modes.iter_mut().zip(spot) {
            let above = middle(m) / REACH_KHZ;
            let dull = (1.0 + above * above) / (1.0 + (above / reach) * (above / reach));
            // Chance decides which modes take the hit, and hardly how much a
            // group takes: equal hits differ, but little in strength
            let stray = (1.0 - m.same * m.same).sqrt();
            let hits: [f32; LANES] =
                std::array::from_fn(|i| m.same * m.habit[i] + stray * white(&mut self.rng));
            let rms = (hits.iter().map(|h| h * h).sum::<f32>() / LANES as f32).sqrt();
            let gain = hit * dull.sqrt() * (1.0 - self.push_k) / rms.max(0.05);
            for i in 0..LANES {
                m.push[i] = m.push[i] * self.push + hits[i] * spot[i] * gain;
            }
        }
        self.push = 1.0;
        self.hand = 0.0;
        self.live = GROUPS;
        self.until_turn = 0;
    }

    /// How hard the plate moves now: about 1 just after a full hit.
    pub(super) fn level(&self) -> f32 {
        (self.push + 4.0 * self.level).min(1.0)
    }

    pub(super) fn is_awake(&self) -> bool {
        self.live > 0
    }

    /// Let energy climb, then set how each mode behaves until next time.
    fn turn(&mut self) {
        self.until_turn = self.turn_len;
        let modes = &mut self.modes[..self.live];
        let mut rings = [0.0f32; GROUPS];
        for (now, m) in rings.iter_mut().zip(modes.iter_mut()) {
            *now = (0..LANES)
                .map(|i| m.re[i] * m.re[i] + m.im[i] * m.im[i])
                .sum::<f32>()
                / LANES as f32;
            // While the stick pushes, the books take what is there
            if self.push > 1e-3 {
                m.book = *now;
            }
        }
        // What leaves each group and what it is given
        let (mut gone, mut given) = ([0.0f32; GROUPS], [0.0f32; GROUPS]);
        for g in 1..modes.len() {
            let (low, high) = (&modes[g - 1], &modes[g]);
            // Never more than a fifth at once, or the scheme would ring
            let rate = (low.climb * (low.book + high.book)).min(0.2 * low.band.min(high.band));
            let flow = rate * (low.book - high.book);
            let (from, to) = if flow > 0.0 { (g - 1, g) } else { (g, g - 1) };
            gone[from] += flow.abs() / modes[from].band;
            given[to] += flow.abs() / modes[to].band;
        }
        let grip = (-13.8 * self.hand * self.turn_s).exp();
        let blur = self.blur + 0.3 * (4.0 * self.level).min(1.0);
        let per_sample = 1.0 / self.turn_len as f32;
        let mut energy = 0.0;
        for (g, m) in modes.iter_mut().enumerate() {
            let full = (m.book - gone[g]).max(0.2 * m.book) + given[g];
            m.book = full * m.fade * grip;
            energy += m.book;
            // The group swells or dies to what the books say. Where the
            // stick has only just landed, nothing rings that could
            let steer = if rings[g] > SILENCE {
                (m.book / rings[g]).clamp(0.1, 4.0)
            } else {
                1.0
            };
            let r = steer.powf(0.5 * per_sample);
            // Fresh energy brings a fresh phase, so a loud plate is a wash
            // and its lines come out as it dies
            let fresh = 1.5 * given[g] / full.max(SILENCE);
            for i in 0..LANES {
                // A little further round or less far, kept on the circle
                let a = (blur * m.blur[i] + fresh).sqrt() * per_sample * white(&mut self.rng);
                let r = r * (1.0 - 0.5 * a * a);
                m.c[i] = r * (m.cos[i] - a * m.sin[i]);
                m.s[i] = r * (m.sin[i] + a * m.cos[i]);
            }
        }
        self.level = (energy / GROUPS as f32).sqrt();
        // Stop at nothing before the arithmetic turns denormal
        if self.push < 1e-7 {
            self.push = 0.0;
            while self.live > 0 && self.modes[self.live - 1].book < SILENCE {
                self.live -= 1;
                let m = &mut self.modes[self.live];
                (m.re, m.im, m.push) = ([0.0; LANES], [0.0; LANES], [0.0; LANES]);
                m.book = 0.0;
            }
        }
    }

    #[inline]
    pub(super) fn step(&mut self) -> (f32, f32) {
        if self.until_turn == 0 {
            self.turn();
        }
        self.until_turn -= 1;
        let push = self.push;
        self.push *= self.push_k;
        let (mut left, mut right) = ([0.0f32; LANES], [0.0f32; LANES]);
        for m in &mut self.modes[..self.live] {
            for i in 0..LANES {
                let (re, im) = (m.re[i], m.im[i]);
                m.re[i] = re * m.c[i] - im * m.s[i] + push * m.push[i];
                m.im[i] = re * m.s[i] + im * m.c[i];
                left[i] += m.re[i] * m.left[i];
                right[i] += m.re[i] * m.right[i];
            }
        }
        (left.iter().sum(), right.iter().sum())
    }
}

fn middle(m: &Modes) -> f32 {
    m.khz.iter().sum::<f32>() / LANES as f32
}

/// A curve of (kHz, dB) at a frequency, as a gain; straight lines in dB
/// per octave.
pub(super) fn at(curve: &[(f32, f32)], khz: f32) -> f32 {
    let k = curve.partition_point(|p| p.0 < khz);
    let db = if k == 0 || k == curve.len() {
        curve[k.min(curve.len() - 1)].1
    } else {
        let (a, b) = (curve[k - 1], curve[k]);
        a.1 + (khz / a.0).ln() / (b.0 / a.0).ln() * (b.1 - a.1)
    };
    10.0f32.powf(db / 20.0)
}

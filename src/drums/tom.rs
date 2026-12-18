// Toms: three skins of one family that tighten as they swing.
//
// A round skin rings in modes, at the zeros of the Bessel functions, pulled
// down by the air each mode carries along. With the air of a 12-inch drum
// that puts them at 1, 1.69, 2.33, 2.52 ... times the lowest; recorded toms
// show lines at 1.65 to 1.71, 2.34 and 2.52 to 2.58. On top of that:
//   - a skin that swings wide is stretched, so the drum starts sharp and
//     falls as it dies: under a semitone for a tap, several for a full hit;
//   - the air inside couples the two skins. Moving together they hold the
//     note; moving against each other they squeeze the air, higher, and
//     that is radiated away at once;
//   - no stick lands twice on the same spot, and the spot decides how much
//     of each mode a hit gets;
//   - above the modes that can be told apart there are hundreds more. Those
//     are the rustle: filtered noise, fuller and brighter the harder the hit.
// A hit pushes the skin that is already moving. Nothing is reset, so a roll
// builds up.
// (Fletcher & Rossing, The Physics of Musical Instruments, ch. 18. Fitted to
// the levels, decays and pitch fall of a close-miked rock kit: DRSKit 1.0,
// CC BY 4.0, measured only.)

use super::{accent_of, knob, knob_in, performance_gain, rc_coef, white};
use crate::smoothing::one_pole;
use std::f32::consts::{SQRT_2, TAU};

const MODES: usize = 48;
/// Zeros of the Bessel functions: (how often the mode changes sign around
/// the skin, zero). All but the round ones ring as a pair.
#[rustfmt::skip]
const ZEROS: [(i32, f32); 26] = [
    (0, 2.4048), (1, 3.8317), (2, 5.1356), (0, 5.5201), (3, 6.3802), (1, 7.0156),
    (4, 7.5883), (2, 8.4172), (0, 8.6537), (5, 8.7715), (3, 9.7610), (6, 9.9361),
    (1, 10.1735), (4, 11.0647), (7, 11.0864), (2, 11.6198), (0, 11.7915), (8, 12.2251),
    (5, 12.3386), (3, 13.0152), (1, 13.3237), (9, 13.3543), (6, 13.5893), (4, 14.3725),
    (10, 14.4755), (2, 14.7960),
];
/// Air carried by the lowest mode, against the skin's own weight.
const AIR: f32 = 0.44;
/// No skin is tuned evenly all round: the two of a pair lie this far apart.
const UNEVEN: f32 = 0.006;
/// A full hit's stretch, and how much sooner a stretched skin loses it.
const STRETCH: f32 = 0.25;
const TIRING: f32 = 1.6;
/// How far from the middle a stick lands, as a share of the radius.
const OFF_CENTRE: f32 = 0.3;
/// Seconds the stick stays on the skin, for the softest and the hardest hit.
const TOUCH_S: (f32, f32) = (0.007, 0.0037);
/// Below this a mode that flaps both ways moves air in circles, not outwards.
const CARRIES_HZ: f32 = 580.0;
/// What the skins against each other lose by radiating, as 1/T60.
const AGAINST_LOSS: f32 = 5.5;

/// The rustle's level, on the skin and under the stick, and how bright it
/// is for the softest and the hardest hit.
const RUSTLE: (f32, f32) = (0.7, 1.5);
const LIT_HZ: (f32, f32) = (1200.0, 2200.0);
/// Volts at a full hit.
const LEVEL: f32 = 2.6;

/// The skin's state is looked at this often; the modes run every sample.
const TURNS_PER_S: f32 = 1500.0;

/// What makes one tom of the set differ from the next.
struct Shell {
    /// The note it settles on when TUNE is at 0.
    hz: f32,
    /// The air spring between the skins; a deeper shell is softer.
    air_hz: f32,
    /// 1/T60 = a + b f, f in kHz.
    loss: [f32; 2],
}

/// E2, A2 and D3, a fourth apart.
const LOW: Shell = Shell { hz: 82.41, air_hz: 166.0, loss: [0.22, 2.1] };
const MID: Shell = Shell { hz: 110.0, air_hz: 200.0, loss: [0.26, 2.35] };
const HIGH: Shell = Shell { hz: 146.83, air_hz: 225.0, loss: [0.3, 2.6] };

#[derive(Clone, Copy)]
struct Shape {
    /// How often the mode changes sign around the skin, and its zero.
    flaps: i32,
    zero: f32,
    /// Its pitch against the lowest mode's.
    ratio: f32,
    /// Which of a pair it is, -1 or 1; 0 for a round one.
    side: f32,
    /// Its height, for the energy it takes and how well it is heard; an
    /// ordinary hit gives the lowest mode 1.
    height: f32,
}

pub(super) struct Tom {
    sample_rate: f32,
    shell: &'static Shell,
    rng: u32,
    // The modes: shape, weight in the skin's energy, pitch, one sample's
    // turn at rest and with this moment's stretch and decay, share of this
    // hit, motion
    shape: [Shape; MODES],
    weight: [f32; MODES],
    hz: [f32; MODES],
    w: [f32; MODES],
    cos: [f32; MODES],
    sin: [f32; MODES],
    loss: [f32; MODES],
    c: [f32; MODES],
    s: [f32; MODES],
    share: [f32; MODES],
    re: [f32; MODES],
    im: [f32; MODES],
    turn_len: u32,
    until_turn: u32,
    /// The skin's energy: several just after a full hit, most of it gone
    /// within 20 ms.
    swing: f32,
    // The stick: how far through its touch (1 = gone), and how hard
    touch: f32,
    touch_step: f32,
    force: f32,
    // The rustle, short (stick) and long (skin)
    tick: f32,
    tick_k: f32,
    rustle: f32,
    rustle_k: f32,
    lit_k: f32,
    top_k: f32,
    floor_k: f32,
    low: [f32; 4],
    awake: bool,
    // Panel
    pub(super) level: f32,
    tune: f32,
    decay: f32,
}

/// The three toms of board `board`, low to high.
pub(super) fn set(sample_rate: f32, board: u32) -> [Tom; 3] {
    let seed = 200 + 10 * board;
    [Tom::new(sample_rate, &LOW, seed), Tom::new(sample_rate, &MID, seed + 1), Tom::new(sample_rate, &HIGH, seed + 2)]
}

impl Tom {
    fn new(sample_rate: f32, shell: &'static Shell, seed: u32) -> Self {
        // The two skins together, the two against each other, then the rest,
        // every mode that has a direction twice
        let lowest = ZEROS[0].1;
        let unit = bessel(0, OFF_CENTRE * lowest) / bessel(1, lowest);
        let shape_of = |(flaps, zero): (i32, f32), side: f32| {
            let ratio = zero / lowest * ((1.0 + AIR) / (1.0 + AIR * lowest / zero)).sqrt();
            let height = if side == 0.0 { 1.0 } else { SQRT_2 } / (unit * bessel(flaps + 1, zero).abs());
            Shape { flaps, zero, ratio, side, height: height * ratio.sqrt() }
        };
        let mut shape = [shape_of(ZEROS[0], 0.0); MODES];
        let mut i = 2;
        for &mode in &ZEROS[1..] {
            let sides: &[f32] = if mode.0 == 0 { &[0.0] } else { &[-1.0, 1.0] };
            for &side in sides {
                if i < MODES {
                    shape[i] = shape_of(mode, side);
                    i += 1;
                }
            }
        }
        let mut tom = Self {
            sample_rate,
            shell,
            rng: crate::rng::seed(seed),
            shape,
            weight: [0.0; MODES],
            hz: [0.0; MODES],
            w: [0.0; MODES],
            cos: [0.0; MODES],
            sin: [0.0; MODES],
            loss: [0.0; MODES],
            c: [0.0; MODES],
            s: [0.0; MODES],
            share: [0.0; MODES],
            re: [0.0; MODES],
            im: [0.0; MODES],
            turn_len: (sample_rate / TURNS_PER_S).round().max(1.0) as u32,
            until_turn: 0,
            swing: 0.0,
            touch: 1.0,
            touch_step: 0.0,
            force: 0.0,
            tick: 0.0,
            tick_k: rc_coef(0.02 / 6.91, sample_rate),
            rustle: 0.0,
            rustle_k: rc_coef(0.18 / 6.91, sample_rate),
            lit_k: 0.0,
            top_k: one_pole(6000.0, sample_rate),
            floor_k: one_pole(500.0, sample_rate),
            low: [0.0; 4],
            awake: false,
            level: 0.8,
            tune: 0.0,
            decay: 0.5,
        };
        tom.tension();
        tom
    }
    /// TUNE, in semitones from the shell's own note.
    pub(super) fn set_tune(&mut self, v: f32) {
        let was = self.tune;
        self.tune = knob_in(was, v, -12.0, 12.0);
        if self.tune != was {
            self.tension();
        }
    }

    /// DECAY: a third of the drum's own ring at 0 (a taped skin), all of it
    /// at 0.5, three times at 1.
    pub(super) fn set_decay(&mut self, v: f32) {
        let was = self.decay;
        self.decay = knob(was, v);
        if self.decay != was {
            self.tension();
        }
    }

    /// The modes' pitches and losses, from the knobs.
    fn tension(&mut self) {
        let hz = self.shell.hz * (self.tune / 12.0).exp2();
        let damp = 9.0f32.powf(0.5 - self.decay);
        for i in 0..MODES {
            let Shape { ratio, side, .. } = self.shape[i];
            let mut f = hz * ratio * (1.0 + 0.5 * UNEVEN * side);
            let [a, b] = self.shell.loss;
            let mut loss = a + b * f / 1000.0;
            if i == 1 {
                f = hz.hypot(self.shell.air_hz);
                loss += AGAINST_LOSS;
            }
            self.weight[i] = ratio * ratio;
            self.hz[i] = f;
            self.w[i] = TAU * (f / self.sample_rate).min(0.3);
            (self.sin[i], self.cos[i]) = self.w[i].sin_cos();
            self.loss[i] = 6.91 * damp * loss / self.sample_rate;
        }
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        let accent = accent_of(vel);
        self.force = performance_gain(accent);
        self.touch = 0.0;
        self.touch_step = 1.0 / (TOUCH_S.0 * (TOUCH_S.1 / TOUCH_S.0).powf(accent) * self.sample_rate).max(1.0);
        // Where the stick lands: how far from the middle, and which way round
        let r = OFF_CENTRE + 0.10 * white(&mut self.rng);
        let angle = 0.6 + 0.4 * white(&mut self.rng);
        for i in 0..MODES {
            let Shape { flaps, zero, side, height, .. } = self.shape[i];
            let round = flaps as f32 * angle;
            let facing = if side > 0.0 { round.sin() } else { round.cos() };
            let carries = (self.hz[i] / (self.hz[i] + CARRIES_HZ)).powi(flaps);
            self.share[i] = height * bessel(flaps, r * zero) * facing * carries;
        }
        let hard = self.force * self.force.sqrt() * (self.sample_rate / 48000.0).sqrt();
        self.rustle = RUSTLE.0 * hard;
        self.tick = RUSTLE.1 * hard;
        self.lit_k = one_pole(LIT_HZ.0 * (LIT_HZ.1 / LIT_HZ.0).powf(accent), self.sample_rate);
        self.until_turn = 0;
        self.awake = true;
    }

    /// How stretched the skin is now, and what that does to every mode.
    fn turn(&mut self) {
        self.until_turn = self.turn_len;
        self.swing = (0..MODES).map(|i| self.weight[i] * (self.re[i] * self.re[i] + self.im[i] * self.im[i])).sum();
        let sharp = (1.0 + STRETCH * self.swing).sqrt() - 1.0;
        let tired = 1.0 + TIRING * self.swing;
        for i in 0..MODES {
            // Nothing may fade into denormals while the drum still rings
            if self.re[i].abs() + self.im[i].abs() < 1e-12 {
                (self.re[i], self.im[i]) = (0.0, 0.0);
            }
            // A little further round than at rest (sin and cos of a small angle)
            let a = self.w[i] * sharp;
            let (cos, sin) = (1.0 - 0.5 * a * a, a * (1.0 - a * a / 6.0));
            let r = 1.0 / (1.0 + self.loss[i] * tired);
            self.c[i] = r * (self.cos[i] * cos - self.sin[i] * sin);
            self.s[i] = r * (self.sin[i] * cos + self.cos[i] * sin);
        }
        if self.tick < 1e-7 {
            self.tick = 0.0;
        }
        if self.rustle < 1e-7 {
            (self.rustle, self.low) = (0.0, [0.0; 4]);
        }
        if self.touch >= 1.0 && self.swing < 1e-10 && self.rustle == 0.0 {
            (self.re, self.im, self.swing) = ([0.0; MODES], [0.0; MODES], 0.0);
            self.awake = false;
        }
    }

    pub(super) fn is_awake(&self) -> bool {
        self.awake
    }

    /// For the pad's light: 1 just after a full hit.
    pub(super) fn level_now(&self) -> f32 {
        if self.touch < 1.0 { self.force } else { self.swing.sqrt().min(1.0) }
    }

    #[inline]
    pub(super) fn render(&mut self) -> f32 {
        if self.awake {
            self.ring()
        } else {
            0.0
        }
    }

    /// Kept out of the board's loop, which the other drums share.
    #[inline(never)]
    fn ring(&mut self) -> f32 {
        if self.until_turn == 0 {
            self.turn();
        }
        self.until_turn -= 1;
        // The stick leans on the skin and is thrown off again
        let mut push = 0.0;
        if self.touch < 1.0 {
            push = self.force * self.touch_step * (1.0 - (TAU * self.touch).cos());
            self.touch = (self.touch + self.touch_step).min(1.0);
        }
        for i in 0..MODES {
            let (re, im) = (self.re[i], self.im[i]);
            self.re[i] = re * self.c[i] - im * self.s[i] + push * self.share[i];
            self.im[i] = re * self.s[i] + im * self.c[i];
        }
        // Eight sums side by side, for the compiler's sake
        let mut lanes = [0.0; 8];
        for modes in self.re.chunks_exact(8) {
            for (sum, re) in lanes.iter_mut().zip(modes) {
                *sum += re;
            }
        }
        self.rustle *= self.rustle_k;
        self.tick *= self.tick_k;
        let noise = white(&mut self.rng) * (self.rustle + self.tick) * self.touch;
        self.low[0] += self.lit_k * (noise - self.low[0]);
        self.low[1] += self.lit_k * (self.low[0] - self.low[1]);
        self.low[2] += self.top_k * (self.low[1] - self.low[2]);
        self.low[3] += self.floor_k * (self.low[2] - self.low[3]);
        (lanes.iter().sum::<f32>() + self.low[2] - self.low[3]) * LEVEL * self.level
    }
}

/// J_m(x) by its series; good for the small x a skin needs.
fn bessel(m: i32, x: f32) -> f32 {
    let half = 0.5 * x as f64;
    let mut term = (1..=m).fold(1.0, |t, k| t * half / k as f64);
    let mut sum = term;
    for j in 1..30 {
        term *= -half * half / (j * (j + m)) as f64;
        sum += term;
    }
    sum as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn hit(shell: &'static Shell, vel: f32, tune: f32) -> Vec<f32> {
        let mut tom = Tom::new(SR, shell, 1);
        tom.set_tune(tune);
        tom.trigger(vel);
        (0..SR as usize * 2).map(|_| tom.render()).collect()
    }

    /// The lowest mode's pitch around `at` seconds: zero crossings under a
    /// low-pass, over 120 ms.
    fn pitch(x: &[f32], at: f32) -> f32 {
        let k = one_pole(60.0, SR);
        let mut low = [0.0f32; 3];
        let y: Vec<f32> = x
            .iter()
            .map(|&v| low.iter_mut().fold(v, |v, l| {
                *l += k * (v - *l);
                *l
            }))
            .collect();
        let from = (at * SR) as usize;
        let ups: Vec<f32> = (from..from + 5760)
            .filter(|&i| y[i - 1] <= 0.0 && y[i] > 0.0)
            .map(|i| i as f32 - y[i] / (y[i] - y[i - 1]))
            .collect();
        (ups.len() - 1) as f32 * SR / (ups[ups.len() - 1] - ups[0])
    }

    /// Share of the energy above 1 kHz (two one-pole high-passes), in dB.
    fn above(x: &[f32]) -> f32 {
        let k = one_pole(1000.0, SR);
        let (mut a, mut b, mut high) = (0.0, 0.0, 0.0);
        for &v in x {
            a += k * (v - a);
            b += k * (v - a - b);
            high += (v - a - b).powi(2);
        }
        10.0 * (high / x.iter().map(|v| v * v).sum::<f32>()).log10()
    }

    /// E2, A2, D3, and as many semitones from there as the knob says.
    #[test]
    fn the_set_is_in_tune() {
        for (shell, tune, want) in [(&LOW, 0.0, 82.41), (&MID, 0.0, 110.0), (&HIGH, 0.0, 146.83), (&LOW, 3.0, 98.0)] {
            let hz = pitch(&hit(shell, 1.0, tune), 0.9);
            let cents = 1200.0 * (hz / want).log2();
            assert!(cents.abs() < 15.0, "{hz} Hz for {want}: {cents} cents");
        }
    }

    /// A hard hit is another sound, not a louder one: it starts sharp, and
    /// it is brighter.
    #[test]
    fn a_hard_hit_bends_and_brightens() {
        let (hard, soft) = (hit(&MID, 1.0, 0.0), hit(&MID, 0.3, 0.0));
        let bend = |x: &[f32]| 12.0 * (pitch(x, 0.02) / pitch(x, 0.9)).log2();
        assert!(bend(&hard) > 0.5, "a hard hit falls {} semitones", bend(&hard));
        assert!(bend(&soft) < 0.35 * bend(&hard), "a soft one {}", bend(&soft));
        assert!(above(&hard) > above(&soft) + 6.0, "{} against {} dB", above(&hard), above(&soft));
    }

    /// Two hits of a real drum share their note and little else.
    #[test]
    fn no_two_hits_are_copies() {
        let mut tom = Tom::new(SR, &HIGH, 1);
        let mut one = || -> Vec<f32> {
            tom.trigger(0.8);
            let x = (0..SR as usize * 8).map(|_| tom.render()).collect();
            assert!(!tom.is_awake(), "still ringing after 8 s");
            x
        };
        let (a, b) = (one(), one());
        let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let rest: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
        assert!(energy(&rest) > 0.003 * energy(&a), "a machine gun");
        let louder = 10.0 * (energy(&a) / energy(&b)).log10();
        assert!(louder.abs() < 2.0, "equal hits, {louder} dB apart");
        assert_eq!(a[a.len() - 1], 0.0, "and then silence, not denormals");
    }

    /// A stroke pushes a skin that is already moving: no reset, no step.
    #[test]
    fn a_roll_does_not_step() {
        let mut tom = Tom::new(SR, &LOW, 1);
        let (mut last, mut most) = (0.0, 0.0f32);
        for n in 0..24000 {
            if n % 3000 == 0 {
                tom.trigger(if n == 0 { 1.0 } else { 0.1 });
            }
            let x = tom.render();
            if n % 3000 < 3 && n > 0 {
                most = most.max((x - last).abs());
            }
            last = x;
        }
        assert!(most < 0.1, "a step of {most} V");
    }
}

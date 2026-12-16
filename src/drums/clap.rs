// Hand clap

use super::{accent_of, performance_gain, rc_coef};
use crate::rng::{range, seed, unipolar};

/// The hollow between two palms, Hz, and the 1/Q of the two filters it
/// passes. Every clap lands a little off it.
const HOLLOW_HZ: f32 = 1060.0;
const HOLLOW_DAMPING: [f32; 2] = [0.6, 1.6];
/// The slap of skin on skin, wider and an octave up.
const SLAP_HZ: f32 = 2150.0;
const SLAP_DAMPING: f32 = 0.68;
const SLAP: f32 = 0.39;
/// Seconds between palms, how far each may stray, and its time constant.
const GAP_S: f32 = 0.0115;
const STRAY_S: f32 = 0.0012;
const PALM_S: f32 = 0.009;
/// The room at mid decay: level and T60 of the hollow, then of the slap.
const ROOM: (f32, f32) = (0.24, 0.63);
const BRIGHT_ROOM: (f32, f32) = (0.48, 0.157);
const LEVEL: f32 = 10.5;

/// Three or four palms that never quite meet, then the room they stood in.
/// On the board an AN6912 comparator (IC29) restarts one fast discharge every
/// 10 ms or so into a BA662 OTA (IC30), and a slow one (C65 0.47 µF, R225 1 M)
/// leaves the reverb tail (SCHEMATIC, sheet 3). A real room swallows the highs
/// first, so here the two bands of the noise have a tail each. The hollow is
/// filtered twice: a clap has next to nothing under 250 Hz, and a gentler
/// skirt would carry hiss through the long tail. (Fitted to recordings of a
/// 909 and an 808.)
pub(super) struct Clap {
    sample_rate: f32,
    pub(super) rng: u32,
    /// When each palm lands, in samples after the hit, and how hard.
    palms: [(u32, f32); 4],
    count: usize,
    landed: usize,
    t: u32,
    pub(super) burst: f32,
    pub(super) tail: f32,
    bright_tail: f32,
    burst_coef: f32,
    tail_coef: f32,
    bright_coef: f32,
    hollow: [Band; 2],
    slap: Band,
    /// Softer hands slap less and wake less of the room.
    slap_gain: f32,
    room_gain: f32,
    gain: f32,
    pub(super) level: f32,
    pub(super) decay: f32,
}

impl Clap {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            rng: seed(39),
            palms: [(0, 0.0); 4],
            count: 0,
            landed: 0,
            t: 0,
            burst: 0.0,
            tail: 0.0,
            bright_tail: 0.0,
            burst_coef: rc_coef(PALM_S, sample_rate),
            tail_coef: 0.0,
            bright_coef: 0.0,
            hollow: HOLLOW_DAMPING.map(|k| Band::new(sample_rate, HOLLOW_HZ, k)),
            slap: Band::new(sample_rate, SLAP_HZ, SLAP_DAMPING),
            slap_gain: 0.0,
            room_gain: 0.0,
            gain: 0.0,
            level: 0.75,
            decay: 0.5,
        }
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        let accent = accent_of(vel);
        let rng = &mut self.rng;
        self.count = if unipolar(rng) < 0.4 { 4 } else { 3 };
        self.palms[0] = (0, 1.0);
        for i in 1..self.count {
            let at = i as f32 * GAP_S + range(rng, -STRAY_S, STRAY_S);
            // Up to 4 dB under the first; a fourth palm is a straggler.
            let db = if i < 3 { range(rng, -4.0, 0.0) } else { range(rng, -5.0, -2.0) };
            self.palms[i] = ((at * self.sample_rate) as u32, 10f32.powf(db / 20.0));
        }
        let hz = HOLLOW_HZ * range(rng, -0.08, 0.08).exp2();
        for (band, k) in self.hollow.iter_mut().zip(HOLLOW_DAMPING) {
            band.tune(self.sample_rate, hz, k);
        }
        self.landed = 0;
        self.t = 0;
        // Decay 0..1 is a third of the room to 1.7 times it, as it always was.
        let size = 0.3 + 1.4 * self.decay;
        self.tail_coef = rc_coef(ROOM.1 * size / 6.91, self.sample_rate);
        self.bright_coef = rc_coef(BRIGHT_ROOM.1 * size / 6.91, self.sample_rate);
        self.slap_gain = SLAP * (0.65 + 0.35 * accent);
        self.room_gain = 0.6 + 0.4 * accent;
        // Noise has the same power at every rate, so a band holds less of it at a high one.
        let gain = LEVEL * performance_gain(accent) * (self.sample_rate / 48000.0).sqrt();
        // The room still holds the clap before, at the strength that one had.
        if gain > 0.0 {
            self.tail *= self.gain / gain;
            self.bright_tail *= self.gain / gain;
        }
        self.gain = gain;
    }

    /// From the trigger on, until nothing can be heard.
    pub(super) fn is_ringing(&self) -> bool {
        self.landed < self.count || self.burst + self.tail > 1e-4
    }

    #[inline]
    pub(super) fn render(&mut self, noise: f32) -> f32 {
        if self.landed < self.count || self.burst + self.tail + self.bright_tail > 0.0 {
            self.sound(noise)
        } else {
            0.0
        }
    }

    /// Kept out of the board's loop, which the other drums share.
    #[inline(never)]
    fn sound(&mut self, noise: f32) -> f32 {
        if self.landed < self.count {
            if self.t >= self.palms[self.landed].0 {
                self.burst = self.palms[self.landed].1;
                self.landed += 1;
                if self.landed == self.count {
                    self.tail = self.tail.max(self.room_gain);
                    self.bright_tail = self.bright_tail.max(self.room_gain);
                }
            }
            self.t += 1;
        }
        let [first, second] = &mut self.hollow;
        let hollow = second.step(first.step(noise)) * (self.burst + ROOM.0 * self.tail);
        let slap = self.slap.step(noise) * self.slap_gain * (self.burst + BRIGHT_ROOM.0 * self.bright_tail);
        fade(&mut self.burst, self.burst_coef);
        fade(&mut self.tail, self.tail_coef);
        fade(&mut self.bright_tail, self.bright_coef);
        (hollow + slap) * self.gain * self.level
    }
}

/// One sample of an RC discharge, landing on zero at -120 dB.
#[inline]
fn fade(v: &mut f32, coef: f32) {
    *v = if *v > 1e-6 { *v * coef } else { 0.0 };
}

/// A two-pole band-pass (trapezoidal state-variable form, stable at every rate).
struct Band {
    g: f32,
    k: f32,
    a: f32,
    band: f32,
    low: f32,
}

impl Band {
    fn new(sample_rate: f32, hz: f32, damping: f32) -> Self {
        let mut it = Self { g: 0.0, k: 0.0, a: 0.0, band: 0.0, low: 0.0 };
        it.tune(sample_rate, hz, damping);
        it
    }

    /// `damping` is 1/Q. What rings in the filter goes on ringing.
    fn tune(&mut self, sample_rate: f32, hz: f32, damping: f32) {
        self.g = (std::f32::consts::PI * (hz / sample_rate).min(0.43)).tan();
        self.k = damping;
        self.a = 1.0 / (1.0 + self.g * (self.g + damping));
    }

    #[inline]
    fn step(&mut self, input: f32) -> f32 {
        let band = self.a * (self.band + self.g * (input - self.low));
        let low = self.low + self.g * band;
        self.band = 2.0 * band - self.band;
        self.low = 2.0 * low - self.low;
        band
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::bipolar;

    const SR: f32 = 48000.0;

    fn hit(clap: &mut Clap, noise: &mut u32, vel: f32, secs: f32) -> Vec<f32> {
        clap.trigger(vel);
        (0..(secs * SR) as usize).map(|_| clap.render(bipolar(noise))).collect()
    }

    #[test]
    fn three_or_four_palms_each_time_a_little_different() {
        let (mut clap, mut noise) = (Clap::new(SR), seed(1));
        let (mut counts, mut before) = ([0; 5], [(0, 0.0); 4]);
        for _ in 0..50 {
            hit(&mut clap, &mut noise, 1.0, 0.1);
            assert_eq!(clap.landed, clap.count);
            counts[clap.count] += 1;
            for i in 1..clap.count {
                let ms = clap.palms[i].0 as f32 / SR * 1000.0 - i as f32 * 11.5;
                assert!(ms.abs() < 1.3, "palm {i} is {ms} ms off");
            }
            assert_ne!(clap.palms, before);
            before = clap.palms;
        }
        assert!(counts[3] > 10 && counts[4] > 5, "{counts:?}");
    }

    /// Step to step, a high wave moves further than a low one of the same
    /// size, so this ratio falls as a sound gets darker.
    #[test]
    fn the_room_darkens() {
        let (mut clap, mut noise) = (Clap::new(SR), seed(2));
        let mut edge = [0.0; 2];
        for _ in 0..8 {
            let x = hit(&mut clap, &mut noise, 1.0, 1.5);
            for (e, from) in edge.iter_mut().zip([0.03, 0.2]) {
                let part = &x[(from * SR) as usize..((from + 0.05) * SR) as usize];
                let steps: f32 = part.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
                *e += steps / part.iter().map(|v| v * v).sum::<f32>();
            }
        }
        assert!(edge[1] < 0.6 * edge[0], "{edge:?}");
    }

    /// A very soft clap adds next to nothing, so the ring just goes on.
    #[test]
    fn a_soft_clap_leaves_the_room_of_a_hard_one() {
        let (mut clap, mut noise) = (Clap::new(SR), seed(4));
        let hard = hit(&mut clap, &mut noise, 1.0, 0.1);
        let soft = hit(&mut clap, &mut noise, 0.02, 0.02);
        let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let (before, after) = (energy(&hard[hard.len() - soft.len()..]), energy(&soft));
        assert!(after > 0.1 * before, "{before} falls to {after}");
    }

    #[test]
    fn it_rings_from_the_trigger_on() {
        let mut clap = Clap::new(SR);
        assert!(!clap.is_ringing());
        clap.trigger(1.0);
        assert!(clap.is_ringing());
        hit(&mut clap, &mut seed(5), 1.0, 2.0);
        assert!(!clap.is_ringing());
    }

    #[test]
    fn it_ends_in_silence() {
        let (mut clap, mut noise) = (Clap::new(SR), seed(3));
        clap.decay = 1.0;
        let x = hit(&mut clap, &mut noise, 1.0, 4.0);
        assert!(x[..4800].iter().any(|v| v.abs() > 0.05));
        assert!(x[x.len() - 100..].iter().all(|&v| v == 0.0));
    }
}

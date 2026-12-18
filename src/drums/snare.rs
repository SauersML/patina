// Snare drum

use super::{accent_of, fade, knob, performance_gain, rc_coef, vca, Carry, TwoPole};
use crate::adaa::AdaaTanh;
use std::f32::consts::TAU;

/// Snare shell frequency ratio. The two triangle-core VCOs (IC37/IC38 on
/// the voicing board) run at f2/f1 = C69/C71 = 0.01 µF / 0.0068 µF = 1.47,
/// with equal 100 kΩ integrator resistors (R269/R273) so oscillation
/// frequency tracks 1/C (SCHEMATIC, TR-909 service notes sheet 3 /
/// voicing board PCB 2291084903). VCO-1 (larger cap) is the lower tone.
pub(super) const SNARE_SHELL_RATIO: f32 = 0.01 / 0.0068; // = 1.4706…

/// Lower-shell frequency with TUNE all the way down (DERIVED: 180 Hz at
/// the default knob, the documented VCO-1 fundamental).
pub(super) const SNARE_SHELL_BASE_HZ: f32 = 150.0;

/// The 909 snare: two oscillators reset by the trigger, their pitch bending
/// down onto the shell's, and the wires as noise in two bands with a hole
/// between them where a snare has little. Levels per octave and decays are
/// fitted to recordings of a 909 (docs/tr909-circuit-reference.md,
/// section 3): the drum is gone in 0.15 s, the wires ring twice as long.
pub(super) struct Snare {
    sample_rate: f32,
    phase1: f32,
    phase2: f32,
    bend: f32,
    bend_coef: f32,
    bite: f32,
    bite_coef: f32,
    pub(super) amp: f32, // the shells' VCA cap
    amp_coef: f32,
    pub(super) noise_env: f32,
    noise_coef: f32,
    noise_lp: f32,
    noise_low: f32,
    low_k: f32,
    snap: TwoPole,
    top: TwoPole,
    /// Noise has the same power at every rate, so at a high one less of it
    /// falls where the wires are.
    noise_gain: f32,
    accent: f32,
    shaper: AdaaTanh,
    carry: Carry,
    // What TUNE and TONE come to
    f0: f32,
    tone_k: f32,
    // Panel
    pub(super) level: f32,
    pub(super) tune: f32,
    pub(super) tone: f32,
    pub(super) snappy: f32,
    pub(super) decay: f32,
}

impl Snare {
    pub(super) fn new(sample_rate: f32) -> Self {
        let mut snare = Self {
            sample_rate,
            phase1: 0.0,
            phase2: 0.0,
            bend: 0.0,
            bend_coef: rc_coef(0.009, sample_rate),
            bite: 0.0,
            bite_coef: rc_coef(0.004, sample_rate),
            amp: 0.0,
            amp_coef: 0.0,
            noise_env: 0.0,
            noise_coef: 0.0,
            noise_lp: 0.0,
            noise_low: 0.0,
            low_k: 1.0 - (-TAU * 500.0 / sample_rate).exp(),
            snap: TwoPole::new(sample_rate, 4000.0, 1.0),
            // Recorded 909 snares have little above 11 kHz
            top: TwoPole::new(sample_rate, 9000.0, 1.0),
            noise_gain: (sample_rate / 48000.0).sqrt(),
            accent: 0.0,
            shaper: AdaaTanh::new(),
            carry: Carry::new(sample_rate),
            f0: 0.0,
            tone_k: 0.0,
            level: 0.75,
            tune: 0.0,
            tone: 0.0,
            snappy: 0.6,
            decay: 0.5,
        };
        snare.set_tune(0.4);
        snare.set_tone(0.5);
        snare
    }

    /// TUNE moves both shells, 150 to 225 Hz for the lower one.
    pub(super) fn set_tune(&mut self, v: f32) {
        let v = knob(self.tune, v);
        if v == self.tune {
            return;
        }
        self.tune = v;
        self.f0 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * self.tune);
    }

    /// TONE darkens the wires: a low-pass from 1.8 to 12 kHz.
    pub(super) fn set_tone(&mut self, v: f32) {
        let v = knob(self.tone, v);
        if v == self.tone {
            return;
        }
        self.tone = v;
        self.open_the_wires();
    }

    /// Strength rides the tone: a ghost note's wires are darker, not only
    /// quieter, so a fading roll reads as a drummer and not as a fader (CHOICE).
    fn open_the_wires(&mut self) {
        let tone = self.tone * (0.5 + 0.5 * self.accent);
        let hz = 1800.0 * (12000.0f32 / 1800.0).powf(tone);
        self.tone_k = 1.0 - (-TAU * hz / self.sample_rate).exp();
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        self.open_the_wires();
        self.carry.catch();
        // The trigger resets both oscillators, so their attacks stay in step.
        self.phase1 = 0.0;
        self.phase2 = 0.0;
        self.bend = 0.25 + 0.25 * self.accent;
        self.bite = 1.5 * self.accent * self.accent;
        self.amp = 0.55 + 0.45 * self.accent;
        self.amp_coef = rc_coef((0.09 + 0.18 * self.decay) / 6.91, self.sample_rate);
        self.noise_env = (0.5 + 0.5 * self.accent) * self.snappy;
        self.noise_coef = rc_coef((0.10 + 0.40 * self.decay) / 6.91, self.sample_rate);
        self.shaper.seed(0.0);
    }

    #[inline]
    pub(super) fn render(&mut self, noise: f32) -> f32 {
        if self.amp < 1e-4 && self.noise_env < 1e-4 {
            (self.amp, self.noise_env) = (0.0, 0.0);
            return self.carry.step(0.0);
        }
        fade(&mut self.bend, self.bend_coef);
        let f = self.f0 * (1.0 + self.bend) / self.sample_rate;
        self.phase1 = (self.phase1 + f).fract();
        self.phase2 = (self.phase2 + f * SNARE_SHELL_RATIO).fract();
        fade(&mut self.amp, self.amp_coef);
        fade(&mut self.bite, self.bite_coef);
        let shells = 0.72 * (self.phase1 * TAU).sin() + 0.5 * (self.phase2 * TAU).sin();
        let drum = shells * vca(self.amp) * (1.0 + self.bite);

        fade(&mut self.noise_env, self.noise_coef);
        self.noise_lp += self.tone_k * (self.top.process(noise * self.noise_gain).0 - self.noise_lp);
        self.noise_low += self.low_k * (self.noise_lp - self.noise_low);
        let rattle = 1.2 * (self.noise_lp - self.noise_low) + 2.0 * self.snap.process(self.noise_lp).1;

        let gain = 0.9 + 0.5 * self.accent;
        let shaped = self.shaper.process((drum + rattle * self.noise_env) * gain);
        self.carry.step(shaped * 3.5 / gain.sqrt() * self.level * performance_gain(self.accent))
    }
}

#[cfg(test)]
mod tests {
    use crate::drums::{DrumMachine, DrumVoice};

    const SR: f32 = 48000.0;

    fn hit(vel: f32) -> Vec<f32> {
        roll(SR, vel, 1)
    }

    /// So many hits, half a second each.
    fn roll(sr: f32, vel: f32, hits: usize) -> Vec<f32> {
        let mut dm = DrumMachine::new(sr);
        let mut x = Vec::new();
        for _ in 0..hits {
            dm.trigger(DrumVoice::Snare, vel);
            x.extend((0..sr as usize / 2).map(|_| dm.render_next().0));
        }
        x
    }

    /// Energy in the octave around `hz`, in dB (a two-pole band-pass).
    fn octave(x: &[f32], hz: f32) -> f32 {
        octave_at(SR, x, hz)
    }

    fn octave_at(sr: f32, x: &[f32], hz: f32) -> f32 {
        let g = (std::f32::consts::PI * hz / sr).tan();
        let k = std::f32::consts::FRAC_1_SQRT_2;
        let a = 1.0 / (1.0 + g * (g + k));
        let (mut band, mut low, mut sum) = (0.0f32, 0.0f32, 0.0f32);
        for &v in x {
            let high = (v - low - (g + k) * band) * a;
            let b = band + g * high;
            let l = low + g * b;
            sum += (b * k).powi(2);
            band = b + g * high;
            low = l + g * b;
        }
        10.0 * sum.log10()
    }

    /// A recorded 909 has its wires at 4 to 8 kHz and a hole at 1 to 2 kHz.
    /// Noise that peaks in the hole is what a cardboard box sounds like.
    #[test]
    fn the_wires_sit_above_the_hole() {
        let x = hit(1.0);
        let (hole, wires) = (octave(&x, 1400.0), octave(&x, 7000.0));
        assert!(wires > hole + 1.5, "1.4 kHz at {hole:.1} dB, 7 kHz at {wires:.1} dB");
        assert!(octave(&x, 200.0) > wires, "and the drum is still the loudest");
    }

    /// White noise spreads thinner at a high rate; the wires must not.
    #[test]
    fn the_wires_are_as_loud_at_every_rate() {
        // Twice the samples in the same time is 3 dB more sum
        let wires = |sr: f32| octave_at(sr, &roll(sr, 1.0, 8), 6000.0) - 10.0 * (sr / SR).log10();
        let (now, twice) = (wires(SR), wires(2.0 * SR));
        assert!((twice - now).abs() < 1.5, "{now:.1} dB at 48 kHz, {twice:.1} at 96");
    }

    /// The same noise in both, so only the strength differs.
    #[test]
    fn a_soft_hit_has_darker_wires() {
        let slope = |vel| {
            let x = hit(vel);
            octave(&x[2400..], 9000.0) - octave(&x[2400..], 3000.0)
        };
        let (soft, hard) = (slope(0.3), slope(1.0));
        assert!(hard > soft + 0.5, "9 against 3 kHz: soft {soft:.1} dB, hard {hard:.1}");
    }

    /// The drum stops well before its wires do.
    #[test]
    fn the_wires_outlast_the_drum() {
        let x = hit(1.0);
        let (early, late) = (&x[960..2880], &x[7200..9120]); // 20..60 ms, 150..190 ms
        let fall = |hz| octave(early, hz) - octave(late, hz);
        assert!(fall(200.0) > fall(7000.0) + 20.0, "drum {:.1} dB, wires {:.1} dB", fall(200.0), fall(7000.0));
    }

    /// A roll restarts the drum while it rings, and must not step.
    #[test]
    fn a_roll_does_not_step() {
        for again in (1200..1800).step_by(20) {
            let mut dm = DrumMachine::new(SR);
            dm.set_sd_snappy(0.0);
            dm.trigger(DrumVoice::Snare, 1.0);
            let mut last = 0.0;
            for n in 0..again + 100 {
                if n == again {
                    dm.trigger(DrumVoice::Snare, 1.0);
                }
                let x = dm.render_next().0;
                assert!((x - last).abs() < 0.6, "a step of {} V at sample {n}, hit again at {again}", x - last);
                last = x;
            }
        }
    }
}

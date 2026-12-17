// Bass drum

use super::{accent_of, fade, knob, performance_gain, rc_coef, white};
use crate::adaa::AdaaTanh;
use std::f32::consts::TAU;

/// The 909 kick, in the board's own order: an oscillator whose pitch falls
/// from a trigger-charged cap, a shaper that bites hard on the first
/// cycles, a VCA that saturates (so the drum holds, then lets go), and a
/// click made of the trigger pulse and low-passed noise. Figures and
/// sources: docs/tr909-circuit-reference.md, section 2.
///
/// The accent does more than raise the level. A soft hit leaves the VCA
/// unsaturated, so it has no hold, falls from a lower pitch, and has hardly
/// any bite or click.
pub(super) struct Kick {
    sample_rate: f32,
    phase: f32,
    since: f32,          // seconds since the trigger
    pub(super) amp: f32, // the VCA's cap (C8), 0..1
    amp_coef: f32,
    sweep_env: [f32; 2], // the pitch cap (C9), 0..1, in its two stages
    sweep_coef: [f32; 2],
    sweep_x: f32, // continuous glide progress, 0..1 (1 = landed)
    bite: f32,
    bite_coef: f32,
    pub(super) click: f32, // the click's VCA
    click_coef: f32,
    pulse: f32,
    pulse_coef: f32,
    click_lp: [f32; 2],
    click_k: f32,
    seed: u32,
    accent: f32, // trigger voltage this hit, 0..1
    last: f32,
    carry: f32, // what the previous hit was still playing
    carry_coef: f32,
    shaper: AdaaTanh,
    // What the knobs and the accent come to, computed when they change
    f0: f32,
    gain: f32,
    bias: f32,
    bias_out: f32,
    makeup: f32,
    // Panel
    pub(super) level: f32,
    pub(super) tune: f32,
    pub(super) attack: f32,
    pub(super) decay: f32,
    pub(super) sweep: f32,
    pub(super) sweep_time: f32,  // seconds; 0 = the 909's own fall
    pub(super) sweep_curve: f32, // -1..1; 0 = linear in octaves
    pub(super) sweep_power: f32, // cached curve_power(sweep_curve)
    pub(super) drive: f32,
}

/// TRIG stays high this long and keeps the pitch cap charged.
const TRIGGER_S: f32 = 0.002;
/// The stock fall starts at the published 262 Hz over 52.6: f0 * (1 + 4 e),
/// with e going from 1 to 0.
const SWEEP_DEPTH: f32 = 4.0;
/// How e falls (CHOICE; published is one stage of 13 ms): most of it at once,
/// the rest slowly. With 13 ms the bass comes so late that over a held bass
/// a body feels the hit up to 31 ms after the beat, with this up to 16.
const SWEEP_S: [f32; 2] = [0.003, 0.020];
const SWEEP_SHARE: [f32; 2] = [0.8, 0.2];
/// The cap voltage below which the VCA is shut (-125 dB).
const SHUT: f32 = 1e-4;

impl Kick {
    pub(super) fn new(sample_rate: f32) -> Self {
        let mut kick = Self {
            sample_rate,
            phase: 0.0,
            since: 0.0,
            amp: 0.0,
            amp_coef: 0.0,
            sweep_env: [0.0; 2],
            sweep_coef: SWEEP_S.map(|s| rc_coef(s, sample_rate)),
            sweep_x: 1.0,
            bite: 0.0,
            bite_coef: rc_coef(0.006, sample_rate),
            click: 0.0,
            click_coef: rc_coef(0.0025, sample_rate),
            pulse: 0.0,
            pulse_coef: rc_coef(0.00012, sample_rate),
            click_lp: [0.0; 2],
            click_k: 1.0 - (-TAU * 6000.0 / sample_rate).exp(),
            seed: 0x4daf_7183,
            accent: 0.0,
            last: 0.0,
            carry: 0.0,
            carry_coef: rc_coef(0.0005, sample_rate),
            shaper: AdaaTanh::new(),
            f0: 0.0,
            gain: 0.0,
            bias: 0.0,
            bias_out: 0.0,
            makeup: 0.0,
            level: 0.8,
            tune: 0.0,
            attack: 0.5,
            decay: 0.45,
            sweep: 0.5,
            sweep_time: 0.0,
            sweep_curve: 0.0,
            sweep_power: 1.0,
            drive: 0.0,
        };
        kick.set_tune(0.35);
        kick.set_drive(0.25);
        kick
    }

    /// TUNE: the pitch the drum settles on, 42 to 88 Hz.
    pub(super) fn set_tune(&mut self, v: f32) {
        let v = knob(self.tune, v);
        if v == self.tune {
            return;
        }
        self.tune = v;
        self.f0 = 42.0 * (88.0f32 / 42.0).powf(self.tune);
    }

    /// DRIVE: how far into the diode curve the drum swings (CHOICE, a mixer
    /// channel pushed).
    pub(super) fn set_drive(&mut self, v: f32) {
        let v = knob(self.drive, v);
        if v == self.drive {
            return;
        }
        self.drive = v;
        self.bias_stage();
    }

    /// DRIVE and the accent set the gain into the shaper. The slight bias
    /// gives the even harmonics of a single-ended stage and is taken off
    /// again; makeup keeps DRIVE about character, not loudness.
    fn bias_stage(&mut self) {
        self.gain = 0.55 * 16.0f32.powf(self.drive) * (0.8 + 0.4 * self.accent);
        self.bias = 0.06 * self.gain.min(3.0);
        self.bias_out = self.bias.tanh();
        self.makeup = 5.2 / self.gain.max(1.0).powf(0.38) / self.gain.clamp(0.25, 1.0);
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        let hard = self.accent * self.accent;
        // The trigger resets the oscillator, so every hit starts alike. What
        // was still ringing fades within a millisecond instead of stepping.
        self.phase = 0.0;
        self.since = 0.0;
        self.carry = self.last;
        self.amp = 0.55 + 0.45 * self.accent;
        // DECAY: C8 0.33 µF through R58 47 k and VR5 0 to 1 M makes a T60 of
        // 0.11 to 2.4 s (DERIVED).
        let t60 = 0.10 * 25.0f32.powf(self.decay);
        self.amp_coef = rc_coef(t60 / 6.91, self.sample_rate);
        self.sweep_env = SWEEP_SHARE;
        self.sweep_x = 0.0;
        self.bite = 4.0 * self.attack * hard;
        self.click = self.attack * (0.12 + 0.88 * hard);
        self.pulse = self.click;
        self.bias_stage();
        // The old drum fades in `carry`; the shaper must not average it in too.
        self.shaper.seed(self.bias);
    }

    /// The oscillator's pitch now, in Hz.
    #[inline]
    fn pitch(&mut self) -> f32 {
        let f0 = self.f0;
        if self.sweep_time <= 0.0 {
            if self.since > TRIGGER_S {
                fade(&mut self.sweep_env[0], self.sweep_coef[0]);
                fade(&mut self.sweep_env[1], self.sweep_coef[1]);
            }
            let depth = SWEEP_DEPTH * 2.0 * self.sweep * (0.7 + 0.3 * self.accent);
            f0 * (1.0 + depth * (self.sweep_env[0] + self.sweep_env[1]))
        } else if self.sweep_x < 1.0 {
            // Continuous octave-space pitch glide (CHOICE): starts 4 * sweep
            // octaves above f0 (0..4 octaves = 1x..16x; 0.5 = 2 oct = 4x)
            // and lands cleanly on f0 after sweep_time seconds along
            // (1 - x)^power, then holds f0.
            let off = 4.0 * self.sweep * (1.0 - self.sweep_x).powf(self.sweep_power);
            let inc = 1.0 / (self.sweep_time.max(1e-4) * self.sample_rate);
            self.sweep_x = (self.sweep_x + inc).min(1.0);
            (f0 * off.exp2()).min(0.45 * self.sample_rate)
        } else {
            f0
        }
    }

    #[inline]
    pub(super) fn render(&mut self) -> f32 {
        if self.amp < SHUT {
            self.amp = 0.0;
            self.last = 0.0;
            return 0.0;
        }
        self.phase = (self.phase + self.pitch() / self.sample_rate).fract();
        self.since += 1.0 / self.sample_rate;

        // The VCA is a saturated transistor: wide open while its cap is
        // full, then closing fast as the cap nears the base-emitter drop.
        self.amp *= self.amp_coef;
        let base = 4.5 * self.amp * self.amp / (self.amp + 0.08);
        let vca = base / (1.0 + base * base).sqrt();
        fade(&mut self.bite, self.bite_coef);
        let shell = (self.phase * TAU).sin() * vca * (1.0 + self.bite);

        let mut click = 0.0;
        if self.click > 0.0 {
            fade(&mut self.pulse, self.pulse_coef);
            fade(&mut self.click, self.click_coef);
            let edge = 6.0 * white(&mut self.seed) * self.click + 5.0 * self.pulse;
            self.click_lp[0] += self.click_k * (edge - self.click_lp[0]);
            self.click_lp[1] += self.click_k * (self.click_lp[0] - self.click_lp[1]);
            click = self.click_lp[1];
        }

        let driven = (shell + click) * self.gain + self.bias;
        let shaped = self.shaper.process(driven) - self.bias_out;
        fade(&mut self.carry, self.carry_coef);
        self.last = shaped * self.makeup * self.level * performance_gain(self.accent) + self.carry;
        self.last
    }
}

#[cfg(test)]
mod tests {
    use crate::drums::{DrumMachine, DrumVoice};

    const SR: f32 = 48000.0;

    fn hit(vel: f32) -> Vec<f32> {
        let mut dm = DrumMachine::new(SR);
        dm.trigger(DrumVoice::Kick, vel);
        (0..SR as usize / 2).map(|_| dm.render_next().0).collect()
    }

    fn rms(x: &[f32], from_ms: f32, to_ms: f32) -> f32 {
        let x = &x[(from_ms * SR / 1000.0) as usize..(to_ms * SR / 1000.0) as usize];
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Share of the energy above `hz` (two one-pole high-passes), in dB.
    fn above(x: &[f32], hz: f32) -> f32 {
        let k = 1.0 - (-std::f32::consts::TAU * hz / SR).exp();
        let (mut a, mut b, mut high) = (0.0, 0.0, 0.0);
        for &v in x {
            a += k * (v - a);
            b += k * (v - a - b);
            high += (v - a - b).powi(2);
        }
        10.0 * (high / x.iter().map(|v| v * v).sum::<f32>()).log10()
    }

    /// Most of the fall is over within 10 ms but the pitch hasn't landed yet;
    /// the level holds past 60 ms, then lets go.
    #[test]
    fn the_kick_falls_holds_and_lets_go() {
        let x = hit(1.0);
        let ups: Vec<f32> = (1..x.len()).filter(|&i| x[i - 1] <= 0.0 && x[i] > 0.0).map(|i| i as f32 / SR).collect();
        let hz = |t: f32| ups.windows(2).find(|w| w[1] > t).map(|w| 1.0 / (w[1] - w[0])).unwrap();
        assert!((95.0..135.0).contains(&hz(0.010)), "{} Hz at 10 ms", hz(0.010));
        assert!((50.0..60.0).contains(&hz(0.090)), "{} Hz at 90 ms", hz(0.090));
        let db = |a, b| 20.0 * (rms(&x, a, b) / rms(&x, 5.0, 25.0)).log10();
        assert!(db(45.0, 70.0) > -4.0, "the drum should hold: {} dB", db(45.0, 70.0));
        assert!(db(200.0, 220.0) < -18.0, "and let go: {} dB", db(200.0, 220.0));
    }

    /// A soft kick is another sound: no edge, and it fades from the start.
    #[test]
    fn a_soft_kick_is_not_a_quiet_hard_one() {
        let (hard, soft) = (hit(1.0), hit(0.3));
        assert!(above(&hard, 2000.0) > -36.0, "no attack: {} dB", above(&hard, 2000.0));
        assert!(above(&soft, 2000.0) < above(&hard, 2000.0) - 3.0);
        let held = |x: &[f32]| rms(x, 80.0, 100.0) / rms(x, 5.0, 25.0);
        let (soft, hard) = (held(&soft), held(&hard));
        assert!(soft < 0.9 * hard, "a soft hit holds {soft}, a hard one {hard}");
    }

    /// Restarting under a ringing drum must not step, wherever in its cycle
    /// the new hit falls.
    #[test]
    fn a_retriggered_kick_does_not_step() {
        for again in (1500..3000).step_by(50) {
            let mut dm = DrumMachine::new(SR);
            dm.set_bd_attack(0.0);
            dm.trigger(DrumVoice::Kick, 1.0);
            let mut last = 0.0;
            for n in 0..again + 100 {
                if n == again {
                    dm.trigger(DrumVoice::Kick, 1.0);
                }
                let x = dm.render_next().0;
                assert!((x - last).abs() < 0.35, "a step of {} V at sample {n}, hit again at {again}", x - last);
                last = x;
            }
        }
    }
}

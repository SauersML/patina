// Bass drum

use super::{accent_of, performance_gain, rc_coef, white, Ring};
use crate::adaa::AdaaTanh;

/// The 909 kick: a swept, kicked resonator into a waveshaper into a VCA.
///
/// The shell is modeled as the ringing mode of the bridged-T (a damped
/// sinusoid whose instantaneous frequency follows the pitch-envelope
/// transistor). Two RC discharges shape the sweep, as on the board: a fast
/// one (the "impact", ~4 ms) and a slower settling one (~45 ms). The
/// waveshaper AFTER the resonator is what turns the hottest early cycles
/// into the knock — by the tail the level has fallen out of the diode
/// knee and the sub ring is nearly pure. DRIVE moves the operating point:
/// below stock the shaper barely engages (clean deep sub the hardware
/// can't quite do), above stock every cycle folds (distorted techno kick).
pub(super) struct Kick {
    sample_rate: f32,
    phase: f32,
    pub(super) amp: f32, // shell envelope, 0..1
    amp_coef: f32,
    sweep_fast: f32, // pitch-envelope caps, 0..1 each
    sweep_slow: f32,
    sweep_x: f32, // continuous glide progress, 0..1 (1 = landed)
    pub(super) click: f32, // click resonator envelope
    beater: [Ring; 3],
    felt_lp: f32,
    felt_seed: u32,
    accent: f32,  // trigger voltage this hit, 0..1
    t_since: f32, // seconds since trigger (for the short anti-thump ramp)
    shaper: AdaaTanh,
    // Panel
    pub(super) level: f32,
    pub(super) tune: f32,
    pub(super) attack: f32,
    pub(super) decay: f32,
    pub(super) sweep: f32,
    pub(super) sweep_time: f32,  // seconds; 0 = stock 909 dual-RC (4 ms / 45 ms)
    pub(super) sweep_curve: f32, // -1..1; 0 = linear in octaves
    pub(super) sweep_power: f32, // cached curve_power(sweep_curve)
    pub(super) drive: f32,
}

impl Kick {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            phase: 0.0,
            amp: 0.0,
            amp_coef: 0.0,
            sweep_fast: 0.0,
            sweep_slow: 0.0,
            sweep_x: 1.0,
            click: 0.0,
            beater: [Ring::default(); 3],
            felt_lp: 0.0,
            felt_seed: 0x4daf_7183,
            accent: 0.0,
            t_since: 1.0,
            shaper: AdaaTanh::new(),
            level: 0.8,
            tune: 0.35,
            attack: 0.5,
            decay: 0.45,
            sweep: 0.5,
            sweep_time: 0.0,
            sweep_curve: 0.0,
            sweep_power: 1.0,
            drive: 0.25,
        }
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        // The trigger pulse dumps into the bridged-T: the ring restarts
        // from a defined phase every hit — the 909's machine-tight attack
        // (unlike an 808 rung mid-swing)
        self.phase = 0.0;
        self.amp = 0.55 + 0.45 * self.accent;
        // Decay: stock panel spans ~0.1 s to ~0.5 s of T60; the top half
        // of our extended knob stretches to 2.5 s (CHOICE: rumble kicks)
        let t60 = 0.10 * 25.0f32.powf(self.decay);
        self.amp_coef = rc_coef(t60 / 6.91, self.sample_rate);
        self.sweep_fast = 1.0;
        self.sweep_slow = 1.0;
        self.sweep_x = 0.0;
        // Click path: the attack knob's transient burst. Quadratic in the
        // accent so ghost kicks are nearly clickless — low stick energy
        // excites the shell, not the beater snap. This is what lets a
        // velocity-ramped kick figure read as a player easing off.
        self.click = self.attack * (0.12 + 0.88 * self.accent * self.accent);
        // Drum head flexure, shell knock, then a much shorter beater mode.
        // These and the wire modes below are voicing choices, not claims
        // about the circuit. Low orders scale with the shell tuning.
        let base = 42.0 * (88.0f32 / 42.0).powf(self.tune);
        self.beater = [
            Ring::new(self.sample_rate, base * 2.14, 0.081),
            Ring::new(self.sample_rate, base * 4.23, 0.041),
            Ring::new(self.sample_rate, 840.0 + 320.0 * self.accent, 0.014),
        ];
        for mode in &mut self.beater {
            mode.step(self.click);
        }
        self.felt_lp = 0.0;
        self.t_since = 0.0;
    }

    #[inline]
    pub(super) fn render(&mut self) -> f32 {
        if self.amp < 1e-5 && self.click < 1e-5 {
            return 0.0;
        }
        self.t_since += 1.0 / self.sample_rate;

        // Shell frequency. On the board the resonator is a twin-T tank
        // (C1 0.068 µF) whose charge current is set by TUNE (VR2 100 kΩ(A))
        // through C9 0.33 µF — the cap Roland enlarged from 0.22 µF after
        // S/N 381500 "for expanding the TUNE range" (SCHEMATIC, Change
        // Information). No absolute Hz is printed, so the ~42–88 Hz span is
        // DERIVED (measured 909 fundamental, trimmed by ear). The two
        // pitch-envelope discharges ride on top; SWEEP scales their depth
        // (0.5 = stock). The 4 ms / 45 ms pair is DERIVED, bracketed by the
        // documented accent/trigger envelope shapes F1–F3 (2–4.5 ms attack,
        // 5–25 ms total, service notes sheet 3).
        let f0 = 42.0 * (88.0f32 / 42.0).powf(self.tune);
        let f = if self.sweep_time <= 0.0 {
            let depth = self.sweep * 2.0; // 0.5 -> 1.0 = stock depths
            self.sweep_fast *= rc_coef(0.004, self.sample_rate);
            self.sweep_slow *= rc_coef(0.045, self.sample_rate);
            f0 * (1.0 + depth * (2.2 * self.sweep_fast + 0.55 * self.sweep_slow))
        } else if self.sweep_x < 1.0 {
            // Continuous octave-space pitch glide (CHOICE): starts 4 * sweep
            // octaves above f0 (0..4 octaves = 1x..16x; 0.5 = 2 oct = 4x,
            // matching stock 3.75x within a semitone) and lands cleanly on f0
            // after sweep_time seconds along (1 - x)^power, then holds f0.
            let off = 4.0 * self.sweep * (1.0 - self.sweep_x).powf(self.sweep_power);
            let inc = 1.0 / (self.sweep_time.max(1e-4) * self.sample_rate);
            self.sweep_x = (self.sweep_x + inc).min(1.0);
            (f0 * off.exp2()).min(0.45 * self.sample_rate)
        } else {
            f0
        };

        self.phase += f / self.sample_rate;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.amp *= self.amp_coef;
        // A ~0.4 ms rise so the VCA doesn't step (the hardware trigger
        // shaping does the same); the audible snap comes from the click
        let ramp = (self.t_since / 0.0004).min(1.0);
        let shell = (self.phase * std::f32::consts::TAU).sin() * self.amp * ramp;

        // The beater is a short, filtered scrape on the head, not the
        // same 1.7 kHz sine ping every time. A hard hit reveals more edge.
        self.click *= rc_coef(0.0021, self.sample_rate);
        let knock = 0.39 * self.beater[0].step(0.0)
            + 0.32 * self.beater[1].step(0.0)
            + 0.22 * self.beater[2].step(0.0);
        let felt = white(&mut self.felt_seed);
        self.felt_lp += (1.0 - rc_coef(0.00009, self.sample_rate)) * (felt - self.felt_lp);
        let click = (knock + self.felt_lp * self.click * (0.6 + self.accent)) * ramp;

        // Waveshaper: DRIVE sets how far into the diode/transistor curve
        // the shell swings. Accent-hot hits push deeper (SCHEMATIC: the
        // accent voltage raises the level INTO the shaper, not after it).
        // Slight positive bias -> even harmonics, like the single-ended
        // stage; the bias is removed after so no DC reaches the VCA.
        let gain = 0.55 * 16.0f32.powf(self.drive) * (0.8 + 0.4 * self.accent);
        let x = (shell + click * 0.7) * gain + 0.06 * gain.min(3.0);
        let shaped = self.shaper.process(x) - (0.06 * gain.min(3.0)).tanh();

        // Back to volts; makeup keeps DRIVE about character, not loudness
        let v = shaped * 8.0 / gain.max(1.0).sqrt() / gain.min(1.0).max(0.25);
        v * self.level * performance_gain(self.accent)
    }
}

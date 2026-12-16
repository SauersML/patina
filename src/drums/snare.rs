// Snare drum

use super::{accent_of, performance_gain, rc_coef, Ring};
use crate::adaa::AdaaTanh;

/// Snare shell frequency ratio. The two triangle-core VCOs (IC37/IC38 on
/// the voicing board) run at f2/f1 = C69/C71 = 0.01 µF / 0.0068 µF = 1.47,
/// with equal 100 kΩ integrator resistors (R269/R273) so oscillation
/// frequency tracks 1/C (SCHEMATIC, TR-909 service notes sheet 3 /
/// voicing board PCB 2291084903). VCO-1 (larger cap) is the lower tone.
pub(super) const SNARE_SHELL_RATIO: f32 = 0.01 / 0.0068; // = 1.4706…

/// Lower-shell frequency at panel-center TUNE (DERIVED: within the service
/// tolerance of the documented ~180 Hz VCO-1 fundamental; the upper shell
/// then lands at ~265 Hz via SNARE_SHELL_RATIO).
pub(super) const SNARE_SHELL_BASE_HZ: f32 = 150.0;

/// Two detuned shells plus a filtered, enveloped noise path.
pub(super) struct Snare {
    sample_rate: f32,
    phase1: f32,
    phase2: f32,
    head: [Ring; 3],
    wires: [Ring; 3],
    wire_rise: f32,
    pub(super) amp: f32,
    amp_coef: f32,
    rise: f32,
    stroke: usize,
    bend: f32, // onset pitch bend cap
    pub(super) noise_env: f32,
    noise_coef: f32,
    noise_lp: f32,
    noise_hp: f32,
    accent: f32,
    shaper: AdaaTanh,
    pub(super) level: f32,
    pub(super) tune: f32,
    pub(super) tone: f32,
    pub(super) snappy: f32,
    pub(super) decay: f32,
}

impl Snare {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            phase1: 0.0,
            rise: 0.0,
            stroke: 0,
            phase2: 0.31,
            head: [Ring::default(); 3],
            wires: [Ring::default(); 3],
            wire_rise: 0.0,
            amp: 0.0,
            amp_coef: 0.0,
            bend: 0.0,
            noise_env: 0.0,
            noise_coef: 0.0,
            noise_lp: 0.0,
            noise_hp: 0.0,
            accent: 0.0,
            shaper: AdaaTanh::new(),
            level: 0.75,
            tune: 0.4,
            tone: 0.5,
            snappy: 0.6,
            decay: 0.5,
        }
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        self.phase1 = 0.0;
        // Small, repeatable strike-position differences on rolls; keep
        // the shell frequencies fixed and the first hit at nominal phase.
        self.phase2 = [0.31, 0.277, 0.339, 0.294, 0.322][self.stroke];
        self.stroke = (self.stroke + 1) % 5;
        self.rise = 0.0;
        self.wire_rise = 0.0;
        let sr = self.sample_rate;
        let f0 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * self.tune);
        let decay = 0.75 + 0.50 * self.decay;
        self.head = [
            Ring::new(sr, 2.14 * f0, 0.087 * decay),
            Ring::new(sr, 2.65 * f0, 0.060 * decay),
            Ring::new(sr, 3.60 * f0, 0.038 * decay),
        ];
        let contact = self.phase2 - 0.31;
        for (mode, weight) in self.head.iter_mut().zip([0.40 + contact, 0.31, 0.24 - contact]) {
            mode.step(weight * (0.36 + self.accent * 0.64));
        }
        self.wires = [
            Ring::new(sr, 1180.0, 0.011),
            Ring::new(sr, 2190.0, 0.007),
            Ring::new(sr, 3670.0, 0.005),
        ];
        self.amp = 0.55 + 0.45 * self.accent;
        // Shell T60 ~60..180 ms across the extended decay knob
        let t60 = 0.06 + 0.12 * self.decay;
        self.amp_coef = rc_coef(t60 / 6.91, self.sample_rate);
        self.bend = 0.50 + 0.50 * self.accent;
        self.noise_env = (0.5 + 0.5 * self.accent) * self.snappy;
        // Noise T60 ~90..420 ms
        let noise_t60 = 0.09 + 0.33 * self.decay;
        self.noise_coef = rc_coef(noise_t60 / 6.91, self.sample_rate);
    }

    #[inline]
    pub(super) fn render(&mut self, noise: f32) -> f32 {
        if self.amp < 1e-5 && self.noise_env < 1e-5 {
            return 0.0;
        }
        // Shells: two triangle-core VCOs whose ratio is fixed by the timing
        // caps (SNARE_SHELL_RATIO = C69/C71 = 1.47, SCHEMATIC). Lower shell
        // ~180 Hz at panel center, upper ~265 Hz; TUNE (VR6 10 kΩ(B)) moves
        // both together. The CV generator (IC35/IC36) bends the charge rate
        // of C69 for ~20 ms after the trigger — the IC36 pitch pulse is a
        // 2 ms spike decaying over ~20 ms (SCHEMATIC, sheet 3) — which is
        // the 909 snare's onset "doip".
        self.bend *= rc_coef(0.006, self.sample_rate); // τ≈6 ms -> ~20 ms bend
        let f1 = SNARE_SHELL_BASE_HZ * (1.0 + 0.5 * self.tune) * (1.0 + 0.34 * self.bend);
        let f2 = f1 * SNARE_SHELL_RATIO;
        self.phase1 += f1 / self.sample_rate;
        self.phase1 -= self.phase1.floor();
        self.phase2 += f2 / self.sample_rate;
        self.phase2 -= self.phase2.floor();
        self.amp *= self.amp_coef;
        let shell = ((self.phase1 * std::f32::consts::TAU).sin()
            + 0.6 * (self.phase2 * std::f32::consts::TAU).sin())
            * self.amp;

        // Noise path: fixed ~400 Hz high-pass, TONE sets the low-pass
        // (dark 1.8 kHz .. open 10 kHz, log taper like the pot).
        // The accent rides the effective tone: a ghost hit carries less
        // stick energy, so its crack is darker as well as quieter. This
        // velocity->brightness coupling is what makes fading rolls and
        // ghost notes read as a drummer instead of a level knob.
        self.noise_env *= self.noise_coef;
        let tone_eff = self.tone * (0.5 + 0.5 * self.accent);
        let lp_fc = 1800.0 * (10000.0f32 / 1800.0).powf(tone_eff);
        let lp_k = 1.0 - (-std::f32::consts::TAU * lp_fc / self.sample_rate).exp();
        self.noise_lp += lp_k * (noise - self.noise_lp);
        let hp_k = 1.0 - (-std::f32::consts::TAU * 400.0 / self.sample_rate).exp();
        self.noise_hp += hp_k * (self.noise_lp - self.noise_hp);
        // The loose wires respond to head motion after the initial wood
        // attack. Weight their ringing separately from broadband rattle.
        self.wire_rise += (1.0 - self.wire_rise) * (1.0 - rc_coef(0.0018, self.sample_rate));
        let body = self.head[0].step(0.0) + self.head[1].step(0.0) + self.head[2].step(0.0);
        let brush = self.noise_lp - self.noise_hp;
        let feed = brush * (0.38 + 0.62 * shell.abs().min(1.0)) * (48000.0 / self.sample_rate).sqrt();
        let shimmer = self.wires[0].step(feed) + self.wires[1].step(feed) + self.wires[2].step(feed);
        let snap = (brush * 0.82 + shimmer * 0.092) * self.noise_env * self.wire_rise;

        // TONE also sets how hard the shells hit the shaper (the knob
        // feeds both dividers on the board): dark = round, up = crack.
        // Uses the accent-scaled tone so soft hits stay round.
        let gain = 0.91 + 1.12 * tone_eff + 0.30 * self.accent;
        // The upper shell starts off phase. A finite stick contact avoids
        // stepping straight to that displacement, particularly on flams.
        let contact = 0.0011 - 0.00065 * self.accent;
        self.rise = (self.rise + 1.0 / (contact * self.sample_rate)).min(1.0);
        let shaped = self.shaper.process((shell * 0.72 + body + snap * 1.35) * gain * self.rise);
        shaped * 6.0 / gain.sqrt() * self.level * performance_gain(self.accent)
    }
}

// Rim shot

use super::{accent_of, performance_gain, rc_coef};
use crate::adaa::AdaaTanh;

/// Three bridged-T resonators rung for milliseconds and clipped hard.
pub(super) struct Rim {
    sample_rate: f32,
    phases: [f32; 3],
    pub(super) amps: [f32; 3],
    coefs: [f32; 3],
    accent: f32,
    shaper: AdaaTanh,
    pub(super) level: f32,
    pub(super) tune: f32,
}

/// Rim modes: (frequency Hz, relative level, T60 s). On the board the rim
/// is three multiple-feedback band-passes (IC48b/IC49a/IC49b), each rung by
/// the trigger, diode-clipped (D91/D92), then high-passed. Centers derived
/// from their timing caps via f0 = 1/(2π·C·√(Rin·Rfb)) (SCHEMATIC, voicing
/// board PCB 2291084903):
///   F2  C=0.027 µF, Rin=2.2 k, Rfb=330 k -> ~219 Hz
///   F1  C=0.010 µF, Rin=2.2 k, Rfb=470 k -> ~496 Hz
///   F3  C=0.0047 µF, Rin=2.2 k, Rfb=470 k -> ~1054 Hz
/// Relative levels and the (short, all-transient) T60s are DERIVED.
const RIM_MODES: [(f32, f32, f32); 3] = [
    (220.0, 1.0, 0.040),
    (500.0, 0.85, 0.032),
    (1020.0, 0.5, 0.022),
];

impl Rim {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            phases: [0.0; 3],
            amps: [0.0; 3],
            coefs: [0.0; 3],
            accent: 0.0,
            shaper: AdaaTanh::new(),
            level: 0.7,
            tune: 0.5,
        }
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        for (i, (_, lvl, t60)) in RIM_MODES.iter().enumerate() {
            self.phases[i] = 0.0;
            self.amps[i] = lvl * (0.6 + 0.4 * self.accent) * [0.68, 1.0, 0.82][i];
            self.coefs[i] = rc_coef(t60 * [1.26, 1.3, 0.76][i] / 6.91, self.sample_rate);
        }
    }

    #[inline]
    pub(super) fn render(&mut self) -> f32 {
        if self.amps[0] < 1e-5 {
            return 0.0;
        }
        let tune_mult = 0.8 + 0.4 * self.tune;
        let mut sum = 0.0;
        for (i, (f, _, _)) in RIM_MODES.iter().enumerate() {
            self.phases[i] += f * tune_mult / self.sample_rate;
            self.phases[i] -= self.phases[i].floor();
            self.amps[i] *= self.coefs[i];
            sum += (self.phases[i] * std::f32::consts::TAU).sin() * self.amps[i];
        }
        // Only dig into the diodes for accents; a tap has a hollow center.
        let shaped = self.shaper.process(sum * (0.68 + 0.73 * self.accent));
        shaped * 5.0 * self.level * performance_gain(self.accent)
    }
}

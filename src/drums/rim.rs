// Rim shot

use super::{accent_of, fade, knob, performance_gain, rc_coef, Ring};
use crate::adaa::AdaaTanh;

/// The 909 rim: one short pulse strikes three band-passes and diodes clip
/// their sum. The highest band rings loudest and shortest, so the drum
/// opens with a click near 2 kHz and leaves the 219 Hz knock behind.
pub(super) struct Rim {
    sample_rate: f32,
    bands: [Ring; 3],
    pulse: f32,
    pulse_coef: f32,
    pub(super) env: f32, // the longest band's envelope
    env_coef: f32,
    drive: f32,
    gain: f32,
    shaper: AdaaTanh,
    pub(super) level: f32,
    tune: f32,
    pitch: f32, // this hit's, times TUNE's
}

/// The band-passes IC49a, IC48b, IC49b: (Hz, T60 s, strike). Centres and
/// decays follow from the parts (SCHEMATIC): f = 1/(2π C √(Rin Rfb)) and
/// T60 = 6.91 C Rfb, with 27, 10 and 4.7 nF, Rfb 330, 470 and 470 k, and
/// 2.2 k in. The strikes are fitted to recordings of a 909
/// (docs/tr909-circuit-reference.md, section 5).
const BANDS: [(f32, f32, f32); 3] = [(219.0, 0.0615, 0.2), (495.0, 0.0325, 0.35), (1053.0, 0.0153, 1.0)];
/// How far a full accent drives the diodes D91/D92 (fitted, as above).
const DRIVE: f32 = 10.0;

impl Rim {
    pub(super) fn new(sample_rate: f32) -> Self {
        let mut rim = Self {
            sample_rate,
            bands: [Ring::default(); 3],
            pulse: 0.0,
            pulse_coef: rc_coef(0.00006, sample_rate),
            env: 0.0,
            env_coef: rc_coef(BANDS[0].1 / 6.91, sample_rate),
            drive: 0.0,
            gain: 0.0,
            shaper: AdaaTanh::new(),
            level: 0.7,
            tune: 0.0,
            pitch: 1.0,
        };
        rim.set_tune(0.5);
        rim
    }

    /// TUNE moves the three bands together, 0.8 to 1.2 times. What rings
    /// keeps ringing.
    pub(super) fn set_tune(&mut self, v: f32) {
        self.tune = knob(self.tune, v);
        for (band, (hz, t60, strike)) in self.bands.iter_mut().zip(BANDS) {
            let new = Ring::new(self.sample_rate, hz * (0.8 + 0.4 * self.tune) * self.pitch, t60);
            *band = Ring { g: new.g * strike, y: band.y, old: band.old, ..new };
        }
    }

    pub(super) fn trigger(&mut self, vel: f32, pitch: f32) {
        self.pitch = pitch;
        self.set_tune(self.tune);
        let accent = accent_of(vel);
        self.pulse = 1.0;
        self.env = 1.0;
        // A soft tap barely reaches the diodes: rounder, not only quieter.
        self.drive = DRIVE * (0.25 + 0.75 * accent);
        self.gain = 3.5 * performance_gain(accent);
    }

    #[inline]
    pub(super) fn render(&mut self) -> f32 {
        if self.env == 0.0 {
            return 0.0;
        }
        let strike = self.pulse * (1.0 - self.pulse_coef);
        fade(&mut self.pulse, self.pulse_coef);
        let sum: f32 = self.bands.iter_mut().map(|b| b.step(strike)).sum();
        fade(&mut self.env, self.env_coef);
        if self.env == 0.0 {
            for band in &mut self.bands {
                (band.y, band.old) = (0.0, 0.0);
            }
        }
        self.shaper.process(sum * self.drive) * self.gain * self.level
    }
}

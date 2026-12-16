// Hand clap

use super::{accent_of, performance_gain, rc_coef, Ring};

/// Band-passed noise through the flam envelope. On the board an AN6912
/// quad comparator (IC29) wired as an RC relaxation oscillator emits a
/// short burst of pulses that gate a BA662 OTA (IC30); a separate longer
/// RC (C65 0.47 µF / R225 1 M) supplies the reverb tail (SCHEMATIC, sheet
/// 3). Here: a burst generator retriggers the fast discharge every ~10 ms
/// (three palms, DERIVED from the documented ~8–10 ms pulse spacing), then
/// hands off to the longer "room" tail.
pub(super) struct Clap {
    sample_rate: f32,
    t: f32, // seconds since trigger
    pub(super) burst: f32,
    pub(super) tail: f32,
    tail_coef: f32,
    bursts_left: u32,
    next_burst: f32,
    // Two-pole resonant band-pass state (Chamberlin SVF at ~1.1 kHz)
    svf_band: f32,
    svf_low: f32,
    air: Ring,
    accent: f32,
    pub(super) level: f32,
    pub(super) decay: f32,
}

impl Clap {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            t: 1.0,
            burst: 0.0,
            tail: 0.0,
            tail_coef: 0.0,
            bursts_left: 0,
            next_burst: 0.0,
            svf_band: 0.0,
            svf_low: 0.0,
            air: Ring::new(sample_rate, 2260.0, 0.0035),
            accent: 0.0,
            level: 0.75,
            decay: 0.5,
        }
    }

    pub(super) fn trigger(&mut self, vel: f32) {
        self.accent = accent_of(vel);
        self.t = 0.0;
        self.burst = 0.7 + 0.3 * self.accent;
        self.bursts_left = 2; // two RETRIGGERS after the first palm (3 total)
        self.next_burst = 0.010;
        self.tail = 0.0;
        // Tail T60 ~90..500 ms across the knob (stock sits mid)
        let t60 = 0.09 + 0.41 * self.decay;
        self.tail_coef = rc_coef(t60 / 6.91, self.sample_rate);
    }

    #[inline]
    pub(super) fn render(&mut self, noise: f32) -> f32 {
        if self.burst < 1e-5 && self.tail < 1e-5 && self.bursts_left == 0 {
            return 0.0;
        }
        self.t += 1.0 / self.sample_rate;

        // The retrigger sawtooth: every ~10 ms the fast discharge restarts
        if self.bursts_left > 0 && self.t >= self.next_burst {
            self.burst = 0.7 + 0.3 * self.accent;
            self.bursts_left -= 1;
            self.next_burst += 0.010;
            if self.bursts_left == 0 {
                // Hand-off: the room tail begins where the flam ends
                self.tail = 0.55 * (0.7 + 0.3 * self.accent);
            }
        }
        self.burst *= rc_coef(0.007, self.sample_rate);
        self.tail *= self.tail_coef;
        // The third palm excites the room; it need not be the loudest.
        let env = self.burst * (if self.bursts_left == 0 { 0.72 } else { 1.0 }) + self.tail;

        // Band-pass ~1.1 kHz, Q ~ 2 (Chamberlin SVF, stable at this fc)
        let f = 2.0 * (std::f32::consts::PI * 1100.0 / self.sample_rate).sin();
        let q = 0.5; // 1/Q
        self.svf_low += f * self.svf_band;
        let high = noise - self.svf_low - q * self.svf_band;
        self.svf_band += f * high;

        let air = self.air.step(noise) * (48000.0 / self.sample_rate).sqrt();
        (self.svf_band * 0.82 + air * 0.054) * env * 6.3 * self.level * performance_gain(self.accent)
    }
}

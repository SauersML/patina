// 904B-style voltage-controlled high-pass ladder (US 3,475,623 covers both
// the low-pass and its "electrical brother"). Four cascaded one-pole
// high-pass sections give the same 24 dB/octave slope as the low-pass
// ladder; per the AES 1965 paper the production 904B ran without a
// resonance feedback path, so none is modeled. In series with the low-pass
// this recreates the 904C filter-coupler band-pass trick.

use std::f32::consts::PI;

/// Panel slew on the cutoff control, as a TIME so stepped automation
/// ramps identically at every host rate.
const PARAM_SLEW_TAU_S: f32 = 0.004;

pub struct HighPassLadder {
    sample_rate: f32,
    target_cutoff: f32,
    cutoff: f32, // smoothed
    /// Slew coefficient for `PARAM_SLEW_TAU_S` at this rate.
    slew_k: f32,
    integrator_a: f32,
    s: [f32; 4],
}

impl HighPassLadder {
    pub fn new(sample_rate: f32) -> Self {
        let g = (PI * 16.0 / sample_rate).tan();
        Self {
            sample_rate,
            target_cutoff: 16.0,
            cutoff: 16.0,
            slew_k: crate::voice::smoothing_coef(PARAM_SLEW_TAU_S, sample_rate),
            integrator_a: g / (1.0 + g),
            s: [0.0; 4],
        }
    }

    /// At the 16 Hz minimum the filter is effectively transparent.
    ///
    /// The ceiling is the panel's 8 kHz OR what the sample rate can
    /// carry, whichever is lower. `process` takes `tan(PI * fc / sr)`,
    /// which passes through infinity and turns NEGATIVE once fc reaches
    /// Nyquist; the integrator coefficient `g / (1 + g)` then exceeds 2
    /// and the ladder diverges. The host chooses the rate, so a ceiling
    /// written in absolute Hz is not a ceiling at all. (Measured: the
    /// 909 hat bank, whose HPF sits at 5.2 kHz, went non-finite within
    /// 435 samples at an 8 kHz host rate.)
    pub fn set_cutoff(&mut self, cutoff: f32) {
        let ceiling = (0.45 * self.sample_rate).clamp(16.0, 8000.0);
        self.target_cutoff = cutoff.clamp(16.0, ceiling);
    }

    /// Snap to the target cutoff with the stages empty: a card that
    /// changes hands starts from its new patch, not the last one's state.
    pub fn settle(&mut self) {
        self.tune(self.target_cutoff);
        self.s = [0.0; 4];
    }

    /// The cutoff and the coefficient that belongs to it, never one alone.
    #[inline]
    fn tune(&mut self, cutoff: f32) {
        self.cutoff = cutoff;
        let g = (PI * cutoff / self.sample_rate).tan();
        self.integrator_a = g / (1.0 + g);
    }

    /// `process` for a circuit whose high-pass is a switch, not a
    /// coupling: at the 16 Hz floor the input passes untouched (four poles
    /// at 16 Hz still take 3 dB from a 35 Hz fundamental), and over the
    /// first quarter octave above it the poles fade in, so a cutoff moving
    /// off the floor never steps. The poles always run, so the state is
    /// settled whenever they are heard.
    #[inline]
    pub fn process_open_at_floor(&mut self, input: f32) -> f32 {
        self.process_partly_open(input).1
    }

    /// Both at once, for a card on its way from one circuit to another:
    /// `process` and `process_open_at_floor`.
    #[inline]
    pub fn process_partly_open(&mut self, input: f32) -> (f32, f32) {
        let hp = self.process(input);
        let w = ((self.cutoff / 16.0).log2() * 4.0).clamp(0.0, 1.0);
        (hp, input + (hp - input) * w)
    }

    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        let cutoff = self.cutoff + (self.target_cutoff - self.cutoff) * self.slew_k;
        // Recompute throughout automation, then reuse the exact coefficient
        // once the smoothed f32 stops changing. No quantization or early snap.
        if cutoff != self.cutoff {
            self.tune(cutoff);
        }
        // Trapezoidal (zero-delay) one-pole integrators keep the passband flat.
        let a = self.integrator_a;

        let mut x = input;
        for state in &mut self.s {
            let v = (x - *state) * a;
            let lp = v + *state;
            *state = lp + v;
            x -= lp;
        }
        x
    }
}

/// How strongly a tone of `freq` hertz comes through with the knob at
/// `cutoff`, and out of the path at the knob's floor: the curve to draw.
pub fn response(cutoff: f32, freq: f32) -> f32 {
    let w = ((cutoff / 16.0).log2() * 4.0).clamp(0.0, 1.0);
    // (i r / (1 + i r))^4, from one section's (r^2 + i r) / (1 + r^2)
    let r = freq / cutoff;
    let square = |(re, im): (f32, f32)| (re * re - im * im, 2.0 * re * im);
    let one = (r * r / (1.0 + r * r), r / (1.0 + r * r));
    let (re, im) = square(square(one));
    (1.0 + (re - 1.0) * w).hypot(im * w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn the_drawn_curve_is_the_played_filter() {
        let sr = 48_000.0;
        for (cutoff, freq) in [(16.0, 40.0), (500.0, 250.0), (500.0, 500.0), (500.0, 2000.0)] {
            let mut hpf = HighPassLadder::new(sr);
            hpf.set_cutoff(cutoff);
            let mut peak = 0.0f32;
            for n in 0..sr as usize {
                let y = hpf.process_open_at_floor((TAU * freq * n as f32 / sr).sin());
                if n > sr as usize / 2 {
                    peak = peak.max(y.abs());
                }
            }
            let drawn = response(cutoff, freq);
            assert!((peak - drawn).abs() < 0.02, "{freq} Hz: {peak} {drawn}");
        }
    }

    #[test]
    fn cached_coefficient_preserves_samples_through_sweeps_and_settling() {
        for sr in [8000.0, 44100.0, 96000.0, 192000.0] {
            let mut filter = HighPassLadder::new(sr);
            let mut cutoff = 16.0;
            let mut states = [0.0; 4];
            for target in [16.0, 3000.0, 80.0, 8000.0, 16.0] {
                filter.set_cutoff(target);
                for n in 0..(sr as usize / 4) {
                    let input = (TAU * 731.0 * n as f32 / sr).sin();
                    // Original uncached trapezoidal filter, recomputing tan
                    // on every sample even after the control settles.
                    cutoff += (filter.target_cutoff - cutoff) * filter.slew_k;
                    let g = (PI * cutoff / sr).tan();
                    let a = g / (1.0 + g);
                    let mut expected = input;
                    for state in &mut states {
                        let v = (expected - *state) * a;
                        let low = v + *state;
                        *state = low + v;
                        expected -= low;
                    }
                    assert_eq!(filter.process(input).to_bits(), expected.to_bits());
                }
            }
        }
    }

    /// A card that changes hands plays through the new patch's high-pass, not
    /// through the last one's under the new one's number.
    #[test]
    fn a_settled_filter_filters_at_its_new_cutoff() {
        let sr = 48000.0;
        // what is left of 100 Hz, once the knob has arrived
        let left = |hpf: &mut HighPassLadder| {
            let heard = (0..48000).map(|n| hpf.process((TAU * 100.0 * n as f32 / sr).sin()));
            heard.skip(24000).fold(0.0f32, |m, y| m.max(y.abs()))
        };
        for (last, new) in [(16.0, 400.0), (400.0, 16.0)] {
            let mut handed_over = HighPassLadder::new(sr);
            handed_over.set_cutoff(last);
            left(&mut handed_over);
            handed_over.set_cutoff(new);
            handed_over.settle();
            let mut turned = HighPassLadder::new(sr);
            turned.set_cutoff(new);
            left(&mut turned);
            let (is, should) = (left(&mut handed_over), left(&mut turned));
            assert!((is / should - 1.0).abs() < 0.01, "{last} to {new} Hz: {is}, not {should}");
        }
    }

    #[test]
    fn passes_highs_blocks_lows() {
        let sr = 44100.0;
        let measure = |freq: f32| -> f32 {
            let mut hpf = HighPassLadder::new(sr);
            hpf.set_cutoff(500.0);
            let mut peak = 0.0f32;
            for n in 0..44100 {
                let x = (TAU * freq * n as f32 / sr).sin();
                let y = hpf.process(x);
                if n > 22050 {
                    peak = peak.max(y.abs());
                }
            }
            peak
        };
        let low = measure(50.0);
        let high = measure(5000.0);
        // 24 dB/oct: 50 Hz is > 3 octaves below 500 Hz -> heavily attenuated
        assert!(low < 0.05, "50 Hz should be crushed, got {low}");
        assert!(high > 0.9, "5 kHz should pass, got {high}");
    }

    #[test]
    fn transparent_at_minimum_cutoff() {
        let sr = 44100.0;
        let mut hpf = HighPassLadder::new(sr);
        let mut peak = 0.0f32;
        for n in 0..44100 {
            let x = (TAU * 110.0 * n as f32 / sr).sin();
            let y = hpf.process(x);
            if n > 22050 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak > 0.9, "110 Hz should pass at 16 Hz cutoff, got {peak}");
    }

    /// The cutoff slew is a TIME, not a per-sample number: a hardcoded
    /// coefficient made automated sweeps arrive twice as fast at 96 kHz.
    #[test]
    fn the_cutoff_slew_takes_the_same_time_at_every_rate() {
        let settle_ms = |sr: f32| -> f32 {
            let mut h = HighPassLadder::new(sr);
            h.set_cutoff(100.0);
            for _ in 0..(sr as usize) {
                h.process(0.0);
            }
            h.set_cutoff(4000.0);
            let target = 100.0 + 0.632 * (4000.0 - 100.0);
            let mut n = 0usize;
            while h.cutoff < target {
                h.process(0.0);
                n += 1;
                assert!(n < sr as usize, "the cutoff slew never arrived");
            }
            n as f32 / sr * 1000.0
        };
        let a = settle_ms(44100.0);
        let b = settle_ms(96000.0);
        let want = PARAM_SLEW_TAU_S * 1000.0;
        assert!(
            (a / want - 1.0).abs() < 0.05 && (a / b - 1.0).abs() < 0.05,
            "hpf cutoff slew took {a:.2} ms at 44.1 kHz and {b:.2} ms at \
             96 kHz, expected {want:.2} ms at both"
        );
    }
}

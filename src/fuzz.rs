// Germanium fuzz stage, after the GBJT analysis of Holmes, Holters &
// van Walstijn (DAFx-17). A germanium common-emitter stage clips with a
// much softer knee than silicon (the Ebers-Moll exponential at ~26 mV
// thermal voltage) and its bias point sits asymmetrically, so overdriving
// it produces strong odd harmonics plus the gentle even-order content the
// paper measures from real AC128/OC44 devices ("the imperfect nature of
// the transistors, whose saturating behavior is slightly asymmetric").
//
// Modeled as a biased soft-knee waveshaper: u = g*x + BIAS, y = tanh(u),
// with the tanh evaluated through first-order antiderivative antialiasing
// (Parker et al.). The stage's resting output tanh(g*BIAS) is subtracted
// exactly, and a DC blocker takes the program-dependent shift that
// asymmetric clipping adds on top.
// One knob: 0 = true bypass, 1 = full Fuzz-Face scream.

use crate::adaa::AdaaTanh;
use crate::smoothing::flush;

/// The operating point's offset from center, in the shaper's own units:
/// it makes the clipping uneven, so even harmonics appear. 0.9 puts the
/// near rail close enough that a line at the mid knob (0.3-0.5) clips on
/// that side first — H2 around -17 dB at 0.35, the warmth the pedal is
/// for — while the far side still passes the whole swing. It is the DC
/// bias the resistors set, so it sits OUTSIDE the gain: the fuzz control
/// is Q2's emitter bypass, which changes the AC gain and leaves the
/// operating point where it was. It used to ride inside the gain
/// (u = g*(x + BIAS)), which at the top of the knob parked the stage
/// against its rail (tanh(31 * 0.14) = 0.9996) before any signal arrived:
/// the pedal gated everything but the loudest peaks, taking a quiet line
/// down 35 dB at 0.86 and 55 dB at full fuzz.
const BIAS: f32 = 0.9;

/// The bus level a line typically reaches the pedal at (peak, of full
/// scale): the point the make-up holds level around.
const NOMINAL: f32 = 0.1;

struct DcBlock {
    x1: f32,
    y1: f32,
    pole: f32,
}

impl DcBlock {
    fn new(sample_rate: f32) -> Self {
        Self {
            x1: 0.0,
            y1: 0.0,
            pole: crate::smoothing::dc_blocker_pole(crate::smoothing::DC_BLOCK_HZ, sample_rate),
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = flush(x - self.x1 + self.pole * self.y1);
        self.x1 = x;
        self.y1 = y;
        y
    }
}

pub struct Fuzz {
    amount: f32,
    smoothed: f32,
    /// Knob de-zipper coefficient, derived from the rate so the engage
    /// ramp lasts the same time at 44.1, 48 and 96 kHz.
    smooth_k: f32,
    adaa: [AdaaTanh; 2],
    dc: [DcBlock; 2],
    /// Whether the shaper ran last sample; a re-engaged shaper seeds its
    /// antiderivative history instead of spanning back to a stale input.
    engaged: bool,
}

impl Fuzz {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            amount: 0.0,
            smoothed: 0.0,
            smooth_k: crate::smoothing::approach(crate::smoothing::KNOB_SMOOTH_S, sample_rate),
            adaa: [AdaaTanh::new(), AdaaTanh::new()],
            dc: [DcBlock::new(sample_rate), DcBlock::new(sample_rate)],
            engaged: false,
        }
    }

    pub fn set_amount(&mut self, amount: f32) {
        self.amount = amount.clamp(0.0, 1.0);
    }

    pub fn process(&mut self, left: f32, right: f32) -> (f32, f32) {
        // The ADAA shaper and the DC blocker both keep state, and neither
        // can ever leave a non-finite value: ln(cosh(NaN)) is NaN and the
        // blocker's pole feeds its own NaN back. The pedal is first on the
        // master bus, so one bad sample used to kill the instrument for the
        // life of the process. Screening the input is O(1).
        let left = if left.is_finite() { left } else { 0.0 };
        let right = if right.is_finite() { right } else { 0.0 };

        self.smoothed += (self.amount - self.smoothed) * self.smooth_k;
        let w = self.smoothed;
        if w < 0.002 && self.amount < 0.002 {
            self.engaged = false;
            return (left, right);
        }

        // Perceptual gain taper: gentle grit low on the knob, screaming
        // germanium saturation at the top
        let g = 1.0 + w * w * 40.0;
        // Make-up holds a line at the bus's nominal level at the same
        // loudness as the knob turns: the stage's peak-to-peak swing for a
        // sine of that amplitude about the operating point, divided back
        // out. Quieter lines come up (the fuzz's
        // sustain) and louder ones are flattened (its compression), which
        // is the pedal; the level stays where the player left it.
        let a = g * 0.7 * NOMINAL;
        let makeup = 2.0 * NOMINAL / ((BIAS + a).tanh() - (BIAS - a).tanh());
        // Short crossfade near zero so engaging the knob never clicks
        let fade = (w * 50.0).min(1.0);
        // The bias point's resting output. Left for the DC blocker, it
        // stepped in at full size whenever the pedal engaged (the blocker
        // starts from rest and passes a step whole) and moved with every
        // turn of the knob: engaging on silence thumped at -12 dBFS.
        let rest = BIAS.tanh();

        let mut out = [left, right];
        for (ch, sample) in out.iter_mut().enumerate() {
            let u = g * *sample * 0.7 + BIAS;
            if !self.engaged {
                self.adaa[ch].seed(u);
            }
            let shaped = self.adaa[ch].process(u) - rest;
            let fuzzed = self.dc[ch].process(shaped) * makeup;
            *sample = *sample * (1.0 - fade) + fuzzed * fade;
        }
        self.engaged = true;
        (out[0], out[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// The fuzz control is gain, not bias: a quiet line must come through
    /// the top of the knob at roughly the level it went in (sustain lifts
    /// it, never gates it), and a line at the bus's nominal level must
    /// keep its loudness across the whole sweep.
    #[test]
    fn full_fuzz_sustains_a_quiet_line_instead_of_gating_it() {
        let gain_db = |amp: f32, knob: f32| {
            let mut f = Fuzz::new(48000.0);
            f.set_amount(knob);
            let (mut e, mut n) = (0.0f64, 0);
            for i in 0..48000 {
                let x = amp * (TAU * 220.0 * i as f32 / 48000.0).sin();
                let (l, _) = f.process(x, x);
                if i > 24000 {
                    e += (l * l) as f64;
                    n += 1;
                }
            }
            20.0 * ((e / n as f64).sqrt() / (amp as f64 / 2f64.sqrt())).log10()
        };
        for knob in [0.2, 0.5, 0.86, 1.0] {
            let quiet = gain_db(0.03, knob);
            assert!(quiet > -1.5, "knob {knob}: a quiet line lost {quiet:.1} dB");
            let nominal = gain_db(NOMINAL, knob);
            assert!(nominal.abs() < 2.0, "knob {knob}: nominal level moved {nominal:.1} dB");
        }
    }

    #[test]
    fn bypass_at_zero() {
        let mut fuzz = Fuzz::new(44100.0);
        fuzz.set_amount(0.0);
        for n in 0..1000 {
            let x = (TAU * 220.0 * n as f32 / 44100.0).sin() * 0.5;
            let (l, r) = fuzz.process(x, x);
            assert_eq!(l, x);
            assert_eq!(r, x);
        }
    }

    /// The ADAA shaper and the DC blocker both carry state across samples,
    /// and neither can leave a non-finite value once it is in: `ln_cosh`
    /// keeps returning NaN and the blocker's pole feeds NaN back forever.
    /// The pedal sits FIRST on the master bus, so one bad sample from any
    /// voice used to take the whole instrument down for good.
    #[test]
    fn a_nan_does_not_kill_the_pedal() {
        let mut fuzz = Fuzz::new(44100.0);
        fuzz.set_amount(1.0);
        for _ in 0..8000 {
            fuzz.process(0.0, 0.0);
        }
        fuzz.process(f32::NAN, f32::INFINITY);
        let mut energy = 0.0f32;
        for n in 0..44100 {
            let x = (TAU * 220.0 * n as f32 / 44100.0).sin() * 0.5;
            let (l, r) = fuzz.process(x, x);
            assert!(l.is_finite() && r.is_finite(), "poisoned at sample {n}");
            if n > 4410 {
                energy += l * l;
            }
        }
        assert!(energy > 1.0, "fuzz should be passing audio again: {energy}");
    }

    /// Engaging the pedal or turning its knob over silence stays silent:
    /// the bias point's resting output is removed exactly.
    #[test]
    fn engaging_and_turning_on_silence_is_silent() {
        let mut fuzz = Fuzz::new(48000.0);
        for _ in 0..4800 {
            fuzz.process(0.0, 0.0);
        }
        let mut peak = 0.0f32;
        for amount in [0.1, 1.0, 0.4, 0.0, 0.6] {
            fuzz.set_amount(amount);
            for _ in 0..24000 {
                peak = peak.max(fuzz.process(0.0, 0.0).0.abs());
            }
        }
        assert!(peak < 1e-3, "fuzz thumped on silence: {peak}");
    }

    #[test]
    fn saturates_and_stays_bounded() {
        let mut fuzz = Fuzz::new(44100.0);
        fuzz.set_amount(1.0);
        // Let the engage smoothing settle
        for _ in 0..8000 {
            fuzz.process(0.0, 0.0);
        }
        let mut peak = 0.0f32;
        let mut crest_num = 0.0f32;
        let mut crest_den = 0.0f32;
        for n in 0..44100 {
            let x = (TAU * 110.0 * n as f32 / 44100.0).sin() * 0.8;
            let (l, _) = fuzz.process(x, x);
            assert!(l.is_finite());
            peak = peak.max(l.abs());
            if n > 22050 {
                crest_num += l * l;
                crest_den += 1.0;
            }
        }
        assert!(peak < 2.0, "fuzz output should stay bounded, peak={peak}");
        // Heavily clipped output has RMS well above a sine's 0.707 ratio to
        // its plateau; the AC-coupling tilt and edge overshoot (real fuzz
        // pedal behavior) keep it below an ideal square's 1.0
        let rms = (crest_num / crest_den).sqrt();
        assert!(
            rms > peak * 0.42,
            "full fuzz should square the wave up: rms={rms}, peak={peak}"
        );
    }
}

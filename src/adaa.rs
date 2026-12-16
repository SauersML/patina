// First-order antiderivative antialiasing (Parker et al., DAFx-16;
// Bilbao et al., IEEE SPL 2017) for the tanh nonlinearity, as used for the
// Moog ladder in Paschou et al., APSIPA 2017.
//
// The antialiased form of y = tanh(x) is its mean over the step just taken:
//
//     y[n] = (F0(x[n]) - F0(x[n-1])) / (x[n] - x[n-1]),
//
// where F0(x) = ln(cosh(x)) is the antiderivative. This suppresses the
// aliasing the tanh harmonics would otherwise fold back into the audio band,
// at the cost of a benign half-sample delay.
//
// Taken literally, a small step divides the rounding of two nearly equal
// numbers by almost nothing: in f32 that was noise up to -70 dB under the
// signal. So a step below `SERIES_STEP` takes the same mean as a series
// around its middle, where nothing cancels.

/// The longest step the series is for: up to here its first missing term is
/// below f32's last bit. A longer step's quotient is good to 1e-6,
/// for inputs up to 8.
const SERIES_STEP: f32 = 0.5;

pub struct AdaaTanh {
    x1: f32,
}

/// Numerically stable ln(cosh(x)): |x| + ln(1 + e^(-2|x|)) - ln 2.
#[inline]
fn ln_cosh(x: f32) -> f32 {
    let a = x.abs();
    a + (-2.0 * a).exp().ln_1p() - std::f32::consts::LN_2
}

/// The mean of tanh between `a` and `b`.
#[inline]
pub(crate) fn mean_tanh(a: f32, b: f32) -> f32 {
    let step = b - a;
    if step.abs() >= SERIES_STEP {
        return (ln_cosh(b) - ln_cosh(a)) / step;
    }
    // Taylor's series around the middle, up to the sixth power of the half
    // step h; the odd powers cancel, and tanh's derivatives are polynomials
    // in t = tanh(middle)
    let t = (0.5 * (a + b)).tanh();
    let t2 = t * t;
    let h2 = 0.25 * step * step;
    let sixth = 17.0 / 315.0 - t2 * (4.0 / 21.0 - t2 / 7.0);
    let fourth = 2.0 / 15.0 - t2 / 5.0 - h2 * sixth;
    let second = 1.0 / 3.0 - h2 * fourth;
    t - t * (1.0 - t2) * h2 * second
}

impl AdaaTanh {
    pub fn new() -> Self {
        Self { x1: 0.0 }
    }

    /// Take `x` as the previous input, so the next mean spans one real
    /// step. A shaper switched back in after sitting bypassed otherwise
    /// starts from whatever input it saw last time.
    pub fn seed(&mut self, x: f32) {
        self.x1 = x;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let out = mean_tanh(self.x1, x);
        self.x1 = x;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_tanh_for_slow_signals() {
        let mut adaa = AdaaTanh::new();
        // A slow ramp: after the first sample (startup transient from the
        // zero-initialized state), ADAA should track plain tanh closely
        for n in 0..1000 {
            let x = -2.0 + 4.0 * n as f32 / 1000.0;
            let y = adaa.process(x);
            if n == 0 {
                continue;
            }
            // Compare against tanh at the half-sample-delayed point
            let x_mid = x - 0.002;
            assert!(
                (y - x_mid.tanh()).abs() < 0.01,
                "ADAA diverged at x={x}: {y} vs {}",
                x_mid.tanh()
            );
        }
    }

    /// The shaper's mean is the exact one for steps of every size, on both
    /// sides of `SERIES_STEP` too.
    #[test]
    fn no_step_is_too_small_to_be_exact() {
        let exact = |a: f32, b: f32| {
            let (a, b) = (a as f64, b as f64);
            let ln_cosh = |x: f64| x.abs() + (-2.0 * x.abs()).exp().ln_1p() - std::f64::consts::LN_2;
            if (b - a).abs() < 1e-5 {
                (0.5 * (a + b)).tanh()
            } else {
                (ln_cosh(b) - ln_cosh(a)) / (b - a)
            }
        };
        let steps: [f32; 16] = [
            0.0, 1e-6, 1e-4, 0.0009, 0.001, 0.0011, 0.003, 0.01, 0.1, 0.3, 0.4999, 0.5, 0.5001, 1.0, 3.0, 8.0,
        ];
        let near = (-32..=32).map(|k| k as f32 / 8.0);
        for from in near.chain([-40.0, -20.0, -10.0, 10.0, 20.0, 40.0]) {
            // Past 4 a long step's quotient has the rounding of its input
            let limit = 1.5e-6 * (from.abs() as f64 / 4.0).max(1.0);
            for step in steps.into_iter().flat_map(|s| [s, -s]) {
                let mut adaa = AdaaTanh::new();
                adaa.seed(from);
                let (y, want) = (adaa.process(from + step), exact(from, from + step));
                let off = (y as f64 - want).abs();
                assert!(off < limit, "{from} to {}: {y}, not {want}", from + step);
            }
        }
    }

    /// Two inputs that differ in their last bit stay that close.
    #[test]
    fn a_last_bit_stays_a_last_bit() {
        let (mut one, mut other) = (AdaaTanh::new(), AdaaTanh::new());
        for i in 0..4800 {
            let x = 0.2 * (std::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin();
            let flipped = if i % 3 == 0 { f32::from_bits(x.to_bits() ^ 1) } else { x };
            let apart = (one.process(x) - other.process(flipped)).abs();
            assert!(apart < 1e-7, "{apart} apart at sample {i}");
        }
    }

    #[test]
    fn bounded_for_fast_signals() {
        let mut adaa = AdaaTanh::new();
        for n in 0..1000 {
            // Nyquist-rate alternation at high amplitude
            let x = if n % 2 == 0 { 8.0 } else { -8.0 };
            let y = adaa.process(x);
            assert!(y.abs() <= 1.0 + 1e-4, "ADAA out of range: {y}");
        }
    }
}

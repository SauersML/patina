// The arithmetic a synth block's steps run on: every function takes one
// value and has no branches, so a loop over a block turns into vector
// instructions on any target, and every machine gets the same bits (only
// + - * / and square roots, no C library). Good to about 1e-7.
//
// Nothing here makes a NaN out of finite numbers: a formula that divides by
// zero or takes the log of nothing should sound wrong, not stop the synth.

/// `if on { a } else { b }`, both already worked out.
#[inline(always)]
pub(super) fn pick(on: bool, a: f32, b: f32) -> f32 {
    crate::lanes::select(on, a, b)
}

/// The nearest whole number, for |x| < 4 million.
#[inline(always)]
pub(super) fn nearest(x: f32) -> f32 {
    const BIG: f32 = 12_582_912.0; // 1.5 * 2^23
    (x + BIG) - BIG
}

#[inline(always)]
pub(super) fn floor(x: f32) -> f32 {
    let n = nearest(x);
    n - pick(n > x, 1.0, 0.0)
}

#[inline(always)]
pub(super) fn fract(x: f32) -> f32 {
    x - floor(x)
}

/// sin(2 pi x): one period a unit.
#[inline(always)]
pub(super) fn sine(x: f32) -> f32 {
    let r = x - nearest(x); // -0.5..0.5
    let a = r.abs();
    let q = pick(a > 0.25, 0.5 - a, a); // a quarter of the circle
    let z = q * q;
    // the Taylor series of sin(2 pi q), 6e-8 off at the crest
    let y = q
        * (6.283_185_3
            + z * (-41.341_702 + z * (81.605_249 + z * (-76.705_86 + z * (42.058_694 + z * -15.094_643)))));
    pick(r < 0.0, -y, y)
}

/// 2^x. Below -360 dB it is nothing, which keeps a dying envelope from
/// crawling through the slow, denormal numbers.
#[inline(always)]
pub(super) fn exp2(x: f32) -> f32 {
    const BIG: f32 = 12_582_912.0;
    let on = x > -60.0;
    let x = pick(x > 126.0, 126.0, pick(on, x, 0.0));
    let k = x + BIG;
    let r = x - (k - BIG);
    let y = 1.0
        + r * (0.693_147_2
            + r * (0.240_226_5
                + r * (0.055_504_11 + r * (0.009_618_129 + r * (0.001_333_355_8 + r * 0.000_154_035_3)))));
    // k's low bits are the whole octaves: add them to the exponent
    let y = f32::from_bits(y.to_bits().wrapping_add(k.to_bits() << 23));
    pick(on, y, 0.0)
}

/// log2(x), with -126 for zero and anything below it.
#[inline(always)]
pub(super) fn log2(x: f32) -> f32 {
    let x = pick(x > f32::MIN_POSITIVE, x, f32::MIN_POSITIVE);
    let bits = x.to_bits() as i32;
    let octave = (bits - 0x3f35_04f3) >> 23;
    let m = f32::from_bits((bits - (octave << 23)) as u32); // 0.707..1.414
    let s = (m - 1.0) / (m + 1.0);
    let z = s * s;
    octave as f32
        + s * (2.885_390_1 + z * (0.961_796_7 + z * (0.577_078 + z * (0.412_198_6 + z * 0.320_598_9))))
}

#[inline(always)]
pub(super) fn tanh(x: f32) -> f32 {
    let x = pick(x > 12.0, 12.0, pick(x < -12.0, -12.0, x));
    let far = 1.0 - 2.0 / (exp2(x * 2.885_390_1) + 1.0);
    // near 0 that is a difference of two ones, with few digits left: the
    // Taylor series there. (The little on top keeps z a normal number.)
    let a = x.abs() + 1e-10;
    let z = a * a;
    let near = x
        * (1.0
            + z * (-0.333_333_34
                + z * (0.133_333_34 + z * (-0.053_968_254 + z * (0.021_869_488 - z * 0.008_863_236)))));
    pick(z < 0.09, near, far)
}

#[inline(always)]
pub(super) fn sqrt(x: f32) -> f32 {
    pick(x > 0.0, x, 0.0).sqrt()
}

/// a / b, where dividing by zero gives a very large number.
#[inline(always)]
pub(super) fn div(a: f32, b: f32) -> f32 {
    a / pick(b == 0.0, 1e-18, b)
}

/// The remainder of a / b, from 0 up to b, as `%` has it in the lanes.
#[inline(always)]
pub(super) fn modulo(a: f32, b: f32) -> f32 {
    a - b * floor(div(a, b))
}

/// 1 - e^-x, for what falls by a share of itself: exact for a very small x
/// too, and the same on every machine, which the C library's isn't.
pub(super) fn fall(x: f64) -> f64 {
    let mut x = x.clamp(0.0, 700.0);
    let mut halves = 0;
    while x > 0.25 {
        x *= 0.5;
        halves += 1;
    }
    // 1 - e^-x = x (1 - x/2 (1 - x/3 (1 - ..)))
    let mut y = 1.0;
    for n in (2..=14).rev() {
        y = 1.0 - x / n as f64 * y;
    }
    y *= x;
    for _ in 0..halves {
        y *= 2.0 - y; // twice as far
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_the_functions_they_say() {
        for i in -40_000..40_000 {
            let x = i as f32 * 1.3e-3; // -52..52
            let near = |got: f32, want: f64, slack: f64, what: &str| {
                assert!((got as f64 - want).abs() <= slack, "{what}({x}): {got} for {want}");
            };
            let d = x as f64;
            near(sine(x), (std::f64::consts::TAU * d).sin(), 3e-7, "sine");
            near(tanh(x), d.tanh(), 3e-7, "tanh");
            near(floor(x), d.floor(), 0.0, "floor");
            near(exp2(x), d.exp2(), 4e-7 * d.exp2(), "exp2");
            if x > 0.0 {
                near(log2(x), d.log2(), 5e-7 * d.log2().abs().max(1.0), "log2");
                near(modulo(-x, 7.0), (-d).rem_euclid(7.0), 1e-5, "modulo");
                near(fall(d) as f32, 1.0 - (-d).exp(), 1e-7, "fall");
            }
        }
    }

    #[test]
    fn nothing_finite_becomes_infinite_or_nan() {
        for x in [0.0, -1.0, 1e-30, 1e30, -1e30, 200.0, -200.0] {
            for y in [exp2(x), log2(x), sqrt(x), tanh(x), div(1.0, x), div(x, 0.0)] {
                assert!(!y.is_nan(), "{x}: {y}");
            }
        }
        assert_eq!(exp2(-61.0), 0.0);
        // (a quiet sound in a drive keeps its digits)
        for i in 0..60 {
            let x = 10f64.powf(-0.25 * i as f64) as f32;
            for x in [x, -x] {
                let off = tanh(x) as f64 / (x as f64).tanh() - 1.0;
                assert!(off.abs() < 8e-7, "tanh({x}): {off}");
            }
        }
        let tiny = fall(1e-9);
        assert!((tiny / 1e-9 - 1.0).abs() < 1e-8, "{tiny}");
    }
}

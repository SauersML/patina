// The transcendental functions of the hot loops, over several values at once.
//
// The engine's inner loops spend much of their time in `exp`, one call a
// value through the C library. Written out over an array, the same
// arithmetic is something the compiler turns into vector instructions on any
// target (four lanes with plain SSE2, eight or sixteen with AVX2/AVX-512,
// see docs/performance.md on `target-cpu`), with no `unsafe` and nothing
// chosen at run time.
//
// "The same" is meant to the bit: songs must render as they always have. So
// `exp` and `exp2` here are glibc's own `expf` and `exp2f` (Szabolcs Nagy's,
// from ARM's optimized-routines: a 32-entry table of 2^(i/32) and a cubic, in
// double), `tan` is its `tanf` (Sun's fdlibm kernel), and the tests compare
// them with the library's over the floats the callers use. C libraries differ
// in the last bit of some values (Apple's, newer glibc's), so
// the loops that run one value at a time call these too, one lane wide:
// what a voice sounds like must not depend on how many others play.

/// 2^(i/32) as bits, less i/32 in the exponent field (glibc's
/// `__exp2f_data.tab`): adding k << 47 to entry k % 32 gives 2^(k/32).
const EXP_TABLE: [u64; 32] = [
    0x3ff0000000000000, 0x3fefd9b0d3158574, 0x3fefb5586cf9890f, 0x3fef9301d0125b51,
    0x3fef72b83c7d517b, 0x3fef54873168b9aa, 0x3fef387a6e756238, 0x3fef1e9df51fdee1,
    0x3fef06fe0a31b715, 0x3feef1a7373aa9cb, 0x3feedea64c123422, 0x3feece086061892d,
    0x3feebfdad5362a27, 0x3feeb42b569d4f82, 0x3feeab07dd485429, 0x3feea47eb03a5585,
    0x3feea09e667f3bcd, 0x3fee9f75e8ec5f74, 0x3feea11473eb0187, 0x3feea589994cce13,
    0x3feeace5422aa0db, 0x3feeb737b0cdc5e5, 0x3feec49182a3f090, 0x3feed503b23e255d,
    0x3feee89f995ad3ad, 0x3feeff76f2fb5e47, 0x3fef199bdd85529c, 0x3fef3720dcef9069,
    0x3fef5818dcfba487, 0x3fef7c97337b9b5f, 0x3fefa4afa2a490da, 0x3fefd0765b6e4540,
];

/// `f32::exp` of every lane, for -700 <= x <= 88 (below that the result has
/// long been zero; inputs are held at -700).
#[inline(always)]
pub(crate) fn exp<const N: usize>(x: [f32; N]) -> [f32; N] {
    const N32: f64 = 32.0;
    const SHIFT: f64 = 6755399441055744.0; // 1.5 * 2^52
    const C0: f64 = 0.05550361559341535 / N32 / N32 / N32;
    const C1: f64 = 0.2402284522445722 / N32 / N32;
    const C2: f64 = 0.6931471806916203 / N32;
    let mut out = [0.0; N];
    for i in 0..N {
        let z = 1.4426950408889634 * N32 * (if x[i] < -700.0 { -700.0 } else { x[i] }) as f64;
        // the nearest 1/32 of an octave, its integer left in the low bits
        let kd = z + SHIFT;
        let k = kd.to_bits();
        let r = z - (kd - SHIFT);
        let s = f64::from_bits(EXP_TABLE[(k % 32) as usize].wrapping_add(k << 47));
        let y = (C0 * r + C1) * (r * r) + (C2 * r + 1.0);
        out[i] = (y * s) as f32;
    }
    out
}

/// `if on { a } else { b }` with both already computed: written in bits, so
/// the compiler cannot turn it back into a branch around one of them (it
/// does, around a division, and then every lane goes its own way).
#[inline(always)]
pub(crate) fn select(on: bool, a: f32, b: f32) -> f32 {
    let mask = (on as u32).wrapping_neg();
    f32::from_bits((a.to_bits() & mask) | (b.to_bits() & !mask))
}

/// `f32::exp2` of every lane, for |x| <= 126 (inputs are held there).
#[inline(always)]
pub(crate) fn exp2<const N: usize>(x: [f32; N]) -> [f32; N] {
    const SHIFT: f64 = 6755399441055744.0 / 32.0; // 1.5 * 2^52 / 32
    const C0: f64 = 0.05550361559341535;
    const C1: f64 = 0.2402284522445722;
    const C2: f64 = 0.6931471806916203;
    let mut out = [0.0; N];
    for i in 0..N {
        let x = x[i].clamp(-126.0, 126.0) as f64;
        let kd = x + SHIFT;
        let k = kd.to_bits();
        let r = x - (kd - SHIFT);
        let s = f64::from_bits(EXP_TABLE[(k % 32) as usize].wrapping_add(k << 47));
        let y = (C0 * r + C1) * (r * r) + (C2 * r + 1.0);
        out[i] = (y * s) as f32;
    }
    out
}

/// `f32::tan` of every lane, for 2^-12 <= x < pi/4: a filter's prewarp.
#[inline(always)]
pub(crate) fn tan<const N: usize>(x: [f32; N]) -> [f32; N] {
    const PIO4: f32 = 7.853_981_3e-1;
    const PIO4_LO: f32 = 3.774_894_7e-8;
    const T: [f32; 13] = [
        3.333_333_4e-1, 1.333_333_4e-1, 5.396_825_4e-2, 2.186_948_8e-2, 8.863_239_5e-3,
        3.592_079e-3, 1.456_209_4e-3, 5.880_412_6e-4, 2.464_631_4e-4, 7.817_944e-5,
        7.140_725_2e-5, -1.855_863_8e-5, 2.590_751_9e-5,
    ];
    let mut out = [0.0; N];
    for i in 0..N {
        // near pi/4, tan(x) from tan(pi/4 - x)
        let far = x[i].to_bits() >= 0x3f2c_a140;
        let x = select(far, PIO4_LO + (PIO4 - x[i]), x[i]);
        let z = x * x;
        let w = z * z;
        let r = T[1] + w * (T[3] + w * (T[5] + w * (T[7] + w * (T[9] + w * T[11]))));
        let v = z * (T[2] + w * (T[4] + w * (T[6] + w * (T[8] + w * (T[10] + w * T[12])))));
        let s = z * x;
        let r = z * (s * (r + v)) + T[0] * s;
        let w = x + r;
        out[i] = select(far, 1.0 - 2.0 * (x - (w * w / (w + 1.0) - r)), w);
    }
    out
}

#[cfg(test)]
mod tests {
    /// The same float or its neighbour: C libraries differ in how they round
    /// the last bit, Apple's from glibc's and glibc's from release to release.
    fn agree(got: f32, want: f32) -> bool {
        got.to_bits().abs_diff(want.to_bits()) <= 1
    }

    /// Every float from -40 to -1e-3 (some 128 million): the library
    /// `exp`. Ignored by default for its length; the sweep below always
    /// runs.
    fn check(step: u32) {
        let (lo, hi) = (1e-3f32.to_bits(), 40f32.to_bits());
        for start in (lo..hi).step_by(8 * step as usize) {
            let x: [f32; 8] = std::array::from_fn(|k| -f32::from_bits(start + k as u32 * step));
            let y = super::exp(x);
            for k in 0..8 {
                let want = x[k].exp();
                assert!(agree(y[k], want), "exp({:e}): {:e} vs {want:e}", x[k], y[k]);
            }
        }
    }

    #[test]
    fn exp_is_the_library_exp() {
        check(97);
        assert_eq!(super::exp([-1e6, -200.0, 0.0]), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn exp2_and_tan_are_the_library_s() {
        for bits in (0x3980_0000u32..0x3f49_0fda).step_by(8 * 61) {
            let x: [f32; 8] = std::array::from_fn(|k| f32::from_bits(bits + 61 * k as u32).min(0.785));
            let y = super::tan(x);
            for k in 0..8 {
                assert!(agree(y[k], x[k].tan()), "tan({:e})", x[k]);
            }
        }
        for n in -2_000_000..2_000_000 {
            let x = n as f32 * 1.03e-5;
            assert!(agree(super::exp2([x])[0], x.exp2()), "exp2({x:e})");
        }
    }

    #[test]
    #[ignore = "every float in the range: seconds in release, minutes in debug"]
    fn exp_is_the_library_exp_everywhere() {
        check(1);
    }
}

compile_error!("throwaway: proves that macOS follows a red Linux, see #89");
